//! Đa ngôn ngữ slide không phá huỷ file gốc (`i18n/<lang>.json`).
//! Tái sử dụng trực tiếp địa chỉ `(slide.file, block_id)` (`t1`/`t2`/`b*`/`n0`/`n1`) và bộ vá byte-exact
//! của [`crate::spell`] — giữ nguyên 100% HTML, CSS, SVG và bình luận gốc khi đổi ngôn ngữ hiển thị.

use crate::spell::{apply_text_patches, extract_slide_text, SlideText, TextPatch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Danh sách ngôn ngữ gợi ý phổ biến.
pub const PRESET_LANGS: &[(&str, &str)] = &[
    ("en", "English"),
    ("vi", "Tiếng Việt"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh", "中文"),
    ("fr", "Français"),
    ("de", "Deutsch"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideTranslation {
    /// Hash HTML gốc lúc tạo/cập nhật bản dịch để phát hiện slide đã sửa ngoài.
    pub hash: String,
    /// Ánh xạ `block_id` (`t1`, `t2`, `b1`..., `n0`, `n1`...) → nội dung đã dịch.
    pub blocks: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckTranslation {
    pub lang: String,
    pub label: String,
    pub updated_ms: i64,
    /// Key là đường dẫn tương đối của slide (vd `"slides/01.html"`).
    pub slides: BTreeMap<String, SlideTranslation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LangSummary {
    pub lang: String,
    pub label: String,
    pub slide_count: usize,
    pub block_count: usize,
}

/// Chuẩn hoá mã ngôn ngữ an toàn (chống path traversal, chỉ giữ `[a-z0-9-]`).
pub fn sanitize_lang_code(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(16)
        .collect();
    let trimmed = clean.trim_matches('-').to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

pub fn label_for_lang(code: &str) -> String {
    PRESET_LANGS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, l)| (*l).to_string())
        .unwrap_or_else(|| code.to_ascii_uppercase())
}

pub fn lang_dir(deck_root: &Path) -> PathBuf {
    deck_root.join("i18n")
}

pub fn lang_path(deck_root: &Path, lang: &str) -> Option<PathBuf> {
    let code = sanitize_lang_code(lang)?;
    Some(lang_dir(deck_root).join(format!("{code}.json")))
}

/// Liệt kê tất cả gói ngôn ngữ `i18n/<lang>.json` đang có trong bộ slide.
pub fn list_langs(deck_root: &Path) -> Vec<LangSummary> {
    let dir = lang_dir(deck_root);
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&p) else { continue };
        let Ok(tr) = serde_json::from_str::<DeckTranslation>(&raw) else { continue };
        let block_count = tr.slides.values().map(|s| s.blocks.len()).sum();
        out.push(LangSummary {
            lang: tr.lang,
            label: tr.label,
            slide_count: tr.slides.len(),
            block_count,
        });
    }
    out.sort_by(|a, b| a.lang.cmp(&b.lang));
    out
}

pub fn load_lang(deck_root: &Path, lang: &str) -> Option<DeckTranslation> {
    let p = lang_path(deck_root, lang)?;
    let raw = std::fs::read_to_string(p).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_lang(deck_root: &Path, tr: &DeckTranslation) -> Result<PathBuf, String> {
    let p = lang_path(deck_root, &tr.lang).ok_or("Mã ngôn ngữ không hợp lệ.")?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục i18n: {e}"))?;
    }
    let tmp = p.with_extension("json.tmp");
    let body = serde_json::to_vec_pretty(tr).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("Không ghi được file dịch: {e}"))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("Không lưu được file dịch: {e}"))?;
    Ok(p)
}

pub fn delete_lang(deck_root: &Path, lang: &str) -> Result<(), String> {
    let p = lang_path(deck_root, lang).ok_or("Mã ngôn ngữ không hợp lệ.")?;
    if p.is_file() {
        std::fs::remove_file(&p).map_err(|e| format!("Không xoá được gói ngôn ngữ: {e}"))?;
    }
    Ok(())
}

/// Tạo khung bản dịch rỗng/chép chữ gốc (0 token) để người dùng tự dịch hoặc gửi AI dịch hàng loạt.
pub fn build_template(slides: &[SlideText], lang: &str, label: Option<&str>, now_ms: i64) -> Result<DeckTranslation, String> {
    let code = sanitize_lang_code(lang).ok_or("Mã ngôn ngữ không hợp lệ.")?;
    let mut map = BTreeMap::new();
    for s in slides {
        let mut blocks = BTreeMap::new();
        for b in &s.blocks {
            if !b.text.trim().is_empty() {
                blocks.insert(b.id.clone(), b.text.clone());
            }
        }
        map.insert(s.file.clone(), SlideTranslation { hash: s.hash.clone(), blocks });
    }
    Ok(DeckTranslation {
        label: label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| label_for_lang(&code)),
        lang: code,
        updated_ms: now_ms,
        slides: map,
    })
}

/// Áp bản dịch tạm lên HTML slide trong RAM (không sửa file gốc).
/// Trả `(html_đã_dịch, số_khối_đã_vá, slide_gốc_đã_đổi_hash)`.
pub fn apply_translation_to_html(
    html: &str,
    rel_file: &str,
    meta_title: Option<&str>,
    slide_tr: &SlideTranslation,
) -> (String, usize, bool) {
    let extracted = extract_slide_text(1, rel_file, html, meta_title, None);
    let stale = extracted.hash != slide_tr.hash;
    let mut patches = Vec::new();
    for b in &extracted.blocks {
        if b.id == "t1" || b.id == "n0" {
            continue;
        }
        if let Some(target) = slide_tr.blocks.get(&b.id) {
            if !target.trim().is_empty() && target != &b.text {
                patches.push(TextPatch {
                    block_id: b.id.clone(),
                    find: b.text.clone(),
                    replace: target.clone(),
                });
            }
        }
    }
    if patches.is_empty() {
        return (html.to_string(), 0, stale);
    }
    let (out, applied, _) = apply_text_patches(html, meta_title, &patches);
    (out, applied, stale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TmpDir(PathBuf);
    impl TmpDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("opendeck-i18n-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for TmpDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn roundtrip_save_list_and_apply_without_touching_markup() {
        let dir = TmpDir::new("rt");
        let html = r##"<!doctype html><html><head><title>Báo cáo quý</title><style>.h{color:#fff}</style></head>
<body><section class="stage"><h1>Xin chào thế giới</h1><svg><text>SVG_KEEP</text></svg><p>Doanh thu tăng 20%</p></section>
<aside class="notes">Lời mở đầu ngắn gọn</aside></body></html>"##;
        let st = extract_slide_text(1, "slides/01.html", html, None, None);
        let mut tr = build_template(&[st.clone()], "en", Some("English"), 1_700_000_000_000).unwrap();
        let entry = tr.slides.get_mut("slides/01.html").unwrap();
        for b in &st.blocks {
            match b.text.as_str() {
                "Báo cáo quý" => { entry.blocks.insert(b.id.clone(), "Quarterly Report".into()); }
                "Xin chào thế giới" => { entry.blocks.insert(b.id.clone(), "Hello World".into()); }
                "Doanh thu tăng 20%" => { entry.blocks.insert(b.id.clone(), "Revenue up 20%".into()); }
                "Lời mở đầu ngắn gọn" => { entry.blocks.insert(b.id.clone(), "Brief opening note".into()); }
                _ => {}
            }
        }
        save_lang(&dir.0, &tr).unwrap();
        assert_eq!(list_langs(&dir.0).len(), 1);
        let loaded = load_lang(&dir.0, "../en").unwrap(); // sanitize chặn traversal -> "en"
        assert_eq!(loaded.lang, "en");

        let (translated, applied, stale) = apply_translation_to_html(html, "slides/01.html", None, &loaded.slides["slides/01.html"]);
        assert!(!stale);
        assert_eq!(applied, 4);
        assert!(translated.contains("Hello World"));
        assert!(translated.contains("Revenue up 20%"));
        assert!(translated.contains("Quarterly Report"));
        assert!(translated.contains("Brief opening note"));
        assert!(translated.contains("<svg><text>SVG_KEEP</text></svg>"), "Không được chạm vào SVG");
        assert!(translated.contains(".h{color:#fff}"), "Không được chạm vào CSS");

        // Phát hiện slide gốc đổi hash
        let changed = html.replace("Doanh thu tăng 20%", "Doanh thu tăng 30%");
        let (_, _, stale_after) = apply_translation_to_html(&changed, "slides/01.html", None, &loaded.slides["slides/01.html"]);
        assert!(stale_after);

        delete_lang(&dir.0, "en").unwrap();
        assert!(list_langs(&dir.0).is_empty());
    }
}
