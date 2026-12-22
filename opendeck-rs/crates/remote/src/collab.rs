//! Giao thức cộng tác phòng thiết kế (`Co-Space-Design`, GĐ 3b).
//! Dùng chung giữa `opendeck` (app desktop) và `opendeck-relay` (máy chủ phòng).
//! Phong bì [`SlideEvent`] có sẵn nhánh [`SlideEvent::CrdtUpdate`] để nâng cấp thẳng lên `yrs`/Yjs sau này.

use serde::{Deserialize, Serialize};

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
}
