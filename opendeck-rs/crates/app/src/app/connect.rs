//! Hộp "Tài khoản AI" (connect.js): đăng nhập, khoá API, kiểm tra, mô hình mặc định, thêm/xoá tài khoản.

use super::{App, Msg};
use iced::Task;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum Ac {
    Open,
    Close,
    Use(String),
    Check(String),
    Checked(String, Result<u64, String>),
    ShowKey(String),
    Login(String),
    LoginState(String, Result<Value, String>),
    Cancel(String),
    Install(String),
    InstallState(String, Result<Value, String>),
    KeyInput(String, String),
    KeySubmit(String),
    BaseInput(String, String),
    ApiSave(String),
    CodeInput(String, String),
    CodeSubmit(String),
    Model(String, String),
    ModelInput(String, String),
    ModelSubmit(String),
    Models(String, Vec<(String, String)>),
    More(String),
    Logout(String),
    Remove(String),
    Add(String),
    NoKey(String),
    /// gọi xong: đọc lại danh sách (id = tài khoản để báo lỗi; connected = vừa nối được)
    Done(String, bool, Result<Value, String>),
    Accounts(Value),
    // GĐ 2a: Hybrid Smart Routing & Đồng hồ token
    AutoRoute(bool),
    SlotStrong(String),
    SlotFast(String),
    LowSpec(bool),
    ConfirmThreshold(String),
}

#[derive(Default)]
pub struct Check { pub running: bool, pub ms: Option<u64>, pub error: Option<String> }

#[derive(Default)]
pub struct Connect {
    pub open: bool,
    pub loaded: bool,
    pub can_install: bool,
    pub logins: HashMap<String, Value>,
    pub installs: HashMap<String, Value>,
    pub key_open: HashSet<String>,
    pub errs: HashMap<String, String>,
    pub more: HashSet<String>,
    pub checks: HashMap<String, Check>,
    pub models: HashMap<String, Vec<(String, String)>>,
    pub custom: HashSet<String>,
    pub keys: HashMap<String, String>,
    pub bases: HashMap<String, String>,
    pub codes: HashMap<String, String>,
    pub model_in: HashMap<String, String>,
    pub remove_sure: Option<String>,
    pub polled: Option<Instant>,
    pub booted: bool,
}

impl Connect {
    pub fn usable(&self, a: &Value) -> bool {
        a["status"]["loggedIn"].as_bool().unwrap_or(false) && !self.checks.get(a["id"].as_str().unwrap_or("")).is_some_and(|c| c.error.is_some())
    }
}

impl App {
    fn ac_call(&self, name: &'static str, args: Vec<Value>, id: String, connected: bool) -> Task<Msg> {
        let svc = self.ai.svc.clone();
        Task::perform(async move { svc.api(name, args).await.map_err(|e| e.to_string()) }, move |r| Msg::Ac(Ac::Done(id.clone(), connected, r)))
    }

    fn ac_refresh(&self) -> Task<Msg> {
        let svc = self.ai.svc.clone();
        Task::perform(async move { svc.accounts_view(false).await }, |v| Msg::Ac(Ac::Accounts(v)))
    }

    fn ac_check(&mut self, id: String) -> Task<Msg> {
        self.ai.conn.checks.insert(id.clone(), Check { running: true, ..Default::default() });
        let svc = self.ai.svc.clone();
        Task::perform(async move { svc.check(&id).await.map_err(|e| e.to_string()).map(|ms| (id.clone(), ms)).map_err(|e| (id, e)) },
            |r| match r { Ok((id, ms)) => Msg::Ac(Ac::Checked(id, Ok(ms))), Err((id, e)) => Msg::Ac(Ac::Checked(id, Err(e))) })
    }

    fn ac_use(&mut self, id: &str) {
        self.ai.account = id.to_string();
        self.prefs.set_ai_account(id);
        self.save_prefs();
    }

    /// Mô hình của các tài khoản đã đăng nhập (đọc một lần).
    fn ac_models(&mut self) -> Task<Msg> {
        let mut t = vec![];
        for a in self.ai.accounts.clone() {
            let id = a["id"].as_str().unwrap_or("").to_string();
            if !a["status"]["loggedIn"].as_bool().unwrap_or(false) || self.ai.conn.models.contains_key(&id) { continue }
            self.ai.conn.models.insert(id.clone(), vec![]);
            let svc = self.ai.svc.clone();
            t.push(Task::perform(async move {
                let l = svc.models(&id).await.map(|v| v.into_iter().map(|m| (m.id, m.name)).collect()).unwrap_or_default();
                (id, l)
            }, |(id, l)| Msg::Ac(Ac::Models(id, l))));
        }
        Task::batch(t)
    }

    /// Đăng nhập/cài đặt đang chạy: hỏi trạng thái mỗi 1,2 giây.
    pub(super) fn ac_poll(&mut self) -> Task<Msg> {
        let c = &self.ai.conn;
        let busy_login: Vec<String> = c.logins.iter().filter(|(_, l)| l["running"].as_bool().unwrap_or(false)).map(|(k, _)| k.clone()).collect();
        let busy_inst: Vec<String> = c.installs.iter().filter(|(_, l)| l["running"].as_bool().unwrap_or(false)).map(|(k, _)| k.clone()).collect();
        if busy_login.is_empty() && busy_inst.is_empty() { return Task::none() }
        if c.polled.is_some_and(|t| t.elapsed() < Duration::from_millis(1200)) { return Task::none() }
        self.ai.conn.polled = Some(Instant::now());
        let mut t = vec![];
        for id in busy_login {
            let svc = self.ai.svc.clone();
            t.push(Task::perform(async move { let r = svc.api("loginState", vec![id.clone().into()]).await.map_err(|e| e.to_string()); (id, r) }, |(id, r)| Msg::Ac(Ac::LoginState(id, r))));
        }
        for p in busy_inst {
            let svc = self.ai.svc.clone();
            t.push(Task::perform(async move { let r = svc.api("installState", vec![p.clone().into()]).await.map_err(|e| e.to_string()); (p, r) }, |(p, r)| Msg::Ac(Ac::InstallState(p, r))));
        }
        Task::batch(t)
    }

    fn connected(&mut self, id: String) -> Task<Msg> {
        let cur_ok = self.ai.accounts.iter().any(|a| a["id"].as_str() == Some(self.ai.account.as_str()) && self.ai.conn.usable(a));
        if !cur_ok { self.ac_use(&id) }
        Task::batch([self.ac_refresh(), self.ac_check(id)])
    }

    pub(super) fn connect_update(&mut self, m: Ac) -> Task<Msg> {
        let c = &mut self.ai.conn;
        match m {
            Ac::Open => { c.open = true; self.menu = None; Task::batch([self.ac_refresh(), self.sync()]) }
            Ac::Close => { c.open = false; self.sync() }
            Ac::Use(id) => { self.ac_use(&id); Task::none() }
            Ac::Check(id) => self.ac_check(id),
            Ac::Checked(id, r) => {
                if r.is_ok() { self.prefs.set_ai_ok(&id); self.save_prefs(); }
                let c = &mut self.ai.conn;
                c.checks.insert(id, match r { Ok(ms) => Check { ms: Some(ms), ..Default::default() }, Err(e) => Check { error: Some(e), ..Default::default() } });
                Task::none()
            }
            Ac::ShowKey(id) => { c.key_open.insert(id); Task::none() }
            Ac::Login(id) => {
                c.errs.remove(&id);
                c.logins.insert(id.clone(), json!({"running": true}));
                let svc = self.ai.svc.clone();
                Task::perform(async move { let r = svc.api("login", vec![id.clone().into()]).await.map_err(|e| e.to_string()); (id, r) }, |(id, r)| Msg::Ac(Ac::LoginState(id, r)))
            }
            Ac::LoginState(id, r) => match r {
                Err(e) => { c.logins.remove(&id); c.errs.insert(id, e); self.ac_refresh() }
                Ok(v) => {
                    let l = v["login"].clone();
                    if l.is_null() { c.logins.remove(&id); return self.ac_refresh() }
                    if l["running"].as_bool().unwrap_or(false) { c.logins.insert(id, l); return Task::none() }
                    if l["ok"].as_bool() == Some(true) { c.logins.remove(&id); self.ac_use(&id); return self.connected(id) }
                    c.logins.insert(id, l);
                    self.ac_refresh()
                }
            },
            Ac::Cancel(id) => { c.logins.remove(&id); self.ac_call("loginCancel", vec![id.clone().into()], id, false) }
            Ac::Install(p) => {
                c.installs.insert(p.clone(), json!({"running": true}));
                let svc = self.ai.svc.clone();
                Task::perform(async move { let r = svc.api("install", vec![p.clone().into()]).await.map_err(|e| e.to_string()); (p, r) }, |(p, r)| Msg::Ac(Ac::InstallState(p, r)))
            }
            Ac::InstallState(p, r) => {
                match r {
                    Ok(v) if !v["install"].is_null() => { let run = v["install"]["running"].as_bool().unwrap_or(false); c.installs.insert(p, v["install"].clone()); if run { return Task::none() } }
                    Ok(_) => { c.installs.remove(&p); }
                    Err(e) => { c.installs.insert(p, json!({"running": false, "error": e})); }
                }
                self.ac_refresh()
            }
            Ac::KeyInput(id, v) => { c.keys.insert(id, v); Task::none() }
            Ac::KeySubmit(id) => {
                let v = c.keys.get(&id).map(|s| s.trim().to_string()).unwrap_or_default();
                if v.is_empty() { return Task::none() }
                c.keys.remove(&id);
                c.key_open.remove(&id);
                self.ac_call("updateAccount", vec![id.clone().into(), json!({"apiKey": v})], id, true)
            }
            Ac::BaseInput(id, v) => { c.bases.insert(id, v); Task::none() }
            Ac::ApiSave(id) => {
                let info = self.ai.accounts.iter().find(|a| a["id"].as_str() == Some(id.as_str())).cloned();
                let provider = info.as_ref().and_then(|a| a["provider"].as_str()).unwrap_or("").to_string();
                let def_base = info.as_ref().and_then(|a| a["defaultBaseUrl"].as_str()).unwrap_or("").to_string();
                let key = c.keys.remove(&id).map(|s| s.trim().to_string()).unwrap_or_default();
                let base_raw = c.bases.remove(&id).map(|s| s.trim().to_string());
                let model = c.model_in.remove(&id).map(|s| s.trim().to_string()).unwrap_or_default();
                let mut patch = serde_json::Map::new();
                if let Some(b) = base_raw {
                    patch.insert("baseUrl".into(), json!(b));
                } else if provider == "ollama" && !def_base.is_empty() && info.as_ref().and_then(|a| a["baseUrl"].as_str()).unwrap_or("").is_empty() {
                    patch.insert("baseUrl".into(), json!(def_base));
                }
                if !key.is_empty() { patch.insert("apiKey".into(), json!(key)); }
                if !model.is_empty() { patch.insert("model".into(), json!(model)); }
                if patch.is_empty() { return Task::none() }
                c.key_open.remove(&id);
                c.models.remove(&id);
                self.ac_call("updateAccount", vec![id.clone().into(), Value::Object(patch)], id, true)
            }
            Ac::CodeInput(id, v) => { c.codes.insert(id, v); Task::none() }
            Ac::CodeSubmit(id) => {
                let v = c.codes.remove(&id).map(|s| s.trim().to_string()).unwrap_or_default();
                if v.is_empty() { return Task::none() }
                self.ac_call("loginCode", vec![id.clone().into(), v.into()], id, false)
            }
            Ac::Model(id, v) => {
                if v == "__custom" { c.custom.insert(id); return Task::none() }
                c.custom.remove(&id);
                self.ac_call("updateAccount", vec![id.clone().into(), json!({"model": v})], id, false)
            }
            Ac::ModelInput(id, v) => { c.model_in.insert(id, v); Task::none() }
            Ac::ModelSubmit(id) => {
                let v = c.model_in.remove(&id).unwrap_or_default();
                c.custom.remove(&id);
                self.ac_call("updateAccount", vec![id.clone().into(), json!({"model": v.trim()})], id, false)
            }
            Ac::Models(id, l) => { c.models.insert(id, l); Task::none() }
            Ac::More(id) => { if !c.more.remove(&id) { c.more.insert(id); } Task::none() }
            Ac::Logout(id) => { c.checks.remove(&id); self.ac_call("logout", vec![id.clone().into()], id, false) }
            Ac::Remove(id) => {
                if c.remove_sure.as_deref() != Some(id.as_str()) { c.remove_sure = Some(id); return Task::none() }
                c.remove_sure = None;
                self.ac_call("removeAccount", vec![id.clone().into()], id, false)
            }
            Ac::Add(p) => {
                let n = self.ai.accounts.iter().filter(|a| a["provider"].as_str() == Some(p.as_str())).count() + 1;
                let name = format!("{} {n}", crate::ui::start::provider(&p).0);
                let svc = self.ai.svc.clone();
                Task::perform(async move { svc.api("addAccount", vec![p.into(), name.into()]).await.map_err(|e| e.to_string()) }, |r| Msg::Ac(Ac::Done(String::new(), false, r)))
            }
            Ac::NoKey(id) => {
                let patch = if self.ai.accounts.iter().any(|a| a["id"].as_str() == Some(id.as_str()) && a["provider"].as_str() == Some("ollama")) {
                    json!({"apiKey": "", "baseUrl": "", "model": ""})
                } else {
                    json!({"apiKey": ""})
                };
                c.models.remove(&id);
                self.ac_call("updateAccount", vec![id.clone().into(), patch], id, false)
            }
            Ac::Done(id, connected, r) => {
                match r {
                    Ok(v) => {
                        if let Some(nid) = v["id"].as_str() { c.key_open.insert(nid.to_string()); }
                        if connected { return self.connected(id) }
                    }
                    Err(e) => { if !id.is_empty() { c.errs.insert(id, e); } else { self.toast(e) } }
                }
                self.ac_refresh()
            }
            Ac::Accounts(v) => {
                c.loaded = true;
                c.can_install = v["canInstall"].as_bool().unwrap_or(false);
                let list = v["list"].as_array().cloned().unwrap_or_default();
                let want = Some(self.ai.account.clone()).filter(|s| !s.is_empty()).or_else(|| self.prefs.ai_account());
                self.ai.set_accounts(list, want);
                self.ac_models()
            }
            Ac::AutoRoute(on) => {
                self.prefs.set_ai_auto_route(on);
                self.save_prefs();
                Task::none()
            }
            Ac::SlotStrong(v) => {
                self.prefs.set_ai_slot_strong((!v.is_empty()).then_some(v.as_str()));
                self.save_prefs();
                Task::none()
            }
            Ac::SlotFast(v) => {
                self.prefs.set_ai_slot_fast((!v.is_empty()).then_some(v.as_str()));
                self.save_prefs();
                Task::none()
            }
            Ac::LowSpec(on) => {
                self.prefs.set_low_spec_mode(on);
                self.save_prefs();
                Task::none()
            }
            Ac::ConfirmThreshold(raw) => {
                let digits: String = raw.chars().filter(|ch| ch.is_ascii_digit()).take(6).collect();
                self.ai.threshold_in = digits.clone();
                if let Ok(v) = digits.parse::<usize>() {
                    if v >= ai::router::MIN_CONFIRM_THRESHOLD {
                        self.prefs.set_ai_confirm_threshold(v);
                        self.save_prefs();
                    }
                }
                Task::none()
            }
        }
    }
}
