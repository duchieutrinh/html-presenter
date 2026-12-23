//! Đọc một gói slide (deck.json hoặc assets/config.js kiểu "Chợ số") và phục vụ file trong gói an toàn.
//! Crate `deck` của OpenDeck (bản Rust).

use serde_json::{Map, Value};
use std::path::{Component, Path, PathBuf};

mod literal;
mod package;
mod pptx;
pub mod templates;
mod text;
pub mod vault;
pub use text::{extract_notes, extract_title, html_to_text};
pub mod recent;
pub use literal::parse_literal;
pub use package::{extract_zip, is_package_file, open_package, MAX_BYTES, MAX_FILES};
pub use pptx::{import_legacy_via_soffice, import_pptx, is_office_slide_file, is_pptx_file};

#[derive(Debug, thiserror::Error)]
pub enum DeckError {
    #[error("không đọc được {0}: {1}")]
    Io(String, std::io::Error),
    #[error("{0}")]
    Bad(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slide {
    pub file: String,
    pub title: String,
    pub notes: String,
    /// Hiệu ứng chuyển slide riêng (deck.json/config.js: "transition").
    pub transition: Option<String>,
    /// Thời lượng hiệu ứng (giây, 0 < d ≤ 5).
    pub transition_duration: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Deck {
    pub root: PathBuf,
    pub title: String,
    pub size: (u32, u32),
    pub slides: Vec<Slide>,
}

/// Kết quả đọc assets/config.js (file trong `slides` chưa có tiền tố "slides/").
#[derive(Debug, Default)]
pub struct Config {
    pub title: Option<String>,
    pub slides: Vec<Slide>,
}

fn s(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

fn slide_of(v: &Value) -> Slide {
    match v {
        Value::String(f) => Slide { file: f.clone(), ..Default::default() },
        Value::Object(o) => Slide {
            file: s(o.get("file")),
            title: s(o.get("title")),
            notes: s(o.get("notes")),
            transition: match o.get("transition") {
                Some(Value::String(t)) if !t.is_empty() => Some(t.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                Some(Value::Bool(true)) => Some("true".into()),
                _ => None,
            },
            transition_duration: o
                .get("transitionDuration")
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())))
                .filter(|d| *d > 0.0)
                .map(|d| d.min(5.0)),
        },
        _ => Slide::default(),
    }
}

/// Đọc `window.DECK = {...}; window.SLIDES = [...]` như dữ liệu, không chạy mã.
pub fn read_config(src: &str) -> Result<Config, DeckError> {
    let mut vars = Map::new();
    let mut from = 0;
    while let Some(off) = src[from..].find("window.") {
        let at = from + off + "window.".len();
        let name: String = src[at..].chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
        let mut i = at + name.len();
        let rest = &src[i..];
        let trimmed = rest.trim_start();
        i += rest.len() - trimmed.len();
        if !trimmed.starts_with('=') || trimmed.starts_with("==") {
            from = i;
            continue;
        }
        let (value, end) = parse_literal(src, i + 1).map_err(|e| DeckError::Bad(format!("assets/config.js lỗi: {e}")))?;
        vars.insert(name, value);
        from = end;
    }
    let slides = match vars.get("SLIDES") {
        Some(Value::Array(a)) if !a.is_empty() => a.iter().map(slide_of).collect(),
        _ => return Err(DeckError::Bad("assets/config.js không khai báo window.SLIDES.".into())),
    };
    let title = vars.get("DECK").and_then(|d| d.get("title")).and_then(Value::as_str).map(str::to_string);
    Ok(Config { title, slides })
}

/// Thư mục gốc thật của gói (zip thường bọc thêm một thư mục).
fn find_root(dir: &Path) -> Option<PathBuf> {
    let has = |d: &Path| d.join("deck.json").is_file() || d.join("assets/config.js").is_file();
    if has(dir) {
        return Some(dir.to_path_buf());
    }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subs.sort();
    subs.into_iter().find(|d| has(d))
}

fn read(p: &Path) -> Result<String, DeckError> {
    std::fs::read_to_string(p).map_err(|e| DeckError::Io(p.display().to_string(), e))
}

impl Deck {
    /// Danh sách slide nằm trong assets/config.js (không có deck.json).
    pub fn uses_config_js(&self) -> bool {
        !self.root.join("deck.json").is_file()
    }
}

pub fn load(dir: &Path) -> Result<Deck, DeckError> {
    let root = find_root(dir).ok_or_else(|| DeckError::Bad("Không thấy deck.json hay assets/config.js trong gói.".into()))?;
    let (title, size, slides) = if root.join("deck.json").is_file() {
        let j: Value = serde_json::from_str(&read(&root.join("deck.json"))?).map_err(|e| DeckError::Bad(format!("deck.json không đọc được: {e}")))?;
        let slides: Vec<Slide> = j.get("slides").and_then(Value::as_array).map(|a| a.iter().map(slide_of).collect()).unwrap_or_default();
        let size = j.get("size").and_then(Value::as_array).and_then(|a| Some((a.first()?.as_u64()? as u32, a.get(1)?.as_u64()? as u32)));
        (j.get("title").and_then(Value::as_str).map(str::to_string), size, slides)
    } else {
        let c = read_config(&read(&root.join("assets/config.js"))?)?;
        let slides = c.slides.into_iter().map(|mut s| { s.file = format!("slides/{}", s.file); s }).collect();
        (c.title, None, slides)
    };
    if slides.is_empty() || slides.iter().any(|s| s.file.is_empty()) {
        return Err(DeckError::Bad("Gói slide phải có danh sách slide, mỗi slide có file.".into()));
    }
    let mut slides = slides;
    for (i, s) in slides.iter_mut().enumerate() {
        // tiêu đề/ghi chú thiếu thì lấy từ chính file slide (<title>, <aside class="notes">)
        let need_title = s.title.trim().is_empty();
        let need_notes = s.notes.trim().is_empty();
        let html = if need_title || need_notes {
            resolve(&root, &s.file).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
        } else {
            String::new()
        };
        s.title = if need_title {
            let t = extract_title(&html);
            if t.is_empty() { format!("Slide {}", i + 1) } else { t }
        } else {
            s.title.trim().to_string()
        };
        s.notes = if need_notes { extract_notes(&html) } else { s.notes.trim().to_string() };
    }
    let title = title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let title = title.unwrap_or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let size = size.filter(|(w, h)| *w > 0 && *h > 0);
    Ok(Deck { root, title, size: size.unwrap_or((1920, 1080)), slides })
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Đường dẫn tuyệt đối nằm TRONG root, hoặc None nếu thoát ra ngoài (kể cả qua %2e%2e).
pub fn resolve(root: &Path, url_path: &str) -> Option<PathBuf> {
    let clean = url_path.split(['?', '#']).next().unwrap_or("");
    let clean = percent_decode(clean)?;
    let mut out = root.to_path_buf();
    for c in Path::new(clean.trim_start_matches('/')).components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

pub fn read_deck_fonts(root: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(root.join("deck.json")).ok()?;
    let j: Value = serde_json::from_str(&raw).ok()?;
    j.get("fonts").cloned()
}

pub fn mime(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogg" | "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        _ => "application/octet-stream",
    }
}
