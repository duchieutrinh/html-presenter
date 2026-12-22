//! Skill Sandbox / Eval: chạy thử 1 kỹ năng trên bản sao TRONG RAM của 1 slide mẫu.
//! Không chạm file gốc trên đĩa, hiển thị diff chữ thuần / HTML, đo token tiêu tốn,
//! cảnh báo nếu `SKILL.md > 8.000` ký tự, và chỉ ghi vào slide thật khi người dùng bấm *Áp dụng* (bọc trong 1 `Turn`).

use crate::accounts::Account;
use crate::guard::check_slide;
use crate::library::RiskFlag;
use crate::spell::{complete_text, estimate_tokens_text};
use crate::util::hash;
use edit::spell::{extract_slide_text, TextScope};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Ngưỡng cảnh báo kỹ năng quá dài (tốn nhiều token mỗi lượt gọi).
pub const LONG_SKILL_WARN_CHARS: usize = 8_000;
const MAX_DIFF_LINES: usize = 400;

const SANDBOX_SYSTEM: &str = r#"Bạn đang chạy trong môi trường THỬ NGHIỆM (Sandbox) trên bản sao trong bộ nhớ của ĐÚNG 1 slide HTML (khung 1920×1080).
Hãy áp dụng hướng dẫn trong <ky-nang> và yêu cầu người dùng lên slide HTML được cung cấp.
Quy tắc an toàn bắt buộc:
- GIỮ NGUYÊN khung `<section class="stage">` và các thẻ `<link>`/`<script src="../assets/...">` có sẵn của bộ slide.
- KHÔNG thêm `<script>` mới, sự kiện `on*=`, `<iframe>`, hay URL tài nguyên ngoài Internet.
- KHÔNG bịa số liệu mới không có trong slide hoặc yêu cầu.
- CHỈ trả về JSON hợp lệ theo đúng mẫu (không giải thích ngoài JSON):
{"summary":"Tóm tắt ngắn 1–2 câu những gì đã thay đổi","html":"<!doctype html>...toàn bộ HTML slide sau khi sửa..."}"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    Same,
    Del,
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenBreakdown {
    pub system: usize,
    pub skill: usize,
    pub input: usize,
    pub output: usize,
    pub total: usize,
}

#[derive(Debug, Clone)]
pub struct SandboxRequest {
    pub skill_id: String,
    pub skill_name: String,
    pub skill_body: String,
    pub skill_risks: Vec<RiskFlag>,
    pub slide_num: usize,
    pub slide_file: String,
    pub prompt: String,
    pub account_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxResult {
    pub skill_id: String,
    pub skill_name: String,
    pub skill_chars: usize,
    pub long_skill_warning: Option<String>,
    pub risk_warnings: Vec<String>,
    pub slide_num: usize,
    pub slide_file: String,
    pub base_hash: String,
    pub before_html: String,
    pub after_html: String,
    pub before_text: String,
    pub after_text: String,
    pub summary: String,
    pub text_diff: Vec<DiffLine>,
    pub html_diff: Vec<DiffLine>,
    pub tokens: TokenBreakdown,
    pub account_label: String,
    pub elapsed_ms: u64,
    pub guard_warnings: Vec<String>,
    pub guard_error: Option<String>,
}

/// Ước tính token cho mã HTML/JSON (trung bình ~3,6 ký tự/token).
pub fn estimate_tokens_html(text: &str) -> usize {
    let chars = text.chars().count();
    ((chars as f64) / 3.6).ceil() as usize
}

/// Cảnh báo khi nội dung `SKILL.md` vượt `8.000` ký tự.
pub fn skill_length_warning(body: &str) -> Option<String> {
    let chars = body.chars().count();
    (chars > LONG_SKILL_WARN_CHARS).then(|| {
        format!(
            "Kỹ năng dài {chars} ký tự (> {LONG_SKILL_WARN_CHARS}). Nên rút gọn để tiết kiệm token (~{} token riêng phần skill).",
            estimate_tokens_text(body)
        )
    })
}

/// Bóc tách chữ thuần (Tiêu đề / Nội dung / Ghi chú) từ HTML slide để so sánh Trước/Sau siêu nhẹ.
pub fn slide_plain_text(slide_num: usize, slide_file: &str, html: &str) -> String {
    let st = extract_slide_text(slide_num, slide_file, html, None, None);
    let mut titles = Vec::new();
    let mut body = Vec::new();
    let mut notes = Vec::new();
    for b in st.blocks {
        match b.scope {
            TextScope::Title => titles.push(b.text),
            TextScope::Body => body.push(b.text),
            TextScope::Notes => notes.push(b.text),
        }
    }
    let mut sections = Vec::new();
    if !titles.is_empty() {
        sections.push(format!("[Tiêu đề]\n{}", titles.join("\n")));
    }
    if !body.is_empty() {
        sections.push(format!("[Nội dung]\n{}", body.join("\n")));
    }
    if !notes.is_empty() {
        sections.push(format!("[Ghi chú]\n{}", notes.join("\n")));
    }
    sections.join("\n\n")
}

/// Tính diff theo từng dòng (LCS có giới hạn an toàn để không tốn RAM trên slide rất dài).
pub fn diff_lines(before: &str, after: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    if a == b {
        return a.into_iter().take(MAX_DIFF_LINES).map(|s| DiffLine { kind: DiffKind::Same, text: s.to_string() }).collect();
    }
    let (n, m) = (a.len(), b.len());
    // Cắt tiền tố và hậu tố chung để giảm kích thước bảng DP.
    let mut pre = 0;
    while pre < n && pre < m && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < (n - pre) && suf < (m - pre) && a[n - 1 - suf] == b[m - 1 - suf] {
        suf += 1;
    }
    let ma = &a[pre..n - suf];
    let mb = &b[pre..m - suf];

    let mut out = Vec::new();
    for s in &a[..pre] {
        out.push(DiffLine { kind: DiffKind::Same, text: (*s).to_string() });
    }
    if ma.len() * mb.len() <= 200_000 {
        let (rows, cols) = (ma.len(), mb.len());
        let mut dp = vec![vec![0u32; cols + 1]; rows + 1];
        for i in (0..rows).rev() {
            for j in (0..cols).rev() {
                dp[i][j] = if ma[i] == mb[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < rows && j < cols {
            if ma[i] == mb[j] {
                out.push(DiffLine { kind: DiffKind::Same, text: ma[i].to_string() });
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                out.push(DiffLine { kind: DiffKind::Del, text: ma[i].to_string() });
                i += 1;
            } else {
                out.push(DiffLine { kind: DiffKind::Add, text: mb[j].to_string() });
                j += 1;
            }
        }
        while i < rows {
            out.push(DiffLine { kind: DiffKind::Del, text: ma[i].to_string() });
            i += 1;
        }
        while j < cols {
            out.push(DiffLine { kind: DiffKind::Add, text: mb[j].to_string() });
            j += 1;
        }
    } else {
        for s in ma {
            out.push(DiffLine { kind: DiffKind::Del, text: (*s).to_string() });
        }
        for s in mb {
            out.push(DiffLine { kind: DiffKind::Add, text: (*s).to_string() });
        }
    }
    for s in &a[n - suf..] {
        out.push(DiffLine { kind: DiffKind::Same, text: (*s).to_string() });
    }
    if out.len() > MAX_DIFF_LINES {
        let skipped = out.len() - MAX_DIFF_LINES;
        out.truncate(MAX_DIFF_LINES);
        out.push(DiffLine { kind: DiffKind::Same, text: format!("… (đã ẩn {skipped} dòng tiếp theo)") });
    }
    out
}

/// Dựng `(system, user, tokens_dự_kiến)` cho phiên thử nghiệm skill trong RAM.
pub fn build_sandbox_prompts(
    skill_name: &str,
    skill_body: &str,
    slide_num: usize,
    slide_file: &str,
    slide_html: &str,
    user_prompt: &str,
) -> (String, String, TokenBreakdown) {
    let prompt_clean = user_prompt.trim();
    let user_msg = format!(
        "<ky-nang ten=\"{skill_name}\">\n{skill_body}\n</ky-nang>\n\n\
         <yeu-cau>\n{prompt_clean}\n</yeu-cau>\n\n\
         <slide-mau so=\"{slide_num}\" file=\"{slide_file}\">\n{slide_html}\n</slide-mau>"
    );
    let sys_tok = estimate_tokens_text(SANDBOX_SYSTEM);
    let skill_tok = estimate_tokens_text(skill_body);
    let input_tok = estimate_tokens_html(slide_html) + estimate_tokens_text(prompt_clean) + 20;
    let total = sys_tok + skill_tok + input_tok;
    (
        SANDBOX_SYSTEM.to_string(),
        user_msg,
        TokenBreakdown { system: sys_tok, skill: skill_tok, input: input_tok, output: 0, total },
    )
}

/// Giải mã phản hồi AI dạng JSON `{"summary","html"}` (hoặc fallback khối ```html ... ```).
pub fn parse_sandbox_output(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    let json_candidate = if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = rest.find('\n').map(|i| &rest[i + 1..]).unwrap_or(rest);
        after_lang.rsplit_once("```").map(|(b, _)| b.trim()).unwrap_or(after_lang.trim())
    } else {
        trimmed
    };
    if let Ok(v) = serde_json::from_str::<Value>(json_candidate) {
        if let Some(html) = v.get("html").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            let summary = v.get("summary").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Đã tạo bản thử nghiệm slide.").to_string();
            return Ok((summary, html.to_string()));
        }
    }
    // Fallback: tìm khối ```html ... ``` hoặc tài liệu HTML thô
    let lo = trimmed.to_ascii_lowercase();
    if let Some(pos) = lo.find("```html") {
        let after = &trimmed[pos + 7..];
        let body = after.split("```").next().unwrap_or(after).trim();
        if !body.is_empty() {
            return Ok(("Đã tạo bản thử nghiệm slide (HTML).".into(), body.to_string()));
        }
    }
    if lo.contains("<!doctype html") || lo.contains("<html") || lo.contains("class=\"stage\"") {
        return Ok(("Đã tạo bản thử nghiệm slide.".into(), trimmed.to_string()));
    }
    Err("Phản hồi AI không chứa JSON {\"summary\",\"html\"} hoặc HTML slide hợp lệ.".into())
}

/// Chạy thử nghiệm 1 kỹ năng trên bản sao HTML trong RAM (tuyệt đối không ghi đĩa).
#[allow(clippy::too_many_arguments)]
pub async fn run_sandbox_in_memory(
    account: &Account,
    account_label: &str,
    bin: Option<std::path::PathBuf>,
    env: crate::accounts::Env,
    data_dir: &Path,
    gemini_base: Option<&str>,
    mcp_url: &str,
    mcp_token: &str,
    deck_root: &Path,
    orig_html: &str,
    req: &SandboxRequest,
    cancel: CancellationToken,
) -> Result<SandboxResult, String> {
    if req.prompt.trim().is_empty() {
        return Err("Nhập yêu cầu ngắn để chạy thử nghiệm.".into());
    }
    if req.skill_body.trim().is_empty() {
        return Err("Kỹ năng đang chọn không có nội dung SKILL.md.".into());
    }
    let started = Instant::now();
    let (sys, user, mut tokens) = build_sandbox_prompts(&req.skill_name, &req.skill_body, req.slide_num, &req.slide_file, orig_html, &req.prompt);
    let disable_thinking = req.skill_body.chars().count() <= 4_000;
    let raw = complete_text(account, bin, env, data_dir, gemini_base, mcp_url, mcp_token, &sys, &user, disable_thinking, cancel).await?;
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let (summary, after_html) = parse_sandbox_output(&raw)?;
    tokens.output = estimate_tokens_html(&raw);
    tokens.total = tokens.system + tokens.skill + tokens.input + tokens.output;

    let (guard_warnings, guard_error) = match check_slide(&after_html, orig_html, deck_root, &req.slide_file) {
        Ok(w) => (w, None),
        Err(e) => (Vec::new(), Some(e)),
    };

    let before_text = slide_plain_text(req.slide_num, &req.slide_file, orig_html);
    let after_text = slide_plain_text(req.slide_num, &req.slide_file, &after_html);
    let text_diff = diff_lines(&before_text, &after_text);
    let html_diff = diff_lines(orig_html, &after_html);
    let skill_chars = req.skill_body.chars().count();
    let long_skill_warning = skill_length_warning(&req.skill_body);
    let risk_warnings = req.skill_risks.iter().map(|r| r.message.clone()).collect();

    Ok(SandboxResult {
        skill_id: req.skill_id.clone(),
        skill_name: req.skill_name.clone(),
        skill_chars,
        long_skill_warning,
        risk_warnings,
        slide_num: req.slide_num,
        slide_file: req.slide_file.clone(),
        base_hash: hash(orig_html),
        before_html: orig_html.to_string(),
        after_html,
        before_text,
        after_text,
        summary,
        text_diff,
        html_diff,
        tokens,
        account_label: account_label.to_string(),
        elapsed_ms,
        guard_warnings,
        guard_error,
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
                    let cl = hdr.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok())).unwrap_or(0);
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
    fn canh_bao_skill_dai_va_tinh_diff_va_parse() {
        assert!(skill_length_warning(&"a".repeat(7_999)).is_none());
        let w = skill_length_warning(&"a".repeat(8_100)).unwrap();
        assert!(w.contains("8100"));

        let d = diff_lines("A\nB\nC", "A\nB2\nC\nD");
        assert!(d.iter().any(|l| l.kind == DiffKind::Del && l.text == "B"));
        assert!(d.iter().any(|l| l.kind == DiffKind::Add && l.text == "B2"));
        assert!(d.iter().any(|l| l.kind == DiffKind::Add && l.text == "D"));

        let (sum, html) = parse_sandbox_output("```json\n{\"summary\":\"Rút gọn\",\"html\":\"<section class=\\\"stage\\\"><h1>OK</h1></section>\"}\n```").unwrap();
        assert_eq!(sum, "Rút gọn");
        assert!(html.contains("<h1>OK</h1>"));

        let (_, html2) = parse_sandbox_output("```html\n<!doctype html><html><body><section class=\"stage\"><p>Hi</p></section></body></html>\n```").unwrap();
        assert!(html2.contains("<p>Hi</p>"));
    }

    #[tokio::test]
    async fn sandbox_khong_ghi_de_slide_goc_va_chan_script_moi() {
        let dir = tempfile::tempdir().unwrap();
        let slide_path = dir.path().join("slides/01.html");
        std::fs::create_dir_all(slide_path.parent().unwrap()).unwrap();
        let orig = r#"<!doctype html><html><head><title>Cũ</title></head><body><section class="stage"><h1>Xin chào</h1><p>Bản gốc</p></section></body></html>"#;
        std::fs::write(&slide_path, orig).unwrap();

        let next_html = r#"<!doctype html><html><head><title>Mới</title></head><body><section class="stage"><h1>Chào bạn</h1><p>Bản thử nghiệm</p><script>alert(1)</script></section></body></html>"#;
        let payload = serde_json::json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": serde_json::json!({"summary": "Đổi lời chào", "html": next_html}).to_string()
                }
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
        let req = SandboxRequest {
            skill_id: "test".into(),
            skill_name: "Thử".into(),
            skill_body: "x".repeat(8_500),
            skill_risks: vec![],
            slide_num: 1,
            slide_file: "slides/01.html".into(),
            prompt: "Làm gọn slide".into(),
            account_id: Some("openai".into()),
        };
        let res = run_sandbox_in_memory(&acc, "Mock", None, Default::default(), dir.path(), None, "", "", dir.path(), orig, &req, CancellationToken::new()).await.unwrap();
        // Slide gốc trên đĩa TUYỆT ĐỐI không thay đổi
        assert_eq!(std::fs::read_to_string(&slide_path).unwrap(), orig);
        // Cảnh báo skill dài > 8.000 ký tự
        assert!(res.long_skill_warning.is_some());
        // Chặn <script> qua guard::check_slide
        assert!(res.guard_error.as_deref().is_some_and(|e| e.contains("Không được thêm")));
        // Có đo token đủ 4 phần
        assert!(res.tokens.system > 0 && res.tokens.skill > 0 && res.tokens.input > 0 && res.tokens.output > 0);
        assert_eq!(res.tokens.total, res.tokens.system + res.tokens.skill + res.tokens.input + res.tokens.output);
        // Có diff chữ thuần
        assert!(res.text_diff.iter().any(|l| l.kind == DiffKind::Add && l.text.contains("Chào bạn")));
    }
}
