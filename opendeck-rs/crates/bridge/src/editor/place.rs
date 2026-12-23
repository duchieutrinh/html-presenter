//! Chế độ "chọn & đặt trực tiếp" (x, y) cho thành phần và tài sản Kho SVG/HTML trên canvas 1920×1080.
//! Hoạt động hoàn toàn bên trong WebView2 (`#placeLayer`) để không vướng airspace HWND giữa Iced và iframe trên Windows.

use super::{by_id, canvas, doc, id_of, inspect, listen, op, st, toast, OpOpts};
use serde_json::{json, Value};
use std::cell::RefCell;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, KeyboardEvent, MouseEvent};

struct PlaceReq {
    kind: String, // "comp" | "html"
    id: Option<String>,
    html: Option<String>,
    label: String,
    w: f64,
    h: f64,
}

thread_local! {
    static PENDING: RefCell<Option<PlaceReq>> = const { RefCell::new(None) };
}

fn layer_el() -> Option<HtmlElement> {
    by_id("placeLayer")
}
fn ghost_el() -> Option<HtmlElement> {
    by_id("placeGhost")
}
fn hint_el() -> Option<HtmlElement> {
    by_id("placeHint")
}

/// Quy đổi toạ độ chuột màn hình sang toạ độ stage `(1920×1080)`.
fn stage_xy(ev: &MouseEvent) -> (f64, f64) {
    let Some(wrap) = by_id("stageWrap") else { return (140.0, 200.0) };
    let r = wrap.get_bounding_client_rect();
    let (sw, sh, scale) = st(|s| (s.w, s.h, s.scale.max(0.01)));
    let x = ((ev.client_x() as f64 - r.left()) / scale).clamp(0.0, (sw - 40.0).max(0.0));
    let y = ((ev.client_y() as f64 - r.top()) / scale).clamp(0.0, (sh - 40.0).max(0.0));
    (x.round(), y.round())
}

fn update_ghost(ev: &MouseEvent) {
    let (x, y) = stage_xy(ev);
    let info = PENDING.with(|p| p.borrow().as_ref().map(|r| (r.label.clone(), r.w, r.h)));
    let Some((label, w, h)) = info else { return };
    let (sw, sh) = st(|s| (s.w, s.h));
    let left = (x - w / 2.0).clamp(0.0, (sw - w).max(0.0)).round();
    let top = (y - h / 2.0).clamp(0.0, (sh - h).max(0.0)).round();
    if let Some(g) = ghost_el() {
        let s = g.style();
        let _ = s.set_property("display", "flex");
        let _ = s.set_property("left", &format!("{left}px"));
        let _ = s.set_property("top", &format!("{top}px"));
        let _ = s.set_property("width", &format!("{w}px"));
        let _ = s.set_property("height", &format!("{h}px"));
        g.set_text_content(Some(&format!("{label}  ({left}, {top})")));
    }
}

pub(crate) fn position_html_at(raw_html: &str, x: f64, y: f64) -> String {
    let trimmed = raw_html.trim();
    let left = x.round() as i64;
    let top = y.round() as i64;
    let lo = trimmed.to_ascii_lowercase();
    if lo.contains("position:absolute") || lo.contains("position: absolute") {
        trimmed.to_string()
    } else if lo.starts_with("<svg") {
        format!("<div style=\"position:absolute;left:{left}px;top:{top}px;width:360px;max-width:none\">{trimmed}</div>")
    } else {
        format!("<div style=\"position:absolute;left:{left}px;top:{top}px\">{trimmed}</div>")
    }
}

pub(crate) fn begin(arg: &Value) {
    let kind = arg["kind"].as_str().unwrap_or("comp").to_string();
    let id = arg["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let html = arg["html"].as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
    if kind == "comp" && id.is_none() {
        return;
    }
    if kind == "html" && html.is_none() {
        return;
    }
    let label = arg["label"].as_str().unwrap_or("Thành phần").to_string();
    let w = arg["w"].as_f64().filter(|&v| v >= 40.0).unwrap_or(if kind == "html" { 380.0 } else { 520.0 });
    let h = arg["h"].as_f64().filter(|&v| v >= 40.0).unwrap_or(if kind == "html" { 180.0 } else { 150.0 });

    PENDING.with(|p| {
        *p.borrow_mut() = Some(PlaceReq {
            kind,
            id,
            html,
            label: label.clone(),
            w,
            h,
        })
    });
    if let Some(layer) = layer_el() {
        let _ = layer.style().set_property("display", "block");
    }
    if let Some(g) = ghost_el() {
        let _ = g.style().set_property("display", "none");
    }
    if let Some(hi) = hint_el() {
        hi.set_text_content(Some(&format!("Rê chuột để đặt «{label}» · Bấm chuột trái để đặt · Esc / chuột phải để huỷ")));
    }
}

pub(crate) fn cancel(silent: bool) {
    let had = PENDING.with(|p| p.borrow_mut().take().is_some());
    if let Some(layer) = layer_el() {
        let _ = layer.style().set_property("display", "none");
    }
    if let Some(g) = ghost_el() {
        let _ = g.style().set_property("display", "none");
    }
    if had && !silent {
        toast("Đã huỷ đặt thành phần", false);
    }
}

pub(crate) fn boot() {
    let Some(layer) = layer_el() else { return };
    listen::<MouseEvent>(layer.as_ref(), "mousemove", false, |ev| {
        if PENDING.with(|p| p.borrow().is_some()) {
            update_ghost(&ev);
        }
    });
    listen::<MouseEvent>(layer.as_ref(), "contextmenu", false, |ev| {
        ev.prevent_default();
        cancel(false);
    });
    listen::<MouseEvent>(layer.as_ref(), "mousedown", false, |ev| {
        if ev.button() != 0 {
            return;
        }
        let Some(req) = PENDING.with(|p| p.borrow_mut().take()) else { return };
        ev.prevent_default();
        ev.stop_propagation();
        let (x, y) = stage_xy(&ev);
        let (sw, sh) = st(|s| (s.w, s.h));
        let left = (x - req.w / 2.0).clamp(0.0, (sw - req.w).max(0.0)).round();
        let top = (y - req.h / 2.0).clamp(0.0, (sh - req.h).max(0.0)).round();
        cancel(true);
        match req.kind.as_str() {
            "comp" => {
                if let Some(id) = req.id {
                    inspect::insert_comp(id, Some(left), Some(top));
                }
            }
            "html" => {
                if let Some(raw) = req.html {
                    if let Some(stg) = canvas::stage_el() {
                        let positioned = position_html_at(&raw, left, top);
                        op(json!([{ "op": "insert", "id": id_of(&stg), "html": positioned }]), OpOpts::default());
                    } else {
                        toast("Slide này không có khung .stage để chèn", true);
                    }
                }
            }
            _ => {}
        }
    });
    let d = doc();
    listen::<KeyboardEvent>(d.unchecked_ref(), "keydown", true, |ev| {
        if ev.key() == "Escape" && PENDING.with(|p| p.borrow().is_some()) {
            ev.prevent_default();
            ev.stop_propagation();
            cancel(false);
        }
    });
}
