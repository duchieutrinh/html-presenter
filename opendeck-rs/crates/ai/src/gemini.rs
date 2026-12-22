//! Gemini qua API chính thức của Google: không cần cài gì, chỉ cần khoá API (aistudio.google.com/apikey).
//! Cùng kiểu sự kiện với Claude/Codex (run.rs); công cụ sửa slide chạy thẳng trong app. Chuyển từ src/ai/gemini.js.

use crate::accounts::Account;
use crate::run::{AgentEvent, CallTool};
use crate::tools::{Content, ToolDef};
use crate::util::head;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const MODEL: &str = "gemini-flash-latest";
const MAX_STEPS: usize = 60;

/// Gốc API: tham số > biến HP_GEMINI_URL > Google.
pub fn base(over: Option<&str>) -> String {
    over.map(str::to_string).or_else(|| std::env::var("HP_GEMINI_URL").ok().filter(|s| !s.is_empty())).unwrap_or_else(|| "https://generativelanguage.googleapis.com/v1beta".into())
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().build().unwrap_or_default()
}

struct Problem {
    status: u16,
    retry: f64,
    text: String,
}

async fn problem(res: reqwest::Response, model: &str) -> Problem {
    let status = res.status();
    let e: Value = res.json::<Value>().await.ok().and_then(|j| j.get("error").cloned()).unwrap_or(json!({}));
    let reason = status.canonical_reason().unwrap_or("");
    let msg = head(&e.get("message").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| reason.into()), 300);
    let code = status.as_u16();
    let bad_key = code == 401 || code == 403 || msg.to_lowercase().contains("api key");
    let delay = e.get("details").and_then(Value::as_array).and_then(|d| d.iter().find_map(|x| x.get("retryDelay").and_then(Value::as_str).map(str::to_string)));
    let retry = delay.map(|d| d.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().unwrap_or(0.0)).unwrap_or(0.0);
    let text = if bad_key {
        format!("Khoá API Gemini không dùng được: {msg}")
    } else if code == 429 {
        format!("Gemini hết lượt (429): {msg}")
    } else if code == 404 {
        format!("Gemini không có mô hình \"{model}\". Đổi mô hình trong phần Nâng cao.")
    } else {
        format!("Gemini lỗi {code}: {msg}")
    };
    Problem { status: code, retry, text }
}

/// Kiểm tra khoá; sai thì báo lỗi.
pub async fn check_key(key: &str, base_url: Option<&str>) -> Result<(), String> {
    let r = client()
        .get(format!("{}/models?pageSize=1", base(base_url)))
        .header("x-goog-api-key", key)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "Không nối được tới Google. Kiểm tra mạng rồi thử lại.".to_string())?;
    if r.status().is_success() {
        return Ok(());
    }
    let s = r.status().as_u16();
    if s == 400 || s == 401 || s == 403 {
        return Err("Khoá này Google không nhận. Chép lại đủ khoá rồi thử lại.".into());
    }
    Err(problem(r, "").await.text)
}

/// Tách luồng SSE thành các khối `data:` (chịu được khối bị cắt vụn, cắt cả giữa chữ UTF-8).
#[derive(Default)]
pub struct Sse {
    buf: Vec<u8>,
}

impl Sse {
    fn data(block: &[u8]) -> Option<String> {
        let s = String::from_utf8_lossy(block);
        let d: String = s.split('\n').map(|l| l.trim_end_matches('\r')).filter(|l| l.starts_with("data:")).map(|l| l[5..].trim()).collect();
        (!d.is_empty()).then_some(d)
    }
    /// Thêm dữ liệu, trả các khối data đã đủ.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        loop {
            let b = &self.buf;
            let mut hit = None;
            for i in 0..b.len() {
                if b[i] != b'\n' {
                    continue;
                }
                let end = if b.get(i + 1) == Some(&b'\n') {
                    Some(i + 2)
                } else if b.get(i + 1) == Some(&b'\r') && b.get(i + 2) == Some(&b'\n') {
                    Some(i + 3)
                } else {
                    None
                };
                if let Some(e) = end {
                    let start = if i > 0 && b[i - 1] == b'\r' { i - 1 } else { i };
                    hit = Some((start, e));
                    break;
                }
            }
            let Some((s, e)) = hit else { break };
            if let Some(d) = Self::data(&self.buf[..s]) {
                out.push(d);
            }
            self.buf.drain(..e);
        }
        out
    }
    /// Hết luồng: phần còn lại.
    pub fn finish(&mut self) -> Option<String> {
        let s = String::from_utf8_lossy(&self.buf).trim().to_string();
        let s = s.strip_prefix("data:").map(|x| x.trim().to_string()).unwrap_or(s);
        self.buf.clear();
        (!s.is_empty()).then_some(s)
    }
}

enum Fail {
    Text(String),
    Aborted,
}

/// Một lượt Gemini. → None nếu xong/bị dừng, Some(lỗi).
#[allow(clippy::too_many_arguments)]
pub async fn run_gemini(
    account: &Account,
    message: &str,
    system: &str,
    tools: &[ToolDef],
    call_tool: Option<&CallTool>,
    base_url: Option<&str>,
    cancel: &CancellationToken,
    on_event: &mut (dyn FnMut(AgentEvent) + Send),
) -> Option<String> {
    let Some(key) = account.api_key.clone().filter(|k| !k.is_empty()) else { return Some("Chưa đăng nhập Gemini (chưa có khoá API).".into()) };
    let model = account.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| MODEL.into());
    let model = model.strip_prefix("models/").unwrap_or(&model).to_string();
    let r = async {
        let http = client();
        let url = format!("{}/models/{}:streamGenerateContent?alt=sse", base(base_url), urlencode(&model));
        let mut contents = vec![json!({ "role": "user", "parts": [{ "text": message }] })];
        let decl: Vec<Value> = tools
            .iter()
            .map(|t| {
                let mut d = json!({ "name": t.name, "description": t.description });
                if t.input_schema.get("properties").and_then(Value::as_object).is_some_and(|p| !p.is_empty()) {
                    d["parametersJsonSchema"] = t.input_schema.clone();
                }
                d
            })
            .collect();
        let (mut n, mut hiccup) = (0, 0);
        for _ in 0..MAX_STEPS {
            let mut body = json!({ "systemInstruction": { "parts": [{ "text": system }] }, "contents": contents });
            if !decl.is_empty() {
                body["tools"] = json!([{ "functionDeclarations": decl }]);
            }
            let body = body.to_string();
            let mut tries = 0;
            let res = loop {
                if cancel.is_cancelled() {
                    return Err(Fail::Aborted);
                }
                let req = http.post(&url).header("content-type", "application/json").header("x-goog-api-key", &key).body(body.clone()).send();
                let res = tokio::select! {
                    r = req => r.map_err(|e| Fail::Text(if e.is_connect() || e.is_request() { "Không nối được tới Gemini. Kiểm tra mạng rồi thử lại.".into() } else { format!("Gemini lỗi: {e}") }))?,
                    _ = cancel.cancelled() => return Err(Fail::Aborted),
                };
                if res.status().is_success() {
                    break res;
                }
                let p = problem(res, &model).await;
                // quá tải, hoặc chạm hạn mức theo phút của gói miễn phí: đợi một chút rồi thử lại
                let again = if p.status >= 500 { 2.0 * (tries as f64 + 1.0) } else if p.status == 429 && p.retry > 0.0 && p.retry <= 60.0 { p.retry + 1.0 } else { 0.0 };
                if again == 0.0 || tries >= 2 {
                    return Err(Fail::Text(p.text));
                }
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs_f64(again)) => {}
                    _ = cancel.cancelled() => return Err(Fail::Aborted),
                }
                tries += 1;
            };
            let mut parts: Vec<Value> = Vec::new();
            let (mut finish, mut block) = (String::new(), String::new());
            let mut sse = Sse::default();
            let mut stream = res.bytes_stream();
            let mut handle = |data: String, parts: &mut Vec<Value>, on_event: &mut (dyn FnMut(AgentEvent) + Send)| -> Result<(), Fail> {
                let m: Value = serde_json::from_str(&data).map_err(|e| Fail::Text(format!("Gemini lỗi: {e}")))?;
                if let Some(e) = m.get("error") {
                    return Err(Fail::Text(format!("Gemini lỗi: {}", e.get("message").and_then(Value::as_str).unwrap_or(""))));
                }
                if let Some(b) = m.get("promptFeedback").and_then(|f| f.get("blockReason")).and_then(Value::as_str).filter(|b| !b.is_empty()) {
                    block = b.into();
                }
                let Some(c) = m.get("candidates").and_then(Value::as_array).and_then(|a| a.first()) else { return Ok(()) };
                if let Some(f) = c.get("finishReason").and_then(Value::as_str).filter(|f| !f.is_empty()) {
                    finish = f.into();
                }
                for p in c.get("content").and_then(|x| x.get("parts")).and_then(Value::as_array).into_iter().flatten() {
                    parts.push(p.clone()); // giữ nguyên cả thoughtSignature, Gemini đòi gửi lại
                    let t = p.get("text").and_then(Value::as_str).filter(|t| !t.is_empty());
                    let thought = crate::util::truthy(p.get("thought"));
                    if let Some(t) = t {
                        on_event(if thought { AgentEvent::Think { text: t.into() } } else { AgentEvent::Text { text: t.into() } });
                    }
                }
                Ok(())
            };
            loop {
                let chunk = tokio::select! {
                    c = stream.next() => c,
                    _ = cancel.cancelled() => return Err(Fail::Aborted),
                };
                let Some(chunk) = chunk else { break };
                let chunk = chunk.map_err(|e| Fail::Text(format!("Gemini lỗi: {e}")))?;
                for d in sse.push(&chunk) {
                    handle(d, &mut parts, on_event)?;
                }
            }
            if let Some(d) = sse.finish() {
                handle(d, &mut parts, on_event)?;
            }
            on_event(AgentEvent::TextEnd);
            let calls: Vec<Value> = parts.iter().filter_map(|p| p.get("functionCall").cloned()).collect();
            if calls.is_empty() {
                let said = parts.iter().any(|p| p.get("text").and_then(Value::as_str).is_some_and(|t| !t.is_empty()) && !crate::util::truthy(p.get("thought")));
                if said {
                    return if finish == "MAX_TOKENS" { Err(Fail::Text("Gemini trả lời quá dài nên bị cắt. Chia nhỏ yêu cầu rồi thử lại.".into())) } else { Ok(()) };
                }
                if block.is_empty() {
                    hiccup += 1;
                    if hiccup <= 2 {
                        continue; // trả lời rỗng hoặc gọi công cụ hỏng: thử lại
                    }
                }
                let why = if !block.is_empty() { block } else { finish };
                return Err(Fail::Text(if why.is_empty() { "Gemini không trả lời.".into() } else { format!("Gemini không trả lời ({why}).") }));
            }
            contents.push(json!({ "role": "model", "parts": parts }));
            let (mut back, mut pics) = (Vec::new(), Vec::new());
            for f in calls {
                n += 1;
                let id = format!("g{n}");
                let name = crate::util::js(f.get("name"));
                let args = f.get("args").filter(|a| crate::util::truthy(Some(a))).cloned().unwrap_or(json!({}));
                on_event(AgentEvent::ToolStart { id: id.clone(), name: name.clone(), input: args.clone() });
                if cancel.is_cancelled() {
                    return Err(Fail::Aborted);
                }
                let res = match call_tool {
                    Some(call) => call(name.clone(), args).await,
                    None => Err("callTool is not a function".to_string()),
                };
                let (ok, out) = match res {
                    Ok(o) => (true, o),
                    Err(e) => (false, vec![Content::text(format!("Lỗi: {e}"))]),
                };
                let text = out.iter().filter_map(Content::as_text).collect::<Vec<_>>().join("\n");
                on_event(AgentEvent::ToolEnd { id, ok, note: Some(if ok { String::new() } else { head(&text, 400) }) });
                let mut fr = json!({ "name": name, "response": if ok { json!({ "result": text }) } else { json!({ "error": text }) } });
                if let Some(fid) = f.get("id").filter(|x| crate::util::truthy(Some(x))) {
                    let mut o = serde_json::Map::new();
                    o.insert("id".into(), fid.clone());
                    o.extend(fr.as_object().unwrap().clone());
                    fr = Value::Object(o);
                }
                back.push(json!({ "functionResponse": fr }));
                for c in out {
                    if let Content::Image { data, mime_type } = c {
                        pics.push(json!({ "inlineData": { "mimeType": mime_type, "data": data } }));
                    }
                }
            }
            back.extend(pics);
            contents.push(json!({ "role": "user", "parts": back }));
        }
        Err(Fail::Text("Gemini làm quá nhiều bước mà chưa xong. Chia nhỏ yêu cầu rồi thử lại.".into()))
    }
    .await;
    match r {
        Ok(()) => None,
        Err(_) if cancel.is_cancelled() => None,
        Err(Fail::Aborted) => None,
        Err(Fail::Text(t)) => Some(t),
    }
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Một mô hình chọn được.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
}

/// Các mô hình Gemini khoá này dùng được (để chọn trong Cài đặt).
pub async fn list_models(key: &str, base_url: Option<&str>) -> Vec<ModelInfo> {
    let http = client();
    let mut out = Vec::new();
    let mut tok = String::new();
    let skip = regex::Regex::new(r"(?i)embedding|tts|image|audio|live").unwrap();
    for _ in 0..5 {
        let url = format!("{}/models?pageSize=200{}", base(base_url), if tok.is_empty() { String::new() } else { format!("&pageToken={}", urlencode(&tok)) });
        let Ok(r) = http.get(url).header("x-goog-api-key", key).timeout(Duration::from_secs(15)).send().await else { break };
        if !r.status().is_success() {
            break;
        }
        let Ok(j) = r.json::<Value>().await else { break };
        for m in j.get("models").and_then(Value::as_array).into_iter().flatten() {
            let name = m.get("name").and_then(Value::as_str).unwrap_or("");
            let gen = m.get("supportedGenerationMethods").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x == "generateContent"));
            if gen && name.starts_with("models/gemini") && !skip.is_match(name) {
                let disp = m.get("displayName").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(name);
                out.push(ModelInfo { id: name.trim_start_matches("models/").into(), name: disp.into() });
            }
        }
        tok = j.get("nextPageToken").and_then(Value::as_str).unwrap_or("").into();
        if tok.is_empty() {
            break;
        }
    }
    out
}

/// Gọi Gemini một lượt non-streaming (nhanh, trả JSON trực tiếp, timeout cứng, KHÔNG ngủ chờ 429 im lặng).
/// Dùng cho tác vụ nền như rà soát chính tả (`disable_thinking = true`), kiểm sâu logic (`disable_thinking = false`),
/// gom nhóm Q&A, tóm tắt.
pub async fn complete_gemini_json(
    account: &Account,
    system: &str,
    user: &str,
    base_url: Option<&str>,
    timeout_secs: u64,
    disable_thinking: bool,
    cancel: &CancellationToken,
) -> Result<String, String> {
    let Some(key) = account.api_key.clone().filter(|k| !k.is_empty()) else {
        return Err("Chưa có khoá API Gemini.".into());
    };
    let model = account.model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| MODEL.into());
    let model = model.strip_prefix("models/").unwrap_or(&model).to_string();
    let url = format!("{}/models/{}:generateContent", base(base_url), urlencode(&model));
    let http = client();

    let send_once = |with_mime: bool, think_mode: u8| {
        // Cấp maxOutputTokens rộng rãi (16384) để model suy luận (vd gemini-4-helium)
        // không tiêu hết ngân sách output vào token `thought` trước khi viết JSON.
        let mut gen_cfg = json!({ "maxOutputTokens": 16384 });
        if with_mime {
            gen_cfg["responseMimeType"] = json!("application/json");
        }
        if think_mode == 1 {
            gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 0 });
        } else if think_mode == 2 {
            // Kiểm sâu logic: giới hạn suy luận vừa đủ để sâu sắc mà không nuốt hết 16384 output token
            gen_cfg["thinkingConfig"] = json!({ "thinkingBudget": 4096 });
        }
        let body = json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": [{ "role": "user", "parts": [{ "text": user }] }],
            "generationConfig": gen_cfg,
        })
        .to_string();
        http.post(&url)
            .header("content-type", "application/json")
            .header("x-goog-api-key", &key)
            .timeout(Duration::from_secs(timeout_secs))
            .body(body)
            .send()
    };

    let init_think = if disable_thinking { 1 } else { 2 };
    let mut res = tokio::select! {
        r = send_once(true, init_think) => r.map_err(|e| {
            if e.is_timeout() {
                format!("Gemini ({model}) quá thời gian chờ {timeout_secs}s. Hãy thử đổi sang model nhanh hơn (vd gemini-2.5-flash) hoặc chọn ít slide hơn.")
            } else {
                format!("Không nối được tới Gemini ({model}): {e}")
            }
        })?,
        _ = cancel.cancelled() => return Err("Đã dừng phân tích AI.".into()),
    };

    // Thử lại nếu model không hỗ trợ thinkingBudget hoặc responseMimeType
    if res.status().as_u16() == 400 {
        res = tokio::select! {
            r = send_once(true, 0) => r.map_err(|e| {
                if e.is_timeout() {
                    format!("Gemini ({model}) quá thời gian chờ {timeout_secs}s.")
                } else {
                    format!("Không nối được tới Gemini ({model}): {e}")
                }
            })?,
            _ = cancel.cancelled() => return Err("Đã dừng phân tích AI.".into()),
        };
    }
    if res.status().as_u16() == 400 {
        res = tokio::select! {
            r = send_once(false, 0) => r.map_err(|e| {
                if e.is_timeout() {
                    format!("Gemini ({model}) quá thời gian chờ {timeout_secs}s.")
                } else {
                    format!("Không nối được tới Gemini ({model}): {e}")
                }
            })?,
            _ = cancel.cancelled() => return Err("Đã dừng phân tích AI.".into()),
        };
    }

    if !res.status().is_success() {
        return Err(problem(res, &model).await.text);
    }

    let j: Value = tokio::select! {
        r = res.json::<Value>() => r.map_err(|e| format!("Gemini ({model}) trả dữ liệu lỗi: {e}"))?,
        _ = cancel.cancelled() => return Err("Đã dừng phân tích AI.".into()),
    };
    if let Some(b) = j.get("promptFeedback").and_then(|f| f.get("blockReason")).and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return Err(format!("Gemini từ chối yêu cầu ({b})."));
    }
    let cand = j.get("candidates").and_then(Value::as_array).and_then(|a| a.first());
    let finish = cand.and_then(|c| c.get("finishReason")).and_then(Value::as_str).unwrap_or("");
    let thought_toks = j.get("usageMetadata").and_then(|u| u.get("thoughtsTokenCount")).and_then(Value::as_u64).unwrap_or(0);
    let Some(parts) = cand.and_then(|c| c.get("content")).and_then(|x| x.get("parts")).and_then(Value::as_array) else {
        return Err(format!("Gemini ({model}) không trả về nội dung (finish={finish}, thought_tokens={thought_toks})."));
    };
    let text: String = parts
        .iter()
        .filter(|p| !crate::util::truthy(p.get("thought")))
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("");
    if text.trim().is_empty() {
        return Err(format!("Gemini ({model}) không trả về nội dung chữ (finish={finish}, thought_tokens={thought_toks}). Hãy thử đổi sang model nhanh hơn (vd gemini-2.5-flash)."));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sse_cat_vun() {
        let raw = "data: {\"a\":\"Đã\"}\r\n\r\ndata: {\"b\":1}\n\ndata: {\"c\":2}";
        let mut s = Sse::default();
        let mut got = Vec::new();
        for c in raw.as_bytes().chunks(3) {
            got.extend(s.push(c));
        }
        got.extend(s.finish());
        assert_eq!(got, vec!["{\"a\":\"Đã\"}", "{\"b\":1}", "{\"c\":2}"]);
    }
}
