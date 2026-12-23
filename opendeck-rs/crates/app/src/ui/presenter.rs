//! Màn người trình bày (presenter.html / presenter.css).

use super::deckview::thumb_face;
use super::icons as ic;
use super::style::*;
use crate::app::{App, Msg, PPop};
use crate::layout::{self, P_LABEL, P_PAD, P_STRIP, P_TOOLS, P_TOP};
use crate::monitors;
use iced::widget::{button, column, container, mouse_area, row, scrollable, stack, text, text_input, tooltip, Column, Row, Space};
use iced::{Alignment, Color, Element, Length, Padding};
use present::{Cmd, Draw, Screen, TimerTone};
use std::time::Instant;

/// Tooltip đặt phía dưới để không bị webview slide (Slot::Cur) hay mép trên cửa sổ che khuất.
fn tip<'a>(e: impl Into<Element<'a, Msg>>, t: &'a str, pad: f32, gap: f32, vpad: u16) -> Element<'a, Msg> {
    tooltip(e, container(text(t).size(12).color(P_TXT)).padding([vpad, 8]).style(panel(P_POP, 6.0, Some(P_LINE2))), tooltip::Position::Bottom)
        .padding(pad)
        .gap(gap)
        .into()
}

fn ib<'a>(src: &'static str, t: &'a str, m: Msg) -> Element<'a, Msg> {
    // Thanh trên (52px) cách Slot::Cur 18px → chừa khoảng gọn để tooltip không chạm webview bên dưới
    tip(button(icon(src, 18.0, P_MUT)).padding([6, 7]).style(p_ib).on_press(m), t, 0.0, 2.0, 3)
}

fn tool<'a>(src: &'static str, t: &'a str, on: bool, m: Msg) -> Element<'a, Msg> {
    tip(button(container(icon(src, 18.0, if on { Color::WHITE } else { rgb(0xcfcfcf) })).center(Length::Fill)).width(38).height(34).padding(0).style(p_tool(on)).on_press(m), t, 4.0, 4.0, 4)
}

fn tb<'a>(src: &'static str, label: &'a str, on: bool, m: Msg) -> Element<'a, Msg> {
    button(row![icon(src, 15.0, P_TXT), text(label).size(13).wrapping(iced::widget::text::Wrapping::None)].spacing(6).align_y(Alignment::Center)).padding([6, 9])
        .style(move |t, s| { let mut st = p_tb(t, s); if on { st.border.color = BLUE } st }).on_press(m).into()
}

fn now_hm() -> String {
    let s = crate::library::when(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0));
    s.split(' ').next().unwrap_or("").to_string()
}

fn bar(a: &App) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let (clock, tone) = present::timer_display(s.timer.elapsed_at(Instant::now()), s.target_s);
    let tc = match tone { TimerTone::Normal => P_TXT, TimerTone::Warn => rgb(0xf5a623), TimerTone::Over => rgb(0xff453a) };
    let title = a.deck.as_ref().map(|d| d.title.clone()).unwrap_or_default();
    let left = row![
        container(text(clock).size(24).font(SEMI).color(tc)).width(118),
        ib(if s.timer.running() { ic::TPAUSE } else { ic::BPLAY }, if s.timer.running() { "Tạm dừng đồng hồ" } else { "Chạy tiếp đồng hồ" }, Msg::Show(Cmd::TimerToggle)),
        ib(ic::TRESET, "Đặt lại đồng hồ", Msg::Show(Cmd::TimerReset)),
        ib(ic::BTIMERCFG, "Đếm ngược", Msg::PPop(Some(PPop::Timer))),
    ].spacing(4).align_y(Alignment::Center);
    let right = row![
        text(now_hm()).size(14).color(P_MUT),
        Space::new().width(2),
        tb(ic::BENGAGE, "Tương tác", a.ppop == Some(PPop::Engage), Msg::PPop(Some(PPop::Engage))),
        tb(ic::BTEXT, "Ngôn ngữ", a.ppop == Some(PPop::I18n), Msg::PPop(Some(PPop::I18n))),
        tb(ic::BREMOTE, "QR", a.ppop == Some(PPop::Remote), Msg::PPop(Some(PPop::Remote))),
        button(row![icon(ic::BDISPLAY, 15.0, P_TXT), text("Màn hình").size(13).wrapping(iced::widget::text::Wrapping::None), text("⌄").size(12).color(P_MUT)].spacing(5).align_y(Alignment::Center)).padding([6, 9])
            .style(p_tb).on_press(Msg::PPop(Some(PPop::Display))),
        button(text("Kết thúc").size(13).font(SEMI).wrapping(iced::widget::text::Wrapping::None)).padding([7, 12]).style(p_end).on_press(Msg::Show(Cmd::End)),
    ].spacing(6).align_y(Alignment::Center);
    column![
        super::shell::drag_bar(container(row![
            left,
            container(text(title).size(13.5).color(P_MUT).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true).center_x(Length::Fill).padding([0, 8]),
            right,
            Space::new().width(6),
            super::shell::win_controls(true),
        ].align_y(Alignment::Center)).padding(iced::Padding { top: 0.0, right: 0.0, bottom: 0.0, left: 14.0 }).height(P_TOP - 1.0).width(Length::Fill).align_y(Alignment::Center).style(fill(P_BAR))),
        container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE)),
    ].into()
}

/// Ba chấm màu bút (chỉ hiện khi đang dùng bút vẽ).
fn dots(s: &present::Show) -> Element<'_, Msg> {
    if s.draw != Some(Draw::Pen) { return Space::new().into() }
    let mut r = Row::new().spacing(6).padding([0, 4]).align_y(Alignment::Center);
    for (hex, c, name) in [("#ff3b30", rgb(0xff3b30), "Đỏ"), ("#ffcc00", rgb(0xffcc00), "Vàng"), ("#34c759", rgb(0x34c759), "Xanh lá")] {
        let on = s.draw_color == hex;
        r = r.push(tip(button(Space::new().width(16).height(16)).padding(0).on_press(Msg::DrawColor(hex.into()))
            .style(move |_, _| button::Style { background: Some(c.into()), border: iced::Border { color: if on { Color::WHITE } else { Color::TRANSPARENT }, width: 2.0, radius: 9.0.into() }, ..Default::default() }), name, 4.0, 4.0, 4));
    }
    r.into()
}

fn tools(a: &App) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let sep = || container(Space::new()).width(1).height(20).style(fill(P_LINE2));
    let group = container(row![
        tool(ic::BGRID, "Xem tất cả slide (G)", s.grid, Msg::Show(Cmd::Grid)),
        tool(ic::BBLACK, "Màn đen (B)", s.screen == Some(Screen::Black), Msg::Show(Cmd::Black)),
        tool(ic::BWHITE, "Màn trắng (W)", s.screen == Some(Screen::White), Msg::Show(Cmd::White)),
        tool(ic::BREPLAY, "Chạy lại hiệu ứng (R)", false, Msg::Show(Cmd::Replay)),
        tool(ic::BSWAP, "Đổi màn hình (Tab)", false, Msg::Show(Cmd::Swap)),
        sep(),
        tool(ic::BINTERACT, "Khóa chuyển trang để tương tác slide (I)", s.interact, Msg::Show(Cmd::Interact)),
        tool(ic::BLASER, "Bút laser (L)", s.draw == Some(Draw::Laser), Msg::Show(Cmd::Laser)),
        tool(ic::BPEN, "Bút vẽ (D)", s.draw == Some(Draw::Pen), Msg::Show(Cmd::Pen)),
        dots(s),
        tool(ic::BCLEARINK, "Xoá nét vẽ (C)", false, Msg::Show(Cmd::ClearInk)),
    ].spacing(4).align_y(Alignment::Center)).padding(5).style(panel(P_PANEL, 10.0, Some(P_LINE)));
    let nav = |src, m| button(container(icon(src, 18.0, P_TXT)).center(Length::Fill)).width(40).height(40).padding(0).style(p_nav).on_press(m);
    let step = if s.step_total > 0 { format!("  ·  bước {}/{}", s.step, s.step_total) } else { String::new() };
    let counter = row![
        text("Slide ").size(16).color(P_MUT),
        text(format!("{}", s.index + 1)).size(20).font(BOLD).color(P_TXT),
        text(format!(" / {}{step}", s.total)).size(16).color(P_MUT),
    ].align_y(Alignment::Center);
    row![
        group,
        Space::new().width(Length::Fill),
        nav(ic::BPREV, Msg::Show(Cmd::Prev)),
        container(counter).padding([0, 18]),
        nav(ic::BNEXT, Msg::Show(Cmd::Next)),
        Space::new().width(Length::FillPortion(1)),
    ].align_y(Alignment::Center).height(P_TOOLS).into()
}

fn right(a: &App, rw: f32, nh: f32) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let d = a.deck.as_ref().unwrap();
    let label = |t: &'static str| text(t).size(11).font(BOLD).color(P_MUT);
    let next_title = match s.next_index() {
        Some(n) => format!("{}. {}", n + 1, d.slides[n].title),
        None => "Hết bài trình bày".into(),
    };
    let next_box: Element<Msg> = if s.next_index().is_some() {
        container(Space::new()).width(rw).height(nh).style(fill(rgb(0x111111))).into()
    } else {
        container(text("Đây là slide cuối").size(14).color(P_MUT)).center_x(rw).center_y(nh).style(panel(P_PANEL, 6.0, Some(P_LINE))).into()
    };
    let notes = d.slides.get(s.index).map(|x| x.notes.trim().to_string()).unwrap_or_default();
    let notes_el: Element<Msg> = if notes.is_empty() {
        text("Slide này chưa có ghi chú.").size(a.notes_size).font(ITALIC).color(rgb(0x6a6a6a)).into()
    } else {
        text(notes).size(a.notes_size).color(P_TXT).line_height(1.45).into()
    };
    let az = |t: &'static str, dlt: f32| button(text(t).size(13).font(SEMI)).padding([3, 8]).style(p_ib).on_press(Msg::NotesSize(dlt));
    column![
        container(label("TIẾP THEO")).height(P_LABEL).align_y(Alignment::Start),
        next_box,
        container(text(next_title).size(14).color(P_MUT)).padding([10, 2]),
        container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE)),
        row![label("GHI CHÚ"), Space::new().width(Length::Fill), az("A−", -2.0), az("A+", 2.0)].align_y(Alignment::Center).padding([10, 0]),
        scrollable(notes_el).height(Length::Fill),
    ].width(rw).into()
}

pub const STRIP_ID: &str = "p-strip";
pub const GRID_ID: &str = "p-grid";

/// Bề ngang một ô lưới và chiều cao một hàng (ảnh + chú thích + khe).
pub fn grid_cell(a: &App) -> (f32, f32) {
    let cols = 5.0;
    let w = ((a.size.width - 2.0 * 36.0 - (cols - 1.0) * 16.0) / cols).max(120.0);
    (w, (w - 4.0) / a.ratio() + 4.0 + 6.0 + 18.0 + 16.0)
}

fn strip(a: &App) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let h = layout::STRIP_THUMB_H - 4.0;
    let w = h * a.ratio();
    let mut r = Row::new().spacing(12).padding(iced::Padding { top: 12.0, right: 18.0, bottom: 12.0, left: 18.0 });
    for i in 0..s.total {
        // .th: nhãn số nền đen; slide khác mờ (opacity .72), rê chuột thì rõ; slide đang chiếu viền xanh
        let cur = i == s.index;
        let badge = container(text(format!("{}", i + 1)).size(11).font(BOLD).color(P_TXT)).padding([1, 6]).style(panel(rgba(0x000000, 0.72), 4.0, None));
        let mut face = stack![thumb_face(a, i, w, true), container(badge).width(w).height(h).align_y(Alignment::End).padding(5)];
        if !cur && a.hover_strip != Some(i) { face = face.push(container(Space::new()).width(w).height(h).style(fill(rgba(0x1b1b1b, 0.28)))); }
        let b = button(face).padding(0).style(p_thumb(cur)).on_press(Msg::Show(Cmd::Goto(i)));
        r = r.push(mouse_area(b).on_enter(Msg::HoverStrip(Some(i))).on_exit(Msg::HoverStrip(None)));
    }
    column![
        container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE)),
        container(scrollable(r).id(STRIP_ID).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(6).scroller_width(6)))).height(P_STRIP - 1.0).width(Length::Fill).style(fill(P_BAR)),
    ].into()
}

fn grid(a: &App) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let cols = 5usize;
    let w = ((a.size.width - 2.0 * 36.0 - (cols as f32 - 1.0) * 16.0) / cols as f32).max(120.0);
    let mut g = Column::new().spacing(16);
    for start in (0..s.total).step_by(cols) {
        let mut r = Row::new().spacing(16);
        for i in start..(start + cols).min(s.total) {
            let title = a.deck.as_ref().map(|d| d.slides[i].title.clone()).unwrap_or_default();
            r = r.push(column![
                button(thumb_face(a, i, w - 4.0, true)).padding(0).style(p_thumb(i == s.index)).on_press(Msg::Show(Cmd::Goto(i))),
                // .cap: số đậm sáng, tên mờ
                iced::widget::rich_text([
                    iced::widget::span(format!("{}  ", i + 1)).font(BOLD).color(P_TXT),
                    iced::widget::span(title).color(P_MUT),
                ]).size(12).on_link_click(|_: ()| Msg::Ignore),
            ].spacing(6).width(w));
        }
        g = g.push(r);
    }
    container(column![
        row![text("Tất cả slide").size(20).font(SEMI).color(P_TXT), Space::new().width(Length::Fill),
            button(text("Đóng (Esc)").size(14)).padding([7, 14]).style(p_tb).on_press(Msg::Show(Cmd::Grid))].align_y(Alignment::Center),
        scrollable(g).id(GRID_ID).height(Length::Fill),
    ].spacing(20)).padding(36).width(Length::Fill).height(Length::Fill).style(fill(rgba(0x141414, 0.97))).into()
}

fn pop_box<'a>(x_right: f32, body: Column<'a, Msg>, w: f32) -> Element<'a, Msg> {
    let b = container(body.spacing(2).width(w)).padding(8).style(pop(P_POP, P_LINE2));
    let layer = column![Space::new().height(P_TOP + 4.0), row![Space::new().width(Length::Fill), b, Space::new().width(x_right)]];
    stack![mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(Msg::PPop(None)), layer].into()
}

/// Popup cao (có cuộn), tối đa 82% chiều cao cửa sổ.
fn pop_scroll<'a>(a: &App, x_right: f32, body: Column<'a, Msg>, w: f32) -> Element<'a, Msg> {
    let b = container(scrollable(container(body.width(w)).padding(iced::Padding { right: 8.0, ..Default::default() })).height(Length::Shrink))
        .max_height(a.size.height * 0.82).padding(12).style(pop(P_POP, P_LINE2));
    let layer = column![Space::new().height(P_TOP + 4.0), row![Space::new().width(Length::Fill), b, Space::new().width(x_right)]];
    stack![mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(Msg::PPop(None)), layer].into()
}

fn pop_head<'a>(t: &'a str) -> Element<'a, Msg> { container(text(t).size(11).font(BOLD).color(P_MUT)).padding([6, 10]).into() }

fn popup(a: &App) -> Option<Element<'_, Msg>> {
    let p = a.ppop?;
    let s = &a.showing.as_ref()?.show;
    let item = |label: String, on: bool, m: Msg| -> Element<Msg> {
        button(row![text(label).size(14), Space::new().width(Length::Fill), text(if on { "✓" } else { "" }).size(14).color(P_ACC2)]).width(Length::Fill).padding([7, 10]).style(p_item).on_press(m).into()
    };
    Some(match p {
        PPop::Timer => {
            let mut c = column![pop_head("ĐẾM NGƯỢC")];
            c = c.push(item("Không đếm ngược".into(), s.target_s == 0, Msg::Show(Cmd::TimerTarget(0))));
            for m in [5u64, 10, 15, 20, 30, 45] { c = c.push(item(format!("{m} phút"), s.target_s == m * 60, Msg::Show(Cmd::TimerTarget(m * 60)))); }
            c = c.push(row![
                text_input("Phút khác…", &a.timer_custom).on_input(Msg::TimerCustom).on_submit(Msg::TimerCustomSet).size(14).padding([6, 8]).style(p_input),
                button(text("Đặt").size(13)).padding([6, 12]).style(p_pri).on_press(Msg::TimerCustomSet),
            ].spacing(6).padding([6, 6]));
            // nút đồng hồ nằm bên trái: neo popup từ trái
            let b = container(c.spacing(2).width(240)).padding(8).style(pop(P_POP, P_LINE2));
            let layer = column![Space::new().height(P_TOP + 4.0), row![Space::new().width(170), b]];
            stack![mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(Msg::PPop(None)), layer].into()
        }
        PPop::Display => {
            let ms = monitors::list();
            let chosen = a.prefs.audience_display();
            let mut c = column![pop_head("MÀN CHIẾU CHO KHÁN GIẢ")];
            c = c.push(item("Tự động (màn ngoài)".into(), chosen.is_none(), Msg::SetDisplay(None)));
            for (i, m) in ms.iter().enumerate() {
                let name = format!("Màn {} · {}×{}{}", i + 1, m.w, m.h, if m.primary { " (chính)" } else { "" });
                c = c.push(item(name, chosen.as_deref() == Some(m.id().as_str()), Msg::SetDisplay(Some(m.id()))));
            }
            if ms.len() < 2 { c = c.push(container(text("Chỉ có một màn hình. Tab để ẩn/hiện màn chiếu.").size(12).color(P_MUT)).padding([6, 10])); }
            c = c.push(container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE2)));
            c = c.push(item("Đổi chỗ hai màn (Tab)".into(), false, Msg::Show(Cmd::Swap)));
            pop_box(186.0, c, 280.0)
        }
        PPop::Engage => pop_scroll(a, 420.0, super::engage::engage_pop(a), 386.0),
        PPop::I18n => {
            let mut c = column![pop_head("NGÔN NGỮ MÀN CHIẾU CHÍNH")];
            c = c.push(item("Gốc (mặc định)".into(), a.i18n.active_lang.is_none(), Msg::I18n(crate::i18nctl::I18nMsg::SelectLang(None))));
            for l in &a.i18n.langs {
                let code = l.lang.clone();
                c = c.push(item(format!("{} ({})", l.label, l.lang.to_ascii_uppercase()), a.i18n.active_lang.as_deref() == Some(l.lang.as_str()), Msg::I18n(crate::i18nctl::I18nMsg::SelectLang(Some(code)))));
            }
            c = c.push(container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE2)));
            c = c.push(pop_head("ĐA NGÔN NGỮ KHÁN GIẢ (QR)"));
            c = c.push(item(
                if a.i18n.audience_open { "Đang cho khán giả tự chọn ngôn ngữ" } else { "Đang tắt chọn ngôn ngữ cho khán giả" }.into(),
                a.i18n.audience_open,
                Msg::I18n(crate::i18nctl::I18nMsg::ToggleAudienceOpen),
            ));
            if a.i18n.langs.is_empty() {
                c = c.push(container(text("Chưa có gói dịch i18n/. Thoát trình chiếu → bấm «Ngôn ngữ» để tạo hoặc dịch bằng AI.").size(12).color(P_MUT)).padding([6, 10]));
            } else {
                for l in &a.i18n.langs {
                    let on = a.i18n.audience_allowed.contains(&l.lang);
                    let code = l.lang.clone();
                    c = c.push(item(
                        format!("Mở cho khán giả: {} ({})", l.label, l.lang.to_ascii_uppercase()),
                        on,
                        Msg::I18n(crate::i18nctl::I18nMsg::ToggleAudienceLang(code)),
                    ));
                }
            }
            c = c.push(container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE2)));
            c = c.push(row![Space::new().width(Length::Fill), button(text("Xong").size(13).font(SEMI)).padding([6, 14]).style(p_tb).on_press(Msg::PPop(None))].padding([6, 4]));
            pop_scroll(a, 240.0, c, 320.0)
        }
        PPop::Remote => pop_scroll(a, 290.0, super::engage::remote_pop(a), 346.0),
    })
}

pub fn view(a: &App) -> Element<'_, Msg> {
    let s = &a.showing.as_ref().unwrap().show;
    let (w, h) = (a.size.width, a.size.height);
    let (cur, next) = layout::presenter(w, h);
    let left = column![
        // chỗ cho webview slide hiện tại
        container(Space::new()).width(cur.w).height(cur.h),
        tools(a),
    ].spacing(0);
    let main = row![left, Space::new().width(P_PAD), right(a, next.w, next.h)]
        .padding(Padding { top: P_PAD, right: P_PAD, bottom: 12.0, left: P_PAD }).height(Length::Fill);
    let base = column![bar(a), main, strip(a)];
    let mut st = stack![container(base).width(Length::Fill).height(Length::Fill).style(fill(P_BG))];
    if s.grid { st = st.push(grid(a)); }
    if let Some(p) = popup(a) { st = st.push(p); }
    st.into()
}

/// Cửa sổ chiếu: nền đen, slide do webview phủ lên.
pub fn audience(_a: &App) -> Element<'_, Msg> {
    container(Space::new()).width(Length::Fill).height(Length::Fill).style(fill(Color::BLACK)).into()
}
