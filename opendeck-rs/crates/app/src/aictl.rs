//! Nối crate `ai` vào app: bộ slide cho trợ lý sửa (FileDeck + báo app khi mở bộ mới),
//! chụp slide cho trợ lý tự xem lại (crate capture), trạng thái khung trò chuyện.

use ai::{AiConfig, AiService, DeckOps, DeckView, FileDeck, Screenshotter};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};

type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// FileDeck của crate ai, thêm: mở bộ mới thì báo app mở theo.
pub struct AppDeck { pub inner: FileDeck, pub opened: Mutex<mpsc::Sender<PathBuf>> }

impl DeckOps for AppDeck {
    fn deck(&self) -> Option<DeckView> { self.inner.deck() }
    fn abs(&self, rel: &str) -> Result<PathBuf, String> { self.inner.abs(rel) }
    fn write_source(&self, rel: &str, html: &str, expect: &str, touch: ai::deckops::Touch) -> Result<ai::deckops::SourceWrite, String> { self.inner.write_source(rel, html, expect, touch) }
    fn write_file(&self, abs: &Path, text: &str, touch: ai::deckops::Touch) -> Result<(), String> { self.inner.write_file(abs, text, touch) }
    fn add_slides(&self, pos: usize, list: &[ai::deckops::NewSlide], touch: ai::deckops::Touch) -> Result<(), String> { self.inner.add_slides(pos, list, touch) }
    fn delete_slide(&self, i: usize, touch: ai::deckops::Touch) -> Result<(), String> { self.inner.delete_slide(i, touch) }
    fn move_slide(&self, from: usize, to: usize, touch: ai::deckops::Touch) -> Result<(), String> { self.inner.move_slide(from, to, touch) }
    fn slide_meta(&self, i: usize, meta: &Map<String, Value>, touch: ai::deckops::Touch) -> Result<(), String> { self.inner.slide_meta(i, meta, touch) }
    fn upload(&self, rel: &str, name: &str, bytes: &[u8], touch: ai::deckops::Touch) -> Result<String, String> { self.inner.upload(rel, name, bytes, touch) }
    fn reload(&self) { self.inner.reload() }
    fn open<'a>(&'a self, dir: &'a Path) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            self.inner.open_dir(dir)?;
            if let Ok(tx) = self.opened.lock() { let _ = tx.send(dir.to_path_buf()); }
            Ok(())
        })
    }
}

/// Chụp slide (trạng thái cuối, rộng 1100) bằng Chrome ẩn cho trợ lý tự xem lại.
pub struct Shots;

impl Screenshotter for Shots {
    fn shoot<'a>(&'a self, dv: &'a DeckView, files: &'a [String]) -> BoxFut<'a, Vec<Option<Vec<u8>>>> {
        Box::pin(async move {
            let none = vec![None; files.len()];
            let Ok(d) = deck::load(&dv.root) else { return none };
            let idx: Vec<usize> = files.iter().filter_map(|f| d.slides.iter().position(|s| &s.file == f)).collect();
            let Ok(cap) = capture::Capturer::launch(capture::LaunchOpts::default()).await else { return none };
            let out: Arc<Mutex<Vec<Option<Vec<u8>>>>> = Arc::new(Mutex::new(none));
            let o2 = out.clone();
            let files2: Vec<String> = files.to_vec();
            let d2 = d.clone();
            let _ = cap.capture_slides(&d, &idx, &capture::CaptureOpts::ai_still(), &capture::Cancel::new(), move |i, r| {
                if let (Ok(b), Some(f)) = (r, d2.slides.get(i).map(|s| s.file.clone())) {
                    if let Some(k) = files2.iter().position(|x| *x == f) { if let Ok(mut v) = o2.lock() { v[k] = Some(b) } }
                }
            }).await;
            cap.close().await;
            let v = out.lock().map(|v| v.clone()).unwrap_or_default();
            v
        })
    }
}

/// Lượt gửi đang chờ xác nhận do vượt ngưỡng token (`aiConfirmThreshold`).
#[derive(Debug, Clone)]
pub struct PendingSend {
    pub text: String,
    pub fresh: bool,
    pub account_id: String,
    pub model_override: Option<String>,
    pub route_badge: String,
    pub route_reason: String,
    pub estimate: ai::router::TokenEstimate,
}

/// Trạng thái khung trò chuyện (ai.js).
pub struct AiUi {
    pub svc: AiService,
    pub deck: Arc<AppDeck>,
    pub opened_rx: mpsc::Receiver<PathBuf>,
    pub key: String,
    pub chat: String,
    pub chats: Vec<(String, String)>,
    pub msgs: Vec<Value>,
    pub running: bool,
    pub queue: Vec<Value>,
    pub accounts: Vec<Value>,
    pub account: String,
    pub files: Vec<Value>,
    pub picked_skills: Vec<String>,
    pub uploading: usize,
    pub input: iced::widget::text_editor::Content,
    pub brief: Vec<(String, String, String)>,
    pub brief_open: bool,
    pub del_sure: bool,
    /// tự gửi kèm trang đang mở
    pub auto: bool,
    pub conn: crate::app::Connect,
    /// lỗi ở ô Tạo slide trang chủ
    pub home_err: Option<String>,
    /// ô nhập ngưỡng cảnh báo token (trong hộp Tài khoản AI)
    pub threshold_in: String,
    /// lượt gửi đang chờ xác nhận khi vượt ngưỡng token
    pub pending_send: Option<PendingSend>,
}

impl AiUi {
    pub fn new(data_dir: &Path, decks_dir: &Path) -> Self {
        let (tx, rx) = mpsc::channel();
        let deck = Arc::new(AppDeck { inner: FileDeck::new(), opened: Mutex::new(tx) });
        let svc = AiService::new(AiConfig { data_dir: data_dir.join("ai"), decks_dir: decks_dir.to_path_buf(), can_install: true, gemini_base: None, home_dir: None }, deck.clone(), Arc::new(Shots));
        AiUi {
            svc, deck, opened_rx: rx, key: String::new(), chat: String::new(), chats: vec![], msgs: vec![], running: false, queue: vec![], accounts: vec![],
            account: String::new(), files: vec![], picked_skills: vec![], uploading: 0, input: iced::widget::text_editor::Content::new(), brief: vec![], brief_open: false, del_sure: false, auto: true, conn: Default::default(), home_err: None, threshold_in: String::new(), pending_send: None,
        }
    }

    /// Đọc lại toàn bộ trạng thái (state()).
    pub fn refresh(&mut self) {
        let r = self.svc.state();
        self.key = r["key"].as_str().unwrap_or("").into();
        self.chat = r["chat"].as_str().unwrap_or("").into();
        self.chats = r["chats"].as_array().map(|a| a.iter().map(|c| (c["id"].as_str().unwrap_or("").into(), c["title"].as_str().unwrap_or("").into())).collect()).unwrap_or_default();
        self.msgs = r["messages"].as_array().cloned().unwrap_or_default();
        self.running = r["running"].as_bool().unwrap_or(false);
        self.queue = r["queue"].as_array().cloned().unwrap_or_default();
        self.del_sure = false;
        self.refresh_brief();
    }

    pub fn refresh_brief(&mut self) {
        let b = self.svc.brief();
        let b = &b["brief"];
        let f = [("goal", "Mục tiêu"), ("audience", "Người nghe"), ("tone", "Giọng văn"), ("style", "Hình thức")];
        let k = |kind: &str| match kind { "decision" => "Đã quyết", "constraint" => "Ràng buộc", "rejected" => "Không muốn", "todo" => "Cần điền", _ => "" }.to_string();
        let mut rows: Vec<(String, String, String)> = f.iter().filter_map(|(key, l)| b[*key].as_str().filter(|s| !s.is_empty()).map(|t| (l.to_string(), t.to_string(), key.to_string()))).collect();
        if let Some(items) = b["items"].as_array() {
            for x in items { let t = x["text"].as_str().unwrap_or("").to_string(); rows.push((k(x["kind"].as_str().unwrap_or("")), t.clone(), t)); }
        }
        self.brief = rows;
    }

    /// Một sự kiện từ dịch vụ.
    pub fn on_ui(&mut self, ev: &ai::UiEvent) -> Option<String> {
        match ev {
            ai::UiEvent::Msg { key, msg } => {
                if *key != self.key { return None }
                let id = msg["id"].clone();
                match self.msgs.iter_mut().find(|m| m["id"] == id) { Some(m) => *m = msg.clone(), None => self.msgs.push(msg.clone()) }
            }
            ai::UiEvent::Running { on } => { self.running = *on; if !*on || self.msgs.len() < 3 { let r = self.svc.state(); self.chats = r["chats"].as_array().map(|a| a.iter().map(|c| (c["id"].as_str().unwrap_or("").into(), c["title"].as_str().unwrap_or("").into())).collect()).unwrap_or_default(); } }
            ai::UiEvent::Reset => self.refresh(),
            ai::UiEvent::Brief { .. } => self.refresh_brief(),
            ai::UiEvent::Queue { queue, restore, error } => {
                self.queue = queue.iter().map(|q| serde_json::to_value(q).unwrap_or(Value::Null)).collect();
                if let Some(items) = restore.as_ref().filter(|r| !r.is_empty()) {
                    let text: Vec<String> = items.iter().filter_map(|x| x["text"].as_str().filter(|s| !s.is_empty()).map(str::to_string)).collect();
                    let cur = self.input.text().trim().to_string();
                    let joined = [text.join("\n\n"), cur].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
                    self.input = iced::widget::text_editor::Content::with_text(&joined);
                    for x in items { if let Some(fs) = x["files"].as_array() { for f in fs { if !self.files.iter().any(|g| g["id"] == f["id"]) { self.files.push(f.clone()) } } } }
                    return Some(error.clone().unwrap_or_else(|| "Đã dừng: tin đang chờ được đưa lại vào ô nhập".into()));
                }
            }
        }
        None
    }

    pub fn set_accounts(&mut self, list: Vec<Value>, want: Option<String>) {
        self.accounts = list;
        let ok = |a: &Value| a["status"]["loggedIn"].as_bool().unwrap_or(false);
        let pick = want.and_then(|w| self.accounts.iter().find(|a| a["id"].as_str() == Some(w.as_str())).cloned())
            .or_else(|| self.accounts.iter().find(|a| ok(a)).cloned()).or_else(|| self.accounts.first().cloned());
        self.account = pick.and_then(|a| a["id"].as_str().map(str::to_string)).unwrap_or_default();
    }

    pub fn account_ok(&self) -> bool {
        self.accounts.iter().find(|a| a["id"].as_str() == Some(self.account.as_str())).is_some_and(|a| a["status"]["loggedIn"].as_bool().unwrap_or(false))
    }

    /// Bước đang làm (để hiện cạnh ô nhập).
    pub fn doing(&self) -> String {
        if !self.running { return String::new() }
        self.msgs.last().and_then(|m| m["parts"].as_array()).and_then(|p| p.iter().rev().find(|x| x["t"] == "tool")).and_then(|p| p["label"].as_str()).map(|l| format!("{l}…")).unwrap_or_else(|| "Đang làm…".into())
    }
}

/// Lỗi cần kết nối lại tài khoản (ai.js: regex đăng nhập/khoá API/401…).
pub fn needs_login(err: &str) -> bool {
    let e = err.to_lowercase();
    ["đăng nhập", "chưa cài", "khoá api", "api key", "log in", "login", "authenticat", "unauthorized", "401"].iter().any(|k| e.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_errors() {
        assert!(needs_login("Chưa đăng nhập Claude"));
        assert!(needs_login("HTTP 401 Unauthorized"));
        assert!(!needs_login("Hết thời gian"));
    }
}
