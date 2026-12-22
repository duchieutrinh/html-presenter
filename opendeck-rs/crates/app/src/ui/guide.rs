//! Hướng dẫn cho người mới (guide.js + guide.css): lớp phủ tối, ô sáng quanh chỗ đang nói tới, thẻ giải thích.

use super::style::*;
use crate::app::{App, Msg};
use crate::layout::{HEADER, R};
use iced::widget::{button, column, container, mouse_area, row, rich_text, span, text, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};

pub struct Step { pub at: Option<&'static str>, pub t: &'static str, pub d: &'static str }

/// Lời giải thích; **…** là chữ đậm.
pub const STEPS: [Step; 10] = [
    Step { at: None, t: "Chào mừng tới OpenDeck", d: "Tạo bài trình bày bằng AI, sửa theo ý bạn, rồi trình chiếu hoặc xuất ra file. Mình chỉ nhanh từng chỗ trên màn hình, chừng nửa phút." },
    Step { at: Some("aiText"), t: "Gõ bạn muốn trình bày gì", d: "Càng rõ càng tốt: chủ đề, số slide, ai nghe, tông màu, giọng văn. Ví dụ: “10 slide giới thiệu sản phẩm cho ban giám đốc, tông xanh đậm”." },
    Step { at: Some("aiClip"), t: "Đính kèm tài liệu nếu có", d: "PDF, Word, PowerPoint, Excel, ảnh… AI đọc và lấy nội dung từ đó để làm slide." },
    Step { at: Some("aiModel"), t: "Chọn AI sẽ làm", d: "Claude, ChatGPT hoặc Gemini, cái nào bạn đã kết nối. Đổi lúc nào cũng được." },
    Step { at: Some("aiGo"), t: "Bấm Tạo slide", d: "App mở trình sửa và AI bắt đầu làm. Xong thì bạn sửa bằng tay (kéo thả, đổi chữ, đổi ảnh) hoặc nói với trợ lý ở cột bên phải, ví dụ “đổi slide 3 thành biểu đồ”." },
    Step { at: Some("drop"), t: "Đã có sẵn bộ slide?", d: "Kéo thả thư mục hoặc file .zip vào đây để mở, không cần AI." },
    Step { at: Some("rail"), t: "Slides và Videos của bạn", d: "Mọi bộ slide và video đã làm đều nằm ở đây. Bấm vào để mở lại." },
    Step { at: None, t: "Trình chiếu, xuất file, làm video", d: "Mở một bộ slide thì thanh trên cùng có thêm: **Trình chiếu** (F5), **Chỉnh sửa**, **Tạo video** có giọng đọc, và **Xuất** ra PDF, PowerPoint hoặc một file HTML." },
    Step { at: Some("help"), t: "Xem lại hướng dẫn", d: "Lúc nào cần, bấm nút **?** ở góc dưới bên trái (hoặc **Tệp → Hướng dẫn sử dụng** khi đang mở bộ slide) để xem lại tour này." },
    Step { at: None, t: "Cuối cùng: kết nối AI", d: "Trợ lý cần ít nhất một trong ba: **Claude**, **ChatGPT** hoặc **Gemini**. Bước sau bạn chọn cái mình đang có và đăng nhập. App sẽ hỏi thử một câu để chắc là dùng được." },
];

/// Vị trí các chỗ trên trang chủ (khớp bố cục của start.rs).
fn target(a: &App, at: &str) -> Option<R> {
    let (w, h) = (a.size.width, a.size.height);
    let avail = w - a.rail_w;
    let cw = (avail - 48.0).min(820.0);
    let rail_off = if a.rail_right { 0.0 } else { a.rail_w };
    let left = rail_off + (avail - cw) / 2.0;
    let top = HEADER + 56.0 + 38.0 + 24.0 + if a.error.is_some() { 60.0 } else { 0.0 };
    let bar_y = top + 8.0 + 92.0 + 6.0;
    let rail_x = if a.rail_right { w - a.rail_w } else { 0.0 };
    Some(match at {
        "aiText" => R { x: left + 8.0, y: top + 8.0, w: cw - 16.0, h: 92.0 },
        "aiClip" => R { x: left + 8.0, y: bar_y, w: 104.0, h: 36.0 },
        "aiModel" => R { x: left + 118.0, y: bar_y + 2.0, w: 160.0, h: 32.0 },
        "aiGo" => R { x: left + cw - 8.0 - 108.0, y: bar_y, w: 108.0, h: 36.0 },
        "drop" => R { x: left + (cw - 520.0).max(0.0) / 2.0, y: top + 152.0 + 22.0, w: cw.min(520.0), h: 40.0 },
        "rail" => R { x: rail_x, y: HEADER, w: a.rail_w, h: 200.0 },
        "help" => R { x: rail_x + 8.0, y: h - 48.0, w: 40.0, h: 40.0 },
        _ => return None,
    })
}

fn rich(d: &str) -> Element<'_, Msg> {
    let p = pal();
    let mut spans: Vec<iced::widget::text::Span<'_, ()>> = vec![];
    for (i, part) in d.split("**").enumerate() {
        let bold = i % 2 == 1;
        spans.push(span(part).font(if bold { SEMI } else { UI }).color(if bold { p.ink } else { p.muted }));
    }
    rich_text(spans).size(14.5).line_height(1.5).into()
}

fn gb<'a>(t: &'a str, pri: bool, m: Msg) -> Element<'a, Msg> {
    button(text(t).size(14).font(SEMI)).padding([9, 16]).on_press(m).style(move |_, s| {
        let p = pal();
        let hov = matches!(s, button::Status::Hovered);
        let (bg, fg, line) = if pri {
            (if hov { p.acc2 } else { p.acc }, Color::WHITE, p.acc)
        } else {
            (if hov { p.hov } else { p.surface }, p.ink, p.line2)
        };
        button::Style { background: Some(bg.into()), text_color: fg, border: Border { color: line, width: 1.0, radius: 10.0.into() }, ..Default::default() }
    }).into()
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    use crate::app::Guide as G;
    let p = pal();
    let i = a.guide?;
    let s = &STEPS[i];
    let last = i == STEPS.len() - 1;
    let r = s.at.and_then(|at| target(a, at));
    let mid = r.is_none();
    let dots = Row::with_children((0..STEPS.len()).map(|k| {
        container(Space::new()).width(if k == i { 18 } else { 6 }).height(6).style(panel(if k == i { p.acc } else { p.line2 }, 3.0, None)).into()
    })).spacing(5);
    let mut foot = row![].spacing(8).align_y(Alignment::Center);
    foot = foot.push(if last { Element::from(Space::new().width(Length::Fill)) } else {
        button(text("Bỏ qua").size(14).color(p.muted)).padding(0).width(Length::Fill).style(|_, _| button::Style::default()).on_press(Msg::Guide(G::Close)).into()
    });
    if i > 0 { foot = foot.push(gb("Quay lại", false, Msg::Guide(G::Go(-1)))) }
    let next = if last { if a.guide_first { "Kết nối AI" } else { "Xong" } } else if i > 0 { "Tiếp" } else { "Bắt đầu" };
    foot = foot.push(gb(next, true, if last { Msg::Guide(G::Close) } else { Msg::Guide(G::Go(1)) }));
    let cw: f32 = if mid { 460.0 } else { 400.0 };
    let cw = cw.min(a.size.width - 24.0);
    let card = container(column![
        text(format!("Bước {}/{}", i + 1, STEPS.len())).size(12.5).font(SEMI).color(p.muted2),
        Space::new().height(3),
        text(s.t).size(if mid { 22 } else { 19 }).font(BOLD).color(p.ink),
        Space::new().height(6),
        rich(s.d),
        Space::new().height(14),
        dots,
        Space::new().height(14),
        foot,
    ]).width(cw).padding(if mid { [26, 28] } else { [20, 22] }).style(pop(p.surface, p.line));
    // ước lượng chiều cao thẻ để đặt cạnh ô sáng
    let lines = (s.d.chars().count() as f32 * 7.4 / (cw - 44.0)).ceil();
    let ch = 20.0 + 18.0 + 28.0 + 6.0 + lines * 22.0 + 34.0 + 38.0 + 16.0;
    let (w, h) = (a.size.width, a.size.height);
    let shade = Color::from_rgba8(15, 23, 42, 0.55);
    let (x, y) = match r {
        None => ((w - cw) / 2.0, (h - ch) / 2.0),
        Some(r) => {
            let (pad, gap) = (8.0, 14.0);
            let mut x = r.x + r.w / 2.0 - cw / 2.0;
            let below = r.y + r.h + pad + gap;
            let above = r.y - pad - gap - ch;
            let right = r.x + r.w + pad + gap;
            let mut y = (h - ch) / 2.0;
            if below + ch <= h - 12.0 { y = below } else if above >= 12.0 { y = above } else if right + cw <= w - 12.0 { x = right; y = r.y + r.h / 2.0 - ch / 2.0 }
            (x, y)
        }
    };
    let x = x.max(12.0).min(w - cw - 12.0);
    let y = y.max(12.0).min(h - ch - 12.0);
    let band = |c: Color| container(Space::new()).width(Length::Fill).height(Length::Fill).style(fill(c));
    let backdrop: Element<Msg> = match r {
        None => band(shade).into(),
        Some(r) => {
            let pad = 8.0;
            let (hx, hy, hw, hh) = (r.x - pad, r.y - pad, r.w + pad * 2.0, r.h + pad * 2.0);
            column![
                container(Space::new()).width(Length::Fill).height(hy.max(0.0)).style(fill(shade)),
                row![
                    container(Space::new()).width(hx.max(0.0)).height(hh).style(fill(shade)),
                    container(Space::new()).width(hw).height(hh).style(|_| container::Style { border: Border { color: Color::WHITE, width: 2.0, radius: 14.0.into() }, ..Default::default() }),
                    container(Space::new()).width(Length::Fill).height(hh).style(fill(shade)),
                ],
                band(shade),
            ].into()
        }
    };
    let placed = column![Space::new().height(y), row![Space::new().width(x), card]];
    Some(iced::widget::stack![mouse_area(backdrop).on_press(Msg::Ignore), placed].into())
}
