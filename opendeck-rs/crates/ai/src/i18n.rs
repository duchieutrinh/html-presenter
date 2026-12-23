//! Dịch bộ slide hàng loạt qua AI vào file sidecar `i18n/<lang>.json` (không chạm HTML gốc).
//! Tái sử dụng `edit::spell::SlideText` & `spell::complete_text` (`disable_thinking = true`, `TaskTier::Fast`)
//! để tiết kiệm ~99% token so với gửi nguyên HTML.

use crate::accounts::Account;
use crate::spell::complete_text;
use edit::i18n::{label_for_lang, sanitize_lang_code, DeckTranslation, SlideTranslation};
use edit::spell::SlideText;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use tokio_util::sync::CancellationToken;

const I18N_SYSTEM: &str = r##"Bạn là chuyên gia dịch thuật bài thuyết trình doanh nghiệp.
Nhiệm vụ:
1. Dịch toàn bộ văn bản từng khối (`t1`, `t2`, `b*`, `n*`) sang ngôn ngữ đích được yêu cầu.
2. Giữ nguyên số liệu, đơn vị, tên thương hiệu/sản phẩm, ký hiệu tiền tệ và sắc thái ngắn gọn phù hợp slide trình chiếu.
3. TUYỆT ĐỐI KHÔNG thêm, bớt hay đổi tên bất kỳ key slide hoặc key `block_id` nào.
4. CHỈ trả về JSON hợp lệ theo đúng cấu trúc (không giải thích ngoài JSON):
{"slides":{"slides/01.html":{"t2":"...","b1":"...","n1":"..."}}}"##;

/// Trích JSON an toàn từ phản hồi LLM (bỏ code fence ```json nếu có).
fn extract_json_object(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok(v);
    }
    let stripped = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|i| &rest[i + 1..]).unwrap_or(rest);
        after_lang.rfind("```").map(|i| &after_lang[..i]).unwrap_or(after_lang).trim()
    } else {
        trimmed
    };
    if let Ok(v) = serde_json::from_str::<Value>(stripped) {
        return Ok(v);
    }
    let start = stripped.find('{').ok_or("Phản hồi AI không chứa JSON hợp lệ.")?;
    let end = stripped.rfind('}').ok_or("Phản hồi AI thiếu dấu đóng JSON '}'.")?;
    serde_json::from_str::<Value>(&stripped[start..=end]).map_err(|e| format!("JSON dịch không hợp lệ: {e}"))
}

/// Dựng payload JSON gọn nhẹ từ danh sách `SlideText`.
pub fn build_translation_payload(slides: &[SlideText], lang_code: &str, label: &str) -> String {
    let mut slide_map = serde_json::Map::new();
    for s in slides {
        let mut blk = serde_json::Map::new();
        for b in &s.blocks {
            if !b.text.trim().is_empty() {
                blk.insert(b.id.clone(), json!(b.text));
            }
        }
        if !blk.is_empty() {
            slide_map.insert(s.file.clone(), Value::Object(blk));
        }
    }
    json!({
        "targetLang": lang_code,
        "targetLabel": label,
        "slides": slide_map
    })
    .to_string()
}

/// Đối chiếu JSON AI trả về với `SlideText` gốc: chỉ nhận đúng key hợp lệ và giữ nguyên `hash`.
pub fn parse_translation_response(
    raw: &str,
    slides: &[SlideText],
    lang_code: &str,
    label: &str,
    now_ms: i64,
) -> Result<(DeckTranslation, usize), String> {
    let v = extract_json_object(raw)?;
    let slides_obj = v
        .get("slides")
        .and_then(Value::as_object)
        .ok_or("JSON AI trả về thiếu trường \"slides\".")?;

    let mut out_slides = BTreeMap::new();
    let mut translated_blocks = 0usize;
    for s in slides {
        let valid_ids: HashSet<&str> = s.blocks.iter().map(|b| b.id.as_str()).collect();
        let mut blocks = BTreeMap::new();
        if let Some(ai_blks) = slides_obj.get(&s.file).and_then(Value::as_object) {
            for (bid, val) in ai_blks {
                if !valid_ids.contains(bid.as_str()) {
                    continue;
                }
                if let Some(txt) = val.as_str().map(str::trim).filter(|t| !t.is_empty()) {
                    blocks.insert(bid.clone(), txt.to_string());
                    translated_blocks += 1;
                }
            }
        }
        if !blocks.is_empty() {
            out_slides.insert(
                s.file.clone(),
                SlideTranslation {
                    hash: s.hash.clone(),
                    blocks,
                },
            );
        }
    }
    if out_slides.is_empty() {
        return Err("AI không trả về khối chữ nào khớp với bộ slide.".into());
    }
    Ok((
        DeckTranslation {
            lang: lang_code.to_string(),
            label: label.to_string(),
            updated_ms: now_ms,
            slides: out_slides,
        },
        translated_blocks,
    ))
}

#[allow(clippy::too_many_arguments)]
pub async fn run_translate_deck(
    account: &Account,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    slides: &[SlideText],
    lang: &str,
    label_override: Option<&str>,
    cancel: CancellationToken,
) -> Result<(DeckTranslation, usize), String> {
    let code = sanitize_lang_code(lang).ok_or("Mã ngôn ngữ không hợp lệ.")?;
    let label = label_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| label_for_lang(&code));
    if slides.is_empty() {
        return Err("Bộ slide không có nội dung chữ để dịch.".into());
    }
    let user = format!(
        "Hãy dịch bộ slide sang ngôn ngữ: {label} (mã: {code}).\nDữ liệu nguồn:\n{}",
        build_translation_payload(slides, &code, &label)
    );
    let raw = complete_text(
        account,
        bin,
        env,
        data_dir,
        gemini_base,
        mcp_url,
        mcp_token,
        I18N_SYSTEM,
        &user,
        true,
        cancel,
    )
    .await?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    parse_translation_response(&raw, slides, &code, &label, now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edit::spell::{TextBlock, TextScope};

    #[test]
    fn parses_fenced_json_and_filters_unknown_keys() {
        let slides = vec![SlideText {
            slide: 1,
            file: "slides/01.html".into(),
            raw_bytes: 200,
            hash: "abc123".into(),
            blocks: vec![
                TextBlock { id: "t2".into(), scope: TextScope::Title, text: "Báo cáo".into() },
                TextBlock { id: "b1".into(), scope: TextScope::Body, text: "Xin chào".into() },
            ],
        }];
        let raw = "```json\n{\"slides\":{\"slides/01.html\":{\"t2\":\"Report\",\"b1\":\"Hello\",\"evil\":\"DROP\"},\"slides/99.html\":{\"b1\":\"Ignored\"}}}\n```";
        let (tr, count) = parse_translation_response(raw, &slides, "en", "English", 42).unwrap();
        assert_eq!(count, 2);
        assert_eq!(tr.lang, "en");
        assert_eq!(tr.slides.len(), 1);
        let s1 = &tr.slides["slides/01.html"];
        assert_eq!(s1.hash, "abc123");
        assert_eq!(s1.blocks.get("t2").map(String::as_str), Some("Report"));
        assert_eq!(s1.blocks.get("b1").map(String::as_str), Some("Hello"));
        assert!(!s1.blocks.contains_key("evil"));
    }
}
