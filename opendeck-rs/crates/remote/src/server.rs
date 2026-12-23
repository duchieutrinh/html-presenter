//! Máy chủ HTTP/SSE (port của `RemoteServer` trong src/lib/remote.js).

use crate::model::{now_ms, rand_hex, Question, RemoteDeck, SharedAudience, Snapshot};
use crate::payload::{audience_payload, merged, presenter_payload, qr_svg, strip_notes};
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use axum::Router;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, watch};

/// Lệnh điện thoại diễn giả được phép gửi (POST /cmd).
pub const ALLOWED_CMDS: &[&str] = &[
    "next", "prev", "first", "last", "goto",
    "black", "white", "replay", "clearInk", "timerToggle", "timerReset", "end",
    "audienceQrMode", "audienceQrCycle",
    "qaToggle", "reactionsToggle", "qaAnswer", "qaAnswerBatch", "qaSpotlight", "qaDelete",
    "i18nToggle", "i18nAllow",
    "copilotRun", "copilotCancel", "copilotClear",
    "pollToggleShow", "pollClose",
];

/// Cảm xúc khán giả được phép gửi.
pub const REACTIONS: &[&str] = &["👍", "👏", "❤️", "❤", "💡", "❓"];

const PRESENTER_HTML: &str = include_str!("../assets/presenter.html");
const WATCH_HTML: &str = include_str!("../assets/watch.html");
const BODY_LIMIT: usize = 8192;
const LONG_POLL: Duration = Duration::from_secs(18);
const PING_EVERY: Duration = Duration::from_secs(8);
const PEER_TTL: Duration = Duration::from_secs(35);
const DRAW_LOG: usize = 120;
const REACT_GAP: Duration = Duration::from_millis(900);
const QA_GAP: Duration = Duration::from_millis(4000);

/// Điều điện thoại báo về app.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteEvent {
    /// Lệnh của diễn giả (đã lọc theo [`ALLOWED_CMDS`]). Lệnh qa*/poll* có thể chuyển cho
    /// `AudienceState::apply_cmd`.
    Cmd { name: String, arg: Value },
    /// Khán giả thả cảm xúc. App chỉ hiện khi đang chiếu và đang bật cảm xúc (như main.js).
    Reaction { emoji: String, at: i64 },
    /// Câu hỏi mới — đã được thêm vào `AudienceState` và máy chủ đã phát lại trạng thái.
    Question(Question),
    /// Phiếu bầu hợp lệ — đã được cộng vào `AudienceState` và máy chủ đã phát lại trạng thái.
    Vote { option: usize, voter: String },
    /// Số điện thoại diễn giả / khán giả đang kết nối thay đổi.
    ClientsChanged { clients: usize, audience_count: usize },
}

/// Thông tin hiện trong app (giống `status()` của remote.js; JSON camelCase như bản cũ).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    pub running: bool,
    /// Link cho điện thoại diễn giả (qua Internet nếu có đường hầm, không thì LAN).
    #[serde(rename = "url")]
    pub presenter_url: String,
    pub audience_url: String,
    pub lan_url: String,
    pub lan_audience_url: String,
    pub public_base: Option<String>,
    pub ip: String,
    pub port: u16,
    pub token: String,
    pub audience_code: String,
    #[serde(rename = "qrSvg")]
    pub presenter_qr_svg: String,
    pub audience_qr_svg: String,
    pub clients: usize,
    pub audience_count: usize,
}

/// Cấu hình khi bật máy chủ.
#[derive(Debug, Clone)]
pub struct RemoteConfig {
    /// Mặc định 0.0.0.0:0 (cổng ngẫu nhiên, mọi giao diện mạng).
    pub bind: SocketAddr,
    /// IP LAN in trong link/QR; None thì tự chọn ([`pick_lan_ip`]).
    pub lan_ip: Option<IpAddr>,
    /// Hỏi đáp + bình chọn dùng chung với app.
    pub audience: SharedAudience,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self { bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0), lan_ip: None, audience: crate::AudienceState::shared() }
    }
}

/// Chọn IP LAN hợp lý nhất (ưu tiên 192.168/10.x, Wi-Fi/Ethernet; tránh card ảo).
const APP_ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><rect width="512" height="512" rx="112" fill="#0f172a"/><rect x="112" y="148" width="288" height="184" rx="22" fill="none" stroke="#fff" stroke-width="28"/><path d="M256 332v52M196 392h120" stroke="#fff" stroke-width="28" stroke-linecap="round"/><path d="M232 200l56 40-56 40z" fill="#22c55e"/></svg>"##;

pub fn pick_lan_ip() -> String {
    let Ok(ifaces) = if_addrs::get_if_addrs() else { return "127.0.0.1".into() };
    let mut best: Option<(i32, String)> = None;
    for i in ifaces {
        let IpAddr::V4(ip) = i.ip() else { continue };
        if ip.is_loopback() { continue; }
        let s = ip.to_string();
        let name = i.name.to_ascii_lowercase();
        let score = lan_score(&s, &name);
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, s));
        }
    }
    best.map(|b| b.1).unwrap_or_else(|| "127.0.0.1".into())
}

pub(crate) fn lan_score(ip: &str, name: &str) -> i32 {
    let mut score = 1;
    let oct: Vec<u8> = ip.split('.').filter_map(|p| p.parse().ok()).collect();
    if ip.starts_with("192.168.") || ip.starts_with("10.") { score += 3; }
    else if oct.len() == 4 && oct[0] == 172 && (16..=31).contains(&oct[1]) { score += 2; }
    let n = name.to_ascii_lowercase();
    // tên card kiểu Windows/macOS (như bản cũ) + kiểu Linux (wlp…, enp…, eth…)
    if ["wifi", "wi-fi", "wlan", "ethernet", "en0", "eth0"].iter().any(|k| n.contains(k)) || n.starts_with("wl") || n.starts_with("en") || n.starts_with("eth") {
        score += 2;
    }
    if ["vethernet", "virtual", "vmware", "vbox", "docker", "wsl", "tailscale", "hamachi", "veth", "br-", "virbr"].iter().any(|k| n.contains(k)) {
        score -= 3;
    }
    score
}

#[derive(Clone)]
enum Bus {
    Update { presenter: Arc<String>, audience: Arc<String> },
    Draw(Arc<String>),
}

/// Hàm biến đổi HTML slide theo ngôn ngữ khán giả chọn (đặt từ app, giữ `remote` 0 dep nội bộ).
pub type SlideTranslator = Arc<dyn Fn(&std::path::Path, &str, &str, &str) -> String + Send + Sync>;

struct St {
    snapshot: Snapshot,
    deck: Option<Arc<RemoteDeck>>,
    translator: Option<SlideTranslator>,
    rev: u64,
    draw_seq: u64,
    draw_log: VecDeque<(u64, Value)>,
    last_react: HashMap<String, Instant>,
    last_qa: HashMap<String, Instant>,
    presenter_peers: HashMap<String, Instant>,
    audience_peers: HashMap<String, Instant>,
    last_counts: (usize, usize),
    public_base: Option<String>,
    /// phòng trên máy chủ phòng (ưu tiên hơn public_base)
    room: Option<RoomLink>,
    qr: (String, String, String, String), // url, audience url, qr, audience qr
}

/// Link của phòng trên máy chủ phòng: gốc `https://…/r/<mã>`, link khán giả cố định và QR máy chủ vẽ.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomLink { pub base: String, pub join_url: String, pub join_svg: String }

struct Inner {
    token: String,
    code: String,
    ip: String,
    port: u16,
    lan_base: String,
    st: Mutex<St>,
    audience: SharedAudience,
    events: mpsc::UnboundedSender<RemoteEvent>,
    bus: broadcast::Sender<Bus>,
    presenter_sse: AtomicUsize,
    audience_sse: AtomicUsize,
    shutdown: watch::Sender<bool>,
}

/// Máy chủ đang chạy. Các hàm không async dùng được từ luồng giao diện.
pub struct RemoteServer {
    inner: Arc<Inner>,
    task: tokio::task::JoinHandle<()>,
}

fn prune(map: &mut HashMap<String, Instant>) {
    map.retain(|_, t| t.elapsed() < PEER_TTL);
}

impl Inner {
    fn effective(&self, st: &St) -> Snapshot {
        let mut s = st.snapshot.clone();
        if let Ok(a) = self.audience.lock() { a.fill(&mut s); }
        s
    }
    fn counts(&self, st: &mut St) -> (usize, usize) {
        prune(&mut st.presenter_peers);
        prune(&mut st.audience_peers);
        (
            self.presenter_sse.load(Ordering::SeqCst).max(st.presenter_peers.len()),
            self.audience_sse.load(Ordering::SeqCst).max(st.audience_peers.len()),
        )
    }
    fn presenter_value(&self, st: &mut St) -> Value {
        let (_, aud) = self.counts(st);
        let s = self.effective(st);
        presenter_payload(st.rev, st.draw_seq, &s, aud, st.deck.as_deref())
    }
    fn audience_value(&self, st: &St) -> Value {
        let s = self.effective(st);
        audience_payload(st.rev, st.draw_seq, &s, st.deck.as_deref())
    }
    fn notify_counts(&self) {
        let mut st = self.st.lock().unwrap();
        let c = self.counts(&mut st);
        if c != st.last_counts {
            st.last_counts = c;
            let _ = self.events.send(RemoteEvent::ClientsChanged { clients: c.0, audience_count: c.1 });
        }
    }
    fn touch(&self, presenter: bool, cid: &str) {
        if cid.is_empty() { return; }
        {
            let mut st = self.st.lock().unwrap();
            let m = if presenter { &mut st.presenter_peers } else { &mut st.audience_peers };
            m.insert(cid.to_string(), Instant::now());
        }
        self.notify_counts();
    }
    fn broadcast(&self, snap: Option<&Snapshot>) {
        let mut st = self.st.lock().unwrap();
        if let Some(s) = snap {
            st.snapshot = s.clone();
            st.snapshot.max_reached = st.snapshot.max_reached.max(st.snapshot.index);
        }
        st.rev += 1;
        let presenter = Arc::new(self.presenter_value(&mut st).to_string());
        let audience = Arc::new(self.audience_value(&st).to_string());
        drop(st);
        let _ = self.bus.send(Bus::Update { presenter, audience });
    }
    fn rebuild_urls(&self, st: &mut St) {
        if let Some(r) = st.room.clone() {
            let url = format!("{}/?t={}", r.base, self.token);
            if st.qr.0 != url || st.qr.1 != r.join_url {
                let svg = if r.join_svg.trim_start().starts_with("<svg") { r.join_svg.clone() } else { qr_svg(&r.join_url) };
                st.qr = (url.clone(), r.join_url.clone(), qr_svg(&url), svg);
            }
            return;
        }
        let base = st.public_base.clone().unwrap_or_else(|| self.lan_base.clone());
        let url = format!("{base}/?t={}", self.token);
        let aurl = format!("{base}/watch?k={}", self.code);
        if st.qr.0 != url || st.qr.1 != aurl {
            st.qr = (url.clone(), aurl.clone(), qr_svg(&url), qr_svg(&aurl));
        }
    }
    fn info(&self) -> RemoteInfo {
        let mut st = self.st.lock().unwrap();
        self.rebuild_urls(&mut st);
        let (clients, audience_count) = self.counts(&mut st);
        RemoteInfo {
            running: true,
            presenter_url: st.qr.0.clone(),
            audience_url: st.qr.1.clone(),
            lan_url: format!("{}/?t={}", self.lan_base, self.token),
            lan_audience_url: format!("{}/watch?k={}", self.lan_base, self.code),
            public_base: st.public_base.clone(),
            ip: self.ip.clone(),
            port: self.port,
            token: self.token.clone(),
            audience_code: self.code.clone(),
            presenter_qr_svg: st.qr.2.clone(),
            audience_qr_svg: st.qr.3.clone(),
            clients,
            audience_count,
        }
    }
}

impl RemoteServer {
    /// Bật máy chủ (cần đang ở trong runtime tokio). Trả về máy chủ và kênh sự kiện cho app.
    pub async fn start(cfg: RemoteConfig) -> std::io::Result<(RemoteServer, mpsc::UnboundedReceiver<RemoteEvent>)> {
        let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
        let port = listener.local_addr()?.port();
        let ip = cfg.lan_ip.map(|i| i.to_string()).unwrap_or_else(pick_lan_ip);
        let (tx, rx) = mpsc::unbounded_channel();
        let (bus, _) = broadcast::channel(256);
        let (shutdown, mut sd_rx) = watch::channel(false);
        let inner = Arc::new(Inner {
            token: rand_hex(4),
            code: rand_hex(3),
            lan_base: format!("http://{ip}:{port}"),
            ip,
            port,
            st: Mutex::new(St {
                snapshot: Snapshot::default(),
                deck: None,
                translator: None,
                rev: 1,
                draw_seq: 0,
                draw_log: VecDeque::new(),
                last_react: HashMap::new(),
                last_qa: HashMap::new(),
                presenter_peers: HashMap::new(),
                audience_peers: HashMap::new(),
                last_counts: (0, 0),
                public_base: None,
                room: None,
                qr: Default::default(),
            }),
            audience: cfg.audience,
            events: tx,
            bus,
            presenter_sse: AtomicUsize::new(0),
            audience_sse: AtomicUsize::new(0),
            shutdown,
        });
        let app = Router::new().fallback(handle).with_state(inner.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>())
                .with_graceful_shutdown(async move { let _ = sd_rx.wait_for(|v| *v).await; })
                .await;
        });
        Ok((RemoteServer { inner, task }, rx))
    }

    pub fn info(&self) -> RemoteInfo { self.inner.info() }
    pub fn port(&self) -> u16 { self.inner.port }
    pub fn token(&self) -> &str { &self.inner.token }
    pub fn audience_code(&self) -> &str { &self.inner.code }
    pub fn audience(&self) -> SharedAudience { self.inner.audience.clone() }

    /// Bộ slide đang mở (None khi chưa mở). Gọi `broadcast` sau đó để điện thoại cập nhật.
    pub fn set_deck(&self, deck: Option<RemoteDeck>) {
        self.inner.st.lock().unwrap().deck = deck.map(Arc::new);
    }

    /// Gắn callback dịch HTML slide theo `i18n/<lang>.json` (chỉ áp khi diễn giả bật & cho phép mã ngôn ngữ).
    pub fn set_translator(&self, translator: Option<SlideTranslator>) {
        self.inner.st.lock().unwrap().translator = translator;
    }

    /// Phát trạng thái mới cho mọi điện thoại (SSE + long-poll). `qaList`/`poll` lấy từ
    /// `AudienceState` dùng chung, không lấy từ `snap`.
    pub fn broadcast(&self, snap: &Snapshot) { self.inner.broadcast(Some(snap)); }

    /// Nét vẽ / laser của diễn giả cho khán giả (`{type:"start"|"move"|"end"|"clear"|"laser",…}`).
    pub fn broadcast_draw(&self, ev: Value) {
        let mut st = self.inner.st.lock().unwrap();
        st.draw_seq += 1;
        let seq = st.draw_seq;
        st.draw_log.push_back((seq, ev.clone()));
        while st.draw_log.len() > DRAW_LOG { st.draw_log.pop_front(); }
        drop(st);
        let _ = self.inner.bus.send(Bus::Draw(Arc::new(ev.to_string())));
    }

    /// Địa chỉ Internet (đường hầm / URL tự nhập) dùng trong link và QR; None để về LAN.
    pub fn set_public_base(&self, base: Option<&str>) -> RemoteInfo {
        {
            let mut st = self.inner.st.lock().unwrap();
            st.public_base = base.map(|b| b.trim().trim_end_matches('/').to_string()).filter(|b| !b.is_empty());
        }
        self.inner.info()
    }

    /// Vào / rời phòng trên máy chủ phòng: link + QR khán giả lấy từ máy chủ đó.
    pub fn set_room(&self, room: Option<RoomLink>) -> RemoteInfo {
        self.inner.st.lock().unwrap().room = room;
        self.inner.info()
    }

    /// Tắt máy chủ: trả lời các long-poll đang chờ, đóng SSE. Trả về thông tin "đã tắt".
    pub async fn stop(self) -> RemoteInfo {
        let _ = self.inner.shutdown.send(true);
        let mut task = self.task;
        if tokio::time::timeout(Duration::from_secs(3), &mut task).await.is_err() {
            task.abort();
        }
        RemoteInfo::default()
    }
}

// ───────────────────────── HTTP ─────────────────────────

fn query_get(q: Option<&str>, key: &str) -> Option<String> {
    for pair in q?.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let dec = |s: &str| percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned();
        if dec(k) == key { return Some(dec(v)); }
    }
    None
}

fn resp(status: StatusCode, ctype: &'static str, body: impl Into<Body>) -> Response {
    let mut r = Response::new(body.into());
    *r.status_mut() = status;
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ctype));
    r
}
fn no_store(mut r: Response) -> Response {
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}
fn json_state(v: &Value) -> Response {
    no_store(resp(StatusCode::OK, "application/json; charset=utf-8", v.to_string()))
}
fn json_plain(status: StatusCode, v: Value) -> Response { resp(status, "application/json", v.to_string()) }
fn text(status: StatusCode, msg: &'static str) -> Response { resp(status, "text/plain; charset=utf-8", msg) }
fn empty(status: StatusCode) -> Response {
    let mut r = Response::new(Body::empty());
    *r.status_mut() = status;
    r
}
fn html(s: String) -> Response { no_store(resp(StatusCode::OK, "text/html; charset=utf-8", s)) }

fn client_ip(headers: &HeaderMap, addr: SocketAddr) -> String {
    headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| addr.ip().to_string())
}

fn parse_body(b: &Bytes) -> Option<Value> {
    if b.len() > BODY_LIMIT { return None; }
    if b.is_empty() { return Some(json!({})); }
    serde_json::from_slice(b).ok()
}

fn bad_body() -> Response { json_plain(StatusCode::BAD_REQUEST, json!({ "ok": false })) }

fn mime(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// Đường dẫn trong `root` (đã giải mã %), None nếu thoát ra ngoài.
fn safe_resolve(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    let mut any = false;
    for c in Path::new(rel.trim_start_matches('/')).components() {
        match c {
            Component::Normal(p) => { out.push(p); any = true; }
            Component::CurDir => {}
            _ => return None,
        }
    }
    any.then_some(out)
}

fn decode(s: &str) -> Option<String> { percent_decode_str(s).decode_utf8().ok().map(|c| c.into_owned()) }

/// `/watch/<code>/deck/<id>/<rel>` → (code, id, rel) còn mã hoá %.
fn split_deck_path(p: &str) -> Option<(&str, &str, &str)> {
    let rest = p.strip_prefix("/watch/")?;
    let (code, rest) = rest.split_once('/')?;
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let rest = rest.strip_prefix("deck/")?;
    let (id, rel) = rest.split_once('/')?;
    if id.is_empty() || rel.is_empty() { return None; }
    Some((code, id, rel))
}

/// Luồng SSE: đếm kết nối, bản tin đầu, rồi update/draw/ping cho tới khi đóng.
struct SseGuard { inner: Arc<Inner>, presenter: bool }
impl Drop for SseGuard {
    fn drop(&mut self) {
        let c = if self.presenter { &self.inner.presenter_sse } else { &self.inner.audience_sse };
        c.fetch_sub(1, Ordering::SeqCst);
        self.inner.notify_counts();
    }
}

fn sse(inner: Arc<Inner>, presenter: bool, first: String) -> Response {
    let rx = inner.bus.subscribe();
    let sd = inner.shutdown.subscribe();
    let c = if presenter { &inner.presenter_sse } else { &inner.audience_sse };
    c.fetch_add(1, Ordering::SeqCst);
    inner.notify_counts();
    let guard = SseGuard { inner, presenter };
    let tick = tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
    let init = (Some(first), rx, sd, tick, guard);
    let stream = futures_util::stream::unfold(init, move |(mut first, mut rx, mut sd, mut tick, guard)| async move {
        if let Some(f) = first.take() {
            return Some((Ok::<_, std::convert::Infallible>(Bytes::from(f)), (None, rx, sd, tick, guard)));
        }
        loop {
            if *sd.borrow() { return None; }
            tokio::select! {
                _ = sd.changed() => return None,
                _ = tick.tick() => {
                    return Some((Ok(Bytes::from_static(b"event: ping\ndata: 1\n\n")), (None, rx, sd, tick, guard)));
                }
                m = rx.recv() => match m {
                    Ok(Bus::Update { presenter: p, audience: a }) => {
                        let data = if guard.presenter { p } else { a };
                        return Some((Ok(Bytes::from(format!("event: update\ndata: {data}\n\n"))), (None, rx, sd, tick, guard)));
                    }
                    Ok(Bus::Draw(d)) => {
                        if guard.presenter { continue; }
                        return Some((Ok(Bytes::from(format!("event: draw\ndata: {d}\n\n"))), (None, rx, sd, tick, guard)));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    });
    let mut r = Response::new(Body::from_stream(stream));
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-transform"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}

/// Chờ tối đa 18 s một thay đổi; `draws` = true thì nét vẽ cũng đánh thức (long-poll khán giả).
async fn wait_change(inner: &Inner, mut rx: broadcast::Receiver<Bus>, draws: bool) {
    let mut sd = inner.shutdown.subscribe();
    if *sd.borrow() { return; }
    let _ = tokio::time::timeout(LONG_POLL, async {
        loop {
            tokio::select! {
                _ = sd.changed() => return,
                m = rx.recv() => match m {
                    Ok(Bus::Draw(_)) if !draws => continue,
                    _ => return,
                }
            }
        }
    }).await;
}

fn audience_poll_body(inner: &Inner, after_rev: u64, after_draw: u64) -> (bool, Value) {
    let st = inner.st.lock().unwrap();
    let draws: Vec<Value> = st.draw_log.iter().filter(|(s, _)| *s > after_draw).map(|(_, e)| e.clone()).collect();
    let changed = st.rev > after_rev;
    let any = changed || !draws.is_empty();
    let body = if changed {
        merged(inner.audience_value(&st), json!({ "rev": st.rev, "drawSeq": st.draw_seq, "changed": true, "draws": draws }))
    } else {
        json!({ "rev": st.rev, "drawSeq": st.draw_seq, "changed": false, "draws": draws })
    };
    (any, body)
}

fn num_q(q: Option<&str>, k: &str) -> u64 {
    query_get(q, k).and_then(|v| v.trim().parse::<f64>().ok()).filter(|f| f.is_finite() && *f > 0.0).map(|f| f as u64).unwrap_or(0)
}

async fn handle(
    State(inner): State<Arc<Inner>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let p = uri.path();
    let q = uri.query();
    let get = method == Method::GET;
    let post = method == Method::POST;

    if get && p == "/health" {
        return resp(StatusCode::OK, "text/plain", "ok");
    }
    // cài trang xem lên màn hình chính điện thoại (PWA); start_url tương đối nên chạy cả qua máy chủ phòng
    if get && p == "/manifest.webmanifest" {
        let k: String = query_get(q, "k").unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).take(32).collect();
        let m = json!({
            "name": "OpenDeck · Xem trình chiếu", "short_name": "OpenDeck", "display": "standalone",
            "start_url": format!("watch?k={k}"), "scope": "./", "background_color": "#0f172a", "theme_color": "#0f172a",
            "icons": [{ "src": "app-icon.svg", "sizes": "any", "type": "image/svg+xml", "purpose": "any maskable" }]
        });
        return resp(StatusCode::OK, "application/manifest+json", m.to_string());
    }
    if get && p == "/app-icon.svg" {
        return resp(StatusCode::OK, "image/svg+xml", APP_ICON_SVG);
    }

    // ───── Khán giả (/watch…) ─────
    if p == "/watch" || p.starts_with("/watch/") {
        let deck_match = split_deck_path(p);
        let supplied = match deck_match { Some((c, _, _)) => Some(c.to_string()), None => query_get(q, "k") };
        if supplied.as_deref() != Some(inner.code.as_str()) {
            return text(StatusCode::FORBIDDEN, "Mã truy cập khán giả không hợp lệ.");
        }
        if get && p == "/watch" {
            let code = serde_json::to_string(&inner.code).unwrap();
            return html(WATCH_HTML.replacen("\"__HP_CODE__\"", &code, 1));
        }
        if get && p == "/watch/state" {
            let cid: String = query_get(q, "cid").unwrap_or_default().chars().take(64).collect();
            inner.touch(false, &cid);
            let v = inner.audience_value(&inner.st.lock().unwrap());
            return json_state(&v);
        }
        if get && p == "/watch/poll" {
            let after_rev = num_q(q, "v");
            let after_draw = num_q(q, "d");
            let cid: String = query_get(q, "cid").unwrap_or_else(|| client_ip(&headers, addr)).chars().take(64).collect();
            inner.touch(false, &cid);
            let rx = inner.bus.subscribe();
            let (any, body) = audience_poll_body(&inner, after_rev, after_draw);
            if any { return json_state(&body); }
            wait_change(&inner, rx, true).await;
            return json_state(&audience_poll_body(&inner, after_rev, after_draw).1);
        }
        if get && p == "/watch/events" {
            let first = format!("event: update\ndata: {}\n\n", inner.audience_value(&inner.st.lock().unwrap()));
            return sse(inner.clone(), false, first);
        }
        if get && (deck_match.is_some() || p.starts_with("/watch/deck/")) {
            return serve_deck_file(&inner, p, q, deck_match).await;
        }
        if post && p == "/watch/react" {
            let ip = client_ip(&headers, addr);
            {
                let st = inner.st.lock().unwrap();
                if st.last_react.get(&ip).is_some_and(|t| t.elapsed() < REACT_GAP) {
                    return json_plain(StatusCode::TOO_MANY_REQUESTS, json!({ "ok": false, "error": "Thao tác hơi nhanh, vui lòng đợi chút." }));
                }
            }
            let Some(j) = parse_body(&body) else { return bad_body() };
            let emoji = j.get("emoji").and_then(Value::as_str).unwrap_or("");
            if !REACTIONS.contains(&emoji) {
                return json_plain(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": "Cảm xúc không hợp lệ." }));
            }
            inner.st.lock().unwrap().last_react.insert(ip, Instant::now());
            let _ = inner.events.send(RemoteEvent::Reaction { emoji: emoji.to_string(), at: now_ms() });
            return json_plain(StatusCode::OK, json!({ "ok": true }));
        }
        if post && p == "/watch/qa" {
            if !inner.st.lock().unwrap().snapshot.qa_open {
                return json_plain(StatusCode::FORBIDDEN, json!({ "ok": false, "error": "Diễn giả đang tạm khoá đặt câu hỏi." }));
            }
            let ip = client_ip(&headers, addr);
            if inner.st.lock().unwrap().last_qa.get(&ip).is_some_and(|t| t.elapsed() < QA_GAP) {
                return json_plain(StatusCode::TOO_MANY_REQUESTS, json!({ "ok": false, "error": "Vui lòng chờ vài giây trước khi gửi câu hỏi tiếp." }));
            }
            let Some(j) = parse_body(&body) else { return bad_body() };
            let field = |k: &str, n: usize| -> String {
                let s = match j.get(k) { Some(Value::String(s)) => s.clone(), Some(Value::Null) | None => String::new(), Some(v) => v.to_string() };
                s.trim().chars().take(n).collect::<String>().trim_end().to_string()
            };
            let text_ = field("text", 300);
            let author = field("author", 40);
            if text_.is_empty() {
                return json_plain(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": "Nội dung câu hỏi trống." }));
            }
            let (max_allowed, total_slides) = {
                let mut st = inner.st.lock().unwrap();
                st.last_qa.insert(ip, Instant::now());
                let mr = st.snapshot.index.max(st.snapshot.max_reached) + 1;
                let tot = st.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0);
                (mr, tot)
            };
            let asked_slide = j
                .get("slide")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().filter(|f| f.is_finite() && *f >= 1.0 && f.fract() == 0.0).map(|f| f as u64)))
                .map(|n| n as usize)
                .filter(|&n| n >= 1)
                .map(|n| {
                    let cap = if total_slides > 0 { max_allowed.min(total_slides) } else { max_allowed };
                    n.min(cap.max(1))
                });
            let qn = inner.audience.lock().unwrap().submit_question_at(&author, &text_, asked_slide);
            inner.broadcast(None);
            let _ = inner.events.send(RemoteEvent::Question(qn));
            return json_plain(StatusCode::OK, json!({ "ok": true }));
        }
        if post && p == "/watch/vote" {
            let Some(j) = parse_body(&body) else { return bad_body() };
            // như JS: String(j.voterId || clientIp(req))
            let voter: String = match j.get("voterId") {
                None | Some(Value::Null) | Some(Value::Bool(false)) => client_ip(&headers, addr),
                Some(Value::String(s)) if s.is_empty() => client_ip(&headers, addr),
                Some(Value::Number(n)) if n.as_f64() == Some(0.0) => client_ip(&headers, addr),
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
            }.chars().take(64).collect();
            let opt = j.get("option").cloned().unwrap_or(Value::Null);
            let opt = match &opt { Value::String(s) => s.trim().parse::<f64>().map(|f| json!(f)).unwrap_or(Value::Null), o => o.clone() };
            let ok = inner.audience.lock().unwrap().poll_vote(&opt, &voter);
            if ok {
                inner.broadcast(None);
                let _ = inner.events.send(RemoteEvent::Vote { option: opt.as_f64().unwrap_or(0.0) as usize, voter });
                return json_plain(StatusCode::OK, json!({ "ok": true }));
            }
            return json_plain(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": "Không thể bình chọn." }));
        }
        return empty(StatusCode::NOT_FOUND);
    }

    // ───── Diễn giả (/?t=…) ─────
    if query_get(q, "t").as_deref() != Some(inner.token.as_str()) {
        return text(StatusCode::FORBIDDEN, "Token không hợp lệ.");
    }
    if get && p == "/" {
        let tok = serde_json::to_string(&inner.token).unwrap();
        return html(PRESENTER_HTML.replacen("\"__HP_TOKEN__\"", &tok, 1));
    }
    if get && p == "/state" {
        let cid: String = query_get(q, "cid").unwrap_or_default().chars().take(64).collect();
        inner.touch(true, &cid);
        let v = inner.presenter_value(&mut inner.st.lock().unwrap());
        return json_state(&v);
    }
    if get && p == "/poll" {
        let after_rev = num_q(q, "v");
        let cid: String = query_get(q, "cid").unwrap_or_else(|| client_ip(&headers, addr)).chars().take(64).collect();
        inner.touch(true, &cid);
        let rx = inner.bus.subscribe();
        let body = |inner: &Inner| {
            let mut st = inner.st.lock().unwrap();
            let rev = st.rev;
            if rev > after_rev {
                (true, merged(json!({ "rev": rev, "changed": true }), inner.presenter_value(&mut st)))
            } else {
                (false, json!({ "rev": rev, "changed": false }))
            }
        };
        let (changed, b) = body(&inner);
        if changed { return json_state(&b); }
        wait_change(&inner, rx, false).await;
        return json_state(&body(&inner).1);
    }
    if get && p == "/events" {
        let first = format!("event: update\ndata: {}\n\n", inner.presenter_value(&mut inner.st.lock().unwrap()));
        return sse(inner.clone(), true, first);
    }
    if post && p == "/cmd" {
        let Some(j) = parse_body(&body) else { return bad_body() };
        let name = j.get("type").and_then(Value::as_str).unwrap_or("");
        if !ALLOWED_CMDS.contains(&name) {
            return json_plain(StatusCode::BAD_REQUEST, json!({ "ok": false, "error": "Unsupported cmd" }));
        }
        let _ = inner.events.send(RemoteEvent::Cmd { name: name.to_string(), arg: j.get("arg").cloned().unwrap_or(Value::Null) });
        return json_plain(StatusCode::OK, json!({ "ok": true }));
    }
    empty(StatusCode::NOT_FOUND)
}

async fn serve_deck_file(inner: &Inner, p: &str, q: Option<&str>, deck_match: Option<(&str, &str, &str)>) -> Response {
    let (deck_id, rel) = match deck_match {
        Some((_, id, rel)) => match (decode(id), decode(rel)) {
            (Some(a), Some(b)) => (a, b),
            _ => return bad_body(),
        },
        None => {
            let Some(dp) = decode(p) else { return bad_body() };
            let parts: Vec<&str> = dp.split('/').collect();
            (parts.get(3).copied().unwrap_or("").to_string(), parts.get(4..).map(|r| r.join("/")).unwrap_or_default())
        }
    };
    let req_lang = query_get(q, "lang").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
    let (deck, max_r, translator, lang_allowed) = {
        let st = inner.st.lock().unwrap();
        let allowed = st.snapshot.i18n_open
            && req_lang.as_deref().is_some_and(|code| st.snapshot.i18n_langs.iter().any(|l| l.code.eq_ignore_ascii_case(code)));
        (st.deck.clone(), st.snapshot.index.max(st.snapshot.max_reached), st.translator.clone(), allowed)
    };
    let Some(d) = deck.filter(|d| d.id.is_empty() || d.id == deck_id) else {
        return resp(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "Deck not found");
    };
    let norm = rel.trim_start_matches('/');
    if let Some(idx) = d.slides.iter().position(|s| s.file == norm) {
        if idx > max_r {
            return text(StatusCode::FORBIDDEN, "Slide chưa được trình chiếu.");
        }
    }
    let not_found = || resp(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", "Not found");
    let Some(file) = safe_resolve(&d.root, &rel) else { return not_found() };
    match tokio::fs::metadata(&file).await {
        Ok(m) if m.is_file() => {}
        _ => return not_found(),
    }
    let ct = mime(&file);
    if ct.starts_with("text/html") {
        return match tokio::fs::read(&file).await {
            Ok(b) => {
                let raw = String::from_utf8_lossy(&b).into_owned();
                let rendered = if lang_allowed {
                    if let (Some(tr), Some(code)) = (translator, req_lang.as_deref()) {
                        tr(&d.root, norm, code, &raw)
                    } else {
                        raw
                    }
                } else {
                    raw
                };
                // Luôn bỏ ghi chú diễn giả SAU bước dịch để không rò rỉ ghi chú ở bất kỳ ngôn ngữ nào.
                html(strip_notes(&rendered))
            }
            Err(_) => not_found(),
        };
    }
    match tokio::fs::File::open(&file).await {
        Ok(f) => resp(StatusCode::OK, ct, Body::from_stream(tokio_util::io::ReaderStream::new(f))),
        Err(_) => not_found(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_path_split() {
        assert_eq!(split_deck_path("/watch/abc123/deck/d1/slides/01.html"), Some(("abc123", "d1", "slides/01.html")));
        assert_eq!(split_deck_path("/watch/deck/d1/slides/01.html"), None);
        assert_eq!(split_deck_path("/watch/zz/deck/d1/x"), None);
    }

    #[test]
    fn resolve_stays_inside() {
        let r = Path::new("/r");
        assert_eq!(safe_resolve(r, "slides/a.html"), Some(PathBuf::from("/r/slides/a.html")));
        assert_eq!(safe_resolve(r, "../etc/passwd"), None);
        assert_eq!(safe_resolve(r, "a/../../x"), None);
    }

    #[test]
    fn lan_scoring() {
        assert!(lan_score("192.168.1.4", "wlp2s0") > lan_score("172.17.0.1", "docker0"));
        assert!(lan_score("10.0.0.2", "eth0") > lan_score("100.64.0.2", "tailscale0"));
    }

    #[test]
    fn query_parsing() {
        assert_eq!(query_get(Some("t=ab&cid=x%20y"), "cid").as_deref(), Some("x y"));
        assert_eq!(query_get(Some("t=ab"), "k"), None);
    }
}
