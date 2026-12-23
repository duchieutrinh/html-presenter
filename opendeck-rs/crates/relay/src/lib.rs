//! Máy chủ phòng OpenDeck.
//!
//! - Quản trị (token quản trị): tạo, liệt kê, mở/khoá, đặt hạn, xoá phòng; trang `/admin`.
//! - Mỗi phòng: mã 6 ký tự, khoá riêng (app dùng để nối vào và tự mở/khoá phòng của mình),
//!   link khán giả cố định `/j/<mã>`, QR do máy chủ vẽ `/api/rooms/<mã>/qr.svg`.
//! - App nối WebSocket `/api/rooms/<mã>/host?key=…`; điện thoại vào `/r/<mã>/…`,
//!   máy chủ chuyển từng yêu cầu qua WebSocket và trả lời theo luồng (chạy cả SSE).
//! - Phòng khoá / hết hạn / app chưa nối: điện thoại thấy trang báo rõ ràng.

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{any, delete, get, patch, put};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use remote::relay::{hop_header, Frame, B64};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

pub mod collab;
pub mod security;
pub mod store;

use collab::{SqliteSyncEngine, SyncEngine};
use remote::collab::{ClientCollabCmd, SlideEvent};
use store::{BlobStore, BusEvent, InMemoryRoomBus, KitQuery, KitRecord, LocalBlobStore, MetadataStore, RoomBus, SkillQuery, SkillRecord, SkillStatus, SqliteMetadataStore};

const ADMIN_HTML: &str = include_str!("../assets/admin.html");
const ID_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const BODY_LIMIT: usize = 256 * 1024;
const SKILL_BODY_LIMIT: usize = 8 * 1024 * 1024;
const KIT_BODY_LIMIT: usize = 32 * 1024 * 1024;
/// coi là "đang xem" nếu điện thoại gọi trong khoảng này
const VIEWER_WINDOW_MS: i64 = 45_000;

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    /// token quản trị (Bearer); rỗng = tắt quản trị
    pub admin_token: String,
    /// gốc công khai, vd `https://relay.example.com`; None thì đoán từ Host / X-Forwarded-*
    pub public: Option<String>,
    /// `false` (team nội bộ): skill mới có trạng thái `community`.
    /// `true` (cộng đồng / on-prem): skill mới vào `pending_review` chờ Admin duyệt.
    pub require_skill_approval: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Room {
    id: String,
    name: String,
    key: String,
    enabled: bool,
    created_ms: i64,
    expires_ms: Option<i64>,
}

impl Room {
    fn active(&self, now: i64) -> bool { self.enabled && self.expires_ms.is_none_or(|e| now < e) }
}

struct HostConn {
    out: mpsc::UnboundedSender<Frame>,
    pending: Mutex<HashMap<u64, mpsc::UnboundedSender<Frame>>>,
    code: Mutex<String>,
}

pub struct Relay {
    cfg: Config,
    rooms: Mutex<HashMap<String, Room>>,
    hosts: Mutex<HashMap<String, Arc<HostConn>>>,
    seen: Mutex<HashMap<String, HashMap<String, i64>>>,
    next: AtomicU64,
    pub meta: Arc<dyn MetadataStore>,
    pub blobs: Arc<dyn BlobStore>,
    pub bus: Arc<dyn RoomBus>,
    pub collab: Arc<dyn SyncEngine>,
}

pub fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

impl Relay {
    pub fn new(cfg: Config) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&cfg.data_dir);
        let rooms = std::fs::read(cfg.data_dir.join("rooms.json")).ok()
            .and_then(|b| serde_json::from_slice::<Vec<Room>>(&b).ok()).unwrap_or_default()
            .into_iter().map(|r| (r.id.clone(), r)).collect();
        let meta: Arc<dyn MetadataStore> = Arc::new(
            SqliteMetadataStore::open(&cfg.data_dir.join("hub.db"))
                .expect("Không khởi tạo được cơ sở dữ liệu Skill Hub SQLite"),
        );
        let blobs: Arc<dyn BlobStore> = Arc::new(LocalBlobStore::new(cfg.data_dir.join("blobs")));
        let bus: Arc<dyn RoomBus> = Arc::new(InMemoryRoomBus::new(128));
        let collab: Arc<dyn SyncEngine> = Arc::new(
            SqliteSyncEngine::open(&cfg.data_dir.join("collab.db"))
                .expect("Không khởi tạo được cơ sở dữ liệu cộng tác SQLite"),
        );
        Arc::new(Relay {
            cfg,
            rooms: Mutex::new(rooms),
            hosts: Default::default(),
            seen: Default::default(),
            next: AtomicU64::new(1),
            meta,
            blobs,
            bus,
            collab,
        })
    }

    fn save(&self) {
        let list: Vec<Room> = self.rooms.lock().unwrap().values().cloned().collect();
        let _ = std::fs::create_dir_all(&self.cfg.data_dir);
        let tmp = self.cfg.data_dir.join("rooms.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&list).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(tmp, self.cfg.data_dir.join("rooms.json"));
        }
    }

    fn base(&self, h: &HeaderMap) -> String {
        if let Some(p) = &self.cfg.public { return p.trim_end_matches('/').to_string() }
        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(|s| s.split(',').next().unwrap_or("").trim().to_string()).filter(|s| !s.is_empty());
        let host = get("x-forwarded-host").or_else(|| get("host")).unwrap_or_else(|| "localhost".into());
        let proto = get("x-forwarded-proto").unwrap_or_else(|| "http".into());
        format!("{proto}://{host}")
    }

    fn viewers(&self, id: &str) -> usize {
        let now = now_ms();
        let mut seen = self.seen.lock().unwrap();
        let Some(m) = seen.get_mut(id) else { return 0 };
        m.retain(|_, t| now - *t < VIEWER_WINDOW_MS);
        m.len()
    }

    fn view(&self, r: &Room, h: &HeaderMap, with_key: bool) -> Value {
        let b = self.base(h);
        json!({
            "id": r.id, "name": r.name, "enabled": r.enabled, "active": r.active(now_ms()),
            "createdMs": r.created_ms, "expiresMs": r.expires_ms,
            "hostOnline": self.hosts.lock().unwrap().contains_key(&r.id),
            "viewers": self.viewers(&r.id),
            "joinUrl": format!("{b}/j/{}", r.id), "roomBase": format!("{b}/r/{}", r.id),
            "qrUrl": format!("{b}/api/rooms/{}/qr.svg", r.id),
            "key": if with_key { Some(r.key.clone()) } else { None },
        })
    }

    fn is_admin(&self, h: &HeaderMap) -> bool {
        !self.cfg.admin_token.is_empty() && bearer(h).as_deref() == Some(self.cfg.admin_token.as_str())
    }
}

fn bearer(h: &HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(|s| s.trim().to_string())
}

fn err(s: StatusCode, msg: &str) -> Response { (s, Json(json!({ "error": msg }))).into_response() }

fn new_id(taken: &HashMap<String, Room>) -> String {
    let mut rng = rand::thread_rng();
    loop {
        let id: String = (0..6).map(|_| ID_CHARS[rng.gen_range(0..ID_CHARS.len())] as char).collect();
        if !taken.contains_key(&id) { return id }
    }
}

fn hex(n: usize) -> String { let mut rng = rand::thread_rng(); (0..n).map(|_| format!("{:02x}", rng.gen::<u8>())).collect() }

/// Đọc hạn dùng (giờ) từ JSON: số → hạn mới; null → bỏ hạn; không có → giữ nguyên (None).
fn ttl(v: &Value) -> Option<Option<i64>> {
    match v.get("ttlHours") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(x) => x.as_f64().filter(|h| *h > 0.0).map(|h| Some(now_ms() + (h * 3_600_000.0) as i64)),
    }
}

pub fn router(r: Arc<Relay>) -> Router {
    let skills_route = Router::new()
        .route("/api/skills", get(list_skills).post(upload_skill))
        .layer(DefaultBodyLimit::max(SKILL_BODY_LIMIT));
    let kits_route = Router::new()
        .route("/api/kits", get(list_kits).post(upload_kit))
        .layer(DefaultBodyLimit::max(KIT_BODY_LIMIT));
    Router::new()
        .route("/", get(|| async { Redirect::temporary("/admin") }))
        .route("/health", get(|| async { "ok" }))
        .route("/admin", get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], ADMIN_HTML) }))
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}", get(get_room).patch(patch_room).delete(delete_room))
        .route("/api/rooms/{id}/qr.svg", get(room_qr))
        .route("/api/rooms/{id}/host", get(host_ws))
        .route("/api/rooms/{id}/collab", get(collab_snapshot))
        .route("/api/rooms/{id}/collab/locks", axum::routing::post(collab_acquire_lock))
        .route("/api/rooms/{id}/collab/locks/{slide}", delete(collab_release_lock))
        .route("/api/rooms/{id}/collab/locks/{slide}/request", axum::routing::post(collab_request_unlock))
        .route("/api/rooms/{id}/collab/comments", axum::routing::post(collab_add_comment))
        .route("/api/rooms/{id}/collab/comments/{cid}", patch(collab_resolve_comment))
        .route("/api/rooms/{id}/collab/brief", put(collab_update_brief))
        .route("/api/rooms/{id}/collab/ai-turns", axum::routing::post(collab_add_ai_turn))
        .route("/api/rooms/{id}/collab/crdt", axum::routing::post(collab_crdt_update))
        .route("/api/rooms/{id}/collab/ws", get(collab_ws))
        .merge(skills_route)
        .merge(kits_route)
        .route("/api/skills/{id}", get(get_skill).delete(delete_skill))
        .route("/api/skills/{id}/download", get(download_skill))
        .route("/api/skills/{id}/status", patch(patch_skill_status))
        .route("/api/kits/{id}", get(get_kit).delete(delete_kit))
        .route("/api/kits/{id}/download", get(download_kit))
        .route("/api/kits/{id}/status", patch(patch_kit_status))
        .route("/j/{id}", get(join))
        .route("/r/{id}", any(proxy_root))
        .route("/r/{id}/{*rest}", any(proxy))
        .with_state(r)
}

// ───────────────────── Skill Hub API (GĐ 2b) ─────────────────────

#[derive(Debug, Default, Deserialize)]
struct ListSkillsParams {
    q: Option<String>,
    status: Option<String>,
    group: Option<String>,
    tenant: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
struct TenantParam {
    tenant: Option<String>,
}

fn tenant_of(raw: Option<&str>) -> String {
    let clean: String = raw.unwrap_or("default").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(40).collect();
    if clean.is_empty() { "default".into() } else { clean.to_ascii_lowercase() }
}

async fn list_skills(State(r): State<Arc<Relay>>, h: HeaderMap, Query(p): Query<ListSkillsParams>) -> Response {
    let is_admin = r.is_admin(&h);
    let status = match p.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => match SkillStatus::parse_strict(s) {
            Some(st) => {
                if !is_admin && !st.is_public() {
                    return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để xem trạng thái này.");
                }
                Some(st)
            }
            None => return err(StatusCode::BAD_REQUEST, "Trạng thái không hợp lệ."),
        },
        None => None,
    };
    let q = SkillQuery {
        tenant_id: tenant_of(p.tenant.as_deref()),
        search: p.q,
        group: p.group,
        status,
        include_unlisted: is_admin,
        limit: p.limit.unwrap_or(50),
    };
    match r.meta.list_skills(&q) {
        Ok(list) => Json(list).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn upload_skill(State(r): State<Arc<Relay>>, h: HeaderMap, body: Bytes) -> Response {
    let ctype = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let (sanitized, author, tenant_id, over_name, over_desc, over_group, over_ver) = if ctype.contains("application/json") {
        let Ok(v) = serde_json::from_slice::<Value>(&body) else {
            return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.");
        };
        let author = v.get("author").and_then(Value::as_str).unwrap_or("").trim().chars().take(80).collect::<String>();
        let tenant_id = tenant_of(v.get("tenantId").or_else(|| v.get("tenant")).and_then(Value::as_str));
        let over_name = v.get("name").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let over_desc = v.get("description").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let over_group = v.get("group").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let over_ver = v.get("version").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);

        let san = if let Some(b64) = v.get("zipBase64").and_then(Value::as_str) {
            let Ok(raw) = B64.decode(b64.trim()) else {
                return err(StatusCode::BAD_REQUEST, "zipBase64 không hợp lệ.");
            };
            security::sanitize_and_repack_skill_zip(&raw)
        } else if let Some(md) = v.get("skillMd").and_then(Value::as_str) {
            security::pack_single_skill_md(md)
        } else {
            return err(StatusCode::BAD_REQUEST, "Cần zipBase64 hoặc skillMd.");
        };
        match san {
            Ok(s) => (s, author, tenant_id, over_name, over_desc, over_group, over_ver),
            Err(e) => return err(StatusCode::BAD_REQUEST, &e),
        }
    } else {
        let author = h.get("x-skill-author").and_then(|v| v.to_str().ok()).unwrap_or("").trim().chars().take(80).collect::<String>();
        let tenant_id = tenant_of(h.get("x-tenant-id").and_then(|v| v.to_str().ok()));
        match security::sanitize_and_repack_skill_zip(&body) {
            Ok(s) => (s, author, tenant_id, None, None, None, None),
            Err(e) => return err(StatusCode::BAD_REQUEST, &e),
        }
    };

    let id = uuid::Uuid::now_v7().to_string();
    let now = now_ms();
    let status = if r.cfg.require_skill_approval {
        SkillStatus::PendingReview
    } else {
        SkillStatus::Community
    };
    let blob_key = match r.blobs.put(&tenant_id, &id, &sanitized.clean_zip) {
        Ok(k) => k,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let rec = SkillRecord {
        id: id.clone(),
        tenant_id: tenant_id.clone(),
        name: over_name.unwrap_or(sanitized.name),
        description: over_desc.unwrap_or(sanitized.description),
        group: over_group.unwrap_or(sanitized.group),
        version: over_ver.unwrap_or(sanitized.version),
        author,
        status,
        risks: sanitized.risks,
        blob_key: blob_key.clone(),
        sha256: sanitized.sha256,
        bytes: sanitized.clean_zip.len(),
        downloads: 0,
        created_ms: now,
        updated_ms: now,
    };
    if let Err(e) = r.meta.insert_skill(&rec) {
        let _ = r.blobs.delete(&blob_key);
        return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    r.bus.publish(BusEvent::SkillChanged { tenant_id, skill_id: id });
    (StatusCode::CREATED, Json(rec)).into_response()
}

async fn get_skill(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.get_skill(&tenant, &id) {
        Ok(Some(rec)) if rec.status.is_public() || r.is_admin(&h) => Json(rec).into_response(),
        Ok(Some(_)) => err(StatusCode::NOT_FOUND, "Kỹ năng chưa được duyệt công khai."),
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy kỹ năng."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn download_skill(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    let tenant = tenant_of(t.tenant.as_deref());
    let rec = match r.meta.get_skill(&tenant, &id) {
        Ok(Some(rec)) if rec.status.is_public() || r.is_admin(&h) => rec,
        Ok(Some(_)) => return err(StatusCode::NOT_FOUND, "Kỹ năng chưa được duyệt công khai."),
        Ok(None) => return err(StatusCode::NOT_FOUND, "Không tìm thấy kỹ năng."),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let bytes = match r.blobs.get(&rec.blob_key) {
        Ok(Some(b)) => b,
        Ok(None) => return err(StatusCode::NOT_FOUND, "Không thấy gói dữ liệu kỹ năng."),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let _ = r.meta.increment_downloads(&tenant, &id);
    let fname = format!("{}.skill", security::safe_filename_slug(&rec.name));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{fname}\""))
        .header("x-skill-sha256", rec.sha256)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi tạo phản hồi tải về."))
}

async fn patch_skill_status(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>, body: Bytes) -> Response {
    if !r.is_admin(&h) {
        return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để duyệt kỹ năng.");
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let Some(st_raw) = v.get("status").and_then(Value::as_str) else {
        return err(StatusCode::BAD_REQUEST, "Thiếu trường status.");
    };
    let Some(status) = SkillStatus::parse_strict(st_raw) else {
        return err(StatusCode::BAD_REQUEST, "Trạng thái phải là: draft, pending_review, approved, community, rejected.");
    };
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.update_skill_status(&tenant, &id, status, now_ms()) {
        Ok(Some(rec)) => {
            r.bus.publish(BusEvent::SkillChanged { tenant_id: tenant, skill_id: id });
            Json(rec).into_response()
        }
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy kỹ năng."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn delete_skill(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    if !r.is_admin(&h) {
        return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để xoá kỹ năng.");
    }
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.delete_skill(&tenant, &id) {
        Ok(Some(rec)) => {
            let _ = r.blobs.delete(&rec.blob_key);
            r.bus.publish(BusEvent::SkillChanged { tenant_id: tenant, skill_id: id });
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy kỹ năng."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

// ───────────────────── Brand Kits API (.odkit, GĐ 3a) ─────────────────────

async fn list_kits(State(r): State<Arc<Relay>>, h: HeaderMap, Query(p): Query<ListSkillsParams>) -> Response {
    let is_admin = r.is_admin(&h);
    let status = match p.status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => match SkillStatus::parse_strict(s) {
            Some(st) => {
                if !is_admin && !st.is_public() {
                    return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để xem trạng thái này.");
                }
                Some(st)
            }
            None => return err(StatusCode::BAD_REQUEST, "Trạng thái không hợp lệ."),
        },
        None => None,
    };
    let q = KitQuery {
        tenant_id: tenant_of(p.tenant.as_deref()),
        search: p.q,
        status,
        include_unlisted: is_admin,
        limit: p.limit.unwrap_or(50),
    };
    match r.meta.list_kits(&q) {
        Ok(list) => Json(list).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn upload_kit(State(r): State<Arc<Relay>>, h: HeaderMap, body: Bytes) -> Response {
    let tenant_id = tenant_of(h.get("x-tenant-id").and_then(|v| v.to_str().ok()));
    let sanitized = match security::sanitize_and_repack_odkit_zip(&body) {
        Ok(s) => s,
        Err(e) => return err(StatusCode::BAD_REQUEST, &e),
    };
    let id = uuid::Uuid::now_v7().to_string();
    let now = now_ms();
    let status = if r.cfg.require_skill_approval {
        SkillStatus::PendingReview
    } else {
        SkillStatus::Community
    };
    let blob_key = match r.blobs.put(&tenant_id, &format!("kit-{id}"), &sanitized.clean_zip) {
        Ok(k) => k,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let rec = KitRecord {
        id: id.clone(),
        tenant_id: tenant_id.clone(),
        name: sanitized.name,
        description: sanitized.description,
        author: sanitized.author,
        version: sanitized.version,
        colors: sanitized.colors,
        fonts: sanitized.fonts,
        skill_count: sanitized.skill_count,
        vault_count: sanitized.vault_count,
        style_files: sanitized.style_files,
        status,
        risks: sanitized.risks,
        blob_key: blob_key.clone(),
        sha256: sanitized.sha256,
        bytes: sanitized.clean_zip.len(),
        downloads: 0,
        created_ms: now,
        updated_ms: now,
    };
    if let Err(e) = r.meta.insert_kit(&rec) {
        let _ = r.blobs.delete(&blob_key);
        return err(StatusCode::INTERNAL_SERVER_ERROR, &e);
    }
    r.bus.publish(BusEvent::KitChanged { tenant_id, kit_id: id });
    (StatusCode::CREATED, Json(rec)).into_response()
}

async fn get_kit(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.get_kit(&tenant, &id) {
        Ok(Some(rec)) if rec.status.is_public() || r.is_admin(&h) => Json(rec).into_response(),
        Ok(Some(_)) => err(StatusCode::NOT_FOUND, "Brand Kit chưa được duyệt công khai."),
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy Brand Kit."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn download_kit(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    let tenant = tenant_of(t.tenant.as_deref());
    let rec = match r.meta.get_kit(&tenant, &id) {
        Ok(Some(rec)) if rec.status.is_public() || r.is_admin(&h) => rec,
        Ok(Some(_)) => return err(StatusCode::NOT_FOUND, "Brand Kit chưa được duyệt công khai."),
        Ok(None) => return err(StatusCode::NOT_FOUND, "Không tìm thấy Brand Kit."),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let bytes = match r.blobs.get(&rec.blob_key) {
        Ok(Some(b)) => b,
        Ok(None) => return err(StatusCode::NOT_FOUND, "Không thấy gói dữ liệu Brand Kit."),
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let _ = r.meta.increment_kit_downloads(&tenant, &id);
    let fname = format!("{}.odkit", security::safe_filename_slug(&rec.name));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{fname}\""))
        .header("x-kit-sha256", rec.sha256)
        .body(Body::from(bytes))
        .unwrap_or_else(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "Lỗi tạo phản hồi tải về."))
}

async fn patch_kit_status(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>, body: Bytes) -> Response {
    if !r.is_admin(&h) {
        return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để duyệt Brand Kit.");
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let Some(st_raw) = v.get("status").and_then(Value::as_str) else {
        return err(StatusCode::BAD_REQUEST, "Thiếu trường status.");
    };
    let Some(status) = SkillStatus::parse_strict(st_raw) else {
        return err(StatusCode::BAD_REQUEST, "Trạng thái không hợp lệ.");
    };
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.update_kit_status(&tenant, &id, status, now_ms()) {
        Ok(Some(rec)) => {
            r.bus.publish(BusEvent::KitChanged { tenant_id: tenant, kit_id: id });
            Json(rec).into_response()
        }
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy Brand Kit."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn delete_kit(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, Query(t): Query<TenantParam>) -> Response {
    if !r.is_admin(&h) {
        return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để xoá Brand Kit.");
    }
    let tenant = tenant_of(t.tenant.as_deref());
    match r.meta.delete_kit(&tenant, &id) {
        Ok(Some(rec)) => {
            let _ = r.blobs.delete(&rec.blob_key);
            r.bus.publish(BusEvent::KitChanged { tenant_id: tenant, kit_id: id });
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy Brand Kit."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn list_rooms(State(r): State<Arc<Relay>>, h: HeaderMap) -> Response {
    if !r.is_admin(&h) { return err(StatusCode::UNAUTHORIZED, "Cần token quản trị.") }
    let mut list: Vec<Room> = r.rooms.lock().unwrap().values().cloned().collect();
    list.sort_by_key(|x| -x.created_ms);
    Json(list.iter().map(|x| r.view(x, &h, true)).collect::<Vec<_>>()).into_response()
}

async fn create_room(State(r): State<Arc<Relay>>, h: HeaderMap, body: Bytes) -> Response {
    if !r.is_admin(&h) { return err(StatusCode::UNAUTHORIZED, "Cần token quản trị để tạo phòng.") }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let name: String = v.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(80).collect();
    let room = {
        let mut rooms = r.rooms.lock().unwrap();
        let id = new_id(&rooms);
        let room = Room { name: if name.is_empty() { format!("Phòng {id}") } else { name }, id: id.clone(), key: hex(16),
            enabled: v.get("enabled").and_then(Value::as_bool).unwrap_or(true), created_ms: now_ms(), expires_ms: ttl(&v).flatten() };
        rooms.insert(id, room.clone());
        room
    };
    r.save();
    (StatusCode::CREATED, Json(r.view(&room, &h, true))).into_response()
}

/// Quản trị, hoặc đúng khoá của phòng.
fn room_auth(r: &Relay, h: &HeaderMap, id: &str) -> Result<Room, Response> {
    let Some(room) = r.rooms.lock().unwrap().get(id).cloned() else { return Err(err(StatusCode::NOT_FOUND, "Không có phòng này.")) };
    if r.is_admin(h) || bearer(h).as_deref() == Some(room.key.as_str()) { Ok(room) } else { Err(err(StatusCode::UNAUTHORIZED, "Sai khoá phòng.")) }
}

async fn get_room(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    match room_auth(&r, &h, &id) { Ok(room) => Json(r.view(&room, &h, r.is_admin(&h))).into_response(), Err(e) => e }
}

async fn patch_room(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let room = {
        let mut rooms = r.rooms.lock().unwrap();
        let Some(room) = rooms.get_mut(&id) else { return err(StatusCode::NOT_FOUND, "Không có phòng này.") };
        if let Some(b) = v.get("enabled").and_then(Value::as_bool) { room.enabled = b }
        if let Some(n) = v.get("name").and_then(Value::as_str) { let n: String = n.trim().chars().take(80).collect(); if !n.is_empty() { room.name = n } }
        if let Some(t) = ttl(&v) { room.expires_ms = t }
        room.clone()
    };
    r.save();
    Json(r.view(&room, &h, r.is_admin(&h))).into_response()
}

async fn delete_room(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    r.rooms.lock().unwrap().remove(&id);
    r.hosts.lock().unwrap().remove(&id);
    r.save();
    StatusCode::NO_CONTENT.into_response()
}

async fn room_qr(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if !r.rooms.lock().unwrap().contains_key(&id) { return err(StatusCode::NOT_FOUND, "Không có phòng này.") }
    let svg = remote::qr_svg(&format!("{}/j/{id}", r.base(&h)));
    ([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "no-cache")], svg).into_response()
}

/// Trang báo cho điện thoại (phòng khoá, hết hạn, chưa có người trình bày…).
fn page(status: StatusCode, title: &str, msg: &str, retry: bool) -> Response {
    let refresh = if retry { r#"<meta http-equiv="refresh" content="5">"# } else { "" };
    let body = format!(r##"<!doctype html><html lang="vi"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">{refresh}<meta name="theme-color" content="#0f172a"><title>{title} · OpenDeck</title>
<style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#0f172a;color:#e2e8f0;font:16px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif}}.c{{max-width:340px;margin:24px;padding:28px 24px;border-radius:20px;background:#111c33;border:1px solid #1e293b;text-align:center}}.i{{width:56px;height:56px;margin:0 auto 14px;border-radius:16px;background:#1e293b;display:flex;align-items:center;justify-content:center;font-size:26px}}h1{{margin:0 0 6px;font-size:19px;color:#fff}}p{{margin:0;color:#94a3b8;font-size:14.5px}}small{{display:block;margin-top:16px;color:#64748b;font-size:12px}}</style></head>
<body><div class="c"><div class="i">{icon}</div><h1>{title}</h1><p>{msg}</p>{hint}</div></body></html>"##,
        icon = if retry { "⏳" } else { "🔒" },
        hint = if retry { "<small>Trang tự thử lại sau vài giây.</small>" } else { "" });
    let mut res = (status, body).into_response();
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Kiểm tra phòng mở được; trả về kết nối của app.
fn gate(r: &Relay, id: &str) -> Result<Arc<HostConn>, Response> {
    let Some(room) = r.rooms.lock().unwrap().get(id).cloned() else {
        return Err(page(StatusCode::NOT_FOUND, "Không tìm thấy phòng", "Mã phòng không đúng hoặc phòng đã bị xoá.", false));
    };
    if !room.enabled { return Err(page(StatusCode::FORBIDDEN, "Phòng đang khoá", "Người trình bày chưa mở phòng này. Hãy đợi và quét lại mã.", true)) }
    if !room.active(now_ms()) { return Err(page(StatusCode::GONE, "Phòng đã hết hạn", "Buổi trình chiếu này đã kết thúc.", false)) }
    r.hosts.lock().unwrap().get(id).cloned().ok_or_else(|| page(StatusCode::SERVICE_UNAVAILABLE, "Chưa bắt đầu", "Người trình bày chưa kết nối. Trang sẽ tự vào khi buổi chiếu bắt đầu.", true))
}

async fn join(State(r): State<Arc<Relay>>, Path(id): Path<String>) -> Response {
    let id = id.to_ascii_uppercase();
    let host = match gate(&r, &id) { Ok(h) => h, Err(e) => return e };
    let code = host.code.lock().unwrap().clone();
    Redirect::temporary(&format!("/r/{id}/watch?k={code}")).into_response()
}

async fn proxy_root(Path(id): Path<String>, uri: Uri) -> Response {
    // luôn có "/" cuối để đường dẫn tương đối của trang chạy đúng
    let q = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    Redirect::permanent(&format!("/r/{id}/{q}")).into_response()
}

/// Huỷ yêu cầu ở phía app khi điện thoại ngắt giữa chừng.
struct Pending { host: Arc<HostConn>, id: u64, done: bool }
impl Drop for Pending {
    fn drop(&mut self) {
        self.host.pending.lock().unwrap().remove(&self.id);
        if !self.done { let _ = self.host.out.send(Frame::Cancel { id: self.id }); }
    }
}

async fn proxy(State(r): State<Arc<Relay>>, Path((id, rest)): Path<(String, String)>, ConnectInfo(addr): ConnectInfo<SocketAddr>,
    method: Method, uri: Uri, h: HeaderMap, body: Bytes) -> Response {
    // PWA của phòng: mở lại luôn vào /j/<mã> (mã khán giả của app đổi mỗi lần mở)
    if rest == "manifest.webmanifest" && r.rooms.lock().unwrap().contains_key(&id) {
        let m = json!({ "name": "OpenDeck · Xem trình chiếu", "short_name": "OpenDeck", "display": "standalone",
            "start_url": format!("/j/{id}"), "scope": format!("/r/{id}/"), "background_color": "#0f172a", "theme_color": "#0f172a",
            "icons": [{ "src": format!("/r/{id}/app-icon.svg"), "sizes": "any", "type": "image/svg+xml", "purpose": "any maskable" }] });
        return ([(header::CONTENT_TYPE, "application/manifest+json")], m.to_string()).into_response();
    }
    let host = match gate(&r, &id) { Ok(h) => h, Err(e) => return e };
    if body.len() > BODY_LIMIT { return err(StatusCode::PAYLOAD_TOO_LARGE, "Quá lớn.") }
    let ip = h.get("x-forwarded-for").and_then(|v| v.to_str().ok()).map(|s| s.split(',').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty()).unwrap_or_else(|| addr.ip().to_string());
    if rest.starts_with("watch") { r.seen.lock().unwrap().entry(id.clone()).or_default().insert(ip.clone(), now_ms()); }
    let path = format!("/{rest}{}", uri.query().map(|q| format!("?{q}")).unwrap_or_default());
    let mut hs: Vec<(String, String)> = h.iter().filter(|(k, _)| !hop_header(k.as_str()) && k.as_str() != "x-forwarded-for" && k.as_str() != "cookie")
        .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_string(), v.to_string()))).collect();
    hs.push(("x-forwarded-for".into(), ip));
    let rid = r.next.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::unbounded_channel();
    host.pending.lock().unwrap().insert(rid, tx);
    let mut guard = Pending { host: host.clone(), id: rid, done: false };
    if host.out.send(Frame::Req { id: rid, m: method.to_string(), p: path, h: hs, b: if body.is_empty() { String::new() } else { B64.encode(&body) } }).is_err() {
        guard.done = true;
        return page(StatusCode::SERVICE_UNAVAILABLE, "Mất kết nối", "Máy trình chiếu vừa ngắt kết nối.", true);
    }
    let head = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            match rx.recv().await {
                Some(Frame::Head { s, h, .. }) => return Some((s, h)),
                Some(_) => continue,
                None => return None,
            }
        }
    }).await.ok().flatten();
    let Some((status, rh)) = head else {
        guard.done = true;
        return page(StatusCode::GATEWAY_TIMEOUT, "Không có phản hồi", "Máy trình chiếu không trả lời kịp.", true);
    };
    let stream = futures_util::stream::unfold((rx, guard), |(mut rx, mut g)| async move {
        loop {
            match rx.recv().await {
                Some(Frame::Data { b, .. }) => return Some((Ok::<Bytes, std::io::Error>(Bytes::from(B64.decode(b).unwrap_or_default())), (rx, g))),
                Some(Frame::End { .. }) | None => { g.done = true; drop(g); return None }
                Some(_) => continue,
            }
        }
    });
    let mut res = Response::new(Body::from_stream(stream));
    *res.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
    for (k, v) in rh {
        if hop_header(&k) { continue }
        if let (Ok(k), Ok(v)) = (header::HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(&v)) { res.headers_mut().append(k, v); }
    }
    res.headers_mut().insert("x-accel-buffering", HeaderValue::from_static("no"));
    res
}

async fn host_ws(State(r): State<Arc<Relay>>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>, ws: WebSocketUpgrade) -> Response {
    let Some(room) = r.rooms.lock().unwrap().get(&id).cloned() else { return err(StatusCode::NOT_FOUND, "Không có phòng này.") };
    if q.get("key").map(String::as_str) != Some(room.key.as_str()) { return err(StatusCode::FORBIDDEN, "Sai khoá phòng.") }
    ws.max_message_size(8 << 20).on_upgrade(move |sock| host_session(r, id, sock))
}

async fn host_session(r: Arc<Relay>, id: String, sock: WebSocket) {
    let (mut sink, mut stream) = sock.split();
    let (out, mut out_rx) = mpsc::unbounded_channel::<Frame>();
    let conn = Arc::new(HostConn { out, pending: Default::default(), code: Default::default() });
    // nối mới thay kết nối cũ (app mở lại)
    r.hosts.lock().unwrap().insert(id.clone(), conn.clone());
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                f = out_rx.recv() => {
                    let Some(f) = f else { break };
                    if sink.send(Message::Text(serde_json::to_string(&f).unwrap_or_default().into())).await.is_err() { break }
                }
                _ = ping.tick() => { if sink.send(Message::Ping(Bytes::new())).await.is_err() { break } }
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        let txt = match msg { Message::Text(t) => t, Message::Close(_) => break, _ => continue };
        let Ok(f) = serde_json::from_str::<Frame>(&txt) else { continue };
        match f {
            Frame::Hello { code } => *conn.code.lock().unwrap() = code.chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect(),
            Frame::Head { id: rid, .. } | Frame::Data { id: rid, .. } | Frame::End { id: rid } => {
                let end = matches!(f, Frame::End { .. });
                let tx = conn.pending.lock().unwrap().get(&rid).cloned();
                if let Some(tx) = tx { let _ = tx.send(f); }
                if end { conn.pending.lock().unwrap().remove(&rid); }
            }
            _ => {}
        }
    }
    {
        let mut hosts = r.hosts.lock().unwrap();
        if hosts.get(&id).is_some_and(|c| Arc::ptr_eq(c, &conn)) { hosts.remove(&id); }
    }
    conn.pending.lock().unwrap().clear();
    writer.abort();
}

// ───────────────────── Co-Space-Design Collab API (GĐ 3b) ─────────────────────

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseLockQuery {
    holder_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollabWsQuery {
    key: Option<String>,
    user_id: Option<String>,
    name: Option<String>,
}

async fn collab_snapshot(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    match r.collab.snapshot(&id, now_ms()) {
        Ok(snap) => Json(snap).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn collab_acquire_lock(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let Some(slide_index) = v.get("slideIndex").and_then(Value::as_u64).map(|x| x as usize) else {
        return err(StatusCode::BAD_REQUEST, "Thiếu slideIndex.");
    };
    let Some(holder_id) = v.get("holderId").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return err(StatusCode::BAD_REQUEST, "Thiếu holderId.");
    };
    let holder_name = v.get("holderName").and_then(Value::as_str).unwrap_or("Thành viên");
    match r.collab.acquire_or_renew_lock(&id, slide_index, holder_id, holder_name, now_ms()) {
        Ok(lock) => Json(lock).into_response(),
        Err(conflict) => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("Slide {} đang được {} chỉnh sửa.", slide_index + 1, conflict.current.holder_name),
                "conflict": conflict
            })),
        ).into_response(),
    }
}

async fn collab_release_lock(
    State(r): State<Arc<Relay>>,
    h: HeaderMap,
    Path((id, slide)): Path<(String, usize)>,
    Query(q): Query<ReleaseLockQuery>,
    body: Bytes,
) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let body_holder = serde_json::from_slice::<Value>(&body).ok()
        .and_then(|v| v.get("holderId").and_then(Value::as_str).map(str::to_string));
    let Some(holder_id) = q.holder_id.or(body_holder).filter(|s| !s.trim().is_empty()) else {
        return err(StatusCode::BAD_REQUEST, "Thiếu holderId.");
    };
    match r.collab.release_lock(&id, slide, &holder_id) {
        Ok(released) => Json(json!({ "released": released })).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn collab_request_unlock(
    State(r): State<Arc<Relay>>,
    h: HeaderMap,
    Path((id, slide)): Path<(String, usize)>,
    body: Bytes,
) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let requester_id = v.get("requesterId").and_then(Value::as_str).unwrap_or("");
    if requester_id.trim().is_empty() { return err(StatusCode::BAD_REQUEST, "Thiếu requesterId.") }
    let requester_name = v.get("requesterName").and_then(Value::as_str).unwrap_or("Thành viên");
    let message = v.get("message").and_then(Value::as_str).unwrap_or("");
    match r.collab.request_unlock(&id, slide, requester_id, requester_name, message, now_ms()) {
        Ok(req) => (StatusCode::CREATED, Json(req)).into_response(),
        Err(e) => err(StatusCode::CONFLICT, &e),
    }
}

async fn collab_add_comment(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let slide_index = v.get("slideIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    let x = v.get("x").and_then(Value::as_f64).unwrap_or(960.0) as f32;
    let y = v.get("y").and_then(Value::as_f64).unwrap_or(540.0) as f32;
    let author_id = v.get("authorId").and_then(Value::as_str).unwrap_or("");
    let author_name = v.get("authorName").and_then(Value::as_str).unwrap_or("Thành viên");
    let text = v.get("body").and_then(Value::as_str).unwrap_or("");
    match r.collab.add_comment(&id, slide_index, x, y, author_id, author_name, text, now_ms()) {
        Ok(c) => (StatusCode::CREATED, Json(c)).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}

async fn collab_resolve_comment(
    State(r): State<Arc<Relay>>,
    h: HeaderMap,
    Path((id, cid)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let resolved = v.get("resolved").and_then(Value::as_bool).unwrap_or(true);
    match r.collab.resolve_comment(&id, &cid, resolved, now_ms()) {
        Ok(Some(c)) => Json(c).into_response(),
        Ok(None) => err(StatusCode::NOT_FOUND, "Không tìm thấy bình luận."),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn collab_update_brief(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let markdown = v.get("markdown").and_then(Value::as_str).unwrap_or("");
    let updated_by = v.get("updatedBy").and_then(Value::as_str).unwrap_or("Thành viên");
    match r.collab.update_brief(&id, markdown, updated_by, now_ms()) {
        Ok(b) => Json(b).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, &e),
    }
}

async fn collab_add_ai_turn(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let slide_index = v.get("slideIndex").and_then(Value::as_u64).map(|x| x as usize);
    let author_name = v.get("authorName").and_then(Value::as_str).unwrap_or("Thành viên");
    let provider = v.get("provider").and_then(Value::as_str).unwrap_or("");
    let summary = v.get("summary").and_then(Value::as_str).unwrap_or("");
    let files_changed = v.get("filesChanged").and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    match r.collab.add_ai_turn(&id, slide_index, author_name, provider, summary, files_changed, now_ms()) {
        Ok(t) => (StatusCode::CREATED, Json(t)).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}

async fn collab_crdt_update(State(r): State<Arc<Relay>>, h: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(e) = room_auth(&r, &h, &id) { return e }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else { return err(StatusCode::BAD_REQUEST, "JSON không hợp lệ.") };
    let slide_index = v.get("slideIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    let doc_id = v.get("docId").and_then(Value::as_str).unwrap_or("");
    let update_b64 = v.get("updateB64").and_then(Value::as_str).unwrap_or("");
    let author_id = v.get("authorId").and_then(Value::as_str).unwrap_or("");
    match r.collab.publish_crdt_update(&id, slide_index, doc_id, update_b64, author_id, now_ms()) {
        Ok(()) => StatusCode::ACCEPTED.into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}

async fn collab_ws(
    State(r): State<Arc<Relay>>,
    Path(id): Path<String>,
    Query(q): Query<CollabWsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(room) = r.rooms.lock().unwrap().get(&id).cloned() else { return err(StatusCode::NOT_FOUND, "Không có phòng này.") };
    let key_ok = q.key.as_deref() == Some(room.key.as_str())
        || (!r.cfg.admin_token.is_empty() && q.key.as_deref() == Some(r.cfg.admin_token.as_str()));
    if !key_ok { return err(StatusCode::FORBIDDEN, "Sai khoá phòng.") }
    let uid = q.user_id.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
    let uname = q.name.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "Thành viên".into());
    ws.max_message_size(512 * 1024).on_upgrade(move |sock| collab_session(r, id, uid, uname, sock))
}

async fn collab_session(r: Arc<Relay>, room_id: String, user_id: String, user_name: String, sock: WebSocket) {
    let (mut sink, mut stream) = sock.split();
    let mut rx = r.collab.subscribe(&room_id);
    let (direct_tx, mut direct_rx) = mpsc::unbounded_channel::<SlideEvent>();

    if let Ok(snap) = r.collab.snapshot(&room_id, now_ms()) {
        let _ = sink.send(Message::Text(serde_json::to_string(&SlideEvent::Snapshot(snap)).unwrap_or_default().into())).await;
    }

    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                Ok(ev) = rx.recv() => {
                    if sink.send(Message::Text(serde_json::to_string(&ev).unwrap_or_default().into())).await.is_err() { break }
                }
                Some(ev) = direct_rx.recv() => {
                    if sink.send(Message::Text(serde_json::to_string(&ev).unwrap_or_default().into())).await.is_err() { break }
                }
                _ = ping.tick() => { if sink.send(Message::Ping(Bytes::new())).await.is_err() { break } }
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        let txt = match msg { Message::Text(t) => t, Message::Close(_) => break, _ => continue };
        let Ok(cmd) = serde_json::from_str::<ClientCollabCmd>(&txt) else {
            let _ = direct_tx.send(SlideEvent::Error { message: "Lệnh cộng tác không hợp lệ.".into() });
            continue;
        };
        let now = now_ms();
        match cmd {
            ClientCollabCmd::GetSnapshot => {
                if let Ok(snap) = r.collab.snapshot(&room_id, now) {
                    let _ = direct_tx.send(SlideEvent::Snapshot(snap));
                }
            }
            ClientCollabCmd::AcquireLock { slide_index } | ClientCollabCmd::HeartbeatLock { slide_index } => {
                if let Err(conflict) = r.collab.acquire_or_renew_lock(&room_id, slide_index, &user_id, &user_name, now) {
                    let _ = direct_tx.send(SlideEvent::Error {
                        message: format!("Slide {} đang do {} giữ khoá.", slide_index + 1, conflict.current.holder_name),
                    });
                }
            }
            ClientCollabCmd::ReleaseLock { slide_index } => {
                let _ = r.collab.release_lock(&room_id, slide_index, &user_id);
            }
            ClientCollabCmd::RequestUnlock { slide_index, message } => {
                if let Err(e) = r.collab.request_unlock(&room_id, slide_index, &user_id, &user_name, &message, now) {
                    let _ = direct_tx.send(SlideEvent::Error { message: e });
                }
            }
            ClientCollabCmd::AddComment { slide_index, x, y, body } => {
                if let Err(e) = r.collab.add_comment(&room_id, slide_index, x, y, &user_id, &user_name, &body, now) {
                    let _ = direct_tx.send(SlideEvent::Error { message: e });
                }
            }
            ClientCollabCmd::ResolveComment { comment_id, resolved } => {
                let _ = r.collab.resolve_comment(&room_id, &comment_id, resolved, now);
            }
            ClientCollabCmd::UpdateBrief { markdown } => {
                let _ = r.collab.update_brief(&room_id, &markdown, &user_name, now);
            }
            ClientCollabCmd::PostAiTurn { slide_index, provider, summary, files_changed } => {
                if let Err(e) = r.collab.add_ai_turn(&room_id, slide_index, &user_name, &provider, &summary, files_changed, now) {
                    let _ = direct_tx.send(SlideEvent::Error { message: e });
                }
            }
            ClientCollabCmd::CrdtUpdate { slide_index, doc_id, update_b64 } => {
                if let Err(e) = r.collab.publish_crdt_update(&room_id, slide_index, &doc_id, &update_b64, &user_id, now) {
                    let _ = direct_tx.send(SlideEvent::Error { message: e });
                }
            }
        }
    }
    writer.abort();
}

/// Chạy máy chủ trên `listener` (dùng cả trong test).
pub async fn serve(r: Arc<Relay>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
    axum::serve(listener, router(r).into_make_service_with_connect_info::<SocketAddr>()).await
}
