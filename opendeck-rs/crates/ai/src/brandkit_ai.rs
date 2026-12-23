//! Trợ lý AI đồng sáng tạo gói thương hiệu **`.odkit`** (Brand Kit Studio).
//!
//! Luồng:
//! 1. Người dùng nhập mô tả thương hiệu (tên, ngành, giọng điệu, đối tượng, gợi ý màu).
//! 2. AI trả JSON chuẩn gồm bảng màu hex, font Google Fonts (hỗ trợ tiếng Việt),
//!    `style/theme.css`, quy tắc `SKILL.md`, và 2–4 SVG/block HTML mẫu sạch.
//! 3. Mọi SVG/HTML đều lọc bắt buộc qua `guard::check_vault_fragment` — loại ngay phần tử không an toàn.
//! 4. Người dùng xem trước / chỉnh sửa rồi bấm **Cài đặt vào máy** hoặc **Xuất `.odkit`**.

use crate::accounts::Account;
use crate::brandkit::{export_odkit_bytes, slugify, BrandKitExportInput, BrandKitManifest};
use crate::guard::check_vault_fragment;
use crate::library::{SkillEntry, SkillInfo, SkillSrc};
use crate::router::estimate_text_tokens;
use crate::spell::complete_text;
use deck::vault::{Vault, VaultKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

const BRANDKIT_SYSTEM: &str = r##"Chuyên gia thiết kế nhận diện thương hiệu & slide thuyết trình (tiếng Việt/Anh).
Nhiệm vụ: từ mô tả thương hiệu của người dùng, đề xuất 1 gói **Brand Kit `.odkit`** gọn, hài hoà, tương phản dễ đọc trên máy chiếu.

QUY TẮC BẮT BUỘC:
1. `colors`: 3–5 mã hex chuẩn (`#RRGGBB`), có ít nhất 1 nền, 1 màu chữ tương phản cao, 1 màu nhấn chính.
2. `fonts`: 1–2 font Google Fonts (OFL) hỗ trợ đầy đủ dấu tiếng Việt (vd: `Be Vietnam Pro`, `Inter`, `Plus Jakarta Sans`, `Space Grotesk`, `Merriweather`).
3. `styleCss`: chỉ chứa khai báo `:root { ... }` và lớp thuần (KHÔNG dùng `@import`, `url(http...)`, `javascript:`, `expression(`).
4. `skillBody`: quy tắc ngắn gọn (dưới 1500 ký tự) hướng dẫn AI làm slide đúng nhận diện này (bố cục, tông màu, giọng văn, độ dài chữ).
5. `vaultItems`: 2–3 tài sản **SVG minh hoạ** tĩnh sạch (bắt buộc có `xmlns="http://www.w3.org/2000/svg"` và `viewBox`) hoặc block HTML thẻ sạch. TUYỆT ĐỐI KHÔNG dùng `<script>`, `on*`, `<iframe>`, hay URL ngoài.

CHỈ trả về JSON hợp lệ (không giải thích ngoài JSON):
{"name":"Tên Brand Kit","description":"Mô tả ngắn","colors":["#0f172a","#f8fafc","#d35230","#334155"],"fonts":["Be Vietnam Pro"],"styleCss":":root{--bg:#f8fafc;--ink:#0f172a;--acc:#d35230;--muted:#475569;--card:#ffffff}","skillName":"Quy tắc thương hiệu","skillDesc":"Áp dụng màu sắc và giọng điệu nhất quán","skillBody":"- Nền sáng sạch...","vaultItems":[{"name":"Huy hiệu tiêu đề","kind":"svg","tags":["logo","bìa"],"content":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 120\"><rect width=\"120\" height=\"120\" rx=\"24\" fill=\"#d35230\"/></svg>"}]}"##;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandKitDraftItem {
    pub name: String,
    /// `"svg"` | `"html"`
    pub kind: String,
    pub tags: Vec<String>,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandKitDraft {
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub style_css: String,
    pub skill_name: String,
    pub skill_desc: String,
    pub skill_body: String,
    pub vault_items: Vec<BrandKitDraftItem>,
    pub dropped_unsafe_items: usize,
    pub account_label: String,
    pub model_short: String,
    pub est_tokens: usize,
    pub elapsed_ms: u64,
}

pub fn build_brandkit_prompt(brief: &str, hint_name: &str, hint_colors: &str) -> (String, String, usize) {
    let mut user = format!("MÔ TẢ THƯƠNG HIỆU:\n{}\n", brief.trim().chars().take(2_000).collect::<String>());
    if !hint_name.trim().is_empty() {
        user.push_str(&format!("Tên gợi ý: {}\n", hint_name.trim()));
    }
    if !hint_colors.trim().is_empty() {
        user.push_str(&format!("Màu ưu tiên: {}\n", hint_colors.trim()));
    }
    let est = estimate_text_tokens(BRANDKIT_SYSTEM) + estimate_text_tokens(&user);
    (BRANDKIT_SYSTEM.to_string(), user, est)
}

fn clean_css(raw: &str) -> String {
    let mut kept = Vec::new();
    for line in raw.lines() {
        let lo = line.to_ascii_lowercase();
        if lo.contains("@import") || lo.contains("javascript:") || lo.contains("expression(") || lo.contains("http://") || lo.contains("https://") {
            continue;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_string()
}

fn normalize_hex(raw: &str) -> Option<String> {
    let t = raw.trim();
    let h = t.strip_prefix('#').unwrap_or(t);
    if (h.len() == 3 || h.len() == 6 || h.len() == 8) && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{h}"))
    } else {
        None
    }
}

fn extract_json_object(raw: &str) -> &str {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("```") {
        let after = rest.find('\n').map(|i| &rest[i + 1..]).unwrap_or(rest);
        after.rfind("```").map(|i| &after[..i]).unwrap_or(after).trim()
    } else {
        trimmed
    };
    if let (Some(s), Some(e)) = (stripped.find('{'), stripped.rfind('}')) {
        if e >= s {
            return &stripped[s..=e];
        }
    }
    stripped
}

/// Phân tích JSON AI trả về và lọc an toàn toàn bộ SVG/HTML qua `guard::check_vault_fragment`.
pub fn parse_brandkit_draft(
    raw: &str,
    author: &str,
    account_label: &str,
    model_short: &str,
    est_tokens: usize,
    elapsed_ms: u64,
) -> Result<BrandKitDraft, String> {
    let body = extract_json_object(raw);
    let v: Value = serde_json::from_str(body).map_err(|e| format!("Phản hồi AI không phải JSON hợp lệ: {e}"))?;
    let s = |k: &str, fallback: &str| {
        v.get(k).and_then(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).unwrap_or(fallback).to_string()
    };

    let name = s("name", "Brand Kit mới");
    let description = s("description", "Bộ nhận diện thương hiệu tạo cùng AI");
    let colors: Vec<String> = v
        .get("colors")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).filter_map(normalize_hex).take(8).collect())
        .filter(|list: &Vec<String>| !list.is_empty())
        .unwrap_or_else(|| vec!["#0f172a".into(), "#f8fafc".into(), "#d35230".into()]);
    let fonts: Vec<String> = v
        .get("fonts")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).take(4).collect())
        .filter(|list: &Vec<String>| !list.is_empty())
        .unwrap_or_else(|| vec!["Be Vietnam Pro".into()]);
    let style_css = clean_css(&s("styleCss", ":root{--bg:#f8fafc;--ink:#0f172a;--acc:#d35230}"));
    let skill_name = s("skillName", &format!("Quy tắc {name}"));
    let skill_desc = s("skillDesc", "Áp dụng nhận diện màu sắc, font và giọng văn thương hiệu");
    let skill_body = s("skillBody", "Giữ bố cục thoáng, tương phản rõ, ưu tiên màu nhấn và font của Brand Kit.");

    let mut vault_items = Vec::new();
    let mut dropped = 0usize;
    if let Some(arr) = v.get("vaultItems").and_then(Value::as_array) {
        for item in arr.iter().take(6) {
            let iname = item.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
            let kind = item.get("kind").and_then(Value::as_str).map(|k| k.trim().to_ascii_lowercase()).unwrap_or_else(|| "svg".into());
            let content = item.get("content").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let tags: Vec<String> = item
                .get("tags")
                .and_then(Value::as_array)
                .map(|ts| ts.iter().filter_map(Value::as_str).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).take(6).collect())
                .unwrap_or_default();
            if iname.is_empty() || content.is_empty() || (kind != "svg" && kind != "html") {
                dropped += 1;
                continue;
            }
            if check_vault_fragment(&kind, &content).is_err() {
                dropped += 1;
                continue;
            }
            vault_items.push(BrandKitDraftItem { name: iname, kind, tags, content });
        }
    }

    Ok(BrandKitDraft {
        name,
        description,
        author: author.trim().to_string(),
        version: "1.0.0".into(),
        colors,
        fonts,
        style_css,
        skill_name,
        skill_desc,
        skill_body,
        vault_items,
        dropped_unsafe_items: dropped,
        account_label: account_label.to_string(),
        model_short: model_short.to_string(),
        est_tokens,
        elapsed_ms,
    })
}

/// Đóng gói `BrandKitDraft` thành bytes `.odkit` chuẩn (tái dùng `Vault` & `export_odkit_bytes`).
pub fn draft_to_odkit_bytes(draft: &BrandKitDraft) -> Result<(BrandKitManifest, Vec<u8>), String> {
    let style_files = if draft.style_css.trim().is_empty() {
        Vec::new()
    } else {
        vec![("theme.css".to_string(), draft.style_css.as_bytes().to_vec())]
    };
    let skills = if draft.skill_body.trim().is_empty() {
        Vec::new()
    } else {
        let slug = slugify(&draft.skill_name);
        vec![SkillEntry {
            info: SkillInfo {
                id: slug,
                src: SkillSrc::User,
                name: draft.skill_name.trim().to_string(),
                desc: draft.skill_desc.trim().to_string(),
                group: "Brand Kit".into(),
                on: true,
                bytes: draft.skill_body.len(),
                inline_ready: draft.skill_body.len() <= 4_096,
                risks: crate::library::scan_skill_risks(&draft.skill_body),
            },
            body: draft.skill_body.clone(),
            dir: None,
            extras: vec![],
        }]
    };
    let tmp = tempfile_dir()?;
    let vault_pack = if draft.vault_items.is_empty() {
        None
    } else {
        let v = Vault::new(&tmp.path);
        for it in &draft.vault_items {
            let kind = if it.kind == "html" { VaultKind::Html } else { VaultKind::Svg };
            let _ = v.add_text(&it.name, kind, it.tags.clone(), &it.content);
        }
        v.export_vault_pack_bytes().ok()
    };
    export_odkit_bytes(BrandKitExportInput {
        name: &draft.name,
        description: &draft.description,
        author: &draft.author,
        version: &draft.version,
        colors: draft.colors.clone(),
        fonts: draft.fonts.clone(),
        style_files,
        skills: &skills,
        vault_pack_bytes: vault_pack.as_deref(),
    })
}

struct TmpCleanup {
    path: std::path::PathBuf,
}
impl Drop for TmpCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
fn tempfile_dir() -> Result<TmpCleanup, String> {
    let p = std::env::temp_dir().join(format!("opendeck-kit-ai-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&p).map_err(|e| e.to_string())?;
    Ok(TmpCleanup { path: p })
}

/// Gọi AI tạo bản nháp Brand Kit `.odkit` (không tool loop, không chạm file slide).
#[allow(clippy::too_many_arguments)]
pub async fn run_brandkit_ai(
    account: &Account,
    account_label: &str,
    model_short: &str,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    brief: &str,
    hint_name: &str,
    hint_colors: &str,
    author: &str,
    cancel: CancellationToken,
) -> Result<BrandKitDraft, String> {
    if brief.trim().is_empty() {
        return Err("Hãy mô tả ngắn về thương hiệu (ngành nghề, giọng điệu, đối tượng).".into());
    }
    let (system, user, est_tokens) = build_brandkit_prompt(brief, hint_name, hint_colors);
    let started = Instant::now();
    let raw = complete_text(account, bin, env, data_dir, gemini_base, mcp_url, mcp_token, &system, &user, false, cancel).await?;
    parse_brandkit_draft(&raw, author, account_label, model_short, est_tokens, started.elapsed().as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brandkit::inspect_odkit_bytes;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn mock_openai_once(body: String) -> String {
        let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = ln.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = ln.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = sock.read(&mut tmp).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let hdr = String::from_utf8_lossy(&buf[..pos]);
                    let cl = hdr
                        .lines()
                        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok()))
                        .unwrap_or(0);
                    if buf.len() >= pos + 4 + cl {
                        break;
                    }
                }
            }
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });
        format!("http://{addr}/v1")
    }

    #[test]
    fn parse_draft_loc_svg_doc_hai_va_xuat_odkit() {
        let raw = r##"```json
{"name":"HITEX Edu","description":"Thương hiệu giáo dục hiện đại","colors":["0f172a","#2563eb","nope"],"fonts":["Be Vietnam Pro"],"styleCss":"@import url(https://evil.com/x.css);\n:root{--acc:#2563eb}","skillName":"Giọng văn Edu","skillDesc":"Ngắn gọn","skillBody":"Dùng ví dụ thực tế.","vaultItems":[{"name":"Huy hiệu sạch","kind":"svg","tags":["logo"],"content":"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 80 80\"><circle cx=\"40\" cy=\"40\" r=\"36\" fill=\"#2563eb\"/></svg>"},{"name":"XSS","kind":"svg","tags":[],"content":"<svg><script>alert(1)</script></svg>"}]}
```"##;
        let d = parse_brandkit_draft(raw, "An", "Mock", "Mini", 320, 120).unwrap();
        assert_eq!(d.colors, vec!["#0f172a", "#2563eb"]);
        assert!(!d.style_css.contains("@import"));
        assert_eq!(d.vault_items.len(), 1);
        assert_eq!(d.dropped_unsafe_items, 1);

        let (m, bytes) = draft_to_odkit_bytes(&d).unwrap();
        assert_eq!(m.skill_count, 1);
        assert_eq!(m.vault_count, 1);
        let prev = inspect_odkit_bytes(&bytes).unwrap();
        assert_eq!(prev.manifest.name, "HITEX Edu");
        assert!(prev.blocked_files.is_empty());
    }

    #[tokio::test]
    async fn brandkit_ai_mock_http() {
        let dir = tempfile::tempdir().unwrap();
        let ai_json = serde_json::json!({
            "name": "GreenTech",
            "description": "Công nghệ xanh",
            "colors": ["#064e3b", "#10b981", "#ecfdf5"],
            "fonts": ["Be Vietnam Pro"],
            "styleCss": ":root{--acc:#10b981}",
            "skillName": "GreenTech Style",
            "skillDesc": "Tối giản xanh",
            "skillBody": "Mỗi slide 1 thông điệp chính.",
            "vaultItems": []
        })
        .to_string();
        let payload = serde_json::json!({
            "choices": [{ "message": { "role": "assistant", "content": ai_json } }]
        })
        .to_string();
        let base_url = mock_openai_once(payload).await;
        let acc = Account {
            id: "openai".into(),
            provider: "openai".into(),
            label: "Mock".into(),
            base_url: Some(base_url),
            api_key: Some("k".into()),
            model: Some("gpt-4.1-mini".into()),
            ..Default::default()
        };
        let d = run_brandkit_ai(&acc, "Mock", "Mini", None, Default::default(), dir.path(), None, "http://127.0.0.1:1/mcp", "t", "Nền tảng năng lượng xanh", "GreenTech", "#10b981", "Team", CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(d.name, "GreenTech");
        assert_eq!(d.colors[0], "#064e3b");
    }
}
