//! Trích xuất chữ thuần có địa chỉ ổn định (mở đường cho Slide đa ngôn ngữ), rà soát chính tả
//! Tầng 0 offline (0 token), và vá chữ xác định theo đúng vị trí byte — giữ nguyên 100% HTML,
//! CSS, SVG, thuộc tính và chú thích `<!-- ... -->`.
//!
//! Phạm vi quét (đã chốt ở v1.1):
//! - `Title`: `t1` = `title` trong `deck.json`/`assets/config.js`; `t2` = `<title>` HTML nếu khác `t1`.
//! - `Body`: chữ hiển thị trong `<body>` ngoài `<aside class="notes">`, `<style>`, `<script>`, `<svg>`,
//!   `<noscript>`, `<template>` và `<!-- comment -->`.
//! - `Notes`: `n0` = `notes` trong metadata (nếu có); `n1..` = chữ trong `<aside class="notes">`.

use crate::dom::{decode, js_ws};
use regex_lite_fallback::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Dùng bộ phân tích thủ công gọn nhẹ để không thêm crate `regex` vào `crates/edit` (nhẹ `opendeck.exe`).
mod regex_lite_fallback {
    pub fn is_word_char(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextScope {
    Title,
    Body,
    Notes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextBlock {
    /// Mã ổn định theo slide: "t1"/"t2" (title), "b1"/"b2"... (body), "n0"/"n1"... (notes).
    /// Tái sử dụng trực tiếp làm key cho bản dịch `i18n/<lang>.json` trong tương lai.
    pub id: String,
    pub scope: TextScope,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideText {
    /// Số thứ tự slide (từ 1)
    pub slide: usize,
    pub file: String,
    /// Kích thước HTML gốc (byte) để báo % đã lọc bỏ
    #[serde(default)]
    pub raw_bytes: usize,
    /// Băm HTML tại thời điểm trích xuất để phát hiện slide đã sửa ngoài
    pub hash: String,
    pub blocks: Vec<TextBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextIssue {
    pub slide: usize,
    pub block_id: String,
    pub scope: TextScope,
    /// "placeholder" | "spacing" | "punctuation" | "duplicate" | "missing_notes" | "consistency" | "spell" | "grammar"
    pub kind: String,
    pub find: String,
    /// None = chỉ cảnh báo, không tự thay
    pub replace: Option<String>,
    pub reason: String,
    /// "rule" (0 token) hoặc tên model AI
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPatch {
    pub block_id: String,
    pub find: String,
    pub replace: String,
}

#[derive(Debug, Clone)]
struct Span {
    id: String,
    scope: TextScope,
    /// Vị trí byte trong file HTML gốc (phần chữ chưa decode, đã bỏ khoảng trắng thụt lề đầu/cuối)
    raw_start: usize,
    raw_end: usize,
    decoded: String,
}

/// Giải mã HTML entities bằng hàm chuẩn dùng chung trong `crate::dom`.
fn decode_entities(s: &str) -> String {
    decode(s, false)
}

/// Mã hoá ký tự nhạy cảm HTML khi ghi lại text node (giữ nguyên mọi chữ Unicode tiếng Việt).
fn encode_text_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Tìm cuối thẻ mở/đóng `<...>` bắt đầu ở `at`, bỏ qua dấu `>` nằm trong nháy đơn/kép.
fn find_tag_end(html: &str, at: usize) -> Option<usize> {
    let b = html.as_bytes();
    let mut i = at + 1;
    let mut quote: Option<u8> = None;
    while i < b.len() {
        let ch = b[i];
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if ch == b'"' || ch == b'\'' {
            quote = Some(ch);
        } else if ch == b'>' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// Kiểm tra thẻ `<aside ...>` có chứa class `notes` như token riêng hay không.
fn has_notes_class(tag_raw: &str) -> bool {
    let lo = tag_raw.to_ascii_lowercase();
    let b = lo.as_bytes();
    let mut from = 0;
    while let Some(off) = lo[from..].find("class").map(|k| from + k) {
        from = off + 1;
        if off > 0 && (b[off - 1].is_ascii_alphanumeric() || b[off - 1] == b'-' || b[off - 1] == b'_') {
            continue;
        }
        let mut j = off + 5;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if b.get(j) != Some(&b'=') {
            continue;
        }
        j += 1;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        let (vs, ve) = match b.get(j) {
            Some(&q @ (b'"' | b'\'')) => {
                let s = j + 1;
                let Some(e) = lo[s..].find(q as char).map(|p| s + p) else { continue };
                (s, e)
            }
            Some(_) => {
                let s = j;
                let mut e = s;
                while e < b.len() && !b[e].is_ascii_whitespace() && b[e] != b'>' {
                    e += 1;
                }
                (s, e)
            }
            None => continue,
        };
        if lo[vs..ve].split(|c: char| c.is_ascii_whitespace()).any(|tok| tok == "notes") {
            return true;
        }
    }
    false
}

/// Tách tên thẻ (chữ thường) và cờ tự đóng `/>` từ raw tag `<...>`.
fn parse_tag(tag_raw: &str) -> (bool, String, bool) {
    let inner = tag_raw.trim_start_matches('<').trim_end_matches('>');
    let trimmed = inner.trim_start();
    if let Some(rest) = trimmed.strip_prefix('/') {
        let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':').collect();
        return (true, name.to_ascii_lowercase(), false);
    }
    let name: String = trimmed.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':').collect();
    let self_close = trimmed.trim_end().ends_with('/');
    (false, name.to_ascii_lowercase(), self_close)
}

/// Trim khoảng trắng HTML ở đầu/cuối, trả `(raw_start, raw_end)` chính xác.
fn trim_span(html: &str, mut start: usize, mut end: usize) -> Option<(usize, usize)> {
    while start < end {
        let c = html[start..end].chars().next()?;
        if js_ws(c) {
            start += c.len_utf8();
        } else {
            break;
        }
    }
    while end > start {
        let c = html[start..end].chars().next_back()?;
        if js_ws(c) {
            end -= c.len_utf8();
        } else {
            break;
        }
    }
    (start < end).then_some((start, end))
}

/// Quét byte-exact toàn bộ text node thuộc `Title (<title>)`, `Body`, `Notes (<aside class="notes">)`.
/// Bỏ qua tuyệt đối `<!-- ... -->`, `<script>`, `<style>`, `<svg>`, `<noscript>`, `<template>`,
/// và mọi thẻ khác trong `<head>`.
fn scan_html_spans(html: &str, meta_title: Option<&str>) -> Vec<Span> {
    let mut out = Vec::new();
    let mut b_idx = 0usize;
    let mut n_idx = 0usize;
    let mut in_title = false;
    let mut title_done = false;
    let mut in_head = false;
    let mut in_body = false;
    let mut seen_body = false;
    let mut skip_stack: Vec<String> = Vec::new();
    let mut notes_depth: usize = 0;
    let mut aside_stack: Vec<bool> = Vec::new();
    let mut text_start = 0usize;
    let mut i = 0usize;
    let meta_norm = meta_title.map(str::trim).unwrap_or("");

    let mut push_text = |s: usize, e: usize, in_t: bool, in_h: bool, in_b: bool, seen_b: bool, nd: usize, skipping: bool| {
        if skipping {
            return;
        }
        let Some((rs, re)) = trim_span(html, s, e) else { return };
        let decoded = decode_entities(&html[rs..re]);
        if decoded.trim_matches(js_ws).is_empty() {
            return;
        }
        if in_t {
            if !title_done && (meta_norm.is_empty() || decoded.trim() != meta_norm) {
                title_done = true;
                out.push(Span { id: "t2".into(), scope: TextScope::Title, raw_start: rs, raw_end: re, decoded });
            }
            return;
        }
        if in_h {
            return;
        }
        // Nếu file không có <body> (mảnh HTML), vẫn quét phần ngoài <head>.
        if !in_b && seen_b {
            return;
        }
        if nd > 0 {
            n_idx += 1;
            out.push(Span { id: format!("n{n_idx}"), scope: TextScope::Notes, raw_start: rs, raw_end: re, decoded });
        } else {
            b_idx += 1;
            out.push(Span { id: format!("b{b_idx}"), scope: TextScope::Body, raw_start: rs, raw_end: re, decoded });
        }
    };

    while i < html.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        if lt > text_start {
            push_text(text_start, lt, in_title, in_head, in_body, seen_body, notes_depth, !skip_stack.is_empty());
        }
        // HTML comment: bỏ qua tuyệt đối
        if html[lt..].starts_with("<!--") {
            let end = html[lt + 4..].find("-->").map(|p| lt + 4 + p + 3).unwrap_or(html.len());
            i = end;
            text_start = end;
            continue;
        }
        // DOCTYPE / CDATA / processing instruction
        if html[lt..].starts_with("<!") || html[lt..].starts_with("<?") {
            let end = html[lt + 2..].find('>').map(|p| lt + 2 + p + 1).unwrap_or(html.len());
            i = end;
            text_start = end;
            continue;
        }
        let Some(tag_end) = find_tag_end(html, lt) else {
            break;
        };
        let tag_raw = &html[lt..tag_end];
        let (is_close, name, self_close) = parse_tag(tag_raw);

        if !skip_stack.is_empty() {
            if !self_close && matches!(name.as_str(), "script" | "style" | "svg" | "noscript" | "template") {
                if is_close {
                    if let Some(pos) = skip_stack.iter().rposition(|t| t == &name) {
                        skip_stack.truncate(pos);
                    }
                } else if skip_stack.last() == Some(&name) && name == "svg" {
                    skip_stack.push(name);
                }
            }
            i = tag_end;
            text_start = tag_end;
            continue;
        }

        if name.is_empty() {
            i = lt + 1;
            continue;
        }

        match name.as_str() {
            "script" | "style" | "svg" | "noscript" | "template" if !is_close && !self_close => {
                skip_stack.push(name);
            }
            "head" if !is_close && !self_close => in_head = true,
            "head" if is_close => in_head = false,
            "body" if !is_close && !self_close => {
                in_head = false;
                in_body = true;
                seen_body = true;
            }
            "body" if is_close => in_body = false,
            "title" if !is_close && !self_close && in_head => in_title = true,
            "title" if is_close => in_title = false,
            "aside" if !is_close && !self_close => {
                let is_notes = has_notes_class(tag_raw);
                aside_stack.push(is_notes);
                if is_notes {
                    notes_depth += 1;
                }
            }
            "aside" if is_close => {
                if let Some(was_notes) = aside_stack.pop() {
                    if was_notes && notes_depth > 0 {
                        notes_depth -= 1;
                    }
                }
            }
            _ => {}
        }
        i = tag_end;
        text_start = tag_end;
    }

    if text_start < html.len() {
        push_text(text_start, html.len(), in_title, in_head, in_body, seen_body, notes_depth, !skip_stack.is_empty());
    }
    out
}

/// Trích xuất `SlideText` gồm: `Title` (`t1` metadata + `t2` `<title>` nếu khác), `Body` (`b1..`), `Notes` (`n0` metadata + `n1..` HTML).
pub fn extract_slide_text(slide: usize, file: &str, html: &str, meta_title: Option<&str>, meta_notes: Option<&str>) -> SlideText {
    let mut blocks = Vec::new();
    if let Some(t) = meta_title.map(str::trim).filter(|s| !s.is_empty()) {
        blocks.push(TextBlock { id: "t1".into(), scope: TextScope::Title, text: t.to_string() });
    }
    if let Some(n) = meta_notes.map(str::trim).filter(|s| !s.is_empty()) {
        blocks.push(TextBlock { id: "n0".into(), scope: TextScope::Notes, text: n.to_string() });
    }
    for sp in scan_html_spans(html, meta_title) {
        blocks.push(TextBlock { id: sp.id, scope: sp.scope, text: sp.decoded });
    }
    SlideText { slide, file: file.to_string(), raw_bytes: html.len(), hash: crate::htmledit::hash(html), blocks }
}

/// Chuyển một slice `SlideText` thành văn bản siêu gọn dạng `id|text` gửi AI
/// (giảm ~55–65% token so với JSON lặp khoá `{"id":...,"scope":...,"text":...}`).
pub fn compact_lines(slides: &[SlideText]) -> String {
    let mut out = String::new();
    for s in slides {
        out.push_str(&format!("# S{}\n", s.slide));
        for b in &s.blocks {
            // Gom xuống dòng bên trong 1 block thành `\n` escaped để mỗi block đúng 1 dòng
            let line = b.text.replace('\r', "").replace('\n', "\\n");
            out.push_str(&b.id);
            out.push('|');
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Chuyển một slice `SlideText` thành payload JSON gọn gửi AI (không chứa HTML/CSS/SVG).
pub fn compact_json(slides: &[SlideText]) -> serde_json::Value {
    let arr: Vec<serde_json::Value> = slides
        .iter()
        .map(|s| {
            let blocks: Vec<serde_json::Value> = s
                .blocks
                .iter()
                .map(|b| {
                    serde_json::json!({
                        "id": b.id,
                        "scope": b.scope,
                        "text": b.text,
                    })
                })
                .collect();
            serde_json::json!({ "slide": s.slide, "blocks": blocks })
        })
        .collect();
    serde_json::Value::Array(arr)
}

/// Vá các text block trong HTML gốc theo đúng vị trí byte.
/// Bỏ qua `t1` và `n0` (caller xử lý metadata `deck.json`/`assets/config.js` riêng).
/// Trả `(html_mới, số_bản_vá_thành_công, danh_sách_lỗi_bỏ_qua)`.
pub fn apply_text_patches(html: &str, meta_title: Option<&str>, patches: &[TextPatch]) -> (String, usize, Vec<String>) {
    let html_patches: Vec<&TextPatch> = patches.iter().filter(|p| p.block_id != "t1" && p.block_id != "n0").collect();
    if html_patches.is_empty() {
        return (html.to_string(), 0, Vec::new());
    }
    let spans = scan_html_spans(html, meta_title);
    let mut by_id: HashMap<&str, &Span> = HashMap::new();
    for sp in &spans {
        by_id.insert(sp.id.as_str(), sp);
    }
    // Gom nhóm patch theo block_id để thay nhiều lỗi trong cùng 1 block an toàn.
    let mut grouped: HashMap<&str, Vec<&TextPatch>> = HashMap::new();
    let mut skipped = Vec::new();
    for p in html_patches {
        if by_id.contains_key(p.block_id.as_str()) {
            grouped.entry(p.block_id.as_str()).or_default().push(p);
        } else {
            skipped.push(format!("Không tìm thấy khối {} trong slide", p.block_id));
        }
    }
    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    let mut applied = 0usize;
    for (bid, list) in grouped {
        let sp = by_id[bid];
        let mut cur = sp.decoded.clone();
        let mut ok_any = false;
        for p in list {
            if p.find.is_empty() {
                skipped.push(format!("Khối {bid}: chuỗi cần tìm rỗng"));
                continue;
            }
            let count = cur.matches(&p.find).count();
            if count != 1 {
                skipped.push(format!("Khối {bid}: \"{}\" xuất hiện {count} lần (cần đúng 1)", p.find));
                continue;
            }
            cur = cur.replacen(&p.find, &p.replace, 1);
            applied += 1;
            ok_any = true;
        }
        if ok_any {
            replacements.push((sp.raw_start, sp.raw_end, encode_text_html(&cur)));
        }
    }
    // Áp dụng từ cuối về đầu để giữ nguyên offset byte!
    replacements.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = html.to_string();
    for (s, e, rep) in replacements {
        out.replace_range(s..e, &rep);
    }
    (out, applied, skipped)
}

/// Kiểm tra Tầng 0 offline (0 token, chạy tức thì trên máy yếu):
/// chữ mẫu còn sót, khoảng trắng kép, dấu câu sai, từ lặp liền nhau, thiếu ghi chú,
/// và số `%` lặp ở ≥ 2 slide cùng nhãn gần kề nhưng lệch giá trị.
pub fn check_offline(slides: &[SlideText]) -> Vec<TextIssue> {
    let mut issues = Vec::new();
    const PLACEHOLDERS: &[&str] = &["[cần điền", "lorem ipsum", "tbd", "todo", "xxx"];
    // Lưu các số % kèm từ trước để cảnh báo lệch số liệu lặp giữa các slide
    let mut pct_seen: HashMap<String, Vec<(usize, String, String)>> = HashMap::new();

    for st in slides {
        let has_notes = st.blocks.iter().any(|b| b.scope == TextScope::Notes && !b.text.trim().is_empty());
        if !has_notes {
            issues.push(TextIssue {
                slide: st.slide,
                block_id: "n0".into(),
                scope: TextScope::Notes,
                kind: "missing_notes".into(),
                find: String::new(),
                replace: None,
                reason: "Slide chưa có ghi chú người nói".into(),
                source: "rule".into(),
            });
        }
        for b in &st.blocks {
            let t = &b.text;
            let lo = t.to_lowercase();

            // 1. Chữ mẫu còn sót (dùng offset trên `lo` để an toàn tuyệt đối với chữ Unicode đổi độ dài khi lowercase)
            for pat in PLACEHOLDERS {
                if let Some(pos) = lo.find(pat) {
                    let match_str: String = lo[pos..].chars().take(32).collect();
                    // Với TBD/TODO/XXX đòi ranh giới từ để không bắt nhầm
                    if pat.len() <= 4 {
                        let before_ok = pos == 0 || !lo[..pos].chars().next_back().is_some_and(is_word_char);
                        let after_at = pos + pat.len();
                        let after_ok = after_at >= lo.len() || !lo[after_at..].chars().next().is_some_and(is_word_char);
                        if !(before_ok && after_ok) {
                            continue;
                        }
                    }
                    issues.push(TextIssue {
                        slide: st.slide,
                        block_id: b.id.clone(),
                        scope: b.scope,
                        kind: "placeholder".into(),
                        find: match_str.trim().to_string(),
                        replace: None,
                        reason: "Còn sót chữ mẫu / nội dung chờ điền".into(),
                        source: "rule".into(),
                    });
                    break;
                }
            }

            // 2. Khoảng trắng kép trong 1 dòng
            if let Some(pos) = find_double_space(t) {
                let ctx = snippet_around(t, pos, 2);
                let fixed = collapse_spaces(&ctx);
                if ctx != fixed {
                    issues.push(TextIssue {
                        slide: st.slide,
                        block_id: b.id.clone(),
                        scope: b.scope,
                        kind: "spacing".into(),
                        find: ctx,
                        replace: Some(fixed),
                        reason: "Thừa khoảng trắng liên tiếp".into(),
                        source: "rule".into(),
                    });
                }
            }

            // 3. Khoảng trắng trước dấu câu `. , : ; ! ?`
            let chars: Vec<(usize, char)> = t.char_indices().collect();
            for k in 1..chars.len() {
                let (idx, ch) = chars[k];
                let (_, prev) = chars[k - 1];
                if prev == ' ' && matches!(ch, '.' | ',' | ':' | ';' | '!' | '?') {
                    // Bỏ qua dấu chấm lửng hoặc mũi tên/bullet đặc biệt
                    let ctx = snippet_around(t, chars[k - 1].0, 2);
                    let rep = ctx.replace(&format!(" {ch}"), &ch.to_string());
                    if ctx != rep && idx > 0 {
                        issues.push(TextIssue {
                            slide: st.slide,
                            block_id: b.id.clone(),
                            scope: b.scope,
                            kind: "punctuation".into(),
                            find: ctx,
                            replace: Some(rep),
                            reason: format!("Không nên có khoảng trắng trước dấu “{ch}”"),
                            source: "rule".into(),
                        });
                        break;
                    }
                }
            }

            // 4. Từ lặp liên tiếp rõ ràng (tôn trọng từ láy/từ ghép lặp âm tiếng Việt)
            const VN_VALID_REDUPS: &[&str] = &[
                "song", "từ", "dần", "hằng", "luôn", "mãi", "đều", "ngày", "tháng", "năm", "đêm", "sáng", "chiều",
                "người", "nhà", "nơi", "lớp", "hàng", "tầng", "đoàn", "đời", "từng", "rất", "lắm", "khá", "hơi",
                "chút", "vừa", "càng", "đi", "lại", "nhanh", "chậm", "chầm", "nhẹ", "nhè", "khẽ", "nhỏ", "to", "lớn",
                "bé", "dài", "ngắn", "cao", "thấp", "gần", "xa", "nhiều", "ít", "đầy", "sâu", "rõ", "kỹ", "gọn",
                "thật", "lạ", "quen", "khác", "giống", "đúng", "tốt", "hay", "đẹp", "xinh", "ngoan", "hiền", "vui",
                "buồn", "mừng", "thương", "sát", "khít", "liền", "riêng", "chung", "chính", "cùng", "trùng", "điệp",
                "đỏ", "xanh", "vàng", "trắng", "đen", "nóng", "lạnh", "ấm", "mát", "tối", "tự", "gấp", "kịp", "đau",
                "đôi", "nối", "lần", "dòng", "dọc", "ngang", "tròn", "vuông", "đơn", "bên", "đầu", "cuối", "nhỏ",
                "lục", "lẩm", "mơ", "lơ", "ngơ", "bâng", "sao", "quả", "hết", "thẳng", "mới", "cũ", "tươi", "non",
                "trẻ", "già", "yếu", "mạnh", "khỏe", "khoẻ", "mềm", "cứng", "mỏng", "dày", "nặng", "đậm", "nhạt",
            ];
            // Chỉ tự đề xuất xoá (auto-tick) với các từ chức năng chắc chắn là gõ lặp lỗi
            const DEFINITE_TYPO_DUPS: &[&str] = &[
                "của", "và", "là", "có", "cho", "trong", "với", "được", "để", "nhưng", "hoặc", "các", "những",
                "một", "mà", "đã", "đang", "sẽ", "này", "kia", "đó", "thì", "nếu", "vì", "khi", "theo", "trên",
                "dưới", "tại", "bởi", "về", "đến", "không", "cũng", "vào", "ra", "lên", "xuống", "rồi", "bị",
                "tới", "qua", "hay", "nên", "mọi", "như", "do", "vẫn", "chưa", "chỉ",
            ];
            let tokens: Vec<(usize, usize, &str)> = word_spans(t);
            for w in tokens.windows(2) {
                let (s1, _, a) = w[0];
                let (_, e2, bword) = w[1];
                let between = &t[w[0].1..w[1].0];
                if between.chars().all(|c| c == ' ') && a.chars().count() >= 2 && !a.chars().all(|c| c.is_ascii_digit()) && a.to_lowercase() == bword.to_lowercase() {
                    let lw = a.to_lowercase();
                    if VN_VALID_REDUPS.contains(&lw.as_str()) {
                        continue;
                    }
                    let find = t[s1..e2].to_string();
                    let definite = DEFINITE_TYPO_DUPS.contains(&lw.as_str());
                    issues.push(TextIssue {
                        slide: st.slide,
                        block_id: b.id.clone(),
                        scope: b.scope,
                        kind: "duplicate".into(),
                        find,
                        replace: definite.then(|| a.to_string()),
                        reason: if definite {
                            format!("Từ “{a}” bị lặp liên tiếp")
                        } else {
                            format!("Hai từ “{a}” lặp liền nhau — kiểm tra nếu không phải từ láy/nhấn mạnh")
                        },
                        source: "rule".into(),
                    });
                    break;
                }
            }

            // 5. Thu thập số `%` kèm 2 từ nhãn phía trước để đối chiếu giữa các slide
            for (pos, pct_val) in find_percentages(t) {
                let before_words: Vec<&str> = word_spans(&t[..pos]).into_iter().map(|(_, _, s)| s).collect();
                if before_words.len() >= 2 {
                    let key = format!("{} {}", before_words[before_words.len() - 2].to_lowercase(), before_words[before_words.len() - 1].to_lowercase());
                    pct_seen.entry(key).or_default().push((st.slide, b.id.clone(), pct_val));
                }
            }
        }
    }

    // Kiểm tra số liệu % cùng nhãn xuất hiện ở ≥ 2 slide nhưng khác nhau
    for (label, list) in pct_seen {
        if list.len() < 2 {
            continue;
        }
        let first_val = &list[0].2;
        if list.iter().any(|(_, _, v)| v != first_val) {
            let summary: Vec<String> = list.iter().map(|(s, _, v)| format!("slide {s}: {v}")).collect();
            let last = &list[list.len() - 1];
            issues.push(TextIssue {
                slide: last.0,
                block_id: last.1.clone(),
                scope: TextScope::Body,
                kind: "consistency".into(),
                find: last.2.clone(),
                replace: None,
                reason: format!("Số liệu sau “{label}” khác nhau giữa các slide ({})", summary.join(", ")),
                source: "rule".into(),
            });
        }
    }

    issues
}

fn find_double_space(t: &str) -> Option<usize> {
    let b = t.as_bytes();
    for i in 0..b.len().saturating_sub(1) {
        if b[i] == b' ' && b[i + 1] == b' ' {
            return Some(i);
        }
    }
    None
}

fn snippet_around(t: &str, byte_pos: usize, match_len: usize) -> String {
    let mut safe_pos = byte_pos.min(t.len());
    while safe_pos > 0 && !t.is_char_boundary(safe_pos) {
        safe_pos -= 1;
    }
    let mut start = safe_pos;
    let mut back = 0;
    for (idx, _) in t[..safe_pos].char_indices().rev() {
        start = idx;
        back += 1;
        if back >= 10 {
            break;
        }
    }
    let mut after = safe_pos.saturating_add(match_len).min(t.len());
    while after < t.len() && !t.is_char_boundary(after) {
        after += 1;
    }
    let mut end = after;
    let mut fwd = 0;
    for (off, c) in t[after..].char_indices() {
        end = after + off + c.len_utf8();
        fwd += 1;
        if fwd >= 10 {
            break;
        }
    }
    t[start..end].to_string()
}

fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        if c == ' ' {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out
}

fn word_spans(t: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in t.char_indices() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            out.push((s, i, &t[s..i]));
        }
    }
    if let Some(s) = start {
        out.push((s, t.len(), &t[s..]));
    }
    out
}

fn find_percentages(t: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let s = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || b[i] == b',') {
                i += 1;
            }
            let num_end = i;
            while i < b.len() && b[i] == b' ' {
                i += 1;
            }
            if b.get(i) == Some(&b'%') && num_end > s {
                out.push((s, t[s..=i].to_string()));
                i += 1;
                continue;
            }
            if i >= b.len() {
                break;
            }
        }
        let Some(c) = t[i..].chars().next() else { break };
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<!doctype html>
<html lang="vi">
<head>
  <meta charset="utf-8">
  <title>Báo cáo quý</title>
  <style>.head { color: red; } /* lỗi  chính tả giả */</style>
  <script>const x = "TODO trong script";</script>
</head>
<body>
  <!-- HTML comment có lỗi  chính tả và TODO nhưng PHẢI bị bỏ qua -->
  <div id="fit">
    <section class="stage" data-a="up">
      <h1 class="head">Doanh thu tăng  mạnh</h1>
      <p>Đạt mức 30% trong quý , xem [cần điền: nguồn]</p>
      <p>Phân tích của của đội ngũ bán hàng &amp; tiếp thị</p>
      <svg viewBox="0 0 100 100"><text>TODO SVG</text></svg>
    </section>
  </div>
  <aside class="notes">Nhắc khán giả về mục tiêu năm nay .</aside>
</body>
</html>"#;

    #[test]
    fn trich_xuat_dung_scope_va_bo_comment_svg_style() {
        // Trường hợp <title> trùng metadata title → không lặp t2
        let st = extract_slide_text(1, "slides/01.html", SAMPLE, Some("Báo cáo quý"), None);
        assert!(st.blocks.iter().any(|b| b.id == "t1" && b.scope == TextScope::Title && b.text == "Báo cáo quý"));
        assert!(!st.blocks.iter().any(|b| b.id == "t2"));
        assert!(st.blocks.iter().any(|b| b.scope == TextScope::Body && b.text == "Doanh thu tăng  mạnh"));
        assert!(st.blocks.iter().any(|b| b.scope == TextScope::Body && b.text.contains("bán hàng & tiếp thị")));
        assert!(st.blocks.iter().any(|b| b.scope == TextScope::Notes && b.text.contains("mục tiêu năm nay")));
        let all: String = st.blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" | ");
        assert!(!all.contains("HTML comment"));
        assert!(!all.contains("TODO trong script"));
        assert!(!all.contains("TODO SVG"));
        assert!(!all.contains("color: red"));

        // Trường hợp <title> khác metadata → giữ cả t1 và t2
        let st2 = extract_slide_text(1, "slides/01.html", SAMPLE, Some("Bìa mở đầu"), Some("Ghi chú ngoài"));
        assert!(st2.blocks.iter().any(|b| b.id == "t1" && b.text == "Bìa mở đầu"));
        assert!(st2.blocks.iter().any(|b| b.id == "t2" && b.text == "Báo cáo quý"));
        assert!(st2.blocks.iter().any(|b| b.id == "n0" && b.text == "Ghi chú ngoài"));
    }

    #[test]
    fn kiem_tra_offline_bat_dung_va_bo_qua_comment() {
        let s1 = extract_slide_text(1, "01.html", SAMPLE, Some("Báo cáo quý"), None);
        let s2 = extract_slide_text(2, "02.html", "<body><p>Đạt mức 45% trong quý</p></body>", Some("Tổng kết"), None);
        let issues = check_offline(&[s1, s2]);
        assert!(issues.iter().any(|i| i.kind == "spacing" && i.slide == 1));
        assert!(issues.iter().any(|i| i.kind == "punctuation" && i.slide == 1 && i.scope == TextScope::Body));
        assert!(issues.iter().any(|i| i.kind == "punctuation" && i.slide == 1 && i.scope == TextScope::Notes));
        assert!(issues.iter().any(|i| i.kind == "placeholder" && i.slide == 1));
        assert!(issues.iter().any(|i| i.kind == "duplicate" && i.find == "của của"));
        assert!(issues.iter().any(|i| i.kind == "missing_notes" && i.slide == 2));
        assert!(issues.iter().any(|i| i.kind == "consistency" && i.find == "45%"));
        assert!(!issues.iter().any(|i| i.find.contains("TODO") || i.find.contains("comment")));
    }

    #[test]
    fn va_byte_exact_giu_nguyen_html_css_svg_comment() {
        let (out, applied, skipped) = apply_text_patches(
            SAMPLE,
            Some("Báo cáo quý"),
            &[
                TextPatch { block_id: "b1".into(), find: "tăng  mạnh".into(), replace: "tăng mạnh".into() },
                TextPatch { block_id: "b3".into(), find: "của của".into(), replace: "của".into() },
                TextPatch { block_id: "b3".into(), find: "bán hàng & tiếp thị".into(), replace: "bán hàng & MKT".into() },
                TextPatch { block_id: "n1".into(), find: "năm nay .".into(), replace: "năm nay.".into() },
                TextPatch { block_id: "b99".into(), find: "x".into(), replace: "y".into() },
            ],
        );
        assert_eq!(applied, 4);
        assert_eq!(skipped.len(), 1);
        assert!(out.contains("<h1 class=\"head\">Doanh thu tăng mạnh</h1>"));
        assert!(out.contains("Phân tích của đội ngũ bán hàng &amp; MKT"));
        assert!(out.contains("mục tiêu năm nay.</aside>"));
        // Mọi phần ngoài text patch giữ nguyên 100% từng byte
        assert!(out.contains("<!-- HTML comment có lỗi  chính tả và TODO nhưng PHẢI bị bỏ qua -->"));
        assert!(out.contains("<svg viewBox=\"0 0 100 100\"><text>TODO SVG</text></svg>"));
        assert!(out.contains("<style>.head { color: red; } /* lỗi  chính tả giả */</style>"));
    }

    #[test]
    fn giam_manh_kich_thuoc_so_voi_html_goc() {
        let css = ".card{position:absolute;left:140px;top:330px;padding:32px;background:var(--card);border-radius:16px;}".repeat(8);
        let svg = "<svg viewBox=\"0 0 400 200\">".to_string() + &"<path d=\"M0,10 L100,20 C150,30 200,40 300,50 Z\" stroke=\"#fff\"/>".repeat(12) + "</svg>";
        let html = format!("<html><head><title>Kế hoạch năm</title><style>{css}</style></head><body><!-- ghi chú dài {} --><section class=\"stage\"><h1>Mục tiêu 2027</h1>{svg}</section><aside class=\"notes\">Trình bày ngắn gọn.</aside></body></html>", "x".repeat(400));
        let st = extract_slide_text(1, "01.html", &html, Some("Kế hoạch năm"), None);
        let json_len = compact_json(&[st]).to_string().len();
        assert!(json_len * 3 < html.len(), "json={json_len}, html={}", html.len());
    }

    #[test]
    fn khong_panic_voi_chuoi_ket_thuc_bang_so_va_unicode_dac_biet() {
        let html = "<body><p>Mỗi slide là một file HTML 1920×1080</p><p>Năm 2026</p><p>Tăng 50   </p><p>Tăng  nhanh</p><p>İ TODO</p><p>Đạt 100%</p></body>";
        let st = extract_slide_text(1, "01.html", html, Some("1920×1080"), Some("Năm 2027"));
        let issues = check_offline(&[st]);
        assert!(issues.iter().any(|i| i.kind == "placeholder"));
        assert!(issues.iter().any(|i| i.kind == "spacing"));
        assert_eq!(find_percentages("Đạt 100%").len(), 1);
        assert!(find_percentages("1920×1080").is_empty());
        assert!(find_percentages("Tăng 50   ").is_empty());
    }

    #[test]
    fn tu_lay_tieng_viet_khong_bao_nham_loi_lap_tu() {
        let html = "<body><p>Thực hiện song song và từ từ, luôn luôn đều đều, người người tham gia.</p><p>Kết quả của của nhóm, học học thêm.</p></body>";
        let st = extract_slide_text(1, "01.html", html, Some("Kiểm tra từ láy"), Some("Ghi chú đủ."));
        let lines = compact_lines(&[st.clone()]);
        assert!(lines.contains("# S1\nt1|Kiểm tra từ láy"));
        assert!(lines.contains("|Thực hiện song song"));
        let issues = check_offline(&[st]);
        assert!(!issues.iter().any(|i| i.find.to_lowercase().contains("song")));
        assert!(!issues.iter().any(|i| i.find.to_lowercase().contains("từ từ")));
        assert!(!issues.iter().any(|i| i.find.to_lowercase().contains("luôn luôn")));
        assert!(!issues.iter().any(|i| i.find.to_lowercase().contains("đều đều")));
        assert!(!issues.iter().any(|i| i.find.to_lowercase().contains("người người")));
        assert!(issues.iter().any(|i| i.kind == "duplicate" && i.find == "của của" && i.replace.as_deref() == Some("của")));
    }
}
