//! Kho tài sản offline (Asset Vault): lưu cục bộ tại `<dataDir>/vault/` gồm `index.json` và
//! `assets/<id>.(svg|html|png|jpg|webp)`.
//! Hỗ trợ 3 loại: SVG minh hoạ, Block bố cục HTML sạch, Ảnh offline (tối đa 5 MB).
//! Sẵn sàng `export_vault_pack` / `import_vault_pack` (định dạng `.zip`) để nhúng vào Brand Kit `.odkit` ở GĐ 3a.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_TEXT_BYTES: usize = 512 * 1024;
pub const MAX_PACK_BYTES: usize = 30 * 1024 * 1024;
pub const MAX_PACK_FILES: usize = 500;
pub const DEFAULT_TAGS: &[&str] = &["biểu đồ", "quy trình", "icon", "logo", "bìa"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VaultKind {
    Svg,
    Html,
    Image,
}

impl VaultKind {
    pub fn label(self) -> &'static str {
        match self {
            VaultKind::Svg => "SVG",
            VaultKind::Html => "HTML",
            VaultKind::Image => "Ảnh",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultItem {
    pub id: String,
    pub name: String,
    pub kind: VaultKind,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Đường dẫn tương đối bên trong thư mục vault (vd: `assets/v-abc123.svg`)
    pub file: String,
    pub ext: String,
    pub bytes: usize,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VaultIndex {
    #[serde(default = "index_version")]
    version: u32,
    #[serde(default)]
    items: Vec<VaultItem>,
}

fn index_version() -> u32 {
    1
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Bỏ dấu tiếng Việt cơ bản để tìm kiếm không phân biệt dấu / hoa thường (0 dependency ngoài).
fn fold_vi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        for c in ch.to_lowercase() {
            let mapped = match c {
                'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ' | 'ặ' | 'ẳ' | 'ẵ' => 'a',
                'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => 'e',
                'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
                'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ' | 'ợ' | 'ở' | 'ỡ' => 'o',
                'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => 'u',
                'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
                'đ' => 'd',
                other => other,
            };
            out.push(mapped);
        }
    }
    out
}

fn make_id(existing: &[VaultItem], name: &str) -> String {
    let folded = fold_vi(name);
    let mut slug = String::new();
    let mut dash = false;
    for c in folded.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
        if slug.len() >= 28 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty() { "tai-san" } else { slug };
    let mut cand = format!("v-{base}");
    let mut n = 1usize;
    while existing.iter().any(|x| x.id == cand) {
        n += 1;
        cand = format!("v-{base}-{n}");
    }
    cand
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in tags {
        let t = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let t: String = t.chars().take(32).collect();
        if t.is_empty() {
            continue;
        }
        let key = fold_vi(&t);
        if seen.insert(key) {
            out.push(t);
        }
        if out.len() >= 12 {
            break;
        }
    }
    out
}

/// Lọc danh sách `VaultItem` trong RAM (không đọc lại đĩa — tối ưu cho render 60fps).
pub fn filter_items<'a>(items: &'a [VaultItem], query: &str, kind: Option<VaultKind>, tag: Option<&str>) -> Vec<&'a VaultItem> {
    let q = fold_vi(query.trim());
    let tag_f = tag.map(|t| fold_vi(t.trim())).filter(|t| !t.is_empty());
    items
        .iter()
        .filter(|it| {
            if let Some(k) = kind {
                if it.kind != k {
                    return false;
                }
            }
            if let Some(tf) = &tag_f {
                if !it.tags.iter().any(|t| fold_vi(t) == *tf) {
                    return false;
                }
            }
            if q.is_empty() {
                return true;
            }
            fold_vi(&it.name).contains(&q) || it.tags.iter().any(|t| fold_vi(t).contains(&q)) || fold_vi(it.kind.label()).contains(&q)
        })
        .collect()
}

/// Phân tích chuỗi tag ngăn cách bởi dấu phẩy.
pub fn parse_tags_csv(s: &str) -> Vec<String> {
    clean_tags(&s.split([',', ';']).map(|x| x.trim().to_string()).collect::<Vec<_>>())
}

/// Đường dẫn tương đối an toàn (không `..`, không ổ đĩa, không file ẩn).
fn safe_rel(raw: &str) -> Option<PathBuf> {
    let norm = raw.replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || norm.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for c in Path::new(&norm).components() {
        match c {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.starts_with('.') {
                    return None;
                }
                out.push(seg);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Gỡ thuộc tính nội bộ `data-hp="..."` của trình sửa khi lưu một phần tử slide vào Kho.
pub fn strip_editor_attrs(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(pos) = rest.find(" data-hp=") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + " data-hp=".len()..];
        if let Some(stripped) = after.strip_prefix('"') {
            if let Some(end) = stripped.find('"') {
                rest = &stripped[end + 1..];
                continue;
            }
        } else if let Some(stripped) = after.strip_prefix('\'') {
            if let Some(end) = stripped.find('\'') {
                rest = &stripped[end + 1..];
                continue;
            }
        } else {
            let end = after.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(after.len());
            rest = &after[end..];
            continue;
        }
        out.push_str(" data-hp=");
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Kiểm tra phòng thủ chiều sâu cho SVG/HTML ngay trong `crates/deck` (0 dep ngoài).
/// Khi lưu/chèn qua app, tầng `ai::guard::check_vault_fragment` sẽ quét thêm một lớp bằng `html5ever`.
pub fn validate_static_markup(kind: VaultKind, content: &str) -> Result<(), String> {
    if content.len() > MAX_TEXT_BYTES {
        return Err("Nội dung SVG/HTML vượt quá 512 KB.".into());
    }
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err("Nội dung SVG/HTML đang trống.".into());
    }
    let lo = trimmed.to_ascii_lowercase();
    if kind == VaultKind::Svg && !lo.contains("<svg") {
        return Err("Tài sản SVG phải chứa thẻ <svg>.".into());
    }
    for bad in ["<script", "<iframe", "<object", "<embed", "<applet", "<frame", "<base", "<foreignobject", "javascript:", "vbscript:", "srcdoc=", "@import"] {
        if lo.contains(bad) {
            return Err(format!("Nội dung chứa thành phần bị chặn: {bad}"));
        }
    }
    // Chặn URL ngoài trong src/href/url(...)
    for marker in ["http://", "https://", "file://", "data:text/html"] {
        if let Some(i) = lo.find(marker) {
            // Cho phép khai báo XML namespace chuẩn của SVG (`xmlns="http://www.w3.org/2000/svg"`, xlink)
            let before = &lo[..i];
            let is_ns = before.trim_end().ends_with("xmlns=\"")
                || before.trim_end().ends_with("xmlns='")
                || before.trim_end().ends_with("xmlns:xlink=\"")
                || before.trim_end().ends_with("xmlns:xlink='");
            if !is_ns {
                return Err(format!("Không cho phép liên kết ngoài ({marker}) trong tài sản offline."));
            }
        }
    }
    // Chặn sự kiện HTML inline dạng `onclick=`, `onerror=`, ...
    let bytes = lo.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i] == b'o' && bytes[i + 1] == b'n' && (i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b'"' || bytes[i - 1] == b'\'') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j > i + 2 {
                let mut k = j;
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'=' {
                    let ev = &lo[i..j];
                    return Err(format!("Không cho phép sự kiện {ev}= trong tài sản offline."));
                }
            }
        }
    }
    Ok(())
}

/// Kiểm tra đuôi file + chữ ký magic byte cho ảnh offline (≤ 5 MB).
pub fn detect_image_ext(filename: &str, bytes: &[u8]) -> Result<&'static str, String> {
    if bytes.is_empty() {
        return Err("File ảnh trống.".into());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("Ảnh vượt quá giới hạn 5 MB.".into());
    }
    let ext = Path::new(filename)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "png" && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Ok("png");
    }
    if matches!(ext.as_str(), "jpg" | "jpeg") && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("jpg");
    }
    if ext == "webp" && bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok("webp");
    }
    // Cho phép trường hợp tên file thiếu đuôi nhưng magic byte đúng
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Ok("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("jpg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok("webp");
    }
    Err("Chỉ hỗ trợ ảnh offline định dạng PNG, JPG hoặc WebP hợp lệ.".into())
}

/// Bọc SVG / HTML sạch để khi chèn lên khung `.stage` 1920×1080 luôn nằm gọn dễ kéo thả.
pub fn prepare_insert_html(kind: VaultKind, content: &str) -> String {
    let trimmed = content.trim();
    if kind == VaultKind::Svg {
        return format!(
            r#"<div data-a="fade" style="position:absolute;left:700px;top:300px;width:520px;display:flex;align-items:center;justify-content:center">{trimmed}</div>"#
        );
    }
    let lo = trimmed.to_ascii_lowercase();
    if lo.contains("position:absolute") || lo.contains("position: absolute") {
        trimmed.to_string()
    } else {
        format!(r#"<div data-a="up" style="position:absolute;left:460px;top:280px;width:1000px">{trimmed}</div>"#)
    }
}

pub struct Vault {
    pub dir: PathBuf,
}

impl Vault {
    pub fn new(data_dir: &Path) -> Self {
        Vault { dir: data_dir.join("vault") }
    }

    pub fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.dir.join("assets")
    }

    fn load_index(&self) -> VaultIndex {
        std::fs::read_to_string(self.index_path())
            .ok()
            .and_then(|s| serde_json::from_str::<VaultIndex>(&s).ok())
            .unwrap_or_default()
    }

    fn save_index(&self, idx: &VaultIndex) -> Result<(), String> {
        std::fs::create_dir_all(self.assets_dir()).map_err(|e| e.to_string())?;
        let tmp = self.index_path().with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(idx).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, self.index_path()).map_err(|e| e.to_string())
    }

    pub fn list(&self) -> Vec<VaultItem> {
        let mut items = self.load_index().items;
        items.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms).then_with(|| a.name.cmp(&b.name)));
        items
    }

    pub fn all_tags(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for t in DEFAULT_TAGS {
            if seen.insert(fold_vi(t)) {
                out.push((*t).to_string());
            }
        }
        for item in self.load_index().items {
            for t in item.tags {
                if seen.insert(fold_vi(&t)) {
                    out.push(t);
                }
            }
        }
        out
    }

    pub fn search(&self, query: &str, kind: Option<VaultKind>, tag: Option<&str>) -> Vec<VaultItem> {
        let items = self.list();
        filter_items(&items, query, kind, tag).into_iter().cloned().collect()
    }

    pub fn find(&self, id: &str) -> Result<VaultItem, String> {
        self.load_index().items.into_iter().find(|x| x.id == id).ok_or_else(|| "Không tìm thấy tài sản trong Kho.".into())
    }

    pub fn read_bytes(&self, id: &str) -> Result<Vec<u8>, String> {
        let item = self.find(id)?;
        let rel = safe_rel(&item.file).ok_or("Đường dẫn tài sản không hợp lệ.")?;
        let p = self.dir.join(rel);
        std::fs::read(&p).map_err(|e| format!("Không đọc được tài sản: {e}"))
    }

    pub fn read_text(&self, id: &str) -> Result<String, String> {
        let bytes = self.read_bytes(id)?;
        String::from_utf8(bytes).map_err(|_| "Tài sản không phải văn bản UTF-8.".into())
    }

    /// Thêm SVG minh hoạ hoặc Block bố cục HTML sạch vào Kho offline.
    pub fn add_text(&self, name: &str, kind: VaultKind, tags: Vec<String>, content: &str) -> Result<VaultItem, String> {
        if kind == VaultKind::Image {
            return Err("Dùng add_image cho tài sản ảnh.".into());
        }
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err("Đặt tên cho tài sản.".into());
        }
        let clean = strip_editor_attrs(content);
        validate_static_markup(kind, &clean)?;
        let ext = if kind == VaultKind::Svg { "svg" } else { "html" };
        let mut idx = self.load_index();
        let id = make_id(&idx.items, &name);
        let rel = format!("assets/{id}.{ext}");
        let ts = now_ms();
        std::fs::create_dir_all(self.assets_dir()).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join(&rel), clean.as_bytes()).map_err(|e| e.to_string())?;
        let item = VaultItem {
            id,
            name: name.chars().take(80).collect(),
            kind,
            tags: clean_tags(&tags),
            file: rel,
            ext: ext.into(),
            bytes: clean.len(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        idx.items.push(item.clone());
        self.save_index(&idx)?;
        Ok(item)
    }

    /// Thêm ảnh offline (PNG/JPG/WebP, ≤ 5 MB) vào Kho.
    pub fn add_image(&self, name: &str, orig_filename: &str, tags: Vec<String>, bytes: &[u8]) -> Result<VaultItem, String> {
        let ext = detect_image_ext(orig_filename, bytes)?;
        let stem = Path::new(orig_filename).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "anh".into());
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = if name.is_empty() { stem } else { name };
        let mut idx = self.load_index();
        let id = make_id(&idx.items, &name);
        let rel = format!("assets/{id}.{ext}");
        let ts = now_ms();
        std::fs::create_dir_all(self.assets_dir()).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join(&rel), bytes).map_err(|e| e.to_string())?;
        let item = VaultItem {
            id,
            name: name.chars().take(80).collect(),
            kind: VaultKind::Image,
            tags: clean_tags(&tags),
            file: rel,
            ext: ext.into(),
            bytes: bytes.len(),
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        idx.items.push(item.clone());
        self.save_index(&idx)?;
        Ok(item)
    }

    pub fn update_meta(&self, id: &str, name: &str, tags: Vec<String>) -> Result<VaultItem, String> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err("Tên tài sản không được để trống.".into());
        }
        let mut idx = self.load_index();
        let Some(it) = idx.items.iter_mut().find(|x| x.id == id) else {
            return Err("Không tìm thấy tài sản trong Kho.".into());
        };
        it.name = name.chars().take(80).collect();
        it.tags = clean_tags(&tags);
        it.updated_at_ms = now_ms();
        let cloned = it.clone();
        self.save_index(&idx)?;
        Ok(cloned)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut idx = self.load_index();
        let Some(pos) = idx.items.iter().position(|x| x.id == id) else {
            return Err("Không tìm thấy tài sản trong Kho.".into());
        };
        let item = idx.items.remove(pos);
        if let Some(rel) = safe_rel(&item.file) {
            let _ = std::fs::remove_file(self.dir.join(rel));
        }
        self.save_index(&idx)
    }

    /// Nạp 4 tài sản SVG minh hoạ mẫu offline (0 token) khi người dùng bấm nút gợi ý.
    pub fn seed_samples(&self) -> Result<usize, String> {
        let samples: &[(&str, &[&str], &str)] = &[
            (
                "Sơ đồ quy trình 3 bước",
                &["quy trình", "sơ đồ"],
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 720 180" width="100%"><rect x="12" y="34" width="196" height="112" rx="18" fill="#fdf0ec" stroke="#c43e1c" stroke-width="3"/><text x="110" y="84" text-anchor="middle" font-size="22" font-weight="700" fill="#17191e">01. Khảo sát</text><text x="110" y="114" text-anchor="middle" font-size="16" fill="#5a5f69">Thu thập nhu cầu</text><path d="M218 90 H252 M242 80 L254 90 L242 100" fill="none" stroke="#c43e1c" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><rect x="262" y="34" width="196" height="112" rx="18" fill="#eef3fe" stroke="#2563eb" stroke-width="3"/><text x="360" y="84" text-anchor="middle" font-size="22" font-weight="700" fill="#17191e">02. Triển khai</text><text x="360" y="114" text-anchor="middle" font-size="16" fill="#5a5f69">Xây dựng giải pháp</text><path d="M468 90 H502 M492 80 L504 90 L492 100" fill="none" stroke="#2563eb" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/><rect x="512" y="34" width="196" height="112" rx="18" fill="#e7f4ea" stroke="#15803d" stroke-width="3"/><text x="610" y="84" text-anchor="middle" font-size="22" font-weight="700" fill="#17191e">03. Đánh giá</text><text x="610" y="114" text-anchor="middle" font-size="16" fill="#5a5f69">Đo lường kết quả</text></svg>"##,
            ),
            (
                "Biểu đồ cột tăng trưởng",
                &["biểu đồ", "số liệu"],
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 560 300" width="100%"><rect x="0" y="0" width="560" height="300" rx="20" fill="#faf9f8" stroke="#e6e5e4" stroke-width="2"/><line x1="60" y1="240" x2="510" y2="240" stroke="#9aa0a6" stroke-width="2"/><rect x="92" y="170" width="64" height="70" rx="10" fill="#d9e4fc"/><rect x="196" y="132" width="64" height="108" rx="10" fill="#93b4f7"/><rect x="300" y="96" width="64" height="144" rx="10" fill="#4f83f0"/><rect x="404" y="54" width="64" height="186" rx="10" fill="#c43e1c"/><text x="124" y="268" text-anchor="middle" font-size="16" fill="#5a5f69">Q1</text><text x="228" y="268" text-anchor="middle" font-size="16" fill="#5a5f69">Q2</text><text x="332" y="268" text-anchor="middle" font-size="16" fill="#5a5f69">Q3</text><text x="436" y="268" text-anchor="middle" font-size="16" font-weight="700" fill="#c43e1c">Q4</text></svg>"##,
            ),
            (
                "Huy hiệu điểm nhấn",
                &["icon", "bìa"],
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 180 180" width="100%"><circle cx="90" cy="90" r="78" fill="#fdf0ec" stroke="#c43e1c" stroke-width="6"/><polygon points="90,34 106,68 144,73 116,99 123,136 90,118 57,136 64,99 36,73 74,68" fill="#c43e1c"/></svg>"##,
            ),
            (
                "Khung trích dẫn bìa",
                &["bìa", "logo"],
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 180" width="100%"><rect x="8" y="8" width="584" height="164" rx="22" fill="#17191e"/><rect x="8" y="8" width="14" height="164" rx="7" fill="#c43e1c"/><text x="48" y="82" font-size="28" font-weight="700" fill="#ffffff">Thông điệp cốt lõi</text><text x="48" y="122" font-size="19" fill="#c4c7ce">Thay nội dung này bằng kết luận chính của bài</text></svg>"##,
            ),
        ];
        let mut added = 0usize;
        for (name, tags, svg) in samples {
            let tag_vec = tags.iter().map(|t| (*t).to_string()).collect();
            self.add_text(name, VaultKind::Svg, tag_vec, svg)?;
            added += 1;
        }
        Ok(added)
    }

    /// Đóng gói toàn bộ Kho thành bytes `.zip` (sẵn sàng cho Brand Kit `.odkit` ở GĐ 3a).
    pub fn export_vault_pack_bytes(&self) -> Result<Vec<u8>, String> {
        let idx = self.load_index();
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opt = zip::write::SimpleFileOptions::default();
            let idx_json = serde_json::to_vec_pretty(&idx).map_err(|e| e.to_string())?;
            zw.start_file("index.json", opt).map_err(|e| e.to_string())?;
            zw.write_all(&idx_json).map_err(|e| e.to_string())?;
            for item in &idx.items {
                if let Some(rel) = safe_rel(&item.file) {
                    let full = self.dir.join(&rel);
                    if let Ok(data) = std::fs::read(&full) {
                        let name = rel.to_string_lossy().replace('\\', "/");
                        zw.start_file(name, opt).map_err(|e| e.to_string())?;
                        zw.write_all(&data).map_err(|e| e.to_string())?;
                    }
                }
            }
            zw.finish().map_err(|e| e.to_string())?;
        }
        Ok(buf)
    }

    pub fn export_vault_pack(&self, out_path: &Path) -> Result<usize, String> {
        let count = self.load_index().items.len();
        let bytes = self.export_vault_pack_bytes()?;
        if let Some(p) = out_path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(out_path, bytes).map_err(|e| e.to_string())?;
        Ok(count)
    }

    /// Nhập gói `.zip` vào Kho (lọc zip bomb, symlink, path traversal, script/URL ngoài).
    pub fn import_vault_pack_bytes(&self, bytes: &[u8]) -> Result<usize, String> {
        if bytes.len() > MAX_PACK_BYTES {
            return Err("Gói Kho tài sản vượt quá 30 MB.".into());
        }
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Không mở được gói .zip: {e}"))?;
        if archive.len() > MAX_PACK_FILES {
            return Err("Gói chứa quá nhiều file (tối đa 500).".into());
        }
        let mut index_raw = None;
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        let mut total = 0u64;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| format!("Lỗi đọc gói: {e}"))?;
            if entry.is_dir() || entry.is_symlink() {
                continue;
            }
            let Some(rel) = safe_rel(entry.name()) else { continue };
            total = total.saturating_add(entry.size());
            if total > (MAX_PACK_BYTES as u64) * 2 {
                return Err("Gói giải nén vượt giới hạn an toàn.".into());
            }
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).map_err(|e| format!("Lỗi đọc file trong gói: {e}"))?;
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            if rel_s == "index.json" {
                index_raw = Some(buf);
            } else {
                files.push((rel_s, buf));
            }
        }
        let Some(idx_bytes) = index_raw else {
            return Err("Gói không chứa index.json của Kho tài sản.".into());
        };
        let pack_idx: VaultIndex = serde_json::from_slice(&idx_bytes).map_err(|e| format!("index.json không hợp lệ: {e}"))?;
        let mut added = 0usize;
        for item in pack_idx.items {
            let Some((_, data)) = files.iter().find(|(p, _)| p == &item.file) else { continue };
            let r = match item.kind {
                VaultKind::Svg | VaultKind::Html => {
                    std::str::from_utf8(data).ok().map(|s| self.add_text(&item.name, item.kind, item.tags, s)).transpose()
                }
                VaultKind::Image => Some(self.add_image(&item.name, &format!("{}.{}", item.id, item.ext), item.tags, data)).transpose(),
            };
            if matches!(r, Ok(Some(_))) {
                added += 1;
            }
        }
        if added == 0 {
            return Err("Không nhập được tài sản hợp lệ nào từ gói.".into());
        }
        Ok(added)
    }

    pub fn import_vault_pack(&self, zip_path: &Path) -> Result<usize, String> {
        let bytes = std::fs::read(zip_path).map_err(|e| format!("Không đọc được gói: {e}"))?;
        self.import_vault_pack_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TmpDir(PathBuf);
    impl TmpDir {
        fn new(tag: &str) -> Self {
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("opendeck-vault-{tag}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TmpDir(p)
        }
        fn path(&self) -> &Path { &self.0 }
    }
    impl Drop for TmpDir {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn luu_tim_kiem_va_loc_an_toan_svg_html_anh() {
        let dir = TmpDir::new("basic");
        let v = Vault::new(dir.path());
        let svg_item = v
            .add_text("Biểu đồ doanh thu", VaultKind::Svg, vec!["biểu đồ".into()], r#"<svg data-hp="12" viewBox="0 0 10 10"><rect width="10" height="10"/></svg>"#)
            .unwrap();
        assert!(!v.read_text(&svg_item.id).unwrap().contains("data-hp="));
        assert!(v.add_text("Xấu", VaultKind::Svg, vec![], "<svg><script>alert(1)</script></svg>").is_err());
        assert!(v.add_text("Xấu 2", VaultKind::Html, vec![], r#"<div onclick="alert(1)">Hi</div>"#).is_err());
        assert!(v.add_text("Xấu 3", VaultKind::Html, vec![], r#"<img src="https://evil.test/x.png">"#).is_err());

        // Tìm không dấu tiếng Việt
        assert_eq!(v.search("bieu do", Some(VaultKind::Svg), Some("bieu do")).len(), 1);
        assert!(v.search("bieu do", Some(VaultKind::Html), None).is_empty());

        // Ảnh PNG nhỏ hợp lệ & chặn file giả mạo
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
        let img = v.add_image("Logo", "logo.png", vec!["logo".into()], &png).unwrap();
        assert_eq!(img.ext, "png");
        assert!(v.add_image("Giả", "fake.png", vec![], b"MZexecutable").is_err());
        let big = vec![0u8; MAX_IMAGE_BYTES + 1];
        assert!(v.add_image("Quá lớn", "big.png", vec![], &big).is_err());

        // Round-trip export/import sang Vault mới
        let pack = v.export_vault_pack_bytes().unwrap();
        let dir2 = TmpDir::new("roundtrip");
        let v2 = Vault::new(dir2.path());
        let imported = v2.import_vault_pack_bytes(&pack).unwrap();
        assert_eq!(imported, 2);
        assert_eq!(v2.list().len(), 2);

        // Xoá
        v.remove(&svg_item.id).unwrap();
        assert_eq!(v.list().len(), 1);
    }

    #[test]
    fn pack_import_chan_asset_doc_hai() {
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opt = zip::write::SimpleFileOptions::default();
            let idx = r#"{"version":1,"items":[{"id":"v-bad","name":"Bad","kind":"svg","tags":[],"file":"assets/v-bad.svg","ext":"svg","bytes":30,"createdAtMs":1,"updatedAtMs":1}]}"#;
            zw.start_file("index.json", opt).unwrap();
            zw.write_all(idx.as_bytes()).unwrap();
            zw.start_file("assets/v-bad.svg", opt).unwrap();
            zw.write_all(b"<svg><script>1</script></svg>").unwrap();
            zw.finish().unwrap();
        }
        let dir = TmpDir::new("malicious");
        let v = Vault::new(dir.path());
        assert!(v.import_vault_pack_bytes(&buf).is_err());
        assert!(v.list().is_empty());
    }

    #[test]
    fn seed_4_mau_svg_va_round_trip() {
        let dir = TmpDir::new("seed");
        let v = Vault::new(dir.path());
        assert_eq!(v.seed_samples().unwrap(), 4);
        assert_eq!(v.list().len(), 4);
    }
}
