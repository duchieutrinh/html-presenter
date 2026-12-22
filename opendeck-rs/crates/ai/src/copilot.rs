//! AI Co-pilot trên màn diễn giả (GĐ 2c): gom nhóm câu hỏi Q&A và gợi ý trả lời từ ghi chú diễn giả (`notes`).
//!
//! Nguyên tắc thiết kế:
//! - Chỉ chạy **thủ công** khi diễn giả bấm nút *Gợi ý Q&A (AI nhanh)* — tuyệt đối không tự gọi API nền.
//! - Tái sử dụng `spell::complete_text` với `disable_thinking = true` và `router::TaskTier::Fast` để tiết kiệm token & phản hồi nhanh.
//! - Chỉ bám vào `notes` và tiêu đề slide được gửi kèm — không bịa số liệu/thông tin ngoài ghi chú.
//! - Không chạm file bộ slide; hoàn toàn chỉ đọc.

use crate::accounts::Account;
use crate::router::estimate_text_tokens;
use crate::spell::complete_text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

pub const MAX_QA_ITEMS: usize = 40;
pub const MAX_QUESTION_CHARS: usize = 400;
pub const MAX_NOTE_CHARS_PER_SLIDE: usize = 600;
pub const MAX_TOTAL_NOTES_CHARS: usize = 9_000;

const COPILOT_SYSTEM: &str = r##"Trợ lý Co-pilot cho diễn giả đang trình bày trực tiếp (tiếng Việt/Anh).
Nhiệm vụ:
1. Gom nhóm các câu hỏi khán giả giống nhau hoặc cùng chủ đề (kể cả trộn tiếng Việt và tiếng Anh).
2. Với mỗi nhóm, soạn 1 câu trả lời gợi ý NGẮN GỌN (1–3 câu, văn nói tự nhiên để diễn giả đọc nhanh trên sân khấu).
3. CHỈ dựa vào danh sách ghi chú diễn giả (`notes`) và tiêu đề slide được cung cấp. TUYỆT ĐỐI KHÔNG bịa số liệu, cam kết hay sự kiện không có trong ghi chú.
4. Nếu ghi chú không có thông tin cho nhóm câu hỏi đó: đặt `"fromNotes": false`, `"relatedSlide": null`, và gợi ý cách trả lời thận trọng hoặc hẹn phản hồi sau.
5. Nếu ghi chú có thông tin: đặt `"fromNotes": true`, `"relatedSlide": <số_slide_1_indexed>`, và `"confidence": "high" | "medium"`.
6. Nếu câu hỏi có kèm ngữ cảnh `đang xem slide N`, hãy ưu tiên giải thích các đại từ mơ hồ ("slide này", "con số này", "bước trên"…) theo đúng tiêu đề và ghi chú của slide N.

CHỈ trả về JSON hợp lệ (không giải thích ngoài JSON):
{"clusters":[{"topic":"Tên chủ đề ngắn","questionIds":["q1"],"representative":"Câu hỏi đại diện súc tích","suggestedAnswer":"Câu trả lời ngắn dựa trên ghi chú","relatedSlide":2,"fromNotes":true,"confidence":"high"}]}"##;

/// 1 câu hỏi khán giả đầu vào cho Co-pilot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaInput {
    pub id: String,
    pub author: String,
    pub text: String,
    /// Số slide (1-indexed) người hỏi đang xem lúc gửi câu hỏi (ngữ cảnh nội bộ cho AI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slide: Option<usize>,
}

/// Ghi chú + tiêu đề của 1 slide (1-indexed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideNote {
    pub slide: usize,
    pub title: String,
    pub notes: String,
}

/// 1 nhóm câu hỏi đã gom cùng câu trả lời gợi ý từ ghi chú.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QaCluster {
    pub topic: String,
    pub question_ids: Vec<String>,
    pub representative: String,
    pub count: usize,
    pub suggested_answer: String,
    pub related_slide: Option<usize>,
    pub from_notes: bool,
    pub confidence: String,
}

/// Kết quả 1 lượt chạy Co-pilot gợi ý Q&A.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopilotResult {
    pub clusters: Vec<QaCluster>,
    pub account_label: String,
    pub model_short: String,
    pub est_tokens: usize,
    pub elapsed_ms: u64,
    pub total_questions: usize,
    pub unanswered_only: bool,
}

fn clip_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Dựng `(system, user, est_tokens)` gọn nhẹ cho lượt gọi Co-pilot.
pub fn build_copilot_prompt(qa: &[QaInput], notes: &[SlideNote]) -> (String, String, usize) {
    let mut user = String::from("CÂU HỎI KHÁN GIẢ:\n");
    let slice_start = qa.len().saturating_sub(MAX_QA_ITEMS);
    for q in &qa[slice_start..] {
        let who = if q.author.trim().is_empty() { "Ẩn danh" } else { q.author.trim() };
        let body = clip_chars(&q.text, MAX_QUESTION_CHARS).replace('\n', " ");
        let ctx = match q.slide {
            Some(n) if n >= 1 => format!(" · đang xem slide {n}"),
            _ => String::new(),
        };
        user.push_str(&format!("- [{}] ({who}{ctx}): {body}\n", q.id));
    }

    user.push_str("\nGHI CHÚ DIỄN GIẢ & TIÊU ĐỀ SLIDE:\n");
    let mut used_chars = 0usize;
    let mut kept_notes = 0usize;
    for n in notes {
        let title = n.title.trim();
        let body = n.notes.trim();
        if title.is_empty() && body.is_empty() {
            continue;
        }
        let mut line = if title.is_empty() {
            format!("# S{}\n", n.slide)
        } else {
            format!("# S{} {}\n", n.slide, clip_chars(title, 120).replace('\n', " "))
        };
        if !body.is_empty() {
            line.push_str(&clip_chars(body, MAX_NOTE_CHARS_PER_SLIDE));
            line.push('\n');
        }
        let len = line.chars().count();
        if used_chars + len > MAX_TOTAL_NOTES_CHARS && kept_notes > 0 {
            user.push_str("…(đã rút gọn phần ghi chú cuối để tiết kiệm token)\n");
            break;
        }
        user.push_str(&line);
        used_chars += len;
        kept_notes += 1;
    }
    if kept_notes == 0 {
        user.push_str("(Bộ slide này chưa có ghi chú diễn giả.)\n");
    }

    let est_tokens = estimate_text_tokens(COPILOT_SYSTEM) + estimate_text_tokens(&user);
    (COPILOT_SYSTEM.to_string(), user, est_tokens)
}

fn extract_json_slice(raw: &str) -> &str {
    let trimmed = raw.trim();
    let stripped = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|i| &rest[i + 1..]).unwrap_or(rest);
        after_lang.rfind("```").map(|i| &after_lang[..i]).unwrap_or(after_lang).trim()
    } else {
        trimmed
    };
    if let (Some(s), Some(e)) = (stripped.find('{'), stripped.rfind('}')) {
        if e >= s {
            if let Some(arr_s) = stripped.find('[') {
                if arr_s < s {
                    if let Some(arr_e) = stripped.rfind(']') {
                        if arr_e >= arr_s {
                            return &stripped[arr_s..=arr_e];
                        }
                    }
                }
            }
            return &stripped[s..=e];
        }
    }
    if let (Some(s), Some(e)) = (stripped.find('['), stripped.rfind(']')) {
        if e >= s {
            return &stripped[s..=e];
        }
    }
    stripped
}

/// Phân tích phản hồi JSON của Co-pilot, loại bỏ ID không tồn tại/trùng và chặn `relatedSlide` vượt số slide.
pub fn parse_copilot_json(raw: &str, qa: &[QaInput], total_slides: usize) -> Result<Vec<QaCluster>, String> {
    let body = extract_json_slice(raw);
    let val: Value = serde_json::from_str(body).map_err(|e| format!("Phản hồi AI không phải JSON hợp lệ: {e}"))?;
    let arr = match val {
        Value::Array(items) => items,
        Value::Object(mut obj) => obj
            .remove("clusters")
            .and_then(|v| match v {
                Value::Array(items) => Some(items),
                _ => None,
            })
            .ok_or("JSON trả về thiếu trường `clusters`.")?,
        _ => return Err("JSON trả về không đúng định dạng nhóm câu hỏi.".into()),
    };

    let valid_ids: HashSet<&str> = qa.iter().map(|q| q.id.as_str()).collect();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();

    for item in arr {
        let topic = item
            .get("topic")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Chủ đề chung")
            .to_string();

        let mut qids = Vec::new();
        if let Some(list) = item.get("questionIds").or_else(|| item.get("question_ids")).and_then(Value::as_array) {
            for v in list {
                if let Some(id) = v.as_str().map(str::trim) {
                    if valid_ids.contains(id) && seen_ids.insert(id.to_string()) {
                        qids.push(id.to_string());
                    }
                }
            }
        }

        let representative = item
            .get("representative")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                qids.first()
                    .and_then(|id| qa.iter().find(|q| &q.id == id))
                    .map(|q| q.text.clone())
            })
            .unwrap_or_else(|| topic.clone());

        let related_slide = item
            .get("relatedSlide")
            .or_else(|| item.get("related_slide"))
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .filter(|&n| n >= 1 && (total_slides == 0 || n <= total_slides));

        let from_notes = item.get("fromNotes").or_else(|| item.get("from_notes")).and_then(Value::as_bool).unwrap_or(related_slide.is_some())
            && related_slide.is_some();

        let suggested_raw = item
            .get("suggestedAnswer")
            .or_else(|| item.get("suggested_answer"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let suggested_answer = if suggested_raw.is_empty() {
            if from_notes {
                "Xem lại ghi chú ở slide liên quan để trả lời ngắn gọn.".to_string()
            } else {
                "Không thấy thông tin trực tiếp trong ghi chú — gợi ý trả lời thận trọng hoặc hẹn phản hồi sau.".to_string()
            }
        } else {
            suggested_raw.to_string()
        };

        let confidence = match item.get("confidence").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("high") => "high".to_string(),
            Some("low") => "low".to_string(),
            _ => if from_notes { "medium".to_string() } else { "low".to_string() },
        };

        // Bỏ qua nhóm rỗng vô nghĩa khi AI trả ID sai hoàn toàn và đầu vào có câu hỏi
        if qids.is_empty() && !qa.is_empty() && suggested_raw.is_empty() {
            continue;
        }
        let count = qids.len();
        out.push(QaCluster {
            topic,
            question_ids: qids,
            representative,
            count,
            suggested_answer,
            related_slide,
            from_notes,
            confidence,
        });
    }

    // Sắp xếp nhóm nhiều câu hỏi nhất lên đầu
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| b.from_notes.cmp(&a.from_notes)));
    Ok(out)
}

/// Gọi AI nhanh (không tool loop, `disable_thinking = true`) để gom nhóm Q&A và gợi ý trả lời từ ghi chú.
#[allow(clippy::too_many_arguments)]
pub async fn run_copilot(
    account: &Account,
    account_label: &str,
    model_short: &str,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    qa: &[QaInput],
    notes: &[SlideNote],
    unanswered_only: bool,
    cancel: CancellationToken,
) -> Result<CopilotResult, String> {
    if qa.is_empty() {
        return Err("Chưa có câu hỏi nào từ khán giả để gợi ý.".into());
    }
    let total_slides = notes.iter().map(|n| n.slide).max().unwrap_or(0);
    let (system, user, est_tokens) = build_copilot_prompt(qa, notes);
    let started = Instant::now();
    let raw = complete_text(account, bin, env, data_dir, gemini_base, mcp_url, mcp_token, &system, &user, true, cancel).await?;
    let clusters = parse_copilot_json(&raw, qa, total_slides)?;
    Ok(CopilotResult {
        clusters,
        account_label: account_label.to_string(),
        model_short: model_short.to_string(),
        est_tokens,
        elapsed_ms: started.elapsed().as_millis() as u64,
        total_questions: qa.len(),
        unanswered_only,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn build_copilot_prompt_gon_va_bo_qua_note_rong() {
        let qa = vec![
            QaInput { id: "q1".into(), author: "Lan".into(), text: "Giá gói doanh nghiệp bao nhiêu?".into(), slide: Some(3) },
            QaInput { id: "q2".into(), author: "".into(), text: "Pricing for enterprise?".into(), slide: None },
        ];
        let notes = vec![
            SlideNote { slide: 1, title: "".into(), notes: "   ".into() },
            SlideNote { slide: 3, title: "Bảng giá".into(), notes: "Gói doanh nghiệp 200k/người/tháng.".into() },
        ];
        let (sys, user, est) = build_copilot_prompt(&qa, &notes);
        assert!(sys.contains("fromNotes"));
        assert!(user.contains("[q1] (Lan · đang xem slide 3):"));
        assert!(user.contains("[q2] (Ẩn danh):"));
        assert!(!user.contains("# S1"));
        assert!(user.contains("# S3 Bảng giá"));
        assert!(est > 50);
    }

    #[test]
    fn parse_copilot_json_loc_id_va_gioi_han_slide() {
        let qa = vec![
            QaInput { id: "q1".into(), author: "A".into(), text: "Hỏi giá".into(), slide: Some(3) },
            QaInput { id: "q2".into(), author: "B".into(), text: "Hỏi giá?".into(), slide: Some(3) },
            QaInput { id: "q3".into(), author: "C".into(), text: "Có hỗ trợ offline không?".into(), slide: None },
        ];
        let raw = r##"```json
{"clusters":[
  {"topic":"Offline","questionIds":["q3","khong-ton-tai"],"representative":"Có offline không?","suggestedAnswer":"Chưa nêu","relatedSlide":99,"fromNotes":true,"confidence":"high"},
  {"topic":"Chi phí","questionIds":["q1","q2","q1"],"representative":"Giá bao nhiêu?","suggestedAnswer":"200k/người/tháng theo ghi chú slide 3.","relatedSlide":3,"fromNotes":true,"confidence":"high"}
]}
```"##;
        let clusters = parse_copilot_json(raw, &qa, 5).unwrap();
        assert_eq!(clusters.len(), 2);
        // Nhóm Chi phí nhiều câu hơn → đứng đầu
        assert_eq!(clusters[0].topic, "Chi phí");
        assert_eq!(clusters[0].count, 2);
        assert_eq!(clusters[0].question_ids, vec!["q1", "q2"]);
        assert_eq!(clusters[0].related_slide, Some(3));
        assert!(clusters[0].from_notes);
        // Slide 99 vượt tổng 5 slide → ép về None và from_notes = false
        assert_eq!(clusters[1].topic, "Offline");
        assert_eq!(clusters[1].count, 1);
        assert_eq!(clusters[1].question_ids, vec!["q3"]);
        assert_eq!(clusters[1].related_slide, None);
        assert!(!clusters[1].from_notes);
    }

    #[tokio::test]
    async fn copilot_mock_http_khong_cham_file_deck() {
        let dir = tempfile::tempdir().unwrap();
        let slide = dir.path().join("01.html");
        std::fs::write(&slide, "<h1>Gốc</h1>").unwrap();

        let ai_json = serde_json::json!({
            "clusters": [{
                "topic": "Bảo mật",
                "questionIds": ["q1", "q2"],
                "representative": "Dữ liệu lưu ở đâu?",
                "suggestedAnswer": "Dữ liệu chạy hoàn toàn cục bộ trên máy diễn giả.",
                "relatedSlide": 2,
                "fromNotes": true,
                "confidence": "high"
            }]
        })
        .to_string();
        let payload = serde_json::json!({
            "choices": [{
                "message": { "role": "assistant", "content": ai_json }
            }]
        })
        .to_string();
        let base_url = mock_openai_once(payload).await;
        let acc = Account {
            id: "openai".into(),
            provider: "openai".into(),
            label: "Mock".into(),
            base_url: Some(base_url),
            api_key: Some("test-key".into()),
            model: Some("gpt-4.1-mini".into()),
            ..Default::default()
        };
        let qa = vec![
            QaInput { id: "q1".into(), author: "Lan".into(), text: "Dữ liệu có gửi lên mây không?".into(), slide: Some(2) },
            QaInput { id: "q2".into(), author: "Minh".into(), text: "Privacy & local storage?".into(), slide: Some(2) },
        ];
        let notes = vec![SlideNote { slide: 2, title: "Bảo mật".into(), notes: "Chạy hoàn toàn cục bộ, offline.".into() }];
        let res = run_copilot(&acc, "Mock (gpt-4.1-mini)", "Mini", None, Default::default(), dir.path(), None, "http://127.0.0.1:1/mcp", "tok", &qa, &notes, true, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(res.clusters.len(), 1);
        assert_eq!(res.clusters[0].count, 2);
        assert_eq!(res.clusters[0].related_slide, Some(2));
        assert_eq!(std::fs::read_to_string(&slide).unwrap(), "<h1>Gốc</h1>");
    }
}
