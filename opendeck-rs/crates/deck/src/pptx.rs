//! Nhập và chuẩn hoá file PowerPoint (`.pptx`, `.ppt`, `.odp`) và Google Slides (tải về `.pptx`)
//! thành gói slide HTML chuẩn OpenDeck 1920×1080 (`deck.json` + `assets/` + `slides/01.html`…).
//! Hoàn toàn offline, không thêm crate ngoài (chỉ dùng `zip` + bộ đọc XML gọn nhẹ).
//!
//! Hỗ trợ:
//! - Giữ nguyên hình khối (`rect`, `roundRect`, `ellipse`, `triangle`, `diamond`, mũi tên…), viền (`a:ln`),
//!   màu nền/gradient (`a:gradFill`), độ mờ (`a:alpha`), đường nối/mũi tên (`p:cxnSp`), xoay/lật (`rot`/`flipH`/`flipV`),
//!   kế thừa màu từ `<p:style>`, và phép biến đổi nhóm (`p:grpSp`).
//! - Ánh xạ thông minh họ font (sans geometric/humanist, serif, display, mono) kèm cảnh báo font cũ (`VNI-*`, `.Vn*`)
//!   hoặc font lạ vào `deck.json["fonts"]` để người dùng và Trợ lý AI cùng chuyển đổi.
//! - Giữ nguyên định dạng **video** (`<video controls poster=…>`) và **âm thanh** (`<audio controls>`) nhúng trong `.pptx`.

use crate::{DeckError, MAX_BYTES, MAX_FILES};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Các định dạng trình chiếu ngoài được hỗ trợ nhập trực tiếp.
pub fn is_office_slide_file(p: &Path) -> bool {
    matches!(
        p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("pptx" | "ppt" | "odp")
    )
}

/// Kiểm tra `.pptx` (đọc trực tiếp offline).
pub fn is_pptx_file(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(), Some("pptx"))
}

// ───────────────────── Bộ đọc XML gọn nhẹ (zero-dep) ─────────────────────

#[derive(Debug, Clone)]
struct XmlNode {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<XmlNode>,
    text: String,
}

impl XmlNode {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    fn attr_local(&self, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == local || k.rsplit_once(':').is_some_and(|(_, r)| r == local))
            .map(|(_, v)| v.as_str())
    }
    fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children.iter().filter(move |c| c.name == name)
    }
    fn find_desc(&self, name: &str) -> Option<&XmlNode> {
        if self.name == name {
            return Some(self);
        }
        for c in &self.children {
            if let Some(hit) = c.find_desc(name) {
                return Some(hit);
            }
        }
        None
    }
    fn collect_text(&self, out: &mut String) {
        if !self.text.is_empty() {
            out.push_str(&self.text);
        }
        for c in &self.children {
            c.collect_text(out);
        }
    }
}

fn local_name(raw: &str) -> String {
    raw.rsplit_once(':').map(|(_, r)| r).unwrap_or(raw).to_string()
}

fn decode_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        if b[i] == b'&' {
            if let Some(semi) = s[i..].find(';').map(|off| i + off) {
                let ent = &s[i + 1..semi];
                let ch = match ent {
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "amp" => Some('&'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(c) = ch {
                    out.push(c);
                    i = semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let b = raw.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' && b[i] != b'>' {
            i += 1;
        }
        if i == ks {
            i += 1;
            continue;
        }
        let key = raw[ks..i].to_string();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = match b.get(i).copied() {
            Some(q @ (b'"' | b'\'')) => {
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                let v = &raw[vs..i];
                if i < b.len() {
                    i += 1;
                }
                decode_xml_entities(v)
            }
            _ => {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' && b[i] != b'/' {
                    i += 1;
                }
                decode_xml_entities(&raw[vs..i])
            }
        };
        out.push((key, val));
    }
    out
}

fn parse_xml(src: &str) -> Option<XmlNode> {
    let s = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut stack: Vec<XmlNode> = vec![XmlNode { name: "__root__".into(), attrs: vec![], children: vec![], text: String::new() }];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            if s[i..].starts_with("<!--") {
                i = s[i + 4..].find("-->").map(|off| i + 4 + off + 3).unwrap_or(b.len());
                continue;
            }
            if s[i..].starts_with("<![CDATA[") {
                if let Some(end) = s[i + 9..].find("]]>").map(|off| i + 9 + off) {
                    if let Some(top) = stack.last_mut() {
                        top.text.push_str(&s[i + 9..end]);
                    }
                    i = end + 3;
                    continue;
                }
            }
            if s[i..].starts_with("<?") {
                i = s[i + 2..].find("?>").map(|off| i + 2 + off + 2).unwrap_or(b.len());
                continue;
            }
            if s[i..].starts_with("<!") {
                i = s[i + 2..].find('>').map(|off| i + 2 + off + 1).unwrap_or(b.len());
                continue;
            }
            let mut j = i + 1;
            let mut quote: Option<u8> = None;
            while j < b.len() {
                if let Some(q) = quote {
                    if b[j] == q {
                        quote = None;
                    }
                } else if b[j] == b'"' || b[j] == b'\'' {
                    quote = Some(b[j]);
                } else if b[j] == b'>' {
                    break;
                }
                j += 1;
            }
            if j >= b.len() {
                break;
            }
            let inner = &s[i + 1..j];
            i = j + 1;
            let trimmed = inner.trim();
            if let Some(close_name) = trimmed.strip_prefix('/') {
                let target = local_name(close_name.trim());
                if stack.len() > 1 {
                    let mut popped = Vec::new();
                    let mut matched = false;
                    while stack.len() > 1 {
                        let node = stack.pop().unwrap();
                        if node.name == target {
                            if let Some(parent) = stack.last_mut() {
                                parent.children.push(node);
                            }
                            matched = true;
                            break;
                        }
                        popped.push(node);
                    }
                    if !matched {
                        for n in popped.into_iter().rev() {
                            stack.push(n);
                        }
                    }
                }
                continue;
            }
            let (self_close, body) = match trimmed.strip_suffix('/') {
                Some(rest) => (true, rest.trim()),
                None => (false, trimmed),
            };
            let name_end = body.find(|c: char| c.is_ascii_whitespace()).unwrap_or(body.len());
            let name = local_name(&body[..name_end]);
            let attrs = parse_attrs(&body[name_end..]);
            let node = XmlNode { name, attrs, children: vec![], text: String::new() };
            if self_close {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            } else {
                stack.push(node);
            }
        } else {
            let next_lt = s[i..].find('<').map(|off| i + off).unwrap_or(b.len());
            let chunk = &s[i..next_lt];
            if !chunk.is_empty() {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&decode_xml_entities(chunk));
                }
            }
            i = next_lt;
        }
    }
    while stack.len() > 1 {
        let node = stack.pop().unwrap();
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        }
    }
    stack.pop()?.children.into_iter().next()
}

// ───────────────────── Tiện ích đường dẫn & HTML ─────────────────────

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn safe_media_name(raw: &str, idx: usize) -> String {
    let base = raw.rsplit('/').next().unwrap_or(raw);
    let mut clean: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '-' })
        .collect();
    if clean.is_empty() || clean.starts_with('.') {
        clean = format!("media-{idx}.bin");
    }
    clean
}

fn resolve_rel_path(base_xml: &str, target: &str) -> String {
    let t = target.replace('\\', "/");
    if let Some(abs) = t.strip_prefix('/') {
        return abs.to_string();
    }
    let dir = base_xml.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut parts: Vec<&str> = if dir.is_empty() { vec![] } else { dir.split('/').collect() };
    for seg in t.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            x => parts.push(x),
        }
    }
    parts.join("/")
}

#[derive(Debug, Clone)]
struct RelEntry {
    target: String,
    external: bool,
}

fn parse_rels(xml: &str) -> HashMap<String, RelEntry> {
    let mut map = HashMap::new();
    let Some(root) = parse_xml(xml) else { return map };
    for rel in root.children_named("Relationship") {
        if let (Some(id), Some(target)) = (rel.attr("Id"), rel.attr("Target")) {
            let external = rel.attr("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
            map.insert(id.to_string(), RelEntry { target: target.to_string(), external });
        }
    }
    map
}

// ───────────────────── Ánh xạ & cảnh báo họ font ─────────────────────

const KNOWN_OFL_FONTS: &[&str] = &[
    "be vietnam pro",
    "inter",
    "roboto",
    "open sans",
    "montserrat",
    "lato",
    "source sans 3",
    "source sans pro",
    "nunito",
    "plus jakarta sans",
    "work sans",
    "poppins",
    "quicksand",
    "merriweather",
    "playfair display",
    "lora",
    "noto sans",
    "noto serif",
    "barlow",
    "barlow condensed",
    "oswald",
    "jetbrains mono",
    "fira code",
    "source code pro",
];

fn clean_font_name(raw: &str) -> String {
    raw.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Trả `(css_stack, nhom_ho_font, canh_bao_tuy_chon)`.
fn map_font_family(raw: &str) -> (String, &'static str, Option<String>) {
    let name = clean_font_name(raw);
    let lo = name.to_ascii_lowercase();
    let q = name.replace('"', "");

    if KNOWN_OFL_FONTS.contains(&lo.as_str()) {
        let group = if lo.contains("serif") || lo == "lora" || lo == "merriweather" || lo == "playfair display" {
            "serif"
        } else if lo.contains("mono") || lo == "fira code" || lo == "source code pro" {
            "mono"
        } else {
            "sans-ofl"
        };
        let fb = match group {
            "serif" => "Georgia, serif",
            "mono" => "Consolas, monospace",
            _ => "system-ui, sans-serif",
        };
        return (format!("\"{q}\", \"Be Vietnam Pro\", {fb}"), group, None);
    }

    // Font bảng mã cũ Việt Nam (VNI / TCVN3) — cảnh báo rõ!
    if lo.starts_with("vni-") || lo.starts_with(".vn") || lo.starts_with("vni ") {
        return (
            "\"Be Vietnam Pro\", \"Noto Serif\", system-ui, sans-serif".into(),
            "legacy-vn",
            Some(format!("Font bảng mã cũ \"{name}\" (VNI/TCVN3) có thể lệch dấu khi hiển thị — nên chuyển mã Unicode sang Be Vietnam Pro.")),
        );
    }

    if ["times", "georgia", "cambria", "palatino", "garamond", "book antiqua", "baskerville", "minion", "bodoni", "serif"]
        .iter()
        .any(|k| lo.contains(k))
    {
        return (
            format!("\"{q}\", \"Noto Serif\", \"Lora\", Georgia, \"Times New Roman\", serif"),
            "serif",
            Some(format!("Font \"{name}\" chưa nhúng sẵn — tạm ánh xạ cùng họ serif (\"Noto Serif\" / Georgia).")),
        );
    }

    if ["consolas", "courier", "monaco", "menlo", "cascadia", "inconsolata", "mono"]
        .iter()
        .any(|k| lo.contains(k))
    {
        return (
            format!("\"{q}\", \"JetBrains Mono\", \"Cascadia Code\", Consolas, monospace"),
            "mono",
            Some(format!("Font \"{name}\" chưa nhúng sẵn — tạm ánh xạ cùng họ monospace (\"JetBrains Mono\" / Consolas).")),
        );
    }

    if ["impact", "bebas", "anton", "condensed", "black", "display", "heavy"]
        .iter()
        .any(|k| lo.contains(k))
    {
        return (
            format!("\"{q}\", \"Barlow Condensed\", \"Oswald\", \"Be Vietnam Pro\", Impact, sans-serif"),
            "display",
            Some(format!("Font tiêu đề \"{name}\" chưa nhúng sẵn — tạm ánh xạ cùng họ display (\"Barlow Condensed\" / \"Oswald\").")),
        );
    }

    if ["futura", "avenir", "century gothic", "gilroy", "utm avo", "svn-gilroy", "circular", "gotham", "proxima", "dm sans"]
        .iter()
        .any(|k| lo.contains(k))
    {
        return (
            format!("\"{q}\", \"Montserrat\", \"Plus Jakarta Sans\", \"Be Vietnam Pro\", system-ui, sans-serif"),
            "sans-geometric",
            Some(format!("Font \"{name}\" chưa nhúng sẵn — tạm ánh xạ cùng họ sans geometric (\"Montserrat\" / \"Be Vietnam Pro\").")),
        );
    }

    if ["calibri", "segoe", "aptos", "candara", "corbel", "trebuchet", "tahoma", "verdana", "arial", "helvetica", "sf pro", "san francisco", "liberation", "dejavu", "utm ", "svn-"]
        .iter()
        .any(|k| lo.contains(k))
    {
        let warn = if lo.starts_with("utm ") || lo.starts_with("svn-") || lo == "aptos" || lo == "calibri" {
            Some(format!("Font \"{name}\" có thể thiếu trên máy khác — đã thêm fallback cùng họ sans-serif (\"Be Vietnam Pro\" / \"Segoe UI\")."))
        } else {
            None
        };
        return (format!("\"{q}\", \"Be Vietnam Pro\", \"Inter\", \"Segoe UI\", Arial, system-ui, sans-serif"), "sans-humanist", warn);
    }

    (
        format!("\"{q}\", \"Be Vietnam Pro\", system-ui, sans-serif"),
        "custom",
        Some(format!("Font lạ \"{name}\" chưa có sẵn trong ứng dụng — tạm dùng fallback \"Be Vietnam Pro\" (có thể nhờ Trợ lý AI đổi đồng bộ).")),
    )
}

#[derive(Default)]
struct FontTracker {
    used: BTreeSet<String>,
    mapped: BTreeMap<String, (&'static str, String)>,
    warnings: BTreeSet<String>,
}

impl FontTracker {
    fn record(&mut self, raw: &str) -> String {
        let name = clean_font_name(raw);
        if name.is_empty() || name.starts_with('+') {
            return "\"Be Vietnam Pro\", system-ui, sans-serif".into();
        }
        let (stack, group, warn) = map_font_family(&name);
        self.used.insert(name.clone());
        self.mapped.entry(name).or_insert((group, stack.clone()));
        if let Some(w) = warn {
            self.warnings.insert(w);
        }
        stack
    }

    fn to_json(&self) -> Value {
        let used: Vec<&str> = self.used.iter().map(String::as_str).collect();
        let mapped: Vec<Value> = self
            .mapped
            .iter()
            .map(|(from, (group, to))| json!({ "from": from, "group": group, "to": to }))
            .collect();
        let warnings: Vec<&str> = self.warnings.iter().map(String::as_str).collect();
        json!({ "used": used, "mapped": mapped, "warnings": warnings })
    }
}

// ───────────────────── Theme & màu sắc (alpha + tint/shade + lumMod) ─────────────────────

#[derive(Debug, Clone)]
struct Theme {
    colors: HashMap<String, String>,
    major_font: String,
    minor_font: String,
}

impl Default for Theme {
    fn default() -> Self {
        let mut colors = HashMap::new();
        for (k, v) in [
            ("dk1", "#1a1c1f"), ("tx1", "#1a1c1f"),
            ("lt1", "#ffffff"), ("bg1", "#ffffff"),
            ("dk2", "#1f2937"), ("tx2", "#374151"),
            ("lt2", "#f3f4f6"), ("bg2", "#f8fafc"),
            ("accent1", "#2563eb"), ("accent2", "#d946ef"),
            ("accent3", "#0f766e"), ("accent4", "#ea580c"),
            ("accent5", "#7c3aed"), ("accent6", "#059669"),
        ] {
            colors.insert(k.to_string(), v.to_string());
        }
        Self { colors, major_font: "Be Vietnam Pro".into(), minor_font: "Be Vietnam Pro".into() }
    }
}

fn parse_theme(xml: &str) -> Theme {
    let mut th = Theme::default();
    let Some(root) = parse_xml(xml) else { return th };
    if let Some(cs) = root.find_desc("clrScheme") {
        for c in &cs.children {
            let hex = c
                .find_desc("srgbClr")
                .and_then(|n| n.attr("val"))
                .map(|v| format!("#{}", v.to_ascii_lowercase()))
                .or_else(|| c.find_desc("sysClr").and_then(|n| n.attr("lastClr")).map(|v| format!("#{}", v.to_ascii_lowercase())));
            if let Some(h) = hex {
                th.colors.insert(c.name.clone(), h.clone());
                match c.name.as_str() {
                    "dk1" => { th.colors.insert("tx1".into(), h); }
                    "lt1" => { th.colors.insert("bg1".into(), h); }
                    "dk2" => { th.colors.insert("tx2".into(), h); }
                    "lt2" => { th.colors.insert("bg2".into(), h); }
                    _ => {}
                }
            }
        }
    }
    if let Some(fs) = root.find_desc("fontScheme") {
        if let Some(f) = fs.child("majorFont").and_then(|m| m.child("latin")).and_then(|l| l.attr("typeface")).filter(|s| !s.is_empty() && !s.starts_with('+')) {
            th.major_font = f.to_string();
        }
        if let Some(f) = fs.child("minorFont").and_then(|m| m.child("latin")).and_then(|l| l.attr("typeface")).filter(|s| !s.is_empty() && !s.starts_with('+')) {
            th.minor_font = f.to_string();
        }
    }
    th
}

fn hex_to_rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()? as f64;
    let g = u8::from_str_radix(&h[2..4], 16).ok()? as f64;
    let b = u8::from_str_radix(&h[4..6], 16).ok()? as f64;
    Some((r, g, b))
}

fn apply_color_mods(color_node: &XmlNode, mut r: f64, mut g: f64, mut b: f64) -> String {
    let mut alpha = 1.0_f64;
    for m in &color_node.children {
        let Some(v) = m.attr("val").and_then(|s| s.parse::<f64>().ok()) else { continue };
        let f = v / 100_000.0;
        match m.name.as_str() {
            "alpha" => alpha = f.clamp(0.0, 1.0),
            "tint" => {
                r = r * f + 255.0 * (1.0 - f);
                g = g * f + 255.0 * (1.0 - f);
                b = b * f + 255.0 * (1.0 - f);
            }
            "shade" => {
                r *= f;
                g *= f;
                b *= f;
            }
            "lumMod" => {
                r = (r * f).clamp(0.0, 255.0);
                g = (g * f).clamp(0.0, 255.0);
                b = (b * f).clamp(0.0, 255.0);
            }
            "lumOff" => {
                let d = 255.0 * f;
                r = (r + d).clamp(0.0, 255.0);
                g = (g + d).clamp(0.0, 255.0);
                b = (b + d).clamp(0.0, 255.0);
            }
            _ => {}
        }
    }
    let (ri, gi, bi) = (r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, b.round().clamp(0.0, 255.0) as u8);
    if alpha < 0.999 {
        format!("rgba({ri},{gi},{bi},{alpha:.3})")
    } else {
        format!("#{ri:02x}{gi:02x}{bi:02x}")
    }
}

fn parse_color_node(c: &XmlNode, theme: &Theme) -> Option<String> {
    if let Some(s) = c.find_desc("srgbClr") {
        let hex = s.attr("val")?;
        let (r, g, b) = hex_to_rgb(hex)?;
        return Some(apply_color_mods(s, r, g, b));
    }
    if let Some(sc) = c.find_desc("schemeClr") {
        let key = sc.attr("val")?;
        let hex = theme.colors.get(key)?;
        let (r, g, b) = hex_to_rgb(hex)?;
        return Some(apply_color_mods(sc, r, g, b));
    }
    None
}

fn parse_gradient(grad: &XmlNode, theme: &Theme) -> Option<String> {
    let gs_lst = grad.child("gsLst")?;
    let mut stops = Vec::new();
    for gs in gs_lst.children_named("gs") {
        let pos = gs.attr("pos").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / 1000.0;
        if let Some(col) = parse_color_node(gs, theme) {
            stops.push(format!("{col} {pos:.1}%"));
        }
    }
    if stops.len() < 2 {
        return None;
    }
    let ang_deg = grad
        .child("lin")
        .and_then(|l| l.attr("ang"))
        .and_then(|s| s.parse::<f64>().ok())
        .map(|a| (a / 60_000.0 + 90.0) % 360.0)
        .unwrap_or(180.0);
    Some(format!("linear-gradient({ang_deg:.0}deg, {})", stops.join(", ")))
}

// ───────────────────── Transform & Group coordinate space ─────────────────────

#[derive(Debug, Clone, Copy)]
struct BoxRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    rot: f64,
    flip_h: bool,
    flip_v: bool,
}

#[derive(Debug, Clone, Copy)]
struct GroupXform {
    /// Gốc trên canvas đích (px) và kích thước đích
    dst_x: f64,
    dst_y: f64,
    dst_w: f64,
    dst_h: f64,
    /// Hệ toạ độ con trong group (EMU)
    ch_x: f64,
    ch_y: f64,
    ch_w: f64,
    ch_h: f64,
}

struct Ctx<'a> {
    cx: f64,
    cy: f64,
    stage_w: f64,
    stage_h: f64,
    theme: &'a Theme,
    rels: &'a HashMap<String, RelEntry>,
    slide_xml_path: &'a str,
    media_map: &'a HashMap<String, String>,
    fonts: &'a mut FontTracker,
    warnings: &'a mut BTreeSet<String>,
    marker_seq: usize,
}

impl<'a> Ctx<'a> {
    fn map_rect(&self, raw_x: f64, raw_y: f64, raw_w: f64, raw_h: f64, grp: Option<GroupXform>) -> (f64, f64, f64, f64) {
        if let Some(g) = grp {
            let sx = if g.ch_w.abs() > 0.01 { g.dst_w / g.ch_w } else { 1.0 };
            let sy = if g.ch_h.abs() > 0.01 { g.dst_h / g.ch_h } else { 1.0 };
            (
                g.dst_x + (raw_x - g.ch_x) * sx,
                g.dst_y + (raw_y - g.ch_y) * sy,
                raw_w * sx,
                raw_h * sy,
            )
        } else {
            (
                (raw_x / self.cx) * self.stage_w,
                (raw_y / self.cy) * self.stage_h,
                (raw_w / self.cx) * self.stage_w,
                (raw_h / self.cy) * self.stage_h,
            )
        }
    }
    fn pt_to_px(&self, pt: f64) -> f64 {
        (pt * 12_700.0 / self.cx) * self.stage_w
    }
    fn emu_to_px(&self, emu: f64) -> f64 {
        (emu / self.cx) * self.stage_w
    }
    fn xfrm(&self, sp_pr: &XmlNode, grp: Option<GroupXform>) -> Option<BoxRect> {
        let x = sp_pr.child("xfrm")?;
        let off = x.child("off")?;
        let ext = x.child("ext")?;
        let (px, py, w, h) = self.map_rect(
            off.attr("x")?.parse().ok()?,
            off.attr("y")?.parse().ok()?,
            ext.attr("cx")?.parse().ok()?,
            ext.attr("cy")?.parse().ok()?,
            grp,
        );
        let rot = x.attr("rot").and_then(|v| v.parse::<f64>().ok()).map(|r| r / 60_000.0).unwrap_or(0.0);
        let flip_h = x.attr("flipH").is_some_and(|v| v == "1" || v == "true");
        let flip_v = x.attr("flipV").is_some_and(|v| v == "1" || v == "true");
        Some(BoxRect { x: px, y: py, w, h, rot, flip_h, flip_v })
    }
    fn transform_css(r: BoxRect) -> String {
        let mut parts = Vec::new();
        if r.rot.abs() > 0.05 {
            parts.push(format!("rotate({:.2}deg)", r.rot));
        }
        if r.flip_h {
            parts.push("scaleX(-1)".into());
        }
        if r.flip_v {
            parts.push("scaleY(-1)".into());
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("transform:{};transform-origin:center center;", parts.join(" "))
        }
    }
}

#[derive(Debug, Clone)]
struct StrokeSpec {
    color: String,
    width_px: f64,
    dash: &'static str,
    head_arrow: bool,
    tail_arrow: bool,
}

fn parse_stroke(ln: &XmlNode, ctx: &Ctx) -> Option<StrokeSpec> {
    if ln.child("noFill").is_some() {
        return None;
    }
    let col = ln.child("solidFill").and_then(|sf| parse_color_node(sf, ctx.theme))?;
    let w_px = ln
        .attr("w")
        .and_then(|v| v.parse::<f64>().ok())
        .map(|w| ctx.emu_to_px(w).max(1.0))
        .unwrap_or(1.5);
    let dash = match ln.child("prstDash").and_then(|d| d.attr("val")) {
        Some("dash" | "sysDash" | "lgDash") => "8,6",
        Some("dot" | "sysDot") => "2,5",
        Some("dashDot" | "lgDashDot") => "8,4,2,4",
        _ => "",
    };
    let head_arrow = ln.child("headEnd").and_then(|e| e.attr("type")).is_some_and(|t| t != "none");
    let tail_arrow = ln.child("tailEnd").and_then(|e| e.attr("type")).is_some_and(|t| t != "none");
    Some(StrokeSpec { color: col, width_px: w_px, dash, head_arrow, tail_arrow })
}

fn style_ref_color(shape: &XmlNode, ref_name: &str, theme: &Theme) -> Option<String> {
    let r = shape.child("style")?.child(ref_name)?;
    if r.attr("idx") == Some("0") {
        return None;
    }
    parse_color_node(r, theme)
}

fn render_tx_body(tx: &XmlNode, ctx: &mut Ctx, default_px: f64, is_title: bool, fallback_color: Option<&str>) -> (String, String) {
    let mut html = String::new();
    let mut plain_first = String::new();
    let mut in_ul = false;
    for p in tx.children_named("p") {
        let p_pr = p.child("pPr");
        let algn = p_pr.and_then(|x| x.attr("algn")).unwrap_or("");
        let css_align = match algn {
            "ctr" => "center",
            "r" => "right",
            "just" => "justify",
            _ => "left",
        };
        let has_bullet = p_pr.is_some_and(|x| x.child("buChar").is_some() || x.child("buAutoNum").is_some());
        let no_bullet = p_pr.is_some_and(|x| x.child("buNone").is_some());
        let lvl = p_pr.and_then(|x| x.attr("lvl")).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let is_li = !is_title && has_bullet && !no_bullet;

        let mut runs_html = String::new();
        let mut p_plain = String::new();
        for ch in &p.children {
            match ch.name.as_str() {
                "r" => {
                    let r_pr = ch.child("rPr");
                    let mut txt = String::new();
                    if let Some(t) = ch.child("t") {
                        t.collect_text(&mut txt);
                    }
                    if txt.is_empty() {
                        continue;
                    }
                    p_plain.push_str(&txt);
                    let mut st = String::new();
                    let sz_px = r_pr
                        .and_then(|x| x.attr("sz"))
                        .and_then(|v| v.parse::<f64>().ok())
                        .map(|sz| ctx.pt_to_px(sz / 100.0).clamp(11.0, 160.0))
                        .unwrap_or(default_px);
                    st.push_str(&format!("font-size:{sz_px:.1}px;"));
                    if let Some(b) = r_pr.and_then(|x| x.attr("b")) {
                        if b == "1" || b == "true" {
                            st.push_str("font-weight:700;");
                        }
                    } else if is_title {
                        st.push_str("font-weight:700;");
                    }
                    if r_pr.and_then(|x| x.attr("i")).is_some_and(|i| i == "1" || i == "true") {
                        st.push_str("font-style:italic;");
                    }
                    if r_pr.and_then(|x| x.attr("u")).is_some_and(|u| u != "none") {
                        st.push_str("text-decoration:underline;");
                    }
                    if let Some(lat) = r_pr.and_then(|x| x.child("latin")).and_then(|l| l.attr("typeface")) {
                        let stack = ctx.fonts.record(lat);
                        st.push_str(&format!("font-family:{};", stack.replace('"', "'")));
                    }
                    let col = r_pr
                        .and_then(|x| x.child("solidFill"))
                        .and_then(|sf| parse_color_node(sf, ctx.theme))
                        .or_else(|| fallback_color.map(str::to_string));
                    if let Some(c) = col {
                        st.push_str(&format!("color:{c};"));
                    }
                    runs_html.push_str(&format!("<span style=\"{st}\">{}</span>", escape_html(&txt)));
                }
                "br" => {
                    runs_html.push_str("<br>");
                    p_plain.push(' ');
                }
                "fld" => {
                    let mut txt = String::new();
                    if let Some(t) = ch.child("t") {
                        t.collect_text(&mut txt);
                    }
                    if !txt.is_empty() {
                        p_plain.push_str(&txt);
                        runs_html.push_str(&format!("<span>{}</span>", escape_html(&txt)));
                    }
                }
                _ => {}
            }
        }
        let p_trim = p_plain.trim();
        if plain_first.is_empty() && !p_trim.is_empty() {
            plain_first = p_trim.to_string();
        }
        if runs_html.trim().is_empty() {
            continue;
        }
        let pad_left = if lvl > 0 { format!("margin-left:{}px;", lvl * 28) } else { String::new() };
        if is_li {
            if !in_ul {
                html.push_str("<ul class=\"pptx-ul\">");
                in_ul = true;
            }
            html.push_str(&format!("<li style=\"text-align:{css_align};{pad_left}\">{runs_html}</li>"));
        } else {
            if in_ul {
                html.push_str("</ul>");
                in_ul = false;
            }
            let tag = if is_title { "h1" } else { "p" };
            html.push_str(&format!("<{tag} style=\"text-align:{css_align};{pad_left}\">{runs_html}</{tag}>"));
        }
    }
    if in_ul {
        html.push_str("</ul>");
    }
    (html, plain_first)
}

fn render_svg_shape(prst: &str, w: f64, h: f64, fill: Option<&str>, stroke: Option<&StrokeSpec>) -> Option<String> {
    let f = fill.unwrap_or("none");
    let (sc, sw, dash) = match stroke {
        Some(s) => (s.color.as_str(), s.width_px, s.dash),
        None => ("none", 0.0, ""),
    };
    let da = if dash.is_empty() { String::new() } else { format!(" stroke-dasharray=\"{dash}\"") };
    let pad = (sw / 2.0).max(0.5);
    let (iw, ih) = ((w - pad * 2.0).max(1.0), (h - pad * 2.0).max(1.0));
    let shape = match prst {
        "triangle" => format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", w / 2.0, pad, w - pad, h - pad, pad, h - pad),
        "rtTriangle" => format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad, pad, w - pad, h - pad, pad, h - pad),
        "diamond" => format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", w / 2.0, pad, w - pad, h / 2.0, w / 2.0, h - pad, pad, h / 2.0),
        "parallelogram" => {
            let d = iw * 0.18;
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad + d, pad, w - pad, pad, w - pad - d, h - pad, pad, h - pad)
        }
        "trapezoid" => {
            let d = iw * 0.16;
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad + d, pad, w - pad - d, pad, w - pad, h - pad, pad, h - pad)
        }
        "hexagon" => {
            let d = iw * 0.22;
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad + d, pad, w - pad - d, pad, w - pad, h / 2.0, w - pad - d, h - pad, pad + d, h - pad, pad, h / 2.0)
        }
        "rightArrow" => {
            let ah = (iw * 0.35).min(ih * 0.65);
            let y1 = pad + ih * 0.26;
            let y2 = h - pad - ih * 0.26;
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad, y1, w - pad - ah, y1, w - pad - ah, pad, w - pad, h / 2.0, w - pad - ah, h - pad, w - pad - ah, y2, pad, y2)
        }
        "leftArrow" => {
            let ah = (iw * 0.35).min(ih * 0.65);
            let y1 = pad + ih * 0.26;
            let y2 = h - pad - ih * 0.26;
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad, h / 2.0, pad + ah, pad, pad + ah, y1, w - pad, y1, w - pad, y2, pad + ah, y2, pad + ah, h - pad)
        }
        "chevron" => {
            let d = (iw * 0.25).min(ih * 0.5);
            format!("<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\"", pad, pad, w - pad - d, pad, w - pad, h / 2.0, w - pad - d, h - pad, pad, h - pad, pad + d, h / 2.0)
        }
        _ => return None,
    };
    Some(format!(
        "<svg class=\"pptx-svg\" viewBox=\"0 0 {w:.1} {h:.1}\" preserveAspectRatio=\"none\" style=\"position:absolute;inset:0;width:100%;height:100%;pointer-events:none;\">{shape} fill=\"{f}\" stroke=\"{sc}\" stroke-width=\"{sw:.1}\"{da}/></svg>"
    ))
}

fn render_connector(cxn: &XmlNode, ctx: &mut Ctx, grp: Option<GroupXform>) -> Option<String> {
    let sp_pr = cxn.child("spPr")?;
    let r = ctx.xfrm(sp_pr, grp)?;
    let stroke = sp_pr
        .child("ln")
        .and_then(|ln| parse_stroke(ln, ctx))
        .or_else(|| {
            style_ref_color(cxn, "lnRef", ctx.theme).map(|color| StrokeSpec {
                color,
                width_px: 2.0,
                dash: "",
                head_arrow: false,
                tail_arrow: false,
            })
        })?;
    let prst = sp_pr.child("prstGeom").and_then(|g| g.attr("prst")).unwrap_or("straightConnector1");
    let pad = (stroke.width_px * 3.0).max(8.0);
    let w = r.w.max(0.0);
    let h = r.h.max(0.0);
    let vb_w = w + pad * 2.0;
    let vb_h = h + pad * 2.0;
    let (x1, y1, x2, y2) = (pad, pad, pad + w, pad + h);

    ctx.marker_seq += 1;
    let mid = format!("pptx-arr-{}", ctx.marker_seq);
    let mut defs = String::new();
    let mut markers = String::new();
    if stroke.head_arrow || stroke.tail_arrow {
        defs.push_str(&format!(
            "<defs><marker id=\"{mid}\" viewBox=\"0 0 10 10\" refX=\"8\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"{}\"/></marker></defs>",
            stroke.color
        ));
        if stroke.head_arrow {
            markers.push_str(&format!(" marker-start=\"url(#{mid})\""));
        }
        if stroke.tail_arrow {
            markers.push_str(&format!(" marker-end=\"url(#{mid})\""));
        }
    }
    let da = if stroke.dash.is_empty() { String::new() } else { format!(" stroke-dasharray=\"{}\"", stroke.dash) };
    let prim = if prst.contains("bent") {
        let mx = (x1 + x2) / 2.0;
        format!("<polyline points=\"{x1:.1},{y1:.1} {mx:.1},{y1:.1} {mx:.1},{y2:.1} {x2:.1},{y2:.1}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{:.1}\"{da}{markers}/>", stroke.color, stroke.width_px)
    } else {
        format!("<line x1=\"{x1:.1}\" y1=\"{y1:.1}\" x2=\"{x2:.1}\" y2=\"{y2:.1}\" stroke=\"{}\" stroke-width=\"{:.1}\" stroke-linecap=\"round\"{da}{markers}/>", stroke.color, stroke.width_px)
    };
    let tf = Ctx::transform_css(r);
    Some(format!(
        "<svg class=\"pptx-line\" viewBox=\"0 0 {vb_w:.1} {vb_h:.1}\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{vb_w:.1}px;height:{vb_h:.1}px;overflow:visible;pointer-events:none;{tf}\">{defs}{prim}</svg>",
        r.x - pad,
        r.y - pad
    ))
}

fn render_table(tbl: &XmlNode, rect: BoxRect, ctx: &mut Ctx) -> String {
    let mut rows_html = String::new();
    for (ri, tr) in tbl.children_named("tr").enumerate() {
        rows_html.push_str("<tr>");
        for tc in tr.children_named("tc") {
            let tag = if ri == 0 { "th" } else { "td" };
            let bg = tc
                .child("tcPr")
                .and_then(|pr| pr.child("solidFill"))
                .and_then(|sf| parse_color_node(sf, ctx.theme))
                .map(|c| format!("background:{c};"))
                .unwrap_or_default();
            let (body, _) = tc.child("txBody").map(|tx| render_tx_body(tx, ctx, 20.0, false, None)).unwrap_or_default();
            rows_html.push_str(&format!("<{tag} style=\"{bg}\">{body}</{tag}>"));
        }
        rows_html.push_str("</tr>");
    }
    format!(
        "<div class=\"pptx-tbl\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px;\"><table>{rows_html}</table></div>",
        rect.x, rect.y, rect.w.max(20.0), rect.h.max(20.0)
    )
}

fn find_embedded_media_rid(pic: &XmlNode) -> (Option<String>, bool) {
    // Kiểm tra `<p:nvPicPr><p:nvPr>` tìm `<a:videoFile>` / `<a:audioFile>` / `<p14:media>`
    if let Some(nv) = pic.child("nvPicPr").and_then(|x| x.child("nvPr")) {
        if let Some(vf) = nv.find_desc("videoFile") {
            let rid = vf.attr_local("link").or_else(|| vf.attr_local("embed")).map(str::to_string);
            return (rid, true);
        }
        if let Some(af) = nv.find_desc("audioFile") {
            let rid = af.attr_local("link").or_else(|| af.attr_local("embed")).map(str::to_string);
            return (rid, false);
        }
        if let Some(m) = nv.find_desc("media") {
            let rid = m.attr_local("embed").or_else(|| m.attr_local("link")).map(str::to_string);
            return (rid, true);
        }
    }
    (None, false)
}

fn render_shape_tree(
    node: &XmlNode,
    ctx: &mut Ctx,
    grp: Option<GroupXform>,
    elements: &mut Vec<String>,
    title_cand: &mut Option<String>,
    fallback_y: &mut f64,
) {
    for ch in &node.children {
        match ch.name.as_str() {
            "grpSp" => {
                let next_grp = ch.child("grpSpPr").and_then(|p| p.child("xfrm")).and_then(|x| {
                    let off = x.child("off")?;
                    let ext = x.child("ext")?;
                    let (dst_x, dst_y, dst_w, dst_h) = ctx.map_rect(
                        off.attr("x")?.parse().ok()?,
                        off.attr("y")?.parse().ok()?,
                        ext.attr("cx")?.parse().ok()?,
                        ext.attr("cy")?.parse().ok()?,
                        grp,
                    );
                    let ch_off = x.child("chOff");
                    let ch_ext = x.child("chExt");
                    let (ch_x, ch_y, ch_w, ch_h) = match (ch_off, ch_ext) {
                        (Some(o), Some(e)) => (
                            o.attr("x").and_then(|v| v.parse().ok()).unwrap_or(0.0),
                            o.attr("y").and_then(|v| v.parse().ok()).unwrap_or(0.0),
                            e.attr("cx").and_then(|v| v.parse().ok()).unwrap_or(dst_w),
                            e.attr("cy").and_then(|v| v.parse().ok()).unwrap_or(dst_h),
                        ),
                        _ => (0.0, 0.0, dst_w, dst_h),
                    };
                    Some(GroupXform { dst_x, dst_y, dst_w, dst_h, ch_x, ch_y, ch_w, ch_h })
                }).or(grp);
                render_shape_tree(ch, ctx, next_grp, elements, title_cand, fallback_y);
            }
            "cxnSp" => {
                if let Some(svg) = render_connector(ch, ctx, grp) {
                    elements.push(svg);
                }
            }
            "sp" => {
                let ph_type = ch
                    .child("nvSpPr")
                    .and_then(|n| n.child("nvPr"))
                    .and_then(|n| n.child("ph"))
                    .and_then(|p| p.attr("type"))
                    .unwrap_or("");
                let is_title = matches!(ph_type, "title" | "ctrTitle");
                let is_footer_num = matches!(ph_type, "sldNum" | "dt" | "ftr");
                let sp_pr = ch.child("spPr");

                // Nền khối (ưu tiên spPr: solid/grad/noFill, sau đó fallback style.fillRef)
                let no_fill = sp_pr.is_some_and(|pr| pr.child("noFill").is_some());
                let solid_fill = sp_pr.and_then(|pr| pr.child("solidFill")).and_then(|sf| parse_color_node(sf, ctx.theme));
                let grad_fill = sp_pr.and_then(|pr| pr.child("gradFill")).and_then(|gf| parse_gradient(gf, ctx.theme));
                let fill_val = if no_fill {
                    None
                } else {
                    grad_fill.clone().or(solid_fill.clone()).or_else(|| style_ref_color(ch, "fillRef", ctx.theme))
                };

                // Viền khối (spPr.ln hoặc style.lnRef)
                let no_ln = sp_pr.and_then(|pr| pr.child("ln")).is_some_and(|l| l.child("noFill").is_some());
                let stroke = if no_ln {
                    None
                } else {
                    sp_pr
                        .and_then(|pr| pr.child("ln"))
                        .and_then(|ln| parse_stroke(ln, ctx))
                        .or_else(|| style_ref_color(ch, "lnRef", ctx.theme).map(|color| StrokeSpec { color, width_px: 1.5, dash: "", head_arrow: false, tail_arrow: false }))
                };

                let prst = sp_pr.and_then(|pr| pr.child("prstGeom")).and_then(|g| g.attr("prst")).unwrap_or("rect");
                let rect = sp_pr.and_then(|pr| ctx.xfrm(pr, grp)).unwrap_or_else(|| {
                    let y = *fallback_y;
                    let h = if is_title { 120.0 } else { 180.0 };
                    *fallback_y += h + 24.0;
                    BoxRect { x: 110.0, y, w: ctx.stage_w - 220.0, h, rot: 0.0, flip_h: false, flip_v: false }
                });

                let style_font_col = style_ref_color(ch, "fontRef", ctx.theme);
                let (text_html, plain_first) = ch
                    .child("txBody")
                    .map(|tx| render_tx_body(tx, ctx, if is_title { 52.0 } else if is_footer_num { 18.0 } else { 28.0 }, is_title, style_font_col.as_deref()))
                    .unwrap_or_default();
                if is_title && !plain_first.is_empty() && title_cand.is_none() {
                    *title_cand = Some(plain_first.clone());
                } else if title_cand.is_none() && !is_footer_num && !plain_first.is_empty() {
                    *title_cand = Some(plain_first.clone());
                }
                if text_html.is_empty() && fill_val.is_none() && stroke.is_none() {
                    continue;
                }

                // `prst="line"` trong `<p:sp>` vẽ như đường thẳng
                if prst == "line" {
                    let sc = stroke.as_ref().map(|s| s.color.as_str()).unwrap_or("#64748b");
                    let sw = stroke.as_ref().map(|s| s.width_px).unwrap_or(2.0);
                    let tf = Ctx::transform_css(rect);
                    let h_svg = rect.h.max(sw * 2.0);
                    elements.push(format!(
                        "<svg class=\"pptx-line\" viewBox=\"0 0 {:.1} {h_svg:.1}\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{h_svg:.1}px;overflow:visible;{tf}\"><line x1=\"0\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{sc}\" stroke-width=\"{sw:.1}\"/></svg>",
                        rect.w.max(2.0), rect.x, rect.y, rect.w.max(2.0), h_svg / 2.0, rect.w.max(2.0), h_svg / 2.0
                    ));
                    continue;
                }

                let body_pr = ch.child("txBody").and_then(|t| t.child("bodyPr"));
                let v_align = match body_pr.and_then(|b| b.attr("anchor")) {
                    Some("ctr") => "justify-content:center;",
                    Some("b") => "justify-content:flex-end;",
                    _ => "justify-content:flex-start;",
                };
                let tf = Ctx::transform_css(rect);
                let svg_bg = render_svg_shape(prst, rect.w.max(10.0), rect.h.max(10.0), solid_fill.as_deref().or(fill_val.as_deref()).filter(|v| !v.starts_with("linear-gradient")), stroke.as_ref());

                let (bg_css, border_css, radius_css) = if svg_bg.is_some() {
                    (String::new(), String::new(), String::new())
                } else {
                    let bg = fill_val.map(|v| format!("background:{v};")).unwrap_or_default();
                    let br = match stroke {
                        Some(s) => {
                            let bs = if s.dash == "2,5" { "dotted" } else if !s.dash.is_empty() { "dashed" } else { "solid" };
                            format!("border:{:.1}px {bs} {};", s.width_px, s.color)
                        }
                        None => String::new(),
                    };
                    let rad = if prst == "ellipse" || prst == "oval" {
                        "border-radius:50%;".into()
                    } else if prst.contains("roundRect") {
                        let min_dim = rect.w.min(rect.h).max(10.0);
                        let adj = sp_pr
                            .and_then(|pr| pr.child("prstGeom"))
                            .and_then(|g| g.child("avLst"))
                            .and_then(|a| a.child("gd"))
                            .and_then(|g| g.attr("fmla"))
                            .and_then(|f| f.strip_prefix("val "))
                            .and_then(|v| v.parse::<f64>().ok())
                            .map(|v| (v / 100_000.0).clamp(0.0, 0.5))
                            .unwrap_or(0.14);
                        format!("border-radius:{:.1}px;", min_dim * adj)
                    } else {
                        String::new()
                    };
                    (bg, br, rad)
                };

                let cls = if is_title { "pptx-box pptx-title" } else { "pptx-box" };
                elements.push(format!(
                    "<div class=\"{cls}\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px;{v_align}{bg_css}{border_css}{radius_css}{tf}\">{}{}</div>",
                    rect.x, rect.y, rect.w.max(4.0), rect.h.max(4.0),
                    svg_bg.unwrap_or_default(),
                    text_html
                ));
            }
            "pic" => {
                let Some(rect) = ch.child("spPr").and_then(|pr| ctx.xfrm(pr, grp)) else { continue };
                let tf = Ctx::transform_css(rect);
                let poster_file = ch
                    .child("blipFill")
                    .and_then(|b| b.child("blip"))
                    .and_then(|b| b.attr_local("embed"))
                    .and_then(|rid| ctx.rels.get(rid))
                    .map(|re| resolve_rel_path(ctx.slide_xml_path, &re.target))
                    .and_then(|res| ctx.media_map.get(&res));

                // Kiểm tra video / audio nhúng trong `<p:pic>`
                let (media_rid, is_video) = find_embedded_media_rid(ch);
                if let Some(mrid) = media_rid {
                    if let Some(re) = ctx.rels.get(&mrid) {
                        if re.external {
                            ctx.warnings.insert(format!("Slide có liên kết media ngoài ({}) — không nhúng trực tiếp để đảm bảo chạy offline.", re.target));
                        } else {
                            let resolved = resolve_rel_path(ctx.slide_xml_path, &re.target);
                            if let Some(media_file) = ctx.media_map.get(&resolved) {
                                let ext = Path::new(media_file).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                                if is_video {
                                    if matches!(ext.as_str(), "wmv" | "avi" | "mkv") {
                                        ctx.warnings.insert(format!("Video \"{media_file}\" định dạng .{ext} có thể không phát được trực tiếp — nên chuyển sang .mp4 (H.264)."));
                                    }
                                    let poster_attr = poster_file
                                        .map(|pf| format!(" poster=\"../assets/img/{}\"", escape_html(pf)))
                                        .unwrap_or_default();
                                    elements.push(format!(
                                        "<video class=\"pptx-video\" src=\"../assets/media/{}\"{poster_attr} controls playsinline preload=\"metadata\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px;object-fit:contain;background:#000;{tf}\"></video>",
                                        escape_html(media_file), rect.x, rect.y, rect.w.max(24.0), rect.h.max(24.0)
                                    ));
                                    continue;
                                } else {
                                    elements.push(format!(
                                        "<audio class=\"pptx-audio\" src=\"../assets/media/{}\" controls preload=\"metadata\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;{tf}\"></audio>",
                                        escape_html(media_file), rect.x, rect.y, rect.w.max(120.0)
                                    ));
                                    continue;
                                }
                            }
                        }
                    }
                }

                // Ảnh tĩnh bình thường (hoặc poster dự phòng khi video là link ngoài)
                if let Some(asset_file) = poster_file {
                    elements.push(format!(
                        "<img class=\"pptx-img\" src=\"../assets/img/{}\" alt=\"\" style=\"position:absolute;left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px;object-fit:contain;{tf}\">",
                        escape_html(asset_file), rect.x, rect.y, rect.w.max(8.0), rect.h.max(8.0)
                    ));
                }
            }
            "graphicFrame" => {
                if let (Some(tbl), Some(rect)) = (ch.find_desc("tbl"), ch.child("xfrm").and_then(|x| {
                    let off = x.child("off")?;
                    let ext = x.child("ext")?;
                    let (px, py, w, h) = ctx.map_rect(
                        off.attr("x")?.parse().ok()?,
                        off.attr("y")?.parse().ok()?,
                        ext.attr("cx")?.parse().ok()?,
                        ext.attr("cy")?.parse().ok()?,
                        grp,
                    );
                    Some(BoxRect { x: px, y: py, w, h, rot: 0.0, flip_h: false, flip_v: false })
                })) {
                    elements.push(render_table(tbl, rect, ctx));
                }
            }
            _ => {}
        }
    }
}

fn extract_notes_xml(xml: &str) -> String {
    let Some(root) = parse_xml(xml) else { return String::new() };
    let mut lines = Vec::new();
    let Some(sp_tree) = root.find_desc("spTree") else { return String::new() };
    for sp in sp_tree.children_named("sp") {
        let ph_type = sp
            .child("nvSpPr")
            .and_then(|n| n.child("nvPr"))
            .and_then(|n| n.child("ph"))
            .and_then(|p| p.attr("type"))
            .unwrap_or("");
        if ph_type == "sldNum" || ph_type == "hdr" || ph_type == "dt" || ph_type == "ftr" || ph_type == "sldImg" {
            continue;
        }
        if let Some(tx) = sp.child("txBody") {
            for p in tx.children_named("p") {
                let mut t = String::new();
                for r in p.children_named("r") {
                    if let Some(tn) = r.child("t") {
                        tn.collect_text(&mut t);
                    }
                }
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
        }
    }
    lines.join("\n")
}

fn base_deck_css(theme: &Theme, head_stack: &str, body_stack: &str, w: u32, h: u32) -> String {
    format!(
        r#"/* OpenDeck CSS chuẩn hoá từ PowerPoint / Google Slides */
:root {{
  --bg: {bg};
  --ink: {ink};
  --accent: {acc};
  --font-head: {head_stack};
  --font-body: {body_stack};
}}
* {{ box-sizing: border-box; margin: 0; padding: 0; }}
html, body {{ width: 100%; height: 100%; background: #000; overflow: hidden; font-family: var(--font-body); }}
#fit {{ position: relative; width: {w}px; height: {h}px; transform-origin: 0 0; }}
.stage {{ position: relative; width: {w}px; height: {h}px; overflow: hidden; background: var(--bg); color: var(--ink); }}
.pptx-box {{ display: flex; flex-direction: column; justify-content: flex-start; gap: 10px; line-height: 1.32; padding: 6px 10px; overflow-wrap: break-word; }}
.pptx-box > p, .pptx-box > ul, .pptx-box > h1 {{ position: relative; z-index: 1; }}
.pptx-title h1 {{ font-family: var(--font-head); line-height: 1.18; }}
.pptx-box p {{ margin: 0; }}
.pptx-ul {{ margin: 4px 0 0 28px; padding: 0; display: flex; flex-direction: column; gap: 8px; }}
.pptx-ul li {{ line-height: 1.32; }}
.pptx-tbl table {{ width: 100%; height: 100%; border-collapse: collapse; font-size: 20px; }}
.pptx-tbl th, .pptx-tbl td {{ border: 1px solid #cbd5e1; padding: 8px 12px; vertical-align: middle; }}
.pptx-tbl th {{ font-weight: 700; background: #f1f5f9; }}
.pptx-video {{ border-radius: 6px; }}
"#,
        bg = theme.colors.get("bg1").map(String::as_str).unwrap_or("#ffffff"),
        ink = theme.colors.get("tx1").map(String::as_str).unwrap_or("#1a1c1f"),
        acc = theme.colors.get("accent1").map(String::as_str).unwrap_or("#2563eb"),
    )
}

const BASE_DECK_JS: &str = r#"/* OpenDeck runtime tối giản cho bộ slide chuẩn hoá từ PPTX */
(function () {
  var fit = document.getElementById('fit');
  if (!fit) return;
  function scale() {
    var w = parseFloat(getComputedStyle(fit).width) || 1920;
    var h = parseFloat(getComputedStyle(fit).height) || 1080;
    var k = Math.min(window.innerWidth / w, window.innerHeight / h);
    fit.style.transform = 'scale(' + k + ')';
    fit.style.left = ((window.innerWidth - w * k) / 2) + 'px';
    fit.style.top = ((window.innerHeight - h * k) / 2) + 'px';
    fit.style.position = 'fixed';
  }
  window.addEventListener('resize', scale);
  scale();
})();
"#;

/// Nhập file `.pptx` thành gói slide HTML chuẩn OpenDeck tại thư mục `dest`.
pub fn import_pptx(pptx: &Path, dest: &Path) -> Result<(), DeckError> {
    let f = std::fs::File::open(pptx).map_err(|e| DeckError::Io(pptx.display().to_string(), e))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| DeckError::Bad(format!("File PowerPoint (.pptx) hỏng: {e}")))?;
    if z.len() > MAX_FILES {
        return Err(DeckError::Bad(format!("File .pptx có quá nhiều thành phần (>{MAX_FILES}).")));
    }

    let mut total = 0u64;
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| DeckError::Bad(format!("File .pptx lỗi: {e}")))?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().replace('\\', "/");
        if name.contains("..") {
            return Err(DeckError::Bad(format!("File .pptx chứa đường dẫn không an toàn: {name}")));
        }
        let mut buf = Vec::new();
        (&mut e).take(MAX_BYTES - total + 1).read_to_end(&mut buf).map_err(|x| DeckError::Io(name.clone(), x))?;
        total += buf.len() as u64;
        if total > MAX_BYTES {
            return Err(DeckError::Bad("File .pptx giải nén quá lớn (>2 GB).".into()));
        }
        files.insert(name, buf);
    }

    let read_str = |k: &str| files.get(k).and_then(|b| std::str::from_utf8(b).ok());

    let pres_xml = read_str("ppt/presentation.xml")
        .ok_or_else(|| DeckError::Bad("File .pptx thiếu ppt/presentation.xml (không đúng chuẩn Office Open XML).".into()))?;
    let pres_root = parse_xml(pres_xml).ok_or_else(|| DeckError::Bad("Không đọc được ppt/presentation.xml.".into()))?;
    let pres_rels = read_str("ppt/_rels/presentation.xml.rels").map(parse_rels).unwrap_or_default();

    let (cx, cy) = pres_root
        .child("sldSz")
        .and_then(|s| Some((s.attr("cx")?.parse::<f64>().ok()?, s.attr("cy")?.parse::<f64>().ok()?)))
        .filter(|(x, y)| *x > 0.0 && *y > 0.0)
        .unwrap_or((12_192_000.0, 6_858_000.0));
    let stage_w: u32 = 1920;
    let stage_h: u32 = ((stage_w as f64) * (cy / cx)).round().clamp(720.0, 2400.0) as u32;

    let mut slide_paths: Vec<String> = Vec::new();
    if let Some(lst) = pres_root.child("sldIdLst") {
        for sid in lst.children_named("sldId") {
            if let Some(rid) = sid.attr_local("id") {
                if let Some(entry) = pres_rels.get(rid).filter(|e| !e.external) {
                    slide_paths.push(resolve_rel_path("ppt/presentation.xml", &entry.target));
                }
            }
        }
    }
    if slide_paths.is_empty() {
        let mut fallback: Vec<String> = files
            .keys()
            .filter(|k| k.starts_with("ppt/slides/slide") && k.ends_with(".xml"))
            .cloned()
            .collect();
        fallback.sort();
        slide_paths = fallback;
    }
    if slide_paths.is_empty() {
        return Err(DeckError::Bad("File .pptx không có slide nào.".into()));
    }

    let theme = read_str("ppt/theme/theme1.xml").map(parse_theme).unwrap_or_default();
    let mut fonts = FontTracker::default();
    let head_stack = fonts.record(&theme.major_font);
    let body_stack = fonts.record(&theme.minor_font);
    let mut media_warnings: BTreeSet<String> = BTreeSet::new();

    let tmp = dest.with_extension("part");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("slides")).map_err(|e| DeckError::Io("slides".into(), e))?;
    std::fs::create_dir_all(tmp.join("assets/img")).map_err(|e| DeckError::Io("assets/img".into(), e))?;
    std::fs::create_dir_all(tmp.join("assets/media")).map_err(|e| DeckError::Io("assets/media".into(), e))?;

    // Sao chép ảnh vào `assets/img/` và video/audio vào `assets/media/`
    let mut media_map: HashMap<String, String> = HashMap::new();
    let mut used_names: HashMap<String, usize> = HashMap::new();
    for (idx, (k, bytes)) in files.iter().enumerate() {
        if !k.starts_with("ppt/media/") {
            continue;
        }
        let ext = Path::new(k).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
        let sub = if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg") {
            "assets/img"
        } else if matches!(ext.as_str(), "mp4" | "webm" | "mov" | "m4v" | "ogg" | "ogv" | "wmv" | "avi" | "mkv" | "mp3" | "wav" | "m4a" | "aac" | "flac" | "wma") {
            "assets/media"
        } else {
            continue;
        };
        let mut fname = safe_media_name(k, idx + 1);
        let cnt = used_names.entry(format!("{sub}/{fname}")).or_insert(0);
        if *cnt > 0 {
            let stem = Path::new(&fname).file_stem().and_then(|s| s.to_str()).unwrap_or("media").to_string();
            fname = format!("{stem}-{}.{ext}", *cnt + 1);
        }
        *cnt += 1;
        std::fs::write(tmp.join(sub).join(&fname), bytes).map_err(|e| DeckError::Io(fname.clone(), e))?;
        media_map.insert(k.clone(), fname);
    }

    std::fs::write(tmp.join("assets/deck.css"), base_deck_css(&theme, &head_stack, &body_stack, stage_w, stage_h)).map_err(|e| DeckError::Io("assets/deck.css".into(), e))?;
    std::fs::write(tmp.join("assets/deck.js"), BASE_DECK_JS).map_err(|e| DeckError::Io("assets/deck.js".into(), e))?;

    let mut deck_slides: Vec<Value> = Vec::new();
    for (i, spath) in slide_paths.iter().enumerate() {
        let num = i + 1;
        let Some(sxml) = read_str(spath) else { continue };
        let Some(sroot) = parse_xml(sxml) else { continue };
        let rels_path = spath
            .rsplit_once('/')
            .map(|(d, f)| format!("{d}/_rels/{f}.rels"))
            .unwrap_or_default();
        let rels = read_str(&rels_path).map(parse_rels).unwrap_or_default();

        // Nền slide (solid / gradient / ảnh)
        let mut stage_style = String::new();
        if let Some(bg_pr) = sroot.find_desc("bg").and_then(|b| b.child("bgPr")) {
            if let Some(gf) = bg_pr.child("gradFill").and_then(|g| parse_gradient(g, &theme)) {
                stage_style.push_str(&format!("background:{gf};"));
            } else if let Some(col) = bg_pr.child("solidFill").and_then(|sf| parse_color_node(sf, &theme)) {
                stage_style.push_str(&format!("background:{col};"));
            } else if let Some(rid) = bg_pr.child("blipFill").and_then(|bf| bf.child("blip")).and_then(|b| b.attr_local("embed")) {
                if let Some(entry) = rels.get(rid).filter(|e| !e.external) {
                    let res = resolve_rel_path(spath, &entry.target);
                    if let Some(fname) = media_map.get(&res) {
                        stage_style.push_str(&format!("background:url('../assets/img/{}') center/cover no-repeat;", escape_html(fname)));
                    }
                }
            }
        }

        let mut elements = Vec::new();
        let mut title_cand: Option<String> = None;
        let mut fallback_y = 90.0;
        {
            let mut ctx = Ctx {
                cx,
                cy,
                stage_w: stage_w as f64,
                stage_h: stage_h as f64,
                theme: &theme,
                rels: &rels,
                slide_xml_path: spath,
                media_map: &media_map,
                fonts: &mut fonts,
                warnings: &mut media_warnings,
                marker_seq: 0,
            };
            if let Some(tree) = sroot.find_desc("spTree") {
                render_shape_tree(tree, &mut ctx, None, &mut elements, &mut title_cand, &mut fallback_y);
            }
        }

        let notes = rels
            .values()
            .find(|re| !re.external && re.target.contains("notesSlide"))
            .map(|re| resolve_rel_path(spath, &re.target))
            .and_then(|np| read_str(&np))
            .map(extract_notes_xml)
            .unwrap_or_default();

        let title = title_cand
            .map(|t| t.chars().take(100).collect::<String>())
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| format!("Slide {num}"));
        let rel = format!("slides/{num:02}.html");
        let html = format!(
            "<!doctype html>\n<html lang=\"vi\">\n<head>\n<meta charset=\"utf-8\">\n<title>{t}</title>\n<link rel=\"stylesheet\" href=\"../assets/deck.css\">\n<script src=\"../assets/deck.js\" defer></script>\n</head>\n<body>\n<div id=\"fit\"><section class=\"stage\" style=\"{stage_style}\">\n{body}\n</section></div>\n</body>\n</html>\n",
            t = escape_html(&title),
            body = elements.join("\n"),
        );
        std::fs::write(tmp.join(&rel), html).map_err(|e| DeckError::Io(rel.clone(), e))?;
        deck_slides.push(json!({ "file": rel, "title": title, "notes": notes }));
    }

    if deck_slides.is_empty() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(DeckError::Bad("Không đọc được nội dung slide nào từ file .pptx.".into()));
    }

    let deck_title = pptx
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Bài trình chiếu PowerPoint".into());
    let mut deck_json = json!({
        "title": deck_title,
        "size": [stage_w, stage_h],
        "source": "pptx",
        "fonts": fonts.to_json(),
        "slides": deck_slides,
    });
    if !media_warnings.is_empty() {
        deck_json["mediaWarnings"] = json!(media_warnings.into_iter().collect::<Vec<_>>());
    }
    std::fs::write(tmp.join("deck.json"), serde_json::to_string_pretty(&deck_json).unwrap()).map_err(|e| DeckError::Io("deck.json".into(), e))?;

    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&tmp, dest).map_err(|e| DeckError::Io(dest.display().to_string(), e))?;
    Ok(())
}

fn find_soffice() -> Option<PathBuf> {
    let candidates = [
        "soffice",
        "libreoffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_absolute() && p.is_file() {
            return Some(p);
        }
        let mut cmd = std::process::Command::new(c);
        cmd.arg("--version");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        if cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) {
            return Some(p);
        }
    }
    None
}

/// Chuyển `.ppt` / `.odp` qua LibreOffice (nếu đã cài) thành `.pptx` tạm rồi chuẩn hoá về OpenDeck HTML.
pub fn import_legacy_via_soffice(src: &Path, dest: &Path) -> Result<(), DeckError> {
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("ppt").to_ascii_lowercase();
    let Some(soffice) = find_soffice() else {
        return Err(DeckError::Bad(format!(
            "Định dạng .{ext} cần LibreOffice để tự động chuyển đổi. Nhanh nhất: mở bằng PowerPoint hoặc Google Slides → Tệp → Lưu/Tải xuống dạng .pptx rồi mở lại trong OpenDeck."
        )));
    };
    let tmp_out = dest.with_extension("conv");
    let _ = std::fs::remove_dir_all(&tmp_out);
    std::fs::create_dir_all(&tmp_out).map_err(|e| DeckError::Io(tmp_out.display().to_string(), e))?;
    let mut cmd = std::process::Command::new(soffice);
    cmd.args(["--headless", "--convert-to", "pptx", "--outdir"]).arg(&tmp_out).arg(src);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let st = cmd.status().map_err(|e| DeckError::Bad(format!("Không gọi được LibreOffice: {e}")))?;
    if !st.success() {
        let _ = std::fs::remove_dir_all(&tmp_out);
        return Err(DeckError::Bad(format!("LibreOffice không chuyển đổi được file .{ext}.")));
    }
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("deck");
    let pptx_path = tmp_out.join(format!("{stem}.pptx"));
    let res = if pptx_path.is_file() {
        import_pptx(&pptx_path, dest)
    } else {
        let found = std::fs::read_dir(&tmp_out)
            .ok()
            .and_then(|d| d.flatten().map(|e| e.path()).find(|p| is_pptx_file(p)));
        match found {
            Some(p) => import_pptx(&p, dest),
            None => Err(DeckError::Bad("LibreOffice không tạo ra file .pptx nào.".into())),
        }
    };
    let _ = std::fs::remove_dir_all(&tmp_out);
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_sample_pptx(path: &Path) {
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        let opt = SimpleFileOptions::default();
        let mut put = |name: &str, data: &[u8]| {
            z.start_file(name, opt).unwrap();
            z.write_all(data).unwrap();
        };
        put(
            "ppt/presentation.xml",
            br#"<?xml version="1.0" encoding="UTF-8"?><p:presentation xmlns:p="http://x" xmlns:r="http://r"><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#,
        );
        put(
            "ppt/_rels/presentation.xml.rels",
            br#"<?xml version="1.0" encoding="UTF-8"?><Relationships><Relationship Id="rId2" Target="slides/slide1.xml"/></Relationships>"#,
        );
        put(
            "ppt/theme/theme1.xml",
            br#"<a:theme><a:themeElements><a:clrScheme><a:lt1><a:srgbClr val="F8FAFC"/></a:lt1><a:dk1><a:srgbClr val="0F172A"/></a:dk1><a:accent1><a:srgbClr val="2563EB"/></a:accent1></a:clrScheme><a:fontScheme><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="VNI-Times"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#,
        );
        put(
            "ppt/slides/_rels/slide1.xml.rels",
            br#"<Relationships>
                <Relationship Id="rImg" Target="../media/dot.png"/>
                <Relationship Id="rVid" Target="../media/clip.mp4"/>
                <Relationship Id="rNote" Target="../notesSlides/notesSlide1.xml"/>
            </Relationships>"#,
        );
        put(
            "ppt/slides/slide1.xml",
            r#"<p:sld><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></p:bgPr></p:bg><p:spTree>
              <p:sp><p:nvSpPr><p:nvPr><p:ph type="ctrTitle"/></p:nvPr></p:nvSpPr>
                <p:spPr><a:xfrm><a:off x="914400" y="685800"/><a:ext cx="10363200" cy="1200000"/></a:xfrm><a:prstGeom prst="roundRect"/><a:solidFill><a:schemeClr val="accent1"><a:alpha val="20000"/></a:schemeClr></a:solidFill><a:ln w="25400"><a:solidFill><a:srgbClr val="1D4ED8"/></a:solidFill></a:ln></p:spPr>
                <p:txBody><a:bodyPr anchor="ctr"/><a:p><a:r><a:rPr sz="4000" b="1"><a:latin typeface="Times New Roman"/></a:rPr><a:t>Chuyển đổi số Hà Nội</a:t></a:r></a:p></p:txBody></p:sp>
              <p:cxnSp><p:spPr><a:xfrm><a:off x="914400" y="2000000"/><a:ext cx="5000000" cy="0"/></a:xfrm><a:prstGeom prst="straightConnector1"/><a:ln w="25400"><a:solidFill><a:srgbClr val="DC2626"/></a:solidFill><a:tailEnd type="triangle"/></a:ln></p:spPr></p:cxnSp>
              <p:sp><p:nvSpPr><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="914400" y="2200000"/><a:ext cx="5000000" cy="2400000"/></a:xfrm></p:spPr>
                <p:txBody><a:p><a:pPr><a:buChar char="•"/></a:pPr><a:r><a:rPr sz="2400"/><a:t>Họp không giấy</a:t></a:r></a:p></p:txBody></p:sp>
              <p:pic>
                <p:nvPicPr><p:nvPr><a:videoFile r:link="rVid"/></p:nvPr></p:nvPicPr>
                <p:blipFill><a:blip r:embed="rImg"/></p:blipFill>
                <p:spPr><a:xfrm><a:off x="6800000" y="2200000"/><a:ext cx="4000000" cy="2250000"/></a:xfrm></p:spPr>
              </p:pic>
            </p:spTree></p:cSld></p:sld>"#.as_bytes(),
        );
        put(
            "ppt/notesSlides/notesSlide1.xml",
            r#"<p:notes><p:cSld><p:spTree><p:sp><p:nvSpPr><p:nvPr><p:ph type="body"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Ghi chú mở đầu phiên họp.</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#.as_bytes(),
        );
        put("ppt/media/dot.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR");
        put("ppt/media/clip.mp4", b"\x00\x00\x00\x18ftypmp42");
        z.finish().unwrap();
    }

    #[test]
    fn import_pptx_giu_box_line_font_va_video() {
        let dir = std::env::temp_dir().join(format!("opendeck-pptx-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("demo.pptx");
        let dest = dir.join("out");
        make_sample_pptx(&src);
        import_pptx(&src, &dest).unwrap();

        let d = crate::load(&dest).unwrap();
        assert_eq!(d.title, "demo");
        assert_eq!(d.size, (1920, 1080));
        assert_eq!(d.slides.len(), 1);
        assert_eq!(d.slides[0].title, "Chuyển đổi số Hà Nội");
        assert_eq!(d.slides[0].notes, "Ghi chú mở đầu phiên họp.");

        let html = std::fs::read_to_string(dest.join("slides/01.html")).unwrap();
        assert!(html.contains("class=\"stage\""));
        assert!(html.contains("rgba(37,99,235,0.200)")); // alpha box fill
        assert!(html.contains("border:") && html.contains("#1d4ed8")); // box border
        assert!(html.contains("pptx-line") && html.contains("#dc2626") && html.contains("marker-end")); // connector line + arrow
        assert!(html.contains("<video class=\"pptx-video\" src=\"../assets/media/clip.mp4\" poster=\"../assets/img/dot.png\""));
        assert!(dest.join("assets/media/clip.mp4").is_file());
        assert!(dest.join("assets/img/dot.png").is_file());

        // Cảnh báo font cũ VNI-Times và mapping Calibri/Times New Roman
        let fonts = crate::read_deck_fonts(&dest).unwrap();
        let warns = fonts["warnings"].as_array().unwrap();
        assert!(warns.iter().any(|w| w.as_str().unwrap_or("").contains("VNI-Times")));
        assert!(warns.iter().any(|w| w.as_str().unwrap_or("").contains("Calibri")));
        assert!(warns.iter().any(|w| w.as_str().unwrap_or("").contains("Times New Roman")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
