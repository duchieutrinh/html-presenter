//! Tài khoản AI: mỗi tài khoản là một thư mục đăng nhập riêng của Claude CLI (CLAUDE_CONFIG_DIR)
//! hoặc Codex CLI / ChatGPT (CODEX_HOME). Có thể dùng khoá API thay cho đăng nhập. Gemini chỉ dùng khoá API.
//! Danh sách + khoá nằm ở <dataDir>/accounts.json (quyền 600); khoá không bao giờ gửi ra giao diện.
//! Chuyển từ src/ai/accounts.js.

use crate::util::{head, mkdir_private, tail, write_private};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Nhà cung cấp.
#[derive(Debug, Clone, Copy)]
pub struct Provider {
    pub id: &'static str,
    pub label: &'static str,
    /// tên lệnh CLI (REST API: không có)
    pub bin: Option<&'static str>,
    /// lệnh cài (npm)
    pub install: Option<&'static str>,
    /// chỉ dùng REST API (không cần CLI)
    pub key_only: bool,
    /// bắt buộc khoá API (false cho Ollama / LM Studio cục bộ)
    pub needs_key: bool,
    pub key_url: Option<&'static str>,
    pub default_base_url: Option<&'static str>,
    pub default_model: Option<&'static str>,
}

pub const PROVIDERS: &[Provider] = &[
    Provider { id: "claude", label: "Claude", bin: Some("claude"), install: Some("npm install -g @anthropic-ai/claude-code"), key_only: false, needs_key: false, key_url: None, default_base_url: None, default_model: None },
    Provider { id: "codex", label: "ChatGPT", bin: Some("codex"), install: Some("npm install -g @openai/codex"), key_only: false, needs_key: false, key_url: None, default_base_url: None, default_model: None },
    Provider { id: "gemini", label: "Gemini", bin: None, install: None, key_only: true, needs_key: true, key_url: Some("https://aistudio.google.com/apikey"), default_base_url: None, default_model: Some(crate::gemini::MODEL) },
    Provider { id: "openai", label: "OpenAI / API tương thích", bin: None, install: None, key_only: true, needs_key: true, key_url: Some("https://platform.openai.com/api-keys"), default_base_url: Some(crate::api::DEFAULT_OPENAI_BASE), default_model: Some(crate::api::DEFAULT_OPENAI_MODEL) },
    Provider { id: "ollama", label: "Ollama / LM Studio", bin: None, install: None, key_only: true, needs_key: false, key_url: Some("https://ollama.com/download"), default_base_url: Some(crate::api::DEFAULT_OLLAMA_BASE), default_model: Some(crate::api::DEFAULT_OLLAMA_MODEL) },
    Provider { id: "anthropic", label: "Claude API", bin: None, install: None, key_only: true, needs_key: true, key_url: Some("https://console.anthropic.com/settings/keys"), default_base_url: Some(crate::api::DEFAULT_ANTHROPIC_BASE), default_model: Some(crate::api::DEFAULT_ANTHROPIC_MODEL) },
];

pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

/// Nơi hay cài CLI: app mở từ menu/Dock không có PATH của terminal.
pub fn bin_dirs() -> Vec<PathBuf> {
    let h = home();
    let mut out: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|p| !p.as_os_str().is_empty()).collect()).unwrap_or_default();
    for d in [".local/bin", ".claude/local", ".bun/bin", ".npm-global/bin"] {
        out.push(h.join(d));
    }
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"] {
        out.push(PathBuf::from(d));
    }
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            out.push(PathBuf::from(a).join("npm"));
        }
    }
    if let Ok(rd) = std::fs::read_dir(h.join(".nvm/versions/node")) {
        let mut v: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        for x in v.into_iter().rev() {
            out.push(h.join(".nvm/versions/node").join(x).join("bin"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

fn is_exec(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.is_file() && m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        m.is_file()
    }
}

/// Tìm lệnh (biến môi trường HP_<TÊN>_BIN ép đường dẫn, như bản JS).
pub fn find_bin(name: &str) -> Option<PathBuf> {
    if let Some(f) = std::env::var_os(format!("HP_{}_BIN", name.to_uppercase())).filter(|f| !f.is_empty()) {
        return Some(PathBuf::from(f));
    }
    let exts: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    for d in bin_dirs() {
        for e in exts {
            let p = d.join(format!("{name}{e}"));
            if is_exec(&p) {
                return Some(p);
            }
        }
    }
    None
}

pub type Env = BTreeMap<String, String>;

/// Lệnh thật để chạy CLI. Windows: file .cmd của npm không chạy thẳng được (và không an toàn với tham số lạ)
/// → gọi đúng chương trình mà nó trỏ tới (file .exe, hoặc file .js chạy bằng node).
pub fn launch(bin: &Path, args: Vec<String>, env: Env) -> Result<(PathBuf, Vec<String>, Env), String> {
    if !bin.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) {
        return Ok((bin.to_path_buf(), args, env));
    }
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)%(?:~dp0|dp0%)\\([^"%]+\.(?:js|cjs|mjs|exe))""#).unwrap());
    let name = bin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let src = std::fs::read_to_string(bin).map_err(|_| format!("Không chạy được {name}"))?;
    // bỏ các chỗ trỏ tới node.exe (bản JS dùng (?!node\.exe))
    let m = RE.captures_iter(&src).find(|c| !c[1].to_lowercase().starts_with("node.exe")).ok_or_else(|| format!("Không chạy được {name}"))?;
    let mut target = bin.parent().unwrap_or(Path::new("")).to_path_buf();
    for p in m[1].split('\\') {
        target.push(p);
    }
    if target.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Ok((target, args, env));
    }
    let node = find_bin("node").ok_or_else(|| format!("Không chạy được {name}"))?;
    let mut a = vec![target.to_string_lossy().into_owned()];
    a.extend(args);
    Ok((node, a, env))
}

/// Chạy nhanh một lệnh CLI (tối đa 20 giây) → (mã, stdout+stderr).
async fn run_cli(bin: &Path, args: &[&str], env: &Env) -> (i32, String) {
    let (cmd, argv, envv) = match launch(bin, args.iter().map(|s| s.to_string()).collect(), env.clone()) {
        Ok(x) => x,
        Err(e) => return (1, e),
    };
    let mut c = tokio::process::Command::new(cmd);
    c.args(argv).env_clear().envs(envv).stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    match tokio::time::timeout(Duration::from_secs(20), c.output()).await {
        Ok(Ok(o)) => (if o.status.success() { 0 } else { 1 }, format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
        Ok(Err(e)) => (1, e.to_string()),
        Err(_) => (1, String::new()),
    }
}

/// Một tài khoản (khoá API chỉ nằm ở đây, không gửi ra giao diện).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub provider: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, rename = "apiKey", skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, rename = "baseUrl", skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// tài khoản có sẵn của máy (không lưu)
    #[serde(skip)]
    pub builtin: bool,
}

impl Account {
    pub fn provider(&self) -> &'static Provider {
        provider(&self.provider).unwrap_or(&PROVIDERS[0])
    }
}

/// Tình trạng đăng nhập.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub logged_in: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
}

impl Status {
    fn new(ok: bool, detail: &str) -> Self {
        Status { logged_in: ok, detail: detail.into(), ..Default::default() }
    }
}

/// Một dòng trong danh sách tài khoản cho giao diện (không có khoá).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub model: String,
    pub has_key: bool,
    pub key_only: bool,
    pub needs_key: bool,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_url: Option<String>,
    pub removable: bool,
    pub status: Status,
}

/// Tiến trình cài CLI.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct InstallState {
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Tiến trình đăng nhập: link để mở, mã thiết bị (ChatGPT) hoặc chờ dán mã (Claude).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginState {
    pub running: bool,
    pub needs_code: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Đọc dần chữ CLI in ra khi đăng nhập (bỏ mã màu), rút link và mã.
#[derive(Debug, Default)]
pub struct LoginParser {
    pub codex: bool,
    out: String,
}

impl LoginParser {
    pub fn new(provider: &str) -> Self {
        LoginParser { codex: provider == "codex", out: String::new() }
    }
    pub fn feed(&mut self, chunk: &str, st: &mut LoginState) {
        static ANSI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").unwrap());
        static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(https://\S+)").unwrap());
        static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([A-Z0-9]{4}-[A-Z0-9]{4,5})\b").unwrap());
        static PASTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)paste code").unwrap());
        self.out = tail(&(self.out.clone() + &ANSI.replace_all(chunk, "")), 4000);
        if let Some(i) = self.out.rfind("https://") {
            if let Some(c) = URL.captures(&self.out[i..]) {
                st.url = Some(c[1].to_string());
            }
        }
        if self.codex {
            if let Some(c) = CODE.captures(&self.out) {
                st.code = Some(c[1].to_string());
            }
        } else if PASTE.is_match(&self.out) {
            st.needs_code = true;
        }
    }
}

struct Login {
    state: Arc<Mutex<LoginState>>,
    stdin: Arc<tokio::sync::Mutex<Option<tokio::process::ChildStdin>>>,
    kill: tokio_util::sync::CancellationToken,
}

/// Danh sách tài khoản, đăng nhập, cài CLI.
pub struct Accounts {
    pub dir: PathBuf,
    pub file: PathBuf,
    /// thư mục nhà (tìm ~/.claude-*), đổi được khi thử
    pub home: PathBuf,
    /// ép đường dẫn CLI theo nhà cung cấp (thử nghiệm), ngoài biến HP_<TÊN>_BIN
    pub bins: Mutex<HashMap<String, PathBuf>>,
    logins: Mutex<HashMap<String, Login>>,
    installs: Arc<Mutex<HashMap<String, InstallState>>>,
    install_kill: tokio_util::sync::CancellationToken,
}

fn pick(s: Option<&Account>, b: &mut Account) {
    if let Some(s) = s {
        if !s.label.is_empty() {
            b.label = s.label.clone();
        }
        if s.model.as_ref().is_some_and(|m| !m.is_empty()) {
            b.model = s.model.clone();
        }
        if s.api_key.as_ref().is_some_and(|m| !m.is_empty()) {
            b.api_key = s.api_key.clone();
        }
        if s.base_url.as_ref().is_some_and(|m| !m.is_empty()) {
            b.base_url = s.base_url.clone();
        }
    }
}

impl Accounts {
    pub fn new(data_dir: &Path) -> Self {
        Self::with_home(data_dir, home())
    }
    /// `home`: nơi tìm các thư mục ~/.claude-* đã đăng nhập sẵn, và cài CLI vào ~/.local.
    pub fn with_home(data_dir: &Path, home: PathBuf) -> Self {
        Accounts {
            dir: data_dir.to_path_buf(),
            file: data_dir.join("accounts.json"),
            home,
            bins: Mutex::new(HashMap::new()),
            logins: Mutex::new(HashMap::new()),
            installs: Arc::new(Mutex::new(HashMap::new())),
            install_kill: tokio_util::sync::CancellationToken::new(),
        }
    }

    /// Đường dẫn CLI của nhà cung cấp, hoặc None nếu chưa cài.
    pub fn bin(&self, provider_id: &str) -> Option<PathBuf> {
        if let Some(p) = self.bins.lock().unwrap().get(provider_id) {
            return Some(p.clone());
        }
        provider(provider_id)?.bin.and_then(find_bin)
    }

    pub fn builtins(&self) -> Vec<Account> {
        let acc = |id: &str, p: &str, label: String, home: Option<PathBuf>| Account { id: id.into(), provider: p.into(), label, home, builtin: true, ..Default::default() };
        let mut list = vec![acc("claude", "claude", "Claude (máy này)".into(), None)];
        // các thư mục Claude khác đã đăng nhập sẵn trên máy (~/.claude-2, ~/.claude-work…)
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\.claude-[\w-]+$").unwrap());
        if let Ok(rd) = std::fs::read_dir(&self.home) {
            let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|d| RE.is_match(d)).collect();
            names.sort();
            for d in names {
                let h = self.home.join(&d);
                if h.join(".credentials.json").exists() {
                    list.push(acc(&format!("claude{}", &d[7..]), "claude", format!("Claude ({d})"), Some(h)));
                }
            }
        }
        list.push(acc("codex", "codex", "ChatGPT (máy này)".into(), None));
        list.push(acc("gemini", "gemini", "Gemini".into(), None));
        list.push(acc("openai", "openai", "OpenAI / API tương thích".into(), None));
        list.push(acc("ollama", "ollama", "Ollama / LM Studio (Offline)".into(), None));
        list.push(acc("anthropic", "anthropic", "Claude API".into(), None));
        list
    }

    fn saved(&self) -> Vec<Account> {
        std::fs::read_to_string(&self.file).ok().and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok()).map(|v| v.into_iter().filter_map(|a| serde_json::from_value(a).ok()).collect()).unwrap_or_default()
    }

    pub fn list(&self) -> Vec<Account> {
        let saved = self.saved();
        let mut base = self.builtins();
        for b in &mut base {
            pick(saved.iter().find(|s| s.id == b.id), b);
        }
        let extra: Vec<Account> = saved.into_iter().filter(|s| s.home.is_some() && s.added && !base.iter().any(|b| b.id == s.id)).collect();
        base.extend(extra);
        base
    }

    pub fn get(&self, id: &str) -> Option<Account> {
        self.list().into_iter().find(|a| a.id == id)
    }

    fn save(&self, list: &[Account]) -> Result<(), String> {
        mkdir_private(&self.dir).map_err(|e| e.to_string())?;
        write_private(&self.file, serde_json::to_string_pretty(list).unwrap().as_bytes()).map_err(|e| e.to_string())
    }

    pub fn need(&self, id: &str) -> Result<Account, String> {
        self.get(id).ok_or_else(|| "Không có tài khoản này".to_string())
    }

    pub fn add(&self, provider_id: &str, label: &str) -> Result<String, String> {
        let p = provider(provider_id).ok_or_else(|| format!("Chưa hỗ trợ {provider_id}"))?;
        let id = format!("{provider_id}-{}", (0..6).map(|_| b"0123456789abcdefghijklmnopqrstuvwxyz"[rand::random::<usize>() % 36] as char).collect::<String>());
        let h = self.dir.join("accounts").join(&id);
        mkdir_private(&h).map_err(|e| e.to_string())?;
        let label = head(label.trim(), 60);
        let a = Account { id: id.clone(), provider: provider_id.into(), label: if label.is_empty() { p.label.into() } else { label }, home: Some(h), added: true, ..Default::default() };
        let mut all = self.list();
        all.push(a);
        self.save(&all)?;
        Ok(id)
    }

    /// p: { label?, model?, apiKey?, baseUrl? } — chuỗi rỗng = bỏ (trừ tên).
    pub fn update(&self, id: &str, p: &Map<String, Value>) -> Result<(), String> {
        let mut all = self.list();
        let a = all.iter_mut().find(|x| x.id == id).ok_or("Không có tài khoản này")?;
        for k in ["label", "model", "apiKey", "baseUrl"] {
            if let Some(v) = p.get(k) {
                let v = crate::util::js_or_empty(Some(v)).trim().to_string();
                match (k, v.is_empty()) {
                    ("label", false) => a.label = v,
                    ("label", true) => {}
                    ("model", e) => a.model = (!e).then_some(v),
                    ("baseUrl", e) => a.base_url = (!e).then(|| v.trim_end_matches('/').to_string()),
                    (_, e) => a.api_key = (!e).then_some(v),
                }
            }
        }
        self.save(&all)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let a = self.need(id)?;
        if !a.added {
            return Err("Không xoá được tài khoản có sẵn của máy".into());
        }
        self.cancel_login(id);
        let all: Vec<Account> = self.list().into_iter().filter(|x| x.id != id).collect();
        self.save(&all)?;
        if let Some(h) = &a.home {
            if h.starts_with(self.dir.join("accounts")) && h != &self.dir.join("accounts") {
                let _ = std::fs::remove_dir_all(h);
            }
        }
        Ok(())
    }

    /// Biến môi trường để chạy CLI của tài khoản này (bỏ biến Claude/Codex/OpenAI của app).
    pub fn env(&self, a: &Account) -> Env {
        static DROP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(CLAUDE|ANTHROPIC_|CODEX_|OPENAI_)").unwrap());
        let mut env: Env = std::env::vars().filter(|(k, _)| !DROP.is_match(k) && k != "ELECTRON_RUN_AS_NODE").collect();
        env.insert("PATH".into(), std::env::join_paths(bin_dirs()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        let home = a.home.as_ref().map(|h| h.to_string_lossy().into_owned());
        if a.provider == "claude" {
            if let Some(h) = home {
                env.insert("CLAUDE_CONFIG_DIR".into(), h);
            }
            if let Some(k) = &a.api_key {
                env.insert("ANTHROPIC_API_KEY".into(), k.clone());
            }
        } else {
            if let Some(h) = home {
                env.insert("CODEX_HOME".into(), h);
            }
            if let Some(k) = &a.api_key {
                env.insert("CODEX_API_KEY".into(), k.clone());
            }
        }
        env
    }

    pub async fn status(&self, a: &Account) -> Status {
        let p = a.provider();
        if p.key_only {
            if p.id == "ollama" {
                let configured = a.base_url.is_some() || a.model.is_some() || a.api_key.is_some();
                let base = a.base_url.as_deref().unwrap_or(crate::api::DEFAULT_OLLAMA_BASE);
                return if configured {
                    Status::new(true, &format!("Cục bộ · {base}"))
                } else {
                    Status::new(false, "Chưa cấu hình (miễn phí, chạy offline)")
                };
            }
            if p.id == "openai" && a.base_url.as_deref().is_some_and(crate::api::is_local_url) && a.api_key.is_none() {
                let base = a.base_url.as_deref().unwrap_or("");
                return Status::new(true, &format!("Cục bộ · {base}"));
            }
            return if a.api_key.is_some() { Status::new(true, "Khoá API") } else { Status::new(false, "Chưa có khoá API") };
        }
        let Some(bin) = self.bin(p.id) else {
            return Status { logged_in: false, missing: true, detail: format!("Chưa cài {} CLI", p.label), install: p.install.map(str::to_string), pending: false };
        };
        if a.api_key.is_some() {
            return Status::new(true, "Khoá API");
        }
        if a.provider == "claude" {
            let (_, out) = run_cli(&bin, &["auth", "status"], &self.env(a)).await;
            return parse_claude_status(&out);
        }
        let (_, out) = run_cli(&bin, &["login", "status"], &self.env(a)).await;
        parse_codex_status(&out)
    }

    /// quick: chỉ danh sách, chưa kiểm tra đăng nhập (để giao diện hiện ngay). CLI treo quá 8 giây thì thôi chờ.
    pub async fn describe(&self, quick: bool) -> Vec<AccountView> {
        let list = self.list();
        let futs = list.iter().map(|a| async move {
            let status = if quick {
                Status { pending: true, detail: "Đang kiểm tra…".into(), ..Default::default() }
            } else {
                tokio::time::timeout(Duration::from_secs(8), self.status(a)).await.unwrap_or_else(|_| Status { pending: true, detail: "Chưa kiểm tra được, thử mở lại sau".into(), ..Default::default() })
            };
            let p = a.provider();
            AccountView {
                id: a.id.clone(),
                provider: a.provider.clone(),
                label: a.label.clone(),
                model: a.model.clone().unwrap_or_default(),
                has_key: a.api_key.is_some(),
                key_only: p.key_only,
                needs_key: p.needs_key,
                base_url: a.base_url.clone().unwrap_or_default(),
                default_base_url: p.default_base_url.map(str::to_string),
                default_model: p.default_model.map(str::to_string),
                key_url: p.key_url.map(str::to_string),
                removable: a.added,
                status,
            }
        });
        futures_util::future::join_all(futs).await
    }

    pub async fn logout(&self, id: &str) -> Result<(), String> {
        let a = self.need(id)?;
        if a.provider().key_only {
            return Err("Tài khoản này dùng khoá API: bấm Bỏ khoá.".into());
        }
        // đăng xuất tài khoản của máy sẽ làm mất đăng nhập Claude Code / Codex ngoài app
        if !a.added {
            return Err("Tài khoản có sẵn của máy: hãy đăng xuất bằng Terminal nếu cần.".into());
        }
        if let Some(bin) = self.bin(&a.provider) {
            let args: &[&str] = if a.provider == "claude" { &["auth", "logout"] } else { &["logout"] };
            run_cli(&bin, args, &self.env(&a)).await;
        }
        Ok(())
    }

    // ───── cài công cụ của nhà cung cấp (npm, vào thư mục người dùng, không cần quyền quản trị) ─────

    pub fn install_state(&self, provider_id: &str) -> Option<InstallState> {
        self.installs.lock().unwrap().get(provider_id).cloned()
    }

    pub fn install(&self, provider_id: &str) -> Result<InstallState, String> {
        let p = provider(provider_id).filter(|p| p.install.is_some()).ok_or("Không có gì để cài")?;
        if self.bin(p.id).is_some() {
            return Err(format!("{} đã cài rồi", p.label));
        }
        if let Some(cur) = self.install_state(provider_id).filter(|s| s.running) {
            return Ok(cur);
        }
        let npm = find_bin("npm").ok_or("Máy chưa có Node.js. Tải và cài ở nodejs.org, rồi bấm lại.")?;
        let mut args: Vec<String> = p.install.unwrap().split(' ').skip(1).map(str::to_string).collect();
        args.extend(["--no-fund".into(), "--no-audit".into()]);
        if !cfg!(windows) {
            args.extend(["--prefix".into(), self.home.join(".local").to_string_lossy().into_owned()]);
        }
        let mut dirs = vec![npm.parent().unwrap_or(Path::new("")).to_path_buf()];
        dirs.extend(bin_dirs());
        let mut env: Env = std::env::vars().filter(|(k, _)| k != "ELECTRON_RUN_AS_NODE").collect();
        env.insert("PATH".into(), std::env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        let state = InstallState { running: true, ..Default::default() };
        self.installs.lock().unwrap().insert(provider_id.into(), state.clone());
        let mut cmd = if npm.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) {
            let mut c = tokio::process::Command::new("cmd.exe");
            c.args(["/d", "/c", "npm"]).args(&args);
            c
        } else {
            let mut c = tokio::process::Command::new(&npm);
            c.args(&args);
            c
        };
        cmd.env_clear().envs(env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let installs = self.installs.clone();
        let key = provider_id.to_string();
        let set = move |f: &dyn Fn(&mut InstallState)| {
            if let Some(s) = installs.lock().unwrap().get_mut(&key) {
                f(s)
            }
        };
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let m = e.to_string();
                set(&|s| {
                    s.running = false;
                    s.error = Some(m.clone());
                });
                return Ok(self.install_state(provider_id).unwrap());
            }
        };
        let kill = self.install_kill.clone();
        let bin_name = p.bin.unwrap();
        tokio::spawn(async move {
            let out = Arc::new(Mutex::new(String::new()));
            let pump = |r: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>, out: Arc<Mutex<String>>| async move {
                let Some(mut r) = r else { return };
                let mut buf = [0u8; 4096];
                while let Ok(n) = r.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut o = out.lock().unwrap();
                    *o = tail(&(o.clone() + &String::from_utf8_lossy(&buf[..n])), 2000);
                }
            };
            let a = pump(child.stdout.take().map(|x| Box::new(x) as _), out.clone());
            let b = pump(child.stderr.take().map(|x| Box::new(x) as _), out.clone());
            let wait = async {
                tokio::join!(a, b);
                child.wait().await
            };
            let code = tokio::select! {
                r = wait => r.ok().and_then(|s| s.code()),
                _ = kill.cancelled() => None,
            };
            let ok = code == Some(0) && find_bin(bin_name).is_some();
            let o = out.lock().unwrap().trim().to_string();
            let err = if ok {
                None
            } else {
                let lines: Vec<&str> = o.split('\n').collect();
                let last = lines[lines.len().saturating_sub(3)..].join("\n");
                Some(if last.is_empty() { format!("Cài không xong (mã {})", code.map(|c| c.to_string()).unwrap_or_else(|| "null".into())) } else { last })
            };
            set(&|s| {
                s.running = false;
                s.ok = Some(ok);
                if s.error.is_none() {
                    s.error = err.clone();
                }
            });
        });
        Ok(state)
    }

    // ───── đăng nhập ─────

    pub fn login_state(&self, id: &str) -> Option<LoginState> {
        self.logins.lock().unwrap().get(id).map(|l| l.state.lock().unwrap().clone())
    }
    fn running_login(&self, id: &str) -> Option<LoginState> {
        self.login_state(id).filter(|s| s.running)
    }

    /// Bắt đầu đăng nhập bằng CLI (`claude auth login --claudeai` / `codex login --device-auth`).
    pub async fn login(self: &Arc<Self>, id: &str) -> Result<LoginState, String> {
        let a = self.need(id)?;
        if a.provider().key_only {
            return Err("Tài khoản này dùng khoá API.".into());
        }
        if let Some(s) = self.running_login(id) {
            return Ok(s);
        }
        let st = self.status(&a).await;
        if st.missing {
            return Err(format!("{}. Cài bằng lệnh: {}", st.detail, st.install.unwrap_or_default()));
        }
        // lệnh login của CLI xoá thông tin cũ ngay khi bắt đầu → chỉ chạy khi chưa đăng nhập
        if st.logged_in {
            return Err("Tài khoản đang đăng nhập rồi. Đăng xuất trước nếu muốn đổi.".into());
        }
        if let Some(s) = self.running_login(id) {
            return Ok(s);
        }
        let mut env = self.env(&a);
        env.insert("BROWSER".into(), "true".into()); // không tự bật trình duyệt, giao diện hiện link
        let args: Vec<String> = if a.provider == "claude" { vec!["auth".into(), "login".into(), "--claudeai".into()] } else { vec!["login".into(), "--device-auth".into()] };
        let bin = self.bin(&a.provider).ok_or("Chưa cài CLI")?;
        let (cmd, argv, envv) = launch(&bin, args, env)?;
        let state = Arc::new(Mutex::new(LoginState { running: true, ..Default::default() }));
        let mut c = tokio::process::Command::new(cmd);
        c.args(argv).env_clear().envs(envv).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let kill = tokio_util::sync::CancellationToken::new();
        let stdin = Arc::new(tokio::sync::Mutex::new(None));
        self.logins.lock().unwrap().insert(id.into(), Login { state: state.clone(), stdin: stdin.clone(), kill: kill.clone() });
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                let mut s = state.lock().unwrap();
                s.running = false;
                s.error = Some(e.to_string());
                return Ok(s.clone());
            }
        };
        *stdin.lock().await = child.stdin.take();
        let parser = Arc::new(Mutex::new(LoginParser::new(&a.provider)));
        let me = self.clone();
        let snap = state.lock().unwrap().clone();
        tokio::spawn(async move {
            let pump = |r: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
                let (parser, state) = (parser.clone(), state.clone());
                async move {
                    let Some(mut r) = r else { return };
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = r.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        let mut s = state.lock().unwrap();
                        parser.lock().unwrap().feed(&String::from_utf8_lossy(&buf[..n]), &mut s);
                    }
                }
            };
            let out = pump(child.stdout.take().map(|x| Box::new(x) as _));
            let err = pump(child.stderr.take().map(|x| Box::new(x) as _));
            let wait = async {
                tokio::join!(out, err);
                child.wait().await
            };
            let code = tokio::select! {
                r = wait => r.ok().and_then(|s| s.code()),
                _ = kill.cancelled() => None,
                _ = tokio::time::sleep(Duration::from_secs(15 * 60)) => None,
            };
            let ok = code == Some(0) && me.status(&a).await.logged_in;
            let mut s = state.lock().unwrap();
            s.ok = Some(ok);
            if !ok && s.error.is_none() {
                s.error = Some("Đăng nhập chưa thành công".into());
            }
            s.running = false;
        });
        Ok(snap)
    }

    /// Dán mã người dùng chép từ trang đăng nhập (Claude).
    pub async fn login_code(&self, id: &str, code: &str) -> Result<(), String> {
        let stdin = {
            let l = self.logins.lock().unwrap();
            match l.get(id) {
                Some(s) if s.state.lock().unwrap().running => s.stdin.clone(),
                _ => return Err("Không có lượt đăng nhập nào đang chờ".into()),
            }
        };
        let mut g = stdin.lock().await;
        if let Some(w) = g.as_mut() {
            let _ = w.write_all(format!("{}\n", code.trim()).as_bytes()).await;
            let _ = w.flush().await;
        }
        Ok(())
    }

    pub fn cancel_login(&self, id: &str) {
        if let Some(l) = self.logins.lock().unwrap().remove(id) {
            l.kill.cancel();
        }
    }

    pub fn kill_all(&self) {
        self.install_kill.cancel();
        let ids: Vec<String> = self.logins.lock().unwrap().keys().cloned().collect();
        for id in ids {
            self.cancel_login(&id);
        }
    }
}

/// `claude auth status` (JSON) → tình trạng.
pub fn parse_claude_status(out: &str) -> Status {
    let (Some(a), Some(b)) = (out.find('{'), out.rfind('}')) else { return Status::new(false, "Chưa đăng nhập") };
    if b < a {
        return Status::new(false, "Chưa đăng nhập");
    }
    let Ok(s) = serde_json::from_str::<Value>(&out[a..=b]) else { return Status::new(false, "Chưa đăng nhập") };
    if !crate::util::truthy(s.get("loggedIn")) {
        return Status::new(false, "Chưa đăng nhập");
    }
    let sub = s.get("subscriptionType").filter(|v| crate::util::truthy(Some(v))).map(|v| format!("Gói {}", crate::util::js(Some(v))));
    let email = s.get("email").filter(|v| crate::util::truthy(Some(v))).map(|v| crate::util::js(Some(v)));
    let d = [sub, email].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Status::new(true, if d.is_empty() { "Đã đăng nhập" } else { &d })
}

/// `codex login status` → tình trạng.
pub fn parse_codex_status(out: &str) -> Status {
    static IN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^Logged in").unwrap());
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)API key").unwrap());
    let ok = IN.is_match(out);
    Status::new(ok, if ok { if KEY.is_match(out) { "Khoá API" } else { "Đã đăng nhập" } } else { "Chưa đăng nhập" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chay_thang_khi_khong_phai_cmd() {
        let env: Env = [("A".to_string(), "1".to_string())].into();
        let (c, a, e) = launch(Path::new("/usr/bin/claude"), vec!["-p".into()], env.clone()).unwrap();
        assert_eq!((c, a, e), (PathBuf::from("/usr/bin/claude"), vec!["-p".to_string()], env));
    }

    #[test]
    fn cmd_cua_npm_goi_dung_file_khong_nham_node_exe() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("codex.cmd");
        std::fs::write(&f, "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n)\r\n\"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n").unwrap();
        if find_bin("node").is_some() {
            let (_, args, _) = launch(&f, vec!["exec".into()], Env::new()).unwrap();
            let expected = d.path().join("node_modules").join("@openai").join("codex").join("bin").join("codex.js");
            assert_eq!(args, vec![expected.to_string_lossy().into_owned(), "exec".into()]);
        }
        std::fs::write(&f, "@ECHO off\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n").unwrap();
        let expected_exe = d.path().join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe");
        assert_eq!(launch(&f, vec!["-p".into()], Env::new()).unwrap().0, expected_exe);
        std::fs::write(&f, "@ECHO off\r\n").unwrap();
        assert!(launch(&f, vec![], Env::new()).unwrap_err().contains("Không chạy được codex.cmd"));
    }

    #[test]
    fn doc_trang_thai_va_dang_nhap() {
        assert_eq!(parse_claude_status("warn\n{\"loggedIn\":true,\"subscriptionType\":\"max\",\"email\":\"a@b\"}\n").detail, "Gói max · a@b");
        assert!(!parse_claude_status("{\"loggedIn\":false}").logged_in);
        assert!(!parse_claude_status("lỗi").logged_in);
        assert_eq!(parse_codex_status("Logged in using an API key - sk-***").detail, "Khoá API");
        assert_eq!(parse_codex_status("Logged in using ChatGPT").detail, "Đã đăng nhập");
        assert!(!parse_codex_status("Not logged in").logged_in);

        let mut st = LoginState { running: true, ..Default::default() };
        let mut p = LoginParser::new("codex");
        p.feed("\x1b[1mOpen this link\x1b[0m https://auth.openai.com/codex/device\n", &mut st);
        p.feed("Enter code: \x1b[94mAB12-CD3", &mut st);
        p.feed("4E\x1b[0m\n", &mut st);
        assert_eq!(st.url.as_deref(), Some("https://auth.openai.com/codex/device"));
        assert_eq!(st.code.as_deref(), Some("AB12-CD34E"));
        assert!(!st.needs_code);
        let mut st = LoginState::default();
        let mut p = LoginParser::new("claude");
        p.feed("Browser didn't open? Use the url below:\nhttps://claude.ai/oauth/authorize?code=true&x=1\n\nPaste code here if prompted > ", &mut st);
        assert_eq!(st.url.as_deref(), Some("https://claude.ai/oauth/authorize?code=true&x=1"));
        assert!(st.needs_code && st.code.is_none());
    }

    #[test]
    fn them_sua_xoa_tai_khoan_khong_lo_khoa() {
        let d = tempfile::tempdir().unwrap();
        let mut a = Accounts::new(&d.path().join("ai"));
        a.home = d.path().to_path_buf();
        std::fs::create_dir_all(d.path().join(".claude-work")).unwrap();
        std::fs::write(d.path().join(".claude-work/.credentials.json"), "{}").unwrap();
        std::fs::create_dir_all(d.path().join(".claude-trong")).unwrap(); // chưa đăng nhập: không hiện
        let ids: Vec<String> = a.list().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, vec!["claude", "claude-work", "codex", "gemini", "openai", "ollama", "anthropic"]);
        let id = a.add("codex", "  Việc  ").unwrap();
        assert!(id.starts_with("codex-") && id.len() == 12, "{id}");
        assert!(a.add("khac", "").unwrap_err().contains("Chưa hỗ trợ"));
        let mut p = Map::new();
        p.insert("apiKey".into(), "  bi-mat ".into());
        p.insert("model".into(), "gpt-x".into());
        a.update(&id, &p).unwrap();
        a.update("gemini", &p).unwrap();
        let g = a.get(&id).unwrap();
        assert_eq!((g.label.as_str(), g.api_key.as_deref(), g.model.as_deref()), ("Việc", Some("bi-mat"), Some("gpt-x")));
        p.insert("apiKey".into(), "".into());
        p.insert("label".into(), "".into());
        a.update(&id, &p).unwrap();
        assert_eq!(a.get(&id).unwrap().api_key, None);
        assert_eq!(a.get(&id).unwrap().label, "Việc");
        assert_eq!(a.get("gemini").unwrap().api_key.as_deref(), Some("bi-mat"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&a.file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let home = a.get(&id).unwrap().home.unwrap();
        assert!(home.is_dir());
        assert!(a.remove("codex").unwrap_err().contains("có sẵn"));
        a.remove(&id).unwrap();
        assert!(!home.exists() && a.get(&id).is_none());
        let env = a.env(&Account { provider: "claude".into(), home: Some("/h".into()), api_key: Some("k".into()), ..Default::default() });
        assert_eq!((env["CLAUDE_CONFIG_DIR"].as_str(), env["ANTHROPIC_API_KEY"].as_str()), ("/h", "k"));
    }
}
