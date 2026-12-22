//! Chạy một lượt của Claude CLI / Codex CLI hoặc Gemini API (chuyển từ src/ai/run.js). Mỗi lượt độc lập: ngữ cảnh
//! do app giữ và gửi kèm (context.rs), CLI không lưu phiên. AI chỉ có bộ công cụ của app qua máy chủ MCP cục bộ
//! (cộng tìm/đọc web), không có shell, không đọc/ghi file máy.

use crate::accounts::{launch, Account, Env};
use crate::gemini::run_gemini;
use crate::tools::{Content, ToolDef};
use crate::util::{head, tail, BoxFut};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

/// Sự kiện của một lượt (think = suy luận, chỉ để hiện).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum AgentEvent {
    Session { id: String },
    Text { text: String },
    Think { text: String },
    TextEnd,
    ToolStart { id: String, name: String, input: Value },
    ToolEnd { id: String, ok: bool, #[serde(skip_serializing_if = "Option::is_none")] note: Option<String> },
    End,
    Error { message: String },
}

const CODEX_OFF: &[&str] = &[
    "shell_tool", "unified_exec", "unified_exec_tty", "apps", "plugins", "remote_plugin", "computer_use", "browser_use",
    "browser_use_external", "browser_use_full_cdp_access", "in_app_browser", "in_app_local_automation", "image_generation", "multi_agent",
    "goals", "hooks", "skill_search", "skill_mcp_dependency_install", "tool_suggest", "sleep_tool", "view_image", "workspace_dependencies",
];

pub fn claude_args(account: &Account, mcp_url: &str, system: &str) -> Vec<String> {
    let mcp = json!({ "mcpServers": { "slide": { "type": "http", "url": mcp_url, "headers": { "Authorization": "Bearer ${HP_MCP_TOKEN}" } } } });
    let mut a: Vec<String> = [
        "-p", "--no-session-persistence", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
        "--tools", "WebSearch,WebFetch", "--allowedTools", "mcp__slide,WebSearch,WebFetch", "--permission-mode", "dontAsk",
        "--setting-sources", "", "--strict-mcp-config", "--mcp-config",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(mcp.to_string());
    a.push("--append-system-prompt".into());
    a.push(system.into());
    if let Some(m) = account.model.as_ref().filter(|m| !m.is_empty()) {
        a.extend(["--model".into(), m.clone()]);
    }
    a
}

pub fn codex_args(account: &Account, mcp_url: &str, system: &str) -> Vec<String> {
    let q = |s: &str| serde_json::to_string(s).unwrap();
    let mut c: Vec<String> = ["--json", "--ephemeral", "--skip-git-repo-check", "--ignore-user-config"].iter().map(|s| s.to_string()).collect();
    for f in CODEX_OFF {
        c.extend(["--disable".into(), f.to_string()]);
    }
    for kv in [
        "sandbox_mode=\"read-only\"".to_string(),
        "web_search=\"live\"".into(),
        format!("developer_instructions={}", q(system)),
        format!("mcp_servers.slide.url={}", q(mcp_url)),
        "mcp_servers.slide.bearer_token_env_var=\"HP_MCP_TOKEN\"".into(),
        "mcp_servers.slide.default_tools_approval_mode=\"approve\"".into(),
        "mcp_servers.slide.tool_timeout_sec=180".into(),
    ] {
        c.extend(["-c".into(), kv]);
    }
    if let Some(m) = account.model.as_ref().filter(|m| !m.is_empty()) {
        c.extend(["-m".into(), m.clone()]);
    }
    let mut out = vec!["exec".to_string()];
    out.extend(c);
    out.push("-".into());
    out
}

fn text_of(content: Option<&Value>) -> String {
    let one = |p: &Value| match p {
        Value::String(s) => s.clone(),
        Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("text") => crate::util::js(o.get("text")),
        Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("image") => "[ảnh]".into(),
        _ => String::new(),
    };
    let s = match content {
        Some(Value::Array(a)) => a.iter().map(one).collect::<Vec<_>>().join("\n"),
        Some(v) => one(v),
        None => String::new(),
    };
    head(&s, 400)
}

/// Dịch dòng stream-json của Claude CLI thành sự kiện.
#[derive(Default)]
pub struct FromClaude {
    streamed: bool,
    pub names: HashMap<String, String>,
}

impl FromClaude {
    pub fn on(&mut self, m: &Value) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        let ty = m.get("type").and_then(Value::as_str).unwrap_or("");
        let content = m.get("message").and_then(|x| x.get("content")).and_then(Value::as_array);
        match ty {
            "system" if m.get("subtype").and_then(Value::as_str) == Some("init") => out.push(AgentEvent::Session { id: crate::util::js(m.get("session_id")) }),
            "stream_event" => {
                let ev = m.get("event").cloned().unwrap_or(Value::Null);
                let d = ev.get("delta");
                if ev.get("type").and_then(Value::as_str) == Some("content_block_delta") && d.and_then(|d| d.get("type")).and_then(Value::as_str) == Some("text_delta") {
                    self.streamed = true;
                    out.push(AgentEvent::Text { text: crate::util::js(d.unwrap().get("text")) });
                }
            }
            "assistant" if content.is_some() => {
                for b in content.unwrap() {
                    let bt = b.get("type").and_then(Value::as_str).unwrap_or("");
                    if bt == "thinking" && crate::util::truthy(b.get("thinking")) {
                        out.push(AgentEvent::Think { text: crate::util::js(b.get("thinking")) });
                    }
                    if bt == "text" {
                        if !self.streamed {
                            out.push(AgentEvent::Text { text: crate::util::js(b.get("text")) });
                        }
                        self.streamed = false;
                        out.push(AgentEvent::TextEnd);
                    }
                    if bt == "tool_use" {
                        let id = crate::util::js(b.get("id"));
                        let raw = crate::util::js(b.get("name"));
                        let name = raw.strip_prefix("mcp__slide__").unwrap_or(&raw).to_string();
                        self.names.insert(id.clone(), name.clone());
                        out.push(AgentEvent::ToolStart { id, name, input: b.get("input").cloned().unwrap_or(Value::Null) });
                    }
                }
            }
            "user" if content.is_some() => {
                for b in content.unwrap() {
                    if b.get("type").and_then(Value::as_str) == Some("tool_result") {
                        out.push(AgentEvent::ToolEnd { id: crate::util::js(b.get("tool_use_id")), ok: !crate::util::truthy(b.get("is_error")), note: Some(text_of(b.get("content"))) });
                    }
                }
            }
            "result" => {
                out.push(AgentEvent::End);
                if crate::util::truthy(m.get("is_error")) {
                    let errs = m.get("errors").and_then(Value::as_array).map(|a| a.iter().map(|x| crate::util::js(Some(x))).collect::<Vec<_>>().join("; ")).unwrap_or_default();
                    let msg = if crate::util::truthy(m.get("result")) { crate::util::js(m.get("result")) } else if !errs.is_empty() { errs } else { "Claude gặp lỗi".into() };
                    out.push(AgentEvent::Error { message: msg });
                }
            }
            _ => {}
        }
        out
    }
}

/// Dịch dòng JSON của `codex exec --json` thành sự kiện.
pub fn from_codex(m: &Value) -> Vec<AgentEvent> {
    let it = m.get("item").cloned().unwrap_or(Value::Null);
    let it_ty = it.get("type").and_then(Value::as_str).unwrap_or("");
    let id = || crate::util::js(it.get("id"));
    let mut out = Vec::new();
    match m.get("type").and_then(Value::as_str).unwrap_or("") {
        "thread.started" => out.push(AgentEvent::Session { id: crate::util::js(m.get("thread_id")) }),
        "item.started" if it_ty == "mcp_tool_call" => out.push(AgentEvent::ToolStart { id: id(), name: crate::util::js(it.get("tool")), input: it.get("arguments").cloned().unwrap_or(Value::Null) }),
        "item.completed" => match it_ty {
            "agent_message" if crate::util::truthy(it.get("text")) => out.extend([AgentEvent::Text { text: crate::util::js(it.get("text")) }, AgentEvent::TextEnd]),
            "reasoning" => {
                let t = if crate::util::truthy(it.get("text")) {
                    crate::util::js(it.get("text"))
                } else if let Some(a) = it.get("summary").and_then(Value::as_array) {
                    a.iter().map(|x| x.get("text").filter(|t| crate::util::truthy(Some(t))).map(|t| crate::util::js(Some(t))).unwrap_or_else(|| crate::util::js(Some(x)))).collect::<Vec<_>>().join("\n")
                } else {
                    String::new()
                };
                if !t.is_empty() {
                    out.push(AgentEvent::Think { text: t });
                }
            }
            "mcp_tool_call" => {
                let res = it.get("result");
                let bad = crate::util::truthy(it.get("error")) || it.get("status").and_then(Value::as_str) != Some("completed") || res.is_some_and(|r| crate::util::truthy(r.get("is_error")));
                let note = it.get("error").and_then(|e| e.get("message")).filter(|m| crate::util::truthy(Some(m))).map(|m| crate::util::js(Some(m))).unwrap_or_else(|| text_of(res.and_then(|r| r.get("content"))));
                out.push(AgentEvent::ToolEnd { id: id(), ok: !bad, note: Some(note) });
            }
            "web_search" => out.extend([
                AgentEvent::ToolStart { id: id(), name: "WebSearch".into(), input: json!({ "query": it.get("query").filter(|q| crate::util::truthy(Some(q))).map(|q| crate::util::js(Some(q))).unwrap_or_default() }) },
                AgentEvent::ToolEnd { id: id(), ok: true, note: None },
            ]),
            _ => {}
        },
        "turn.completed" => out.push(AgentEvent::End),
        "turn.failed" => out.extend([
            AgentEvent::End,
            AgentEvent::Error { message: m.get("error").and_then(|e| e.get("message")).filter(|x| crate::util::truthy(Some(x))).map(|x| crate::util::js(Some(x))).unwrap_or_else(|| "ChatGPT gặp lỗi".into()) },
        ]),
        _ => {}
    }
    out
}

/// Gọi công cụ của app (Gemini gọi thẳng, không qua MCP).
pub type CallTool = std::sync::Arc<dyn Fn(String, Value) -> BoxFut<'static, Result<Vec<Content>, String>> + Send + Sync>;

/// Một lượt chạy.
pub struct AgentRun<'a> {
    pub account: &'a Account,
    /// CLI đã tìm được (None = chưa cài); Gemini không cần
    pub bin: Option<PathBuf>,
    pub env: Env,
    pub cwd: &'a Path,
    pub message: &'a str,
    pub system: &'a str,
    pub mcp_url: &'a str,
    pub token: &'a str,
    pub tools: &'a [ToolDef],
    pub call_tool: Option<CallTool>,
    /// gốc API Gemini (None = mặc định / biến HP_GEMINI_URL)
    pub gemini_base: Option<String>,
    pub cancel: CancellationToken,
}

/// Chạy một lượt. → None nếu xong (hoặc bị dừng), Some(lỗi) nếu hỏng.
pub async fn run_agent(r: AgentRun<'_>, on_event: &mut (dyn FnMut(AgentEvent) + Send)) -> Option<String> {
    match r.account.provider.as_str() {
        "gemini" => return run_gemini(r.account, r.message, r.system, r.tools, r.call_tool.as_ref(), r.gemini_base.as_deref(), &r.cancel, on_event).await,
        "openai" | "ollama" => return crate::api::run_openai(r.account, r.message, r.system, r.tools, r.call_tool.as_ref(), &r.cancel, on_event).await,
        "anthropic" => return crate::api::run_anthropic(r.account, r.message, r.system, r.tools, r.call_tool.as_ref(), &r.cancel, on_event).await,
        _ => {}
    }
    let p = r.account.provider();
    let Some(bin) = r.bin.clone() else { return Some(format!("Máy này chưa cài {} CLI. Mở ⚙ để xem cách cài.", p.label)) };
    let args = if r.account.provider == "claude" { claude_args(r.account, r.mcp_url, r.system) } else { codex_args(r.account, r.mcp_url, r.system) };
    let mut env = r.env.clone();
    env.insert("HP_MCP_TOKEN".into(), r.token.into());
    env.insert("MCP_TOOL_TIMEOUT".into(), "180000".into());
    let (cmd, argv, envv) = match launch(&bin, args, env) {
        Ok(x) => x,
        Err(e) => return Some(e),
    };
    let mut c = tokio::process::Command::new(cmd);
    c.args(argv).current_dir(r.cwd).env_clear().envs(envv).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return if r.cancel.is_cancelled() { None } else { Some(format!("Không chạy được {}: {e}", p.label)) },
    };
    if let Some(mut stdin) = child.stdin.take() {
        let msg = r.message.to_string();
        tokio::spawn(async move {
            let _ = stdin.write_all(msg.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut all = Vec::new();
        let _ = stderr.read_to_end(&mut all).await;
        tail(&String::from_utf8_lossy(&all), 4000)
    });
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut plain, mut failure, mut ended) = (String::new(), None::<String>, false);
    let mut claude = FromClaude::default();
    let is_claude = r.account.provider == "claude";
    let pid = child.id();
    let mut killed = false;
    loop {
        let line = tokio::select! {
            l = lines.next_line() => l,
            _ = r.cancel.cancelled(), if !killed => {
                killed = true;
                terminate(pid);
                let pid2 = pid;
                tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_secs(4)).await; hard_kill(pid2); });
                continue;
            }
        };
        let Ok(Some(line)) = line else { break };
        let Ok(m) = serde_json::from_str::<Value>(&line) else {
            if !line.trim().is_empty() {
                plain = line.trim().to_string();
            }
            continue;
        };
        let evs = if is_claude { claude.on(&m) } else { from_codex(&m) };
        for ev in evs {
            match ev {
                AgentEvent::Error { message } => failure = Some(message),
                AgentEvent::End => ended = true,
                e => on_event(e),
            }
        }
    }
    let status = child.wait().await;
    let err = err_task.await.unwrap_or_default();
    if r.cancel.is_cancelled() {
        return None;
    }
    if failure.is_some() {
        return failure;
    }
    if ended {
        return None;
    }
    let lines: Vec<&str> = err.trim().split('\n').collect();
    let last = lines[lines.len().saturating_sub(3)..].join("\n");
    let code = status.ok().and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_else(|| "null".into());
    Some(if !last.is_empty() { last } else if !plain.is_empty() { plain } else { format!("{} dừng bất thường (mã {code})", p.label) })
}

fn terminate(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(p) = pid {
        unsafe {
            libc::kill(p as i32, libc::SIGTERM);
        }
    }
    #[cfg(windows)]
    if let Some(p) = pid {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/PID", &p.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
}
fn hard_kill(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(p) = pid {
        unsafe {
            libc::kill(p as i32, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    if let Some(p) = pid {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &p.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn();
    }
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
}

/// Lỗi kiểu "tài khoản này không dùng được lúc này" (hết lượt, chưa đăng nhập…) → thử tài khoản khác.
pub fn is_unavailable(m: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)hit your .*limit|usage limit|out of (usage )?credits|rate limit|quota|\b429\b|not logged in|chưa cài|please run .*login|authenticat|unauthorized|\b401\b|invalid api key|khoá api|chưa đăng nhập|hết lượt|session limit|weekly limit").unwrap()
    });
    RE.is_match(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doc_su_kien_claude_codex() {
        let mut c = FromClaude::default();
        assert_eq!(c.on(&json!({ "type": "stream_event", "event": { "type": "content_block_delta", "delta": { "type": "text_delta", "text": "A" } } })), vec![AgentEvent::Text { text: "A".into() }]);
        assert_eq!(
            c.on(&json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "A" }, { "type": "tool_use", "id": "1", "name": "mcp__slide__get_deck", "input": {} }] } })),
            vec![AgentEvent::TextEnd, AgentEvent::ToolStart { id: "1".into(), name: "get_deck".into(), input: json!({}) }]
        );
        assert_eq!(c.on(&json!({ "type": "result", "is_error": true, "result": "hết lượt" }))[1], AgentEvent::Error { message: "hết lượt".into() });
        let r = from_codex(&json!({ "type": "item.completed", "item": { "id": "a", "type": "mcp_tool_call", "status": "completed", "result": { "is_error": true, "content": [{ "type": "text", "text": "e" }] } } }));
        assert_eq!(r, vec![AgentEvent::ToolEnd { id: "a".into(), ok: false, note: Some("e".into()) }]);
        assert_eq!(
            c.on(&json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "1", "content": [{ "type": "text", "text": "x" }, { "type": "image" }] }] } })),
            vec![AgentEvent::ToolEnd { id: "1".into(), ok: true, note: Some("x\n[ảnh]".into()) }]
        );
    }

    #[test]
    fn suy_luan_thanh_think() {
        assert_eq!(from_codex(&json!({ "type": "item.completed", "item": { "id": "r", "type": "reasoning", "text": "**Đang tính** bố cục" } })), vec![AgentEvent::Think { text: "**Đang tính** bố cục".into() }]);
        assert_eq!(from_codex(&json!({ "type": "item.completed", "item": { "id": "r", "type": "reasoning", "summary": [{ "text": "a" }, { "text": "b" }] } })), vec![AgentEvent::Think { text: "a\nb".into() }]);
        assert_eq!(from_codex(&json!({ "type": "item.completed", "item": { "id": "r", "type": "reasoning" } })), vec![]);
        let ev = FromClaude::default().on(&json!({ "type": "assistant", "message": { "content": [{ "type": "thinking", "thinking": "nghĩ đã" }, { "type": "text", "text": "Xong" }] } }));
        let kinds: Vec<String> = ev.iter().map(|e| serde_json::to_value(e).unwrap()["type"].as_str().unwrap().to_string()).collect();
        assert_eq!(kinds, vec!["think", "text", "text-end"]);
        assert_eq!(from_codex(&json!({ "type": "turn.failed", "error": { "message": "usage limit" } }))[1], AgentEvent::Error { message: "usage limit".into() });
        assert_eq!(from_codex(&json!({ "type": "item.completed", "item": { "id": "w", "type": "web_search", "query": "giá" } }))[0], AgentEvent::ToolStart { id: "w".into(), name: "WebSearch".into(), input: json!({ "query": "giá" }) });
    }

    #[test]
    fn tham_so_cli_chi_dung_cong_cu_cua_app() {
        let acc = Account { provider: "claude".into(), model: Some("opus".into()), ..Default::default() };
        let a = claude_args(&acc, "http://127.0.0.1:1/mcp", "HT");
        assert!(a.contains(&"--no-session-persistence".to_string()) && a.contains(&"--strict-mcp-config".to_string()));
        assert_eq!(a[a.len() - 2..], ["--model".to_string(), "opus".to_string()]);
        let cfg: Value = serde_json::from_str(&a[a.iter().position(|x| x == "--mcp-config").unwrap() + 1]).unwrap();
        assert_eq!(cfg["mcpServers"]["slide"]["headers"]["Authorization"], "Bearer ${HP_MCP_TOKEN}");
        let c = codex_args(&Account { provider: "codex".into(), ..Default::default() }, "http://u", "dặn \"x\"");
        assert_eq!((c[0].as_str(), c[c.len() - 1].as_str()), ("exec", "-"));
        assert!(c.contains(&"--ephemeral".to_string()) && c.contains(&"shell_tool".to_string()));
        assert!(c.contains(&"developer_instructions=\"dặn \\\"x\\\"\"".to_string()));
        assert!(is_unavailable("You've hit your usage limit") && is_unavailable("HTTP 429") && !is_unavailable("lỗi mạng"));
    }
}
