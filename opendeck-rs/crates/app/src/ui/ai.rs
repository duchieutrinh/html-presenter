//! Trợ lý AI (ai.js + ai.css): khung trò chuyện ở thẻ "Trợ lý AI" của màn sửa.

use super::icons as ic;
use super::style::*;
use crate::app::{App, Msg};
use iced::widget::{button, column, container, pick_list, row, scrollable, text, text_editor, tooltip, Column, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};
use serde_json::Value;

const SUG: [&str; 4] = ["Làm bài trình bày 10 slide về: ", "Làm đẹp lại slide này, giữ nguyên nội dung", "Viết ghi chú người nói cho mọi slide", "Rút gọn chữ ở các slide quá nhiều chữ"];
const QUICK: [(&str, &str); 4] = [
    ("Làm đẹp", "Làm đẹp lại slide này, giữ nguyên nội dung."),
    ("Rút gọn", "Rút gọn chữ trên slide này cho dễ đọc khi chiếu, giữ đủ ý."),
    ("Viết ghi chú", "Viết ghi chú người nói cho slide này."),
    ("Thêm slide tiếp", "Thêm một slide mới ngay sau slide này, phát triển tiếp ý của nó."),
];

/// Lựa chọn trong danh sách (hiện nhãn, giữ id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt { pub id: String, pub label: String }
impl std::fmt::Display for Opt { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.label) } }

fn tip<'a>(w: impl Into<Element<'a, Msg>>, t: &'a str) -> Element<'a, Msg> {
    tooltip(w, container(text(t).size(12)).padding([3, 7]).style(tip_box()), tooltip::Position::Top).into()
}

fn ib<'a>(src: &'static str, t: &'a str, m: Option<Msg>) -> Element<'a, Msg> {
    let b = button(icon(src, 16.0, pal().muted)).padding(6).style(flat);
    tip(match m { Some(m) => b.on_press(m), None => b }, t)
}

fn chip_style(_t: &iced::Theme, s: button::Status) -> button::Style {
    let p = pal();
    let hov = matches!(s, button::Status::Hovered);
    button::Style { background: Some(p.surface.into()), text_color: if hov { p.ink } else { p.muted },
        border: Border { color: if hov { p.acc } else { p.line2 }, width: 1.0, radius: 13.0.into() }, ..Default::default() }
}

/// Markdown gọn như md() của ai.js: đoạn, danh sách, tiêu đề in đậm; bỏ dấu ** và `.
fn md<'a>(t: &str, color: Color) -> Element<'a, Msg> {
    let mut c = Column::new().spacing(5);
    for line in t.split('\n') {
        let l = line.trim();
        if l.is_empty() { continue }
        let clean = |s: &str| s.replace("**", "").replace('`', "");
        let bullet = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.strip_prefix("• "));
        let num = l.find(|ch: char| !ch.is_ascii_digit()).filter(|&i| i > 0 && (l[i..].starts_with(". ") || l[i..].starts_with(") "))).map(|i| (&l[..i], &l[i + 2..]));
        let head = l.strip_prefix('#').map(|h| h.trim_start_matches('#').trim());
        c = c.push(if let Some(b) = bullet {
            row![text("•").size(13.5).color(color), text(clean(b)).size(13.5).color(color)].spacing(7).into()
        } else if let Some((n, b)) = num {
            Element::from(row![text(format!("{n}.")).size(13.5).color(color), text(clean(b)).size(13.5).color(color)].spacing(7))
        } else if let Some(h) = head {
            text(clean(h)).size(13.5).font(BOLD).color(color).into()
        } else {
            text(clean(l)).size(13.5).color(color).into()
        });
    }
    c.into()
}

fn files_row<'a>(files: &[Value]) -> Option<Element<'a, Msg>> {
    let p = pal();
    if files.is_empty() { return None }
    let mut r = Row::new().spacing(4);
    for f in files {
        r = r.push(container(text(f["name"].as_str().unwrap_or("").to_string()).size(11.5).color(p.muted)).padding([2, 9]).style(panel(p.surface, 12.0, Some(p.line2))));
    }
    Some(r.wrap().into())
}

fn message<'a>(m: &Value) -> Element<'a, Msg> {
    let pl = pal();
    if m["role"] == "user" {
        let mut c = column![text(m["text"].as_str().unwrap_or("").to_string()).size(13.5).color(pl.ink)].spacing(5);
        if let Some(f) = files_row(m["files"].as_array().map(|v| v.as_slice()).unwrap_or(&[])) { c = c.push(f) }
        return row![Space::new().width(Length::FillPortion(1)),
            container(c).padding([8, 12]).max_width(320).style(|_| {
                let pp = pal();
                container::Style { background: Some(pp.acc_soft.into()), border: Border { radius: iced::border::Radius { top_left: 12.0, top_right: 12.0, bottom_right: 3.0, bottom_left: 12.0 }, ..Default::default() }, ..Default::default() }
            })].into();
    }
    let mut c = Column::new().spacing(6);
    c = c.push(text(m["account"].as_str().filter(|s| !s.is_empty()).unwrap_or("Trợ lý").to_string()).size(11).font(BOLD).color(pl.muted2));
    let parts = m["parts"].as_array().cloned().unwrap_or_default();
    for p in &parts {
        match p["t"].as_str().unwrap_or("") {
            "text" => c = c.push(md(p["text"].as_str().unwrap_or(""), pl.ink)),
            "note" => c = c.push(container(text(p["text"].as_str().unwrap_or("").to_string()).size(12.5).color(pl.muted)).padding([6, 10]).style(panel(pl.surface2, 8.0, Some(pl.line)))),
            "think" => c = c.push(column![text("▸ Suy nghĩ").size(12.5).color(pl.muted2)]),
            "tool" => {
                let (mark, col) = match p["ok"].as_bool() { None => ("●", pl.muted), Some(true) => ("✓", pl.ok), Some(false) => ("!", pl.danger) };
                c = c.push(row![container(text(mark).size(12.5).color(col)).width(12).align_x(Alignment::Center), text(p["label"].as_str().unwrap_or("").to_string()).size(12.5).color(pl.muted)].spacing(8));
            }
            _ => {}
        }
    }
    let last_tool_running = parts.last().is_some_and(|p| p["t"] == "tool" && p["ok"].is_null());
    if m["state"] == "run" && !last_tool_running { c = c.push(text("Đang làm…").size(12.5).color(pl.muted2)) }
    if let Some(e) = m["error"].as_str().filter(|s| !s.is_empty()) {
        let mut er = column![text(e.to_string()).size(12.5).color(pl.danger)].spacing(6);
        if crate::aictl::needs_login(e) { er = er.push(button(text("Kết nối tài khoản AI").size(12.5)).padding([4, 10]).style(small).on_press(Msg::Ac(crate::app::Ac::Open))) }
        c = c.push(container(er).padding([6, 10]).style(panel(pl.danger_bg, 8.0, Some(pl.danger_line))));
    }
    let mut end = Row::new().spacing(10).align_y(Alignment::Center);
    let mut any = false;
    if m["state"] == "stop" { end = end.push(text("Đã dừng").size(11.5).color(pl.muted2)); any = true }
    if m["undone"].as_bool() == Some(true) { end = end.push(text("Đã hoàn tác").size(11.5).color(pl.muted2)); any = true }
    if m["canUndo"].as_bool() == Some(true) {
        end = end.push(button(text("Hoàn tác lượt này").size(11.5)).padding([2, 8]).style(chip_style).on_press(Msg::AiUndo(m["id"].as_str().unwrap_or("").to_string())));
        any = true;
    }
    if any { c = c.push(end) }
    c.into()
}

fn log(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let ai = &a.ai;
    if ai.msgs.is_empty() {
        let mut sug = Column::new().spacing(6);
        for s in SUG {
            sug = sug.push(button(text(s).size(13).color(p.ink)).width(Length::Fill).padding([9, 11]).on_press(Msg::AiQuick(s.to_string()))
                .style(|_, st| {
                    let pp = pal();
                    button::Style { background: Some(pp.surface2.into()), text_color: pp.ink, border: Border { color: if matches!(st, button::Status::Hovered) { pp.acc } else { pp.line }, width: 1.0, radius: 8.0.into() }, ..Default::default() }
                }));
        }
        return container(column![
            text("Bạn muốn làm gì với bộ slide?").size(15).font(BOLD).color(p.ink),
            text("Gõ yêu cầu ở ô bên dưới hoặc đính kèm tài liệu. Trợ lý sửa thẳng vào slide, và bạn hoàn tác được.").size(13).color(p.muted),
            sug,
        ].spacing(6)).padding(12).height(Length::Fill).align_y(Alignment::Center).into();
    }
    let mut c = Column::new().spacing(12).padding(12);
    for m in &ai.msgs { c = c.push(message(m)) }
    scrollable(c).anchor_bottom().height(Length::Fill).into()
}

fn chats(a: &App) -> Option<Element<'_, Msg>> {
    let p = pal();
    let ai = &a.ai;
    if ai.chats.len() < 2 && ai.msgs.is_empty() { return None }
    let opts: Vec<Opt> = ai.chats.iter().map(|(id, t)| Opt { id: id.clone(), label: t.clone() }).collect();
    let cur = opts.iter().find(|o| o.id == ai.chat).cloned();
    let pl = pick_list(opts, cur, |o: Opt| Msg::AiChatOpen(o.id)).text_size(12.5).padding([4, 8]).width(Length::Fill)
        .style(|t, s| {
            let pp = pal();
            let mut st = pick_list::default(t, s);
            st.background = pp.surface2.into();
            st.border = Border { color: pp.line2, width: 1.0, radius: 7.0.into() };
            st.text_color = pp.ink;
            st.handle_color = pp.muted;
            st
        });
    let mut r = row![pl].spacing(4).align_y(Alignment::Center);
    if !ai.msgs.is_empty() {
        let col = if ai.del_sure { p.danger } else { p.muted };
        r = r.push(tip(button(icon(ic::AIDEL, 15.0, col)).padding(5).style(flat).on_press(Msg::AiChatDel), "Xoá cuộc trò chuyện này"));
    }
    Some(container(r).padding([6, 10]).into())
}

fn memory(a: &App) -> Option<Element<'_, Msg>> {
    let p = pal();
    let ai = &a.ai;
    if ai.brief.is_empty() { return None }
    let head = button(row![
        text(if ai.brief_open { "▾ AI đang nhớ" } else { "▸ AI đang nhớ" }).size(12.5).font(SEMI).color(p.muted),
        text(format!("({})", ai.brief.len())).size(11.5).color(p.muted2),
    ].spacing(4)).padding([4, 10]).style(flat).on_press(Msg::AiBriefToggle);
    let mut c = column![head].spacing(2);
    if ai.brief_open {
        for (l, t, v) in &ai.brief {
            c = c.push(row![
                text(format!("{l} ")).size(12).font(BOLD).color(p.ink), text(t.clone()).size(12).color(p.muted).width(Length::Fill),
                button(text("×").size(13).color(p.muted2)).padding([0, 6]).style(flat).on_press(Msg::AiBriefRm(v.clone())),
            ].padding([0, 12]).align_y(Alignment::Center));
        }
    }
    Some(c.into())
}

fn queue(a: &App) -> Option<Element<'_, Msg>> {
    let p = pal();
    if a.ai.queue.is_empty() { return None }
    let mut c = Column::new().spacing(4);
    for q in &a.ai.queue {
        let id = q["id"].as_str().unwrap_or("").to_string();
        let t = q["text"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
            .unwrap_or_else(|| q["files"].as_array().map(|f| f.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default());
        c = c.push(row![
            button(text(t).size(12).color(p.ink)).width(Length::Fill).padding([3, 6]).style(flat).on_press(Msg::AiUnqueue(id.clone(), true)),
            text("Đang chờ").size(11).color(p.muted2),
            button(text("×").size(13).color(p.muted2)).padding([0, 6]).style(flat).on_press(Msg::AiUnqueue(id, false)),
        ].spacing(6).align_y(Alignment::Center));
    }
    Some(container(c).padding([4, 6]).style(panel(p.surface2, 8.0, Some(p.line))).into())
}

fn input_box(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let ai = &a.ai;
    let mut c = Column::new().spacing(5);
    if let Some(q) = queue(a) { c = c.push(q) }
    let mut quick = Row::new().spacing(5).align_y(Alignment::Center);
    let doing = ai.doing();
    if !doing.is_empty() { quick = quick.push(text(doing).size(12).color(p.muted2)) }
    for (l, q) in QUICK {
        let b = button(text(l).size(12)).padding([3, 10]).style(chip_style);
        quick = quick.push(if ai.running { b } else { b.on_press(Msg::AiQuick(q.to_string())) });
    }
    c = c.push(scrollable(quick).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(0).scroller_width(0))));
    let mut chips = Row::new().spacing(4);
    let mut has = false;
    if ai.auto {
        if let Some(s) = a.deck.as_ref().and_then(|d| d.slides.get(a.idx)) {
            chips = chips.push(container(text(format!("Trang {} · {}", a.idx + 1, s.title)).size(11.5).color(p.acc)).padding([2, 9]).style(panel(p.acc_soft, 12.0, Some(p.acc))));
            has = true;
        }
    }
    for (i, f) in ai.files.iter().enumerate() {
        chips = chips.push(button(text(format!("{}  ×", f["name"].as_str().unwrap_or(""))).size(11.5)).padding([2, 9]).style(chip_style).on_press(Msg::AiUnfile(i)));
        has = true;
    }
    if has { c = c.push(chips.wrap()) }
    let ph = if ai.running { "Gõ tiếp, trợ lý làm xong lượt này sẽ đọc…" } else { "Nhờ AI sửa trang này…" };
    c = c.push(text_editor(&ai.input).placeholder(ph).on_action(Msg::AiInput).size(14).height(Length::Shrink).min_height(26).max_height(180).padding([2, 4]).style(editor_plain));
    let opts: Vec<Opt> = ai.accounts.iter().map(|x| {
        let ok = x["status"]["loggedIn"].as_bool().unwrap_or(false) || x["status"]["pending"].as_bool().unwrap_or(false);
        Opt { id: x["id"].as_str().unwrap_or("").into(), label: format!("{}{}", x["label"].as_str().unwrap_or(""), if ok { "" } else { " · chưa kết nối" }) }
    }).collect();
    let cur = opts.iter().find(|o| o.id == ai.account).cloned();
    let dot = container(Space::new()).width(8).height(8).style(panel(if ai.account_ok() { p.ok } else { p.line2 }, 4.0, None));
    let typed = !ai.input.text().trim().is_empty() || !ai.files.is_empty();
    let stop = ai.running && !typed;
    let go = button(icon(if stop { ic::AISTOP } else { ic::AISEND }, 15.0, Color::WHITE)).padding(6)
        .style(|_, s| {
            let pp = pal();
            button::Style { background: Some(if matches!(s, button::Status::Hovered) { pp.acc2 } else { pp.acc }.into()), border: Border { radius: 8.0.into(), ..Default::default() }, ..Default::default() }
        })
        .on_press(Msg::AiSend);
    let bar = row![
        ib(ic::AICLIP, "Đính kèm ảnh, PDF, Word, PowerPoint, Excel", Some(Msg::AiFiles)),
        dot,
        pick_list(opts, cur, |o: Opt| Msg::AiAccount(o.id)).text_size(12).padding([3, 4]).width(Length::Fill).placeholder("Tài khoản AI")
            .style(|t, s| {
                let pp = pal();
                let mut st = pick_list::default(t, s);
                st.border.width = 0.0;
                st.background = Color::TRANSPARENT.into();
                st.text_color = pp.muted;
                st.handle_color = pp.muted;
                st
            }),
        ib(ic::AIGEAR, "Tài khoản AI", Some(Msg::Ac(crate::app::Ac::Open))),
        ib(ic::AIFRESH, "Cuộc trò chuyện mới (cuộc cũ vẫn được giữ)", Some(Msg::AiChatNew)),
        tip(go, if stop { "Dừng (Esc)" } else if ai.running { "Gửi tiếp: chờ trợ lý làm xong lượt này rồi gửi (Enter)" } else { "Gửi (Enter)" }),
    ].spacing(4).align_y(Alignment::Center);
    c = c.push(bar);
    container(container(c).padding(8).style(panel(p.surface2, 10.0, Some(p.line2)))).padding(iced::Padding { top: 0.0, right: 10.0, bottom: 10.0, left: 10.0 }).into()
}

pub fn chat(a: &App) -> Element<'_, Msg> {
    let mut c = Column::new().height(Length::Fill);
    if let Some(ch) = chats(a) { c = c.push(ch) }
    if let Some(m) = memory(a) { c = c.push(m) }
    c = c.push(container(log(a)).height(Length::Fill));
    c = c.push(input_box(a));
    c.into()
}
