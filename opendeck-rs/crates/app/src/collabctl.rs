//! Điều khiển cộng tác phòng thiết kế (`Co-Space-Design`, GĐ 3b) phía ứng dụng desktop.
//! Ưu tiên kết nối WebSocket thời gian thực (`remote::collab::spawn_collab_ws`), fallback sang HTTP khi WS offline,
//! tự gửi heartbeat gia hạn khoá slide mỗi 15 giây và đồng bộ `<ghi-nho>` / `AiTurnSummary` hai chiều.

use crate::app::{App, Msg, Page};
use crate::web;
use iced::Task;
use remote::collab::{
    apply_event, spawn_collab_ws, ClientCollabCmd, CollabSnapshot, CollabWsEvent, CollabWsHandle,
    CollabWsStatus, SlideEvent, SlideLock, LOCK_HEARTBEAT_MS,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub enum CollabMsg {
    Open,
    Close,
    Url(String),
    RoomId(String),
    RoomKey(String),
    UserName(String),
    Connect,
    Refresh,
    Disconnect,
    LockSlide,
    ReleaseSlide,
    RequestUnlock(usize),
    CommentDraft(String),
    CommentX(String),
    CommentY(String),
    AddComment,
    ToggleComment(String, bool),
    JumpSlide(usize),
    StartPinMode,
    PinCommentAt { x: f32, y: f32, body: String },
    ResolvePin { comment_id: String, resolved: bool },
    FocusPin(String),
    BriefDraft(String),
    LoadLocalBrief,
    PushBrief,
    AiSummaryDraft(String),
    LoadLastAiTurn,
    PushAiTurn,
    ToggleAutoSync(bool),
    GotSnapshot(Result<CollabSnapshot, String>),
    GotOp(Result<String, String>),
    GotHeartbeat(Result<SlideLock, String>),
}

pub struct CollabState {
    pub open: bool,
    pub url: String,
    pub room_id: String,
    pub room_key: String,
    pub user_id: String,
    pub user_name: String,
    pub connected: bool,
    pub ws_online: bool,
    pub ws_handle: Option<CollabWsHandle>,
    pub ws_tx: Arc<Mutex<mpsc::Sender<CollabWsEvent>>>,
    pub ws_rx: mpsc::Receiver<CollabWsEvent>,
    pub busy: bool,
    pub error: String,
    pub status: String,
    pub snapshot: CollabSnapshot,
    pub comment_draft: String,
    pub comment_x: String,
    pub comment_y: String,
    pub brief_draft: String,
    pub ai_summary_draft: String,
    pub held_slide: Option<usize>,
    pub last_heartbeat_ms: i64,
    pub auto_sync: bool,
    pub last_synced_brief_md: String,
    pub last_posted_ai_msg_id: String,
    pub pending_ai_files: Vec<String>,
}

impl Default for CollabState {
    fn default() -> Self {
        let host = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "ThanhVien".into());
        let uid = format!(
            "desk-{}-{}",
            host.to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(12)
                .collect::<String>(),
            now_ms() % 1_000_000
        );
        let (ws_tx, ws_rx) = mpsc::channel();
        Self {
            open: false,
            url: String::new(),
            room_id: String::new(),
            room_key: String::new(),
            user_id: uid,
            user_name: host,
            connected: false,
            ws_online: false,
            ws_handle: None,
            ws_tx: Arc::new(Mutex::new(ws_tx)),
            ws_rx,
            busy: false,
            error: String::new(),
            status: String::new(),
            snapshot: CollabSnapshot::default(),
            comment_draft: String::new(),
            comment_x: "960".into(),
            comment_y: "240".into(),
            brief_draft: String::new(),
            ai_summary_draft: String::new(),
            held_slide: None,
            last_heartbeat_ms: 0,
            auto_sync: true,
            last_synced_brief_md: String::new(),
            last_posted_ai_msg_id: String::new(),
            pending_ai_files: Vec::new(),
        }
    }
}

impl CollabState {
    fn ready_creds(&self) -> Option<(String, String, String)> {
        let u = self.url.trim().trim_end_matches('/').to_string();
        let id = self.room_id.trim().to_ascii_uppercase();
        let k = self.room_key.trim().to_string();
        (!u.is_empty() && !id.is_empty() && !k.is_empty()).then_some((u, id, k))
    }

    /// Điền sẵn địa chỉ/phòng từ cấu hình Relay hiện có nếu người dùng chưa nhập.
    pub fn prefill_from_remote(&mut self, relay_url: &str, room: Option<&remote::relay::RoomInfo>) {
        if self.url.trim().is_empty() && !relay_url.trim().is_empty() {
            self.url = relay_url.trim().to_string();
        }
        if let Some(rm) = room {
            if self.room_id.trim().is_empty() {
                self.room_id = rm.id.clone();
            }
            if self.room_key.trim().is_empty() {
                if let Some(k) = &rm.key {
                    self.room_key = k.clone();
                }
            }
        }
    }

    pub fn lock_on(&self, slide: usize) -> Option<&SlideLock> {
        let now = now_ms();
        self.snapshot
            .locks
            .iter()
            .find(|l| l.slide_index == slide && l.expires_ms > now)
    }

    pub fn is_locked_by_other(&self, slide: usize) -> Option<&SlideLock> {
        self.lock_on(slide).filter(|l| l.holder_id != self.user_id)
    }

    pub fn open_comment_count(&self, slide: usize) -> usize {
        self.snapshot
            .comments
            .iter()
            .filter(|c| c.slide_index == slide && !c.resolved)
            .count()
    }

    pub fn close_ws(&mut self) {
        if let Some(h) = self.ws_handle.take() {
            h.close();
        }
        self.ws_online = false;
    }

    fn ws_send(&self, cmd: ClientCollabCmd) -> bool {
        if self.ws_online {
            if let Some(h) = &self.ws_handle {
                return h.send(cmd);
            }
        }
        false
    }
}

/// Rút tóm tắt lượt AI gần nhất. Hỗ trợ cả định dạng `crates/ai` (`role == "ai"` + `parts` có `t == "text"`)
/// lẫn fallback cũ (`role == "assistant"` + `text`).
pub fn extract_last_ai_turn(msgs: &[Value]) -> Option<(String, String)> {
    for msg in msgs.iter().rev() {
        let role = msg["role"].as_str().unwrap_or("");
        let raw = if role == "ai" {
            msg["parts"]
                .as_array()
                .map(|parts| {
                    parts
                        .iter()
                        .filter(|p| p["t"] == "text")
                        .filter_map(|p| p["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default()
        } else if role == "assistant" {
            msg["text"].as_str().unwrap_or("").to_string()
        } else {
            continue;
        };
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let short: String = trimmed.chars().take(280).collect();
            let id = msg["id"].as_str().unwrap_or("").to_string();
            return Some((id, short));
        }
    }
    None
}

/// Định dạng `<ghi-nho>` cục bộ thành Markdown để đồng bộ qua phòng cộng tác.
pub fn format_local_brief(rows: &[(String, String, String)]) -> String {
    rows.iter()
        .filter(|(_, t, _)| !t.trim().is_empty())
        .map(|(l, t, _)| format!("- **{l}:** {}", t.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Phân tích Markdown `<ghi-nho>` chung về object tương thích `ai::context::fix_brief`.
pub fn parse_shared_brief_markdown(md: &str) -> Value {
    let mut goal = String::new();
    let mut audience = String::new();
    let mut tone = String::new();
    let mut style = String::new();
    let mut items: Vec<Value> = Vec::new();

    for line in md.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        let body = s
            .strip_prefix("- ")
            .or_else(|| s.strip_prefix("* "))
            .unwrap_or(s)
            .trim();
        if let Some(rest) = body.strip_prefix("**") {
            if let Some((lbl, val)) = rest.split_once(":**") {
                let v = val.trim();
                if !v.is_empty() {
                    match lbl.trim().to_ascii_lowercase().as_str() {
                        "mục tiêu" | "muc tieu" | "goal" => { goal = v.to_string(); continue; }
                        "người nghe" | "nguoi nghe" | "đối tượng" | "doi tuong" | "audience" => { audience = v.to_string(); continue; }
                        "giọng văn" | "giong van" | "tone" => { tone = v.to_string(); continue; }
                        "hình thức" | "hinh thuc" | "phong cách" | "phong cach" | "style" => { style = v.to_string(); continue; }
                        "đã quyết" | "da quyet" | "decision" => { items.push(json!({ "kind": "decision", "text": v })); continue; }
                        "ràng buộc" | "rang buoc" | "constraint" => { items.push(json!({ "kind": "constraint", "text": v })); continue; }
                        "không muốn" | "khong muon" | "rejected" => { items.push(json!({ "kind": "rejected", "text": v })); continue; }
                        "cần điền" | "can dien" | "todo" => { items.push(json!({ "kind": "todo", "text": v })); continue; }
                        _ => { items.push(json!({ "kind": "decision", "text": format!("{}: {v}", lbl.trim()) })); continue; }
                    }
                }
            }
        }
        items.push(json!({ "kind": "decision", "text": body }));
    }

    json!({
        "goal": goal,
        "audience": audience,
        "tone": tone,
        "style": style,
        "items": items,
    })
}

fn fetch_task(url: String, room_id: String, room_key: String) -> Task<Msg> {
    Task::perform(
        async move {
            let cli = remote::collab::CollabClient::new();
            cli.snapshot(&url, &room_id, &room_key).await
        },
        |r| Msg::Collab(CollabMsg::GotSnapshot(r)),
    )
}

fn connect_ws(a: &mut App) {
    let Some((u, id, k)) = a.collab.ready_creds() else { return };
    a.collab.close_ws();
    let uid = a.collab.user_id.clone();
    let uname = a.collab.user_name.clone();
    let tx = a.collab.ws_tx.clone();
    a.collab.ws_handle = Some(spawn_collab_ws(u, id, k, uid, uname, move |ev| {
        if let Ok(sender) = tx.lock() {
            let _ = sender.send(ev);
        }
    }));
}

/// Đẩy danh sách bình luận ghim của slide hiện tại xuống lớp phủ `#pinLayer` trong WebView2.
pub fn sync_pins_to_editor(a: &mut App) -> Task<Msg> {
    if a.page != Page::Edit || !a.ed.ready {
        return Task::none();
    }
    let pins: Vec<Value> = if a.collab.connected {
        a.collab
            .snapshot
            .comments
            .iter()
            .filter(|c| c.slide_index == a.idx)
            .map(|c| {
                json!({
                    "id": c.id,
                    "x": c.x,
                    "y": c.y,
                    "authorName": c.author_name,
                    "body": c.body,
                    "resolved": c.resolved,
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let arg = serde_json::to_string(&json!({ "pins": pins })).unwrap_or_else(|_| "{\"pins\":[]}".into());
    a.edit_js(web::call("edit_cmd", &["setPins".into(), arg.into()]))
}

pub fn handle(a: &mut App, m: CollabMsg) -> Task<Msg> {
    match m {
        CollabMsg::Open => {
            a.menu = None;
            a.collab.prefill_from_remote(&a.remote.relay_url, a.remote.room.as_ref());
            a.collab.open = true;
            let mut ts = vec![a.sync()];
            if a.collab.connected {
                if !a.collab.ws_send(ClientCollabCmd::GetSnapshot) {
                    if let Some((u, id, k)) = a.collab.ready_creds() {
                        ts.push(fetch_task(u, id, k));
                    }
                }
            }
            Task::batch(ts)
        }
        CollabMsg::Close => {
            a.collab.open = false;
            a.sync()
        }
        CollabMsg::Url(s) => { a.collab.url = s; Task::none() }
        CollabMsg::RoomId(s) => { a.collab.room_id = s; Task::none() }
        CollabMsg::RoomKey(s) => { a.collab.room_key = s; Task::none() }
        CollabMsg::UserName(s) => { a.collab.user_name = s; Task::none() }
        CollabMsg::CommentDraft(s) => { a.collab.comment_draft = s; Task::none() }
        CollabMsg::CommentX(s) => { a.collab.comment_x = s; Task::none() }
        CollabMsg::CommentY(s) => { a.collab.comment_y = s; Task::none() }
        CollabMsg::BriefDraft(s) => { a.collab.brief_draft = s; Task::none() }
        CollabMsg::AiSummaryDraft(s) => { a.collab.ai_summary_draft = s; Task::none() }
        CollabMsg::ToggleAutoSync(on) => {
            a.collab.auto_sync = on;
            a.collab.status = if on {
                "Đã bật tự động đồng bộ <ghi-nho> & lượt AI.".into()
            } else {
                "Đã tắt tự động đồng bộ (chỉ gửi/nhận thủ công).".into()
            };
            Task::none()
        }
        CollabMsg::JumpSlide(idx) => {
            if let Some(d) = &a.deck {
                if idx < d.slides.len() {
                    a.collab.open = false;
                    return Task::batch([a.update(Msg::Select(idx)), a.sync()]);
                }
            }
            Task::none()
        }
        CollabMsg::StartPinMode => {
            if !a.collab.connected {
                a.collab.error = "Kết nối phòng cộng tác trước khi ghim góp ý trên slide.".into();
                return Task::none();
            }
            a.collab.open = false;
            let mut ts = vec![a.sync()];
            if a.page != Page::Edit {
                ts.push(a.update(Msg::EditOpen));
            }
            if a.ed.ready {
                let arg = json!({ "slide": a.idx + 1 }).to_string();
                ts.push(a.edit_js(web::call("edit_cmd", &["beginPinMode".into(), arg.into()])));
            } else {
                a.toast("Đang mở trình sửa — bấm lại «Ghim góp ý» sau khi slide tải xong.");
            }
            Task::batch(ts)
        }
        CollabMsg::FocusPin(cid) => {
            if !a.collab.connected {
                return Task::none();
            }
            a.collab.open = false;
            let mut ts = vec![a.sync()];
            if a.page != Page::Edit {
                ts.push(a.update(Msg::EditOpen));
            }
            let arg = json!({ "id": cid }).to_string();
            ts.push(sync_pins_to_editor(a));
            ts.push(a.edit_js(web::call("edit_cmd", &["focusPin".into(), arg.into()])));
            Task::batch(ts)
        }
        CollabMsg::PinCommentAt { x, y, body } => {
            let trimmed = body.trim().to_string();
            if trimmed.is_empty() {
                return Task::none();
            }
            a.collab.comment_x = format!("{:.0}", x.clamp(0.0, 1920.0));
            a.collab.comment_y = format!("{:.0}", y.clamp(0.0, 1080.0));
            a.collab.comment_draft = trimmed;
            handle(a, CollabMsg::AddComment)
        }
        CollabMsg::ResolvePin { comment_id, resolved } => {
            handle(a, CollabMsg::ToggleComment(comment_id, resolved))
        }
        CollabMsg::Connect => {
            let Some((u, id, k)) = a.collab.ready_creds() else {
                a.collab.error = "Cần nhập đủ địa chỉ Relay, Mã phòng và Khoá phòng.".into();
                return Task::none();
            };
            a.collab.busy = true;
            a.collab.error.clear();
            connect_ws(a);
            fetch_task(u, id, k)
        }
        CollabMsg::Refresh => {
            if a.collab.ws_send(ClientCollabCmd::GetSnapshot) {
                a.collab.status = "Đang đồng bộ trực tiếp qua WebSocket…".into();
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else {
                a.collab.error = "Cần nhập đủ địa chỉ Relay, Mã phòng và Khoá phòng.".into();
                return Task::none();
            };
            a.collab.busy = true;
            a.collab.error.clear();
            fetch_task(u, id, k)
        }
        CollabMsg::Disconnect => {
            let held = a.collab.held_slide.take();
            let ws_released = if let Some(slide) = held {
                a.collab.ws_send(ClientCollabCmd::ReleaseLock { slide_index: slide })
            } else {
                false
            };
            a.collab.close_ws();
            let creds = a.collab.ready_creds();
            let uid = a.collab.user_id.clone();
            a.collab.connected = false;
            a.collab.busy = false;
            a.collab.status = "Đã ngắt khỏi phòng cộng tác.".into();
            a.collab.snapshot = CollabSnapshot::default();
            let mut ts = vec![sync_pins_to_editor(a)];
            if !ws_released {
                if let (Some(slide), Some((u, id, k))) = (held, creds) {
                    ts.push(Task::perform(
                        async move {
                            let cli = remote::collab::CollabClient::new();
                            let _ = cli.release_lock(&u, &id, &k, slide, &uid).await;
                        },
                        |_| Msg::Ignore,
                    ));
                }
            }
            Task::batch(ts)
        }
        CollabMsg::LockSlide => {
            if !a.collab.connected {
                a.collab.error = "Chưa kết nối phòng cộng tác.".into();
                return Task::none();
            }
            let slide = a.idx;
            a.collab.error.clear();
            if a.collab.ws_send(ClientCollabCmd::AcquireLock { slide_index: slide }) {
                a.collab.status = format!("Đang khoá Slide {}…", slide + 1);
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.acquire_lock(&u, &id, &k, slide, &uid, &uname)
                        .await
                        .map(|_| format!("Đã khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::ReleaseSlide => {
            let slide = a.idx;
            a.collab.error.clear();
            if a.collab.held_slide == Some(slide) {
                a.collab.held_slide = None;
            }
            if a.collab.ws_send(ClientCollabCmd::ReleaseLock { slide_index: slide }) {
                a.collab.status = format!("Đã gửi lệnh nhả khoá Slide {}", slide + 1);
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uid = a.collab.user_id.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.release_lock(&u, &id, &k, slide, &uid)
                        .await
                        .map(|_| format!("Đã nhả khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::RequestUnlock(slide) => {
            a.collab.error.clear();
            let msg = "Xin mở khoá để mình chỉnh sửa slide này.".to_string();
            if a.collab.ws_send(ClientCollabCmd::RequestUnlock {
                slide_index: slide,
                message: msg.clone(),
            }) {
                a.collab.status = format!("Đã gửi yêu cầu mở khoá Slide {}", slide + 1);
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.request_unlock(&u, &id, &k, slide, &uid, &uname, &msg)
                        .await
                        .map(|_| format!("Đã gửi yêu cầu mở khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::AddComment => {
            let body = a.collab.comment_draft.trim().to_string();
            if body.is_empty() {
                a.collab.error = "Nhập nội dung bình luận trước khi ghim.".into();
                return Task::none();
            }
            let x = a.collab.comment_x.trim().parse::<f32>().unwrap_or(960.0).clamp(0.0, 1920.0);
            let y = a.collab.comment_y.trim().parse::<f32>().unwrap_or(240.0).clamp(0.0, 1080.0);
            let slide = a.idx;
            a.collab.comment_draft.clear();
            a.collab.error.clear();
            if a.collab.ws_send(ClientCollabCmd::AddComment {
                slide_index: slide,
                x,
                y,
                body: body.clone(),
            }) {
                a.collab.status = format!("Đã ghim bình luận tại ({x:.0}, {y:.0})");
                a.toast(format!("Đã ghim góp ý tại ({x:.0}, {y:.0})"));
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.add_comment(&u, &id, &k, slide, x, y, &uid, &uname, &body)
                        .await
                        .map(|_| format!("Đã ghim bình luận tại ({x:.0}, {y:.0})"))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::ToggleComment(cid, resolved) => {
            a.collab.error.clear();
            if a.collab.ws_send(ClientCollabCmd::ResolveComment {
                comment_id: cid.clone(),
                resolved,
            }) {
                a.collab.status = if resolved { "Đã đánh dấu xong." } else { "Đã mở lại bình luận." }.into();
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.resolve_comment(&u, &id, &k, &cid, resolved)
                        .await
                        .map(|_| if resolved { "Đã đánh dấu xong." } else { "Đã mở lại bình luận." }.into())
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::LoadLocalBrief => {
            if a.ai.brief.is_empty() {
                a.collab.error = "Bộ slide này chưa có <ghi-nho> cục bộ.".into();
            } else {
                a.collab.brief_draft = format_local_brief(&a.ai.brief);
                a.collab.status = "Đã nạp <ghi-nho> cục bộ.".into();
            }
            Task::none()
        }
        CollabMsg::PushBrief => {
            let md = a.collab.brief_draft.clone();
            a.collab.last_synced_brief_md = md.clone();
            a.collab.error.clear();
            if a.collab.ws_send(ClientCollabCmd::UpdateBrief { markdown: md.clone() }) {
                a.collab.status = "Đã đồng bộ <ghi-nho> lên phòng.".into();
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.update_brief(&u, &id, &k, &md, &uname)
                        .await
                        .map(|_| "Đã đồng bộ <ghi-nho> lên phòng.".into())
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::LoadLastAiTurn => {
            if let Some((_, short)) = extract_last_ai_turn(&a.ai.msgs) {
                a.collab.ai_summary_draft = short;
                a.collab.status = "Đã nạp tóm tắt lượt AI gần nhất.".into();
                a.collab.error.clear();
            } else {
                a.collab.error = "Chưa có lượt AI nào trong bộ slide này.".into();
            }
            Task::none()
        }
        CollabMsg::PushAiTurn => {
            let summary = a.collab.ai_summary_draft.trim().to_string();
            if summary.is_empty() {
                a.collab.error = "Nhập tóm tắt lượt AI trước khi chia sẻ.".into();
                return Task::none();
            }
            let slide = Some(a.idx);
            let prov = a.ai.account.clone();
            let files = a
                .deck
                .as_ref()
                .and_then(|d| d.slides.get(a.idx))
                .map(|s| vec![s.file.clone()])
                .unwrap_or_default();
            a.collab.ai_summary_draft.clear();
            a.collab.error.clear();
            if a.collab.ws_send(ClientCollabCmd::PostAiTurn {
                slide_index: slide,
                provider: prov.clone(),
                summary: summary.clone(),
                files_changed: files.clone(),
            }) {
                a.collab.status = "Đã chia sẻ tóm tắt lượt AI tới cả nhóm.".into();
                return Task::none();
            }
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.add_ai_turn(&u, &id, &k, slide, &uname, &prov, &summary, files)
                        .await
                        .map(|_| "Đã chia sẻ tóm tắt lượt AI tới cả nhóm.".into())
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::GotSnapshot(res) => {
            a.collab.busy = false;
            match res {
                Ok(snap) => {
                    a.collab.connected = true;
                    a.collab.error.clear();
                    if let Some(b) = &snap.brief {
                        if a.collab.brief_draft.trim().is_empty() {
                            a.collab.brief_draft = b.markdown.clone();
                        }
                        a.collab.last_synced_brief_md = b.markdown.clone();
                    }
                    let my_id = a.collab.user_id.clone();
                    a.collab.held_slide = snap.locks.iter().find(|l| l.holder_id == my_id).map(|l| l.slide_index);
                    a.collab.snapshot = snap;
                    if a.collab.status.is_empty() {
                        a.collab.status = "Đã đồng bộ phòng cộng tác.".into();
                    }
                    return sync_pins_to_editor(a);
                }
                Err(e) => {
                    a.collab.connected = false;
                    a.collab.error = e;
                }
            }
            Task::none()
        }
        CollabMsg::GotOp(res) => {
            a.collab.busy = false;
            match res {
                Ok(msg) => {
                    a.collab.status = msg;
                    a.collab.error.clear();
                    if let Some((u, id, k)) = a.collab.ready_creds() {
                        return fetch_task(u, id, k);
                    }
                }
                Err(e) => a.collab.error = e,
            }
            Task::none()
        }
        CollabMsg::GotHeartbeat(res) => {
            if let Err(e) = res {
                a.collab.held_slide = None;
                a.collab.error = format!("Mất gia hạn khoá slide: {e}");
            }
            Task::none()
        }
    }
}

/// Ghi nhận file được lượt AI vừa sửa để đính kèm khi tự chia sẻ `AiTurnSummary`.
pub fn record_ai_files(a: &mut App, files: &[PathBuf]) {
    if !a.collab.connected || !a.collab.auto_sync {
        return;
    }
    let root = a.deck.as_ref().map(|d| d.root.clone());
    for f in files {
        let rel = root
            .as_ref()
            .and_then(|r| f.strip_prefix(r).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        if !rel.is_empty() && !a.collab.pending_ai_files.contains(&rel) {
            a.collab.pending_ai_files.push(rel);
        }
    }
}

/// Tự động đẩy `<ghi-nho>` cục bộ lên phòng khi người dùng / AI cập nhật (`auto_sync`).
pub fn on_local_brief_changed(a: &mut App) -> Task<Msg> {
    if !a.collab.connected || !a.collab.auto_sync {
        return Task::none();
    }
    let md = format_local_brief(&a.ai.brief);
    if md.is_empty() || md == a.collab.last_synced_brief_md {
        return Task::none();
    }
    a.collab.brief_draft = md.clone();
    a.collab.last_synced_brief_md = md.clone();
    if a.collab.ws_send(ClientCollabCmd::UpdateBrief { markdown: md.clone() }) {
        return Task::none();
    }
    let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
    let uname = a.collab.user_name.clone();
    Task::perform(
        async move {
            let cli = remote::collab::CollabClient::new();
            let _ = cli.update_brief(&u, &id, &k, &md, &uname).await;
        },
        |_| Msg::Ignore,
    )
}

/// Tự động chia sẻ tóm tắt lượt AI mới hoàn thành lên phòng (`auto_sync`).
pub fn on_ai_turn_finished(a: &mut App) -> Task<Msg> {
    let files = std::mem::take(&mut a.collab.pending_ai_files);
    if !a.collab.connected || !a.collab.auto_sync {
        return Task::none();
    }
    let Some((msg_id, summary)) = extract_last_ai_turn(&a.ai.msgs) else {
        return Task::none();
    };
    if !msg_id.is_empty() && msg_id == a.collab.last_posted_ai_msg_id {
        return Task::none();
    }
    a.collab.last_posted_ai_msg_id = msg_id;
    let slide = Some(a.idx);
    let prov = a.ai.account.clone();
    if a.collab.ws_send(ClientCollabCmd::PostAiTurn {
        slide_index: slide,
        provider: prov.clone(),
        summary: summary.clone(),
        files_changed: files.clone(),
    }) {
        return Task::none();
    }
    let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
    let uname = a.collab.user_name.clone();
    Task::perform(
        async move {
            let cli = remote::collab::CollabClient::new();
            let _ = cli.add_ai_turn(&u, &id, &k, slide, &uname, &prov, &summary, files).await;
        },
        |_| Msg::Ignore,
    )
}

/// Gọi trong `App::tick()`: rút sự kiện WS trực tiếp & tự gia hạn heartbeat khoá slide mỗi 15 giây.
pub fn tick(a: &mut App) -> Task<Msg> {
    let mut incoming = Vec::new();
    while let Ok(ev) = a.collab.ws_rx.try_recv() {
        incoming.push(ev);
    }

    let mut need_pins = false;
    let mut toasts: Vec<String> = Vec::new();

    for ev in incoming {
        match ev {
            CollabWsEvent::Status(st) => match st {
                CollabWsStatus::Connecting => {
                    a.collab.ws_online = false;
                }
                CollabWsStatus::Online => {
                    a.collab.ws_online = true;
                    a.collab.connected = true;
                    a.collab.busy = false;
                    a.collab.error.clear();
                    a.collab.status = "Đang đồng bộ trực tiếp (WebSocket).".into();
                }
                CollabWsStatus::Offline(why) => {
                    a.collab.ws_online = false;
                    if a.collab.connected {
                        a.collab.status = format!("WS tạm ngắt ({why}) — đang thử nối lại / fallback HTTP.");
                    }
                }
                CollabWsStatus::Fatal(why) => {
                    a.collab.close_ws();
                    a.collab.connected = false;
                    a.collab.busy = false;
                    a.collab.error = why;
                }
            },
            CollabWsEvent::Event(se) => {
                apply_event(&mut a.collab.snapshot, &se);
                let my_id = a.collab.user_id.clone();
                a.collab.held_slide = a
                    .collab
                    .snapshot
                    .locks
                    .iter()
                    .find(|l| l.holder_id == my_id)
                    .map(|l| l.slide_index);
                match se {
                    SlideEvent::Snapshot(snap) => {
                        need_pins = true;
                        if let Some(b) = snap.brief {
                            if b.markdown != a.collab.last_synced_brief_md {
                                a.collab.brief_draft = b.markdown.clone();
                                a.collab.last_synced_brief_md = b.markdown.clone();
                                if a.collab.auto_sync && b.updated_by != a.collab.user_name {
                                    let parsed = parse_shared_brief_markdown(&b.markdown);
                                    a.ai.svc.set_brief_from_shared(&parsed, false);
                                    a.ai.refresh_brief();
                                }
                            }
                        }
                    }
                    SlideEvent::CommentAdd { .. } | SlideEvent::CommentResolve { .. } => {
                        need_pins = true;
                    }
                    SlideEvent::BriefUpdate { brief } => {
                        if brief.markdown != a.collab.last_synced_brief_md {
                            a.collab.brief_draft = brief.markdown.clone();
                            a.collab.last_synced_brief_md = brief.markdown.clone();
                            if a.collab.auto_sync && brief.updated_by != a.collab.user_name {
                                let parsed = parse_shared_brief_markdown(&brief.markdown);
                                a.ai.svc.set_brief_from_shared(&parsed, false);
                                a.ai.refresh_brief();
                                toasts.push(format!("{} đã cập nhật <ghi-nho> chung", brief.updated_by));
                            }
                        }
                    }
                    SlideEvent::LockRequest { request } if request.holder_id == a.collab.user_id => {
                        toasts.push(format!(
                            "{} xin mở khoá Slide {}",
                            request.requester_name,
                            request.slide_index + 1
                        ));
                    }
                    SlideEvent::Error { message } => {
                        a.collab.error = message;
                    }
                    _ => {}
                }
            }
        }
    }

    for msg in toasts {
        a.toast(msg);
    }

    let mut ts = Vec::new();
    if need_pins {
        ts.push(sync_pins_to_editor(a));
    }

    if a.collab.connected {
        if let Some(slide) = a.collab.held_slide {
            let now = now_ms();
            if now - a.collab.last_heartbeat_ms >= LOCK_HEARTBEAT_MS {
                a.collab.last_heartbeat_ms = now;
                if !a.collab.ws_send(ClientCollabCmd::HeartbeatLock { slide_index: slide }) {
                    if let Some((u, id, k)) = a.collab.ready_creds() {
                        let uid = a.collab.user_id.clone();
                        let uname = a.collab.user_name.clone();
                        ts.push(Task::perform(
                            async move {
                                let cli = remote::collab::CollabClient::new();
                                cli.acquire_lock(&u, &id, &k, slide, &uid, &uname).await
                            },
                            |r| Msg::Collab(CollabMsg::GotHeartbeat(r)),
                        ));
                    }
                }
            }
        }
    }

    Task::batch(ts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_last_ai_turn_handles_ai_parts_and_assistant_fallback() {
        let msgs = vec![
            json!({ "id": "u1", "role": "user", "text": "Sửa slide 2" }),
            json!({
                "id": "a1",
                "role": "ai",
                "parts": [
                    { "t": "tool", "label": "Đang sửa" },
                    { "t": "text", "text": "Đã rút gọn tiêu đề" },
                    { "t": "text", "text": "và căn đều 3 cột." }
                ]
            }),
        ];
        let (id, summary) = extract_last_ai_turn(&msgs).unwrap();
        assert_eq!(id, "a1");
        assert!(summary.contains("Đã rút gọn tiêu đề"));
        assert!(summary.contains("căn đều 3 cột"));

        let legacy = vec![json!({ "id": "a2", "role": "assistant", "text": "Phản hồi cũ" })];
        let (id2, s2) = extract_last_ai_turn(&legacy).unwrap();
        assert_eq!(id2, "a2");
        assert_eq!(s2, "Phản hồi cũ");
    }

    #[test]
    fn brief_markdown_roundtrip_preserves_fields_and_items() {
        let rows = vec![
            ("Mục tiêu".into(), "Chốt vòng Seed".into(), "goal".into()),
            ("Người nghe".into(), "Quỹ đầu tư".into(), "audience".into()),
            ("Giọng văn".into(), "Súc tích".into(), "tone".into()),
            ("Hình thức".into(), "Tối giản".into(), "style".into()),
            ("Ràng buộc".into(), "10 slide".into(), "10 slide".into()),
            ("Đã quyết".into(), "Dùng biểu đồ cột".into(), "Dùng biểu đồ cột".into()),
        ];
        let md = format_local_brief(&rows);
        let parsed = parse_shared_brief_markdown(&md);
        assert_eq!(parsed["goal"], "Chốt vòng Seed");
        assert_eq!(parsed["audience"], "Quỹ đầu tư");
        assert_eq!(parsed["tone"], "Súc tích");
        assert_eq!(parsed["style"], "Tối giản");
        let items = parsed["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["kind"], "constraint");
        assert_eq!(items[0]["text"], "10 slide");
        assert_eq!(items[1]["kind"], "decision");
    }
}
