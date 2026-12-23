//! JSON gửi cho trang diễn giả / khán giả, lọc ghi chú khỏi slide, xuất Q&A ra Markdown.

use crate::model::{Question, RemoteDeck, Snapshot};
use chrono::{DateTime, Local, TimeZone, Timelike, Datelike};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;

const HIDE_NOTES_CSS: &str = "<style data-hp>aside.notes{display:none!important}</style>";

/// Bỏ `<aside class="notes">…</aside>` và thêm CSS ẩn ghi chú (giống `stripNotes` của remote.js).
pub fn strip_notes(html: &str) -> String {
    static ASIDE: OnceLock<Regex> = OnceLock::new();
    static HEAD: OnceLock<Regex> = OnceLock::new();
    let aside = ASIDE.get_or_init(|| {
        Regex::new(r#"(?i)<aside\b[^>]*class\s*=\s*["'][^"']*\bnotes\b[^"']*["'][^>]*>[\s\S]*?</aside>"#).unwrap()
    });
    let head = HEAD.get_or_init(|| Regex::new(r"(?i)</head>").unwrap());
    let stripped = aside.replace_all(html, "");
    match head.find(&stripped) {
        Some(m) => format!("{}{}{}", &stripped[..m.start()], HIDE_NOTES_CSS, &stripped[m.start()..]),
        None => format!("{HIDE_NOTES_CSS}{stripped}"),
    }
}

pub(crate) fn presenter_payload(rev: u64, draw_seq: u64, s: &Snapshot, audience_count: usize, deck: Option<&RemoteDeck>) -> Value {
    let mut state = serde_json::to_value(s).unwrap_or_else(|_| json!({}));
    if let Value::Object(m) = &mut state { m.insert("audienceCount".into(), json!(audience_count)); }
    json!({
        "rev": rev,
        "drawSeq": draw_seq,
        "state": state,
        "deck": deck.map(|d| json!({
            "title": d.title,
            "slides": d.slides.iter().map(|s| json!({ "title": s.title, "notes": s.notes })).collect::<Vec<_>>(),
        })),
    })
}

/// Khán giả: không có ghi chú, không có câu hỏi chưa chiếu, tên slide chưa tới bị ẩn.
pub(crate) fn audience_payload(rev: u64, draw_seq: u64, s: &Snapshot, deck: Option<&RemoteDeck>) -> Value {
    let max_r = s.max_reached;
    let qa: Vec<Value> = s.qa_list.iter().filter(|q| q.spotlight)
        .map(|q| json!({ "id": q.id, "author": q.author, "text": q.text, "spotlight": true }))
        .collect();
    let poll = s.poll.as_ref().map(|p| json!({
        "id": p.id,
        "question": p.question,
        "open": p.open,
        "options": p.options.iter().map(|o| json!({ "text": o.text, "votes": o.votes })).collect::<Vec<_>>(),
    }));
    json!({
        "rev": rev,
        "drawSeq": draw_seq,
        "state": {
            "index": s.index,
            "maxReached": max_r,
            "step": s.step,
            "stepTotal": s.step_total,
            "screen": s.screen,
            "showing": s.showing,
            "qaOpen": s.qa_open,
            "reactionsOn": s.reactions_on,
            "lang": if s.lang.is_empty() { "vi" } else { s.lang.as_str() },
            "i18nOpen": s.i18n_open,
            "i18nLangs": if s.i18n_open { s.i18n_langs.as_slice() } else { &[] },
            "qaList": qa,
            "poll": poll,
        },
        "deck": deck.map(|d| json!({
            // Đảm bảo không bao giờ phát id rỗng (nếu rỗng watch.html sẽ tạo URL /deck//... gây lỗi 403)
            "id": if d.id.is_empty() { "deck" } else { d.id.as_str() },
            "title": d.title,
            "size": [d.size.0, d.size.1],
            "slides": d.slides.iter().enumerate().map(|(i, sl)| json!({
                "file": sl.file,
                "title": if i <= max_r { sl.title.as_str() } else { "" },
            })).collect::<Vec<_>>(),
        })),
    })
}

/// Gộp `extra` (object) vào `base` (object).
pub(crate) fn merged(mut base: Value, extra: Value) -> Value {
    if let (Value::Object(b), Value::Object(e)) = (&mut base, extra) {
        let e: Map<String, Value> = e;
        for (k, v) in e { b.insert(k, v); }
    }
    base
}

fn fmt_datetime(t: &DateTime<Local>, en: bool) -> String {
    if en {
        let (pm, h) = t.hour12();
        format!("{}/{}/{}, {}:{:02}:{:02} {}", t.month(), t.day(), t.year(), h, t.minute(), t.second(), if pm { "PM" } else { "AM" })
    } else {
        format!("{:02}:{:02}:{:02} {}/{}/{}", t.hour(), t.minute(), t.second(), t.day(), t.month(), t.year())
    }
}

fn fmt_hm(t: &DateTime<Local>, en: bool) -> String {
    if en {
        let (pm, h) = t.hour12();
        format!("{:02}:{:02} {}", h, t.minute(), if pm { "PM" } else { "AM" })
    } else {
        format!("{:02}:{:02}", t.hour(), t.minute())
    }
}

/// Tổng hợp câu hỏi ra Markdown (giống `exportQaMarkdown`). `lang` là "vi" hoặc "en".
pub fn export_qa_markdown(qa: &[Question], deck_title: &str, lang: &str) -> String {
    export_qa_markdown_at(qa, deck_title, lang, Local::now())
}

/// Như [`export_qa_markdown`] nhưng cho biết "bây giờ" (để kiểm thử).
pub fn export_qa_markdown_at(qa: &[Question], deck_title: &str, lang: &str, now: DateTime<Local>) -> String {
    let en = lang == "en";
    let answered = qa.iter().filter(|q| q.answered).count();
    let title = if deck_title.is_empty() { "HTML Presenter" } else { deck_title };
    let mut lines = vec![
        format!("# {} — {}", if en { "Audience Q&A" } else { "Tổng hợp câu hỏi Q&A" }, title),
        String::new(),
        format!("- **{}:** {}", if en { "Exported at" } else { "Thời gian xuất" }, fmt_datetime(&now, en)),
        format!(
            "- **{}:** {} ({} {}, {} {})",
            if en { "Total questions" } else { "Tổng số câu hỏi" },
            qa.len(),
            answered,
            if en { "answered" } else { "đã trả lời" },
            qa.len() - answered,
            if en { "pending" } else { "chưa trả lời" },
        ),
        String::new(),
        "---".into(),
        String::new(),
    ];
    if qa.is_empty() {
        lines.push(if en { "_No questions were submitted during this session._" } else { "_Chưa có câu hỏi nào được gửi trong buổi trình bày._" }.into());
    } else {
        for (idx, q) in qa.iter().enumerate() {
            let status = match (q.answered, en) { (true, true) => "Answered", (true, false) => "Đã trả lời", (false, true) => "Pending", (false, false) => "Chưa trả lời" };
            let at = if q.at > 0 { q.at } else { now.timestamp_millis() };
            let time = Local.timestamp_millis_opt(at).single().map(|t| fmt_hm(&t, en)).unwrap_or_default();
            let who = if q.author.is_empty() { if en { "Anonymous" } else { "Ẩn danh" } } else { q.author.as_str() };
            lines.push(format!("### {}. [{}] {}", idx + 1, if q.answered { 'x' } else { ' ' }, q.text));
            let slide_part = match q.slide {
                Some(n) if n >= 1 => format!(" · **{}:** {n}", if en { "Slide" } else { "Slide" }),
                _ => String::new(),
            };
            lines.push(format!(
                "- **{}:** {} · **{}:** {} · **{}:** {}{slide_part}",
                if en { "From" } else { "Người hỏi" }, who,
                if en { "Time" } else { "Lúc" }, time,
                if en { "Status" } else { "Trạng thái" }, status,
            ));
            lines.push(String::new());
        }
    }
    lines.join("\n")
}

/// Mã QR dạng SVG kiểu "chuyên nghiệp": mức sửa lỗi M (chịu được bụi/loá máy chiếu),
/// ô dữ liệu bo tròn, ba mắt định vị vẽ thành khung bo góc; lề 3 ô (khung trắng bên ngoài bù thêm).
pub fn qr_svg(text: &str) -> String {
    use qrcode::{Color, EcLevel, QrCode};
    let Ok(code) = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)
        .or_else(|_| QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)) else { return String::new() };
    let n = code.width();
    let colors = code.to_colors();
    let m = 3usize;
    let total = n + m * 2;
    // ô thuộc mắt định vị 7x7 ở ba góc
    let finder = |r: usize, c: usize| (r < 7 && c < 7) || (r < 7 && c + 7 >= n) || (r + 7 >= n && c < 7);
    let mut d = String::new();
    for r in 0..n {
        for c in 0..n {
            if colors[r * n + c] == Color::Dark && !finder(r, c) {
                // ô vuông 0.9 bo góc 0.3
                let (x, y) = ((c + m) as f32 + 0.05, (r + m) as f32 + 0.05);
                d.push_str(&format!("M{:.2},{y:.2}h.3a.3.3 0 0 1 .3.3v.3a.3.3 0 0 1-.3.3h-.3a.3.3 0 0 1-.3-.3v-.3a.3.3 0 0 1 .3-.3z", x + 0.3));
            }
        }
    }
    // mắt định vị: vòng ngoài 7x7 (bo 2), lõi 3x3 (bo 1)
    let mut eyes = String::new();
    for (r, c) in [(0, 0), (0, n - 7), (n - 7, 0)] {
        let (x, y) = ((c + m) as f32, (r + m) as f32);
        eyes.push_str(&rrect(x, y, 7.0, 2.0));
        eyes.push_str(&rrect(x + 1.0, y + 1.0, 5.0, 1.4));
        eyes.push_str(&rrect(x + 2.0, y + 2.0, 3.0, 0.9));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {total} {total}\" style=\"stroke:none;stroke-width:0;fill:none\"><rect width=\"{total}\" height=\"{total}\" fill=\"#fff\" style=\"fill:#fff;stroke:none\"/><path d=\"{d}\" fill=\"#0f172a\" style=\"fill:#0f172a;stroke:none\"/><path d=\"{eyes}\" fill=\"#0f172a\" fill-rule=\"evenodd\" style=\"fill:#0f172a;fill-rule:evenodd;stroke:none\"/></svg>"
    )
}

/// Hình vuông cạnh `s` bo góc `r` (đường khép kín, dùng với evenodd để khoét lỗ).
fn rrect(x: f32, y: f32, s: f32, r: f32) -> String {
    let e = s - 2.0 * r;
    format!("M{},{y}h{e}a{r},{r} 0 0 1 {r},{r}v{e}a{r},{r} 0 0 1 -{r},{r}h-{e}a{r},{r} 0 0 1 -{r},-{r}v-{e}a{r},{r} 0 0 1 {r},-{r}z", x + r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_notes_removes_aside_and_adds_css() {
        let h = "<html><head><title>x</title></head><body><h1>A</h1><ASIDE class=\"x notes\">bí mật</ASIDE><aside class='other'>ok</aside></body></html>";
        let out = strip_notes(h);
        assert!(!out.contains("bí mật"));
        assert!(out.contains("<aside class='other'>ok</aside>"));
        assert!(out.contains(&format!("{HIDE_NOTES_CSS}</head>")));
        let no_head = strip_notes("<p>hi</p><aside class=\"notes\">n</aside>");
        assert_eq!(no_head, format!("{HIDE_NOTES_CSS}<p>hi</p>"));
    }

    #[test]
    fn qr_svg_shape() {
        let s = qr_svg("http://192.168.1.5:41234/watch?k=abcdef");
        assert!(s.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 "));
        assert!(s.contains("<path d=\"M"));
        // phiên bản nhỏ nhất đủ chứa: cạnh 21..=41 ô + 6 ô lề; có ba mắt định vị bo góc
        let total: usize = s.split("viewBox=\"0 0 ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!((27..=47).contains(&total), "{total}");
        assert!(s.contains("fill-rule=\"evenodd\"") && s.matches("M").count() > 100);
    }

    #[test]
    fn markdown_export() {
        let now = Local.with_ymd_and_hms(2026, 1, 5, 9, 7, 3).unwrap();
        let at = Local.with_ymd_and_hms(2026, 1, 5, 14, 30, 0).unwrap().timestamp_millis();
        let qa = vec![
            Question { id: "a".into(), author: "".into(), text: "Câu 1?".into(), at, answered: true, spotlight: false, slide: None },
            Question { id: "b".into(), author: "Lan".into(), text: "Câu 2?".into(), at, answered: false, spotlight: false, slide: Some(4) },
        ];
        let md = export_qa_markdown_at(&qa, "Bộ slide", "vi", now);
        let want = "# Tổng hợp câu hỏi Q&A — Bộ slide\n\n- **Thời gian xuất:** 09:07:03 5/1/2026\n- **Tổng số câu hỏi:** 2 (1 đã trả lời, 1 chưa trả lời)\n\n---\n\n\
### 1. [x] Câu 1?\n- **Người hỏi:** Ẩn danh · **Lúc:** 14:30 · **Trạng thái:** Đã trả lời\n\n\
### 2. [ ] Câu 2?\n- **Người hỏi:** Lan · **Lúc:** 14:30 · **Trạng thái:** Chưa trả lời · **Slide:** 4\n";
        assert_eq!(md, want);
        let en = export_qa_markdown_at(&[], "", "en", now);
        assert!(en.starts_with("# Audience Q&A — HTML Presenter\n\n- **Exported at:** 1/5/2026, 9:07:03 AM\n- **Total questions:** 0 (0 answered, 0 pending)"));
        assert!(en.ends_with("_No questions were submitted during this session._"));
    }
}
