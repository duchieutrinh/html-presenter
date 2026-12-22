//! Bộ công cụ AI dùng để làm slide (chuyển từ src/ai/tools.js). Mọi lần ghi đi qua `DeckOps` (sao lưu)
//! và `Turn` (hoàn tác cả lượt). Tên, mô tả, lược đồ tham số lấy nguyên từ bản JS (tools.json).

use crate::attach::Attachments;
use crate::context::{brief_text, search_history, turn_of, Brief, Message};
use crate::deckops::{DeckOps, DeckSource, DeckView, NewSlide, Screenshotter, SlideView};
use crate::guard::{check_slide, scan};
use crate::prompt::standard;
use crate::util::{hash, head, js, js_int, js_or_empty, posix_dirname, slice, slug, truthy, BoxFut};
use base64::Engine;
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Định nghĩa một công cụ (gửi cho MCP tools/list và Gemini functionDeclarations).
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

/// Danh sách công cụ, y nguyên bản JS.
pub static TOOLS: LazyLock<Vec<ToolDef>> = LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json"));

/// Một khối kết quả công cụ (MCP content).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Content {
    Text { text: String },
    Image { data: String, #[serde(rename = "mimeType")] mime_type: String },
}

impl Content {
    pub fn text(t: impl Into<String>) -> Self {
        Content::Text { text: t.into() }
    }
    pub fn as_text(&self) -> Option<&str> {
        if let Content::Text { text } = self { Some(text) } else { None }
    }
}

fn text(t: impl Into<String>) -> Vec<Content> {
    vec![Content::text(t)]
}
fn text_json(v: Value) -> Vec<Content> {
    vec![Content::text(serde_json::to_string(&v).unwrap())]
}

// ───── hoàn tác cả lượt ─────

#[derive(Debug, Clone)]
struct FileRec {
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
    mixed: bool,
}

/// Ghi nhận file bị đổi trong một lượt để hoàn tác cả lượt.
#[derive(Debug)]
pub struct Turn {
    pub root: PathBuf,
    files: Vec<(PathBuf, FileRec)>,
    /// slide → băm bản AI đã đọc (phải đọc rồi mới được sửa)
    pub seen: std::collections::HashMap<String, String>,
    batch: Option<Vec<PathBuf>>,
}

fn cur(abs: &Path) -> Option<Vec<u8>> {
    std::fs::read(abs).ok()
}

impl Turn {
    pub fn new(root: &Path) -> Self {
        Turn { root: root.to_path_buf(), files: Vec::new(), seen: Default::default(), batch: None }
    }
    fn rec(&mut self, abs: &Path) -> Option<&mut FileRec> {
        self.files.iter_mut().find(|(p, _)| p == abs).map(|(_, f)| f)
    }
    /// Gọi trước khi một file bị đổi.
    pub fn touch(&mut self, abs: &Path) {
        if self.batch.as_ref().is_some_and(|b| b.iter().any(|p| p == abs)) {
            return; // đã ghi nhận trong thao tác này
        }
        let c = cur(abs);
        match self.rec(abs) {
            None => self.files.push((abs.to_path_buf(), FileRec { before: c.clone(), after: c, mixed: false })),
            Some(f) => {
                if c != f.after {
                    f.mixed = true; // người dùng sửa tay xen giữa
                }
            }
        }
        self.batch.get_or_insert_with(Vec::new).push(abs.to_path_buf());
    }
    /// Xong một thao tác: chụp lại nội dung sau. → các file vừa đổi.
    pub fn seal(&mut self) -> Vec<PathBuf> {
        let b = self.batch.take().unwrap_or_default();
        for abs in &b {
            let after = cur(abs);
            if let Some(f) = self.rec(abs) {
                f.after = after;
            }
        }
        b
    }
    /// Các file thật sự khác lúc đầu lượt.
    pub fn changed(&self) -> Vec<PathBuf> {
        self.files.iter().filter(|(_, f)| f.before != f.after).map(|(p, _)| p.clone()).collect()
    }
    /// Trả mọi file về như đầu lượt. Lỗi (không đổi gì) nếu có file bị sửa thêm sau đó.
    pub fn undo(&mut self) -> Result<Vec<PathBuf>, String> {
        let list = self.changed();
        for a in &list {
            let f = self.rec(a).unwrap().clone();
            if f.mixed || cur(a) != f.after {
                return Err("Có slide đã được sửa thêm sau đó nên không hoàn tác cả lượt được. Dùng Ctrl/⌘Z trên từng slide.".into());
            }
        }
        for a in &list {
            match self.rec(a).unwrap().before.clone() {
                None => {
                    let _ = std::fs::remove_file(a);
                }
                Some(b) => {
                    if let Some(p) = a.parent() {
                        let _ = std::fs::create_dir_all(p);
                    }
                    std::fs::write(a, b).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(list)
    }
}

// ───── ngữ cảnh công cụ ─────

/// Những gì công cụ cần từ dịch vụ (bản JS: ctx của makeTools).
pub trait ToolEnv: Send + Sync {
    /// Lượt đang chạy (None = đã dừng).
    fn turn(&self) -> Option<Arc<Mutex<Turn>>>;
    /// File đính kèm của cuộc trò chuyện: [{id,name,kind}].
    fn files(&self) -> Vec<Value>;
    /// Báo app các file vừa bị đổi.
    fn changed(&self, files: Vec<PathBuf>);
    /// Tạo bộ slide mới từ khuôn rồi mở.
    fn new_deck<'a>(&'a self, title: String) -> BoxFut<'a, Result<PathBuf, String>>;
    /// Ghi nhớ (None = không có, công cụ ghi nhớ báo lỗi).
    fn brief(&self) -> Option<Brief>;
    fn set_brief(&self, upd: &Value) -> Option<Brief>;
    /// Các tin của cuộc đang nói tới (trừ tin AI đang trả lời).
    fn messages(&self) -> Vec<Message>;
}

/// Bộ công cụ.
pub struct Tools {
    pub ops: Arc<dyn DeckOps>,
    pub shots: Arc<dyn Screenshotter>,
    pub attach: Attachments,
    pub library: Arc<crate::library::Library>,
    pub env: Arc<dyn ToolEnv>,
}

type R<T> = Result<T, String>;

impl Tools {
    pub fn list(&self) -> &'static [ToolDef] {
        &TOOLS
    }

    fn turn(&self) -> R<Arc<Mutex<Turn>>> {
        self.env.turn().ok_or_else(|| "Lượt này đã dừng.".to_string())
    }
    fn deck_now(&self) -> R<DeckView> {
        let t = self.turn()?;
        let d = self.ops.deck().ok_or("Chưa mở bộ slide nào. Dùng create_deck để tạo.")?;
        if d.root != t.lock().unwrap().root {
            return Err("Người dùng đã chuyển sang bộ slide khác. Dừng lại và báo họ.".into());
        }
        Ok(d)
    }
    fn at(&self, n: Option<&Value>) -> R<SlideView> {
        let d = self.deck_now()?;
        match js_int(n) {
            Some(k) if k >= 1 && (k as usize) <= d.slides.len() => Ok(d.slides[k as usize - 1].clone()),
            _ => Err(format!("Không có slide {} (bộ có {} slide).", js(n), d.slides.len())),
        }
    }
    fn read(&self, rel: &str) -> R<String> {
        std::fs::read_to_string(self.ops.abs(rel)?).map_err(|e| e.to_string())
    }
    /// Chạy một thao tác ghi, ghi nhận file đổi, báo app.
    fn tx<T>(&self, f: impl FnOnce(&mut dyn FnMut(&Path)) -> R<T>) -> R<T> {
        let turn = self.turn()?;
        let (r, changed) = {
            let mut t = turn.lock().unwrap();
            let r = f(&mut |p: &Path| t.touch(p));
            (r, t.seal())
        };
        if !changed.is_empty() {
            self.env.changed(changed);
        }
        r
    }
    fn put(&self, n: Option<&Value>, html: &str) -> R<String> {
        let s = self.at(n)?;
        let old = self.read(&s.file)?;
        let turn = self.turn()?;
        let read = turn.lock().unwrap().seen.get(&s.file).cloned();
        let nn = js(n);
        let Some(read) = read else { return Err(format!("Hãy read_slide slide {nn} trước khi sửa.")) };
        if read != hash(&old) {
            turn.lock().unwrap().seen.remove(&s.file);
            return Err(format!("Người dùng vừa sửa slide {nn}. Đọc lại rồi sửa trên bản mới."));
        }
        let root = self.ops.deck().map(|d| d.root).unwrap_or_default();
        let warn = check_slide(html, &old, &root, &s.file)?;
        let r = self.tx(|touch| self.ops.write_source(&s.file, html, &hash(&old), touch))?;
        turn.lock().unwrap().seen.insert(s.file.clone(), r.v.clone());
        let slides = self.deck_now()?.slides;
        let num = |f: &String| (slides.iter().position(|x| &x.file == f).map(|i| i as i64).unwrap_or(-1) + 1).to_string();
        let sync = if r.also.is_empty() { String::new() } else { format!(" Khối dùng chung (data-shared) đã tự đổi theo ở slide {}.", r.also.iter().map(num).collect::<Vec<_>>().join(", ")) };
        let diff = if r.skipped.is_empty() { String::new() } else { format!(" Slide {} có bản khối chung đã khác nên không đổi theo.", r.skipped.iter().map(num).collect::<Vec<_>>().join(", ")) };
        Ok(format!("Đã lưu slide {nn}.{sync}{diff}{}", if warn.is_empty() { String::new() } else { format!(" Lưu ý: {}", warn.join(" · ")) }))
    }

    /// Gọi công cụ theo tên. Lỗi = chuỗi báo cho AI.
    pub async fn call(&self, name: &str, args: Value) -> R<Vec<Content>> {
        let a = if args.is_null() { Value::Object(Map::new()) } else { args };
        let g = |k: &str| a.get(k);
        match name {
            "get_deck" => self.get_deck(),
            "get_standard" => Ok(text(standard())),
            "read_slide" => {
                let s = self.at(g("slide"))?;
                let html = self.read(&s.file)?;
                self.turn()?.lock().unwrap().seen.insert(s.file, hash(&html));
                Ok(text(html))
            }
            "write_slide" => Ok(text(self.put(g("slide"), &js(g("html")))?)),
            "edit_slide" => {
                let mut html = self.read(&self.at(g("slide"))?.file)?;
                let edits = g("edits").and_then(Value::as_array).ok_or("edits is not iterable")?;
                for e in edits {
                    let old = if truthy(e.get("old")) { js(e.get("old")) } else { String::new() };
                    let n = if old.is_empty() { 0 } else { html.matches(&old).count() };
                    if n != 1 {
                        return Err(format!("Đoạn cần thay xuất hiện {n} lần (cần đúng 1): {}", head(&js(e.get("old")), 100)));
                    }
                    html = html.replacen(&old, &js(e.get("new")), 1);
                }
                Ok(text(self.put(g("slide"), &html)?))
            }
            "add_slides" => self.add_slides(&a),
            "delete_slides" => {
                let d = self.deck_now()?;
                let mut ns: Vec<Value> = Vec::new();
                for v in g("slides").and_then(Value::as_array).ok_or("slides is not iterable")? {
                    if !ns.contains(v) {
                        ns.push(v.clone());
                    }
                }
                ns.sort_by(|x, y| y.as_f64().unwrap_or(0.0).partial_cmp(&x.as_f64().unwrap_or(0.0)).unwrap());
                for n in &ns {
                    self.at(Some(n))?;
                }
                if ns.len() >= d.slides.len() {
                    return Err("Bộ slide phải còn ít nhất 1 slide.".into());
                }
                self.tx(|touch| {
                    for n in &ns {
                        self.ops.delete_slide(js_int(Some(n)).unwrap() as usize - 1, touch)?;
                    }
                    Ok(())
                })?;
                Ok(text(format!("Đã xoá {} slide. Bộ còn {} slide.", ns.len(), self.ops.deck().map(|d| d.slides.len()).unwrap_or(0))))
            }
            "move_slide" => {
                self.at(g("from"))?;
                self.at(g("to"))?;
                let (f, t) = (js_int(g("from")).unwrap() as usize - 1, js_int(g("to")).unwrap() as usize - 1);
                self.tx(|touch| self.ops.move_slide(f, t, touch))?;
                Ok(text("Đã chuyển."))
            }
            "set_slides_info" => {
                let items = g("items").and_then(Value::as_array).ok_or("items is not iterable")?;
                for i in items {
                    self.at(i.get("slide"))?;
                }
                self.tx(|touch| {
                    for i in items {
                        let mut m = i.as_object().cloned().unwrap_or_default();
                        let slide = js_int(m.shift_remove("slide").as_ref()).unwrap() as usize;
                        if m.get("transition").and_then(Value::as_str) == Some("fade") {
                            m.insert("transition".into(), Value::Null);
                        }
                        self.ops.slide_meta(slide - 1, &m, touch)?;
                    }
                    Ok(())
                })?;
                Ok(text("Đã cập nhật."))
            }
            "set_deck_info" => self.set_deck_info(&a),
            "set_theme" => self.set_theme(&a),
            "create_deck" => {
                let title = js(g("title"));
                self.env.new_deck(title.clone()).await?;
                let n = self.ops.deck().map(|d| d.slides.len()).unwrap_or(0);
                Ok(text(format!("Đã tạo và mở bộ \"{title}\" với {n} slide mẫu. Viết lại hoặc xoá các slide mẫu.")))
            }
            "view_slides" => {
                let mut ns: Vec<Value> = Vec::new();
                for v in g("slides").and_then(Value::as_array).ok_or("slides is not iterable")? {
                    if !ns.contains(v) {
                        ns.push(v.clone());
                    }
                }
                ns.truncate(4);
                let files = ns.iter().map(|n| self.at(Some(n)).map(|s| s.file)).collect::<R<Vec<_>>>()?;
                let d = self.deck_now()?;
                let imgs = self.shots.shoot(&d, &files).await;
                let mut out = Vec::new();
                for (i, n) in ns.iter().enumerate() {
                    out.push(Content::text(format!("Slide {}:", js(Some(n)))));
                    out.push(match imgs.get(i).cloned().flatten() {
                        Some(b) => Content::Image { mime_type: if b.first() == Some(&0x89) { "image/png" } else { "image/jpeg" }.into(), data: base64::engine::general_purpose::STANDARD.encode(&b) },
                        None => Content::text("(không chụp được)"),
                    });
                }
                Ok(out)
            }
            "check_deck" => {
                let d = self.deck_now()?;
                let mut out = Vec::new();
                for (i, s) in d.slides.iter().enumerate() {
                    let html = self.read(&s.file)?;
                    match check_slide(&html, &html, &d.root, &s.file) {
                        Ok(w) if !w.is_empty() => out.push(format!("Slide {}: {}", i + 1, w.join(" · "))),
                        Ok(_) => {}
                        Err(e) => out.push(format!("Slide {}: {e}", i + 1)),
                    }
                    if scan(&html).active.iter().any(|a| a.starts_with("tài nguyên ngoài")) {
                        out.push(format!("Slide {}: dùng tài nguyên Internet, mất mạng sẽ hỏng", i + 1));
                    }
                    if s.notes.is_empty() {
                        out.push(format!("Slide {}: chưa có ghi chú người nói", i + 1));
                    }
                }
                if let Some(fonts) = deck::read_deck_fonts(&d.root) {
                    if let Some(ws) = fonts.get("warnings").and_then(Value::as_array) {
                        for w in ws.iter().filter_map(Value::as_str) {
                            out.push(format!("Lưu ý font: {w}"));
                        }
                    }
                }
                Ok(text(if out.is_empty() { format!("Không có lỗi ({} slide).", d.slides.len()) } else { out.join("\n") }))
            }
            "read_attachment" => {
                let at = self.attach.get(&js(g("id")))?;
                if at.kind == "image" {
                    return Err("Đây là ảnh, dùng view_attachment.".into());
                }
                let t = at.text().map_err(|e| e.to_string())?;
                let from = g("from").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) as usize;
                let len = t.chars().count();
                let end = from + 30000;
                Ok(text(format!(
                    "{} ({len} ký tự, đoạn {from}–{})\n\n{}{}",
                    at.name,
                    end.min(len),
                    slice(&t, from, end),
                    if end < len { format!("\n\n(còn tiếp, đọc từ {end})") } else { String::new() }
                )))
            }
            "view_attachment" => {
                let at = self.attach.get(&js(g("id")))?;
                if at.kind != "image" {
                    return Err("Đây là tài liệu, dùng read_attachment.".into());
                }
                let b = std::fs::read(&at.path).map_err(|e| e.to_string())?;
                Ok(vec![Content::Image { data: base64::engine::general_purpose::STANDARD.encode(b), mime_type: at.mime.unwrap_or("image/png").into() }])
            }
            "update_brief" => {
                let b = self.env.set_brief(&a).ok_or("Không ghi nhớ được lúc này.")?;
                let t = brief_text(&b);
                Ok(text(format!("Đã ghi nhớ. Ghi nhớ hiện tại:\n{}", if t.is_empty() { "(trống)".into() } else { t })))
            }
            "search_history" => {
                let q = js(g("query"));
                let r = search_history(&self.env.messages(), &q, 5);
                Ok(text(if r.is_empty() { format!("Không thấy “{q}” trong cuộc trò chuyện.") } else { r.iter().map(|x| format!("[Lượt {}] {}", x.turn, x.text)).collect::<Vec<_>>().join("\n\n") }))
            }
            "read_turn" => {
                let t = js_int(g("turn")).filter(|n| *n >= 0).and_then(|n| turn_of(&self.env.messages(), n as usize));
                Ok(text(t.unwrap_or_else(|| format!("Không có lượt {}.", js(g("turn"))))))
            }
            "use_image" => {
                let at = self.attach.get(&js(g("id")))?;
                let d = self.deck_now()?;
                if at.kind != "image" {
                    return Err("File này không phải ảnh.".into());
                }
                let bytes = std::fs::read(&at.path).map_err(|e| e.to_string())?;
                let src = self.tx(|touch| self.ops.upload(&d.slides[0].file, &at.name, &bytes, touch))?;
                Ok(text(format!("Dùng trong slide: <img src=\"{src}\" alt=\"\">")))
            }
            "read_deck_text" => {
                let filter: Option<Vec<usize>> = g("slides")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|v| js_int(Some(v)).filter(|&n| n >= 1).map(|n| n as usize)).collect());
                let slides = crate::spell::extract_deck_texts(self.ops.as_ref(), filter.as_deref())?;
                Ok(text_json(edit::spell::compact_json(&slides)))
            }
            "patch_deck_text" => {
                let raw = g("patches").and_then(Value::as_array).ok_or("patches is not iterable")?;
                let mut patches = Vec::new();
                for p in raw {
                    let slide = js_int(p.get("slide")).filter(|&n| n >= 1).ok_or("slide không hợp lệ")? as usize;
                    let block_id = js(p.get("blockId"));
                    let find = js(p.get("find"));
                    let replace = js(p.get("replace"));
                    patches.push((slide, edit::spell::TextPatch { block_id, find, replace }));
                }
                let rep = self.tx(|touch| crate::spell::apply_deck_patches(self.ops.as_ref(), &patches, None, touch))?;
                let mut msg = format!("Đã sửa {} chỗ ở {} slide.", rep.applied, rep.changed_slides.len());
                if !rep.skipped.is_empty() {
                    msg.push_str(&format!(" Bỏ qua: {}", rep.skipped.join(" · ")));
                }
                Ok(text(msg))
            }
            "use_skill" => {
                let id = js(g("id"));
                Ok(text(self.library.guide(&id)?))
            }
            "read_skill_file" => {
                let id = js(g("id"));
                let file = js(g("file"));
                Ok(text(self.library.file(&id, &file)?))
            }
            _ => Err(format!("Không có công cụ {name}")),
        }
    }

    fn get_deck(&self) -> R<Vec<Content>> {
        static ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":root\s*\{([\s\S]*?)\}").unwrap());
        static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(--[\w-]+)\s*:\s*(#[0-9a-f]{3,8})").unwrap());
        let d = self.deck_now()?;
        let css = d.root.join("assets/deck.css");
        let root = std::fs::read_to_string(&css).ok().and_then(|c| ROOT.captures(&c).map(|m| m[1].to_string())).unwrap_or_default();
        let mut colors = Map::new();
        for m in COLOR.captures_iter(&root) {
            colors.insert(m[1].to_string(), m[2].to_string().into());
        }
        let mut images: Vec<String> = std::fs::read_dir(d.root.join("assets/img")).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        images.sort();
        let slides: Vec<Value> = d
            .slides
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut o = json!({ "n": i + 1, "title": s.title, "notes": head(&s.notes, 160) });
                if let Some(t) = &s.transition {
                    o["transition"] = t.clone().into();
                }
                o
            })
            .collect();
        let mut info = json!({
            "title": d.title, "standard": !root.is_empty(), "size": [d.size.0, d.size.1],
            "slides": slides, "colors": colors,
            "images": images.into_iter().take(60).map(|f| format!("assets/img/{f}")).collect::<Vec<_>>(),
            "attachments": self.env.files(),
        });
        if let Some(fonts) = deck::read_deck_fonts(&d.root) {
            info["fonts"] = fonts;
        }
        Ok(text_json(info))
    }

    fn add_slides(&self, a: &Value) -> R<Vec<Content>> {
        let d = self.deck_now()?;
        let slides = a.get("slides").and_then(Value::as_array).cloned().unwrap_or_default();
        if slides.is_empty() {
            return Err("Không có slide nào để thêm.".into());
        }
        let after = a.get("after").and_then(Value::as_f64).unwrap_or(0.0);
        let pos = after.min(d.slides.len() as f64).max(0.0) as usize;
        let dir = posix_dirname(&d.slides[0].file);
        // kiểm hết trước, đạt mới ghi
        let mut used: HashSet<String> = std::fs::read_dir(self.ops.abs(&dir)?).map_err(|e| e.to_string())?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let mut warns = Vec::new();
        let mut items = Vec::new();
        for (i, s) in slides.iter().enumerate() {
            let stem = slug(&js_or_empty(s.get("name")));
            let base = format!("{:02}-{}", pos + i + 1, if stem.is_empty() { "slide".into() } else { stem });
            let mut f = format!("{base}.html");
            let mut k = 1;
            while used.contains(&f) {
                k += 1;
                f = format!("{base}-{k}.html");
            }
            used.insert(f.clone());
            let rel = if dir == "." { f } else { format!("{dir}/{f}") };
            let html = js(s.get("html"));
            let w = check_slide(&html, "", &d.root, &rel).map_err(|e| format!("Slide thứ {} trong lô: {e} (chưa thêm slide nào)", i + 1))?;
            if !w.is_empty() {
                warns.push(format!("slide {}: {}", pos + i + 1, w.join(" · ")));
            }
            let opt = |k: &str| s.get(k).filter(|v| !v.is_null()).map(|v| js(Some(v)));
            items.push(NewSlide { rel, html, title: js(s.get("title")), notes: opt("notes"), transition: opt("transition") });
        }
        self.tx(|touch| self.ops.add_slides(pos, &items, touch))?;
        {
            let turn = self.turn()?;
            let mut t = turn.lock().unwrap();
            for it in &items {
                t.seen.insert(it.rel.clone(), hash(&it.html));
            }
        }
        let n = self.ops.deck().map(|d| d.slides.len()).unwrap_or(0);
        Ok(text(format!("Đã thêm slide {}–{}. Bộ có {n} slide.{}", pos + 1, pos + items.len(), if warns.is_empty() { String::new() } else { format!(" Lưu ý: {}", warns.join("; ")) })))
    }

    fn set_deck_info(&self, info: &Value) -> R<Vec<Content>> {
        static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_$][\w$]*$").unwrap());
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"window\.DECK\s*=\s*\{[\s\S]*?\n\s*\};?").unwrap());
        let d = self.deck_now()?;
        let set: Map<String, Value> = info.as_object().into_iter().flatten().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), Value::String(s.trim().to_string())))).collect();
        let r = self.tx(|touch| {
            if d.source == DeckSource::DeckJson {
                if let Some(t) = set.get("title").filter(|t| t.as_str() != Some("")) {
                    let f = d.root.join("deck.json");
                    let mut j: Value = serde_json::from_str(&std::fs::read_to_string(&f).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                    j["title"] = t.clone();
                    self.ops.write_file(&f, &(serde_json::to_string_pretty(&j).unwrap() + "\n"), touch)?;
                }
            }
            let f = d.root.join("assets/config.js");
            if f.exists() {
                let code = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
                let mut next = crate::deckops::read_window_vars(&code)?.get("DECK").and_then(Value::as_object).cloned().unwrap_or_default();
                for (k, v) in &set {
                    next.insert(k.clone(), v.clone());
                }
                if !RE.is_match(&code) {
                    return Err("Bộ slide này không có phần thông tin chung.".to_string());
                }
                let body = next.iter().map(|(k, v)| format!("  {}: {}", if KEY.is_match(k) { k.clone() } else { serde_json::to_string(k).unwrap() }, serde_json::to_string(v).unwrap())).collect::<Vec<_>>().join(",\n");
                let lit = format!("window.DECK = {{\n{body}\n}};");
                self.ops.write_file(&f, &RE.replace(&code, regex::NoExpand(&lit)), touch)?;
            }
            Ok(())
        });
        self.ops.reload();
        r?;
        Ok(text("Đã cập nhật thông tin bài."))
    }

    fn set_theme(&self, a: &Value) -> R<Vec<Content>> {
        static ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":root\s*\{[\s\S]*?\}").unwrap());
        static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^--[\w-]+$").unwrap());
        static VAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(#[0-9a-f]{3,8}|rgba?\([\d.,%\s]+\)|hsla?\([\d.,%\sdeg]+\))$").unwrap());
        let f = self.deck_now()?.root.join("assets/deck.css");
        if !f.exists() {
            return Err("Bộ slide này không có bảng màu chung.".into());
        }
        let css = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
        let m = ROOT.find(&css).ok_or("Cannot read properties of null (reading '0')")?;
        let mut block = m.as_str().to_string();
        let vars = a.get("vars").and_then(Value::as_object).ok_or("Cannot convert undefined or null to object")?;
        for (k, v) in vars {
            let val = js(Some(v));
            if !NAME.is_match(k) || !VAL.is_match(&val) {
                return Err(format!("Màu không hợp lệ: {k}: {val}"));
            }
            let re = Regex::new(&format!(r"({}\s*:\s*)[^;}}]+", regex::escape(k))).unwrap();
            if !re.is_match(&block) {
                return Err(format!("Không có biến màu {k}"));
            }
            block = re.replace(&block, |c: &regex::Captures| format!("{}{val}", &c[1])).into_owned();
        }
        let out = format!("{}{block}{}", &css[..m.start()], &css[m.end()..]);
        self.tx(|touch| self.ops.write_file(&f, &out, touch))?;
        Ok(text("Đã đổi màu cả bộ."))
    }
}
