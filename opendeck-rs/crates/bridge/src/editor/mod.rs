//! Trình sửa slide (thay src/ui/editor.js của bản Electron): khung slide + bảng thuộc tính,
//! chạy trong trang `deck://localhost/__od/edit.html?w=<W>&h=<H>`.
//!
//! Bên trái: iframe slide `<file>?hpedit` (HTML có `data-hp` + bản đồ nguồn `#hp-src` do crate
//! `edit` sinh), co giãn vừa khung, lớp phủ chọn/rê/chọn nhiều, tay nắm đổi cỡ, đường gióng.
//! Bên phải: cột "Thuộc tính" (`aside.right#inspector`).
//!
//! App → trang (evaluate_script `__od.NAME(...)`):
//! - `edit_load(file, index, select_id, meta_json?)` tải slide (`select_id` "" = không chọn).
//!   `meta_json` (tuỳ chọn): `{"title","transition","transitionDuration","config":bool}` của slide
//!   (config = bộ slide lấy danh sách từ assets/config.js). Thiếu thì đọc `window.SLIDES[index]`
//!   và `window.DECK` trong slide.
//! - `edit_select(id)`; `edit_cmd(name, arg_json)`: undo, redo, preview, delete, duplicate, parent,
//!   addText, addImage `{"path"}`, insertComponent `{"id","x"?,"y"?}`, reload, inspector `{"show"}`,
//!   meta `{...như meta_json}` (cập nhật thông tin slide sau khi app đổi).
//! - `rpc_reply(id, result_json)`: trả lời một `{"kind":"rpc"}`.
//! - `edit_image_picked(rel_path)`: app đã chép ảnh người dùng chọn vào bộ slide (sau `pick-image`).
//!
//! Trang → app (window.ipc.postMessage, JSON):
//! `{"kind":"edit-ready"}`, `{"kind":"edit-loaded","file","index"}`, `{"kind":"edit-sel","ids":[..],"label"}`,
//! `{"kind":"edit-saved","file"}`, `{"kind":"edit-history","undo":bool,"redo":bool}`,
//! `{"kind":"edit-changed","file","structural":bool,"also":[..]}` (+ `"slides":true` khi đổi
//! danh sách/thông tin slide, `"deck":true` khi đổi assets/config.js),
//! `{"kind":"toast","text","err":bool}`, `{"kind":"status","text"}` (dòng trạng thái, "" = xoá),
//! `{"kind":"key","key","mods":bool}` (phím trình sửa không dùng), `{"kind":"pick-image","for":"replace"|"place"|"add"}`,
//! `{"kind":"component-saved","item":{..}}`, `{"kind":"tab","tab":"ai"}` (bấm tab Trợ lý AI),
//! `{"kind":"rpc","id":n,"name":"edit:<x>","args":[..]}` — app gọi `edit::Editor::call(name, &args)`
//! rồi `rpc_reply(id, json)`. Trình sửa KHÔNG tự gửi `edit:upload` (ảnh do app chép, xem `pick-image`).

mod canvas;
mod inspect;
pub mod logic;
pub mod panel;
mod pins;
mod place;

use logic::Rect;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, Element, HtmlElement, HtmlIFrameElement, Window};

// ───────────── trạng thái ─────────────

pub(crate) struct Drag {
    pub els: Vec<Element>,
    pub x0: f64,
    pub y0: f64,
    pub active: bool,
    pub t0s: Vec<(f64, f64)>,
    pub ks: Vec<f64>,
    pub r0: Rect,
    pub rects: Vec<Rect>,
}

pub(crate) struct Resize {
    pub h: String,
    pub el: Element,
    pub x0: f64,
    pub y0: f64,
    pub r0: Rect,
    pub t0: (f64, f64),
    pub k: f64,
    pub img: bool,
    pub text: bool,
    pub rects: Vec<Rect>,
    pub set: Option<Map<String, Value>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Pt { pub x: f64, pub y: f64, pub shift: bool, pub alt: bool }

#[derive(Default, Clone)]
pub(crate) struct Caps { pub data_a: bool, pub loops: Vec<(String, String)>, pub runtime: f64 }

#[derive(Default, Clone, Debug)]
pub(crate) struct Meta { pub title: String, pub transition: String, pub transition_duration: Option<f64>, pub config: Option<bool> }

impl Meta {
    fn from_json(v: &Value) -> Meta {
        Meta {
            title: v["title"].as_str().unwrap_or("").to_string(),
            transition: v["transition"].as_str().unwrap_or("").to_string(),
            transition_duration: v["transitionDuration"].as_f64().filter(|d| *d > 0.0),
            config: v["config"].as_bool(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct SuggestFull { pub sig: String, pub label: String, pub files: Vec<String> }

pub(crate) struct Ed {
    pub w: f64,
    pub h: f64,
    pub file: String,
    pub idx: u32,
    pub meta: Option<Meta>,
    pub frame: HtmlIFrameElement,
    pub wrap: HtmlElement,
    pub canvas: HtmlElement,
    pub insp: HtmlElement,
    pub doc: Option<Document>,
    pub fwin: Option<Window>,
    pub scale: f64,
    pub sel: Option<Element>,
    pub hov: Option<Element>,
    pub editing: Option<Element>,
    pub edit_orig: String,
    pub pending_select: Option<String>,
    pub enter_fx: Option<(String, Option<f64>)>,
    pub queue: js_sys::Promise,
    pub drag: Option<Drag>,
    pub resize: Option<Resize>,
    pub previewing: bool,
    pub preview_timer: Option<i32>,
    pub preview_css: Option<(Element, String)>,
    /// chọn nhiều (Shift + nhấp); `sel` là phần tử nhấp sau cùng
    pub group: Vec<Element>,
    /// bản đồ nguồn: v = phiên bản file, e = id → [mã chữ, class gốc, style gốc]
    pub src_v: Option<String>,
    pub src_e: HashMap<usize, [String; 3]>,
    pub caps: Caps,
    pub pend: Option<(Vec<(Element, Map<String, Value>)>, i32)>,
    pub suggest: Vec<SuggestFull>,
    pub raf: i32,
    pub last_move: Option<Pt>,
    pub pick_mode: String,
    pub load_timer: Option<i32>,
    pub last_sel_msg: String,
}

thread_local! {
    static ED: RefCell<Option<Ed>> = const { RefCell::new(None) };
    static RPC: RefCell<(u32, HashMap<u32, js_sys::Function>)> = RefCell::new((0, HashMap::new()));
}

/// Đọc/ghi trạng thái. Giữ mượn thật ngắn: không gọi hàm khác của trình sửa bên trong `f`.
pub(crate) fn st<R>(f: impl FnOnce(&mut Ed) -> R) -> R {
    ED.with(|e| f(e.borrow_mut().as_mut().expect("trình sửa chưa khởi động")))
}
pub(crate) fn booted() -> bool { ED.with(|e| e.try_borrow().map(|b| b.is_some()).unwrap_or(true)) }

// ───────────── tiện ích DOM ─────────────

pub(crate) fn win() -> Window { web_sys::window().unwrap() }
pub(crate) fn doc() -> Document { win().document().unwrap() }
pub(crate) fn by_id(id: &str) -> Option<HtmlElement> { doc().get_element_by_id(id).and_then(|e| e.dyn_into().ok()) }
pub(crate) fn js_get(o: &JsValue, k: &str) -> JsValue { js_sys::Reflect::get(o, &k.into()).unwrap_or(JsValue::UNDEFINED) }
pub(crate) fn js_set(o: &JsValue, k: &str, v: JsValue) { let _ = js_sys::Reflect::set(o, &k.into(), &v); }
pub(crate) fn js_call(o: &JsValue, k: &str, args: &[JsValue]) -> JsValue {
    // không dùng dyn_into: hàm/đối tượng của iframe thuộc "realm" khác, instanceof luôn sai
    let f = js_get(o, k);
    if !f.is_function() { return JsValue::UNDEFINED }
    let f: js_sys::Function = f.unchecked_into();
    let arr = js_sys::Array::new();
    for a in args { arr.push(a); }
    f.apply(o, &arr).unwrap_or(JsValue::UNDEFINED)
}
pub(crate) fn timeout(ms: i32, f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    win().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms).unwrap_or(0)
}
pub(crate) fn clear_timeout(t: Option<i32>) { if let Some(t) = t { win().clear_timeout_with_handle(t) } }
pub(crate) fn raf(f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    win().request_animation_frame(cb.unchecked_ref()).unwrap_or(0)
}
/// Phần tử trong iframe thuộc realm khác: `dyn_ref::<HtmlElement>()` (instanceof) luôn sai,
/// nên đọc thẳng thuộc tính `style`.
pub(crate) fn style_of(el: &Element) -> Option<web_sys::CssStyleDeclaration> {
    let s = js_get(el, "style");
    if s.is_object() { Some(s.unchecked_into()) } else { None }
}

/// Node → Element (nút chữ → phần tử cha), không dùng instanceof.
pub(crate) fn as_el(n: &web_sys::Node) -> Option<Element> {
    if n.node_type() == 1 { Some(n.clone().unchecked_into()) } else { n.parent_element() }
}
pub(crate) fn set_css(el: &Element, k: &str, v: &str) { if let Some(s) = style_of(el) { let _ = s.set_property(k, v); } }
pub(crate) fn rm_css(el: &Element, k: &str) { if let Some(s) = style_of(el) { let _ = s.remove_property(k); } }
pub(crate) fn get_css(el: &Element, k: &str) -> String { style_of(el).and_then(|s| s.get_property_value(k).ok()).unwrap_or_default() }

pub(crate) fn post(v: Value) { crate::post(&v.to_string()) }
pub(crate) fn toast(text: &str, err: bool) { post(json!({ "kind": "toast", "text": text, "err": err })) }
pub(crate) fn status(text: &str) { post(json!({ "kind": "status", "text": text })) }
/// Ghi thành công (saved() của bản Electron).
pub(crate) fn saved() { let f = st(|s| s.file.clone()); post(json!({ "kind": "edit-saved", "file": f })) }

pub(crate) fn id_of(el: &Element) -> Option<usize> { el.get_attribute("data-hp").and_then(|v| v.trim().parse().ok()) }

// ───────────── RPC tới app ─────────────

/// Gọi `edit:<name>` ở app (như `hp.edit.<name>(...args)` của bản Electron), chờ `rpc_reply`.
pub(crate) async fn rpc(name: &str, args: Value) -> Value {
    let id = RPC.with(|r| { let mut r = r.borrow_mut(); r.0 += 1; r.0 });
    let p = js_sys::Promise::new(&mut |res, _rej| { RPC.with(|r| { r.borrow_mut().1.insert(id, res); }); });
    post(json!({ "kind": "rpc", "id": id, "name": format!("edit:{name}"), "args": args }));
    let v = JsFuture::from(p).await.ok().and_then(|v| v.as_string()).and_then(|s| serde_json::from_str::<Value>(&s).ok());
    v.unwrap_or_else(|| json!({ "ok": false, "error": "App không trả lời" }))
}

/// App trả lời một yêu cầu `{"kind":"rpc","id":..}`.
#[wasm_bindgen]
pub fn rpc_reply(id: u32, result_json: &str) {
    let f = RPC.with(|r| r.borrow_mut().1.remove(&id));
    if let Some(f) = f { let _ = f.call1(&JsValue::NULL, &result_json.into()); }
}

pub(crate) fn ok(r: &Value) -> bool { r["ok"].as_bool() == Some(true) }
pub(crate) fn err_text(r: &Value) -> String { r["error"].as_str().unwrap_or("Lỗi không rõ").to_string() }

/// Đợi mọi thao tác đang xếp hàng xong (`await queue`).
pub(crate) async fn settle() {
    let q = st(|s| s.queue.clone());
    let _ = JsFuture::from(q).await;
}

#[derive(Default, Clone)]
pub(crate) struct OpOpts {
    pub reload: bool,
    /// Some(None) = tải lại và không chọn gì
    pub select_after: Option<Option<usize>>,
}

/// Gửi thao tác sửa (xếp hàng nối tiếp như `queue = queue.then(...)`). Trả Promise kết quả JSON.
pub(crate) fn op(ops: Value, o: OpOpts) { let _ = op_p(ops, o); }

pub(crate) fn op_p(ops: Value, o: OpOpts) -> js_sys::Promise {
    let prev = st(|s| s.queue.clone());
    let p = wasm_bindgen_futures::future_to_promise(async move {
        let _ = JsFuture::from(prev).await;
        let r = op_run(ops, o).await;
        Ok(JsValue::from_str(&r.to_string()))
    });
    st(|s| s.queue = p.clone());
    p
}

/// Chạy `f` sau khi Promise xong (`.then(() => f())`).
pub(crate) fn then(p: js_sys::Promise, f: impl FnOnce() + 'static) {
    wasm_bindgen_futures::spawn_local(async move { let _ = JsFuture::from(p).await; f(); });
}

async fn op_run(ops: Value, o: OpOpts) -> Value {
    let (file, v) = st(|s| (s.file.clone(), s.src_v.clone()));
    let r = rpc("ops", json!([file, ops, v])).await;
    if !ok(&r) {
        toast(&err_text(&r), true);
        let id = st(|s| s.sel.as_ref().and_then(id_of));
        reload(id);
        return r;
    }
    st(|s| {
        if s.src_v.is_some() {
            if let Some(v) = r["v"].as_str().filter(|v| !v.is_empty()) {
                s.src_v = Some(v.to_string());
                if let Some(m) = r["src"].as_object() {
                    for (k, a) in m {
                        if let (Ok(k), Some(a)) = (k.parse::<usize>(), a.as_array()) {
                            let g = |i: usize| a.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                            s.src_e.insert(k, [g(0), g(1), g(2)]);
                        }
                    }
                }
            }
        }
    });
    let structural = r["structural"].as_bool() == Some(true);
    if r["changed"].as_bool() == Some(true) {
        saved();
        post(json!({ "kind": "edit-changed", "file": file, "structural": structural, "also": r["also"].clone() }));
    }
    sync_note(&r);
    if o.reload || structural {
        let sel = r["selectId"].as_u64().map(|x| x as usize).or_else(|| o.select_after.flatten());
        reload(sel);
    }
    update_history();
    r
}

/// Báo kết quả đồng bộ khối dùng chung.
pub(crate) fn sync_note(r: &Value) {
    let n = r["also"].as_array().map(Vec::len).unwrap_or(0);
    let k = r["skipped"].as_array().map(Vec::len).unwrap_or(0);
    if k > 0 {
        toast(&format!("Đã đổi theo ở {n} slide khác. {k} slide có bản khối chung đã bị sửa riêng nên giữ nguyên (chọn khối → Đồng bộ lại để ghi đè)."), true);
    } else if n > 0 {
        toast(&format!("Đã đổi theo ở {n} slide khác (khối dùng chung)"), false);
    }
}

/// Gom thay đổi kiểu (nhiều phần tử cùng lúc) thành một lần ghi = một bước hoàn tác.
pub(crate) fn commit_style(el: &Element, set: Map<String, Value>) {
    let old = st(|s| {
        let (mut m, t) = s.pend.take().unwrap_or_default();
        match m.iter_mut().find(|(e, _)| e == el) {
            Some((_, x)) => x.extend(set),
            None => m.push((el.clone(), set)),
        }
        s.pend = Some((m, 0));
        t
    });
    if old != 0 { win().clear_timeout_with_handle(old) }
    let t = timeout(400, flush_style);
    st(|s| if let Some(p) = s.pend.as_mut() { p.1 = t });
}

pub(crate) fn flush_style() {
    let Some((m, t)) = st(|s| s.pend.take()) else { return };
    if t != 0 { win().clear_timeout_with_handle(t) }
    let d = st(|s| s.doc.clone());
    let ops: Vec<Value> = m.into_iter()
        .filter(|(el, _)| d.as_ref().is_some_and(|d| d.contains(Some(el))))
        .filter_map(|(el, set)| id_of(&el).map(|id| json!({ "op": "style", "id": id, "set": set })))
        .collect();
    if !ops.is_empty() { op(Value::Array(ops), OpOpts::default()); }
}

/// Đổi kiểu ngay trên slide (xem trước) rồi hẹn ghi.
pub(crate) fn live_style(el: &Element, set: Map<String, Value>) {
    for (k, v) in &set {
        match v.as_str() { Some(x) if !x.is_empty() => set_css(el, k, x), _ => rm_css(el, k) }
    }
    canvas::draw_sel();
    commit_style(el, set);
}

pub(crate) fn update_history() {
    wasm_bindgen_futures::spawn_local(async {
        let f = st(|s| s.file.clone());
        if f.is_empty() { return }
        let r = rpc("history", json!([f])).await;
        let n = |k: &str| ok(&r) && r[k].as_u64().unwrap_or(0) > 0;
        post(json!({ "kind": "edit-history", "undo": n("undo"), "redo": n("redo") }));
    });
}

pub(crate) fn undo(redo: bool) {
    wasm_bindgen_futures::spawn_local(async move {
        canvas::commit_edit();
        flush_style();
        settle().await;
        let f = st(|s| s.file.clone());
        let r = rpc(if redo { "redo" } else { "undo" }, json!([f])).await;
        if !ok(&r) { return toast(&err_text(&r), true) }
        if r["changed"].as_bool() != Some(true) {
            return toast(if redo { "Không còn gì để làm lại" } else { "Không còn gì để hoàn tác" }, false);
        }
        let n = r["also"].as_array().map(Vec::len).unwrap_or(0);
        if n > 0 { toast(&format!("{} cả {n} slide khác (khối dùng chung)", if redo { "Làm lại" } else { "Hoàn tác" }), false) }
        saved();
        post(json!({ "kind": "edit-changed", "file": f, "structural": r["structural"].as_bool() == Some(true), "also": r["also"].clone() }));
        let id = st(|s| s.sel.as_ref().and_then(id_of));
        reload(id);
    });
}

// ───────────── tải slide ─────────────

fn page_base() -> String {
    let l = win().location();
    format!("{}//{}/", l.protocol().unwrap_or_default(), l.host().unwrap_or_default())
}

/// Tải slide `file` (chỉ số `idx`), chọn phần tử `select` khi tải xong.
pub(crate) fn load_slide(file: &str, idx: u32, select: Option<String>) {
    if st(|s| s.previewing) { canvas::preview_stop() }
    canvas::commit_edit();
    flush_style();
    let frame = st(|s| {
        let other = s.idx != idx || s.file != file;
        let first = s.file.is_empty();
        s.enter_fx = if other && !first {
            Some(s.meta.as_ref().map(|m| (m.transition.clone(), m.transition_duration)).unwrap_or_default())
        } else { None };
        s.file = file.to_string();
        s.idx = idx;
        s.pending_select = select.filter(|x| !x.is_empty());
        s.sel = None;
        s.hov = None;
        s.group.clear();
        s.drag = None;
        s.frame.clone()
    });
    canvas::draw_sel();
    canvas::draw_hover();
    let old = st(|s| s.load_timer.take());
    clear_timeout(old);
    let t = timeout(300, || { if let Some(l) = by_id("loading") { let _ = l.class_list().add_1("on"); } });
    st(|s| s.load_timer = Some(t));
    let url = format!("{}{}?hpedit=1&t={}", page_base(), crate::stage::encode_path(file), js_sys::Date::now() as u64);
    match frame.content_window() {
        Some(w) => { let _ = w.location().replace(&url); }
        None => frame.set_src(&url),
    }
    inspect::render();
    update_history();
}

/// Tải lại slide đang sửa.
pub(crate) fn reload(select: Option<usize>) {
    let (f, i) = st(|s| (s.file.clone(), s.idx));
    if f.is_empty() { return }
    load_slide(&f, i, select.map(|x| x.to_string()));
}

fn on_frame_load() {
    let (frame, file) = st(|s| (s.frame.clone(), s.file.clone()));
    if file.is_empty() { return }
    let t = st(|s| s.load_timer.take());
    clear_timeout(t);
    if let Some(l) = by_id("loading") { let _ = l.class_list().remove_1("on"); }
    let (Some(d), Some(w)) = (frame.content_document(), frame.content_window()) else { return };
    if !w.location().search().unwrap_or_default().contains("hpedit") { return }
    let fx = st(|s| { s.doc = Some(d.clone()); s.fwin = Some(w.clone()); s.enter_fx.take() });
    if let Some((t, dur)) = fx { canvas::play_enter(&t, dur) }
    let (v, e) = d.get_element_by_id("hp-src").and_then(|x| x.text_content()).and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|m| {
            let e: HashMap<usize, [String; 3]> = m["e"].as_array().map(|a| a.iter().enumerate().map(|(i, x)| {
                let g = |k: usize| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                (i, [g(0), g(1), g(2)])
            }).collect()).unwrap_or_default();
            (m["v"].as_str().map(str::to_string), e)
        }).unwrap_or((None, HashMap::new()));
    let caps = canvas::detect_caps(&d, &w);
    st(|s| { s.src_v = v; s.src_e = e; s.caps = caps; });
    canvas::hook_frame(&w);
    canvas::post_play(&w);
    timeout(60, move || {
        st(|s| s.suggest.clear());
        let pend = st(|s| s.pending_select.take());
        let el = pend.and_then(|id| d.query_selector(&format!("[data-hp=\"{id}\"]")).ok().flatten());
        if el.is_some() { canvas::select(el) } else { inspect::render() }
        inspect::load_suggest();
        let (f, i) = st(|s| (s.file.clone(), s.idx));
        post(json!({ "kind": "edit-loaded", "file": f, "index": i }));
    });
}

// ───────────── khởi động ─────────────

pub(crate) fn listen<E: JsCast + wasm_bindgen::convert::FromWasmAbi + 'static>(target: &web_sys::EventTarget, ty: &str, capture: bool, f: impl FnMut(E) + 'static) {
    let cb = Closure::<dyn FnMut(E)>::new(f);
    let _ = target.add_event_listener_with_callback_and_bool(ty, cb.as_ref().unchecked_ref(), capture);
    cb.forget();
}

pub fn boot(search: &str) -> Result<(), JsValue> {
    let (w, h) = logic::parse_size(search);
    let need = |id: &str| by_id(id).ok_or_else(|| JsValue::from_str(&format!("thiếu #{id}")));
    let frame: HtmlIFrameElement = need("frame")?.dyn_into()?;
    let wrap = need("stageWrap")?;
    let canvas_el = need("canvas")?;
    let insp = need("inspector")?;
    for el in [frame.unchecked_ref::<HtmlElement>(), &wrap] {
        let _ = el.style().set_property("width", &format!("{w}px"));
        let _ = el.style().set_property("height", &format!("{h}px"));
    }
    ED.with(|e| *e.borrow_mut() = Some(Ed {
        w, h, file: String::new(), idx: 0, meta: None, frame: frame.clone(), wrap, canvas: canvas_el.clone(), insp,
        doc: None, fwin: None, scale: 1.0, sel: None, hov: None, editing: None, edit_orig: String::new(), pending_select: None, enter_fx: None,
        queue: js_sys::Promise::resolve(&JsValue::UNDEFINED), drag: None, resize: None, previewing: false, preview_timer: None, preview_css: None,
        group: Vec::new(), src_v: None, src_e: HashMap::new(), caps: Caps { runtime: 1.0, ..Default::default() }, pend: None, suggest: Vec::new(),
        raf: 0, last_move: None, pick_mode: "add".into(), load_timer: None, last_sel_msg: String::new(),
    }));
    listen::<web_sys::Event>(&frame, "load", false, |_| on_frame_load());
    canvas::boot(&canvas_el)?;
    inspect::boot();
    place::boot();
    pins::boot();
    inspect::render();
    Ok(())
}

// ───────────── hàm xuất cho app ─────────────

/// Tải slide `file` (đường dẫn tương đối trong bộ slide) ở vị trí `index`; `select_id` "" = không chọn.
#[wasm_bindgen]
pub fn edit_load(file: &str, index: u32, select_id: &str, meta_json: Option<String>) {
    if !booted() { return }
    if let Some(m) = meta_json.as_deref().and_then(|j| serde_json::from_str::<Value>(j).ok()) {
        let m = Meta::from_json(&m);
        st(|s| s.meta = Some(m));
    } else {
        st(|s| s.meta = None);
    }
    load_slide(file, index, Some(select_id.to_string()));
}

/// Chọn phần tử theo `data-hp` ("" = bỏ chọn).
#[wasm_bindgen]
pub fn edit_select(id: &str) {
    if !booted() { return }
    let d = st(|s| s.doc.clone());
    if id.is_empty() { return canvas::select(None) }
    match d.and_then(|d| d.query_selector(&format!("[data-hp=\"{}\"]", id.replace('"', ""))).ok().flatten()) {
        Some(el) => canvas::select(Some(el)),
        None => st(|s| s.pending_select = Some(id.to_string())),
    }
}

/// Lệnh từ thanh trên / menu của app.
#[wasm_bindgen]
pub fn edit_cmd(name: &str, arg_json: &str) {
    if !booted() { return }
    let a: Value = serde_json::from_str(arg_json).unwrap_or(Value::Null);
    match name {
        "undo" => undo(false),
        "redo" => undo(true),
        "preview" => canvas::preview(),
        "delete" => canvas::remove_sel(),
        "duplicate" => { if let Some(id) = st(|s| s.sel.as_ref().and_then(id_of)) { op(json!([{ "op": "duplicate", "id": id }]), OpOpts::default()); } }
        "parent" => { let p = st(|s| s.sel.clone()).and_then(|e| canvas::parent_hp(&e)); if p.is_some() { canvas::select(p) } }
        "addText" => inspect::insert_comp("para".into(), Some(140.0), Some(420.0)),
        "addImage" => { if let Some(p) = a["path"].as_str() { inspect::image_picked(p.to_string(), "add".into()) } }
        "insertComponent" => { if let Some(id) = a["id"].as_str() { inspect::insert_comp(id.to_string(), a["x"].as_f64(), a["y"].as_f64()) } }
        "insertHtml" => {
            if let Some(html) = a["html"].as_str().filter(|s| !s.trim().is_empty()) {
                if let Some(stg) = canvas::stage_el() {
                    let body = match (a["x"].as_f64(), a["y"].as_f64()) {
                        (Some(x), Some(y)) => place::position_html_at(html, x, y),
                        _ => html.to_string(),
                    };
                    op(json!([{ "op": "insert", "id": id_of(&stg), "html": body }]), OpOpts::default());
                } else {
                    toast("Slide này không có khung .stage để chèn", true);
                }
            }
        }
        "beginPlace" => place::begin(&a),
        "cancelPlace" => place::cancel(true),
        "setPins" => pins::set_pins(&a),
        "beginPinMode" => pins::begin_mode(&a),
        "cancelPinMode" => pins::cancel_mode(true),
        "focusPin" => pins::focus_pin(&a),
        "captureSel" => {
            let sel = st(|s| s.sel.clone());
            match sel.and_then(|e| id_of(&e).map(|id| (id, e.tag_name()))) {
                Some((id, tag)) => post(json!({ "kind": "vault-sel", "id": id, "tag": tag })),
                None => toast("Hãy chọn 1 khối hoặc hình SVG trên slide trước khi lưu vào Kho.", true),
            }
        }
        "reload" => { let id = st(|s| s.sel.as_ref().and_then(id_of)); reload(id) }
        "inspector" => {
            let show = a["show"].as_bool().unwrap_or(true);
            let _ = doc().body().unwrap().class_list().toggle_with_force("noinsp", !show);
            canvas::fit();
        }
        "meta" => {
            let m = Meta::from_json(&a);
            st(|s| s.meta = Some(m));
            if st(|s| s.sel.is_none()) { inspect::render() }
        }
        _ => {}
    }
}

/// Ảnh người dùng chọn (sau `pick-image`) đã được app chép vào bộ slide: `rel_path` tương đối với slide.
#[wasm_bindgen]
pub fn edit_image_picked(rel_path: &str) {
    if !booted() || rel_path.is_empty() { return }
    let mode = st(|s| std::mem::replace(&mut s.pick_mode, "add".into()));
    inspect::image_picked(rel_path.to_string(), mode);
}
