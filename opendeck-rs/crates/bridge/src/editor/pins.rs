//! Lớp ghim góp ý cộng tác (`#pinLayer` & `#pinModeLayer`) chạy ngay trên canvas 1920×1080 trong WebView2.
//! Kích thước luôn nhân với `--k` (tỉ lệ nghịch `1 / stageScale`) để chữ và nút đọc rõ ở mọi cỡ cửa sổ.

use super::{by_id, doc, listen, post, st, toast};
use serde_json::{json, Value};
use std::cell::RefCell;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlTextAreaElement, KeyboardEvent, MouseEvent};

#[derive(Clone, Debug)]
struct PinItem {
    id: String,
    x: f64,
    y: f64,
    author_name: String,
    body: String,
    resolved: bool,
}

#[derive(Default)]
struct PinState {
    items: Vec<PinItem>,
    active_id: Option<String>,
    mode: bool,
    draft_xy: Option<(f64, f64)>,
}

thread_local! {
    static STATE: RefCell<PinState> = RefCell::new(PinState::default());
}

fn pin_layer() -> Option<HtmlElement> { by_id("pinLayer") }
fn mode_layer() -> Option<HtmlElement> { by_id("pinModeLayer") }
fn mode_hint() -> Option<HtmlElement> { by_id("pinModeHint") }
fn composer() -> Option<HtmlElement> { by_id("pinComposer") }
fn pin_text() -> Option<HtmlTextAreaElement> { by_id("pinText").and_then(|e| e.dyn_into().ok()) }
fn pin_coords() -> Option<HtmlElement> { by_id("pinCoords") }

fn stage_xy(ev: &MouseEvent) -> (f64, f64) {
    let Some(wrap) = by_id("stageWrap") else { return (960.0, 240.0) };
    let r = wrap.get_bounding_client_rect();
    let (sw, sh, scale) = st(|s| (s.w, s.h, s.scale.max(0.01)));
    let x = ((ev.client_x() as f64 - r.left()) / scale).clamp(0.0, sw);
    let y = ((ev.client_y() as f64 - r.top()) / scale).clamp(0.0, sh);
    (x.round(), y.round())
}

/// Tính vị trí thẻ bình luận mở rộng `(left, top)` theo hệ toạ độ stage, tự lật trái/lên khi sát mép.
pub fn pin_card_pos(x: f64, y: f64, sw: f64, sh: f64, k: f64) -> (f64, f64) {
    let card_w = 250.0 * k;
    let card_h = 150.0 * k;
    let gap = 18.0 * k;
    let left = if x + gap + card_w <= sw - 8.0 * k {
        x + gap
    } else {
        (x - gap - card_w).max(8.0 * k)
    };
    let top = if y + card_h <= sh - 8.0 * k {
        y.max(8.0 * k)
    } else {
        (y - card_h).max(8.0 * k)
    };
    (left.round(), top.round())
}

/// Kẹp hộp nhập ghim mới `(left, top)` nằm gọn trong khung slide.
pub fn clamp_composer_pos(x: f64, y: f64, sw: f64, sh: f64, k: f64) -> (f64, f64) {
    let cw = 280.0 * k;
    let ch = 175.0 * k;
    let left = x.clamp(12.0 * k, (sw - cw - 12.0 * k).max(12.0 * k));
    let top = y.clamp(12.0 * k, (sh - ch - 12.0 * k).max(12.0 * k));
    (left.round(), top.round())
}

fn render() {
    let Some(layer) = pin_layer() else { return };
    layer.set_inner_html("");
    let (items, active_id) = STATE.with(|s| {
        let b = s.borrow();
        (b.items.clone(), b.active_id.clone())
    });
    if items.is_empty() {
        return;
    }
    let d = doc();
    let (sw, sh, scale) = st(|s| (s.w, s.h, s.scale.max(0.01)));
    let k = (1.0 / scale).clamp(0.5, 8.0);

    for (idx, item) in items.iter().enumerate() {
        let is_active = active_id.as_deref() == Some(item.id.as_str());
        let Ok(dot_el) = d.create_element("button") else { continue };
        let Ok(dot) = dot_el.dyn_into::<HtmlElement>() else { continue };
        let mut cls = "pinDot".to_string();
        if item.resolved { cls.push_str(" resolved"); }
        if is_active { cls.push_str(" active"); }
        dot.set_class_name(&cls);
        let _ = dot.set_attribute("type", "button");
        let _ = dot.set_attribute("title", &format!("{} ({:.0}, {:.0})", item.author_name, item.x, item.y));
        dot.set_text_content(Some(&format!("{}", idx + 1)));
        let st_css = dot.style();
        let _ = st_css.set_property("left", &format!("{:.0}px", item.x));
        let _ = st_css.set_property("top", &format!("{:.0}px", item.y));

        let cid = item.id.clone();
        listen::<MouseEvent>(dot.as_ref(), "mousedown", false, |ev| {
            ev.stop_propagation();
        });
        listen::<MouseEvent>(dot.as_ref(), "click", false, move |ev| {
            ev.stop_propagation();
            ev.prevent_default();
            let toggle_id = cid.clone();
            STATE.with(|s| {
                let mut b = s.borrow_mut();
                if b.active_id.as_deref() == Some(toggle_id.as_str()) {
                    b.active_id = None;
                } else {
                    b.active_id = Some(toggle_id);
                }
            });
            render();
        });
        let _ = layer.append_child(&dot);

        if is_active {
            let (cx, cy) = pin_card_pos(item.x, item.y, sw, sh, k);
            let Ok(card_el) = d.create_element("div") else { continue };
            let Ok(card) = card_el.dyn_into::<HtmlElement>() else { continue };
            card.set_class_name("pinCard");
            let cs = card.style();
            let _ = cs.set_property("left", &format!("{cx:.0}px"));
            let _ = cs.set_property("top", &format!("{cy:.0}px"));
            listen::<MouseEvent>(card.as_ref(), "mousedown", false, |ev| ev.stop_propagation());
            listen::<MouseEvent>(card.as_ref(), "click", false, |ev| ev.stop_propagation());

            if let Ok(head) = d.create_element("div") {
                head.set_class_name("pinCardHead");
                if let Ok(who) = d.create_element("b") {
                    who.set_text_content(Some(&format!("#{} · {}", idx + 1, item.author_name)));
                    let _ = head.append_child(&who);
                }
                if let Ok(xy) = d.create_element("span") {
                    xy.set_text_content(Some(&format!("({:.0}, {:.0})", item.x, item.y)));
                    let _ = head.append_child(&xy);
                }
                let _ = card.append_child(&head);
            }
            if let Ok(body) = d.create_element("div") {
                body.set_class_name("pinCardBody");
                body.set_text_content(Some(&item.body));
                let _ = card.append_child(&body);
            }
            if let Ok(foot) = d.create_element("div") {
                foot.set_class_name("pinCardFoot");
                if let Ok(btn_res) = d.create_element("button") {
                    btn_res.set_class_name("pinCardBtn");
                    let _ = btn_res.set_attribute("type", "button");
                    btn_res.set_text_content(Some(if item.resolved { "Mở lại" } else { "Đánh dấu xong" }));
                    let cid2 = item.id.clone();
                    let next_res = !item.resolved;
                    listen::<MouseEvent>(btn_res.unchecked_ref(), "click", false, move |ev| {
                        ev.stop_propagation();
                        post(json!({ "kind": "collab-pin-resolve", "commentId": cid2, "resolved": next_res }));
                    });
                    let _ = foot.append_child(&btn_res);
                }
                if let Ok(btn_cls) = d.create_element("button") {
                    btn_cls.set_class_name("pinCardBtn");
                    let _ = btn_cls.set_attribute("type", "button");
                    btn_cls.set_text_content(Some("Đóng"));
                    listen::<MouseEvent>(btn_cls.unchecked_ref(), "click", false, |ev| {
                        ev.stop_propagation();
                        STATE.with(|s| s.borrow_mut().active_id = None);
                        render();
                    });
                    let _ = foot.append_child(&btn_cls);
                }
                let _ = card.append_child(&foot);
            }
            let _ = layer.append_child(&card);
        }
    }
}

pub(crate) fn set_pins(arg: &Value) {
    let mut list = Vec::new();
    if let Some(arr) = arg["pins"].as_array() {
        for v in arr {
            let Some(id) = v["id"].as_str() else { continue };
            list.push(PinItem {
                id: id.to_string(),
                x: v["x"].as_f64().unwrap_or(960.0),
                y: v["y"].as_f64().unwrap_or(240.0),
                author_name: v["authorName"].as_str().unwrap_or("Thành viên").to_string(),
                body: v["body"].as_str().unwrap_or("").to_string(),
                resolved: v["resolved"].as_bool().unwrap_or(false),
            });
        }
    }
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        if let Some(aid) = b.active_id.clone() {
            if !list.iter().any(|p| p.id == aid) {
                b.active_id = None;
            }
        }
        b.items = list;
    });
    render();
}

pub(crate) fn focus_pin(arg: &Value) {
    let id = arg["id"].as_str().map(str::to_string);
    STATE.with(|s| s.borrow_mut().active_id = id);
    render();
}

pub(crate) fn begin_mode(arg: &Value) {
    let slide = arg["slide"].as_u64().unwrap_or(0);
    STATE.with(|s| {
        let mut b = s.borrow_mut();
        b.mode = true;
        b.draft_xy = None;
        b.active_id = None;
    });
    render();
    if let Some(ml) = mode_layer() {
        let _ = ml.style().set_property("display", "block");
    }
    if let Some(comp) = composer() {
        let _ = comp.style().set_property("display", "none");
    }
    if let Some(hi) = mode_hint() {
        let lbl = if slide > 0 {
            format!("Bấm vị trí trên Slide {slide} để ghim góp ý · Esc / chuột phải để huỷ")
        } else {
            "Bấm vị trí trên slide để ghim góp ý · Esc / chuột phải để huỷ".to_string()
        };
        hi.set_text_content(Some(&lbl));
    }
}

pub(crate) fn cancel_mode(silent: bool) {
    let was = STATE.with(|s| {
        let mut b = s.borrow_mut();
        let prev = b.mode;
        b.mode = false;
        b.draft_xy = None;
        prev
    });
    if let Some(ml) = mode_layer() {
        let _ = ml.style().set_property("display", "none");
    }
    if let Some(comp) = composer() {
        let _ = comp.style().set_property("display", "none");
    }
    if let Some(ta) = pin_text() {
        ta.set_value("");
    }
    if was && !silent {
        toast("Đã huỷ chế độ ghim góp ý", false);
    }
}

fn submit_draft() {
    let xy = STATE.with(|s| s.borrow().draft_xy);
    let Some((x, y)) = xy else { return };
    let body = pin_text().map(|t| t.value().trim().to_string()).unwrap_or_default();
    if body.is_empty() {
        toast("Hãy nhập nội dung góp ý trước khi ghim.", true);
        return;
    }
    cancel_mode(true);
    post(json!({ "kind": "collab-pin-add", "x": x, "y": y, "body": body }));
}

pub(crate) fn boot() {
    let Some(ml) = mode_layer() else { return };
    listen::<MouseEvent>(ml.as_ref(), "contextmenu", false, |ev| {
        ev.prevent_default();
        cancel_mode(false);
    });
    listen::<MouseEvent>(ml.as_ref(), "mousedown", false, |ev| {
        if ev.button() != 0 { return }
        if !STATE.with(|s| s.borrow().mode) { return }
        ev.prevent_default();
        ev.stop_propagation();
        let (x, y) = stage_xy(&ev);
        STATE.with(|s| s.borrow_mut().draft_xy = Some((x, y)));
        let (sw, sh, scale) = st(|s| (s.w, s.h, s.scale.max(0.01)));
        let k = (1.0 / scale).clamp(0.5, 8.0);
        let (left, top) = clamp_composer_pos(x, y, sw, sh, k);
        if let Some(comp) = composer() {
            let cs = comp.style();
            let _ = cs.set_property("left", &format!("{left:.0}px"));
            let _ = cs.set_property("top", &format!("{top:.0}px"));
            let _ = cs.set_property("display", "flex");
        }
        if let Some(co) = pin_coords() {
            co.set_text_content(Some(&format!("({x:.0}, {y:.0})")));
        }
        if let Some(ta) = pin_text() {
            ta.set_value("");
            let _ = ta.focus();
        }
    });
    if let Some(comp) = composer() {
        listen::<MouseEvent>(comp.as_ref(), "mousedown", false, |ev| ev.stop_propagation());
    }
    if let Some(cancel_btn) = by_id("pinCancelBtn") {
        listen::<MouseEvent>(cancel_btn.as_ref(), "click", false, |ev| {
            ev.stop_propagation();
            cancel_mode(false);
        });
    }
    if let Some(save_btn) = by_id("pinSaveBtn") {
        listen::<MouseEvent>(save_btn.as_ref(), "click", false, |ev| {
            ev.stop_propagation();
            submit_draft();
        });
    }
    if let Some(ta) = pin_text() {
        listen::<KeyboardEvent>(ta.as_ref(), "keydown", false, |ev| {
            if ev.key() == "Enter" && !ev.shift_key() {
                ev.prevent_default();
                submit_draft();
            }
        });
    }
    let d = doc();
    listen::<KeyboardEvent>(d.unchecked_ref(), "keydown", true, |ev| {
        if ev.key() == "Escape" && STATE.with(|s| s.borrow().mode) {
            ev.prevent_default();
            ev.stop_propagation();
            cancel_mode(false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_card_pos_flips_near_right_and_bottom_edges() {
        let (lx, ly) = pin_card_pos(420.0, 260.0, 1920.0, 1080.0, 1.0);
        assert!(lx > 420.0, "Ghim trái phải mở thẻ sang phải");
        assert!(ly >= 260.0 - 1.0);

        // Sát mép phải & dưới ở k = 1.0
        let (rx, ry) = pin_card_pos(1680.0, 960.0, 1920.0, 1080.0, 1.0);
        assert!(rx < 1680.0, "Ghim sát mép phải phải lật sang trái");
        assert!(ry < 960.0, "Ghim sát mép dưới phải lật lên trên");

        // Ở tỉ lệ thực tế k = 2.5 (1/stageScale), (1680, 860) cũng phải lật cả trái & lên
        let (rx2, ry2) = pin_card_pos(1680.0, 860.0, 1920.0, 1080.0, 2.5);
        assert!(rx2 < 1680.0, "Ở k=2.5 ghim (1680, 860) phải lật sang trái");
        assert!(ry2 < 860.0, "Ở k=2.5 ghim (1680, 860) phải lật lên trên");
    }

    #[test]
    fn composer_clamps_inside_stage_at_inverse_scale() {
        let k = 2.0;
        let (lx, ly) = clamp_composer_pos(1900.0, 1070.0, 1920.0, 1080.0, k);
        assert!(lx + 280.0 * k <= 1920.0);
        assert!(ly + 175.0 * k <= 1080.0);
    }
}
