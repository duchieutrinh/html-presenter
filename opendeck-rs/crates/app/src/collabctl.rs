//! Điều khiển cộng tác phòng thiết kế (`Co-Space-Design`, GĐ 3b) phía ứng dụng desktop.
//! Dùng giao thức chia sẻ từ `remote::collab`, tự gửi heartbeat gia hạn khoá slide mỗi 15 giây.

use crate::app::{App, Msg};
use iced::Task;
use remote::collab::{CollabSnapshot, SlideLock, LOCK_HEARTBEAT_MS};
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
    BriefDraft(String),
    LoadLocalBrief,
    PushBrief,
    AiSummaryDraft(String),
    LoadLastAiTurn,
    PushAiTurn,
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
}

impl Default for CollabState {
    fn default() -> Self {
        let host = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "ThanhVien".into());
        let uid = format!("desk-{}-{}", host.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect::<String>(), now_ms() % 1_000_000);
        Self {
            open: false,
            url: String::new(),
            room_id: String::new(),
            room_key: String::new(),
            user_id: uid,
            user_name: host,
            connected: false,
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

pub fn handle(a: &mut App, m: CollabMsg) -> Task<Msg> {
    match m {
        CollabMsg::Open => {
            a.menu = None;
            a.collab.prefill_from_remote(&a.remote.relay_url, a.remote.room.as_ref());
            a.collab.open = true;
            let mut ts = vec![a.sync()];
            if a.collab.connected {
                if let Some((u, id, k)) = a.collab.ready_creds() {
                    ts.push(fetch_task(u, id, k));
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
        CollabMsg::JumpSlide(idx) => {
            if let Some(d) = &a.deck {
                if idx < d.slides.len() {
                    a.collab.open = false;
                    return Task::batch([a.update(Msg::Select(idx)), a.sync()]);
                }
            }
            Task::none()
        }
        CollabMsg::Connect | CollabMsg::Refresh => {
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
            let creds = a.collab.ready_creds();
            let uid = a.collab.user_id.clone();
            a.collab.connected = false;
            a.collab.busy = false;
            a.collab.status = "Đã ngắt khỏi phòng cộng tác.".into();
            a.collab.snapshot = CollabSnapshot::default();
            if let (Some(slide), Some((u, id, k))) = (held, creds) {
                return Task::perform(
                    async move {
                        let cli = remote::collab::CollabClient::new();
                        let _ = cli.release_lock(&u, &id, &k, slide, &uid).await;
                    },
                    |_| Msg::Ignore,
                );
            }
            Task::none()
        }
        CollabMsg::LockSlide => {
            let Some((u, id, k)) = a.collab.ready_creds() else {
                a.collab.error = "Chưa kết nối phòng cộng tác.".into();
                return Task::none();
            };
            let slide = a.idx;
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            a.collab.error.clear();
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.acquire_lock(&u, &id, &k, slide, &uid, &uname).await.map(|_| format!("Đã khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::ReleaseSlide => {
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let slide = a.idx;
            let uid = a.collab.user_id.clone();
            a.collab.busy = true;
            a.collab.error.clear();
            if a.collab.held_slide == Some(slide) {
                a.collab.held_slide = None;
            }
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.release_lock(&u, &id, &k, slide, &uid).await.map(|_| format!("Đã nhả khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::RequestUnlock(slide) => {
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            a.collab.error.clear();
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.request_unlock(&u, &id, &k, slide, &uid, &uname, "Xin mở khoá để mình chỉnh sửa slide này.")
                        .await
                        .map(|_| format!("Đã gửi yêu cầu mở khoá Slide {}", slide + 1))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::AddComment => {
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let body = a.collab.comment_draft.trim().to_string();
            if body.is_empty() {
                a.collab.error = "Nhập nội dung bình luận trước khi ghim.".into();
                return Task::none();
            }
            let x = a.collab.comment_x.trim().parse::<f32>().unwrap_or(960.0);
            let y = a.collab.comment_y.trim().parse::<f32>().unwrap_or(240.0);
            let slide = a.idx;
            let uid = a.collab.user_id.clone();
            let uname = a.collab.user_name.clone();
            a.collab.comment_draft.clear();
            a.collab.busy = true;
            a.collab.error.clear();
            Task::perform(
                async move {
                    let cli = remote::collab::CollabClient::new();
                    cli.add_comment(&u, &id, &k, slide, x, y, &uid, &uname, &body)
                        .await
                        .map(|_| format!("Đã ghim bình luận tại ({:.0}, {:.0})", x.clamp(0.0, 1920.0), y.clamp(0.0, 1080.0)))
                },
                |r| Msg::Collab(CollabMsg::GotOp(r)),
            )
        }
        CollabMsg::ToggleComment(cid, resolved) => {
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
                let md = a.ai.brief
                    .iter()
                    .map(|(l, t, _)| format!("- **{l}:** {t}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                a.collab.brief_draft = md;
                a.collab.status = "Đã nạp <ghi-nho> cục bộ.".into();
            }
            Task::none()
        }
        CollabMsg::PushBrief => {
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let md = a.collab.brief_draft.clone();
            let uname = a.collab.user_name.clone();
            a.collab.busy = true;
            a.collab.error.clear();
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
            let last = a.ai.msgs.iter().rev().find(|m| m["role"] == "assistant");
            if let Some(msg) = last {
                let txt = msg["text"].as_str().unwrap_or("").trim();
                let short: String = txt.chars().take(280).collect();
                if !short.is_empty() {
                    a.collab.ai_summary_draft = short;
                    a.collab.status = "Đã nạp tóm tắt lượt AI gần nhất.".into();
                } else {
                    a.collab.error = "Chưa có nội dung phản hồi AI gần nhất.".into();
                }
            } else {
                a.collab.error = "Chưa có lượt AI nào trong bộ slide này.".into();
            }
            Task::none()
        }
        CollabMsg::PushAiTurn => {
            let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
            let summary = a.collab.ai_summary_draft.trim().to_string();
            if summary.is_empty() {
                a.collab.error = "Nhập tóm tắt lượt AI trước khi chia sẻ.".into();
                return Task::none();
            }
            let uname = a.collab.user_name.clone();
            let slide = Some(a.idx);
            let prov = a.ai.account.clone();
            let files = a.deck.as_ref().and_then(|d| d.slides.get(a.idx)).map(|s| vec![s.file.clone()]).unwrap_or_default();
            a.collab.ai_summary_draft.clear();
            a.collab.busy = true;
            a.collab.error.clear();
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
                    }
                    let my_id = a.collab.user_id.clone();
                    a.collab.held_slide = snap.locks.iter().find(|l| l.holder_id == my_id).map(|l| l.slide_index);
                    a.collab.snapshot = snap;
                    if a.collab.status.is_empty() {
                        a.collab.status = "Đã đồng bộ phòng cộng tác.".into();
                    }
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

/// Gọi trong `App::tick()`: tự gia hạn heartbeat khoá slide mỗi 15 giây.
pub fn tick_heartbeat(a: &mut App) -> Task<Msg> {
    if !a.collab.connected {
        return Task::none();
    }
    let Some(slide) = a.collab.held_slide else { return Task::none() };
    let now = now_ms();
    if now - a.collab.last_heartbeat_ms < LOCK_HEARTBEAT_MS {
        return Task::none();
    }
    let Some((u, id, k)) = a.collab.ready_creds() else { return Task::none() };
    a.collab.last_heartbeat_ms = now;
    let uid = a.collab.user_id.clone();
    let uname = a.collab.user_name.clone();
    Task::perform(
        async move {
            let cli = remote::collab::CollabClient::new();
            cli.acquire_lock(&u, &id, &k, slide, &uid, &uname).await
        },
        |r| Msg::Collab(CollabMsg::GotHeartbeat(r)),
    )
}
