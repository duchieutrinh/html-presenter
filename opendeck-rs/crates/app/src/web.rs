//! Webview (wry) gắn làm con của cửa sổ Iced. Mỗi webview nạp "sân khấu" `__od/stage.html`
//! (bridge WASM điều khiển hai iframe, chuyển cảnh, co giãn) rồi nhận lệnh `__od.show(...)`.
//! WebView không chuyển luồng được nên giữ trong thread_local trên luồng chính.

use crate::layout::R;
use deck::{mime, resolve, Deck};
use iced::{window, Task};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, OnceLock, RwLock};
use wry::raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};
use wry::{dpi, http, Rect, WebView, WebViewBuilder};

static BRIDGE_JS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/bridge/bridge.js"));
static BRIDGE_WASM: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/bridge/bridge_bg.wasm"));
static STAGE_HTML: &str = include_str!("../assets/stage.html");
static EDIT_HTML: &str = include_str!("../assets/edit.html");

/// Chỗ đặt webview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// slide xem trước ở màn bộ slide
    Preview,
    /// slide đang chiếu ở màn người trình bày
    Cur,
    /// ô "Tiếp theo"
    Next,
    /// cửa sổ khán giả
    Audience,
    /// màn sửa slide (`__od/edit.html`: khung sửa + bảng thuộc tính)
    Edit,
}

impl Slot {
    /// Tham số sân khấu cho từng chỗ.
    pub fn stage_query(self, w: u32, h: u32) -> String {
        let extra = match self {
            Slot::Preview => "look=home&pad=28&fadems=250",
            Slot::Cur => "look=presenter&fadems=350",
            Slot::Next => "look=next&mode=final&fade=0&freeze=1",
            Slot::Audience => "look=audience&fadems=350",
            Slot::Edit => "",
        };
        format!("?w={w}&h={h}&{extra}")
    }
}

thread_local! {
    static VIEWS: RefCell<HashMap<Slot, WebView>> = RefCell::new(HashMap::new());
    #[cfg(target_os = "windows")]
    static WEB_CTX: RefCell<Option<wry::WebContext>> = const { RefCell::new(None) };
}

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Đặt thư mục dữ liệu riêng cho WebView2 (trên Windows), giữ tách biệt khi dùng OPENDECK_HOME
/// và tránh lỗi quyền ghi khi cài trong Program Files.
pub fn set_cache_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir);
}

/// Gốc URL của giao thức `deck`: WebView2 (Windows) ánh xạ sang `http://deck.localhost`.
pub fn deck_origin() -> &'static str {
    #[cfg(target_os = "windows")]
    { "http://deck.localhost" }
    #[cfg(not(target_os = "windows"))]
    { "deck://localhost" }
}

/// Trình sửa của bộ slide đang mở (crate `edit`); `?hpedit` phục vụ trang có đánh số phần tử.
pub static EDITOR: std::sync::Mutex<Option<edit::Editor>> = std::sync::Mutex::new(None);
/// Bộ nhớ đệm bản dịch đang kích hoạt trong RAM để không đọc đĩa/parse JSON mỗi khung hình.
static ACTIVE_TRANS: RwLock<Option<(String, Arc<edit::i18n::DeckTranslation>)>> = RwLock::new(None);

pub fn set_active_translation(tr: Option<edit::i18n::DeckTranslation>) {
    if let Ok(mut g) = ACTIVE_TRANS.write() {
        *g = tr.map(|t| (t.lang.clone(), Arc::new(t)));
    }
}

pub fn set_active_lang(lang: Option<String>) {
    if lang.is_none() {
        set_active_translation(None);
    }
}

#[allow(dead_code)]
pub fn active_lang() -> Option<String> {
    ACTIVE_TRANS.read().ok().and_then(|g| g.as_ref().map(|(l, _)| l.clone()))
}

/// Bộ slide đang mở: giao thức deck:// đọc từ đây (đổi bộ slide không cần tạo lại webview).
pub type Current = Arc<RwLock<Option<Arc<Deck>>>>;

struct H<'a>(&'a dyn window::Window);
impl HasWindowHandle for H<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> { self.0.window_handle() }
}

/// `r` đã nhân hệ số phóng của cửa sổ Iced (px vật lý); wry tự chia cho hệ số của GTK.
pub fn rect(r: R) -> Rect {
    Rect { position: dpi::PhysicalPosition::new(r.x.round() as i32, r.y.round() as i32).into(), size: dpi::PhysicalSize::new(r.w.max(1.0).round() as u32, r.h.max(1.0).round() as u32).into() }
}

fn respond(status: u16, ctype: &str, body: Cow<'static, [u8]>) -> http::Response<Cow<'static, [u8]>> {
    http::Response::builder().status(status).header("content-type", ctype).header("cache-control", "no-store").body(body).unwrap()
}

/// Phân tích header HTTP `Range: bytes=...` cho `<video>`/`<audio>`.
/// Trả về `Some((start, end))` bao gồm cả hai đầu; `None` nếu không hợp lệ hoặc ngoài phạm vi.
pub fn parse_byte_range(hdr: &str, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let spec = hdr.trim().strip_prefix("bytes=")?.trim();
    if spec.is_empty() || spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() {
        let suffix = b.parse::<usize>().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        Some((start, total - 1))
    } else {
        let start = a.parse::<usize>().ok()?;
        if start >= total {
            return None;
        }
        let end = if b.is_empty() {
            total - 1
        } else {
            b.parse::<usize>().ok()?.min(total - 1)
        };
        if start > end {
            return None;
        }
        Some((start, end))
    }
}

fn serve(current: &Current, path: &str, query: Option<&str>, range: Option<&str>) -> http::Response<Cow<'static, [u8]>> {
    match path {
        "/__od/bridge.js" => return respond(200, "text/javascript", Cow::Borrowed(BRIDGE_JS)),
        "/__od/bridge_bg.wasm" => return respond(200, "application/wasm", Cow::Borrowed(BRIDGE_WASM)),
        "/__od/stage.html" => return respond(200, "text/html; charset=utf-8", Cow::Borrowed(STAGE_HTML.as_bytes())),
        "/__od/edit.html" => return respond(200, "text/html; charset=utf-8", Cow::Borrowed(EDIT_HTML.as_bytes())),
        _ => {}
    }
    let deck = current.read().ok().and_then(|d| d.clone());
    let Some(deck) = deck else { return respond(404, "text/plain", Cow::Borrowed(b"")) };
    if query.is_some_and(|q| q.split('&').any(|p| p == "hpedit" || p.starts_with("hpedit="))) && (path.ends_with(".html") || path.ends_with(".htm")) {
        let rel = percent_decode(path.trim_start_matches('/'));
        if let Ok(g) = EDITOR.lock() {
            if let Some(ed) = g.as_ref() {
                return match edit::serve_slide(ed, &rel, true) {
                    Ok(html) => respond(200, "text/html; charset=utf-8", Cow::Owned(html.into_bytes())),
                    Err(e) => respond(404, "text/plain; charset=utf-8", Cow::Owned(e.to_string().into_bytes())),
                };
            }
        }
    }
    match resolve(&deck.root, path).and_then(|f| std::fs::read(&f).ok().map(|b| (f, b))) {
        Some((f, mut body)) => {
            let ctype = mime(&f);
            // Vá tạm bản dịch i18n từ cache RAM khi xem/trình chiếu (0 I/O đĩa, không chạm file gốc).
            if ctype.starts_with("text/html") {
                if let Some(tr) = ACTIVE_TRANS.read().ok().and_then(|g| g.as_ref().map(|(_, t)| t.clone())) {
                    let rel = percent_decode(path.trim_start_matches('/'));
                    if let Some(slide_tr) = tr.slides.get(&rel) {
                        if let Ok(html_src) = String::from_utf8(body.clone()) {
                            let (patched, applied, _) = edit::i18n::apply_translation_to_html(&html_src, &rel, None, slide_tr);
                            if applied > 0 {
                                body = patched.into_bytes();
                            }
                        }
                    }
                }
            }
            let total = body.len();
            if let Some(r) = range {
                return match parse_byte_range(r, total) {
                    Some((start, end)) => http::Response::builder()
                        .status(206)
                        .header("content-type", ctype)
                        .header("accept-ranges", "bytes")
                        .header("content-range", format!("bytes {start}-{end}/{total}"))
                        .header("content-length", (end - start + 1).to_string())
                        .header("cache-control", "no-store")
                        .body(Cow::Owned(body[start..=end].to_vec()))
                        .unwrap(),
                    None => http::Response::builder()
                        .status(416)
                        .header("content-range", format!("bytes */{total}"))
                        .header("cache-control", "no-store")
                        .body(Cow::Borrowed(&b""[..]))
                        .unwrap(),
                };
            }
            http::Response::builder()
                .status(200)
                .header("content-type", ctype)
                .header("accept-ranges", "bytes")
                .header("content-length", total.to_string())
                .header("cache-control", "no-store")
                .body(Cow::Owned(body))
                .unwrap()
        }
        None => respond(404, "text/plain", Cow::Borrowed(b"")),
    }
}

/// Giải mã %XX trong đường dẫn (UTF-8).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push((h * 16 + l) as u8); i += 3; continue }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Tạo webview sân khấu cho `slot` trong cửa sổ `id`.
pub fn create<M: Send + 'static>(id: window::Id, slot: Slot, current: Current, tx: mpsc::Sender<(Slot, String)>, size: (u32, u32), r: R, visible: bool, done: M) -> Task<M> {
    let origin = deck_origin();
    let url = match slot {
        Slot::Edit => format!("{origin}/__od/edit.html?w={}&h={}", size.0, size.1),
        _ => format!("{origin}/__od/stage.html{}", slot.stage_query(size.0, size.1)),
    };
    // đoạn nối tối thiểu để nạp gói WASM do wasm-bindgen sinh; đồng thời chuyển tiếp lỗi JS/WASM về log chẩn đoán
    let init = format!(
        "window.addEventListener('error',e=>window.ipc?.postMessage(JSON.stringify({{kind:'jserr',msg:String(e.message||e),src:String(e.filename||''),line:e.lineno||0}})));\
         window.addEventListener('unhandledrejection',e=>window.ipc?.postMessage(JSON.stringify({{kind:'jserr',msg:'rej: '+String(e.reason)}})));\
         import('{origin}/__od/bridge.js').then(async m => {{ await m.default(); window.__od = m; m.ready(); }}).catch(e=>window.ipc?.postMessage(JSON.stringify({{kind:'jserr',msg:'wasm: '+String(e)}})));"
    );
    crate::diag::log("WEB", &format!("create start slot={slot:?} win={id:?} rect=({:.0},{:.0},{:.0},{:.0}) vis={visible} url={url}", r.x, r.y, r.w, r.h));
    window::run(id, move |w| {
        let bg = match slot { Slot::Preview => (0xec, 0xee, 0xf1, 255), Slot::Audience => (0, 0, 0, 255), Slot::Edit => (0xec, 0xee, 0xf1, 255), _ => (0x1b, 0x1b, 0x1b, 255) };
        let build = |b: WebViewBuilder<'_>| {
            b.with_custom_protocol("deck".into(), move |_id, req| {
                let range = req.headers().get("range").and_then(|v| v.to_str().ok());
                let resp = serve(&current, req.uri().path(), req.uri().query(), range);
                if resp.status().as_u16() >= 400 {
                    crate::diag::log("HTTP", &format!("{} {} -> {}", slot_name(slot), req.uri().path(), resp.status().as_u16()));
                }
                resp
            })
                .with_initialization_script(&init)
                .with_ipc_handler(move |req| { let _ = tx.send((slot, req.body().clone())); })
                .with_background_color(bg)
                .with_url(&url)
                .with_bounds(rect(r))
                .with_visible(visible)
                .with_autoplay(true)
                .with_focused(false)
                .build_as_child(&H(w))
        };
        #[cfg(target_os = "windows")]
        let v = WEB_CTX.with(|cell| {
            let mut slot_ctx = cell.borrow_mut();
            let ctx = slot_ctx.get_or_insert_with(|| wry::WebContext::new(CACHE_DIR.get().cloned()));
            build(WebViewBuilder::new_with_web_context(ctx))
        });
        #[cfg(not(target_os = "windows"))]
        let v = build(WebViewBuilder::new());
        match v {
            Ok(v) => {
                crate::diag::log("WEB", &format!("create ok slot={slot:?} win={id:?}"));
                VIEWS.with(|m| { m.borrow_mut().insert(slot, v); });
            }
            Err(e) => {
                crate::diag::log("ERR", &format!("Không tạo được webview {slot:?}: {e}"));
                eprintln!("Không tạo được webview: {e}");
            }
        }
        done
    })
}

/// Chạy `f` với webview của `slot` (nếu có) trong cửa sổ `id`.
pub fn with<M: Send + 'static>(id: window::Id, slot: Slot, done: M, f: impl FnOnce(&WebView) + Send + 'static) -> Task<M> {
    window::run(id, move |_| { VIEWS.with(|m| { if let Some(v) = m.borrow().get(&slot) { f(v) } }); done })
}

/// Trả quyền nhận bàn phím (Win32 `SetFocus`) từ WebView2 con về cửa sổ Iced chính.
/// `winit` không tự gọi `SetFocus` khi `WM_LBUTTONDOWN` vào vùng Iced nếu một WebView2 con đang giữ focus,
/// khiến ô nhập Iced vẫn hiện dấu nháy `|` nhưng không nhận phím gõ.
pub fn focus_host<M: Send + 'static>(id: window::Id, done: M) -> Task<M> {
    window::run(id, move |_| {
        VIEWS.with(|m| {
            let map = m.borrow();
            if let Some(v) = [Slot::Edit, Slot::Preview, Slot::Cur, Slot::Next].iter().find_map(|s| map.get(s)) {
                let _ = v.focus_parent();
            }
        });
        done
    })
}

/// Gọi một hàm của sân khấu: `__od.<name>(args...)`; tham số đã mã hoá JSON.
pub fn call(name: &str, args: &[serde_json::Value]) -> String {
    let a: Vec<String> = args.iter().map(|v| v.to_string()).collect();
    format!("window.__od && __od.{name}({})", a.join(","))
}

/// Gỡ webview TRƯỚC khi đóng cửa sổ chứa nó (gọi trên luồng chính, trong update).
/// Nếu cửa sổ cha bị huỷ trước, GTK huỷ cửa sổ con sau đó sẽ gặp lỗi X11 BadWindow và dừng app.
pub fn drop_slot(slot: Slot) {
    crate::diag::log("WEB", &format!("drop_slot {slot:?}"));
    VIEWS.with(|m| { m.borrow_mut().remove(&slot); });
    flush();
}

/// Gỡ mọi webview (trước khi thoát app).
pub fn drop_all() {
    crate::diag::log("WEB", "drop_all");
    VIEWS.with(|m| m.borrow_mut().clear());
    flush();
}

fn slot_name(s: Slot) -> &'static str {
    match s { Slot::Preview => "Preview", Slot::Cur => "Cur", Slot::Next => "Next", Slot::Audience => "Audience", Slot::Edit => "Edit" }
}

/// Cho GTK xử lý hết việc đang chờ và đồng bộ với X server.
fn flush() {
    #[cfg(target_os = "linux")]
    {
        while gtk::events_pending() { gtk::main_iteration_do(false); }
        if let Some(d) = gtk::gdk::Display::default() { d.sync(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_percent() {
        assert_eq!(percent_decode("slides/01%20b%C3%ACa.html"), "slides/01 bìa.html");
        assert_eq!(percent_decode("a%2"), "a%2");
    }
    #[test]
    fn call_escapes_args() {
        assert_eq!(call("show", &["slides/a\"b.html".into(), "fade".into(), 0.5.into()]), r#"window.__od && __od.show("slides/a\"b.html","fade",0.5)"#);
    }
    #[test]
    fn stage_queries() {
        assert!(Slot::Next.stage_query(1920, 1080).contains("mode=final&fade=0&freeze=1"));
        assert!(Slot::Preview.stage_query(1280, 720).starts_with("?w=1280&h=720&look=home"));
    }
    #[test]
    fn deck_origin_matches_os() {
        if cfg!(target_os = "windows") {
            assert_eq!(deck_origin(), "http://deck.localhost");
        } else {
            assert_eq!(deck_origin(), "deck://localhost");
        }
    }

    #[test]
    fn parse_byte_range_cases() {
        assert_eq!(parse_byte_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(parse_byte_range("bytes=-5", 100), Some((95, 99)));
        assert_eq!(parse_byte_range("bytes=0-9999", 100), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=100-", 100), None);
        assert_eq!(parse_byte_range("bytes=0-1, 2-3", 100), None);
        assert_eq!(parse_byte_range("bytes=0-10", 0), None);
        assert_eq!(parse_byte_range("bytes=20-10", 100), None);
        assert_eq!(parse_byte_range("bytes=-0", 100), None);
    }
}
