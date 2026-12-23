//! Giao thức cộng tác phòng thiết kế (`Co-Space-Design`, GĐ 3b).
//! Dùng chung giữa `opendeck` (app desktop) và `opendeck-relay` (máy chủ phòng).
//! Phong bì [`SlideEvent`] có sẵn nhánh [`SlideEvent::CrdtUpdate`] để nâng cấp thẳng lên `yrs`/Yjs sau này.

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// Chu kỳ app gửi heartbeat gia hạn khoá slide (ms).
pub const LOCK_HEARTBEAT_MS: i64 = 15_000;
/// Thời hạn hết hiệu lực của khoá slide nếu không nhận heartbeat (ms).
pub const LOCK_TIMEOUT_MS: i64 = 45_000;

/// Kích thước chuẩn của canvas slide OpenDeck để kẹp toạ độ comment ghim `(x, y)`.
pub const STAGE_W: f32 = 1920.0;
pub const STAGE_H: f32 = 1080.0;

#[inline]
pub fn is_lock_expired(expires_ms: i64, now_ms: i64) -> bool {
    now_ms >= expires_ms
}

/// Kẹp toạ độ comment ghim về khung `1920×1080` an toàn (chống `NaN`/`Infinity`).
pub fn clamp_pin_xy(x: f32, y: f32) -> (f32, f32) {
    let cx = if x.is_finite() { x.clamp(0.0, STAGE_W) } else { STAGE_W / 2.0 };
    let cy = if y.is_finite() { y.clamp(0.0, STAGE_H) } else { STAGE_H / 2.0 };
    (cx.round(), cy.round())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideLock {
    pub room_id: String,
    pub slide_index: usize,
    pub holder_id: String,
    pub holder_name: String,
    pub acquired_ms: i64,
    pub expires_ms: i64,
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockConflict {
    pub slide_index: usize,
    pub current: SlideLock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockRequest {
    pub id: String,
    pub room_id: String,
    pub slide_index: usize,
    pub requester_id: String,
    pub requester_name: String,
    pub holder_id: String,
    pub message: String,
    pub created_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedComment {
    pub id: String,
    pub room_id: String,
    pub slide_index: usize,
    pub x: f32,
    pub y: f32,
    pub author_id: String,
    pub author_name: String,
    pub body: String,
    pub resolved: bool,
    pub created_ms: i64,
    pub resolved_ms: Option<i64>,
}

/// Ghi nhớ chung `<ghi-nho>` (`deck brief`) đồng bộ toàn phòng.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedBrief {
    pub room_id: String,
    pub markdown: String,
    pub updated_by: String,
    pub updated_ms: i64,
}

/// Tóm tắt một lượt AI chạy xong để cả nhóm nắm bối cảnh mà không chia sẻ API key hay prompt thô.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTurnSummary {
    pub id: String,
    pub room_id: String,
    pub slide_index: Option<usize>,
    pub author_name: String,
    pub provider: String,
    pub summary: String,
    pub files_changed: Vec<String>,
    pub created_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollabSnapshot {
    pub room_id: String,
    pub locks: Vec<SlideLock>,
    pub lock_requests: Vec<LockRequest>,
    pub comments: Vec<PinnedComment>,
    pub brief: Option<SharedBrief>,
    pub ai_turns: Vec<AiTurnSummary>,
    pub server_ms: i64,
}

/// Phong bì sự kiện thời gian thực cho phòng cộng tác (`SyncEngine` → WS clients).
/// Đã chừa sẵn nhánh `CrdtUpdate` để nâng cấp sang CRDT (`yrs`/Yjs) mà không phá wire format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SlideEvent {
    Snapshot(CollabSnapshot),
    LockAcquire {
        lock: SlideLock,
    },
    LockRelease {
        room_id: String,
        slide_index: usize,
        holder_id: String,
    },
    LockRequest {
        request: LockRequest,
    },
    CommentAdd {
        comment: PinnedComment,
    },
    CommentResolve {
        room_id: String,
        comment_id: String,
        resolved: bool,
        resolved_ms: Option<i64>,
    },
    BriefUpdate {
        brief: SharedBrief,
    },
    AiTurnSummary {
        turn: AiTurnSummary,
    },
    /// Nhánh dành sẵn cho đồng bộ đồng thời CRDT (`yrs`/Yjs) ở giai đoạn sau.
    CrdtUpdate {
        room_id: String,
        slide_index: usize,
        doc_id: String,
        update_b64: String,
        author_id: String,
        sent_ms: i64,
    },
    Error {
        message: String,
    },
}

/// Lệnh từ client (app desktop / cộng tác viên) gửi lên WebSocket cộng tác.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientCollabCmd {
    GetSnapshot,
    AcquireLock {
        slide_index: usize,
    },
    HeartbeatLock {
        slide_index: usize,
    },
    ReleaseLock {
        slide_index: usize,
    },
    RequestUnlock {
        slide_index: usize,
        #[serde(default)]
        message: String,
    },
    AddComment {
        slide_index: usize,
        x: f32,
        y: f32,
        body: String,
    },
    ResolveComment {
        comment_id: String,
        resolved: bool,
    },
    UpdateBrief {
        markdown: String,
    },
    PostAiTurn {
        slide_index: Option<usize>,
        provider: String,
        summary: String,
        #[serde(default)]
        files_changed: Vec<String>,
    },
    CrdtUpdate {
        slide_index: usize,
        doc_id: String,
        update_b64: String,
    },
}

/// Tạo URL WebSocket cộng tác từ địa chỉ relay HTTP/HTTPS.
pub fn collab_ws_url(base_url: &str, room_id: &str, room_key: &str, user_id: &str, user_name: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let ws_base = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{trimmed}")
    };
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string();
    format!(
        "{ws_base}/api/rooms/{}/collab/ws?key={}&userId={}&name={}",
        enc(room_id),
        enc(room_key),
        enc(user_id),
        enc(user_name),
    )
}

/// Trạng thái đường kết nối WebSocket phòng cộng tác.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollabWsStatus {
    Connecting,
    Online,
    Offline(String),
    Fatal(String),
}

/// Sự kiện phát từ luồng nền WebSocket về ứng dụng desktop.
#[derive(Debug, Clone, PartialEq)]
pub enum CollabWsEvent {
    Status(CollabWsStatus),
    Event(SlideEvent),
}

/// Tay cầm gửi lệnh lên WebSocket cộng tác và ngắt kết nối an toàn.
#[derive(Debug, Clone)]
pub struct CollabWsHandle {
    tx: mpsc::UnboundedSender<ClientCollabCmd>,
    abort: tokio::task::AbortHandle,
}

impl CollabWsHandle {
    /// Gửi lệnh qua WS đang mở. Trả về `false` nếu luồng nền đã dừng.
    pub fn send(&self, cmd: ClientCollabCmd) -> bool {
        self.tx.send(cmd).is_ok()
    }

    /// Ngắt kết nối WS và huỷ vòng lặp tự nối lại.
    pub fn close(&self) {
        self.abort.abort();
    }
}

/// Áp một [`SlideEvent`] vào [`CollabSnapshot`] cục bộ (thuần hàm, dễ kiểm thử).
pub fn apply_event(snap: &mut CollabSnapshot, ev: &SlideEvent) {
    match ev {
        SlideEvent::Snapshot(next) => *snap = next.clone(),
        SlideEvent::LockAcquire { lock } => {
            if let Some(cur) = snap.locks.iter_mut().find(|l| l.slide_index == lock.slide_index) {
                *cur = lock.clone();
            } else {
                snap.locks.push(lock.clone());
            }
        }
        SlideEvent::LockRelease { slide_index, holder_id, .. } => {
            snap.locks.retain(|l| !(l.slide_index == *slide_index && l.holder_id == *holder_id));
        }
        SlideEvent::LockRequest { request } => {
            if let Some(cur) = snap.lock_requests.iter_mut().find(|r| r.id == request.id) {
                *cur = request.clone();
            } else {
                snap.lock_requests.push(request.clone());
                if snap.lock_requests.len() > 50 {
                    let drop_n = snap.lock_requests.len() - 50;
                    snap.lock_requests.drain(0..drop_n);
                }
            }
        }
        SlideEvent::CommentAdd { comment } => {
            if let Some(cur) = snap.comments.iter_mut().find(|c| c.id == comment.id) {
                *cur = comment.clone();
            } else {
                snap.comments.push(comment.clone());
            }
        }
        SlideEvent::CommentResolve { comment_id, resolved, resolved_ms, .. } => {
            if let Some(c) = snap.comments.iter_mut().find(|c| c.id == *comment_id) {
                c.resolved = *resolved;
                c.resolved_ms = *resolved_ms;
            }
        }
        SlideEvent::BriefUpdate { brief } => {
            snap.brief = Some(brief.clone());
        }
        SlideEvent::AiTurnSummary { turn } => {
            if !snap.ai_turns.iter().any(|t| t.id == turn.id) {
                snap.ai_turns.push(turn.clone());
                if snap.ai_turns.len() > 50 {
                    let drop_n = snap.ai_turns.len() - 50;
                    snap.ai_turns.drain(0..drop_n);
                }
            }
        }
        SlideEvent::CrdtUpdate { .. } | SlideEvent::Error { .. } => {}
    }
}

/// Mở kết nối WebSocket phòng cộng tác chạy nền:
/// tự nối lại theo backoff `1s → 15s`, gửi ping mỗi `20s`, dừng hẳn khi gặp HTTP `403`/`404` hoặc gọi `handle.close()`.
pub fn spawn_collab_ws(
    base_url: String,
    room_id: String,
    room_key: String,
    user_id: String,
    user_name: String,
    on_event: impl Fn(CollabWsEvent) + Send + Sync + 'static,
) -> CollabWsHandle {
    let (tx, mut rx) = mpsc::unbounded_channel::<ClientCollabCmd>();
    let on_event = Arc::new(on_event);
    let url = collab_ws_url(&base_url, &room_id, &room_key, &user_id, &user_name);

    let join = tokio::spawn(async move {
        let mut wait = 1u64;
        loop {
            on_event(CollabWsEvent::Status(CollabWsStatus::Connecting));
            match tokio_tungstenite::connect_async(url.as_str()).await {
                Ok((ws, _)) => {
                    wait = 1;
                    on_event(CollabWsEvent::Status(CollabWsStatus::Online));
                    let (mut sink, mut stream) = ws.split();
                    let mut ping = tokio::time::interval(Duration::from_secs(20));
                    // Bỏ qua tick đầu tiên phát ngay lập tức
                    ping.tick().await;
                    let mut closed_by_caller = false;
                    let why = loop {
                        tokio::select! {
                            cmd = rx.recv() => {
                                match cmd {
                                    Some(c) => {
                                        let raw = serde_json::to_string(&c).unwrap_or_default();
                                        if sink.send(Message::Text(raw.into())).await.is_err() {
                                            break "Mất đường gửi lên máy chủ cộng tác.".to_string();
                                        }
                                    }
                                    None => {
                                        closed_by_caller = true;
                                        let _ = sink.send(Message::Close(None)).await;
                                        break "Đã ngắt kết nối.".to_string();
                                    }
                                }
                            }
                            msg = stream.next() => {
                                match msg {
                                    Some(Ok(Message::Text(t))) => {
                                        if let Ok(ev) = serde_json::from_str::<SlideEvent>(&t) {
                                            on_event(CollabWsEvent::Event(ev));
                                        }
                                    }
                                    Some(Ok(Message::Ping(p))) => {
                                        let _ = sink.send(Message::Pong(p)).await;
                                    }
                                    Some(Ok(Message::Close(_))) | None => {
                                        break "Máy chủ đóng kết nối cộng tác.".to_string();
                                    }
                                    Some(Err(e)) => {
                                        break format!("Lỗi luồng cộng tác: {e}");
                                    }
                                    _ => {}
                                }
                            }
                            _ = ping.tick() => {
                                if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                                    break "Hết kết nối ping cộng tác.".to_string();
                                }
                            }
                        }
                    };
                    on_event(CollabWsEvent::Status(CollabWsStatus::Offline(why)));
                    if closed_by_caller {
                        break;
                    }
                }
                Err(e) => {
                    use tokio_tungstenite::tungstenite::Error::Http;
                    let fatal = match &e {
                        Http(r) if r.status() == 403 => Some("Sai khoá phòng cộng tác (403).".to_string()),
                        Http(r) if r.status() == 404 => Some("Không tìm thấy phòng cộng tác trên máy chủ (404).".to_string()),
                        _ => None,
                    };
                    if let Some(msg) = fatal {
                        on_event(CollabWsEvent::Status(CollabWsStatus::Fatal(msg)));
                        break;
                    }
                    on_event(CollabWsEvent::Status(CollabWsStatus::Offline(format!("Không nối được WS cộng tác: {e}"))));
                }
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            wait = (wait * 2).min(15);
        }
    });

    CollabWsHandle {
        tx,
        abort: join.abort_handle(),
    }
}

/// Client HTTP gọn cho app desktop kết nối API cộng tác của `opendeck-relay`.
pub struct CollabClient {
    http: reqwest::Client,
}

impl Default for CollabClient {
    fn default() -> Self {
        Self::new()
    }
}

impl CollabClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .build()
            .unwrap_or_default();
        Self { http }
    }

    async fn read_err(resp: reqwest::Response) -> String {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(msg) = v.get("error").and_then(serde_json::Value::as_str) {
                return msg.to_string();
            }
        }
        format!("Lỗi máy chủ ({status}).")
    }

    pub async fn snapshot(&self, base_url: &str, room_id: &str, room_key: &str) -> Result<CollabSnapshot, String> {
        let url = format!("{}/api/rooms/{}/collab", base_url.trim_end_matches('/'), room_id.trim());
        let resp = self.http.get(url).bearer_auth(room_key).send().await.map_err(|e| format!("Không kết nối được Relay: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<CollabSnapshot>().await.map_err(|e| format!("Phản hồi snapshot lỗi: {e}"))
    }

    pub async fn acquire_lock(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        slide_index: usize,
        holder_id: &str,
        holder_name: &str,
    ) -> Result<SlideLock, String> {
        let url = format!("{}/api/rooms/{}/collab/locks", base_url.trim_end_matches('/'), room_id.trim());
        let resp = self
            .http
            .post(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({
                "slideIndex": slide_index,
                "holderId": holder_id,
                "holderName": holder_name,
            }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<SlideLock>().await.map_err(|e| format!("Phản hồi khoá lỗi: {e}"))
    }

    pub async fn release_lock(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        slide_index: usize,
        holder_id: &str,
    ) -> Result<bool, String> {
        let enc_id = percent_encoding::utf8_percent_encode(holder_id, percent_encoding::NON_ALPHANUMERIC);
        let url = format!(
            "{}/api/rooms/{}/collab/locks/{slide_index}?holderId={enc_id}",
            base_url.trim_end_matches('/'),
            room_id.trim(),
        );
        let resp = self.http.delete(url).bearer_auth(room_key).send().await.map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        Ok(v.get("released").and_then(serde_json::Value::as_bool).unwrap_or(false))
    }

    pub async fn request_unlock(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        slide_index: usize,
        requester_id: &str,
        requester_name: &str,
        message: &str,
    ) -> Result<LockRequest, String> {
        let url = format!(
            "{}/api/rooms/{}/collab/locks/{slide_index}/request",
            base_url.trim_end_matches('/'),
            room_id.trim(),
        );
        let resp = self
            .http
            .post(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({
                "requesterId": requester_id,
                "requesterName": requester_name,
                "message": message,
            }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<LockRequest>().await.map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add_comment(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        slide_index: usize,
        x: f32,
        y: f32,
        author_id: &str,
        author_name: &str,
        body: &str,
    ) -> Result<PinnedComment, String> {
        let url = format!("{}/api/rooms/{}/collab/comments", base_url.trim_end_matches('/'), room_id.trim());
        let resp = self
            .http
            .post(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({
                "slideIndex": slide_index,
                "x": x,
                "y": y,
                "authorId": author_id,
                "authorName": author_name,
                "body": body,
            }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<PinnedComment>().await.map_err(|e| e.to_string())
    }

    pub async fn resolve_comment(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        comment_id: &str,
        resolved: bool,
    ) -> Result<PinnedComment, String> {
        let url = format!(
            "{}/api/rooms/{}/collab/comments/{comment_id}",
            base_url.trim_end_matches('/'),
            room_id.trim(),
        );
        let resp = self
            .http
            .patch(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({ "resolved": resolved }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<PinnedComment>().await.map_err(|e| e.to_string())
    }

    pub async fn update_brief(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        markdown: &str,
        updated_by: &str,
    ) -> Result<SharedBrief, String> {
        let url = format!("{}/api/rooms/{}/collab/brief", base_url.trim_end_matches('/'), room_id.trim());
        let resp = self
            .http
            .put(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({ "markdown": markdown, "updatedBy": updated_by }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<SharedBrief>().await.map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add_ai_turn(
        &self,
        base_url: &str,
        room_id: &str,
        room_key: &str,
        slide_index: Option<usize>,
        author_name: &str,
        provider: &str,
        summary: &str,
        files_changed: Vec<String>,
    ) -> Result<AiTurnSummary, String> {
        let url = format!("{}/api/rooms/{}/collab/ai-turns", base_url.trim_end_matches('/'), room_id.trim());
        let resp = self
            .http
            .post(url)
            .bearer_auth(room_key)
            .json(&serde_json::json!({
                "slideIndex": slide_index,
                "authorName": author_name,
                "provider": provider,
                "summary": summary,
                "filesChanged": files_changed,
            }))
            .send()
            .await
            .map_err(|e| format!("Lỗi mạng: {e}"))?;
        if !resp.status().is_success() {
            return Err(Self::read_err(resp).await);
        }
        resp.json::<AiTurnSummary>().await.map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_slide_event_including_crdt_envelope() {
        let ev = SlideEvent::CrdtUpdate {
            room_id: "ABC123".into(),
            slide_index: 2,
            doc_id: "s02".into(),
            update_b64: "AQIDBA==".into(),
            author_id: "u1".into(),
            sent_ms: 1_700_000_000_000,
        };
        let raw = serde_json::to_string(&ev).unwrap();
        assert!(raw.contains("\"type\":\"crdtUpdate\""));
        let back: SlideEvent = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, ev);
    }

    #[test]
    fn lock_expiry_and_pin_clamp() {
        assert!(!is_lock_expired(45_000, 44_999));
        assert!(is_lock_expired(45_000, 45_000));
        assert_eq!(clamp_pin_xy(-12.0, 2000.0), (0.0, 1080.0));
        assert_eq!(clamp_pin_xy(f32::NAN, 540.4), (960.0, 540.0));
    }

    #[test]
    fn builds_encoded_ws_url() {
        let url = collab_ws_url("https://relay.example.com/", "AB12CD", "k-secret", "u 1", "Minh Anh");
        assert!(url.starts_with("wss://relay.example.com/api/rooms/AB12CD/collab/ws?"));
        assert!(url.contains("key=k%2Dsecret"));
        assert!(url.contains("userId=u%201"));
        assert!(url.contains("name=Minh%20Anh"));
    }

    #[test]
    fn apply_event_updates_locks_comments_brief_and_ai_turns() {
        let mut snap = CollabSnapshot::default();
        let lock = SlideLock {
            room_id: "R1".into(),
            slide_index: 2,
            holder_id: "u1".into(),
            holder_name: "Minh".into(),
            acquired_ms: 100,
            expires_ms: 45_100,
            version: 1,
        };
        apply_event(&mut snap, &SlideEvent::LockAcquire { lock: lock.clone() });
        assert_eq!(snap.locks.len(), 1);
        assert_eq!(snap.locks[0].holder_name, "Minh");

        // Renew replaces in-place
        let mut renewed = lock;
        renewed.version = 2;
        renewed.expires_ms = 60_000;
        apply_event(&mut snap, &SlideEvent::LockAcquire { lock: renewed });
        assert_eq!(snap.locks.len(), 1);
        assert_eq!(snap.locks[0].version, 2);

        // Wrong holder does not release
        apply_event(&mut snap, &SlideEvent::LockRelease { room_id: "R1".into(), slide_index: 2, holder_id: "u2".into() });
        assert_eq!(snap.locks.len(), 1);
        apply_event(&mut snap, &SlideEvent::LockRelease { room_id: "R1".into(), slide_index: 2, holder_id: "u1".into() });
        assert!(snap.locks.is_empty());

        let c = PinnedComment {
            id: "c1".into(),
            room_id: "R1".into(),
            slide_index: 2,
            x: 400.0,
            y: 300.0,
            author_id: "u2".into(),
            author_name: "Lan".into(),
            body: "Đổi màu tiêu đề".into(),
            resolved: false,
            created_ms: 200,
            resolved_ms: None,
        };
        apply_event(&mut snap, &SlideEvent::CommentAdd { comment: c });
        assert_eq!(snap.comments.len(), 1);
        apply_event(&mut snap, &SlideEvent::CommentResolve {
            room_id: "R1".into(),
            comment_id: "c1".into(),
            resolved: true,
            resolved_ms: Some(300),
        });
        assert!(snap.comments[0].resolved);
        assert_eq!(snap.comments[0].resolved_ms, Some(300));

        apply_event(&mut snap, &SlideEvent::BriefUpdate {
            brief: SharedBrief { room_id: "R1".into(), markdown: "- **Mục tiêu:** Pitch".into(), updated_by: "Minh".into(), updated_ms: 400 },
        });
        assert_eq!(snap.brief.as_ref().unwrap().updated_by, "Minh");

        let turn = AiTurnSummary {
            id: "t1".into(),
            room_id: "R1".into(),
            slide_index: Some(1),
            author_name: "Minh".into(),
            provider: "gemini".into(),
            summary: "Tối ưu bố cục 3 cột".into(),
            files_changed: vec!["slides/02.html".into()],
            created_ms: 500,
        };
        apply_event(&mut snap, &SlideEvent::AiTurnSummary { turn: turn.clone() });
        apply_event(&mut snap, &SlideEvent::AiTurnSummary { turn });
        assert_eq!(snap.ai_turns.len(), 1);
    }
}
