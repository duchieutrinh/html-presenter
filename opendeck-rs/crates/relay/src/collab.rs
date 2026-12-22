//! Động cơ đồng bộ phòng thiết kế (`Co-Space-Design`, GĐ 3b).
//! Tách trait [`SyncEngine`] để hiện tại chạy [`SqliteSyncEngine`] (per-slide lock + comment ghim + `<ghi-nho>` + `AiTurnSummary`),
//! sau này mở rộng thẳng sang Redis/NATS hoặc CRDT (`yrs`/Yjs) qua phong bì [`SlideEvent::CrdtUpdate`].

use remote::collab::{
    clamp_pin_xy, is_lock_expired, AiTurnSummary, CollabSnapshot, LockConflict, LockRequest, PinnedComment,
    SharedBrief, SlideEvent, SlideLock, LOCK_TIMEOUT_MS,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use tokio::sync::broadcast;

const MAX_BRIEF_LEN: usize = 32_000;
const MAX_COMMENT_LEN: usize = 2_000;
const MAX_AI_SUMMARY_LEN: usize = 2_000;
const MAX_AI_TURNS_KEEP: usize = 100;
const MAX_LOCK_REQUESTS_KEEP: usize = 50;

pub trait SyncEngine: Send + Sync {
    fn snapshot(&self, room_id: &str, now_ms: i64) -> Result<CollabSnapshot, String>;
    fn acquire_or_renew_lock(
        &self,
        room_id: &str,
        slide_index: usize,
        holder_id: &str,
        holder_name: &str,
        now_ms: i64,
    ) -> Result<SlideLock, LockConflict>;
    fn release_lock(&self, room_id: &str, slide_index: usize, holder_id: &str) -> Result<bool, String>;
    fn request_unlock(
        &self,
        room_id: &str,
        slide_index: usize,
        requester_id: &str,
        requester_name: &str,
        message: &str,
        now_ms: i64,
    ) -> Result<LockRequest, String>;
    fn add_comment(
        &self,
        room_id: &str,
        slide_index: usize,
        x: f32,
        y: f32,
        author_id: &str,
        author_name: &str,
        body: &str,
        now_ms: i64,
    ) -> Result<PinnedComment, String>;
    fn resolve_comment(
        &self,
        room_id: &str,
        comment_id: &str,
        resolved: bool,
        now_ms: i64,
    ) -> Result<Option<PinnedComment>, String>;
    fn update_brief(
        &self,
        room_id: &str,
        markdown: &str,
        updated_by: &str,
        now_ms: i64,
    ) -> Result<SharedBrief, String>;
    fn add_ai_turn(
        &self,
        room_id: &str,
        slide_index: Option<usize>,
        author_name: &str,
        provider: &str,
        summary: &str,
        files_changed: Vec<String>,
        now_ms: i64,
    ) -> Result<AiTurnSummary, String>;
    fn publish_crdt_update(
        &self,
        room_id: &str,
        slide_index: usize,
        doc_id: &str,
        update_b64: &str,
        author_id: &str,
        sent_ms: i64,
    ) -> Result<(), String>;
    fn subscribe(&self, room_id: &str) -> broadcast::Receiver<SlideEvent>;
}

fn clean_text(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

pub struct SqliteSyncEngine {
    conn: Mutex<Connection>,
    channels: Mutex<HashMap<String, broadcast::Sender<SlideEvent>>>,
}

impl SqliteSyncEngine {
    pub fn open(db_path: &Path) -> Result<Self, String> {
        if let Some(p) = db_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(db_path).map_err(|e| format!("Không mở được SQLite collab: {e}"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS slide_locks (
                 room_id TEXT NOT NULL,
                 slide_index INTEGER NOT NULL,
                 holder_id TEXT NOT NULL,
                 holder_name TEXT NOT NULL,
                 acquired_ms INTEGER NOT NULL,
                 expires_ms INTEGER NOT NULL,
                 version INTEGER NOT NULL DEFAULT 1,
                 PRIMARY KEY (room_id, slide_index)
             );
             CREATE TABLE IF NOT EXISTS lock_requests (
                 id TEXT PRIMARY KEY,
                 room_id TEXT NOT NULL,
                 slide_index INTEGER NOT NULL,
                 requester_id TEXT NOT NULL,
                 requester_name TEXT NOT NULL,
                 holder_id TEXT NOT NULL,
                 message TEXT NOT NULL DEFAULT '',
                 created_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_lock_req_room ON lock_requests(room_id, created_ms DESC);
             CREATE TABLE IF NOT EXISTS pinned_comments (
                 id TEXT PRIMARY KEY,
                 room_id TEXT NOT NULL,
                 slide_index INTEGER NOT NULL,
                 x REAL NOT NULL,
                 y REAL NOT NULL,
                 author_id TEXT NOT NULL,
                 author_name TEXT NOT NULL,
                 body TEXT NOT NULL,
                 resolved INTEGER NOT NULL DEFAULT 0,
                 created_ms INTEGER NOT NULL,
                 resolved_ms INTEGER
             );
             CREATE INDEX IF NOT EXISTS idx_comments_room ON pinned_comments(room_id, slide_index, created_ms ASC);
             CREATE TABLE IF NOT EXISTS shared_briefs (
                 room_id TEXT PRIMARY KEY,
                 markdown TEXT NOT NULL,
                 updated_by TEXT NOT NULL,
                 updated_ms INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS ai_turn_summaries (
                 id TEXT PRIMARY KEY,
                 room_id TEXT NOT NULL,
                 slide_index INTEGER,
                 author_name TEXT NOT NULL,
                 provider TEXT NOT NULL,
                 summary TEXT NOT NULL,
                 files_json TEXT NOT NULL DEFAULT '[]',
                 created_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_ai_turns_room ON ai_turn_summaries(room_id, created_ms DESC);",
        )
        .map_err(|e| format!("Lỗi khởi tạo schema collab: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
            channels: Mutex::new(HashMap::new()),
        })
    }

    fn emit(&self, room_id: &str, ev: SlideEvent) {
        let tx = {
            let mut map = self.channels.lock().unwrap();
            map.entry(room_id.to_string())
                .or_insert_with(|| broadcast::channel(128).0)
                .clone()
        };
        let _ = tx.send(ev);
    }

    fn purge_expired_locked(conn: &Connection, room_id: &str, now_ms: i64) {
        let _ = conn.execute(
            "DELETE FROM slide_locks WHERE room_id = ?1 AND expires_ms <= ?2",
            params![room_id, now_ms],
        );
    }

    fn read_comment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PinnedComment> {
        Ok(PinnedComment {
            id: row.get(0)?,
            room_id: row.get(1)?,
            slide_index: row.get::<_, i64>(2)?.max(0) as usize,
            x: row.get::<_, f64>(3)? as f32,
            y: row.get::<_, f64>(4)? as f32,
            author_id: row.get(5)?,
            author_name: row.get(6)?,
            body: row.get(7)?,
            resolved: row.get::<_, i64>(8)? != 0,
            created_ms: row.get(9)?,
            resolved_ms: row.get(10)?,
        })
    }
}

impl SyncEngine for SqliteSyncEngine {
    fn snapshot(&self, room_id: &str, now_ms: i64) -> Result<CollabSnapshot, String> {
        let conn = self.conn.lock().unwrap();
        Self::purge_expired_locked(&conn, room_id, now_ms);

        let mut locks = Vec::new();
        {
            let mut st = conn
                .prepare(
                    "SELECT room_id, slide_index, holder_id, holder_name, acquired_ms, expires_ms, version
                     FROM slide_locks WHERE room_id = ?1 ORDER BY slide_index ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map(params![room_id], |r| {
                    Ok(SlideLock {
                        room_id: r.get(0)?,
                        slide_index: r.get::<_, i64>(1)?.max(0) as usize,
                        holder_id: r.get(2)?,
                        holder_name: r.get(3)?,
                        acquired_ms: r.get(4)?,
                        expires_ms: r.get(5)?,
                        version: r.get::<_, i64>(6)?.max(1) as u64,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                locks.push(row.map_err(|e| e.to_string())?);
            }
        }

        let mut lock_requests = Vec::new();
        {
            let mut st = conn
                .prepare(
                    "SELECT id, room_id, slide_index, requester_id, requester_name, holder_id, message, created_ms
                     FROM lock_requests WHERE room_id = ?1 ORDER BY created_ms DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map(params![room_id, MAX_LOCK_REQUESTS_KEEP as i64], |r| {
                    Ok(LockRequest {
                        id: r.get(0)?,
                        room_id: r.get(1)?,
                        slide_index: r.get::<_, i64>(2)?.max(0) as usize,
                        requester_id: r.get(3)?,
                        requester_name: r.get(4)?,
                        holder_id: r.get(5)?,
                        message: r.get(6)?,
                        created_ms: r.get(7)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                lock_requests.push(row.map_err(|e| e.to_string())?);
            }
        }

        let mut comments = Vec::new();
        {
            let mut st = conn
                .prepare(
                    "SELECT id, room_id, slide_index, x, y, author_id, author_name, body, resolved, created_ms, resolved_ms
                     FROM pinned_comments WHERE room_id = ?1 ORDER BY slide_index ASC, created_ms ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map(params![room_id], Self::read_comment_row)
                .map_err(|e| e.to_string())?;
            for row in rows {
                comments.push(row.map_err(|e| e.to_string())?);
            }
        }

        let brief = conn
            .query_row(
                "SELECT room_id, markdown, updated_by, updated_ms FROM shared_briefs WHERE room_id = ?1",
                params![room_id],
                |r| {
                    Ok(SharedBrief {
                        room_id: r.get(0)?,
                        markdown: r.get(1)?,
                        updated_by: r.get(2)?,
                        updated_ms: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let mut ai_turns = Vec::new();
        {
            let mut st = conn
                .prepare(
                    "SELECT id, room_id, slide_index, author_name, provider, summary, files_json, created_ms
                     FROM ai_turn_summaries WHERE room_id = ?1 ORDER BY created_ms DESC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let rows = st
                .query_map(params![room_id, MAX_AI_TURNS_KEEP as i64], |r| {
                    let files_raw: String = r.get(6)?;
                    let files_changed: Vec<String> = serde_json::from_str(&files_raw).unwrap_or_default();
                    let slide_opt: Option<i64> = r.get(2)?;
                    Ok(AiTurnSummary {
                        id: r.get(0)?,
                        room_id: r.get(1)?,
                        slide_index: slide_opt.filter(|&v| v >= 0).map(|v| v as usize),
                        author_name: r.get(3)?,
                        provider: r.get(4)?,
                        summary: r.get(5)?,
                        files_changed,
                        created_ms: r.get(7)?,
                    })
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                ai_turns.push(row.map_err(|e| e.to_string())?);
            }
        }

        Ok(CollabSnapshot {
            room_id: room_id.to_string(),
            locks,
            lock_requests,
            comments,
            brief,
            ai_turns,
            server_ms: now_ms,
        })
    }

    fn acquire_or_renew_lock(
        &self,
        room_id: &str,
        slide_index: usize,
        holder_id: &str,
        holder_name: &str,
        now_ms: i64,
    ) -> Result<SlideLock, LockConflict> {
        let holder_id = clean_text(holder_id, 64);
        let holder_name = {
            let s = clean_text(holder_name, 80);
            if s.is_empty() { "Thành viên".into() } else { s }
        };
        let lock = {
            let conn = self.conn.lock().unwrap();
            let existing: Option<SlideLock> = conn
                .query_row(
                    "SELECT room_id, slide_index, holder_id, holder_name, acquired_ms, expires_ms, version
                     FROM slide_locks WHERE room_id = ?1 AND slide_index = ?2",
                    params![room_id, slide_index as i64],
                    |r| {
                        Ok(SlideLock {
                            room_id: r.get(0)?,
                            slide_index: r.get::<_, i64>(1)?.max(0) as usize,
                            holder_id: r.get(2)?,
                            holder_name: r.get(3)?,
                            acquired_ms: r.get(4)?,
                            expires_ms: r.get(5)?,
                            version: r.get::<_, i64>(6)?.max(1) as u64,
                        })
                    },
                )
                .optional()
                .ok()
                .flatten();

            let (acquired_ms, version) = match existing {
                Some(ref cur) if cur.holder_id == holder_id && !is_lock_expired(cur.expires_ms, now_ms) => {
                    (cur.acquired_ms, cur.version)
                }
                Some(ref cur) if !is_lock_expired(cur.expires_ms, now_ms) => {
                    return Err(LockConflict {
                        slide_index,
                        current: cur.clone(),
                    });
                }
                Some(ref cur) => (now_ms, cur.version.saturating_add(1)),
                None => (now_ms, 1),
            };
            let lock = SlideLock {
                room_id: room_id.to_string(),
                slide_index,
                holder_id,
                holder_name,
                acquired_ms,
                expires_ms: now_ms.saturating_add(LOCK_TIMEOUT_MS),
                version,
            };
            let _ = conn.execute(
                "INSERT INTO slide_locks (room_id, slide_index, holder_id, holder_name, acquired_ms, expires_ms, version)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(room_id, slide_index) DO UPDATE SET
                   holder_id = excluded.holder_id,
                   holder_name = excluded.holder_name,
                   acquired_ms = excluded.acquired_ms,
                   expires_ms = excluded.expires_ms,
                   version = excluded.version",
                params![
                    lock.room_id,
                    lock.slide_index as i64,
                    lock.holder_id,
                    lock.holder_name,
                    lock.acquired_ms,
                    lock.expires_ms,
                    lock.version as i64,
                ],
            );
            lock
        };
        self.emit(room_id, SlideEvent::LockAcquire { lock: lock.clone() });
        Ok(lock)
    }

    fn release_lock(&self, room_id: &str, slide_index: usize, holder_id: &str) -> Result<bool, String> {
        let removed = {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "DELETE FROM slide_locks WHERE room_id = ?1 AND slide_index = ?2 AND holder_id = ?3",
                    params![room_id, slide_index as i64, holder_id.trim()],
                )
                .map_err(|e| e.to_string())?;
            if changed > 0 {
                let _ = conn.execute(
                    "DELETE FROM lock_requests WHERE room_id = ?1 AND slide_index = ?2",
                    params![room_id, slide_index as i64],
                );
            }
            changed > 0
        };
        if removed {
            self.emit(
                room_id,
                SlideEvent::LockRelease {
                    room_id: room_id.to_string(),
                    slide_index,
                    holder_id: holder_id.trim().to_string(),
                },
            );
        }
        Ok(removed)
    }

    fn request_unlock(
        &self,
        room_id: &str,
        slide_index: usize,
        requester_id: &str,
        requester_name: &str,
        message: &str,
        now_ms: i64,
    ) -> Result<LockRequest, String> {
        let req = {
            let conn = self.conn.lock().unwrap();
            Self::purge_expired_locked(&conn, room_id, now_ms);
            let holder_id: Option<String> = conn
                .query_row(
                    "SELECT holder_id FROM slide_locks WHERE room_id = ?1 AND slide_index = ?2",
                    params![room_id, slide_index as i64],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some(holder_id) = holder_id else {
                return Err("Slide này hiện chưa bị khoá.".into());
            };
            let req = LockRequest {
                id: uuid::Uuid::now_v7().to_string(),
                room_id: room_id.to_string(),
                slide_index,
                requester_id: clean_text(requester_id, 64),
                requester_name: {
                    let s = clean_text(requester_name, 80);
                    if s.is_empty() { "Thành viên".into() } else { s }
                },
                holder_id,
                message: clean_text(message, 280),
                created_ms: now_ms,
            };
            conn.execute(
                "INSERT INTO lock_requests (id, room_id, slide_index, requester_id, requester_name, holder_id, message, created_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    req.id,
                    req.room_id,
                    req.slide_index as i64,
                    req.requester_id,
                    req.requester_name,
                    req.holder_id,
                    req.message,
                    req.created_ms,
                ],
            )
            .map_err(|e| e.to_string())?;
            req
        };
        self.emit(room_id, SlideEvent::LockRequest { request: req.clone() });
        Ok(req)
    }

    fn add_comment(
        &self,
        room_id: &str,
        slide_index: usize,
        x: f32,
        y: f32,
        author_id: &str,
        author_name: &str,
        body: &str,
        now_ms: i64,
    ) -> Result<PinnedComment, String> {
        let body = clean_text(body, MAX_COMMENT_LEN);
        if body.is_empty() {
            return Err("Nội dung bình luận không được để trống.".into());
        }
        let (cx, cy) = clamp_pin_xy(x, y);
        let comment = PinnedComment {
            id: uuid::Uuid::now_v7().to_string(),
            room_id: room_id.to_string(),
            slide_index,
            x: cx,
            y: cy,
            author_id: clean_text(author_id, 64),
            author_name: {
                let s = clean_text(author_name, 80);
                if s.is_empty() { "Thành viên".into() } else { s }
            },
            body,
            resolved: false,
            created_ms: now_ms,
            resolved_ms: None,
        };
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO pinned_comments (id, room_id, slide_index, x, y, author_id, author_name, body, resolved, created_ms, resolved_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, ?9, NULL)",
                params![
                    comment.id,
                    comment.room_id,
                    comment.slide_index as i64,
                    comment.x as f64,
                    comment.y as f64,
                    comment.author_id,
                    comment.author_name,
                    comment.body,
                    comment.created_ms,
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        self.emit(room_id, SlideEvent::CommentAdd { comment: comment.clone() });
        Ok(comment)
    }

    fn resolve_comment(
        &self,
        room_id: &str,
        comment_id: &str,
        resolved: bool,
        now_ms: i64,
    ) -> Result<Option<PinnedComment>, String> {
        let resolved_ms = resolved.then_some(now_ms);
        let updated = {
            let conn = self.conn.lock().unwrap();
            let changed = conn
                .execute(
                    "UPDATE pinned_comments SET resolved = ?1, resolved_ms = ?2 WHERE room_id = ?3 AND id = ?4",
                    params![if resolved { 1i64 } else { 0i64 }, resolved_ms, room_id, comment_id],
                )
                .map_err(|e| e.to_string())?;
            if changed == 0 {
                return Ok(None);
            }
            conn.query_row(
                "SELECT id, room_id, slide_index, x, y, author_id, author_name, body, resolved, created_ms, resolved_ms
                 FROM pinned_comments WHERE room_id = ?1 AND id = ?2",
                params![room_id, comment_id],
                Self::read_comment_row,
            )
            .optional()
            .map_err(|e| e.to_string())?
        };
        if updated.is_some() {
            self.emit(
                room_id,
                SlideEvent::CommentResolve {
                    room_id: room_id.to_string(),
                    comment_id: comment_id.to_string(),
                    resolved,
                    resolved_ms,
                },
            );
        }
        Ok(updated)
    }

    fn update_brief(
        &self,
        room_id: &str,
        markdown: &str,
        updated_by: &str,
        now_ms: i64,
    ) -> Result<SharedBrief, String> {
        let brief = SharedBrief {
            room_id: room_id.to_string(),
            markdown: clean_text(markdown, MAX_BRIEF_LEN),
            updated_by: {
                let s = clean_text(updated_by, 80);
                if s.is_empty() { "Thành viên".into() } else { s }
            },
            updated_ms: now_ms,
        };
        {
            let conn = self.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO shared_briefs (room_id, markdown, updated_by, updated_ms)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(room_id) DO UPDATE SET
                   markdown = excluded.markdown,
                   updated_by = excluded.updated_by,
                   updated_ms = excluded.updated_ms",
                params![brief.room_id, brief.markdown, brief.updated_by, brief.updated_ms],
            )
            .map_err(|e| e.to_string())?;
        }
        self.emit(room_id, SlideEvent::BriefUpdate { brief: brief.clone() });
        Ok(brief)
    }

    fn add_ai_turn(
        &self,
        room_id: &str,
        slide_index: Option<usize>,
        author_name: &str,
        provider: &str,
        summary: &str,
        files_changed: Vec<String>,
        now_ms: i64,
    ) -> Result<AiTurnSummary, String> {
        let summary = clean_text(summary, MAX_AI_SUMMARY_LEN);
        if summary.is_empty() {
            return Err("Tóm tắt lượt AI không được để trống.".into());
        }
        let clean_files: Vec<String> = files_changed
            .into_iter()
            .map(|f| clean_text(&f, 160))
            .filter(|f| !f.is_empty())
            .take(40)
            .collect();
        let turn = AiTurnSummary {
            id: uuid::Uuid::now_v7().to_string(),
            room_id: room_id.to_string(),
            slide_index,
            author_name: {
                let s = clean_text(author_name, 80);
                if s.is_empty() { "Thành viên".into() } else { s }
            },
            provider: clean_text(provider, 64),
            summary,
            files_changed: clean_files,
            created_ms: now_ms,
        };
        {
            let conn = self.conn.lock().unwrap();
            let files_json = serde_json::to_string(&turn.files_changed).unwrap_or_else(|_| "[]".into());
            conn.execute(
                "INSERT INTO ai_turn_summaries (id, room_id, slide_index, author_name, provider, summary, files_json, created_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    turn.id,
                    turn.room_id,
                    turn.slide_index.map(|i| i as i64),
                    turn.author_name,
                    turn.provider,
                    turn.summary,
                    files_json,
                    turn.created_ms,
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        self.emit(room_id, SlideEvent::AiTurnSummary { turn: turn.clone() });
        Ok(turn)
    }

    fn publish_crdt_update(
        &self,
        room_id: &str,
        slide_index: usize,
        doc_id: &str,
        update_b64: &str,
        author_id: &str,
        sent_ms: i64,
    ) -> Result<(), String> {
        if update_b64.len() > 256 * 1024 {
            return Err("Gói cập nhật CRDT vượt quá 256 KB.".into());
        }
        self.emit(
            room_id,
            SlideEvent::CrdtUpdate {
                room_id: room_id.to_string(),
                slide_index,
                doc_id: clean_text(doc_id, 64),
                update_b64: update_b64.trim().to_string(),
                author_id: clean_text(author_id, 64),
                sent_ms,
            },
        );
        Ok(())
    }

    fn subscribe(&self, room_id: &str) -> broadcast::Receiver<SlideEvent> {
        let mut map = self.channels.lock().unwrap();
        map.entry(room_id.to_string())
            .or_insert_with(|| broadcast::channel(128).0)
            .subscribe()
    }
}
