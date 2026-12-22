//! "Sân khấu" chiếu slide (thay `slideview.js` của bản Electron), chạy trong trang
//! `deck://localhost/__od/stage.html`. Hai iframe luân phiên: khung trước đang hiện, khung sau
//! tải sẵn slide kế tiếp nên bấm tiếp là đổi ngay. Co giãn giữ tỉ lệ, chuyển cảnh, bước hiện dần.
//!
//! App điều khiển qua các hàm xuất cho JS (`show`, `prefetch`, `set_step`, `replay`, `clear`),
//! gọi bằng `evaluate_script("__od.show(...)")`. Sân khấu báo về app qua `window.ipc.postMessage`:
//! `{"kind":"stage-ready"}`, `{"kind":"steps","n"}`, `{"kind":"nav","delta"}`, `{"kind":"key",..}`,
//! `{"kind":"click","button"}`, `{"kind":"dblclick"}`, `{"kind":"shown","file","ms"}`.
//! Lớp phủ (QR, cảm xúc, bình chọn, laser, bút vẽ) nằm ở `overlay.rs`.

use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlElement, HtmlIFrameElement, KeyboardEvent, MessageEvent, MouseEvent, Window};

/// Tuỳ chọn đọc từ query của stage.html.
#[derive(Debug, Clone, PartialEq)]
pub struct StageOpts {
    pub w: f64,
    pub h: f64,
    /// `final`: hiện trạng thái cuối (ô "tiếp theo"), không chạy hiệu ứng
    pub final_state: bool,
    /// có chuyển cảnh hay không (ô "tiếp theo" thì không)
    pub fade: bool,
    /// đóng băng slide 3,5 giây sau khi hiện (đỡ tốn máy)
    pub freeze: bool,
    /// thời lượng hiện dần mặc định (giây) của chuyển cảnh mờ
    pub fade_s: f64,
    /// khoảng chừa quanh slide (px, để thấy bóng đổ)
    pub pad: f64,
    /// kiểu trình bày: home | presenter | next | audience (lớp CSS của body)
    pub look: String,
}

impl Default for StageOpts {
    fn default() -> Self { StageOpts { w: 1920.0, h: 1080.0, final_state: false, fade: true, freeze: false, fade_s: 0.35, pad: 0.0, look: "audience".into() } }
}

pub fn parse_opts(q: &str) -> StageOpts {
    let mut o = StageOpts::default();
    for kv in q.trim_start_matches('?').split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        match k {
            "w" => if let Ok(x) = v.parse::<f64>() { if x > 0.0 { o.w = x } },
            "h" => if let Ok(x) = v.parse::<f64>() { if x > 0.0 { o.h = x } },
            "mode" => o.final_state = v == "final",
            "fade" => o.fade = v != "0",
            "freeze" => o.freeze = v == "1",
            "pad" => if let Ok(x) = v.parse::<f64>() { o.pad = x.clamp(0.0, 200.0) },
            "look" => if matches!(v, "home" | "presenter" | "next" | "audience") { o.look = v.to_string() },
            "fadems" => if let Ok(x) = v.parse::<f64>() { o.fade_s = (x / 1000.0).clamp(0.0, 5.0) },
            _ => {}
        }
    }
    o
}

/// Kiểu chuyển cảnh có hoạt cảnh riêng: (khung mới, khung cũ), mỗi bên là danh sách keyframe CSS.
pub fn moves(kind: &str) -> Option<([&'static [(&'static str, &'static str)]; 2], [&'static [(&'static str, &'static str)]; 2])> {
    Some(match kind {
        "slide" => ([&[("transform", "translateX(100%)")], &[("transform", "none")]],
                    [&[("transform", "none")], &[("transform", "translateX(-30%)"), ("opacity", "0")]]),
        "zoom" => ([&[("transform", "scale(1.12)"), ("opacity", "0")], &[("transform", "none"), ("opacity", "1")]],
                   [&[("opacity", "1")], &[("opacity", "0")]]),
        "push" => ([&[("transform", "translateY(100%)")], &[("transform", "none")]],
                   [&[("transform", "none")], &[("transform", "translateY(-40%) scale(.94)"), ("opacity", ".4")]]),
        "wipe" => ([&[("clipPath", "polygon(0 0,0 0,-25% 100%,-25% 100%)")], &[("clipPath", "polygon(0 0,125% 0,100% 100%,-25% 100%)")]],
                   [&[("transform", "none")], &[("transform", "scale(1.06)")]]),
        "iris" => ([&[("clipPath", "circle(0% at 50% 50%)")], &[("clipPath", "circle(75% at 50% 50%)")]],
                   [&[("transform", "none")], &[("transform", "scale(.96)")]]),
        _ => return None,
    })
}

/// Thời lượng chuyển cảnh (ms): `dur` giây nếu có, không thì 0,7 s cho kiểu có hoạt cảnh, mờ dần theo mặc định.
pub fn transition_ms(kind: &str, dur: f64, fade: bool, fade_s: f64) -> u32 {
    if !fade || kind == "none" { return 0 }
    let s = if dur > 0.0 { dur.min(5.0) } else if moves(kind).is_some() { 0.7 } else { fade_s };
    (s * 1000.0).round() as u32
}

/// Nhận diện thẻ HTML có tính tương tác (không biến thao tác click thành chuyển slide).
pub fn is_interactive_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "video" | "audio" | "button" | "a" | "input" | "textarea" | "select" | "option"
            | "label" | "summary" | "details" | "iframe" | "object" | "embed" | "canvas"
    )
}

/// Nhận diện ARIA role có tính tương tác.
pub fn is_interactive_role(role: &str) -> bool {
    matches!(
        role.to_ascii_lowercase().as_str(),
        "button" | "link" | "tab" | "checkbox" | "radio" | "switch"
            | "slider" | "menuitem" | "option" | "textbox" | "combobox" | "listbox"
    )
}

/// Kiểm tra có chữ đang được bôi đen trong window của iframe không.
fn has_text_selection(fw: &Window) -> bool {
    let Ok(Some(sel)) = fw.get_selection() else { return false };
    sel.to_string().as_string().is_some_and(|s| !s.trim().is_empty())
}

/// Phát hiện click có rơi vào phần tử tương tác (hoặc tổ tiên tương tác) trong iframe slide hay không.
/// Chú ý cross-realm: KHÔNG dùng `dyn_into::<Element>()` trên node thuộc `iframe.content_document()`.
fn target_is_interactive(e: &MouseEvent, fw: &Window) -> bool {
    let Some(mut cur_val) = e.target().map(JsValue::from) else { return false };
    // Nếu là Text node (nodeType == 3) thì leo lên parentElement
    if js_get(&cur_val, "nodeType").as_f64() == Some(3.0) {
        cur_val = js_get(&cur_val, "parentElement");
    }
    let mut hops = 0u32;
    while !cur_val.is_null() && !cur_val.is_undefined() && hops < 24 {
        hops += 1;
        if js_get(&cur_val, "nodeType").as_f64() != Some(1.0) {
            break;
        }
        let el: web_sys::Element = cur_val.clone().unchecked_into();
        let tag = js_get(&cur_val, "tagName").as_string().unwrap_or_default().to_ascii_lowercase();
        if tag == "html" || tag == "body" {
            break;
        }
        let id = js_get(&cur_val, "id").as_string().unwrap_or_default();
        if id == "fit" || el.class_list().contains("stage") {
            break;
        }
        if is_interactive_tag(&tag) {
            return true;
        }
        for attr in ["onclick", "controls", "data-interactive", "data-clickable"] {
            if el.has_attribute(attr) {
                return true;
            }
        }
        if let Some(ce) = el.get_attribute("contenteditable") {
            if ce.is_empty() || ce.eq_ignore_ascii_case("true") {
                return true;
            }
        }
        if let Some(ti) = el.get_attribute("tabindex") {
            if ti.trim() != "-1" {
                return true;
            }
        }
        if let Some(role) = el.get_attribute("role") {
            if is_interactive_role(&role) {
                return true;
            }
        }
        if let Ok(Some(cs)) = fw.get_computed_style(&el) {
            if cs.get_property_value("cursor").ok().as_deref() == Some("pointer") {
                return true;
            }
        }
        cur_val = js_get(&cur_val, "parentElement");
    }
    false
}

/// Gắn bắt phím, di chuột, click nền thông minh và đồng bộ `<video>`/`<audio>` bên trong iframe slide.
fn hook_frame_interaction(f: &HtmlIFrameElement) {
    let (Some(d), Some(fw)) = (frame_doc(f), f.content_window()) else { return };
    if js_get(&d, "_odHooked").is_truthy() {
        return;
    }
    js_set(&d, "_odHooked", true.into());

    let look = ST.with(|st| st.borrow().o.look.clone());

    // 1. Chuyển phím về app (giữ nguyên phím gõ khi người dùng đang nhập trong <input>/<textarea>/<select>)
    let keys = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
        if let Some(t) = e.target().map(JsValue::from) {
            if js_get(&t, "nodeType").as_f64() == Some(1.0) {
                let tag = js_get(&t, "tagName").as_string().unwrap_or_default();
                let editable = js_get(&t, "isContentEditable").is_truthy();
                if crate::is_typing_target(&tag, editable) {
                    return;
                }
            }
        }
        let mods = e.ctrl_key() || e.alt_key() || e.meta_key();
        post(&crate::key_message(&e.key(), mods));
        if !mods {
            e.prevent_default();
            e.stop_immediate_propagation();
        }
    });
    let _ = fw.add_event_listener_with_callback_and_bool("keydown", keys.as_ref().unchecked_ref(), true);
    keys.forget();

    // 2. Đánh thức con trỏ trên màn khán giả khi di chuột bên trong iframe
    let mm = Closure::<dyn FnMut(MouseEvent)>::new(move |_: MouseEvent| {
        crate::overlay::wake_cursor();
    });
    let _ = d.add_event_listener_with_callback("mousemove", mm.as_ref().unchecked_ref());
    mm.forget();

    // 3. Click nền (bubble phase): chỉ chuyển slide khi KHÔNG bấm vào phần tử tương tác & KHÔNG khoá tương tác
    let fw_click = fw.clone();
    let clk = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        if e.button() != 0 || e.default_prevented() || crate::overlay::drawing() {
            return;
        }
        let (look, locked) = ST.with(|st| {
            let s = st.borrow();
            (s.o.look.clone(), s.interact_lock)
        });
        if locked || look == "home" || look == "next" {
            return;
        }
        if has_text_selection(&fw_click) || target_is_interactive(&e, &fw_click) {
            return;
        }
        post(r#"{"kind":"click","button":0}"#);
    });
    let _ = d.add_event_listener_with_callback_and_bool("click", clk.as_ref().unchecked_ref(), false);
    clk.forget();

    // 4. Chuột phải lùi slide trên màn khán giả khi bấm nền trống
    let fw_ctx = fw.clone();
    let ctx = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        let (look, locked) = ST.with(|st| {
            let s = st.borrow();
            (s.o.look.clone(), s.interact_lock)
        });
        if look == "audience" && !locked && !crate::overlay::drawing() && !target_is_interactive(&e, &fw_ctx) {
            e.prevent_default();
            post(r#"{"kind":"click","button":2}"#);
        }
    });
    let _ = d.add_event_listener_with_callback_and_bool("contextmenu", ctx.as_ref().unchecked_ref(), false);
    ctx.forget();

    // 5. Nhấp đúp ở màn xem trước (`home`) để bắt đầu trình chiếu (trừ khi bấm đúp video/nút)
    let fw_dbl = fw.clone();
    let dbl = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        let look = ST.with(|st| st.borrow().o.look.clone());
        if look == "home" && !target_is_interactive(&e, &fw_dbl) {
            post(r#"{"kind":"dblclick"}"#);
        }
    });
    let _ = d.add_event_listener_with_callback_and_bool("dblclick", dbl.as_ref().unchecked_ref(), false);
    dbl.forget();

    // 6. Đồng bộ <video>/<audio> giữa màn người trình bày và màn khán giả
    if look == "presenter" || look == "audience" {
        if let Ok(list) = d.query_selector_all("video,audio") {
            for idx in 0..list.length() {
                let Some(m) = list.item(idx).map(|n| n.unchecked_into::<HtmlElement>()) else { continue };
                if look == "presenter" {
                    // Tránh vang 2 luồng âm thanh cùng lúc khi trình chiếu trên cùng một máy
                    js_set(&m, "muted", true.into());
                }
                for act in ["play", "pause", "seeked"] {
                    let m_ev = m.clone();
                    let cb = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
                        if js_get(&m_ev, "_odSync").is_truthy() {
                            return;
                        }
                        let t = js_get(&m_ev, "currentTime").as_f64().unwrap_or(0.0);
                        post(&serde_json::json!({ "kind": "media", "idx": idx, "act": act, "t": t }).to_string());
                    });
                    let _ = m.add_event_listener_with_callback(act, cb.as_ref().unchecked_ref());
                    cb.forget();
                }
            }
        }
    }
}

/// Khóa / mở chuyển slide khi bấm nền để tương tác tự do trong slide (`I`).
#[wasm_bindgen]
pub fn set_interact(on: bool) {
    ST.with(|st| st.borrow_mut().interact_lock = on);
}

/// Đồng bộ thao tác play/pause/seek của `<video>`/`<audio>` từ màn bên kia.
#[wasm_bindgen]
pub fn sync_media(idx: u32, act: &str, t: f64) {
    let (f_opt, is_presenter) = ST.with(|st| {
        let s = st.borrow();
        (s.frames[s.front].el.clone(), s.o.look == "presenter")
    });
    let Some(f) = f_opt else { return };
    let Some(d) = frame_doc(&f) else { return };
    let Ok(list) = d.query_selector_all("video,audio") else { return };
    let Some(m) = list.item(idx).map(|n| n.unchecked_into::<HtmlElement>()) else { return };

    js_set(&m, "_odSync", true.into());
    let m_reset = m.clone();
    timeout(300, move || js_set(&m_reset, "_odSync", JsValue::UNDEFINED));

    if is_presenter {
        js_set(&m, "muted", true.into());
    }
    let cur_t = js_get(&m, "currentTime").as_f64().unwrap_or(0.0);
    if t.is_finite() && (cur_t - t).abs() > 0.35 {
        js_set(&m, "currentTime", t.into());
    }
    match act {
        "play" => { let _ = js_call0(&m, "play"); }
        "pause" => { let _ = js_call0(&m, "pause"); }
        _ => {}
    }
}

/// Phép biến đổi co giãn sân khấu W×H vào khung cw×ch, căn giữa.
pub fn fit_transform(w: f64, h: f64, cw: f64, ch: f64) -> String {
    let s = (cw / w).min(ch / h);
    format!("translate({}px, {}px) scale({})", (cw - w * s) / 2.0, (ch - h * s) / 2.0, s)
}

// ---------------------------------------------------------------- phần chạy trong trình duyệt

#[derive(Default)]
struct Frame {
    el: Option<HtmlIFrameElement>,
    file: Option<String>,
    ready: bool,
    frozen: bool,
    steps: u32,
    gen: u32,
}

#[derive(Default)]
struct Stage {
    o: StageOpts,
    frames: [Frame; 2],
    /// chỉ số khung đang hiện
    front: usize,
    file: Option<String>,
    pending: Option<String>,
    want: Option<String>,
    trans: String,
    dur: f64,
    busy: bool,
    step: u32,
    t0: f64,
    swap_timer: Option<i32>,
    done_timer: Option<i32>,
    in_transition: bool,
    interact_lock: bool,
}

thread_local! { static ST: RefCell<Stage> = RefCell::new(Stage::default()); }

fn win() -> Window { web_sys::window().unwrap() }
fn doc() -> Document { win().document().unwrap() }
fn now() -> f64 { win().performance().map(|p| p.now()).unwrap_or(0.0) }

fn timeout(ms: u32, f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    win().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms as i32).unwrap_or(0)
}
fn clear(t: &mut Option<i32>) { if let Some(id) = t.take() { win().clear_timeout_with_handle(id) } }

fn post(msg: &str) { crate::post(msg) }

fn frame_doc(f: &HtmlIFrameElement) -> Option<Document> { f.content_document() }

fn set_style(el: &HtmlElement, k: &str, v: &str) { let _ = el.style().set_property(k, v); }

fn nav(f: &HtmlIFrameElement, url: &str) {
    // đổi trang mà không thêm lịch sử
    match f.content_window() {
        Some(w) => { let _ = w.location().replace(if url.is_empty() { "about:blank" } else { url }); }
        None => f.set_src(url),
    }
}

fn each_media(f: &HtmlIFrameElement, mut cb: impl FnMut(&HtmlElement)) {
    let Some(d) = frame_doc(f) else { return };
    // phần tử trong iframe thuộc "realm" khác: instanceof (dyn_into) luôn sai, nên ép kiểu thẳng
    let Ok(list) = d.query_selector_all("video,audio") else { return };
    for i in 0..list.length() {
        if let Some(m) = list.item(i).map(|n| n.unchecked_into::<HtmlElement>()) { cb(&m) }
    }
}

fn js_set(o: &JsValue, k: &str, v: JsValue) { let _ = js_sys::Reflect::set(o, &k.into(), &v); }
fn js_get(o: &JsValue, k: &str) -> JsValue { js_sys::Reflect::get(o, &k.into()).unwrap_or(JsValue::UNDEFINED) }
fn js_call0(o: &JsValue, k: &str) -> JsValue {
    js_get(o, k).dyn_ref::<js_sys::Function>().and_then(|f| f.call0(o).ok()).unwrap_or(JsValue::UNDEFINED)
}

/// Slide đang chờ: tắt tiếng, dừng video tự phát, nhớ lại để bật khi hiện.
fn hold_media(f: &HtmlIFrameElement) {
    each_media(f, |m| {
        if !js_get(m, "_odHeld").is_undefined() { return }
        let held = js_sys::Object::new();
        js_set(&held, "muted", js_get(m, "muted"));
        let auto = js_get(m, "autoplay").is_truthy() || !js_get(m, "paused").is_truthy();
        js_set(&held, "auto", auto.into());
        js_set(m, "_odHeld", held.into());
        js_set(m, "muted", true.into());
        js_call0(m, "pause");
    });
}
fn release_media(f: &HtmlIFrameElement, is_presenter: bool) {
    each_media(f, |m| {
        let h = js_get(m, "_odHeld");
        if h.is_undefined() { return }
        js_set(m, "_odHeld", JsValue::UNDEFINED);
        let orig_muted = js_get(&h, "muted");
        js_set(m, "muted", if is_presenter { true.into() } else { orig_muted });
        if js_get(&h, "auto").is_truthy() { js_set(m, "currentTime", 0.into()); js_call0(m, "play"); }
    });
}

/// Dừng hẳn một slide (ô xem trước): hiệu ứng CSS, video, hẹn giờ, vòng lặp rAF.
fn freeze(f: &HtmlIFrameElement) {
    let (Some(d), Some(w)) = (frame_doc(f), f.content_window()) else { return };
    if let Ok(st) = d.create_element("style") {
        st.set_text_content(Some("*,*::before,*::after{animation-play-state:paused!important}"));
        if let Some(head) = d.head() { let _ = head.append_child(&st); }
    }
    each_media(f, |m| { js_set(m, "muted", true.into()); js_call0(m, "pause"); });
    let noop = Closure::<dyn Fn() -> i32>::new(|| 0);
    js_set(&w, "requestAnimationFrame", noop.into_js_value());
    let top = w.set_timeout_with_callback_and_timeout_and_arguments_0(&js_sys::Function::new_no_args(""), 0).unwrap_or(0);
    for i in 0..=top { w.clear_timeout_with_handle(i); w.clear_interval_with_handle(i); }
}

fn post_to(f: &HtmlIFrameElement, msg: &JsValue) {
    if let Some(w) = f.content_window() { let _ = w.post_message(msg, "*"); }
}
fn deck_msg(kind: &str, step: Option<u32>) -> JsValue {
    let o = js_sys::Object::new();
    js_set(&o, "deck", kind.into());
    if let Some(s) = step { js_set(&o, "step", s.into()); }
    o.into()
}

/// Gốc URL của webview: `deck://localhost/` (Linux/macOS) hoặc `http://deck.localhost/` (WebView2 trên Windows).
fn deck_base() -> String {
    let l = win().location();
    let proto = l.protocol().unwrap_or_default();
    let host = l.host().unwrap_or_default();
    if proto.is_empty() || host.is_empty() {
        "deck://localhost/".into()
    } else {
        format!("{proto}//{host}/")
    }
}

impl Stage {
    fn el(&self, i: usize) -> HtmlIFrameElement { self.frames[i].el.clone().unwrap() }
    fn back(&self) -> usize { 1 - self.front }

    fn load(&mut self, i: usize, file: &str) {
        let f = &mut self.frames[i];
        f.file = Some(file.to_string());
        f.ready = false; f.frozen = false; f.steps = 0; f.gen += 1;
        let url = format!("{}{}{}", deck_base(), encode_path(file), if self.o.final_state { "?final" } else { "" });
        nav(&self.el(i), &url);
    }

    fn play_front(&self) {
        let f = self.el(self.front);
        post_to(&f, &deck_msg("play", None));
        post_to(&f, &deck_msg("step", Some(self.step)));
    }
}

/// Mã hoá đường dẫn như encodeURI: giữ `/`, mã hoá dấu cách, `#`, `?`, `%` và ký tự ngoài ASCII.
pub fn encode_path(p: &str) -> String {
    let mut s = String::new();
    for b in p.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b'(' | b')' | b'!' | b'*' | b'\'' | b',' | b';' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' => s.push(b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

fn fit() {
    ST.with(|st| {
        let st = st.borrow();
        let w = win();
        let cw = w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let ch = w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        if cw <= 0.0 || ch <= 0.0 { return }
        if let Some(s) = doc().get_element_by_id("stage").and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
            let p = st.o.pad.min(cw / 4.0).min(ch / 4.0);
            let t = fit_transform(st.o.w, st.o.h, cw - 2.0 * p, ch - 2.0 * p);
            set_style(&s, "transform", &format!("translate({p}px, {p}px) {t}"));
            // màn người trình bày: lớp "Màn chiếu đang đen…" chỉ phủ đúng khung slide (#curCover)
            let presenter = doc().body().is_some_and(|b| b.class_list().contains("presenter"));
            if let Some(m) = doc().get_element_by_id("msg").map(|e| e.unchecked_into::<HtmlElement>()) {
                if presenter {
                    let (aw, ah) = (cw - 2.0 * p, ch - 2.0 * p);
                    let k = (aw / st.o.w).min(ah / st.o.h);
                    let (sw, sh) = (st.o.w * k, st.o.h * k);
                    set_style(&m, "inset", "auto");
                    set_style(&m, "left", &format!("{}px", p + (aw - sw) / 2.0));
                    set_style(&m, "top", &format!("{}px", p + (ah - sh) / 2.0));
                    set_style(&m, "width", &format!("{sw}px"));
                    set_style(&m, "height", &format!("{sh}px"));
                } else {
                    for k in ["left", "top", "width", "height"] { let _ = m.style().remove_property(k); }
                    set_style(&m, "inset", "0");
                }
            }
        }
    });
}

fn is_ready(i: usize, gen: u32) {
    let go = ST.with(|st| {
        let mut st = st.borrow_mut();
        let f = &mut st.frames[i];
        if f.ready || f.gen != gen || f.file.is_none() { return false }
        f.ready = true;
        i == st.back() && st.pending.is_some() && st.frames[i].file == st.pending
    });
    if go { swap() }
}

/// Kết thúc chuyển cảnh đang chạy (hết giờ hoặc người dùng bấm tiếp giữa chừng).
fn finish_transition() {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        if !st.in_transition { return }
        st.in_transition = false;
        clear(&mut st.done_timer);
        let (nu, old) = (st.el(st.front), st.el(st.back()));
        for f in [&nu, &old] {
            set_style(f, "transition", "none");
            let anims = js_call0(f, "getAnimations");
            if let Some(arr) = anims.dyn_ref::<js_sys::Array>() { for a in arr.iter() { js_call0(&a, "cancel"); } }
        }
        let _ = nu.class_list().add_1("on");
        let _ = old.class_list().remove_1("on");
        let _ = nu.offset_width();
        for f in [&nu, &old] { set_style(f, "transition", ""); set_style(f, "z-index", ""); }
    });
}

fn keyframes(list: &[(&str, &str)]) -> JsValue {
    let o = js_sys::Object::new();
    for (k, v) in list { js_set(&o, k, (*v).into()); }
    o.into()
}

fn swap() {
    finish_transition();
    let (freeze_after, nu_idx) = ST.with(|st| {
        let mut st = st.borrow_mut();
        let Some(p) = st.pending.take() else { return (false, None) };
        clear(&mut st.swap_timer);
        let ms_log = (now() - st.t0).round();
        post(&format!(r#"{{"kind":"shown","file":{},"ms":{}}}"#, serde_json::to_string(&p).unwrap(), ms_log));
        st.file = Some(p);
        let (old_i, nu_i) = (st.front, st.back());
        let (old, nu) = (st.el(old_i), st.el(nu_i));
        let t = if st.o.fade { st.trans.clone() } else { "none".to_string() };
        let ms = transition_ms(&t, st.dur, st.o.fade, st.o.fade_s);
        let is_presenter = st.o.look == "presenter";
        release_media(&nu, is_presenter);
        hold_media(&old);
        st.busy = true;
        if let Some((k_new, k_old)) = moves(&t) {
            set_style(&nu, "transition", "none"); set_style(&old, "transition", "none");
            let _ = nu.class_list().add_1("on");
            set_style(&old, "z-index", "0"); set_style(&nu, "z-index", "1");
            let opts = js_sys::Object::new();
            js_set(&opts, "duration", ms.into());
            js_set(&opts, "easing", "cubic-bezier(.2,.7,.2,1)".into());
            let a = js_sys::Array::of2(&keyframes(k_new[0]), &keyframes(k_new[1]));
            let b = js_sys::Array::of2(&keyframes(k_old[0]), &keyframes(k_old[1]));
            if let Some(f) = js_get(&nu, "animate").dyn_ref::<js_sys::Function>() { let _ = f.call2(&nu, &a, &opts); }
            let opts2 = js_sys::Object::assign(&js_sys::Object::new(), &opts);
            js_set(&opts2, "fill", "forwards".into());
            if let Some(f) = js_get(&old, "animate").dyn_ref::<js_sys::Function>() { let _ = f.call2(&old, &b, &opts2); }
        } else if t == "none" || ms == 0 {
            set_style(&nu, "transition", "none"); set_style(&old, "transition", "none");
            let _ = nu.class_list().add_1("on");
            let _ = old.class_list().remove_1("on");
        } else {
            // slide mới mờ dần hiện lên TRÊN slide cũ, cũ giữ nguyên tới khi bị che hết
            set_style(&nu, "transition", &format!("opacity {ms}ms ease"));
            set_style(&old, "z-index", "0"); set_style(&nu, "z-index", "1");
            let _ = nu.class_list().add_1("on");
        }
        st.in_transition = true;
        let wait = ms.max(if t == "none" { 0 } else { 500 }) + 40;
        st.done_timer = Some(timeout(wait, finish_transition));
        st.front = nu_i;
        st.step = if st.o.final_state { 9999 } else { 0 };
        post(&format!(r#"{{"kind":"steps","n":{}}}"#, st.frames[nu_i].steps));
        st.play_front();
        let settle = ms.max(450) + 250;
        let gen_old = st.frames[old_i].gen;
        timeout(settle, move || after_swap(old_i, gen_old));
        (st.o.freeze, Some((nu_i, st.frames[nu_i].gen)))
    });
    if let (true, Some((i, gen))) = (freeze_after, nu_idx) {
        timeout(3500, move || ST.with(|st| {
            let mut st = st.borrow_mut();
            if st.front == i && st.frames[i].gen == gen && !st.frames[i].frozen { st.frames[i].frozen = true; freeze(&st.el(i)); }
        }));
    }
}

fn after_swap(old_i: usize, gen_old: u32) {
    let pre = ST.with(|st| {
        let mut st = st.borrow_mut();
        if st.back() != old_i || st.pending.is_some() || st.frames[old_i].gen != gen_old { return None }
        st.busy = false;
        if st.want.is_some() && st.want != st.file { return st.want.clone() }
        if st.want != st.file {
            nav(&st.el(old_i), "");
            let f = &mut st.frames[old_i];
            f.file = None; f.ready = false; f.gen += 1;
        }
        None
    });
    if let Some(w) = pre { prefetch(&w) }
}

/// Hiện slide `file` (đường dẫn trong gói). `transition`: ""|fade|slide|zoom|push|wipe|iris|none; `dur`: giây.
#[wasm_bindgen]
pub fn show(file: &str, transition: &str, dur: f64) {
    let same = ST.with(|st| { let st = st.borrow(); st.pending.as_deref().or(st.file.as_deref()) == Some(file) });
    if same { return }
    finish_transition();
    let immediate = ST.with(|st| {
        let mut st = st.borrow_mut();
        st.pending = Some(file.to_string());
        st.trans = transition.to_string();
        st.dur = dur.max(0.0);
        st.t0 = now();
        clear(&mut st.swap_timer);
        let b = st.back();
        let mut now_ready = false;
        if st.frames[b].file.as_deref() == Some(file) && !st.busy {
            now_ready = st.frames[b].ready;
        } else {
            st.busy = false;
            st.load(b, file);
        }
        if !now_ready { st.swap_timer = Some(timeout(3000, swap)); }
        now_ready
    });
    if immediate { swap() }
}

/// Tải sẵn slide (thường là slide kế tiếp) vào khung chờ.
#[wasm_bindgen]
pub fn prefetch(file: &str) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.want = if file.is_empty() { None } else { Some(file.to_string()) };
        if file.is_empty() || st.busy || st.pending.is_some() { return }
        let b = st.back();
        if st.frames[b].file.as_deref() != Some(file) || st.frames[b].frozen { st.load(b, file) }
    });
}

/// Đặt bước hiện dần (data-step) cho slide đang hiện.
#[wasm_bindgen]
pub fn set_step(step: u32) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.step = if st.o.final_state { 9999 } else { step };
        post_to(&st.el(st.front), &deck_msg("step", Some(st.step)));
    });
}

/// Chạy lại hiệu ứng của slide đang hiện.
#[wasm_bindgen]
pub fn replay() { ST.with(|st| st.borrow().play_front()) }

/// Bỏ trống cả hai khung.
#[wasm_bindgen]
pub fn clear_all() {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.pending = None; st.file = None; st.want = None;
        for i in 0..2 {
            nav(&st.el(i), "");
            let f = &mut st.frames[i];
            f.file = None; f.ready = false; f.gen += 1;
            let _ = st.el(i).class_list().remove_1("on");
        }
    });
}

fn on_message(e: MessageEvent) {
    let src = e.source();
    let which = ST.with(|st| {
        let st = st.borrow();
        (0..2).find(|&i| {
            let w = st.frames[i].el.as_ref().and_then(|f| f.content_window());
            match (&w, &src) { (Some(w), Some(s)) => JsValue::from(w.clone()) == JsValue::from(s.clone()), _ => false }
        })
    });
    let Some(i) = which else { return };
    let d = e.data();
    let kind = js_get(&d, "deck").as_string().unwrap_or_default();
    match kind.as_str() {
        "ready" => {
            let n = js_get(&d, "steps").as_f64().unwrap_or(0.0).max(0.0) as u32;
            let (front_now, gen) = ST.with(|st| {
                let mut st = st.borrow_mut();
                st.frames[i].steps = n;
                (i == st.front && st.pending.is_none(), st.frames[i].gen)
            });
            if front_now {
                post(&format!(r#"{{"kind":"steps","n":{n}}}"#));
                ST.with(|st| st.borrow().play_front());
            } else { is_ready(i, gen) }
        }
        "nav" => {
            let front = ST.with(|st| st.borrow().front == i);
            if front { post(&format!(r#"{{"kind":"nav","delta":{}}}"#, js_get(&d, "delta").as_f64().unwrap_or(1.0).signum())) }
        }
        "key" => {
            let k = js_get(&d, "key").as_string().unwrap_or_default();
            post(&crate::key_message(&k, false));
        }
        _ => {}
    }
}

/// Lớp phủ trên slide: `kind` = black | white | end | "" (bỏ), kèm dòng chữ.
#[wasm_bindgen]
pub fn cover(kind: &str, text: &str) {
    if let Some(m) = doc().get_element_by_id("msg") {
        m.set_class_name(if kind.is_empty() { "" } else { kind });
        m.set_text_content(Some(text));
    }
}

/// Ô "Tới slide N ↵" khi đang gõ số (chuỗi rỗng = ẩn).
#[wasm_bindgen]
pub fn jump(text: &str) {
    if let Some(m) = doc().get_element_by_id("jump") {
        m.set_class_name(if text.is_empty() { "" } else { "on" });
        m.set_text_content(Some(text));
    }
}

/// Dựng sân khấu: gọi từ `start()` khi trang là stage.html.
pub fn boot(search: &str) -> Result<(), JsValue> {
    let o = parse_opts(search);
    let d = doc();
    let stage = d.get_element_by_id("stage").ok_or("thiếu #stage")?.dyn_into::<HtmlElement>()?;
    set_style(&stage, "width", &format!("{}px", o.w));
    set_style(&stage, "height", &format!("{}px", o.h));
    if let Some(b) = d.body() { b.set_class_name(&o.look); }
    let mut frames: [Frame; 2] = Default::default();
    for (i, slot) in frames.iter_mut().enumerate() {
        let f = d.create_element("iframe")?.dyn_into::<HtmlIFrameElement>()?;
        f.set_class_name(if o.fade { "sv-frame fade" } else { "sv-frame" });
        let _ = f.set_attribute("tabindex", "-1");
        let _ = f.set_attribute("allow", "autoplay; fullscreen");
        let onload = Closure::<dyn FnMut()>::new(move || {
            let (gen, back, f_opt) = ST.with(|st| {
                let st = st.borrow();
                (st.frames[i].gen, st.back() == i && st.frames[i].file.is_some(), st.frames[i].el.clone())
            });
            if let Some(el) = f_opt {
                if back { hold_media(&el); }
                hook_frame_interaction(&el);
            }
            // slide không theo giao thức "ready": coi là sẵn sàng 300 ms sau khi tải xong
            timeout(300, move || is_ready(i, gen));
        });
        f.add_event_listener_with_callback("load", onload.as_ref().unchecked_ref())?;
        onload.forget();
        stage.append_child(&f)?;
        slot.el = Some(f);
    }
    ST.with(|st| { let mut st = st.borrow_mut(); st.o = o.clone(); st.frames = frames; st.step = if o.final_state { 9999 } else { 0 }; });

    let w = win();
    let rs = Closure::<dyn FnMut()>::new(fit);
    w.add_event_listener_with_callback("resize", rs.as_ref().unchecked_ref())?;
    rs.forget();
    fit();

    let msg = Closure::<dyn FnMut(MessageEvent)>::new(on_message);
    w.add_event_listener_with_callback("message", msg.as_ref().unchecked_ref())?;
    msg.forget();

    // lớp phủ trong suốt: chỉ chắn chuột khi bật bút laser / bút vẽ hoặc ở ô "Tiếp theo"
    if let Some(cover) = d.get_element_by_id("cover") {
        let click = Closure::<dyn FnMut(MouseEvent)>::new(|e: MouseEvent| {
            // đang cầm bút laser / bút vẽ: nhấp trái là nét vẽ, không phải "slide sau"
            if !crate::overlay::click_allowed(if crate::overlay::drawing() { "on" } else { "" }, e.button()) { return }
            let locked = ST.with(|st| st.borrow().interact_lock);
            if locked { return }
            post(&format!(r#"{{"kind":"click","button":{}}}"#, e.button()))
        });
        cover.add_event_listener_with_callback("mousedown", click.as_ref().unchecked_ref())?;
        click.forget();
        let dbl = Closure::<dyn FnMut(MouseEvent)>::new(|_| {
            if !crate::overlay::drawing() && !ST.with(|st| st.borrow().interact_lock) {
                post(r#"{"kind":"dblclick"}"#)
            }
        });
        cover.add_event_listener_with_callback("dblclick", dbl.as_ref().unchecked_ref())?;
        dbl.forget();
        let ctx = Closure::<dyn FnMut(MouseEvent)>::new(|e: MouseEvent| e.prevent_default());
        cover.add_event_listener_with_callback("contextmenu", ctx.as_ref().unchecked_ref())?;
        ctx.forget();
    }
    // lớp thông báo đen/trắng/kết thúc: bấm để thoát lớp phủ hoặc kết thúc buổi chiếu
    if let Some(msg) = d.get_element_by_id("msg") {
        let mclick = Closure::<dyn FnMut(MouseEvent)>::new(|e: MouseEvent| {
            post(&format!(r#"{{"kind":"click","button":{}}}"#, e.button()))
        });
        msg.add_event_listener_with_callback("mousedown", mclick.as_ref().unchecked_ref())?;
        mclick.forget();
        let mctx = Closure::<dyn FnMut(MouseEvent)>::new(|e: MouseEvent| e.prevent_default());
        msg.add_event_listener_with_callback("contextmenu", mctx.as_ref().unchecked_ref())?;
        mctx.forget();
    }
    // vùng viền đen letterbox bên ngoài #stage (bỏ qua thẻ #qrFloat và khi đang vẽ/khóa tương tác)
    let in_qr = |e: &MouseEvent| -> bool {
        e.target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| el.closest("#qrFloat").ok().flatten().is_some())
    };
    let bg_click = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        if e.button() != 0 || crate::overlay::drawing() || in_qr(&e) {
            return;
        }
        let (look, locked) = ST.with(|st| {
            let s = st.borrow();
            (s.o.look.clone(), s.interact_lock)
        });
        if locked || look == "home" || look == "next" {
            return;
        }
        post(r#"{"kind":"click","button":0}"#);
    });
    d.add_event_listener_with_callback("click", bg_click.as_ref().unchecked_ref())?;
    bg_click.forget();
    let bg_dbl = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        if crate::overlay::drawing() || in_qr(&e) {
            return;
        }
        let look = ST.with(|st| st.borrow().o.look.clone());
        if look == "home" {
            post(r#"{"kind":"dblclick"}"#);
        }
    });
    d.add_event_listener_with_callback("dblclick", bg_dbl.as_ref().unchecked_ref())?;
    bg_dbl.forget();
    let bg_ctx = Closure::<dyn FnMut(MouseEvent)>::new(move |e: MouseEvent| {
        if crate::overlay::drawing() || in_qr(&e) {
            return;
        }
        let (look, locked) = ST.with(|st| {
            let s = st.borrow();
            (s.o.look.clone(), s.interact_lock)
        });
        if look == "audience" && !locked {
            e.prevent_default();
            post(r#"{"kind":"click","button":2}"#);
        }
    });
    d.add_event_listener_with_callback("contextmenu", bg_ctx.as_ref().unchecked_ref())?;
    bg_ctx.forget();
    let keys = Closure::<dyn FnMut(KeyboardEvent)>::new(|e: KeyboardEvent| {
        let mods = e.ctrl_key() || e.alt_key() || e.meta_key();
        post(&crate::key_message(&e.key(), mods));
        if !mods { e.prevent_default(); }
    });
    w.add_event_listener_with_callback_and_bool("keydown", keys.as_ref().unchecked_ref(), true)?;
    keys.forget();

    crate::overlay::boot(&o.look, o.w, o.h);

    // "stage-ready" gửi từ ready(), sau khi đoạn nạp đã gắn window.__od
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opts_from_query() {
        let o = parse_opts("?w=1280&h=720&mode=final&fade=0&freeze=1");
        assert_eq!((o.w, o.h, o.final_state, o.fade, o.freeze), (1280.0, 720.0, true, false, true));
        let d = parse_opts("");
        assert_eq!(d, StageOpts::default());
        assert_eq!(parse_opts("?w=-3&h=abc").w, 1920.0);
    }

    #[test]
    fn transition_durations() {
        assert_eq!(transition_ms("slide", 0.0, true, 0.35), 700);
        assert_eq!(transition_ms("", 0.0, true, 0.35), 350);
        assert_eq!(transition_ms("fade", 1.2, true, 0.35), 1200);
        assert_eq!(transition_ms("fade", 99.0, true, 0.35), 5000);
        assert_eq!(transition_ms("zoom", 0.0, false, 0.35), 0);
        assert_eq!(transition_ms("none", 2.0, true, 0.35), 0);
        for k in ["slide", "zoom", "push", "wipe", "iris"] { assert!(moves(k).is_some()) }
        assert!(moves("fade").is_none());
    }

    #[test]
    fn look_and_pad() {
        let o = parse_opts("?look=home&pad=28");
        assert_eq!((o.look.as_str(), o.pad), ("home", 28.0));
        assert_eq!(parse_opts("?look=evil").look, "audience");
    }

    #[test]
    fn fit_centres() {
        assert_eq!(fit_transform(1920.0, 1080.0, 960.0, 1080.0), "translate(0px, 270px) scale(0.5)");
    }

    #[test]
    fn encodes_like_encode_uri() {
        assert_eq!(encode_path("slides/a b#1?.html"), "slides/a%20b%231%3F.html");
        assert_eq!(encode_path("ảnh.html"), "%E1%BA%A3nh.html");
    }

    #[test]
    fn interactive_tags_and_roles() {
        for t in ["video", "VIDEO", "audio", "button", "a", "input", "textarea", "select", "iframe", "canvas", "details", "summary"] {
            assert!(is_interactive_tag(t), "{t}");
        }
        for t in ["div", "span", "p", "h1", "section", "img"] {
            assert!(!is_interactive_tag(t), "{t}");
        }
        for r in ["button", "link", "tab", "checkbox", "slider", "textbox"] {
            assert!(is_interactive_role(r), "{r}");
        }
        assert!(!is_interactive_role("presentation"));
        assert!(!is_interactive_role(""));
    }
}
