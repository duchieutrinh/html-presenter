//! Quét và đề xuất các khối HTML đẹp / hình SVG minh hoạ tái sử dụng từ slide đang mở
//! hoặc từ các slide AI vừa tạo/sửa (**0 token**, chạy offline trong vài ms).
//! Mọi đề xuất đều được:
//! - Cắt byte-exact từ HTML gốc bằng `edit::htmledit::index` (sạch, không chứa `data-hp`).
//! - Lọc an toàn qua `ai::guard::check_vault_fragment()` (`html5ever` `guard::scan`).
//! - Chống trùng với chính các mục đã có trong Kho tài sản của người dùng.

use crate::guard::check_vault_fragment;
use crate::util::{hash, head};
use deck::vault::{strip_editor_attrs, Vault, VaultKind, MAX_TEXT_BYTES};
use edit::dom::{Doc, Element, Kind, Ns};
use edit::htmledit::index;
use std::collections::HashSet;
use std::path::Path;

const MAX_BLOCK_BYTES: usize = 20_000;
const MAX_SVG_PRIMITIVES_CHECK: &[&str] = &["rect", "circle", "ellipse", "path", "polygon", "polyline", "line", "text"];

/// Một khối HTML đẹp hoặc hình SVG được đề xuất lưu vào Kho tài sản offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultSuggestion {
    pub key: String,
    pub name: String,
    pub kind: VaultKind,
    pub tags: Vec<String>,
    pub content: String,
    pub preview_text: String,
    pub slide_num: usize,
    pub slide_file: String,
    pub score: u8,
    pub bytes: usize,
    pub already_in_vault: bool,
}

/// Băm chuẩn hoá khoảng trắng để chống trùng nội dung (bất kể khác thụt lề/xuống dòng).
pub fn content_hash(raw: &str) -> String {
    let norm = strip_editor_attrs(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    hash(&norm)
}

/// Tập hash của các tài sản SVG/HTML đã tồn tại trong Kho để tự bỏ qua / gắn nhãn "Đã có".
pub fn existing_vault_hashes(vault: &Vault) -> HashSet<String> {
    let mut set = HashSet::new();
    for item in vault.list() {
        if matches!(item.kind, VaultKind::Svg | VaultKind::Html) {
            if let Ok(txt) = vault.read_text(&item.id) {
                set.insert(content_hash(&txt));
            }
        }
    }
    set
}

fn collect_text(doc: &Doc, node: usize, out: &mut String, limit: usize) {
    if out.chars().count() >= limit {
        return;
    }
    match &doc.nodes[node].kind {
        Kind::Text(t) => {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(trimmed);
            }
        }
        Kind::Element(e) if matches!(e.tag.as_str(), "script" | "style" | "template" | "aside") => {}
        _ => {
            for &c in &doc.nodes[node].children {
                collect_text(doc, c, out, limit);
                if out.chars().count() >= limit {
                    return;
                }
            }
        }
    }
}

fn count_svg_stats(doc: &Doc, node: usize, prims: &mut usize, rects: &mut usize, arrows: &mut usize, texts: &mut usize) {
    if let Kind::Element(e) = &doc.nodes[node].kind {
        let t = e.tag.as_str();
        if MAX_SVG_PRIMITIVES_CHECK.contains(&t) {
            *prims += 1;
        }
        if t == "rect" {
            *rects += 1;
        } else if t == "text" {
            *texts += 1;
        } else if t == "path" || t == "polyline" || t == "polygon" {
            *arrows += 1;
        }
    }
    for &c in &doc.nodes[node].children {
        count_svg_stats(doc, c, prims, rects, arrows, texts);
    }
}

fn parse_dim(raw: Option<&str>) -> Option<f64> {
    let s = raw?.trim().to_ascii_lowercase();
    if s.ends_with('%') {
        return None;
    }
    let clean = s.strip_suffix("px").unwrap_or(&s).trim();
    clean.parse::<f64>().ok().filter(|v| *v > 0.0)
}

fn svg_dims(e: &Element) -> (Option<f64>, Option<f64>) {
    let mut w = parse_dim(e.attr("width"));
    let mut h = parse_dim(e.attr("height"));
    if (w.is_none() || h.is_none()) && e.attr("viewbox").is_some() {
        let parts: Vec<f64> = e
            .attr("viewbox")
            .unwrap_or("")
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter_map(|p| p.parse::<f64>().ok())
            .collect();
        if parts.len() == 4 {
            if w.is_none() {
                w = Some(parts[2]);
            }
            if h.is_none() {
                h = Some(parts[3]);
            }
        }
    }
    (w, h)
}

fn has_any_class(e: &Element, list: &[&str]) -> bool {
    let Some(cls) = e.attr("class") else { return false };
    let low = cls.to_ascii_lowercase();
    low.split_whitespace().any(|c| list.contains(&c))
}

fn style_richness(e: &Element) -> usize {
    let Some(st) = e.attr("style") else { return 0 };
    let lo = st.to_ascii_lowercase();
    [
        "linear-gradient",
        "radial-gradient",
        "border-radius",
        "box-shadow",
        "border:",
        "border-left",
        "border-top",
        "background:",
        "background-color:",
        "display:grid",
        "display: grid",
        "display:flex",
        "display: flex",
        "backdrop-filter",
    ]
    .iter()
    .filter(|k| lo.contains(**k))
    .count()
}

fn is_notes(e: &Element) -> bool {
    e.tag == "aside" && e.has_class("notes")
}

fn is_stage_or_root(e: &Element) -> bool {
    e.attr("id") == Some("fit") || e.has_class("stage") || matches!(e.tag.as_str(), "body" | "html" | "head")
}

fn snippet(doc: &Doc, node: usize, max_chars: usize) -> String {
    let mut s = String::new();
    collect_text(doc, node, &mut s, max_chars + 16);
    let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() > max_chars {
        format!("{}…", head(&clean, max_chars).trim())
    } else {
        clean
    }
}

fn classify_svg(doc: &Doc, node: usize, prims: usize, rects: usize, arrows: usize, texts: usize) -> (String, Vec<String>, u8) {
    let preview = snippet(doc, node, 32);
    let (base, tags, score) = if rects >= 3 && texts >= 2 && arrows == 0 {
        ("Biểu đồ cột SVG", vec!["biểu đồ", "số liệu"], 88)
    } else if rects >= 2 && arrows >= 1 {
        ("Sơ đồ quy trình SVG", vec!["quy trình", "sơ đồ"], 90)
    } else if prims >= 4 {
        ("Minh hoạ SVG", vec!["biểu đồ", "icon"], 80)
    } else {
        ("Hình SVG", vec!["icon"], 68)
    };
    let name = if preview.is_empty() {
        base.to_string()
    } else {
        format!("{base}: {preview}")
    };
    (head(&name, 72), tags.into_iter().map(str::to_string).collect(), score)
}

/// Phân loại 1 khối HTML tái sử dụng → `Some((score, base_label, tags, stop_descending_html))`.
fn classify_html_block(doc: &Doc, node: usize, e: &Element, raw_len: usize, preview: &str) -> Option<(u8, &'static str, Vec<&'static str>, bool)> {
    let tag = e.tag.as_str();
    if !matches!(tag, "div" | "section" | "article" | "ul" | "ol" | "table" | "figure" | "blockquote") {
        return None;
    }
    if raw_len < 60 || raw_len > MAX_BLOCK_BYTES {
        return None;
    }
    let has_text = !preview.trim().is_empty();
    let rich = style_richness(e);

    if tag == "table" && has_text {
        return Some((86, "Bảng dữ liệu", vec!["biểu đồ", "bảng"], true));
    }
    if tag == "blockquote" && has_text {
        return Some((76, "Khối trích dẫn", vec!["bìa", "trích dẫn"], true));
    }
    if tag == "figure" {
        return Some((78, "Khung minh hoạ", vec!["bố cục"], true));
    }
    if has_any_class(e, &["timeline", "steps", "flow", "roadmap", "funnel", "process"]) && has_text {
        return Some((88, "Khối quy trình", vec!["quy trình", "bố cục"], true));
    }
    if has_any_class(e, &["chart", "bar-track", "bar-fill", "bars", "donut", "pie"]) {
        return Some((84, "Biểu đồ HTML", vec!["biểu đồ", "số liệu"], true));
    }
    if has_any_class(e, &["browser", "mockup", "device", "frame", "window"]) {
        return Some((82, "Khung trình duyệt", vec!["bố cục", "khung"], true));
    }
    if has_any_class(e, &["stat", "kpi", "big-num", "metric", "metrics"]) && has_text {
        return Some((83, "Khối số liệu", vec!["số liệu", "biểu đồ"], true));
    }
    if has_any_class(e, &["card", "panel", "callout", "quote", "banner", "highlight", "compare", "feature", "pricing", "persona"]) && has_text {
        return Some((80, "Thẻ nội dung", vec!["thẻ", "bố cục"], true));
    }
    if has_any_class(e, &["ticks", "checklist"]) && has_text {
        return Some((74, "Danh sách tích", vec!["bố cục"], true));
    }
    if has_any_class(e, &["grid", "cols", "row", "columns", "split"]) && has_text && raw_len <= 14_000 {
        let el_kids = doc.nodes[node].children.iter().filter(|&&c| doc.el(c).is_some()).count();
        if (2..=4).contains(&el_kids) {
            return Some((75, "Cụm bố cục", vec!["bố cục"], false));
        }
    }
    // Khối HTML tự style đẹp (dù không dùng class có sẵn, vd từ PPTX v2 hoặc AI sáng tạo)
    let lo_st = e.attr("style").unwrap_or("").to_ascii_lowercase();
    let looks_like_card = lo_st.contains("background") && (lo_st.contains("border-radius") || lo_st.contains("border")) && (lo_st.contains("padding") || has_text);
    if (rich >= 3 || looks_like_card) && has_text && raw_len <= 10_000 && !is_stage_or_root(e) {
        return Some((70, "Khối thiết kế", vec!["bố cục"], true));
    }
    None
}

/// Quét 1 slide HTML (hoàn toàn offline, 0 token) và trả danh sách các khối đẹp / SVG an toàn.
pub fn suggest_from_slide(
    slide_num: usize,
    slide_file: &str,
    html: &str,
    existing_hashes: &HashSet<String>,
    max_items: usize,
) -> Vec<VaultSuggestion> {
    if max_items == 0 || html.trim().is_empty() {
        return Vec::new();
    }
    let idx = index(html);
    let doc = &idx.doc;
    let Some(body) = doc.body else {
        return Vec::new();
    };

    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<VaultSuggestion> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn walk(
        html: &str,
        doc: &Doc,
        node: usize,
        in_svg: bool,
        in_stage: bool,
        slide_num: usize,
        slide_file: &str,
        existing_hashes: &HashSet<String>,
        seen: &mut HashSet<String>,
        out: &mut Vec<VaultSuggestion>,
    ) {
        let Some(e) = doc.el(node) else {
            for &c in &doc.nodes[node].children {
                walk(html, doc, c, in_svg, in_stage, slide_num, slide_file, existing_hashes, seen, out);
            }
            return;
        };
        if matches!(e.tag.as_str(), "script" | "style" | "template") || is_notes(e) {
            return;
        }
        let now_in_stage = in_stage || e.has_class("stage");
        let is_svg = e.tag == "svg" || e.ns == Ns::Svg;

        if e.has_loc && e.tag == "svg" && !in_svg {
            // Bỏ qua icon UI nhỏ kiểu `<svg class="ic">` hoặc <= 40px
            let is_ui_icon = e.has_class("ic") || e.has_class("icon-sm");
            let (w, h) = svg_dims(e);
            let tiny = w.is_some_and(|x| x <= 40.0) && h.is_some_and(|y| y <= 40.0);
            if !is_ui_icon && !tiny && e.end <= html.len() && e.start < e.end {
                let mut prims = 0;
                let mut rects = 0;
                let mut arrows = 0;
                let mut texts = 0;
                count_svg_stats(doc, node, &mut prims, &mut rects, &mut arrows, &mut texts);
                let raw = strip_editor_attrs(&html[e.start..e.end]);
                if raw.len() <= MAX_TEXT_BYTES && (prims >= 2 || raw.len() >= 180) && check_vault_fragment("svg", &raw).is_ok() {
                    let key = content_hash(&raw);
                    if seen.insert(key.clone()) {
                        let (name, tags, score) = classify_svg(doc, node, prims, rects, arrows, texts);
                        out.push(VaultSuggestion {
                            already_in_vault: existing_hashes.contains(&key),
                            key,
                            name,
                            kind: VaultKind::Svg,
                            tags,
                            bytes: raw.len(),
                            content: raw,
                            preview_text: snippet(doc, node, 80),
                            slide_num,
                            slide_file: slide_file.to_string(),
                            score,
                        });
                    }
                }
            }
            return;
        }

        if is_svg {
            return;
        }

        let mut stop_html = false;
        if e.has_loc && !is_stage_or_root(e) && e.end <= html.len() && e.start < e.end {
            let raw_len = e.end - e.start;
            let preview = snippet(doc, node, 90);
            if let Some((score, base, tags, stop)) = classify_html_block(doc, node, e, raw_len, &preview) {
                let raw = strip_editor_attrs(&html[e.start..e.end]);
                if raw.len() <= MAX_TEXT_BYTES && check_vault_fragment("html", &raw).is_ok() {
                    let key = content_hash(&raw);
                    if seen.insert(key.clone()) {
                        let short = head(&preview, 32);
                        let name = if short.is_empty() {
                            base.to_string()
                        } else {
                            format!("{base}: {short}")
                        };
                        out.push(VaultSuggestion {
                            already_in_vault: existing_hashes.contains(&key),
                            key,
                            name: head(&name, 72),
                            kind: VaultKind::Html,
                            tags: tags.into_iter().map(str::to_string).collect(),
                            bytes: raw.len(),
                            content: raw,
                            preview_text: preview,
                            slide_num,
                            slide_file: slide_file.to_string(),
                            score,
                        });
                    }
                }
                stop_html = stop;
            }
        }

        for &c in &doc.nodes[node].children {
            if stop_html {
                // Vẫn tìm SVG minh hoạ lớn nằm bên trong thẻ card/panel đã chọn
                walk_svg_only(html, doc, c, slide_num, slide_file, existing_hashes, seen, out);
            } else {
                walk(html, doc, c, false, now_in_stage, slide_num, slide_file, existing_hashes, seen, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_svg_only(
        html: &str,
        doc: &Doc,
        node: usize,
        slide_num: usize,
        slide_file: &str,
        existing_hashes: &HashSet<String>,
        seen: &mut HashSet<String>,
        out: &mut Vec<VaultSuggestion>,
    ) {
        let Some(e) = doc.el(node) else { return };
        if matches!(e.tag.as_str(), "script" | "style" | "template") || is_notes(e) {
            return;
        }
        if e.has_loc && e.tag == "svg" {
            let is_ui_icon = e.has_class("ic") || e.has_class("icon-sm");
            let (w, h) = svg_dims(e);
            let tiny = w.is_some_and(|x| x <= 40.0) && h.is_some_and(|y| y <= 40.0);
            if !is_ui_icon && !tiny && e.end <= html.len() && e.start < e.end {
                let mut prims = 0;
                let mut rects = 0;
                let mut arrows = 0;
                let mut texts = 0;
                count_svg_stats(doc, node, &mut prims, &mut rects, &mut arrows, &mut texts);
                let raw = strip_editor_attrs(&html[e.start..e.end]);
                if raw.len() <= MAX_TEXT_BYTES && (prims >= 2 || raw.len() >= 180) && check_vault_fragment("svg", &raw).is_ok() {
                    let key = content_hash(&raw);
                    if seen.insert(key.clone()) {
                        let (name, tags, score) = classify_svg(doc, node, prims, rects, arrows, texts);
                        out.push(VaultSuggestion {
                            already_in_vault: existing_hashes.contains(&key),
                            key,
                            name,
                            kind: VaultKind::Svg,
                            tags,
                            bytes: raw.len(),
                            content: raw,
                            preview_text: snippet(doc, node, 80),
                            slide_num,
                            slide_file: slide_file.to_string(),
                            score,
                        });
                    }
                }
            }
            return;
        }
        for &c in &doc.nodes[node].children {
            walk_svg_only(html, doc, c, slide_num, slide_file, existing_hashes, seen, out);
        }
    }

    walk(html, doc, body, false, false, slide_num, slide_file, existing_hashes, &mut seen, &mut out);
    out.sort_by(|a, b| a.already_in_vault.cmp(&b.already_in_vault).then_with(|| b.score.cmp(&a.score)).then_with(|| a.slide_num.cmp(&b.slide_num)));
    out.truncate(max_items);
    out
}

/// Quét nhiều slide (dùng cho nút *Quét cả bộ* hoặc danh sách slide AI vừa tạo/sửa),
/// chống trùng chéo giữa các slide.
pub fn suggest_from_files(
    deck_root: &Path,
    slides: &[(usize, String)],
    existing_hashes: &HashSet<String>,
    max_total: usize,
) -> Vec<VaultSuggestion> {
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for (num, rel) in slides {
        let Some(abs) = deck::resolve(deck_root, rel) else { continue };
        let Ok(html) = std::fs::read_to_string(&abs) else { continue };
        for s in suggest_from_slide(*num, rel, &html, existing_hashes, 12) {
            if seen.insert(s.key.clone()) {
                all.push(s);
            }
        }
    }
    all.sort_by(|a, b| a.already_in_vault.cmp(&b.already_in_vault).then_with(|| b.score.cmp(&a.score)).then_with(|| a.slide_num.cmp(&b.slide_num)));
    all.truncate(max_total);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goi_y_svg_va_html_dep_loc_icon_nho_va_script() {
        let slide = r##"<!doctype html><html><body>
            <section class="stage">
                <svg class="ic" width="20" height="20"><circle cx="10" cy="10" r="8"/></svg>
                <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 120">
                    <rect x="10" y="20" width="120" height="80" rx="12" fill="#fdf0ec"/>
                    <path d="M140 60 H180" stroke="#c43e1c" stroke-width="4"/>
                    <rect x="190" y="20" width="120" height="80" rx="12" fill="#eef3fe"/>
                    <text x="70" y="64">Bước 1</text>
                </svg>
                <svg viewBox="0 0 200 100"><rect width="200" height="100"/><script>alert(1)</script></svg>
                <div class="card"><h3>Doanh thu Q4</h3><p>Tăng trưởng 128% so với cùng kỳ năm ngoái.</p></div>
                <div style="background:#17191e;border-radius:16px;padding:24px;color:#fff">Thông điệp cốt lõi</div>
                <div class="card" onclick="evil()">Không an toàn</div>
                <aside class="notes">Ghi chú người nói không được gợi ý</aside>
            </section>
        </body></html>"##;

        let got = suggest_from_slide(1, "slides/01.html", slide, &HashSet::new(), 20);
        // Phải có sơ đồ SVG, thẻ .card an toàn, và khối tự style đẹp
        assert!(got.iter().any(|s| s.kind == VaultKind::Svg && s.name.contains("Sơ đồ quy trình")));
        assert!(got.iter().any(|s| s.kind == VaultKind::Html && s.name.contains("Thẻ nội dung") && s.preview_text.contains("Doanh thu Q4")));
        assert!(got.iter().any(|s| s.kind == VaultKind::Html && s.preview_text.contains("Thông điệp cốt lõi")));
        // Không được có icon nhỏ, script SVG, div onclick, hay notes
        assert!(!got.iter().any(|s| s.content.contains("class=\"ic\"")));
        assert!(!got.iter().any(|s| s.content.contains("<script")));
        assert!(!got.iter().any(|s| s.content.contains("onclick=")));
        assert!(!got.iter().any(|s| s.content.contains("Ghi chú người nói")));

        // Chống trùng với Kho đã có
        let first_key = got[0].key.clone();
        let mut ex = HashSet::new();
        ex.insert(first_key.clone());
        let got2 = suggest_from_slide(1, "slides/01.html", slide, &ex, 20);
        let hit = got2.iter().find(|s| s.key == first_key).unwrap();
        assert!(hit.already_in_vault);
    }
}
