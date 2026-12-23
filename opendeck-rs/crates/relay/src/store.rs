//! Tầng lưu trữ trừu tượng cho `opendeck-relay` Skill Hub & lộ trình Cloud SaaS (GĐ 2b → GĐ 3c):
//! - `MetadataStore`: `SqliteMetadataStore` (WAL + `busy_timeout=5000` + FTS5) → sau này thay bằng PostgreSQL.
//! - `BlobStore`: `LocalBlobStore` (đĩa cục bộ) → sau này thay bằng S3 / Cloudflare R2.
//! - `RoomBus`: `InMemoryRoomBus` (`tokio::sync::broadcast`) → sau này thay bằng Redis / NATS.
//!
//! Schema ngay từ đầu có `tenant_id`, UUIDv7 (`id`) và UTC epoch ms (`created_ms`, `updated_ms`).

use crate::security::RiskFlag;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillStatus {
    Draft,
    PendingReview,
    Approved,
    Community,
    Rejected,
}

impl SkillStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SkillStatus::Draft => "draft",
            SkillStatus::PendingReview => "pending_review",
            SkillStatus::Approved => "approved",
            SkillStatus::Community => "community",
            SkillStatus::Rejected => "rejected",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "draft" => SkillStatus::Draft,
            "pending_review" => SkillStatus::PendingReview,
            "approved" => SkillStatus::Approved,
            "rejected" => SkillStatus::Rejected,
            _ => SkillStatus::Community,
        }
    }

    pub fn parse_strict(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "draft" => Some(SkillStatus::Draft),
            "pending_review" => Some(SkillStatus::PendingReview),
            "approved" => Some(SkillStatus::Approved),
            "community" => Some(SkillStatus::Community),
            "rejected" => Some(SkillStatus::Rejected),
            _ => None,
        }
    }

    pub fn is_public(self) -> bool {
        matches!(self, SkillStatus::Approved | SkillStatus::Community)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRecord {
    pub id: String,
    pub tenant_id: String,
    pub name: String,
    pub description: String,
    pub group: String,
    pub version: String,
    pub author: String,
    pub status: SkillStatus,
    pub risks: Vec<RiskFlag>,
    #[serde(skip_serializing)]
    pub blob_key: String,
    pub sha256: String,
    pub bytes: usize,
    pub downloads: u64,
    pub created_ms: i64,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SkillQuery {
    pub tenant_id: String,
    pub search: Option<String>,
    pub group: Option<String>,
    pub status: Option<SkillStatus>,
    /// `false` = chỉ trả `approved` & `community` (khách / app thường); `true` = thấy mọi trạng thái (Admin).
    pub include_unlisted: bool,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KitRecord {
    pub id: String,
    pub tenant_id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub skill_count: usize,
    pub vault_count: usize,
    pub style_files: Vec<String>,
    pub status: SkillStatus,
    pub risks: Vec<RiskFlag>,
    #[serde(skip_serializing)]
    pub blob_key: String,
    pub sha256: String,
    pub bytes: usize,
    pub downloads: u64,
    pub created_ms: i64,
    pub updated_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct KitQuery {
    pub tenant_id: String,
    pub search: Option<String>,
    pub status: Option<SkillStatus>,
    pub include_unlisted: bool,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BusEvent {
    SkillChanged { tenant_id: String, skill_id: String },
    KitChanged { tenant_id: String, kit_id: String },
    RoomChanged { room_id: String },
}

pub trait MetadataStore: Send + Sync {
    fn insert_skill(&self, rec: &SkillRecord) -> Result<(), String>;
    fn list_skills(&self, q: &SkillQuery) -> Result<Vec<SkillRecord>, String>;
    fn get_skill(&self, tenant_id: &str, id: &str) -> Result<Option<SkillRecord>, String>;
    fn update_skill_status(&self, tenant_id: &str, id: &str, status: SkillStatus, updated_ms: i64) -> Result<Option<SkillRecord>, String>;
    fn increment_downloads(&self, tenant_id: &str, id: &str) -> Result<(), String>;
    fn delete_skill(&self, tenant_id: &str, id: &str) -> Result<Option<SkillRecord>, String>;

    fn insert_kit(&self, rec: &KitRecord) -> Result<(), String>;
    fn list_kits(&self, q: &KitQuery) -> Result<Vec<KitRecord>, String>;
    fn get_kit(&self, tenant_id: &str, id: &str) -> Result<Option<KitRecord>, String>;
    fn update_kit_status(&self, tenant_id: &str, id: &str, status: SkillStatus, updated_ms: i64) -> Result<Option<KitRecord>, String>;
    fn increment_kit_downloads(&self, tenant_id: &str, id: &str) -> Result<(), String>;
    fn delete_kit(&self, tenant_id: &str, id: &str) -> Result<Option<KitRecord>, String>;
}

pub trait BlobStore: Send + Sync {
    fn put(&self, tenant_id: &str, id: &str, bytes: &[u8]) -> Result<String, String>;
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

pub trait RoomBus: Send + Sync {
    fn publish(&self, event: BusEvent);
    fn subscribe(&self) -> broadcast::Receiver<BusEvent>;
}

/// Cài đặt SQLite cục bộ (WAL + `busy_timeout=5000` + FTS5) — 0 dịch vụ phụ cho VPS nhỏ & on-prem.
pub struct SqliteMetadataStore {
    conn: Mutex<Connection>,
}

impl SqliteMetadataStore {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(p) = db_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(db_path).map_err(|e| format!("Không mở được SQLite: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS skills (
                 id TEXT PRIMARY KEY,
                 tenant_id TEXT NOT NULL DEFAULT 'default',
                 name TEXT NOT NULL,
                 description TEXT NOT NULL DEFAULT '',
                 skill_group TEXT NOT NULL DEFAULT '',
                 version TEXT NOT NULL DEFAULT '1.0.0',
                 author TEXT NOT NULL DEFAULT '',
                 status TEXT NOT NULL DEFAULT 'community',
                 risks_json TEXT NOT NULL DEFAULT '[]',
                 blob_key TEXT NOT NULL,
                 sha256 TEXT NOT NULL,
                 bytes INTEGER NOT NULL,
                 downloads INTEGER NOT NULL DEFAULT 0,
                 created_ms INTEGER NOT NULL,
                 updated_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_skills_tenant_status ON skills(tenant_id, status, updated_ms DESC);
             CREATE VIRTUAL TABLE IF NOT EXISTS skills_fts USING fts5(
                 skill_id UNINDEXED,
                 tenant_id UNINDEXED,
                 name,
                 description,
                 skill_group
             );
             CREATE TABLE IF NOT EXISTS kits (
                 id TEXT PRIMARY KEY,
                 tenant_id TEXT NOT NULL DEFAULT 'default',
                 name TEXT NOT NULL,
                 description TEXT NOT NULL DEFAULT '',
                 author TEXT NOT NULL DEFAULT '',
                 version TEXT NOT NULL DEFAULT '1.0.0',
                 colors_json TEXT NOT NULL DEFAULT '[]',
                 fonts_json TEXT NOT NULL DEFAULT '[]',
                 skill_count INTEGER NOT NULL DEFAULT 0,
                 vault_count INTEGER NOT NULL DEFAULT 0,
                 style_files_json TEXT NOT NULL DEFAULT '[]',
                 status TEXT NOT NULL DEFAULT 'community',
                 risks_json TEXT NOT NULL DEFAULT '[]',
                 blob_key TEXT NOT NULL,
                 sha256 TEXT NOT NULL,
                 bytes INTEGER NOT NULL,
                 downloads INTEGER NOT NULL DEFAULT 0,
                 created_ms INTEGER NOT NULL,
                 updated_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_kits_tenant_status ON kits(tenant_id, status, updated_ms DESC);
             CREATE VIRTUAL TABLE IF NOT EXISTS kits_fts USING fts5(
                 kit_id UNINDEXED,
                 tenant_id UNINDEXED,
                 name,
                 description,
                 author
             );",
        )
        .map_err(|e| format!("Lỗi khởi tạo schema SQLite: {e}"))?;
        Ok(Self { conn: Mutex::new(conn) })
    }
}

fn fts_match_expr(raw: &str) -> Option<String> {
    let toks: Vec<String> = raw
        .split_whitespace()
        .map(|w| w.replace('"', "").trim().to_string())
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!toks.is_empty()).then(|| toks.join(" "))
}

fn row_to_skill(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkillRecord> {
    let risks_raw: String = row.get(8)?;
    let risks: Vec<RiskFlag> = serde_json::from_str(&risks_raw).unwrap_or_default();
    let status_s: String = row.get(7)?;
    Ok(SkillRecord {
        id: row.get(0)?,
        tenant_id: row.get(1)?,
        name: row.get(2)?,
        description: row.get(3)?,
        group: row.get(4)?,
        version: row.get(5)?,
        author: row.get(6)?,
        status: SkillStatus::from_db(&status_s),
        risks,
        blob_key: row.get(9)?,
        sha256: row.get(10)?,
        bytes: row.get::<_, i64>(11)?.max(0) as usize,
        downloads: row.get::<_, i64>(12)?.max(0) as u64,
        created_ms: row.get(13)?,
        updated_ms: row.get(14)?,
    })
}

impl MetadataStore for SqliteMetadataStore {
    fn insert_skill(&self, rec: &SkillRecord) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let risks_json = serde_json::to_string(&rec.risks).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO skills (id, tenant_id, name, description, skill_group, version, author, status, risks_json, blob_key, sha256, bytes, downloads, created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                rec.id,
                rec.tenant_id,
                rec.name,
                rec.description,
                rec.group,
                rec.version,
                rec.author,
                rec.status.as_str(),
                risks_json,
                rec.blob_key,
                rec.sha256,
                rec.bytes as i64,
                rec.downloads as i64,
                rec.created_ms,
                rec.updated_ms,
            ],
        )
        .map_err(|e| format!("Lỗi lưu skill: {e}"))?;
        conn.execute(
            "INSERT INTO skills_fts (skill_id, tenant_id, name, description, skill_group) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rec.id, rec.tenant_id, rec.name, rec.description, rec.group],
        )
        .map_err(|e| format!("Lỗi lập chỉ mục FTS5: {e}"))?;
        Ok(())
    }

    fn list_skills(&self, q: &SkillQuery) -> Result<Vec<SkillRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let limit = q.limit.clamp(1, 200) as i64;
        let tenant = if q.tenant_id.trim().is_empty() { "default" } else { q.tenant_id.trim() };
        let fts = q.search.as_deref().and_then(fts_match_expr);

        let mut sql = String::from(
            "SELECT s.id, s.tenant_id, s.name, s.description, s.skill_group, s.version, s.author, s.status, s.risks_json, s.blob_key, s.sha256, s.bytes, s.downloads, s.created_ms, s.updated_ms
             FROM skills s ",
        );
        let mut binds: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(expr) = fts {
            sql.push_str("INNER JOIN skills_fts f ON f.skill_id = s.id AND f.tenant_id = s.tenant_id WHERE s.tenant_id = ? AND skills_fts MATCH ? ");
            binds.push(tenant.to_string().into());
            binds.push(expr.into());
        } else {
            sql.push_str("WHERE s.tenant_id = ? ");
            binds.push(tenant.to_string().into());
        }
        if let Some(st) = q.status {
            sql.push_str("AND s.status = ? ");
            binds.push(st.as_str().to_string().into());
        } else if !q.include_unlisted {
            sql.push_str("AND s.status IN ('approved', 'community') ");
        }
        if let Some(grp) = q.group.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            sql.push_str("AND s.skill_group = ? ");
            binds.push(grp.to_string().into());
        }
        sql.push_str("ORDER BY s.updated_ms DESC LIMIT ?");
        binds.push(limit.into());

        let mut stmt = conn.prepare(&sql).map_err(|e| format!("Lỗi truy vấn skill: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(binds), row_to_skill)
            .map_err(|e| format!("Lỗi đọc danh sách skill: {e}"))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    fn get_skill(&self, tenant_id: &str, id: &str) -> Result<Option<SkillRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        conn.query_row(
            "SELECT id, tenant_id, name, description, skill_group, version, author, status, risks_json, blob_key, sha256, bytes, downloads, created_ms, updated_ms
             FROM skills WHERE tenant_id = ?1 AND id = ?2",
            params![tenant, id],
            row_to_skill,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    fn update_skill_status(&self, tenant_id: &str, id: &str, status: SkillStatus, updated_ms: i64) -> Result<Option<SkillRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        let changed = conn
            .execute(
                "UPDATE skills SET status = ?1, updated_ms = ?2 WHERE tenant_id = ?3 AND id = ?4",
                params![status.as_str(), updated_ms, tenant, id],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Ok(None);
        }
        drop(conn);
        self.get_skill(tenant, id)
    }

    fn increment_downloads(&self, tenant_id: &str, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        conn.execute(
            "UPDATE skills SET downloads = downloads + 1 WHERE tenant_id = ?1 AND id = ?2",
            params![tenant, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn delete_skill(&self, tenant_id: &str, id: &str) -> Result<Option<SkillRecord>, String> {
        let existing = self.get_skill(tenant_id, id)?;
        let Some(rec) = existing else { return Ok(None) };
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM skills_fts WHERE tenant_id = ?1 AND skill_id = ?2", params![rec.tenant_id, rec.id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM skills WHERE tenant_id = ?1 AND id = ?2", params![rec.tenant_id, rec.id]).map_err(|e| e.to_string())?;
        Ok(Some(rec))
    }

    fn insert_kit(&self, rec: &KitRecord) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let colors_json = serde_json::to_string(&rec.colors).unwrap_or_else(|_| "[]".into());
        let fonts_json = serde_json::to_string(&rec.fonts).unwrap_or_else(|_| "[]".into());
        let style_files_json = serde_json::to_string(&rec.style_files).unwrap_or_else(|_| "[]".into());
        let risks_json = serde_json::to_string(&rec.risks).unwrap_or_else(|_| "[]".into());
        conn.execute(
            "INSERT INTO kits (id, tenant_id, name, description, author, version, colors_json, fonts_json, skill_count, vault_count, style_files_json, status, risks_json, blob_key, sha256, bytes, downloads, created_ms, updated_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
            params![
                rec.id, rec.tenant_id, rec.name, rec.description, rec.author, rec.version,
                colors_json, fonts_json, rec.skill_count as i64, rec.vault_count as i64, style_files_json,
                rec.status.as_str(), risks_json, rec.blob_key, rec.sha256, rec.bytes as i64,
                rec.downloads as i64, rec.created_ms, rec.updated_ms,
            ],
        )
        .map_err(|e| format!("Lỗi lưu Brand Kit: {e}"))?;
        conn.execute(
            "INSERT INTO kits_fts (kit_id, tenant_id, name, description, author) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rec.id, rec.tenant_id, rec.name, rec.description, rec.author],
        )
        .map_err(|e| format!("Lỗi lập chỉ mục FTS5 Brand Kit: {e}"))?;
        Ok(())
    }

    fn list_kits(&self, q: &KitQuery) -> Result<Vec<KitRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let limit = q.limit.clamp(1, 200) as i64;
        let tenant = if q.tenant_id.trim().is_empty() { "default" } else { q.tenant_id.trim() };
        let fts = q.search.as_deref().and_then(fts_match_expr);
        let mut sql = String::from(
            "SELECT k.id, k.tenant_id, k.name, k.description, k.author, k.version, k.colors_json, k.fonts_json, k.skill_count, k.vault_count, k.style_files_json, k.status, k.risks_json, k.blob_key, k.sha256, k.bytes, k.downloads, k.created_ms, k.updated_ms
             FROM kits k ",
        );
        let mut binds: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(expr) = fts {
            sql.push_str("INNER JOIN kits_fts f ON f.kit_id = k.id AND f.tenant_id = k.tenant_id WHERE k.tenant_id = ? AND kits_fts MATCH ? ");
            binds.push(tenant.to_string().into());
            binds.push(expr.into());
        } else {
            sql.push_str("WHERE k.tenant_id = ? ");
            binds.push(tenant.to_string().into());
        }
        if let Some(st) = q.status {
            sql.push_str("AND k.status = ? ");
            binds.push(st.as_str().to_string().into());
        } else if !q.include_unlisted {
            sql.push_str("AND k.status IN ('approved', 'community') ");
        }
        sql.push_str("ORDER BY k.updated_ms DESC LIMIT ?");
        binds.push(limit.into());

        let mut stmt = conn.prepare(&sql).map_err(|e| format!("Lỗi truy vấn Brand Kit: {e}"))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(binds), row_to_kit).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    fn get_kit(&self, tenant_id: &str, id: &str) -> Result<Option<KitRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        conn.query_row(
            "SELECT id, tenant_id, name, description, author, version, colors_json, fonts_json, skill_count, vault_count, style_files_json, status, risks_json, blob_key, sha256, bytes, downloads, created_ms, updated_ms
             FROM kits WHERE tenant_id = ?1 AND id = ?2",
            params![tenant, id],
            row_to_kit,
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    fn update_kit_status(&self, tenant_id: &str, id: &str, status: SkillStatus, updated_ms: i64) -> Result<Option<KitRecord>, String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        let changed = conn
            .execute(
                "UPDATE kits SET status = ?1, updated_ms = ?2 WHERE tenant_id = ?3 AND id = ?4",
                params![status.as_str(), updated_ms, tenant, id],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Ok(None);
        }
        drop(conn);
        self.get_kit(tenant, id)
    }

    fn increment_kit_downloads(&self, tenant_id: &str, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().unwrap();
        let tenant = if tenant_id.trim().is_empty() { "default" } else { tenant_id.trim() };
        conn.execute("UPDATE kits SET downloads = downloads + 1 WHERE tenant_id = ?1 AND id = ?2", params![tenant, id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn delete_kit(&self, tenant_id: &str, id: &str) -> Result<Option<KitRecord>, String> {
        let existing = self.get_kit(tenant_id, id)?;
        let Some(rec) = existing else { return Ok(None) };
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM kits_fts WHERE tenant_id = ?1 AND kit_id = ?2", params![rec.tenant_id, rec.id]).map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM kits WHERE tenant_id = ?1 AND id = ?2", params![rec.tenant_id, rec.id]).map_err(|e| e.to_string())?;
        Ok(Some(rec))
    }
}

fn row_to_kit(row: &rusqlite::Row<'_>) -> rusqlite::Result<KitRecord> {
    let colors: Vec<String> = serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or_default();
    let fonts: Vec<String> = serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default();
    let style_files: Vec<String> = serde_json::from_str(&row.get::<_, String>(10)?).unwrap_or_default();
    let status_s: String = row.get(11)?;
    let risks: Vec<RiskFlag> = serde_json::from_str(&row.get::<_, String>(12)?).unwrap_or_default();
    Ok(KitRecord {
        id: row.get(0)?,
        tenant_id: row.get(1)?,
        name: row.get(2)?,
        description: row.get(3)?,
        author: row.get(4)?,
        version: row.get(5)?,
        colors,
        fonts,
        skill_count: row.get::<_, i64>(8)?.max(0) as usize,
        vault_count: row.get::<_, i64>(9)?.max(0) as usize,
        style_files,
        status: SkillStatus::from_db(&status_s),
        risks,
        blob_key: row.get(13)?,
        sha256: row.get(14)?,
        bytes: row.get::<_, i64>(15)?.max(0) as usize,
        downloads: row.get::<_, i64>(16)?.max(0) as u64,
        created_ms: row.get(17)?,
        updated_ms: row.get(18)?,
    })
}

/// Lưu gói `.skill` sạch trên đĩa cục bộ (`<data_dir>/blobs/<tenant>/<id>.skill`).
pub struct LocalBlobStore {
    root: PathBuf,
}

impl LocalBlobStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn resolve_safe(&self, key: &str) -> Option<PathBuf> {
        let norm = key.replace('\\', "/");
        if norm.is_empty() || norm.starts_with('/') || norm.contains(':') {
            return None;
        }
        let mut out = self.root.clone();
        for c in Path::new(&norm).components() {
            match c {
                Component::Normal(s) => out.push(s),
                _ => return None,
            }
        }
        Some(out)
    }
}

fn sanitize_tenant(t: &str) -> String {
    let clean: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(40).collect();
    if clean.is_empty() { "default".into() } else { clean.to_ascii_lowercase() }
}

impl BlobStore for LocalBlobStore {
    fn put(&self, tenant_id: &str, id: &str, bytes: &[u8]) -> Result<String, String> {
        let t = sanitize_tenant(tenant_id);
        let safe_id: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
        let key = format!("{t}/{safe_id}.skill");
        let full = self.resolve_safe(&key).ok_or("Khoá blob không hợp lệ.")?;
        if let Some(p) = full.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&full, bytes).map_err(|e| e.to_string())?;
        Ok(key)
    }

    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(full) = self.resolve_safe(key) else {
            return Err("Khoá blob không hợp lệ.".into());
        };
        if !full.is_file() {
            return Ok(None);
        }
        std::fs::read(&full).map(Some).map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        if let Some(full) = self.resolve_safe(key) {
            if full.is_file() {
                let _ = std::fs::remove_file(&full);
            }
        }
        Ok(())
    }
}

/// Bus sự kiện trong bộ nhớ (đổi sang Redis/NATS ở GĐ 3c mà không sửa route).
pub struct InMemoryRoomBus {
    tx: broadcast::Sender<BusEvent>,
}

impl InMemoryRoomBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(16));
        Self { tx }
    }
}

impl RoomBus for InMemoryRoomBus {
    fn publish(&self, event: BusEvent) {
        let _ = self.tx.send(event);
    }

    fn subscribe(&self) -> broadcast::Receiver<BusEvent> {
        self.tx.subscribe()
    }
}
