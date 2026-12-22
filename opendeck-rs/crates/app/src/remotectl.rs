//! Nối crate `remote` vào app: bật/tắt máy chủ QR, đường hầm Internet, hỏi đáp/bình chọn,
//! dựng `Snapshot` gửi cho điện thoại (như `snapshot()` của main.js).

use remote::{RemoteDeck, RemoteInfo, RemoteSlide, SharedAudience, Snapshot, TunnelManager, TunnelStatus};
use serde_json::Value;
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RTab { Audience, Presenter }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ETab { Qa, Poll }

/// Câu hỏi gợi ý / bình chọn soạn sẵn trong deck.json (`engage`).
#[derive(Debug, Clone, Default)]
pub struct Engage { pub qa_prep: Vec<(usize, String, String)>, pub polls: Vec<(usize, String, Vec<String>)> }

pub fn read_engage(root: &Path) -> Engage {
    let v: Value = std::fs::read_to_string(root.join("deck.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let e = &v["engage"];
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    Engage {
        qa_prep: e["qaPrep"].as_array().map(|a| a.iter().map(|i| (i["slide"].as_u64().unwrap_or(0) as usize, s(&i["question"]), s(&i["answer"]))).collect()).unwrap_or_default(),
        polls: e["polls"].as_array().map(|a| a.iter().map(|i| (i["slide"].as_u64().unwrap_or(0) as usize, s(&i["question"]),
            i["options"].as_array().map(|o| o.iter().map(s).collect()).unwrap_or_default())).collect()).unwrap_or_default(),
    }
}

pub struct Remote {
    pub server: Option<Arc<remote::RemoteServer>>,
    pub info: RemoteInfo,
    pub audience: SharedAudience,
    pub tunnel: Arc<TunnelManager>,
    pub tunnel_status: TunnelStatus,
    pub tunnel_rx: mpsc::Receiver<TunnelStatus>,
    pub starting: bool,
    pub tab: RTab,
    pub etab: ETab,
    /// "hidden" | "pill" | "card"
    pub qr_mode: String,
    pub qa_open: bool,
    pub reactions_on: bool,
    pub custom_url: String,
    pub poll_q: String,
    pub poll_opts: [String; 4],
    pub last_sent: Option<Snapshot>,
    pub error: String,
    // ───── máy chủ phòng ─────
    pub relay_url: String,
    pub relay_token: String,
    pub room: Option<remote::relay::RoomInfo>,
    pub room_link: Option<remote::relay::RelayRoom>,
    pub relay_host: Option<tokio::task::AbortHandle>,
    pub relay_status: Option<remote::relay::HostStatus>,
    pub relay_tx: Arc<Mutex<mpsc::Sender<remote::relay::HostStatus>>>,
    pub relay_rx: mpsc::Receiver<remote::relay::HostStatus>,
    pub relay_busy: bool,
    pub relay_err: String,
}

impl Remote {
    pub fn new(bin_dir: &Path) -> Self {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let tunnel = Arc::new(TunnelManager::new(bin_dir.to_path_buf(), move |s| { let _ = tx.lock().map(|t| t.send(s)); }));
        let tunnel_status = tunnel.status();
        let (relay_tx, relay_rx) = mpsc::channel();
        Remote {
            server: None, info: RemoteInfo::default(), audience: remote::AudienceState::shared(), tunnel, tunnel_status, tunnel_rx: rx,
            starting: false, tab: RTab::Audience, etab: ETab::Qa, qr_mode: "hidden".into(), qa_open: true, reactions_on: true,
            custom_url: String::new(), poll_q: String::new(), poll_opts: Default::default(), last_sent: None, error: String::new(),
            relay_url: String::new(), relay_token: String::new(), room: None, room_link: None, relay_host: None, relay_status: None,
            relay_tx: Arc::new(Mutex::new(relay_tx)), relay_rx, relay_busy: false, relay_err: String::new(),
        }
    }
    pub fn running(&self) -> bool { self.server.is_some() }
    /// Ngắt khỏi phòng (giữ phòng trong prefs nếu `forget` = false).
    pub fn leave_room(&mut self) {
        if let Some(h) = self.relay_host.take() { h.abort() }
        self.room = None;
        self.room_link = None;
        self.relay_status = None;
        if let Some(srv) = &self.server { self.info = srv.set_room(None) }
    }
    pub fn qa(&self) -> Vec<remote::Question> { self.audience.lock().map(|a| a.qa_list.clone()).unwrap_or_default() }
    pub fn poll(&self) -> Option<remote::Poll> { self.audience.lock().ok().and_then(|a| a.poll.clone()) }
    pub fn apply(&self, name: &str, arg: &Value) -> bool { self.audience.lock().map(|mut a| a.apply_cmd(name, arg)).unwrap_or(false) }
    pub fn cycle_qr(&mut self) {
        self.qr_mode = match self.qr_mode.as_str() { "hidden" => "pill", "pill" => "card", _ => "hidden" }.into();
    }
    /// Câu hỏi đang chiếu lên màn.
    pub fn spotlight(&self) -> Option<remote::Question> { self.qa().into_iter().find(|q| q.spotlight) }
}

fn stable_deck_id(root: &Path) -> String {
    // FNV-1a 64-bit: ổn định qua các lần khởi động, chỉ chứa [0-9a-f] nên luôn an toàn cho URL /watch/<k>/deck/<id>/…
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("d{:012x}", h & 0xffff_ffff_ffff)
}

pub fn remote_deck(d: &deck::Deck) -> RemoteDeck {
    RemoteDeck {
        id: stable_deck_id(&d.root), title: d.title.clone(), size: d.size, root: d.root.clone(),
        slides: d.slides.iter().map(|s| RemoteSlide { file: s.file.clone(), title: s.title.clone(), notes: s.notes.clone() }).collect(),
    }
}

/// ms kể từ epoch
pub fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

/// Hai snapshot giống nhau nếu chỉ khác mốc bắt đầu đồng hồ dưới 1 giây (tránh gửi lại mỗi nhịp).
pub fn same(a: &Snapshot, b: &Snapshot) -> bool {
    let mut a2 = a.clone();
    let mut b2 = b.clone();
    let close = (a.timer.started_at - b.timer.started_at).abs() < 1000;
    a2.timer.started_at = 0;
    b2.timer.started_at = 0;
    close && a2 == b2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_engage_and_compares_snapshots() {
        let d = std::env::temp_dir().join(format!("od-eng-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("deck.json"), r#"{"slides":[],"engage":{"qaPrep":[{"slide":2,"question":"Q","answer":"A"}],"polls":[{"question":"P","options":["x","y"]}]}}"#).unwrap();
        let e = read_engage(&d);
        assert_eq!(e.qa_prep, vec![(2, "Q".into(), "A".into())]);
        assert_eq!(e.polls[0].2, vec!["x".to_string(), "y".to_string()]);
        let a = Snapshot::default();
        let mut b = a.clone();
        b.timer.started_at = 400;
        assert!(same(&a, &b));
        b.timer.started_at = 1500;
        assert!(!same(&a, &b));
        b.timer.started_at = 0;
        b.index = 3;
        assert!(!same(&a, &b));
        let id1 = stable_deck_id(Path::new("E:/slides/a"));
        let id2 = stable_deck_id(Path::new("E:/slides/b"));
        assert!(!id1.is_empty() && id1 == stable_deck_id(Path::new("E:/slides/a")));
        assert_ne!(id1, id2);
        assert!(id1.bytes().all(|c| c.is_ascii_alphanumeric()));
    }
}
