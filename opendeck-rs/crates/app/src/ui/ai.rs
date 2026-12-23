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

fn tip<'a>(w: impl Into<Element<'a, Msg>>, t: impl Into<String>) -> Element<'a, Msg> {
    tooltip(w, container(text(t.into()).size(12)).padding([3, 7]).style(tip_box()), tooltip::Position::Top).into()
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
        .menu_style(menu_style)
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

fn truncate_chars(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        return t.to_string();
    }
    let mut out: String = t.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn input_box(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let ai = &a.ai;
    let mut c = Column::new().spacing(6);
    if let Some(q) = queue(a) { c = c.push(q) }
    let mut quick = Row::new().spacing(5).align_y(Alignment::Center);
    let doing = ai.doing();
    if !doing.is_empty() { quick = quick.push(text(doing).size(11.5).color(p.muted2)) }
    for (l, q) in QUICK {
        let b = button(text(l).size(11.5)).padding([3, 9]).style(chip_style);
        quick = quick.push(if ai.running { b } else { b.on_press(Msg::AiQuick(q.to_string())) });
    }
    c = c.push(quick.wrap());
    let mut chips = Row::new().spacing(5);
    let mut has = false;
    if ai.auto {
        if !a.multi_slides.is_empty() {
            let nums: Vec<String> = a.multi_slides.iter().map(|i| (i + 1).to_string()).collect();
            let list_txt = truncate_chars(&nums.join(", "), 28);
            chips = chips.push(
                button(text(format!("{} slide: {list_txt}  ×", nums.len())).size(11.5).font(SEMI).color(p.acc))
                    .padding([3, 9])
                    .style(move |_, _| button::Style {
                        background: Some(pal().acc_soft.into()),
                        text_color: pal().acc,
                        border: Border { color: pal().acc, width: 1.0, radius: 8.0.into() },
                        ..Default::default()
                    })
                    .on_press(Msg::ClearMultiSlides),
            );
            has = true;
        } else if let Some(s) = a.deck.as_ref().and_then(|d| d.slides.get(a.idx)) {
            let short_title = truncate_chars(&s.title, 34);
            chips = chips.push(
                container(
                    text(format!("Trang {} · {short_title}", a.idx + 1))
                        .size(11.5)
                        .font(SEMI)
                        .color(p.acc)
                        .wrapping(iced::widget::text::Wrapping::None),
                )
                .padding([3, 9])
                .style(panel(p.acc_soft, 8.0, None)),
            );
            has = true;
        }
    }
    for sid in &ai.picked_skills {
        let lbl = a.skills.list.iter().find(|s| &s.id == sid).map(|s| truncate_chars(&s.name, 26)).unwrap_or_else(|| sid.clone());
        let id_rm = sid.clone();
        chips = chips.push(button(text(format!("Kỹ năng: {lbl}  ×")).size(11.5)).padding([3, 9]).style(chip_style).on_press(Msg::Skill(crate::ui::skills::SkillMsg::UnpickForChat(id_rm))));
        has = true;
    }
    for (i, f) in ai.files.iter().enumerate() {
        chips = chips.push(button(text(format!("{}  ×", f["name"].as_str().unwrap_or(""))).size(11.5)).padding([3, 9]).style(chip_style).on_press(Msg::AiUnfile(i)));
        has = true;
    }
    if has { c = c.push(chips.wrap()) }
    // Gợi ý nhanh kỹ năng khi người dùng gõ `/` trong ô chat (hiển thị đầy đủ, cuộn mượt)
    let cur_txt = ai.input.text();
    if let Some(q) = slash_query(&cur_txt) {
        let ql = q.to_lowercase();
        let src_list = if a.skills.list.is_empty() { a.ai.svc.skills_list() } else { a.skills.list.clone() };
        let hits: Vec<_> = src_list
            .into_iter()
            .filter(|s| s.on && (ql.is_empty() || s.name.to_lowercase().contains(&ql) || s.id.to_lowercase().contains(&ql) || s.desc.to_lowercase().contains(&ql)))
            .collect();
        if !hits.is_empty() {
            let count = hits.len();
            let mut m = Column::new().spacing(2);
            for s in hits {
                let id_pick = s.id.clone();
                let desc = truncate_chars(&s.desc, 58);
                let badge = container(text(if s.inline_ready { "≤4KB" } else { "Lazy" }).size(10.0).font(SEMI).color(p.muted2))
                    .padding([1, 6])
                    .style(panel(p.surface2, 999.0, None));
                let row_content = column![
                    row![
                        text(s.name).size(12.5).font(SEMI).color(p.ink),
                        Space::new().width(Length::Fill),
                        badge,
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    text(desc).size(11.0).color(p.muted2).wrapping(iced::widget::text::Wrapping::None),
                ]
                .spacing(1);
                m = m.push(
                    button(row_content)
                        .width(Length::Fill)
                        .padding([6, 8])
                        .style(|_, st| {
                            let pp = pal();
                            let hov = matches!(st, button::Status::Hovered | button::Status::Pressed);
                            button::Style {
                                background: hov.then(|| pp.hov.into()),
                                text_color: pp.ink,
                                border: Border { radius: 7.0.into(), ..Default::default() },
                                ..Default::default()
                            }
                        })
                        .on_press(Msg::Skill(crate::ui::skills::SkillMsg::PickForChat(id_pick))),
                );
            }
            let head = row![
                text(format!("Kỹ năng khả dụng ({count})")).size(11.0).font(BOLD).color(p.muted),
                Space::new().width(Length::Fill),
                text("Cuộn để xem thêm").size(10.5).color(p.muted2),
            ]
            .padding([2, 6])
            .align_y(Alignment::Center);
            c = c.push(
                container(
                    column![
                        head,
                        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
                        container(scrollable(m.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 2.0, left: 0.0 }))).max_height(210),
                    ]
                    .spacing(4),
                )
                .padding(6)
                .width(Length::Fill)
                .style(|_| {
                    let pp = pal();
                    container::Style {
                        background: Some(pp.surface.into()),
                        border: Border { color: pp.line2, width: 1.0, radius: 10.0.into() },
                        shadow: iced::Shadow {
                            color: rgba(0x000000, if pp.dark { 0.35 } else { 0.10 }),
                            offset: iced::Vector::new(0.0, 4.0),
                            blur_radius: 12.0,
                        },
                        ..Default::default()
                    }
                }),
            );
        } else {
            c = c.push(
                container(text("Không có kỹ năng nào đang bật khớp từ khoá này.").size(11.5).color(p.muted2))
                    .padding([8, 10])
                    .width(Length::Fill)
                    .style(panel(p.surface, 8.0, Some(p.hair))),
            );
        }
    }
    let ph = if ai.running { "Gõ tiếp, trợ lý làm xong lượt này sẽ đọc…" } else { "Nhờ AI sửa trang này… (gõ / để gắn kỹ năng)" };
    c = c.push(text_editor(&ai.input).placeholder(ph).on_action(Msg::AiInput).size(13.5).height(Length::Shrink).min_height(28).max_height(180).padding([4, 4]).style(editor_plain));
    let opts: Vec<Opt> = ai.accounts.iter().map(|x| {
        let ok = x["status"]["loggedIn"].as_bool().unwrap_or(false) || x["status"]["pending"].as_bool().unwrap_or(false);
        Opt { id: x["id"].as_str().unwrap_or("").into(), label: format!("{}{}", x["label"].as_str().unwrap_or(""), if ok { "" } else { " · chưa nối" }) }
    }).collect();
    let cur = opts.iter().find(|o| o.id == ai.account).cloned();
    let dot = container(Space::new()).width(8).height(8).style(panel(if ai.account_ok() { p.ok } else { p.line2 }, 4.0, None));
    let typed = !ai.input.text().trim().is_empty() || !ai.files.is_empty();
    let stop = ai.running && !typed;
    let go = button(icon(if stop { ic::AISTOP } else { ic::AISEND }, 15.0, Color::WHITE)).padding(7)
        .style(|_, s| {
            let pp = pal();
            button::Style { background: Some(if matches!(s, button::Status::Hovered) { pp.acc2 } else { pp.acc }.into()), border: Border { radius: 8.0.into(), ..Default::default() }, ..Default::default() }
        })
        .on_press(Msg::AiSend);
    let skill_lbl = if ai.picked_skills.is_empty() { "Kỹ năng".into() } else { format!("Kỹ năng ({})", ai.picked_skills.len()) };
    let tool_row = row![
        ib(ic::AICLIP, "Đính kèm ảnh, PDF, Word, PowerPoint, Excel", Some(Msg::AiFiles)),
        button(text(skill_lbl).size(11.5).font(SEMI).color(if ai.picked_skills.is_empty() { p.muted } else { p.acc }))
            .padding([3, 9])
            .style(if ai.picked_skills.is_empty() { chip_style } else { rail_on })
            .on_press(Msg::Skill(crate::ui::skills::SkillMsg::Open)),
        button(text("Kho").size(11.5).font(SEMI).color(p.muted))
            .padding([3, 9])
            .style(chip_style)
            .on_press(Msg::Vault(crate::ui::vault::VaultMsg::Open)),
        Space::new().width(Length::Fill),
        ib(ic::AIGEAR, "Cài đặt tài khoản AI", Some(Msg::Ac(crate::app::Ac::Open))),
        ib(ic::AIFRESH, "Cuộc trò chuyện mới (cuộc cũ vẫn được giữ)", Some(Msg::AiChatNew)),
    ].spacing(5).align_y(Alignment::Center);
    let model_row = row![
        container(
            row![
                dot,
                pick_list(opts, cur, |o: Opt| Msg::AiAccount(o.id))
                    .text_size(12)
                    .padding([4, 6])
                    .width(Length::Fill)
                    .placeholder("Chọn tài khoản AI")
                    .menu_style(menu_style)
                    .style(|t, s| {
                        let pp = pal();
                        let mut st = pick_list::default(t, s);
                        st.border.width = 0.0;
                        st.background = Color::TRANSPARENT.into();
                        st.text_color = pp.ink;
                        st.handle_color = pp.muted;
                        st
                    }),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([0, 8])
        .width(Length::Fill)
        .style(panel(p.surface, 8.0, Some(p.line))),
        tip(go, if stop { "Dừng (Esc)" } else if ai.running { "Gửi tiếp: chờ trợ lý làm xong lượt này rồi gửi (Enter)" } else { "Gửi (Enter)" }),
    ].spacing(6).align_y(Alignment::Center);
    let (route_opt, tok_est) = preview_route(a, &cur_txt, false);
    let badge_lbl = match &route_opt {
        Some(r) => format!("{}{}", r.badge(tok_est.total), if tok_est.exceeds_threshold { " ⚠" } else { "" }),
        None => format!("~{} token{}", ai::router::format_count(tok_est.total), if tok_est.exceeds_threshold { " ⚠" } else { "" }),
    };
    let badge_tip = match &route_opt {
        Some(r) => format!("{} · {} (bấm để chỉnh 2 slot / ngưỡng token)", r.reason, if tok_est.exceeds_threshold { "vượt ngưỡng cảnh báo" } else { "ước tính offline" }),
        None => "Ước tính token offline (bấm để cấu hình tài khoản & định tuyến)".to_string(),
    };
    let over = tok_est.exceeds_threshold;
    let route_badge = tip(
        button(text(badge_lbl).size(11.0).font(SEMI).color(if over { p.danger } else { p.muted }))
            .padding([3, 8])
            .style(move |_, st| {
                let pp = pal();
                let hov = matches!(st, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(if over { pp.danger_bg } else if hov { pp.hov } else { pp.surface }.into()),
                    text_color: if over { pp.danger } else { pp.muted },
                    border: Border { color: if over { pp.danger_line } else { pp.line }, width: 1.0, radius: 999.0.into() },
                    ..Default::default()
                }
            })
            .on_press(Msg::Ac(crate::app::Ac::Open)),
        badge_tip,
    );
    let route_row = row![
        route_badge,
        Space::new().width(Length::Fill),
        text(if a.prefs.ai_auto_route() { "Tự định tuyến" } else { "Chọn tay" }).size(10.5).color(p.muted2),
    ]
    .align_y(Alignment::Center);
    c = c.push(container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)));
    c = c.push(tool_row);
    c = c.push(route_row);
    c = c.push(model_row);
    container(container(c).padding(9).style(panel(p.surface2, 11.0, Some(p.line2)))).padding(iced::Padding { top: 0.0, right: 10.0, bottom: 10.0, left: 10.0 }).into()
}

/// Thẻ tính năng đặc biệt nổi bật ngay đầu khung Trợ lý AI: Rà soát chính tả tiết kiệm token.
fn spell_card(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let count = a.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0);
    let badge = container(text("0 token offline").size(10.5).font(SEMI).color(p.acc))
        .padding([2, 7])
        .style(panel(p.surface, 999.0, Some(p.acc)));
    let body = row![
        container(icon(ic::BPREVIEW, 16.0, p.acc)).center(30).style(panel(p.surface, 8.0, Some(p.acc))),
        column![
            row![
                text("Rà soát chính tả").size(13).font(BOLD).color(p.ink),
                Space::new().width(Length::Fill),
                badge,
            ]
            .align_y(Alignment::Center)
            .spacing(4),
            text(format!("Quét {count} slide · Tiêu đề, Nội dung, Ghi chú")).size(11.5).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .spacing(9)
    .align_y(Alignment::Center);
    let card_btn = button(body)
        .width(Length::Fill)
        .padding([9, 10])
        .style(|_, s| {
            let pp = pal();
            let hov = matches!(s, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if hov { pp.surface } else { pp.acc_soft }.into()),
                text_color: pp.ink,
                border: Border { color: pp.acc, width: if hov { 1.4 } else { 1.0 }, radius: 10.0.into() },
                ..Default::default()
            }
        })
        .on_press(Msg::Spell(crate::ui::diff_review::SpellMsg::Open));
    container(card_btn).padding(iced::Padding { top: 10.0, right: 10.0, bottom: 4.0, left: 10.0 }).into()
}

fn slash_query(t: &str) -> Option<&str> {
    let trimmed = t.trim_end_matches(['\r', '\n']);
    if let Some(rest) = trimmed.strip_prefix('/') {
        if !rest.contains(' ') {
            return Some(rest);
        }
    }
    None
}

/// Thanh gợi ý gọn (không làm phiền) khi lượt AI vừa tạo/sửa xuất hiện khối HTML đẹp hoặc SVG mới.
fn vault_ai_banner(a: &App) -> Option<Element<'_, Msg>> {
    let n = a.vault.ai_banner_count();
    if n == 0 || a.vault.ai_banner_dismissed {
        return None;
    }
    let p = pal();
    Some(
        container(
            row![
                text(format!("Phát hiện {n} khối HTML / SVG đẹp từ AI")).size(11.5).font(SEMI).color(p.ink).width(Length::Fill),
                button(text("Chọn lưu Kho").size(11.0).font(SEMI).color(p.acc))
                    .padding([3, 8])
                    .style(outline)
                    .on_press(Msg::Vault(crate::ui::vault::VaultMsg::OpenSuggest(crate::ui::vault::SuggestSource::AiTurn))),
                button(text("×").size(12.5).color(p.muted2))
                    .padding([1, 5])
                    .style(flat)
                    .on_press(Msg::Vault(crate::ui::vault::VaultMsg::DismissAiBanner)),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .width(Length::Fill)
        .style(panel(p.acc_soft, 8.0, Some(p.acc)))
        .into(),
    )
}

/// Tính nhanh quyết định định tuyến & ước tính token offline (không gọi mạng, không đọc toàn bộ file).
pub fn preview_route(a: &App, prompt: &str, fresh: bool) -> (Option<ai::router::RouteDecision>, ai::router::TokenEstimate) {
    let candidates: Vec<ai::router::CandidateAccount> = a
        .ai
        .accounts
        .iter()
        .map(|x| {
            let id = x["id"].as_str().unwrap_or("").to_string();
            let provider = x["provider"].as_str().unwrap_or("").to_string();
            let label = x["label"].as_str().unwrap_or(&id).to_string();
            let model = x["model"].as_str().filter(|m| !m.is_empty()).map(str::to_string);
            let has_custom_base = x["baseUrl"].as_str().is_some_and(|s| !s.trim().is_empty());
            let logged_in = x["status"]["loggedIn"].as_bool().unwrap_or(false);
            let available_models = a.ai.conn.models.get(&id).map(|v| v.iter().map(|(mid, _)| mid.clone()).collect()).unwrap_or_default();
            ai::router::CandidateAccount { id, provider, label, model, has_custom_base, logged_in, available_models }
        })
        .collect();
    let prefs = ai::router::RouterPrefs {
        slot_strong: a.prefs.ai_slot_strong(),
        slot_fast: a.prefs.ai_slot_fast(),
        auto_route: a.prefs.ai_auto_route(),
        low_spec_mode: a.prefs.low_spec_mode(),
        confirm_threshold: a.prefs.ai_confirm_threshold(),
    };
    let page_count = if fresh || !a.ai.auto || a.page != crate::app::Page::Edit {
        0
    } else if !a.multi_slides.is_empty() {
        a.multi_slides.len()
    } else {
        usize::from(a.deck.is_some())
    };
    let mut attached_images = 0usize;
    let mut attached_doc_chars = 0usize;
    for f in &a.ai.files {
        let kind = f["kind"].as_str().unwrap_or("");
        if kind == "image" {
            attached_images += 1;
        } else {
            attached_doc_chars += 4_000;
        }
    }
    let skills_bytes: usize = a
        .ai
        .picked_skills
        .iter()
        .filter_map(|sid| a.skills.list.iter().find(|s| &s.id == sid).map(|s| s.bytes))
        .sum();
    let mut slide_chars = 0usize;
    if !fresh && a.ai.auto && a.page == crate::app::Page::Edit {
        if let Some(d) = &a.deck {
            let indices: Vec<usize> = if !a.multi_slides.is_empty() {
                a.multi_slides.iter().copied().collect()
            } else {
                vec![a.idx]
            };
            for i in indices.into_iter().take(12) {
                if let Some(s) = d.slides.get(i) {
                    if let Some(abs) = deck::resolve(&d.root, &s.file) {
                        let len = std::fs::metadata(abs).map(|m| m.len() as usize).unwrap_or(0);
                        slide_chars = (slide_chars + len).min(60_000);
                    }
                }
            }
        }
    }
    let history_chars: usize = a
        .ai
        .msgs
        .iter()
        .rev()
        .take(8)
        .map(|m| m["text"].as_str().map(str::len).unwrap_or(0) + m["parts"].as_array().map(|ps| ps.iter().map(|p| p["text"].as_str().map(str::len).unwrap_or(0)).sum::<usize>()).unwrap_or(0))
        .sum::<usize>()
        .min(24_000);
    let tier = ai::router::classify_task(prompt, &a.ai.picked_skills, page_count, a.ai.files.len());
    let route = ai::router::resolve_route(tier, &candidates, &prefs, (!a.ai.account.is_empty()).then_some(a.ai.account.as_str()));
    let est = ai::router::estimate_turn_tokens(prompt, skills_bytes, attached_images, attached_doc_chars, slide_chars, history_chars, prefs.confirm_threshold);
    (route, est)
}

/// Modal xác nhận khi lượt gửi vượt ngưỡng `aiConfirmThreshold` (mặc định 8.000 token).
pub fn confirm_layer(a: &App) -> Option<Element<'_, Msg>> {
    let pend = a.ai.pending_send.as_ref()?;
    let p = pal();
    let e = &pend.estimate;
    let stat_row = |k: &'static str, v: String, strong: bool| {
        row![
            text(k).size(13.0).color(if strong { p.ink } else { p.muted }),
            Space::new().width(Length::Fill),
            text(v).size(if strong { 14.0 } else { 13.0 }).font(if strong { BOLD } else { SEMI }).color(if strong { p.danger } else { p.ink }),
        ]
        .align_y(Alignment::Center)
    };
    let card = container(
        column![
            row![
                text("Xác nhận lượt gửi lớn").size(17.5).font(BOLD).color(p.ink).width(Length::Fill),
                button(text("×").size(18).color(p.muted)).padding([2, 8]).style(flat).on_press(Msg::AiCancelSend),
            ]
            .align_y(Alignment::Center),
            container(
                row![
                    text(pend.route_badge.as_str()).size(13.0).font(SEMI).color(p.acc),
                    Space::new().width(Length::Fill),
                    text(pend.route_reason.as_str()).size(12.0).color(p.muted),
                ]
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(panel(p.acc_soft, 8.0, Some(p.acc))),
            text(format!("Ước tính vượt ngưỡng cảnh báo ({} token). Bạn có muốn gửi tiếp không?", ai::router::format_count(e.threshold))).size(13.0).color(p.muted),
            container(
                column![
                    stat_row("Hệ thống & danh mục kỹ năng", format!("~{}", ai::router::format_count(e.system)), false),
                    stat_row("Yêu cầu đang nhập", format!("~{}", ai::router::format_count(e.prompt)), false),
                    stat_row("Slide & lịch sử đính kèm", format!("~{}", ai::router::format_count(e.context)), false),
                    stat_row("Kỹ năng đã chọn", format!("~{}", ai::router::format_count(e.skills)), false),
                    stat_row("Ảnh đính kèm", format!("~{}", ai::router::format_count(e.images)), false),
                    container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
                    stat_row("Tổng ước tính", format!("~{} token", ai::router::format_count(e.total)), true),
                ]
                .spacing(6),
            )
            .padding(12)
            .width(Length::Fill)
            .style(panel(p.surface2, 10.0, Some(p.hair))),
            row![
                Space::new().width(Length::Fill),
                button(text("Huỷ để rút gọn").size(13.0)).padding([8, 14]).style(outline).on_press(Msg::AiCancelSend),
                button(text(format!("Gửi tiếp (~{} token)", ai::router::format_count(e.total))).size(13.0).font(SEMI)).padding([8, 16]).style(ink_pill).on_press(Msg::AiConfirmSend),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .width(440),
    )
    .padding(20)
    .style(pop(p.surface, p.line));

    let bg = iced::widget::mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(fill(Color::from_rgba8(0, 0, 0, 0.38))),
    )
    .on_press(Msg::AiCancelSend);

    Some(iced::widget::stack![bg, container(card).center(Length::Fill)].into())
}

pub fn chat(a: &App) -> Element<'_, Msg> {
    let mut c = Column::new().height(Length::Fill);
    c = c.push(spell_card(a));
    if let Some(ch) = chats(a) { c = c.push(ch) }
    if let Some(m) = memory(a) { c = c.push(m) }
    c = c.push(container(log(a)).height(Length::Fill));
    if let Some(vb) = vault_ai_banner(a) {
        c = c.push(container(vb).padding(iced::Padding { top: 0.0, right: 10.0, bottom: 6.0, left: 10.0 }));
    }
    c = c.push(input_box(a));
    c.into()
}
