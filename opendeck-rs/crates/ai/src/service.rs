//! Dịch vụ trợ lý AI: giữ cuộc chat theo từng bộ slide, chạy từng lượt, đẩy sự kiện ra giao diện.
//! Chuyển từ src/ai/service.js. Giao diện gọi `api(tên, tham số)` (hoặc các hàm cùng tên) và nghe `events()`.

use crate::accounts::{Account, Accounts};
use crate::ask::{ask, ping, Asker};
use crate::attach::{AttachInfo, Attachments};
use crate::context::{self as C, Built, FileRef, Manifest, Message, Part};
use crate::deckops::{DeckOps, Screenshotter};
use crate::gemini::{check_key, list_models, ModelInfo};
use crate::history::{new_chat, open_book, title_of, Book, Chat};
use crate::mcp::{start_mcp, McpServer, NoTools, ToolHandler};
use crate::prompt::{new_deck_dir, SYSTEM};
use crate::run::{is_unavailable, run_agent, AgentEvent, AgentRun};
use crate::tools::{Content, ToolDef, ToolEnv, Tools, Turn};
use crate::util::{hash, head, mkdir_private, now_ms, rid, write_private, BoxFut};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// Cấu hình dịch vụ.
#[derive(Debug, Clone, Default)]
pub struct AiConfig {
    /// <userData>/ai: tài khoản, cuộc trò chuyện, đính kèm, thư mục chạy CLI
    pub data_dir: PathBuf,
    /// nơi tạo bộ slide mới
    pub decks_dir: PathBuf,
    /// được cài CLI (chủ máy)
    pub can_install: bool,
    /// gốc API Gemini (None = Google / biến HP_GEMINI_URL)
    pub gemini_base: Option<String>,
    /// thư mục nhà (None = $HOME): tìm ~/.claude-* có sẵn
    pub home_dir: Option<PathBuf>,
}

/// Một tin đang chờ (gửi lúc trợ lý đang làm).
#[derive(Debug, Clone, Serialize)]
pub struct QueueView {
    pub id: String,
    pub text: String,
    pub files: Vec<Value>,
}

/// Sự kiện cho giao diện, y như bản JS đẩy trên kênh `ai`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    /// một tin mới/đổi; key = "<bộ>#<cuộc>"
    Msg { key: String, msg: Value },
    /// trợ lý bắt đầu/thôi làm
    Running { on: bool },
    /// hàng chờ đổi; restore = trả các tin về ô nhập
    Queue {
        queue: Vec<QueueView>,
        #[serde(skip_serializing_if = "Option::is_none")]
        restore: Option<Vec<Value>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// đổi cuộc trò chuyện / bộ slide: tải lại state
    Reset,
    /// ghi nhớ đổi
    Brief { key: String },
}

#[derive(Debug, Clone)]
pub enum AiEvent {
    /// gửi lên giao diện (kênh `ai`)
    Ui(UiEvent),
    /// trợ lý vừa đổi các file này (đường dẫn tuyệt đối): app tải lại slide, chụp lại ảnh nhỏ, rồi báo kênh
    /// `ai-changed` với `deckops::changed_slides`.
    Changed(Vec<PathBuf>),
}

/// Tham số `send`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendArgs {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Ghi đè model cho riêng lượt này (Hybrid Smart Routing — không sửa accounts.json).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// [{id, name, kind}] — file đã đính kèm (attach)
    #[serde(default)]
    pub files: Vec<Value>,
    /// slide đang xem (từ 0)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide: Option<i64>,
    /// mã khối đang chọn
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    /// các trang đính kèm (chỉ số từ 0)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<i64>,
    /// mã các kỹ năng người dùng chọn đính kèm (tối đa 6)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
}

struct Queued {
    id: String,
    key: String,
    chat: String,
    args: SendArgs,
}

struct Run {
    key: String,
    keys: Vec<String>,
    chat: String,
    msg: String,
    turn: Arc<Mutex<Turn>>,
    text: String,
    cancel: CancellationToken,
}

#[derive(Default)]
struct State {
    books: HashMap<String, Book>,
    run: Option<Run>,
    queue: Vec<Queued>,
    /// id tin AI → Turn (hoàn tác cả lượt; mất khi tắt app)
    turns: HashMap<String, Arc<Mutex<Turn>>>,
    summarizing: HashSet<String>,
    /// bảng kê ngữ cảnh của từng tin AI (không lưu, không gửi ra giao diện)
    ctx: HashMap<String, Manifest>,
    last_context: Option<Built>,
    pushes: HashMap<String, u64>,
    push_gen: u64,
}

struct Inner {
    cfg: AiConfig,
    ops: Arc<dyn DeckOps>,
    accounts: Arc<Accounts>,
    attach: Attachments,
    library: Arc<crate::library::Library>,
    tools: Tools,
    st: Mutex<State>,
    events: broadcast::Sender<AiEvent>,
    mcp: tokio::sync::Mutex<Option<Arc<McpServer>>>,
    ask_mcp: tokio::sync::Mutex<Option<Arc<McpServer>>>,
    no_summary: AtomicBool,
}

/// Dịch vụ trợ lý AI (rẻ để clone).
#[derive(Clone)]
pub struct AiService {
    inner: Arc<Inner>,
}

type R<T> = Result<T, String>;

fn chat_file(dir: &Path, key: &str) -> PathBuf {
    let h = sha1_smol::Sha1::from(key).digest().to_string();
    dir.join("chat").join(format!("{}.json", &h[..16]))
}

/// Mô hình chọn được trong Cài đặt. Claude dùng tên tắt của Claude Code (luôn trỏ bản mới nhất); Gemini hỏi thẳng Google.
async fn models(a: &Account, base: Option<&str>) -> Vec<ModelInfo> {
    let m = |id: &str, name: &str| ModelInfo { id: id.into(), name: name.into() };
    match a.provider.as_str() {
        "claude" => vec![m("opus", "Opus · mạnh nhất"), m("sonnet", "Sonnet · nhanh, cân bằng"), m("haiku", "Haiku · nhanh nhất")],
        "gemini" => match &a.api_key {
            Some(k) => list_models(k, base).await,
            None => vec![],
        },
        "openai" => {
            let b = a.base_url.as_deref().unwrap_or(crate::api::DEFAULT_OPENAI_BASE);
            crate::api::list_openai_models(b, a.api_key.as_deref()).await
        }
        "ollama" => {
            let b = a.base_url.as_deref().unwrap_or(crate::api::DEFAULT_OLLAMA_BASE);
            crate::api::list_openai_models(b, a.api_key.as_deref()).await
        }
        "anthropic" => match &a.api_key {
            Some(k) => crate::api::list_anthropic_models(a.base_url.as_deref().unwrap_or(crate::api::DEFAULT_ANTHROPIC_BASE), k).await,
            None => vec![],
        },
        _ => vec![],
    }
}

/// Nhãn bước công cụ hiện trong khung chat.
pub fn label(name: &str, i: &Value) -> String {
    let g = |k: &str| i.get(k).filter(|v| !v.is_null()).map(|v| crate::util::js(Some(v))).unwrap_or_default();
    let nums = |k: &str| match i.get(k) {
        Some(Value::Array(a)) => a.iter().map(|x| crate::util::js(Some(x))).collect::<Vec<_>>().join(", "),
        _ => g(k),
    };
    let q = |n: usize| i.get("query").filter(|v| crate::util::truthy(Some(v))).map(|v| format!(": {}", head(&crate::util::js(Some(v)), n))).unwrap_or_default();
    match name {
        "get_deck" => "Xem bộ slide".into(),
        "get_standard" => "Đọc chuẩn slide".into(),
        "read_slide" => format!("Đọc slide {}", g("slide")),
        "write_slide" => format!("Làm lại slide {}", g("slide")),
        "edit_slide" => format!("Sửa slide {}", g("slide")),
        "add_slides" => {
            let n = i.get("slides").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
            let a = i.get("after").and_then(Value::as_f64).unwrap_or(0.0) as i64 + 1;
            if n == 0 { "Thêm slide".into() } else { format!("Thêm slide {a}{}", if n > 1 { format!("–{}", a + n as i64 - 1) } else { String::new() }) }
        }
        "delete_slides" => format!("Xoá slide {}", nums("slides")),
        "move_slide" => format!("Chuyển slide {} → {}", g("from"), g("to")),
        "set_slides_info" => "Viết ghi chú, tiêu đề".into(),
        "set_deck_info" => "Đặt thông tin bài".into(),
        "set_theme" => "Đổi màu cả bộ".into(),
        "create_deck" => format!("Tạo bộ slide {}", if crate::util::truthy(i.get("title")) { format!("“{}”", g("title")) } else { "mới".into() }),
        "view_slides" => format!("Xem lại slide {}", nums("slides")),
        "check_deck" => "Kiểm lỗi cả bộ".into(),
        "read_attachment" => "Đọc tài liệu đính kèm".into(),
        "view_attachment" => "Xem ảnh đính kèm".into(),
        "use_image" => "Đưa ảnh vào bộ slide".into(),
        "read_deck_text" => "Đọc chữ bộ slide".into(),
        "patch_deck_text" => "Sửa chữ theo khối".into(),
        "use_skill" => format!("Dùng kỹ năng: {}", g("id")),
        "read_skill_file" => format!("Đọc tài liệu kỹ năng: {}", g("file")),
        "update_brief" => "Ghi nhớ yêu cầu".into(),
        "search_history" => format!("Tìm lại trong trò chuyện{}", q(40)),
        "read_turn" => format!("Đọc lại lượt {}", g("turn")),
        "WebSearch" => format!("Tìm trên web{}", q(60)),
        "WebFetch" => "Đọc trang web".into(),
        _ => name.into(),
    }
}

// ───── công cụ nhìn thấy dịch vụ (qua Weak để không vòng tham chiếu) ─────

struct Env(Weak<Inner>);

impl ToolEnv for Env {
    fn turn(&self) -> Option<Arc<Mutex<Turn>>> {
        let i = self.0.upgrade()?;
        let st = i.st.lock().unwrap();
        st.run.as_ref().map(|r| r.turn.clone())
    }
    fn files(&self) -> Vec<Value> {
        let Some(i) = self.0.upgrade() else { return vec![] };
        let mut st = i.st.lock().unwrap();
        let (key, chat) = i.mem_chat(&mut st);
        let b = i.book(&mut st, &key);
        b.chat(&chat).map(files_of).unwrap_or_default()
    }
    fn changed(&self, files: Vec<PathBuf>) {
        if let Some(i) = self.0.upgrade() {
            i.emit_changed(files);
        }
    }
    fn new_deck<'a>(&'a self, title: String) -> BoxFut<'a, Result<PathBuf, String>> {
        Box::pin(async move {
            let i = self.0.upgrade().ok_or("Dịch vụ đã tắt")?;
            i.create_deck(&title).await
        })
    }
    fn brief(&self) -> Option<C::Brief> {
        let i = self.0.upgrade()?;
        let mut st = i.st.lock().unwrap();
        let key = i.mem_key(&st);
        Some(i.book(&mut st, &key).brief.clone())
    }
    fn set_brief(&self, upd: &Value) -> Option<C::Brief> {
        let i = self.0.upgrade()?;
        let b = {
            let mut st = i.st.lock().unwrap();
            let key = i.mem_key(&st);
            let book = i.book(&mut st, &key);
            book.brief = C::apply_brief(&book.brief, upd);
            let b = book.brief.clone();
            i.store(&mut st, &key);
            i.emit(UiEvent::Brief { key });
            b
        };
        Some(b)
    }
    fn messages(&self) -> Vec<Message> {
        let Some(i) = self.0.upgrade() else { return vec![] };
        let mut st = i.st.lock().unwrap();
        let running = st.run.as_ref().map(|r| r.msg.clone());
        let (key, chat) = i.mem_chat(&mut st);
        let b = i.book(&mut st, &key);
        b.chat(&chat).map(|c| c.messages.iter().filter(|m| Some(&m.id) != running.as_ref()).cloned().collect()).unwrap_or_default()
    }
}

/// Phục vụ công cụ qua MCP.
struct Handler(Weak<Inner>);
impl ToolHandler for Handler {
    fn tools(&self) -> Vec<ToolDef> {
        crate::tools::TOOLS.clone()
    }
    fn call<'a>(&'a self, name: &'a str, args: Value) -> BoxFut<'a, Result<Vec<Content>, String>> {
        Box::pin(async move {
            let i = self.0.upgrade().ok_or("Dịch vụ đã tắt")?;
            i.tools.call(name, args).await
        })
    }
}

fn files_of(c: &Chat) -> Vec<Value> {
    c.messages.iter().flat_map(|m| m.files.iter().flatten()).filter(|f| f.kind != "page").map(|f| json!({ "id": f.id, "name": f.name, "kind": f.kind })).collect()
}

impl Inner {
    fn emit(&self, ev: UiEvent) {
        let _ = self.events.send(AiEvent::Ui(ev));
    }
    fn emit_changed(&self, files: Vec<PathBuf>) {
        let _ = self.events.send(AiEvent::Changed(files));
    }
    fn deck_key(&self) -> String {
        self.ops.deck().map(|d| d.key()).unwrap_or_default()
    }

    // ───── cuộc chat (lưu theo bộ slide) ─────

    fn book<'a>(&self, st: &'a mut State, key: &str) -> &'a mut Book {
        if !st.books.contains_key(key) {
            let raw = std::fs::read_to_string(chat_file(&self.cfg.data_dir, key)).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok());
            st.books.insert(key.into(), open_book(key, raw.as_ref()));
        }
        st.books.get_mut(key).unwrap()
    }
    /// (khoá bộ đang mở, cuộc đang mở)
    fn now(&self, st: &mut State) -> (String, String) {
        let key = self.deck_key();
        let b = self.book(st, &key);
        let c = b.active_chat().id.clone();
        (key, c)
    }
    /// Sổ mà công cụ ghi nhớ đang nói tới: của lượt đang chạy, không thì của bộ đang mở.
    fn mem_key(&self, st: &State) -> String {
        st.run.as_ref().map(|r| r.key.clone()).unwrap_or_else(|| self.deck_key())
    }
    fn mem_chat(&self, st: &mut State) -> (String, String) {
        match &st.run {
            Some(r) => (r.key.clone(), r.chat.clone()),
            None => self.now(st),
        }
    }
    fn msg_key(&self, st: &mut State) -> String {
        let (k, c) = self.mem_chat(st);
        format!("{k}#{c}")
    }
    fn store(&self, st: &mut State, key: &str) {
        if key.is_empty() {
            return;
        }
        let busy = st.run.as_ref().map(|r| r.chat.clone());
        let b = self.book(st, key);
        while b.chats.len() > 30 {
            match b.chats.iter().position(|c| c.id != b.active && Some(&c.id) != busy.as_ref()) {
                Some(i) => {
                    b.chats.remove(i);
                }
                None => break,
            }
        }
        let chats: Vec<Value> = b
            .chats
            .iter()
            .map(|c| {
                let mut c = c.clone();
                let n = c.messages.len();
                c.messages = c.messages.split_off(n.saturating_sub(200));
                serde_json::to_value(c).unwrap()
            })
            .collect();
        let data = json!({ "key": key, "active": b.active, "brief": b.brief, "chats": chats });
        // ghi ra file tạm rồi đổi tên: tắt máy giữa chừng không hỏng cuộc trò chuyện
        let f = chat_file(&self.cfg.data_dir, key);
        let r = (|| -> std::io::Result<()> {
            mkdir_private(f.parent().unwrap())?;
            let tmp = f.with_extension("json.tmp");
            write_private(&tmp, serde_json::to_string(&data).unwrap().as_bytes())?;
            std::fs::rename(&tmp, &f)
        })();
        if let Err(e) = r {
            eprintln!("Không lưu được cuộc trò chuyện: {e}");
        }
    }
    fn view(&self, st: &State, m: &Message) -> Value {
        let mut v = serde_json::to_value(m).unwrap();
        let t = st.turns.get(&m.id);
        let can = !m.state_is("run") && m.undone != Some(true) && t.is_some_and(|t| !t.lock().unwrap().changed().is_empty());
        v["canUndo"] = can.into();
        v
    }
    /// Tìm một tin (bản ở lượt đang chạy trước).
    fn find_msg(&self, st: &State, id: &str) -> Option<Message> {
        let keys: Vec<String> = st.run.as_ref().map(|r| r.keys.clone()).unwrap_or_default();
        let books = keys.iter().filter_map(|k| st.books.get(k)).chain(st.books.values());
        for b in books {
            for c in &b.chats {
                if let Some(m) = c.messages.iter().find(|m| m.id == id) {
                    return Some(m.clone());
                }
            }
        }
        None
    }
    /// Sửa một tin; mọi bản chép (tạo bộ mới giữa lượt) đổi theo.
    fn update_msg(&self, st: &mut State, id: &str, f: impl FnOnce(&mut Message)) {
        let Some(mut m) = self.find_msg(st, id) else { return };
        f(&mut m);
        for b in st.books.values_mut() {
            for c in &mut b.chats {
                for x in &mut c.messages {
                    if x.id == id {
                        *x = m.clone();
                    }
                }
            }
        }
    }
    fn push_now(&self, st: &mut State, id: &str) {
        st.pushes.remove(id);
        if let Some(m) = self.find_msg(st, id) {
            let key = self.msg_key(st);
            let msg = self.view(st, &m);
            self.emit(UiEvent::Msg { key, msg });
        }
    }
    fn queue_view(st: &State) -> Vec<QueueView> {
        st.queue.iter().map(|q| QueueView { id: q.id.clone(), text: q.args.text.clone(), files: q.args.files.iter().map(|f| json!({ "name": f.get("name") })).collect() }).collect()
    }
    fn emit_queue(&self, st: &State) {
        self.emit(UiEvent::Queue { queue: Self::queue_view(st), restore: None, error: None });
    }
    fn asker_mcp(self: &Arc<Self>) -> BoxFut<'_, R<Arc<McpServer>>> {
        Box::pin(async move {
            let mut g = self.ask_mcp.lock().await;
            if g.is_none() {
                *g = Some(Arc::new(start_mcp(Arc::new(NoTools)).await.map_err(|e| e.to_string())?));
            }
            Ok(g.clone().unwrap())
        })
    }
    async fn mcp(self: &Arc<Self>) -> R<Arc<McpServer>> {
        let mut g = self.mcp.lock().await;
        if g.is_none() {
            *g = Some(Arc::new(start_mcp(Arc::new(Handler(Arc::downgrade(self)))).await.map_err(|e| e.to_string())?));
        }
        Ok(g.clone().unwrap())
    }
}

/// Đẩy tin ra giao diện, gom các lần đổi trong 120 ms.
fn push(inner: &Arc<Inner>, st: &mut State, id: &str) {
    if st.pushes.contains_key(id) {
        return;
    }
    st.push_gen += 1;
    let gen = st.push_gen;
    st.pushes.insert(id.into(), gen);
    let (i, id) = (inner.clone(), id.to_string());
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        let mut st = i.st.lock().unwrap();
        if st.pushes.get(&id) == Some(&gen) {
            i.push_now(&mut st, &id);
        }
    });
}

impl AiService {
    /// Tạo dịch vụ. `ops` = bộ slide đang mở + thao tác ghi; `shots` = chụp slide.
    pub fn new(cfg: AiConfig, ops: Arc<dyn DeckOps>, shots: Arc<dyn Screenshotter>) -> Self {
        let (tx, _) = broadcast::channel(4096);
        let inner = Arc::new_cyclic(|w: &Weak<Inner>| {
            let attach = Attachments::new(&cfg.data_dir);
            let library = Arc::new(crate::library::Library::new(&cfg.data_dir, cfg.home_dir.clone()));
            Inner {
                accounts: Arc::new(match &cfg.home_dir {
                    Some(h) => Accounts::with_home(&cfg.data_dir, h.clone()),
                    None => Accounts::new(&cfg.data_dir),
                }),
                tools: Tools { ops: ops.clone(), shots, attach: attach.clone(), library: library.clone(), env: Arc::new(Env(w.clone())) },
                attach,
                library,
                cfg,
                ops,
                st: Mutex::new(State::default()),
                events: tx,
                mcp: Default::default(),
                ask_mcp: Default::default(),
                no_summary: AtomicBool::new(false),
            }
        });
        AiService { inner }
    }

    /// Nghe sự kiện (mỗi người nghe một bộ nhận).
    pub fn events(&self) -> broadcast::Receiver<AiEvent> {
        self.inner.events.subscribe()
    }
    pub fn accounts(&self) -> &Arc<Accounts> {
        &self.inner.accounts
    }
    pub fn attachments(&self) -> &Attachments {
        &self.inner.attach
    }
    pub fn tools(&self) -> &Tools {
        &self.inner.tools
    }
    /// Gói ngữ cảnh của lượt gần nhất (để kiểm, gỡ lỗi).
    pub fn last_context(&self) -> Option<Built> {
        self.inner.st.lock().unwrap().last_context.clone()
    }
    /// Đang có lượt chạy?
    pub fn running(&self) -> bool {
        self.inner.st.lock().unwrap().run.is_some()
    }
    pub fn queue_len(&self) -> usize {
        self.inner.st.lock().unwrap().queue.len()
    }
    /// Không tự tóm tắt sau lượt (thử nghiệm).
    pub fn set_no_summary(&self, v: bool) {
        self.inner.no_summary.store(v, Ordering::SeqCst);
    }
    /// Cuộc trò chuyện đang mở của bộ đang mở (bản chép).
    pub fn current_chat(&self) -> Chat {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, c) = i.now(&mut st);
        i.book(&mut st, &k).chat(&c).cloned().unwrap()
    }
    /// Sửa thẳng cuộc đang mở (nạp sẵn lịch sử khi thử nghiệm).
    pub fn with_current_chat<T>(&self, f: impl FnOnce(&mut Chat) -> T) -> T {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, c) = i.now(&mut st);
        f(i.book(&mut st, &k).chat_mut(&c).unwrap())
    }

    /// Lưu file người dùng đính kèm (kênh `ai:attach`).
    pub fn attach(&self, name: &str, bytes: &[u8]) -> R<AttachInfo> {
        self.inner.attach.add(name, bytes)
    }

    // ───── lệnh từ giao diện: api(tên, tham số) ─────

    /// Bộ chuyển lệnh y như bản JS: `api("send", [{text, accountId, …}])` → JSON.
    pub async fn api(&self, name: &str, args: Vec<Value>) -> R<Value> {
        let a = |k: usize| args.get(k).cloned().unwrap_or(Value::Null);
        let s = |k: usize| args.get(k).map(|v| crate::util::js_or_empty(Some(v))).unwrap_or_default();
        match name {
            "state" => Ok(self.state()),
            "accounts" => Ok(self.accounts_view(crate::util::truthy(args.first())).await),
            "send" => {
                let sa: SendArgs = serde_json::from_value(if a(0).is_null() { json!({}) } else { a(0) }).map_err(|e| e.to_string())?;
                self.send(sa).await
            }
            "stop" => {
                self.stop();
                Ok(json!({}))
            }
            "unqueue" => Ok(json!({ "item": self.unqueue(&s(0)) })),
            "undo" => self.undo(&s(0)).map(|_| json!({})),
            "clear" | "chatNew" => {
                self.chat_new();
                Ok(json!({}))
            }
            "chatOpen" => self.chat_open(&s(0)).map(|_| json!({})),
            "chatRemove" => self.chat_remove(&s(0)).map(|_| json!({})),
            "newDeck" => {
                let sa: SendArgs = serde_json::from_value(if a(0).is_null() { json!({}) } else { a(0) }).map_err(|e| e.to_string())?;
                self.new_deck(sa).await.map(|_| json!({}))
            }
            "addAccount" => Ok(json!({ "id": self.inner.accounts.add(&s(0), &s(1))? })),
            "updateAccount" => {
                let p = a(1).as_object().cloned().unwrap_or_default();
                self.update_account(&s(0), &p).await.map(|_| json!({}))
            }
            "removeAccount" => self.inner.accounts.remove(&s(0)).map(|_| json!({})),
            "logout" => self.inner.accounts.logout(&s(0)).await.map(|_| json!({})),
            "install" => Ok(json!({ "install": self.install(&s(0))? })),
            "installState" => Ok(json!({ "install": self.inner.accounts.install_state(&s(0)) })),
            "check" => Ok(json!({ "ms": self.check(&s(0)).await? })),
            "models" => Ok(json!({ "list": self.models(&s(0)).await? })),
            "brief" => Ok(self.brief()),
            "briefRemove" => Ok(json!({ "brief": self.brief_remove(&s(0)) })),
            "login" => Ok(json!({ "login": self.inner.accounts.login(&s(0)).await? })),
            "loginState" => Ok(json!({ "login": self.inner.accounts.login_state(&s(0)) })),
            "loginCode" => self.inner.accounts.login_code(&s(0), &s(1)).await.map(|_| json!({})),
            "loginCancel" => {
                self.inner.accounts.cancel_login(&s(0));
                Ok(json!({}))
            }
            _ => Err(format!("Không hỗ trợ {name}")),
        }
    }

    /// { key, chat, chats: [{id,title,at}], messages, running, queue }
    pub fn state(&self) -> Value {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, cid) = i.now(&mut st);
        let b = i.book(&mut st, &k).clone();
        let c = b.chat(&cid).unwrap();
        let chats: Vec<Value> = b.chats.iter().filter(|x| !x.messages.is_empty() || x.id == c.id).map(|x| json!({ "id": x.id, "title": title_of(x), "at": x.messages.last().and_then(|m| m.at).unwrap_or(x.at) })).rev().collect();
        json!({
            "key": format!("{}#{}", b.key, c.id), "chat": c.id, "chats": chats,
            "messages": c.messages.iter().map(|m| i.view(&st, m)).collect::<Vec<_>>(),
            "running": st.run.is_some(), "queue": Inner::queue_view(&st),
        })
    }

    pub async fn accounts_view(&self, quick: bool) -> Value {
        json!({ "list": self.inner.accounts.describe(quick).await, "canInstall": self.inner.cfg.can_install })
    }

    pub fn stop(&self) {
        if let Some(r) = &self.inner.st.lock().unwrap().run {
            r.cancel.cancel();
        }
    }

    /// Bỏ một tin đang chờ → tin đó (để trả về ô nhập).
    pub fn unqueue(&self, id: &str) -> Option<SendArgs> {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let pos = st.queue.iter().position(|x| x.id == id);
        let item = pos.map(|p| st.queue.remove(p).args);
        i.emit_queue(&st);
        item
    }

    pub fn chat_new(&self) {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        let b = i.book(&mut st, &k);
        if !b.active_chat().messages.is_empty() {
            let c = new_chat(vec![]);
            b.active = c.id.clone();
            b.chats.push(c);
            i.store(&mut st, &k);
        }
        i.emit(UiEvent::Reset);
    }

    pub fn chat_open(&self, id: &str) -> R<()> {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        let b = i.book(&mut st, &k);
        if b.chat(id).is_none() {
            return Err("Không còn cuộc trò chuyện này".into());
        }
        b.active = id.into();
        i.store(&mut st, &k);
        i.emit(UiEvent::Reset);
        Ok(())
    }

    pub fn chat_remove(&self, id: &str) -> R<()> {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        if st.run.as_ref().is_some_and(|r| r.chat == id) {
            return Err("Trợ lý đang làm ở cuộc này, bấm dừng trước.".into());
        }
        let b = i.book(&mut st, &k);
        b.chats.retain(|c| c.id != id);
        if b.chats.is_empty() {
            b.chats.push(new_chat(vec![]));
        }
        if b.chat(&b.active.clone()).is_none() {
            b.active = b.chats.last().unwrap().id.clone();
        }
        i.store(&mut st, &k);
        i.emit(UiEvent::Reset);
        Ok(())
    }

    pub async fn update_account(&self, id: &str, p: &Map<String, Value>) -> R<()> {
        let a = &self.inner.accounts;
        let cur = a.need(id)?;
        let k = p.get("apiKey").map(|v| crate::util::js_or_empty(Some(v)).trim().to_string()).unwrap_or_default();
        let b_in = p.get("baseUrl").map(|v| crate::util::js_or_empty(Some(v)).trim().to_string()).unwrap_or_default();
        let eff_base = if !b_in.is_empty() { Some(b_in.as_str()) } else { cur.base_url.as_deref() };
        match cur.provider.as_str() {
            "gemini" if !k.is_empty() => check_key(&k, self.inner.cfg.gemini_base.as_deref()).await?,
            "openai" if !k.is_empty() && !eff_base.is_some_and(crate::api::is_local_url) => {
                crate::api::check_openai(eff_base.unwrap_or(crate::api::DEFAULT_OPENAI_BASE), Some(&k), &cur.label).await?;
            }
            "anthropic" if !k.is_empty() => {
                crate::api::check_anthropic(eff_base.unwrap_or(crate::api::DEFAULT_ANTHROPIC_BASE), &k).await?;
            }
            _ => {}
        }
        a.update(id, p)
    }

    pub fn install(&self, provider: &str) -> R<crate::accounts::InstallState> {
        if !self.inner.cfg.can_install {
            return Err("Chỉ chủ máy mới cài được.".into());
        }
        self.inner.accounts.install(provider)
    }

    /// Hỏi thử tài khoản → số mili giây.
    pub async fn check(&self, account_id: &str) -> R<u64> {
        let i = &self.inner;
        let mcp = i.asker_mcp().await?;
        ping(&Asker { accounts: &i.accounts, data_dir: &i.cfg.data_dir, gemini_base: i.cfg.gemini_base.as_deref(), mcp: &mcp }, account_id).await
    }

    pub async fn models(&self, account_id: &str) -> R<Vec<ModelInfo>> {
        let a = self.inner.accounts.need(account_id)?;
        Ok(models(&a, self.inner.cfg.gemini_base.as_deref()).await)
    }

    /// { brief, text }
    pub fn brief(&self) -> Value {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        let b = &i.book(&mut st, &k).brief;
        json!({ "brief": b, "text": C::brief_text(b) })
    }

    pub fn brief_remove(&self, what: &str) -> C::Brief {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        let b = i.book(&mut st, &k);
        b.brief = C::apply_brief(&b.brief, &json!({ "remove": [what] }));
        let out = b.brief.clone();
        i.store(&mut st, &k);
        i.emit(UiEvent::Brief { key: k });
        out
    }

    /// Cập nhật `<ghi-nho>` từ phòng cộng tác (`emit = false` để tránh vòng lặp phản xạ WS).
    pub fn set_brief_from_shared(&self, upd: &Value, emit: bool) -> C::Brief {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        let (k, _) = i.now(&mut st);
        let b = i.book(&mut st, &k);
        b.brief = C::fix_brief(Some(upd));
        let out = b.brief.clone();
        i.store(&mut st, &k);
        if emit {
            i.emit(UiEvent::Brief { key: k });
        }
        out
    }

    // ───── một lượt ─────

    /// Gửi yêu cầu. Trợ lý đang làm thì xếp hàng → {queued: true}.
    pub async fn send(&self, a: SendArgs) -> R<Value> {
        send(&self.inner, a, false).await
    }

    pub fn undo(&self, id: &str) -> R<()> {
        let i = &self.inner;
        let mut st = i.st.lock().unwrap();
        if st.run.is_some() {
            return Err("Trợ lý đang làm, bấm dừng trước.".into());
        }
        let (k, c) = i.now(&mut st);
        let has = i.book(&mut st, &k).chat(&c).is_some_and(|c| c.messages.iter().any(|m| m.id == id));
        let t = st.turns.get(id).cloned();
        let (true, Some(t)) = (has, t) else { return Err("Không hoàn tác lượt này được nữa (app đã khởi động lại).".into()) };
        let deck = i.ops.deck();
        if deck.is_none_or(|d| d.root != t.lock().unwrap().root) {
            return Err("Lượt này thuộc bộ slide khác.".into());
        }
        let files = t.lock().unwrap().undo()?;
        i.update_msg(&mut st, id, |m| m.undone = Some(true));
        i.ops.reload();
        i.emit_changed(files);
        i.store(&mut st, &k);
        i.push_now(&mut st, id);
        Ok(())
    }

    /// Tạo bộ slide mới từ khuôn rồi làm theo mô tả (ô "Tạo bài bằng AI" ở trang chủ).
    pub async fn new_deck(&self, a: SendArgs) -> R<()> {
        if self.running() {
            return Err("Trợ lý đang làm việc ở bộ slide khác, chờ xong đã.".into());
        }
        if a.text.trim().is_empty() && a.files.is_empty() {
            return Err("Mô tả bài trình bày bạn muốn làm".into());
        }
        let title = chrono::Local::now().format("Bo slide %Y-%m-%d %H%M").to_string();
        self.inner.create_deck(&title).await?;
        let text = if a.text.trim().is_empty() { "Làm bài trình bày từ file đính kèm.".into() } else { a.text.trim().to_string() };
        send(&self.inner, SendArgs { text, account_id: a.account_id, model: a.model, files: a.files, ..Default::default() }, true).await?;
        Ok(())
    }

    /// Tạo bộ mới (công cụ create_deck dùng cùng đường).
    pub async fn create_deck(&self, title: &str) -> R<PathBuf> {
        self.inner.create_deck(title).await
    }

    /// Rà soát chính tả Tầng 0 offline (0 token, chạy ngay cả khi máy yếu hoặc chưa đăng nhập AI).
    pub fn review_offline(&self) -> R<(Vec<edit::spell::SlideText>, Vec<edit::spell::TextIssue>)> {
        crate::spell::review_offline(self.inner.ops.as_ref())
    }

    /// Đọc khoá bộ slide đang mở và bảng băm hiện tại (không sửa gì) để nhận diện slide đã đổi sau lần quét trước.
    pub fn current_deck_slides(&self) -> R<(String, Vec<edit::spell::SlideText>)> {
        let d = self.inner.ops.deck().ok_or("Chưa mở bộ slide nào.")?;
        let slides = crate::spell::extract_deck_texts(self.inner.ops.as_ref(), None)?;
        Ok((d.key(), slides))
    }

    /// Nạp kết quả quét chính tả đã lưu gần nhất của bộ slide đang mở.
    pub fn load_spell_cache(&self) -> Option<crate::spell::SpellCache> {
        let d = self.inner.ops.deck()?;
        crate::spell::load_spell_cache(&self.inner.cfg.data_dir, &d.key())
    }

    /// Lưu kết quả quét chính tả của bộ slide hiện tại (`<dataDir>/spell/<sha1>.json`).
    pub fn save_spell_cache(&self, cache: &crate::spell::SpellCache) {
        let _ = crate::spell::save_spell_cache(&self.inner.cfg.data_dir, cache);
    }

    pub fn library(&self) -> &Arc<crate::library::Library> {
        &self.inner.library
    }

    pub fn skills_list(&self) -> Vec<crate::library::SkillInfo> {
        self.inner.library.list()
    }

    pub fn skill_toggle(&self, id: &str, on: bool) -> R<Vec<crate::library::SkillInfo>> {
        self.inner.library.toggle(id, on)?;
        Ok(self.inner.library.list())
    }

    pub fn skill_read(&self, id: &str) -> R<Value> {
        self.inner.library.read_user(id)
    }

    pub fn skill_save(&self, id: Option<&str>, name: &str, desc: &str, group: &str, guide: &str) -> R<(String, Vec<crate::library::SkillInfo>)> {
        let saved_id = self.inner.library.save_user(id, name, desc, group, guide)?;
        Ok((saved_id, self.inner.library.list()))
    }

    pub fn skill_remove(&self, id: &str) -> R<Vec<crate::library::SkillInfo>> {
        self.inner.library.remove_user(id)?;
        Ok(self.inner.library.list())
    }

    pub fn skill_import(&self, filename: &str, bytes: &[u8]) -> R<(Vec<String>, Vec<crate::library::SkillInfo>)> {
        let names = self.inner.library.import_bytes(filename, bytes)?;
        Ok((names, self.inner.library.list()))
    }

    /// Chọn tài khoản AI sẵn sàng (nếu không chỉ định thì ưu tiên REST API nhanh, bỏ qua Ollama mặc định).
    async fn pick_ai_account(&self, account_id: Option<&str>) -> R<(Account, String)> {
        let all = self.inner.accounts.list();
        let chosen = if let Some(id) = account_id.filter(|s| !s.is_empty()) {
            let acc = all.iter().find(|x| x.id == id).cloned().ok_or("Không tìm thấy tài khoản AI đã chọn.")?;
            let st = self.inner.accounts.status(&acc).await;
            if !st.logged_in {
                return Err(format!("Tài khoản {} chưa sẵn sàng ({}).", acc.label, st.detail));
            }
            acc
        } else {
            let mut order = all.clone();
            order.sort_by_key(|a| match a.provider.as_str() {
                "gemini" => 0,
                "openai" => 1,
                "anthropic" => 2,
                "claude" | "codex" => 3,
                "ollama" => 4,
                _ => 5,
            });
            let mut picked = None;
            for acc in order {
                if acc.provider == "ollama" && acc.base_url.is_none() {
                    continue;
                }
                if self.inner.accounts.status(&acc).await.logged_in {
                    picked = Some(acc);
                    break;
                }
            }
            picked.ok_or("Chưa có tài khoản AI nào sẵn sàng.")?
        };
        let used_label = match chosen.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => format!("{} ({m})", chosen.label.trim()),
            None => chosen.label.trim().to_string(),
        };
        Ok((chosen, used_label))
    }

    /// Đọc `(file_tương_đối, html_gốc)` của slide `slide_num` (1-indexed) để thử nghiệm trong RAM.
    pub fn read_slide_html(&self, slide_num: usize) -> R<(String, String)> {
        let d = self.inner.ops.deck().ok_or("Chưa mở bộ slide nào.")?;
        let idx = slide_num.checked_sub(1).ok_or("Số slide không hợp lệ.")?;
        let s = d.slides.get(idx).ok_or_else(|| format!("Không có slide {slide_num}."))?;
        let abs = self.inner.ops.abs(&s.file)?;
        let html = std::fs::read_to_string(&abs).map_err(|e| format!("Slide {slide_num}: {e}"))?;
        Ok((s.file.clone(), html))
    }

    /// Chạy Skill Sandbox/Eval trên bản sao TRONG RAM của 1 slide mẫu (tuyệt đối không sửa file gốc).
    pub async fn sandbox_eval(&self, req: crate::sandbox::SandboxRequest, cancel: CancellationToken) -> R<crate::sandbox::SandboxResult> {
        let d = self.inner.ops.deck().ok_or("Chưa mở bộ slide nào để làm mẫu thử.")?;
        let (slide_file, orig_html) = self.read_slide_html(req.slide_num)?;
        let mut req = req;
        req.slide_file = slide_file;
        let (chosen, used_label) = self.pick_ai_account(req.account_id.as_deref()).await?;
        let mcp = self.inner.asker_mcp().await?;
        let bin = self.inner.accounts.bin(&chosen.provider);
        let env = self.inner.accounts.env(&chosen);
        crate::sandbox::run_sandbox_in_memory(
            &chosen,
            &used_label,
            bin,
            env,
            &self.inner.cfg.data_dir,
            self.inner.cfg.gemini_base.as_deref(),
            &mcp.url,
            &mcp.token,
            &d.root,
            &orig_html,
            &req,
            cancel,
        )
        .await
    }

    /// Áp dụng kết quả thử nghiệm Sandbox lên slide thật, bọc trong 1 `Turn` để hoàn tác 1 chạm.
    pub fn sandbox_apply(&self, res: &crate::sandbox::SandboxResult) -> R<String> {
        if let Some(e) = &res.guard_error {
            return Err(format!("Bản thử chưa qua kiểm tra an toàn: {e}"));
        }
        let i = &self.inner;
        let deck = i.ops.deck().ok_or("Chưa mở bộ slide nào.")?;
        crate::guard::check_slide(&res.after_html, &res.before_html, &deck.root, &res.slide_file)?;
        let abs = i.ops.abs(&res.slide_file)?;
        let turn_id = format!("sandbox-{}", rid());
        let turn = Arc::new(Mutex::new(Turn::new(&deck.root)));
        let touched = {
            let mut touch = |p: &Path| {
                turn.lock().unwrap().touch(p);
            };
            let wr = i.ops.write_source(&res.slide_file, &res.after_html, &res.base_hash, &mut touch);
            let list = turn.lock().unwrap().seal();
            wr?;
            list
        };
        let mut changed = touched;
        if !changed.contains(&abs) {
            changed.push(abs);
        }
        let mut st = i.st.lock().unwrap();
        st.turns.insert(turn_id.clone(), turn);
        drop(st);
        i.emit_changed(changed);
        Ok(turn_id)
    }

    /// Gợi ý gom nhóm Q&A & trả lời ngắn dựa trên ghi chú diễn giả (`notes`) bằng tài khoản nhanh/rẻ.
    /// Chỉ chạy thủ công khi diễn giả bấm nút; hoàn toàn chỉ đọc, không chạm file bộ slide.
    pub async fn suggest_qa(
        &self,
        router_prefs: &crate::router::RouterPrefs,
        preferred_account_id: Option<&str>,
        available_models: &std::collections::HashMap<String, Vec<String>>,
        qa: Vec<crate::copilot::QaInput>,
        notes: Vec<crate::copilot::SlideNote>,
        unanswered_only: bool,
        cancel: CancellationToken,
    ) -> R<crate::copilot::CopilotResult> {
        let all = self.inner.accounts.list();
        let mut candidates = Vec::with_capacity(all.len());
        let mut ready_fast_rest = false;
        // Xét các tài khoản REST API trước để tránh gọi subprocess CLI không cần thiết khi đã có key nhanh
        let mut ordered = all.clone();
        ordered.sort_by_key(|a| match a.provider.as_str() {
            "gemini" => 0,
            "openai" => 1,
            "anthropic" => 2,
            "claude" | "codex" => 3,
            "ollama" => 4,
            _ => 5,
        });
        for acc in ordered {
            let is_cli = acc.provider == "claude" || acc.provider == "codex";
            let is_skip_ollama = acc.provider == "ollama" && (router_prefs.low_spec_mode || acc.base_url.is_none());
            let in_fast_slot = router_prefs
                .slot_fast
                .as_deref()
                .and_then(|s| s.split("::").next())
                .is_some_and(|id| id.trim() == acc.id);
            let logged_in = if is_skip_ollama || (is_cli && ready_fast_rest && !in_fast_slot) {
                false
            } else {
                let ok = self.inner.accounts.status(&acc).await.logged_in;
                if ok && !is_cli && acc.provider != "ollama" {
                    ready_fast_rest = true;
                }
                ok
            };
            candidates.push(crate::router::CandidateAccount {
                id: acc.id.clone(),
                provider: acc.provider.clone(),
                label: acc.label.clone(),
                model: acc.model.clone(),
                has_custom_base: acc.base_url.is_some(),
                logged_in,
                available_models: available_models.get(&acc.id).cloned().unwrap_or_default(),
            });
        }

        let (mut chosen, used_label, model_short) = if let Some(dec) = crate::router::resolve_route(crate::router::TaskTier::Fast, &candidates, router_prefs, preferred_account_id) {
            let mut acc = all.iter().find(|x| x.id == dec.account_id).cloned().ok_or("Không tìm thấy tài khoản AI đã chọn.")?;
            if let Some(m) = dec.model_override.filter(|s| !s.trim().is_empty()) {
                acc.model = Some(m);
            }
            let lbl = match acc.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                Some(m) => format!("{} ({m})", acc.label.trim()),
                None => acc.label.trim().to_string(),
            };
            (acc, lbl, dec.model_short)
        } else {
            let (acc, lbl) = self.pick_ai_account(preferred_account_id).await?;
            let short = crate::router::short_model_name(&acc.provider, acc.model.as_deref());
            (acc, lbl, short)
        };
        if chosen.provider == "claude" && chosen.model.is_none() {
            chosen.model = Some("haiku".into());
        }

        let mcp = self.inner.asker_mcp().await?;
        let bin = self.inner.accounts.bin(&chosen.provider);
        let env = self.inner.accounts.env(&chosen);
        crate::copilot::run_copilot(
            &chosen,
            &used_label,
            &model_short,
            bin,
            env,
            &self.inner.cfg.data_dir,
            self.inner.cfg.gemini_base.as_deref(),
            &mcp.url,
            &mcp.token,
            &qa,
            &notes,
            unanswered_only,
            cancel,
        )
        .await
    }

    /// Dịch toàn bộ khối chữ bộ slide sang file sidecar `i18n/<lang>.json` bằng model nhanh/rẻ.
    /// Tuyệt đối không sửa file HTML gốc trên đĩa.
    #[allow(clippy::too_many_arguments)]
    pub async fn translate_deck(
        &self,
        router_prefs: &crate::router::RouterPrefs,
        preferred_account_id: Option<&str>,
        available_models: &std::collections::HashMap<String, Vec<String>>,
        slides: Vec<edit::spell::SlideText>,
        lang: String,
        label_override: Option<String>,
        cancel: CancellationToken,
    ) -> R<(edit::i18n::DeckTranslation, usize, String)> {
        let all = self.inner.accounts.list();
        let mut candidates = Vec::with_capacity(all.len());
        let mut ready_fast_rest = false;
        let mut ordered = all.clone();
        ordered.sort_by_key(|a| match a.provider.as_str() {
            "gemini" => 0,
            "openai" => 1,
            "anthropic" => 2,
            "claude" | "codex" => 3,
            "ollama" => 4,
            _ => 5,
        });
        for acc in ordered {
            let is_cli = acc.provider == "claude" || acc.provider == "codex";
            let is_skip_ollama = acc.provider == "ollama" && (router_prefs.low_spec_mode || acc.base_url.is_none());
            let in_fast_slot = router_prefs
                .slot_fast
                .as_deref()
                .and_then(|s| s.split("::").next())
                .is_some_and(|id| id.trim() == acc.id);
            let logged_in = if is_skip_ollama || (is_cli && ready_fast_rest && !in_fast_slot) {
                false
            } else {
                let ok = self.inner.accounts.status(&acc).await.logged_in;
                if ok && !is_cli && acc.provider != "ollama" {
                    ready_fast_rest = true;
                }
                ok
            };
            candidates.push(crate::router::CandidateAccount {
                id: acc.id.clone(),
                provider: acc.provider.clone(),
                label: acc.label.clone(),
                model: acc.model.clone(),
                has_custom_base: acc.base_url.is_some(),
                logged_in,
                available_models: available_models.get(&acc.id).cloned().unwrap_or_default(),
            });
        }
        let (mut chosen, model_short) = if let Some(dec) = crate::router::resolve_route(
            crate::router::TaskTier::Fast,
            &candidates,
            router_prefs,
            preferred_account_id,
        ) {
            let mut acc = all.iter().find(|x| x.id == dec.account_id).cloned().ok_or("Không tìm thấy tài khoản AI đã chọn.")?;
            if let Some(m) = dec.model_override.filter(|s| !s.trim().is_empty()) {
                acc.model = Some(m);
            }
            (acc, dec.model_short)
        } else {
            let (acc, _) = self.pick_ai_account(preferred_account_id).await?;
            let short = crate::router::short_model_name(&acc.provider, acc.model.as_deref());
            (acc, short)
        };
        if chosen.provider == "claude" && chosen.model.is_none() {
            chosen.model = Some("haiku".into());
        }
        let mcp = self.inner.asker_mcp().await?;
        let bin = self.inner.accounts.bin(&chosen.provider);
        let env = self.inner.accounts.env(&chosen);
        let (tr, count) = crate::i18n::run_translate_deck(
            &chosen,
            bin,
            env,
            &self.inner.cfg.data_dir,
            self.inner.cfg.gemini_base.as_deref(),
            &mcp.url,
            &mcp.token,
            &slides,
            &lang,
            label_override.as_deref(),
            cancel,
        )
        .await?;
        Ok((tr, count, model_short))
    }

    /// Đồng sáng tạo bản nháp Brand Kit `.odkit` cùng AI (chỉ tạo bản nháp trong RAM để người dùng xem/chỉnh trước khi lưu).
    #[allow(clippy::too_many_arguments)]
    pub async fn generate_brand_kit(
        &self,
        router_prefs: &crate::router::RouterPrefs,
        preferred_account_id: Option<&str>,
        available_models: &std::collections::HashMap<String, Vec<String>>,
        brief: String,
        hint_name: String,
        hint_colors: String,
        author: String,
        cancel: CancellationToken,
    ) -> R<crate::brandkit_ai::BrandKitDraft> {
        let all = self.inner.accounts.list();
        let mut candidates = Vec::with_capacity(all.len());
        let mut ready_rest = false;
        let mut ordered = all.clone();
        ordered.sort_by_key(|a| match a.provider.as_str() {
            "gemini" => 0,
            "openai" => 1,
            "anthropic" => 2,
            "claude" | "codex" => 3,
            "ollama" => 4,
            _ => 5,
        });
        for acc in ordered {
            let is_cli = acc.provider == "claude" || acc.provider == "codex";
            let is_skip_ollama = acc.provider == "ollama" && (router_prefs.low_spec_mode || acc.base_url.is_none());
            let in_strong_slot = router_prefs
                .slot_strong
                .as_deref()
                .and_then(|s| s.split("::").next())
                .is_some_and(|id| id.trim() == acc.id);
            let logged_in = if is_skip_ollama || (is_cli && ready_rest && !in_strong_slot && preferred_account_id != Some(acc.id.as_str())) {
                false
            } else {
                let ok = self.inner.accounts.status(&acc).await.logged_in;
                if ok && !is_cli && acc.provider != "ollama" {
                    ready_rest = true;
                }
                ok
            };
            candidates.push(crate::router::CandidateAccount {
                id: acc.id.clone(),
                provider: acc.provider.clone(),
                label: acc.label.clone(),
                model: acc.model.clone(),
                has_custom_base: acc.base_url.is_some(),
                logged_in,
                available_models: available_models.get(&acc.id).cloned().unwrap_or_default(),
            });
        }
        let (mut chosen, used_label, model_short) = if let Some(dec) = crate::router::resolve_route(crate::router::TaskTier::Design, &candidates, router_prefs, preferred_account_id) {
            let mut acc = all.iter().find(|x| x.id == dec.account_id).cloned().ok_or("Không tìm thấy tài khoản AI đã chọn.")?;
            if let Some(m) = dec.model_override.filter(|s| !s.trim().is_empty()) {
                acc.model = Some(m);
            }
            let lbl = match acc.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                Some(m) => format!("{} ({m})", acc.label.trim()),
                None => acc.label.trim().to_string(),
            };
            (acc, lbl, dec.model_short)
        } else {
            let (acc, lbl) = self.pick_ai_account(preferred_account_id).await?;
            let short = crate::router::short_model_name(&acc.provider, acc.model.as_deref());
            (acc, lbl, short)
        };
        if chosen.provider == "claude" && chosen.model.is_none() {
            chosen.model = Some("sonnet".into());
        }
        let mcp = self.inner.asker_mcp().await?;
        let bin = self.inner.accounts.bin(&chosen.provider);
        let env = self.inner.accounts.env(&chosen);
        crate::brandkit_ai::run_brandkit_ai(
            &chosen,
            &used_label,
            &model_short,
            bin,
            env,
            &self.inner.cfg.data_dir,
            self.inner.cfg.gemini_base.as_deref(),
            &mcp.url,
            &mcp.token,
            &brief,
            &hint_name,
            &hint_colors,
            &author,
            cancel,
        )
        .await
    }

    /// Rà soát chính tả Tầng 1 bằng AI (hỗ trợ cả `ReviewDepth::Spell` nhanh và `ReviewDepth::DeepLogic` sâu).
    /// Tự bỏ qua CLI/Ollama chưa đăng nhập và ưu tiên REST API nhanh nếu người dùng chưa chọn tài khoản.
    /// Trả `(issues, tên_model_đã_chạy)`.
    pub async fn review_ai(&self, account_id: Option<&str>, slides: Vec<edit::spell::SlideText>, depth: crate::spell::ReviewDepth, cancel: CancellationToken) -> R<(Vec<edit::spell::TextIssue>, String)> {
        let (chosen, used_label) = self.pick_ai_account(account_id).await?;
        let mcp = self.inner.asker_mcp().await?;
        let bin = self.inner.accounts.bin(&chosen.provider);
        let env = self.inner.accounts.env(&chosen);
        let issues = crate::spell::review_slides_ai(
            &chosen,
            bin,
            env,
            &self.inner.cfg.data_dir,
            self.inner.cfg.gemini_base.as_deref(),
            &mcp.url,
            &mcp.token,
            &slides,
            depth,
            cancel,
        )
        .await?;
        Ok((issues, used_label))
    }

    /// Áp dụng các lỗi chính tả đã duyệt (bọc trong 1 `Turn` để hoàn tác 1 chạm!).
    /// Trả `(ApplyReport, undo_turn_id)`.
    pub fn apply_review_patches(&self, patches: &[(usize, edit::spell::TextPatch)], expected_hashes: &HashMap<usize, String>) -> R<(crate::spell::ApplyReport, String)> {
        let i = &self.inner;
        let deck = i.ops.deck().ok_or("Chưa mở bộ slide nào.")?;
        let turn_id = format!("spell-{}", rid());
        let turn = Arc::new(Mutex::new(Turn::new(&deck.root)));
        let mut touched_files = Vec::new();
        let rep = {
            let mut touch = |p: &Path| {
                turn.lock().unwrap().touch(p);
            };
            let r = crate::spell::apply_deck_patches(i.ops.as_ref(), patches, Some(expected_hashes), &mut touch);
            touched_files.extend(turn.lock().unwrap().seal());
            r?
        };
        if !touched_files.is_empty() {
            let mut st = i.st.lock().unwrap();
            st.turns.insert(turn_id.clone(), turn);
            drop(st);
            i.emit_changed(touched_files);
        }
        Ok((rep, turn_id))
    }

    /// Hoàn tác 1 lượt áp dụng từ hộp thoại Rà soát chính tả.
    pub fn undo_review_turn(&self, turn_id: &str) -> R<()> {
        let i = &self.inner;
        let t = {
            let mut st = i.st.lock().unwrap();
            st.turns.remove(turn_id).ok_or("Không tìm thấy lượt sửa để hoàn tác.")?
        };
        let deck = i.ops.deck();
        if deck.is_none_or(|d| d.root != t.lock().unwrap().root) {
            return Err("Lượt sửa này thuộc bộ slide khác.".into());
        }
        let files = t.lock().unwrap().undo()?;
        i.ops.reload();
        i.emit_changed(files);
        Ok(())
    }

    /// Tắt: dừng lượt, huỷ đăng nhập/cài, tắt máy chủ MCP.
    pub fn dispose(&self) {
        self.stop();
        self.inner.accounts.kill_all();
        if let Ok(mut g) = self.inner.mcp.try_lock() {
            if let Some(m) = g.take() {
                m.close();
            }
        }
        if let Ok(mut g) = self.inner.ask_mcp.try_lock() {
            if let Some(m) = g.take() {
                m.close();
            }
        }
    }
}

fn send(inner: &Arc<Inner>, a: SendArgs, fresh: bool) -> BoxFut<'_, R<Value>> {
    Box::pin(async move {
        let i = inner;
        let text = a.text.trim().to_string();
        if text.is_empty() && a.files.is_empty() {
            return Err("Nhập yêu cầu đã".into());
        }
        let mut st = i.st.lock().unwrap();
        if let Some(run) = &st.run {
            if fresh {
                return Err("Trợ lý đang làm việc, chờ xong hoặc bấm dừng.".into());
            }
            if st.queue.len() >= 20 {
                return Err("Đã có nhiều tin đang chờ, đợi trợ lý làm xong đã.".into());
            }
            let q = Queued { id: rid(), key: run.key.clone(), chat: run.chat.clone(), args: SendArgs { text, ..a } };
            st.queue.push(q);
            i.emit_queue(&st);
            return Ok(json!({ "queued": true }));
        }
        let deck = i.ops.deck().ok_or("Chưa mở bộ slide")?;
        let mut account = a.account_id.as_deref().and_then(|id| i.accounts.get(id)).unwrap_or_else(|| i.accounts.list().remove(0));
        if let Some(m) = a.model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            account.model = Some(m.to_string());
        }
        let (key, chat) = i.now(&mut st);
        let mut att = Vec::new();
        for f in &a.files {
            let at = i.attach.get(&crate::util::js(f.get("id")))?;
            att.push(FileRef { id: Some(at.id), name: at.name, kind: at.kind });
        }
        // trang người dùng đính kèm: gửi kèm luôn mã HTML để trợ lý sửa ngay, khỏi đọc lại
        let turn = Arc::new(Mutex::new(Turn::new(&deck.root)));
        let mut pg: Vec<usize> = Vec::new();
        for p in &a.pages {
            if *p >= 0 && (*p as usize) < deck.slides.len() && !pg.contains(&(*p as usize)) {
                pg.push(*p as usize);
            }
        }
        pg.truncate(12);
        let mut room: i64 = 60000;
        let mut page_text = Vec::new();
        for &k in &pg {
            let s = &deck.slides[k];
            let html = i.ops.abs(&s.file).and_then(|p| std::fs::read_to_string(p).map_err(|e| e.to_string()))?;
            let head_ = format!("Slide {} “{}”{}", k + 1, s.title, if s.notes.is_empty() { String::new() } else { format!("\nGhi chú người nói: {}", s.notes) });
            let n = html.encode_utf16().count() as i64;
            if n > room {
                page_text.push(format!("{head_}\n(dài, dùng read_slide để đọc)"));
                continue;
            }
            room -= n;
            turn.lock().unwrap().seen.insert(s.file.clone(), hash(&html));
            page_text.push(format!("{head_}\n<trang-{0}>\n{html}\n</trang-{0}>", k + 1));
        }
        let (skill_block, skill_infos) = i.library.build_picked_block(&a.skills);
        let mut files: Vec<FileRef> = skill_infos.iter().map(|s| FileRef { id: None, name: format!("Kỹ năng: {}", s.name), kind: "page".into() }).collect();
        files.extend(pg.iter().map(|&k| FileRef { id: None, name: format!("Slide {} · {}", k + 1, deck.slides[k].title), kind: "page".into() }));
        files.extend(att.iter().cloned());
        let now = now_ms() as i64;
        let user = Message { id: rid(), role: "user".into(), text: Some(text.clone()), files: Some(files), at: Some(now), ..Default::default() };
        let msg = Message { id: rid(), role: "ai".into(), parts: Some(vec![]), account: Some(account.label.clone()), provider: Some(account.provider.clone()), state: Some("run".into()), at: Some(now), ..Default::default() };
        let prior = {
            let c = i.book(&mut st, &key).chat_mut(&chat).unwrap();
            let n = c.messages.len();
            c.messages.push(user.clone());
            c.messages.push(msg.clone());
            n
        };
        let cancel = CancellationToken::new();
        st.run = Some(Run { key: key.clone(), keys: vec![key.clone()], chat: chat.clone(), msg: msg.id.clone(), turn: turn.clone(), text: text.clone(), cancel: cancel.clone() });
        st.turns.insert(msg.id.clone(), turn);
        i.store(&mut st, &key);
        let mk = i.msg_key(&mut st);
        i.emit(UiEvent::Msg { key: mk, msg: serde_json::to_value(&user).unwrap() });
        i.push_now(&mut st, &msg.id);
        i.emit(UiEvent::Running { on: true });
        drop(st);
        let where_ = match a.slide {
            Some(s) => format!("(Đang xem slide {}{})", s + 1, a.selection.as_ref().filter(|x| !x.is_empty()).map(|x| format!("; khối đang chọn: {}", head(x, 1500))).unwrap_or_default()),
            None => String::new(),
        };
        let ask_text = [
            if fresh { "(Bộ slide này vừa tạo từ khuôn: 5 slide hiện có chỉ là mẫu, thay hết bằng nội dung thật và đặt lại tên bài.)".to_string() } else { where_ },
            skill_block,
            if att.is_empty() {
                String::new()
            } else {
                format!("File đính kèm: {}", att.iter().map(|x| format!("{} (mã {}, {})", x.name, x.id.as_deref().unwrap_or(""), if x.kind == "image" { "ảnh" } else { "tài liệu" })).collect::<Vec<_>>().join(", "))
            },
            if pg.is_empty() {
                String::new()
            } else {
                format!("Trang người dùng đính kèm (yêu cầu nói về {}; mã hiện tại, sửa được ngay):\n\n{}\n\nYêu cầu:", if pg.len() > 1 { "các trang này" } else { "trang này" }, page_text.join("\n\n"))
            },
            if text.is_empty() { "Xem file đính kèm.".into() } else { text.clone() },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
        let (inner2, msg_id) = (inner.clone(), msg.id.clone());
        tokio::spawn(async move {
            if let Err(e) = turn_task(&inner2, account, prior, ask_text).await {
                let mut st = inner2.st.lock().unwrap();
                inner2.update_msg(&mut st, &msg_id, |m| m.error = Some(e));
            }
            finish(&inner2);
        });
        Ok(json!({}))
    })
}

fn finish(i: &Arc<Inner>) {
    let mut st = i.st.lock().unwrap();
    let Some(run) = st.run.as_ref() else { return };
    let (msg_id, keys, key, chat, stopped) = (run.msg.clone(), run.keys.clone(), run.key.clone(), run.chat.clone(), run.cancel.is_cancelled());
    i.update_msg(&mut st, &msg_id, |m| {
        m.state = Some(if stopped { "stop" } else if m.error.as_ref().is_some_and(|e| !e.is_empty()) { "error" } else { "done" }.into());
        for p in m.parts_mut() {
            if p.t == "tool" && p.ok.is_none() {
                p.ok = Some(false);
            }
        }
    });
    i.push_now(&mut st, &msg_id);
    for k in &keys {
        i.store(&mut st, k);
    }
    let msg = i.find_msg(&st, &msg_id);
    let acc = msg.as_ref().and_then(|m| m.account.clone()).and_then(|l| i.accounts.list().into_iter().find(|a| a.label == l)).map(|a| a.id);
    let need = st.ctx.get(&msg_id).is_some_and(|c| c.need_summary);
    if need && !stopped && !i.no_summary.load(Ordering::SeqCst) {
        let i2 = i.clone();
        tokio::spawn(async move {
            summarize(&i2, &key, &chat, acc.as_deref()).await;
        });
    }
    st.run = None;
    i.emit(UiEvent::Running { on: false });
    drain(i, &mut st, stopped);
}

/// Lượt xong: gộp các tin đang chờ thành một lượt mới. Bị dừng, hoặc đã đổi bộ slide/cuộc trò chuyện: trả tin về ô nhập.
fn drain(i: &Arc<Inner>, st: &mut State, stopped: bool) {
    if st.queue.is_empty() {
        return;
    }
    let q = std::mem::take(&mut st.queue);
    let has_deck = i.ops.deck().is_some();
    let (here, chat) = if has_deck { i.now(st) } else { (String::new(), String::new()) };
    let restore: Vec<Value> = q.iter().map(|x| serde_json::to_value(&x.args).unwrap()).collect();
    if stopped || !has_deck || q.iter().any(|x| x.key != here || x.chat != chat) {
        i.emit(UiEvent::Queue { queue: vec![], restore: Some(restore), error: None });
        return;
    }
    let last = q.last().unwrap().args.clone();
    let mut pages: Vec<i64> = Vec::new();
    for p in q.iter().flat_map(|x| x.args.pages.iter()) {
        if !pages.contains(p) {
            pages.push(*p);
        }
    }
    let merged = SendArgs {
        text: q.iter().map(|x| x.args.text.clone()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n"),
        files: q.iter().flat_map(|x| x.args.files.clone()).collect(),
        pages,
        ..last
    };
    i.emit_queue(st);
    let i2 = i.clone();
    tokio::spawn(async move {
        if let Err(e) = send(&i2, merged, false).await {
            i2.emit(UiEvent::Queue { queue: vec![], restore: Some(restore), error: Some(e) });
        }
    });
}

async fn turn_task(i: &Arc<Inner>, account: Account, prior: usize, ask_text: String) -> R<()> {
    let srv = i.mcp().await?;
    let cwd = i.cfg.data_dir.join("sandbox");
    mkdir_private(&cwd).map_err(|e| e.to_string())?;
    let (msg_id, cancel, run_text, message) = {
        let mut st = i.st.lock().unwrap();
        let run = st.run.as_ref().ok_or("Lượt này đã dừng.")?;
        let (key, chat, msg_id, cancel, run_text) = (run.key.clone(), run.chat.clone(), run.msg.clone(), run.cancel.clone(), run.text.clone());
        let deck = i.ops.deck();
        let outline = deck.map(|d| C::outline_of(&d.title, &d.slides.iter().map(|s| (s.title.clone(), !s.notes.is_empty())).collect::<Vec<_>>(), 1500)).unwrap_or_default();
        let b = i.book(&mut st, &key);
        let c = b.chat(&chat).unwrap();
        let built = C::build_context(C::ContextInput {
            messages: &c.messages[..prior.min(c.messages.len())],
            summary: c.summary.as_ref(),
            brief: Some(&b.brief),
            outline: &outline,
            provider: &account.provider,
            ask: &ask_text,
            ..Default::default()
        });
        // bảng kê: tin nào gửi theo cách nào (để kiểm và gỡ lỗi), không hiện ra giao diện
        st.ctx.insert(msg_id.clone(), built.manifest.clone());
        let text = built.text.clone();
        st.last_context = Some(built);
        (msg_id, cancel, run_text, text)
    };
    let moved = Arc::new(AtomicBool::new(false));
    let tools_list = crate::tools::TOOLS.clone();
    let i2 = i.clone();
    let call: crate::run::CallTool = Arc::new(move |n: String, a: Value| -> BoxFut<'static, Result<Vec<Content>, String>> {
        let i3 = i2.clone();
        Box::pin(async move { i3.tools.call(&n, a).await })
    });
    // → lỗi (chuỗi) hoặc None; `moved` = đã làm được gì đó nên không thử lại bằng cách khác.
    let go = |acc: Account, text: String| {
        let (moved, msg_id, cancel, srv, cwd, tools_list) = (moved.clone(), msg_id.clone(), cancel.clone(), srv.clone(), cwd.clone(), tools_list.clone());
        let call = call.clone();
        async move {
            let provider = acc.provider.clone();
            let mut on_event = |ev: AgentEvent| {
                let mut st = i.st.lock().unwrap();
                let mut skip = false;
                i.update_msg(&mut st, &msg_id, |m| {
                    let parts = m.parts_mut();
                    let last_is = |t: &str, parts: &Vec<Part>| parts.last().is_some_and(|p| p.t == t);
                    match ev {
                        AgentEvent::Session { .. } | AgentEvent::End | AgentEvent::Error { .. } => skip = true,
                        AgentEvent::TextEnd => {
                            if last_is("text", parts) {
                                parts.last_mut().unwrap().end = Some(true);
                            }
                            skip = true;
                        }
                        AgentEvent::Text { text } => {
                            if last_is("text", parts) && parts.last().unwrap().end != Some(true) {
                                parts.last_mut().unwrap().text.get_or_insert_with(String::new).push_str(&text);
                            } else {
                                parts.push(Part::text("text", text));
                            }
                        }
                        AgentEvent::Think { text } => {
                            if last_is("think", parts) {
                                parts.last_mut().unwrap().text.get_or_insert_with(String::new).push_str(&text);
                            } else {
                                parts.push(Part::text("think", text));
                            }
                        }
                        AgentEvent::ToolStart { id, name, input } => {
                            moved.store(true, Ordering::SeqCst);
                            let (slides, sum) = C::action_summary(&name, &input);
                            let has = !sum.is_empty();
                            parts.push(Part {
                                t: "tool".into(),
                                id: Some(id),
                                label: Some(label(&name, &input)),
                                name: Some(name),
                                sum: has.then_some(sum),
                                slides: has.then_some(slides),
                                by: Some(provider.clone()),
                                ..Default::default()
                            });
                        }
                        AgentEvent::ToolEnd { id, ok, note } => {
                            if let Some(p) = parts.iter_mut().rev().find(|x| x.t == "tool" && x.id.as_deref() == Some(&id)) {
                                p.ok = Some(ok);
                                if !ok {
                                    p.note = note;
                                }
                            }
                        }
                    }
                });
                if !skip {
                    push(i, &mut st, &msg_id);
                }
            };
            let sys_prompt = format!("{SYSTEM}{}", i.library.prompt());
            run_agent(
                AgentRun {
                    bin: i.accounts.bin(&acc.provider),
                    env: i.accounts.env(&acc),
                    account: &acc,
                    cwd: &cwd,
                    message: &text,
                    system: &sys_prompt,
                    mcp_url: &srv.url,
                    token: &srv.token,
                    tools: &tools_list,
                    call_tool: Some(call),
                    gemini_base: i.cfg.gemini_base.clone(),
                    cancel,
                },
                &mut on_event,
            )
            .await
        }
    };
    let mut cur = account.clone();
    let mut err = go(account.clone(), message.clone()).await;
    // hết lượt / chưa đăng nhập: thử tài khoản khác đang đăng nhập
    if err.as_ref().is_some_and(|e| is_unavailable(e)) && !moved.load(Ordering::SeqCst) && !cancel.is_cancelled() {
        let mut why = vec![format!("{}: {}", account.label, err.clone().unwrap())];
        for acc in i.accounts.list().into_iter().filter(|a| a.id != account.id) {
            if cancel.is_cancelled() {
                break;
            }
            if !i.accounts.status(&acc).await.logged_in {
                continue;
            }
            {
                let mut st = i.st.lock().unwrap();
                let note = format!("{} không dùng được lúc này, chuyển sang {}.", account.label, acc.label);
                i.update_msg(&mut st, &msg_id, |m| {
                    m.parts = Some(vec![Part::text("note", note)]);
                    m.account = Some(acc.label.clone());
                    m.provider = Some(acc.provider.clone());
                });
                push(i, &mut st, &msg_id);
            }
            cur = acc.clone();
            err = go(acc.clone(), message.clone()).await;
            let Some(e) = &err else { break };
            why.push(format!("{}: {e}", acc.label));
            if moved.load(Ordering::SeqCst) || !is_unavailable(e) {
                break;
            }
        }
        if err.is_some() {
            err = Some(why.join("\n"));
        }
    }
    // Giao việc mà chưa đổi gì trên bộ slide: nhắc đúng một lần (thường gặp ở ChatGPT: chỉ trả lời bằng chữ).
    if err.is_none() && !cancel.is_cancelled() && C::is_task(&run_text) {
        let m = i.find_msg(&i.st.lock().unwrap(), &msg_id).unwrap_or_default();
        let did = m.parts().iter().any(|p| p.t == "tool" && p.ok == Some(true) && p.name.as_deref().is_some_and(|n| C::MUTATING.contains(&n)));
        if !did {
            let said = m.parts().iter().filter(|p| p.t == "text").map(|p| p.text.clone().unwrap_or_default()).collect::<Vec<_>>().join("\n").trim().to_string();
            {
                let mut st = i.st.lock().unwrap();
                i.update_msg(&mut st, &msg_id, |m| m.parts_mut().push(Part::text("note", "Trợ lý chưa thay đổi gì trên bộ slide, đã nhắc làm tiếp.")));
                push(i, &mut st, &msg_id);
            }
            let nudge = format!(
                "{message}\n\n(Lần trước bạn chỉ trả lời: “{}” mà chưa thay đổi gì trên bộ slide. Nếu yêu cầu cần sửa slide, hãy làm ngay bằng công cụ. Nếu thật sự thiếu thông tin thì chỉ hỏi lại một câu ngắn.)",
                head(&said, 1500)
            );
            err = go(cur, nudge).await;
        }
    }
    if let Some(e) = err {
        let mut st = i.st.lock().unwrap();
        i.update_msg(&mut st, &msg_id, |m| m.error = Some(e));
    }
    Ok(())
}

/// Tóm tắt dồn các lượt cũ (chạy ngầm sau lượt, lỗi thì thôi): lượt sau gửi bản tóm tắt thay vì cắt bỏ.
async fn summarize(i: &Arc<Inner>, key: &str, chat_id: &str, account_id: Option<&str>) {
    let prompt = {
        let mut st = i.st.lock().unwrap();
        if st.summarizing.contains(chat_id) {
            return;
        }
        let Some(chat) = i.book(&mut st, key).chat(chat_id).cloned() else { return };
        let from = chat.summary.as_ref().filter(|s| !s.upto.is_empty()).map(|s| chat.messages.iter().position(|m| m.id == s.upto).unwrap_or(0)).unwrap_or(0);
        let Some(cut) = C::summary_cut(&chat.messages, from, 6) else { return };
        st.summarizing.insert(chat_id.into());
        let t = C::turn_numbers(&chat.messages);
        // chia đều 60.000 ký tự cho mọi tin, để tin đầu tiên cũng có mặt (không cắt mất phần đầu)
        let each = (60000 / (cut - from).max(1)).clamp(300, 4000);
        let part = chat.messages[from..cut]
            .iter()
            .enumerate()
            .map(|(k, m)| {
                let l = C::line(m, t[from + k]);
                if l.chars().count() > each { head(&l, each) + "…" } else { l }
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let prev = chat.summary.as_ref().filter(|s| !s.text.is_empty()).map(|s| format!("Tóm tắt trước đó:\n{}\n\n", s.text)).unwrap_or_default();
        (format!("{prev}Các lượt tiếp theo:\n{part}\n\nViết lại MỘT bản tóm tắt gộp (tối đa 1200 ký tự, gạch đầu dòng) cho một AI khác đọc để làm tiếp bộ slide này. Giữ: yêu cầu và mong muốn của người dùng, quyết định đã chốt, điều người dùng không muốn, việc đã làm ở slide nào, việc còn dở. Giữ nguyên văn tên riêng, số liệu, mã. Không bịa."), chat.messages[cut].id.clone())
    };
    let (text, upto) = prompt;
    let r = async {
        let mcp = i.asker_mcp().await?;
        ask(&Asker { accounts: &i.accounts, data_dir: &i.cfg.data_dir, gemini_base: i.cfg.gemini_base.as_deref(), mcp: &mcp }, &text, "Bạn tóm tắt hội thoại làm slide. Chỉ trả về bản tóm tắt, không lời dẫn.", account_id).await
    }
    .await;
    let mut st = i.st.lock().unwrap();
    match r {
        Ok(out) => {
            if let Some(c) = i.book(&mut st, key).chat_mut(chat_id) {
                c.summary = Some(C::Summary { text: head(out.trim(), 1500), upto, at: Some(now_ms() as i64) });
            }
            i.store(&mut st, key);
        }
        Err(e) => eprintln!("Không tóm tắt được: {e}"),
    }
    st.summarizing.remove(chat_id);
}

impl Inner {
    // ───── tạo bộ slide ─────
    async fn create_deck(self: &Arc<Self>, title: &str) -> R<PathBuf> {
        let dir = new_deck_dir(&self.cfg.decks_dir, title).map_err(|e| e.to_string())?;
        let dkey = dir.to_string_lossy().into_owned();
        // đặt sẵn để cuộc trò chuyện đang chạy đi theo bộ mới
        let old = {
            let mut st = self.st.lock().unwrap();
            match st.run.as_ref().map(|r| (r.key.clone(), r.chat.clone(), r.turn.clone(), r.msg.clone())) {
                Some((key, chat, turn, msg)) => {
                    let b = self.book(&mut st, &key);
                    let brief = b.brief.clone();
                    let msgs = b.chat(&chat).map(|c| c.messages[c.messages.len().saturating_sub(2)..].to_vec()).unwrap_or_default();
                    let nc = new_chat(msgs);
                    let nt = Arc::new(Mutex::new(Turn::new(&dir)));
                    st.books.insert(dkey.clone(), Book { key: dkey.clone(), active: nc.id.clone(), chats: vec![nc.clone()], brief });
                    st.turns.insert(msg.clone(), nt.clone());
                    let r = st.run.as_mut().unwrap();
                    r.turn = nt;
                    r.key = dkey.clone();
                    r.chat = nc.id;
                    Some((key, chat, turn, msg))
                }
                None => None,
            }
        };
        if let Err(e) = self.ops.open(&dir).await {
            if let Some((key, chat, turn, msg)) = old {
                let mut st = self.st.lock().unwrap();
                st.books.remove(&dkey);
                st.turns.insert(msg, turn.clone());
                if let Some(r) = st.run.as_mut() {
                    r.key = key;
                    r.chat = chat;
                    r.turn = turn;
                }
            }
            return Err(e);
        }
        if old.is_some() {
            {
                let mut st = self.st.lock().unwrap();
                if let Some(r) = st.run.as_mut() {
                    if !r.keys.contains(&dkey) {
                        r.keys.push(dkey.clone());
                    }
                }
                self.store(&mut st, &dkey);
            }
            self.tools.call("set_deck_info", json!({ "title": title })).await?;
        }
        self.emit(UiEvent::Reset);
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deckops::{FileDeck, NoScreens};

    #[test]
    fn set_brief_from_shared_respects_emit_flag() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = AiConfig {
            data_dir: tmp.path().join("ai"),
            decks_dir: tmp.path().join("decks"),
            can_install: false,
            gemini_base: None,
            home_dir: Some(tmp.path().join("home")),
        };
        let svc = AiService::new(cfg, Arc::new(FileDeck::new()), Arc::new(NoScreens));
        let mut rx = svc.events();

        let b = svc.set_brief_from_shared(
            &json!({
                "goal": "Pitch Series A",
                "audience": "Nhà đầu tư",
                "items": [{ "kind": "constraint", "text": "Tối đa 12 slide" }]
            }),
            false,
        );
        assert_eq!(b.goal, "Pitch Series A");
        assert_eq!(b.audience, "Nhà đầu tư");
        assert_eq!(b.items.len(), 1);
        assert!(rx.try_recv().is_err(), "emit = false không được phát UiEvent::Brief");

        svc.set_brief_from_shared(&json!({ "goal": "Cập nhật có emit" }), true);
        assert!(matches!(rx.try_recv(), Ok(AiEvent::Ui(UiEvent::Brief { .. }))));
    }
}
