//! Chạy trợ lý AI trực tiếp qua REST API (không cần cài CLI):
//! - OpenAI-compatible (`openai`, `ollama`, `lmstudio`, OpenRouter, DeepSeek…)
//! - Anthropic Messages API (`anthropic`)
//! Dùng chung giao thức `AgentEvent` với `run.rs` và `gemini.rs`.

use crate::accounts::Account;
use crate::gemini::ModelInfo;
use crate::run::{AgentEvent, CallTool};
use crate::tools::{Content, ToolDef};
use crate::util::head;
use serde_json::{json, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const DEFAULT_OPENAI_BASE: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4.1-mini";
pub const DEFAULT_OLLAMA_BASE: &str = "http://localhost:11434/v1";
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen2.5:7b";
pub const DEFAULT_ANTHROPIC_BASE: &str = "https://api.anthropic.com";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-4-5";

const MAX_STEPS: usize = 40;

fn client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs)).build().unwrap_or_default()
}

/// Kiểm tra URL có trỏ về máy cục bộ (Ollama, LM Studio, vLLM…) hay không.
pub fn is_local_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    let rest = u.strip_prefix("http://").or_else(|| u.strip_prefix("https://")).unwrap_or(&u);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = if host.starts_with('[') {
        host.split(']').next().unwrap_or(host).trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or(host)
    };
    matches!(host_no_port, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0" | "host.docker.internal")
}

/// Chuẩn hoá base URL: bỏ dấu `/` ở cuối, rỗng thì dùng mặc định.
pub fn norm_base(over: Option<&str>, default: &str) -> String {
    let s = over.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(default);
    s.trim_end_matches('/').to_string()
}

fn summarize_parts(parts: &[Content]) -> String {
    parts
        .iter()
        .map(|p| match p {
            Content::Text { text } => text.as_str(),
            Content::Image { .. } => "[ảnh]",
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_http_error(status: u16, body: &str, label: &str, base: &str) -> String {
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|j| {
            j.get("error")
                .and_then(|e| e.get("message").or_else(|| e.get("status")))
                .or_else(|| j.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| head(body.trim(), 240));
    match status {
        401 | 403 => format!("{label}: API Key không hợp lệ hoặc không có quyền ({status}). {msg}").trim().to_string(),
        429 => format!("{label}: Đã vượt hạn mức hoặc giới hạn tốc độ (429). {msg}").trim().to_string(),
        404 => format!("{label}: Không tìm thấy mô hình hoặc endpoint ({base}). {msg}").trim().to_string(),
        _ if msg.is_empty() => format!("{label}: Lỗi HTTP {status}"),
        _ => format!("{label}: Lỗi HTTP {status} — {msg}"),
    }
}

fn format_net_error(e: &reqwest::Error, label: &str, base: &str) -> String {
    if e.is_timeout() {
        return format!("{label}: Hết thời gian chờ phản hồi từ {base}.");
    }
    if e.is_connect() || is_local_url(base) {
        return format!("{label}: Không kết nối được tới {base}. Kiểm tra mạng hoặc bật Ollama / LM Studio nếu dùng cục bộ.");
    }
    format!("{label}: {e}")
}

fn apply_openai_headers(req: reqwest::RequestBuilder, api_key: Option<&str>, base: &str) -> reqwest::RequestBuilder {
    let mut r = req.header("content-type", "application/json");
    if let Some(k) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        r = r.header("Authorization", format!("Bearer {k}"));
    }
    if base.to_ascii_lowercase().contains("openrouter.ai") {
        r = r.header("HTTP-Referer", "https://opendeck.local").header("X-Title", "OpenDeck");
    }
    r
}

fn apply_anthropic_headers(req: reqwest::RequestBuilder, api_key: &str) -> reqwest::RequestBuilder {
    req.header("content-type", "application/json").header("x-api-key", api_key).header("anthropic-version", "2023-06-01")
}

/// Kiểm tra kết nối OpenAI-compatible (hoặc Ollama / LM Studio).
pub async fn check_openai(base_url: &str, api_key: Option<&str>, label: &str) -> Result<(), String> {
    let base = norm_base(Some(base_url), DEFAULT_OPENAI_BASE);
    let url = format!("{base}/models");
    let res = apply_openai_headers(client(15).get(&url), api_key, &base)
        .send()
        .await
        .map_err(|e| format_net_error(&e, label, &base))?;
    if res.status().is_success() {
        return Ok(());
    }
    let code = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
    Err(format_http_error(code, &body, label, &base))
}

/// Lấy danh sách mô hình từ endpoint OpenAI-compatible / Ollama / LM Studio.
pub async fn list_openai_models(base_url: &str, api_key: Option<&str>) -> Vec<ModelInfo> {
    let base = norm_base(Some(base_url), DEFAULT_OPENAI_BASE);
    let url = format!("{base}/models");
    let Ok(res) = apply_openai_headers(client(15).get(&url), api_key, &base).send().await else { return vec![] };
    if !res.status().is_success() {
        return vec![];
    }
    let Ok(j) = res.json::<Value>().await else { return vec![] };
    let mut out = Vec::new();
    for m in j.get("data").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = m.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
        let low = id.to_ascii_lowercase();
        if low.contains("embedding") || low.contains("whisper") || low.contains("tts") || low.contains("dall-e") || low.contains("moderation") {
            continue;
        }
        let name = m.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(id);
        out.push(ModelInfo { id: id.to_string(), name: name.to_string() });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Kiểm tra kết nối Anthropic Messages API.
pub async fn check_anthropic(base_url: &str, api_key: &str) -> Result<(), String> {
    let base = norm_base(Some(base_url), DEFAULT_ANTHROPIC_BASE);
    let url = format!("{base}/v1/models");
    let res = apply_anthropic_headers(client(15).get(&url), api_key)
        .send()
        .await
        .map_err(|e| format_net_error(&e, "Claude API", &base))?;
    if res.status().is_success() {
        return Ok(());
    }
    let code = res.status().as_u16();
    let body = res.text().await.unwrap_or_default();
    Err(format_http_error(code, &body, "Claude API", &base))
}

/// Lấy danh sách mô hình từ Anthropic API.
pub async fn list_anthropic_models(base_url: &str, api_key: &str) -> Vec<ModelInfo> {
    let base = norm_base(Some(base_url), DEFAULT_ANTHROPIC_BASE);
    let url = format!("{base}/v1/models");
    let Ok(res) = apply_anthropic_headers(client(15).get(&url), api_key).send().await else { return vec![] };
    if !res.status().is_success() {
        return vec![];
    }
    let Ok(j) = res.json::<Value>().await else { return vec![] };
    let mut out = Vec::new();
    for m in j.get("data").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = m.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else { continue };
        let name = m.get("display_name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(id);
        out.push(ModelInfo { id: id.to_string(), name: name.to_string() });
    }
    out
}

/// Bỏ khối `image_url` trong các tin nhắn `user` (fallback khi model local không hỗ trợ vision).
fn strip_openai_images(messages: &mut [Value]) -> bool {
    let mut changed = false;
    for m in messages.iter_mut() {
        if m.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        let Some(arr) = m.get("content").and_then(Value::as_array) else { continue };
        let text = arr
            .iter()
            .map(|c| {
                if c.get("type").and_then(Value::as_str) == Some("image_url") {
                    "[ảnh slide]"
                } else {
                    c.get("text").and_then(Value::as_str).unwrap_or("")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        m["content"] = Value::String(text);
        changed = true;
    }
    changed
}

/// Một lượt OpenAI-compatible (OpenAI, OpenRouter, DeepSeek, Ollama, LM Studio…).
#[allow(clippy::too_many_arguments)]
pub async fn run_openai(
    account: &Account,
    message: &str,
    system: &str,
    tools: &[ToolDef],
    call_tool: Option<&CallTool>,
    cancel: &CancellationToken,
    on_event: &mut (dyn FnMut(AgentEvent) + Send),
) -> Option<String> {
    let is_ollama = account.provider == "ollama";
    let default_base = if is_ollama { DEFAULT_OLLAMA_BASE } else { DEFAULT_OPENAI_BASE };
    let default_model = if is_ollama { DEFAULT_OLLAMA_MODEL } else { DEFAULT_OPENAI_MODEL };
    let base = norm_base(account.base_url.as_deref(), default_base);
    let model = account.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(default_model).to_string();
    let api_key = account.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string);
    let label = if account.label.trim().is_empty() { account.provider().label } else { account.label.trim() };

    if !is_ollama && !is_local_url(&base) && api_key.is_none() {
        return Some(format!("Chưa nhập API Key cho {label}. Mở Tài khoản AI để cấu hình."));
    }

    let url = format!("{base}/chat/completions");
    let http = client(300);
    let oai_tools: Vec<Value> = tools
        .iter()
        .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.input_schema } }))
        .collect();
    let mut messages = vec![json!({ "role": "system", "content": system }), json!({ "role": "user", "content": message })];
    let mut seq = 0usize;

    for _ in 0..MAX_STEPS {
        if cancel.is_cancelled() {
            return None;
        }
        let build_body = |msgs: &[Value]| {
            if oai_tools.is_empty() {
                json!({ "model": model, "messages": msgs })
            } else {
                json!({ "model": model, "messages": msgs, "tools": oai_tools })
            }
        };
        let mut body = build_body(&messages).to_string();
        let req = apply_openai_headers(http.post(&url), api_key.as_deref(), &base).body(body.clone()).send();
        let mut res = tokio::select! {
            r = req => match r {
                Ok(r) => r,
                Err(e) => return Some(format_net_error(&e, label, &base)),
            },
            _ = cancel.cancelled() => return None,
        };
        // Model local không hỗ trợ vision trả 400 khi gặp `image_url`: bỏ ảnh và thử lại 1 lần
        if res.status().as_u16() == 400 && strip_openai_images(&mut messages) {
            body = build_body(&messages).to_string();
            let req2 = apply_openai_headers(http.post(&url), api_key.as_deref(), &base).body(body).send();
            res = tokio::select! {
                r = req2 => match r {
                    Ok(r) => r,
                    Err(e) => return Some(format_net_error(&e, label, &base)),
                },
                _ = cancel.cancelled() => return None,
            };
        }
        let code = res.status().as_u16();
        let raw = tokio::select! {
            t = res.text() => t.unwrap_or_default(),
            _ = cancel.cancelled() => return None,
        };
        if !(200..300).contains(&code) {
            return Some(format_http_error(code, &raw, label, &base));
        }
        let Ok(data) = serde_json::from_str::<Value>(&raw) else {
            return Some(format!("{label} trả về dữ liệu không hợp lệ."));
        };
        let Some(msg) = data.get("choices").and_then(Value::as_array).and_then(|a| a.first()).and_then(|c| c.get("message")) else {
            return Some(format!("{label} không trả về nội dung."));
        };
        if let Some(think) = msg.get("reasoning_content").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            on_event(AgentEvent::Think { text: think.to_string() });
        }
        let content_text = match msg.get("content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(arr)) => arr.iter().filter_map(|c| c.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join(""),
            _ => String::new(),
        };
        if !content_text.is_empty() {
            on_event(AgentEvent::Text { text: content_text });
            on_event(AgentEvent::TextEnd);
        }
        let calls = msg.get("tool_calls").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut assistant_msg = json!({ "role": "assistant", "content": msg.get("content").cloned().unwrap_or_else(|| Value::String(String::new())) });
        if !calls.is_empty() {
            assistant_msg["tool_calls"] = Value::Array(calls.clone());
        }
        messages.push(assistant_msg);
        if calls.is_empty() {
            return None;
        }
        let mut pending_images = Vec::new();
        for tc in calls {
            if cancel.is_cancelled() {
                return None;
            }
            seq += 1;
            let id = tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("oai-{seq}"));
            let fn_obj = tc.get("function");
            let name = fn_obj.and_then(|f| f.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
            let args = match fn_obj.and_then(|f| f.get("arguments")) {
                Some(Value::String(s)) if !s.trim().is_empty() => serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({})),
                Some(Value::Object(m)) => Value::Object(m.clone()),
                _ => json!({}),
            };
            on_event(AgentEvent::ToolStart { id: id.clone(), name: name.clone(), input: args.clone() });
            let res = match call_tool {
                Some(call) => call(name, args).await,
                None => Err("Không có công cụ nào được bật.".into()),
            };
            let (ok, out) = match res {
                Ok(o) => (true, o),
                Err(e) => (false, vec![Content::text(format!("Lỗi: {e}"))]),
            };
            let text = summarize_parts(&out);
            on_event(AgentEvent::ToolEnd { id: id.clone(), ok, note: Some(head(&text, 400)) });
            messages.push(json!({ "role": "tool", "tool_call_id": id, "content": if text.is_empty() { "ok" } else { &text } }));
            for p in out {
                if let Content::Image { data, mime_type } = p {
                    pending_images.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{mime_type};base64,{data}") } }));
                }
            }
        }
        if !pending_images.is_empty() {
            let mut content = vec![json!({ "type": "text", "text": "Ảnh chụp slide từ công cụ vừa chạy:" })];
            content.extend(pending_images);
            messages.push(json!({ "role": "user", "content": content }));
        }
    }
    Some("Trợ lý đã chạy quá nhiều bước liên tiếp và tự dừng để tránh lặp.".into())
}

/// Một lượt Anthropic Messages API trực tiếp (không cần Claude CLI).
#[allow(clippy::too_many_arguments)]
pub async fn run_anthropic(
    account: &Account,
    message: &str,
    system: &str,
    tools: &[ToolDef],
    call_tool: Option<&CallTool>,
    cancel: &CancellationToken,
    on_event: &mut (dyn FnMut(AgentEvent) + Send),
) -> Option<String> {
    let Some(api_key) = account.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string) else {
        return Some("Chưa nhập Claude API Key. Mở Tài khoản AI để dán khoá.".into());
    };
    let base = norm_base(account.base_url.as_deref(), DEFAULT_ANTHROPIC_BASE);
    let model = account.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or(DEFAULT_ANTHROPIC_MODEL).to_string();
    let url = format!("{base}/v1/messages");
    let http = client(300);
    let ant_tools: Vec<Value> = tools
        .iter()
        .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.input_schema }))
        .collect();
    let mut messages = vec![json!({ "role": "user", "content": message })];
    let mut seq = 0usize;

    for _ in 0..MAX_STEPS {
        if cancel.is_cancelled() {
            return None;
        }
        let mut payload = json!({ "model": model, "max_tokens": 8192, "system": system, "messages": messages });
        if !ant_tools.is_empty() {
            payload["tools"] = Value::Array(ant_tools.clone());
        }
        let req = apply_anthropic_headers(http.post(&url), &api_key).body(payload.to_string()).send();
        let res = tokio::select! {
            r = req => match r {
                Ok(r) => r,
                Err(e) => return Some(format_net_error(&e, "Claude API", &base)),
            },
            _ = cancel.cancelled() => return None,
        };
        let code = res.status().as_u16();
        let raw = tokio::select! {
            t = res.text() => t.unwrap_or_default(),
            _ = cancel.cancelled() => return None,
        };
        if !(200..300).contains(&code) {
            return Some(format_http_error(code, &raw, "Claude API", &base));
        }
        let Ok(data) = serde_json::from_str::<Value>(&raw) else {
            return Some("Claude API trả về dữ liệu không hợp lệ.".into());
        };
        let content = data.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
        if content.is_empty() {
            return Some("Claude API không trả về nội dung.".into());
        }
        let mut wrote_text = false;
        let mut uses = Vec::new();
        for b in &content {
            match b.get("type").and_then(Value::as_str).unwrap_or("") {
                "thinking" => {
                    if let Some(t) = b.get("thinking").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        on_event(AgentEvent::Think { text: t.to_string() });
                    }
                }
                "text" => {
                    if let Some(t) = b.get("text").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        on_event(AgentEvent::Text { text: t.to_string() });
                        wrote_text = true;
                    }
                }
                "tool_use" => uses.push(b.clone()),
                _ => {}
            }
        }
        if wrote_text {
            on_event(AgentEvent::TextEnd);
        }
        messages.push(json!({ "role": "assistant", "content": content }));
        if uses.is_empty() {
            return None;
        }
        let mut results = Vec::new();
        for u in uses {
            if cancel.is_cancelled() {
                return None;
            }
            seq += 1;
            let id = u.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| format!("ant-{seq}"));
            let name = u.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let input = u.get("input").cloned().unwrap_or_else(|| json!({}));
            on_event(AgentEvent::ToolStart { id: id.clone(), name: name.clone(), input: input.clone() });
            let res = match call_tool {
                Some(call) => call(name, input).await,
                None => Err("Không có công cụ nào được bật.".into()),
            };
            let (ok, out) = match res {
                Ok(o) => (true, o),
                Err(e) => (false, vec![Content::text(format!("Lỗi: {e}"))]),
            };
            let text = summarize_parts(&out);
            on_event(AgentEvent::ToolEnd { id: id.clone(), ok, note: Some(head(&text, 400)) });
            let blocks: Vec<Value> = out
                .into_iter()
                .map(|p| match p {
                    Content::Image { data, mime_type } => json!({ "type": "image", "source": { "type": "base64", "media_type": mime_type, "data": data } }),
                    Content::Text { text } => json!({ "type": "text", "text": text }),
                })
                .collect();
            results.push(json!({ "type": "tool_result", "tool_use_id": id, "is_error": !ok, "content": blocks }));
        }
        messages.push(json!({ "role": "user", "content": results }));
    }
    Some("Trợ lý đã chạy quá nhiều bước liên tiếp và tự dừng để tránh lặp.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn mock_server(replies: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            for (code, body) in replies {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut need = None;
                loop {
                    let Ok(n) = sock.read(&mut tmp).await else { break };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if need.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let header_end = pos + 4;
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            let cl = hdr
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                                })
                                .unwrap_or(0);
                            need = Some(header_end + cl);
                        }
                    }
                    if let Some(n_all) = need {
                        if buf.len() >= n_all {
                            break;
                        }
                    }
                }
                seen2.lock().unwrap().push(String::from_utf8_lossy(&buf).into_owned());
                let resp = format!("HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}"), seen)
    }

    #[test]
    fn nhan_dien_local_url() {
        assert!(is_local_url("http://localhost:11434/v1"));
        assert!(is_local_url("http://127.0.0.1:1234/v1"));
        assert!(is_local_url("http://[::1]:8080/v1"));
        assert!(!is_local_url("https://api.openai.com/v1"));
        assert!(!is_local_url("https://openrouter.ai/api/v1"));
        assert_eq!(norm_base(Some(" http://localhost:11434/v1/// "), DEFAULT_OLLAMA_BASE), "http://localhost:11434/v1");
    }

    #[tokio::test]
    async fn openai_tool_loop_va_fallback_bo_anh() {
        let r1 = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{ "id": "call_1", "type": "function", "function": { "name": "ping", "arguments": "{\"x\":1}" } }]
                }
            }]
        })
        .to_string();
        let r2 = json!({ "error": { "message": "image not supported" } }).to_string();
        let r3 = json!({ "choices": [{ "message": { "role": "assistant", "content": "Xong rồi!" } }] }).to_string();
        let (base, seen) = mock_server(vec![(200, r1), (400, r2), (200, r3)]).await;
        let acc = Account { id: "ollama".into(), provider: "ollama".into(), label: "Ollama".into(), base_url: Some(format!("{base}/v1")), model: Some("qwen2.5:7b".into()), ..Default::default() };
        let call: CallTool = Arc::new(|name, args| {
            Box::pin(async move {
                assert_eq!(name, "ping");
                assert_eq!(args["x"], 1);
                Ok(vec![Content::text("ok"), Content::Image { data: "AA==".into(), mime_type: "image/jpeg".into() }])
            })
        });
        let tools = vec![ToolDef { name: "ping".into(), description: "test".into(), input_schema: json!({"type":"object"}) }];
        let mut evs = Vec::new();
        let err = run_openai(&acc, "xin chào", "sys", &tools, Some(&call), &CancellationToken::new(), &mut |e| evs.push(e)).await;
        assert_eq!(err, None);
        assert!(evs.iter().any(|e| matches!(e, AgentEvent::ToolStart { name, .. } if name == "ping")));
        assert!(evs.iter().any(|e| matches!(e, AgentEvent::Text { text } if text == "Xong rồi!")));
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[2].contains("[ảnh slide]"));
    }

    #[tokio::test]
    async fn anthropic_tool_loop_chuan() {
        let r1 = json!({
            "content": [
                { "type": "text", "text": "Đang kiểm tra" },
                { "type": "tool_use", "id": "tu_1", "name": "ping", "input": { "a": 2 } }
            ]
        })
        .to_string();
        let r2 = json!({ "content": [{ "type": "text", "text": "Hoàn tất" }] }).to_string();
        let (base, seen) = mock_server(vec![(200, r1), (200, r2)]).await;
        let acc = Account { id: "anthropic".into(), provider: "anthropic".into(), label: "Claude API".into(), base_url: Some(base), api_key: Some("sk-ant-test".into()), ..Default::default() };
        let call: CallTool = Arc::new(|name, args| {
            Box::pin(async move {
                assert_eq!((name.as_str(), args["a"].as_i64()), ("ping", Some(2)));
                Ok(vec![Content::text("done")])
            })
        });
        let mut evs = Vec::new();
        let err = run_anthropic(&acc, "làm slide", "sys", &[], Some(&call), &CancellationToken::new(), &mut |e| evs.push(e)).await;
        assert_eq!(err, None);
        assert!(evs.iter().any(|e| matches!(e, AgentEvent::Text { text } if text == "Hoàn tất")));
        let reqs = seen.lock().unwrap();
        assert!(reqs[0].to_ascii_lowercase().contains("x-api-key: sk-ant-test"));
        assert!(reqs[1].contains("\"tool_result\""));
    }

    #[tokio::test]
    async fn list_va_check_openai_models() {
        let body = json!({ "data": [{ "id": "text-embedding-3-small" }, { "id": "gpt-4.1-mini" }, { "id": "qwen2.5:7b" }] }).to_string();
        let (base, _) = mock_server(vec![(200, body.clone()), (200, body)]).await;
        assert!(check_openai(&base, None, "Ollama").await.is_ok());
        let list = list_openai_models(&base, None).await;
        assert_eq!(list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), vec!["gpt-4.1-mini", "qwen2.5:7b"]);
    }
}
