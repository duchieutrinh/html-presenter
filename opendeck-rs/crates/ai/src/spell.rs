//! Rà soát chính tả tiết kiệm token (Tầng 0 offline + Tầng 1 AI batch JSON + áp dụng xác định).
//! Dùng chung `edit::spell` cho cả agent tool (`read_deck_text` / `patch_deck_text`) lẫn hộp thoại Diff/Staging.

use crate::accounts::Account;
use crate::deckops::{read_window_vars, DeckOps, DeckSource, DeckView, Touch};
use crate::run::{run_agent, AgentEvent, AgentRun};
use crate::util::{hash, mkdir_private, write_private};
use edit::spell::{apply_text_patches, check_offline, compact_lines, extract_slide_text, SlideText, TextIssue, TextPatch, TextScope};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const BATCH_SLIDES: usize = 8;
pub const REQUEST_TIMEOUT_SECS: u64 = 60;

/// Cấp độ rà soát bằng AI:
/// - `Spell`: nhanh (`thinkingBudget: 0`), tập trung chính tả/dấu câu/tên riêng.
/// - `DeepLogic`: sâu hơn (`thinkingBudget: 4096`), kiểm thêm mạch bài, trùng ý, mâu thuẫn số liệu/quy trình, thiếu nguồn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewDepth {
    #[default]
    Spell,
    DeepLogic,
}

const SPELL_SYSTEM: &str = r#"Biên tập viên chính tả tiếng Việt/Anh. Đầu vào dạng dòng `# S<số_slide>` rồi `<blockId>|<nội_dung>` (tiền tố t=tiêu đề, b=nội dung, n=ghi chú).
CHỈ trả về mảng JSON (không giải thích ngoài JSON):
[{"slide":1,"blockId":"b1","scope":"body","kind":"spell","find":"đoạn cũ","replace":"đoạn mới","reason":"lý do ngắn"}]
Quy tắc: `scope` là "title" (t*), "body" (b*), hoặc "notes" (n*). `find` phải xuất hiện đúng 1 lần trong khối (cảnh báo không tự sửa thì `replace: null`). KHÔNG coi từ láy/từ ghép lặp âm tiếng Việt ("song song", "từ từ", "đều đều", "luôn luôn"…) là lỗi. KHÔNG bịa lỗi hay đổi số liệu. Không có lỗi trả `[]`."#;

const DEEP_LOGIC_SYSTEM: &str = r#"Cố vấn biên tập & logic trình bày tiếng Việt/Anh. Đầu vào dạng `# S<số_slide>` rồi `<blockId>|<nội_dung>` (t=tiêu đề, b=nội dung, n=ghi chú).
Kiểm tra TOÀN DIỆN cả 2 nhóm:
1. Chính tả, dấu câu, tên riêng/thuật ngữ không thống nhất (`kind: "spell"` hoặc `"consistency"`).
2. Logic trình bày (`kind: "logic"`): mạch câu chuyện giữa các tiêu đề, slide trùng ý, ghi chú lệch thông điệp slide, thiếu số liệu/nguồn dẫn chứng, câu tiêu đề mơ hồ chưa nêu kết luận, mâu thuẫn số liệu/thứ tự bước.

CHỈ trả về mảng JSON (không giải thích ngoài JSON):
[{"slide":1,"blockId":"b1","scope":"body","kind":"logic","find":"đoạn gốc ngắn gọn","replace":null,"reason":"nhận xét súc tích và gợi ý cải thiện"}]
Quy tắc:
- Với `kind: "logic"` hoặc thay đổi quan điểm/số liệu: LUÔN đặt `"replace": null` (chỉ đề xuất để người dùng tự quyết).
- Chỉ dùng `"replace": "..."` cho lỗi chính tả/dấu câu/tên gọi sai rõ ràng.
- `find` phải xuất hiện đúng 1 lần trong `blockId` tương ứng. Không coi từ láy tiếng Việt (`song song`, `từ từ`, `đều đều`…) là lỗi. Không có phát hiện trả `[]`."#;

/// Đọc dải slide kiểu `"1-5, 8, 12-14"` → tập số slide hợp lệ trong `1..=total`.
pub fn parse_slide_selection(input: &str, total: usize) -> Vec<usize> {
    let mut out = std::collections::BTreeSet::new();
    for part in input.split([',', ';', ' ']) {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-').or_else(|| p.split_once('–')) {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
                for n in lo.max(1)..=hi.min(total) {
                    out.insert(n);
                }
            }
        } else if let Ok(n) = p.parse::<usize>() {
            if n >= 1 && n <= total {
                out.insert(n);
            }
        }
    }
    out.into_iter().collect()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub applied: usize,
    pub skipped: Vec<String>,
    pub changed_slides: Vec<usize>,
}

/// Kết quả rà soát chính tả lưu theo từng bộ slide (`<dataDir>/spell/<sha1>.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpellCache {
    pub deck_key: String,
    pub scanned_at_ms: i64,
    pub hashes: HashMap<usize, String>,
    pub issues: Vec<TextIssue>,
    pub checked: Vec<bool>,
    pub status: String,
    pub ai_ran: bool,
    pub est_tokens: usize,
    pub saved_pct: usize,
}

fn spell_cache_file(data_dir: &Path, deck_key: &str) -> std::path::PathBuf {
    let h = sha1_smol::Sha1::from(deck_key).digest().to_string();
    data_dir.join("spell").join(format!("{}.json", &h[..16]))
}

pub fn load_spell_cache(data_dir: &Path, deck_key: &str) -> Option<SpellCache> {
    if deck_key.is_empty() {
        return None;
    }
    let raw = std::fs::read_to_string(spell_cache_file(data_dir, deck_key)).ok()?;
    let c: SpellCache = serde_json::from_str(&raw).ok()?;
    (c.deck_key == deck_key).then_some(c)
}

pub fn save_spell_cache(data_dir: &Path, cache: &SpellCache) -> Result<(), String> {
    if cache.deck_key.is_empty() {
        return Ok(());
    }
    let f = spell_cache_file(data_dir, &cache.deck_key);
    if let Some(p) = f.parent() {
        mkdir_private(p).map_err(|e| e.to_string())?;
    }
    let tmp = f.with_extension("json.tmp");
    let bytes = serde_json::to_vec(cache).map_err(|e| e.to_string())?;
    write_private(&tmp, &bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &f).map_err(|e| e.to_string())
}

/// Đọc `(raw_meta_title, raw_meta_notes)` gốc từ `deck.json` hoặc `assets/config.js` theo từng slide.
pub fn raw_slide_meta(d: &DeckView) -> Vec<(Option<String>, Option<String>)> {
    let raw: Vec<Value> = match d.source {
        DeckSource::DeckJson => std::fs::read_to_string(d.root.join("deck.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|j| j.get("slides").and_then(Value::as_array).cloned())
            .unwrap_or_default(),
        DeckSource::ConfigJs => std::fs::read_to_string(d.root.join("assets/config.js"))
            .ok()
            .and_then(|c| read_window_vars(&c).ok())
            .and_then(|cfg| cfg.get("SLIDES").and_then(Value::as_array).cloned())
            .unwrap_or_default(),
    };
    (0..d.slides.len())
        .map(|i| {
            let item = raw.get(i);
            let title = item.and_then(|v| v.get("title")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let notes = item.and_then(|v| v.get("notes")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            (title, notes)
        })
        .collect()
}

/// Trích xuất `Vec<SlideText>` cho toàn bộ bộ slide (hoặc tập slide 1-indexed được lọc).
pub fn extract_deck_texts(ops: &dyn DeckOps, filter: Option<&[usize]>) -> Result<Vec<SlideText>, String> {
    let d = ops.deck().ok_or("Chưa mở bộ slide nào.")?;
    let meta = raw_slide_meta(&d);
    let mut out = Vec::new();
    for (i, s) in d.slides.iter().enumerate() {
        let num = i + 1;
        if let Some(f) = filter {
            if !f.is_empty() && !f.contains(&num) {
                continue;
            }
        }
        let abs = ops.abs(&s.file)?;
        let html = std::fs::read_to_string(&abs).map_err(|e| format!("Slide {num}: {e}"))?;
        let (mt, mn) = meta.get(i).cloned().unwrap_or((None, None));
        out.push(extract_slide_text(num, &s.file, &html, mt.as_deref(), mn.as_deref()));
    }
    Ok(out)
}

/// Chạy kiểm tra Tầng 0 offline (0 token, tức thì trên mọi cấu hình máy).
pub fn review_offline(ops: &dyn DeckOps) -> Result<(Vec<SlideText>, Vec<TextIssue>), String> {
    let slides = extract_deck_texts(ops, None)?;
    let issues = check_offline(&slides);
    Ok((slides, issues))
}

/// Ước tính token nhanh offline (tiếng Việt ≈ 3 ký tự/token, JSON ≈ 3.6 ký tự/token).
pub fn estimate_tokens_text(text: &str) -> usize {
    let chars = text.chars().count();
    ((chars as f64) / 3.0).ceil() as usize
}

/// Ước tính token theo định dạng siêu gọn `id|text`.
pub fn estimate_review_tokens(slides: &[SlideText]) -> usize {
    estimate_review_tokens_depth(slides, ReviewDepth::Spell)
}

pub fn estimate_review_tokens_depth(slides: &[SlideText], depth: ReviewDepth) -> usize {
    let payload = compact_lines(slides);
    let (sys, batch_sz) = match depth {
        ReviewDepth::Spell => (SPELL_SYSTEM, BATCH_SLIDES),
        ReviewDepth::DeepLogic => (DEEP_LOGIC_SYSTEM, 12),
    };
    let batches = slides.len().div_ceil(batch_sz).max(1);
    estimate_tokens_text(&payload) + batches * estimate_tokens_text(sys)
}

/// Phần trăm dung lượng HTML/CSS/SVG/comment đã được lọc bỏ.
pub fn saved_percent(slides: &[SlideText]) -> usize {
    let raw: usize = slides.iter().map(|s| s.raw_bytes).sum();
    if raw == 0 {
        return 0;
    }
    let kept = compact_lines(slides).len();
    if kept >= raw { 0 } else { (((raw - kept) as f64 / raw as f64) * 100.0).round() as usize }
}

/// Áp dụng danh sách patch `(slide, block_id, find, replace)` có kiểm tra hash chống ghi đè mù.
/// Hỗ trợ cả `t1`/`n0` (cập nhật `deck.json`/`config.js` qua `slide_meta`) và `t2`/`b*`/`n*` (vá byte-exact HTML).
pub fn apply_deck_patches(
    ops: &dyn DeckOps,
    patches: &[(usize, TextPatch)],
    expected_hashes: Option<&HashMap<usize, String>>,
    touch: Touch,
) -> Result<ApplyReport, String> {
    let d = ops.deck().ok_or("Chưa mở bộ slide nào.")?;
    let meta = raw_slide_meta(&d);
    let mut by_slide: HashMap<usize, Vec<&TextPatch>> = HashMap::new();
    for (slide, p) in patches {
        by_slide.entry(*slide).or_default().push(p);
    }
    let mut order: Vec<usize> = by_slide.keys().copied().collect();
    order.sort();

    let mut report = ApplyReport::default();
    for slide_num in order {
        let Some(idx) = slide_num.checked_sub(1).filter(|&i| i < d.slides.len()) else {
            report.skipped.push(format!("Không có slide {slide_num}"));
            continue;
        };
        let s = &d.slides[idx];
        let abs = ops.abs(&s.file)?;
        let html = std::fs::read_to_string(&abs).map_err(|e| format!("Slide {slide_num}: {e}"))?;
        let cur_hash = hash(&html);
        if let Some(exp) = expected_hashes.and_then(|m| m.get(&slide_num)) {
            if exp != &cur_hash {
                report.skipped.push(format!("Slide {slide_num} đã thay đổi sau khi quét — bỏ qua để tránh ghi đè."));
                continue;
            }
        }
        let (mut mt, mut mn) = meta.get(idx).cloned().unwrap_or((None, None));
        let list = &by_slide[&slide_num];
        let mut html_patches = Vec::new();
        let mut meta_upd = Map::new();
        let mut slide_changed = false;

        for p in list {
            if p.block_id == "t1" {
                if let Some(cur) = mt.clone() {
                    let count = cur.matches(&p.find).count();
                    if count == 1 && !p.find.is_empty() {
                        let next = cur.replacen(&p.find, &p.replace, 1);
                        meta_upd.insert("title".into(), Value::String(next.clone()));
                        mt = Some(next);
                        report.applied += 1;
                        slide_changed = true;
                    } else {
                        report.skipped.push(format!("Slide {slide_num} (title): \"{}\" xuất hiện {count} lần", p.find));
                    }
                } else {
                    report.skipped.push(format!("Slide {slide_num}: không có metadata title (t1)"));
                }
            } else if p.block_id == "n0" {
                if let Some(cur) = mn.clone() {
                    let count = cur.matches(&p.find).count();
                    if count == 1 && !p.find.is_empty() {
                        let next = cur.replacen(&p.find, &p.replace, 1);
                        meta_upd.insert("notes".into(), Value::String(next.clone()));
                        mn = Some(next);
                        report.applied += 1;
                        slide_changed = true;
                    } else {
                        report.skipped.push(format!("Slide {slide_num} (notes): \"{}\" xuất hiện {count} lần", p.find));
                    }
                } else {
                    report.skipped.push(format!("Slide {slide_num}: không có metadata notes (n0)"));
                }
            } else {
                html_patches.push((*p).clone());
            }
        }

        if !html_patches.is_empty() {
            let (new_html, n_ok, skip) = apply_text_patches(&html, meta.get(idx).and_then(|x| x.0.as_deref()), &html_patches);
            report.skipped.extend(skip.into_iter().map(|e| format!("Slide {slide_num}: {e}")));
            if n_ok > 0 && new_html != html {
                ops.write_source(&s.file, &new_html, &cur_hash, touch)?;
                report.applied += n_ok;
                slide_changed = true;
            }
        }
        if !meta_upd.is_empty() {
            ops.slide_meta(idx, &meta_upd, touch)?;
        }
        if slide_changed {
            report.changed_slides.push(slide_num);
        }
    }
    if !report.changed_slides.is_empty() {
        ops.reload();
    }
    Ok(report)
}

/// Bóc mảng JSON từ phản hồi của AI (chấp nhận cả code block ```json ... ```).
pub fn parse_ai_issues(raw: &str, source_label: &str) -> Result<Vec<TextIssue>, String> {
    let trimmed = raw.trim();
    let body = if let Some(start) = trimmed.find('[') {
        if let Some(end) = trimmed.rfind(']') {
            if end >= start { &trimmed[start..=end] } else { trimmed }
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let arr: Vec<Value> = serde_json::from_str(body).map_err(|e| format!("Phản hồi AI không phải JSON hợp lệ: {e}"))?;
    let mut out = Vec::new();
    for item in arr {
        let Some(slide) = item.get("slide").and_then(Value::as_u64).filter(|&n| n >= 1) else { continue };
        let Some(block_id) = item.get("blockId").or_else(|| item.get("block_id")).and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
        let Some(find) = item.get("find").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
        let replace = item.get("replace").and_then(Value::as_str).map(str::to_string).filter(|r| r != find);
        let scope = match item.get("scope").and_then(Value::as_str).unwrap_or("body") {
            "title" => TextScope::Title,
            "notes" => TextScope::Notes,
            _ => TextScope::Body,
        };
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("spell").to_string();
        let reason = item.get("reason").and_then(Value::as_str).unwrap_or("Đề xuất chỉnh sửa").to_string();
        out.push(TextIssue {
            slide: slide as usize,
            block_id: block_id.to_string(),
            scope,
            kind,
            find: find.to_string(),
            replace,
            reason,
            source: source_label.to_string(),
        });
    }
    Ok(out)
}

/// Gọi AI hoàn tất 1 lượt không tool loop (dùng chung cho rà soát chính tả, Co-pilot, tóm tắt...).
#[allow(clippy::too_many_arguments)]
pub async fn complete_text(
    account: &Account,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    system: &str,
    user: &str,
    disable_thinking: bool,
    cancel: CancellationToken,
) -> Result<String, String> {
    if account.provider == "gemini" {
        return crate::gemini::complete_gemini_json(account, system, user, gemini_base, REQUEST_TIMEOUT_SECS, disable_thinking, &cancel).await;
    }
    let cwd = data_dir.join("sandbox");
    let _ = mkdir_private(&cwd);
    let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let to_flag = timed_out.clone();
    let c2 = cancel.clone();
    let timer = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(REQUEST_TIMEOUT_SECS)).await;
        to_flag.store(true, std::sync::atomic::Ordering::Relaxed);
        c2.cancel();
    });
    let mut out = String::new();
    let err = run_agent(
        AgentRun {
            account,
            bin,
            env,
            cwd: &cwd,
            message: user,
            system,
            mcp_url,
            token: mcp_token,
            tools: &[],
            call_tool: None,
            gemini_base: gemini_base.map(str::to_string),
            cancel,
        },
        &mut |ev| {
            if let AgentEvent::Text { text } = ev {
                out.push_str(&text);
            }
        },
    )
    .await;
    timer.abort();
    if timed_out.load(std::sync::atomic::Ordering::Relaxed) {
        let model = account.model.as_deref().filter(|m| !m.is_empty()).unwrap_or(account.provider().label);
        return Err(format!("AI ({model}) quá thời gian chờ {REQUEST_TIMEOUT_SECS}s. Hãy thử đổi sang model nhanh hơn."));
    }
    if let Some(e) = err {
        return Err(e);
    }
    if out.trim().is_empty() {
        return Err("AI không trả về nội dung.".into());
    }
    Ok(out)
}

/// Rà soát Tầng 1 bằng AI: tách lô `BATCH_SLIDES` slide/lượt để tránh tràn output limit.
#[allow(clippy::too_many_arguments)]
pub async fn review_slides_ai(
    account: &Account,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    slides: &[SlideText],
    depth: ReviewDepth,
    cancel: CancellationToken,
) -> Result<Vec<TextIssue>, String> {
    if slides.is_empty() {
        return Ok(Vec::new());
    }
    let source_label = {
        let l = account.label.trim();
        if l.is_empty() { account.provider().label.to_string() } else { l.to_string() }
    };
    let (sys, batch_sz, disable_thinking) = match depth {
        ReviewDepth::Spell => (SPELL_SYSTEM, BATCH_SLIDES, true),
        ReviewDepth::DeepLogic => (DEEP_LOGIC_SYSTEM, 12, false),
    };
    let mut all = Vec::new();
    for chunk in slides.chunks(batch_sz) {
        if cancel.is_cancelled() {
            return Err("Đã dừng rà soát.".into());
        }
        let user = format!("Rà soát các dòng sau (chỉ trả mảng JSON):\n{}", compact_lines(chunk));
        let raw = complete_text(account, bin.clone(), env.clone(), data_dir, gemini_base, mcp_url, mcp_token, sys, &user, disable_thinking, cancel.clone()).await?;
        all.extend(parse_ai_issues(&raw, &source_label)?);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ai_json_chap_nhan_markdown_fence() {
        let raw = "```json\n[{\"slide\":1,\"blockId\":\"t1\",\"scope\":\"title\",\"kind\":\"spell\",\"find\":\"Bao cao\",\"replace\":\"Báo cáo\",\"reason\":\"Thiếu dấu\"},{\"slide\":2,\"blockId\":\"b1\",\"find\":\"giống\",\"replace\":\"giống\"}]\n```";
        let list = parse_ai_issues(raw, "Flash").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].scope, TextScope::Title);
        assert_eq!(list[0].replace.as_deref(), Some("Báo cáo"));
        assert_eq!(list[1].replace, None);
        assert_eq!(list[0].source, "Flash");
    }

    #[test]
    fn cache_luu_va_nap_lai_theo_deck_key() {
        let dir = tempfile::tempdir().unwrap();
        let mut hashes = HashMap::new();
        hashes.insert(1, "abc".into());
        let c = SpellCache {
            deck_key: "deck-demo".into(),
            scanned_at_ms: 123456,
            hashes,
            issues: vec![TextIssue {
                slide: 1,
                block_id: "b1".into(),
                scope: TextScope::Body,
                kind: "spell".into(),
                find: "loi".into(),
                replace: Some("lỗi".into()),
                reason: "Thiếu dấu".into(),
                source: "Flash".into(),
            }],
            checked: vec![true],
            status: "ok".into(),
            ai_ran: true,
            est_tokens: 420,
            saved_pct: 92,
        };
        save_spell_cache(dir.path(), &c).unwrap();
        let loaded = load_spell_cache(dir.path(), "deck-demo").unwrap();
        assert_eq!(loaded.issues.len(), 1);
        assert_eq!(loaded.hashes.get(&1).map(String::as_str), Some("abc"));
        assert!(load_spell_cache(dir.path(), "other-deck").is_none());
    }

    #[test]
    fn doc_dai_chon_nhieu_slide() {
        assert_eq!(parse_slide_selection("1-3, 8, 12-10, 99, 0", 15), vec![1, 2, 3, 8, 10, 11, 12]);
        assert_eq!(parse_slide_selection("5", 10), vec![5]);
        assert!(parse_slide_selection("abc", 10).is_empty());
    }
}

