//! Trạng thái trình chiếu gửi cho điện thoại (giống `snapshot()` trong main.js) và phần tương tác
//! của khán giả (hỏi đáp, bình chọn) — phần này dùng chung giữa app và máy chủ.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Số câu hỏi giữ lại tối đa (câu mới nhất ở đầu danh sách).
pub const QA_MAX: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Timer {
    pub running: bool,
    /// ms kể từ epoch
    pub started_at: i64,
    pub acc: i64,
    pub target_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draw {
    /// "laser" | "pen" | null
    pub mode: Option<String>,
    pub color: String,
}
impl Default for Draw {
    fn default() -> Self { Self { mode: None, color: "#ff3b30".into() } }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Question {
    pub id: String,
    pub author: String,
    pub text: String,
    /// ms kể từ epoch
    pub at: i64,
    pub answered: bool,
    pub spotlight: bool,
    /// Số slide (1-indexed) khán giả đang xem lúc gửi câu hỏi (CHỈ dùng nội bộ cho diễn giả & AI, không lộ ra màn khán giả).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PollOption {
    pub text: String,
    pub votes: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Poll {
    pub id: String,
    pub question: String,
    pub options: Vec<PollOption>,
    pub open: bool,
    pub show_on_audience: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LangOption {
    pub code: String,
    pub label: String,
}

/// Giống `snapshot()` của main.js (JSON camelCase).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub index: usize,
    /// "black" | "white" | "end" | null
    pub screen: Option<String>,
    pub showing: bool,
    pub single: bool,
    pub view: String,
    pub timer: Timer,
    pub step: u32,
    pub step_total: u32,
    pub draw: Draw,
    pub max_reached: usize,
    /// "hidden" | "pill" | "card"
    pub audience_qr: String,
    pub qa_open: bool,
    pub reactions_on: bool,
    pub qa_list: Vec<Question>,
    pub poll: Option<Poll>,
    pub total: usize,
    pub digits: String,
    pub lang: String,
    /// Bật/tắt chế độ cho phép khán giả tự chọn ngôn ngữ xem slide trên điện thoại.
    #[serde(default)]
    pub i18n_open: bool,
    /// Danh sách ngôn ngữ được diễn giả MỞ cho khán giả (hiển thị trong `watch.html`).
    #[serde(default)]
    pub i18n_langs: Vec<LangOption>,
    /// Toàn bộ gói ngôn ngữ có sẵn trong bộ slide (CHỈ gửi trong `presenter_payload`, không lộ ra màn khán giả).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub i18n_all_langs: Vec<LangOption>,
    /// Trạng thái AI Co-pilot (CHỈ gửi trong `presenter_payload`, tuyệt đối không gửi trong `audience_payload`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copilot: Option<Value>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            index: 0,
            screen: None,
            showing: false,
            single: false,
            view: "audience".into(),
            timer: Timer::default(),
            step: 0,
            step_total: 0,
            draw: Draw::default(),
            max_reached: 0,
            audience_qr: "hidden".into(),
            qa_open: true,
            reactions_on: true,
            qa_list: Vec::new(),
            poll: None,
            total: 0,
            digits: String::new(),
            lang: "vi".into(),
            i18n_open: false,
            i18n_langs: Vec::new(),
            i18n_all_langs: Vec::new(),
            copilot: None,
        }
    }
}

/// Bộ slide mà máy chủ được phép phục vụ (file đọc từ `root`).
#[derive(Debug, Clone, Default)]
pub struct RemoteDeck {
    /// Mã bộ slide trong URL `/watch/<k>/deck/<id>/…`; rỗng thì không kiểm tra.
    pub id: String,
    pub title: String,
    pub size: (u32, u32),
    pub root: PathBuf,
    pub slides: Vec<RemoteSlide>,
}

#[derive(Debug, Clone, Default)]
pub struct RemoteSlide {
    /// Đường dẫn tương đối trong `root`, ví dụ "slides/01.html".
    pub file: String,
    pub title: String,
    pub notes: String,
}

/// Hỏi đáp + bình chọn. App và máy chủ dùng chung qua [`SharedAudience`]:
/// máy chủ thêm câu hỏi / phiếu bầu (kiểm tra ngay để trả lời điện thoại), app xử lý lệnh của diễn giả.
#[derive(Debug, Default)]
pub struct AudienceState {
    pub qa_list: Vec<Question>,
    pub poll: Option<Poll>,
    voters: HashSet<String>,
}

pub type SharedAudience = Arc<Mutex<AudienceState>>;

pub(crate) fn rand_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl AudienceState {
    pub fn shared() -> SharedAudience { Arc::new(Mutex::new(Self::default())) }

    /// Câu hỏi mới lên đầu; giữ tối đa [`QA_MAX`] câu.
    pub fn submit_question(&mut self, author: &str, text: &str) -> Question {
        self.submit_question_at(author, text, None)
    }

    /// Như [`submit_question`] nhưng kèm `slide` (1-indexed) khán giả đang xem lúc đặt câu hỏi (chỉ lưu nội bộ cho diễn giả/AI).
    pub fn submit_question_at(&mut self, author: &str, text: &str, slide: Option<usize>) -> Question {
        let q = Question {
            id: rand_hex(4),
            author: author.into(),
            text: text.into(),
            at: now_ms(),
            answered: false,
            spotlight: false,
            slide: slide.filter(|&n| n >= 1),
        };
        self.qa_list.insert(0, q.clone());
        self.qa_list.truncate(QA_MAX);
        q
    }

    /// Đảo "đã trả lời"; đã trả lời thì thôi chiếu.
    pub fn qa_answer(&mut self, id: &str) -> bool {
        match self.qa_list.iter_mut().find(|q| q.id == id) {
            Some(q) => {
                q.answered = !q.answered;
                if q.answered { q.spotlight = false; }
                true
            }
            None => false,
        }
    }

    /// Chiếu / thôi chiếu một câu (chỉ một câu được chiếu một lúc).
    pub fn qa_spotlight(&mut self, id: &str) {
        let on = self.qa_list.iter().find(|q| q.id == id).map(|q| !q.spotlight).unwrap_or(false);
        for q in &mut self.qa_list { q.spotlight = q.id == id && on; }
    }

    /// Đánh dấu nhiều câu hỏi là đã trả lời (dùng khi trả lời xong cả nhóm Co-pilot) và tắt spotlight của các câu đó.
    pub fn qa_answer_batch(&mut self, ids: &[String]) {
        if ids.is_empty() { return; }
        for q in &mut self.qa_list {
            if ids.iter().any(|id| id == &q.id) {
                q.answered = true;
                q.spotlight = false;
            }
        }
    }

    pub fn qa_delete(&mut self, id: &str) { self.qa_list.retain(|q| q.id != id); }

    /// Tạo bình chọn mới (2–4 lựa chọn, bỏ ô trống). Sai thì không làm gì, trả false.
    pub fn poll_create(&mut self, question: &str, options: &[String]) -> bool {
        let question = question.trim();
        let opts: Vec<String> = options.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).take(4).collect();
        if question.is_empty() || opts.len() < 2 { return false; }
        self.voters.clear();
        self.poll = Some(Poll {
            id: rand_hex(4),
            question: question.into(),
            options: opts.into_iter().map(|text| PollOption { text, votes: 0 }).collect(),
            open: true,
            show_on_audience: true,
        });
        true
    }

    /// Mỗi người bầu một lần; bình chọn phải đang mở và lựa chọn hợp lệ.
    pub fn poll_vote(&mut self, option: &Value, voter: &str) -> bool {
        let Some(p) = self.poll.as_mut() else { return false };
        let Some(i) = option.as_f64().filter(|f| f.fract() == 0.0 && *f >= 0.0) else { return false };
        let i = i as usize;
        if !p.open || i >= p.options.len() || self.voters.contains(voter) { return false; }
        self.voters.insert(voter.to_string());
        p.options[i].votes += 1;
        true
    }

    pub fn poll_toggle_show(&mut self) { if let Some(p) = &mut self.poll { p.show_on_audience = !p.show_on_audience; } }
    pub fn poll_close(&mut self) { if let Some(p) = &mut self.poll { p.open = false; } }
    pub fn poll_clear(&mut self) { self.voters.clear(); self.poll = None; }

    /// Xử lý các lệnh qa*/poll* của main.js `run()`. Trả true nếu là lệnh của phần này
    /// (app nên phát lại trạng thái sau đó).
    pub fn apply_cmd(&mut self, name: &str, arg: &Value) -> bool {
        let id = arg.as_str().unwrap_or("");
        match name {
            "qaAnswer" => { self.qa_answer(id); }
            "qaAnswerBatch" => {
                if let Some(arr) = arg.as_array() {
                    let ids: Vec<String> = arr.iter().filter_map(Value::as_str).map(str::to_string).collect();
                    self.qa_answer_batch(&ids);
                }
            }
            "qaSpotlight" => self.qa_spotlight(id),
            "qaDelete" => self.qa_delete(id),
            "pollCreate" => {
                let q = arg.get("question").and_then(Value::as_str).unwrap_or("");
                let opts: Vec<String> = arg.get("options").and_then(Value::as_array)
                    .map(|a| a.iter().map(|v| match v { Value::String(s) => s.clone(), Value::Null => String::new(), o => o.to_string() }).collect())
                    .unwrap_or_default();
                self.poll_create(q, &opts);
            }
            "pollToggleShow" => self.poll_toggle_show(),
            "pollClose" => self.poll_close(),
            "pollClear" => self.poll_clear(),
            _ => return false,
        }
        true
    }

    /// Chép hỏi đáp + bình chọn vào snapshot.
    pub fn fill(&self, s: &mut Snapshot) {
        s.qa_list = self.qa_list.clone();
        s.poll = self.poll.clone();
    }
}
