//! Màn sửa slide (editor.html): cột trái Slide / Thành phần, khung sửa + bảng thuộc tính
//! (webview `__od/edit.html`), khung lời đọc, thanh trạng thái. Thẻ "Trợ lý AI" dùng giao diện gốc.

use super::deckview::{drag_preview_stage, h_splitter, thumb_face, v_splitter};
use super::icons as ic;
use super::style::*;
use crate::app::{App, DragSplit, LeftTab, Msg, RightTab};
use crate::layout::{self, EDIT_STATUS, EDIT_TABS};
use iced::widget::{button, column, container, mouse_area, row, scrollable, text, text_editor, tooltip, Column, Space};
use iced::{Alignment, Color, Element, Length};

fn tab<'a>(label: &'a str, on: bool, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    button(column![
        container(text(label).size(14).font(SEMI).color(if on { p.ink } else { p.muted2 })).center_x(Length::Fill).padding([7, 0]),
        container(Space::new()).height(2).width(Length::Fill).style(fill(if on { p.acc } else { Color::TRANSPARENT })),
    ]).width(Length::Fill).padding(0).style(|_, _| button::Style::default()).on_press(m).into()
}

fn tabs<'a>(a: Element<'a, Msg>, b: Element<'a, Msg>) -> Element<'a, Msg> {
    let p = pal();
    column![
        container(row![a, b].spacing(4)).padding(iced::Padding { top: 6.0, right: 8.0, bottom: 0.0, left: 8.0 }).height(EDIT_TABS - 1.0),
        container(Space::new()).height(1).width(Length::Fill).style(fill(p.line)),
    ].into()
}

fn small_icon<'a>(src: &'static str, tip: &'a str, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    let b = button(container(icon(src, 13.0, p.muted)).center(24)).padding(0).width(24).height(24).on_press(m)
        .style(|_, s| {
            let p = pal();
            button::Style { background: Some(p.surface.into()), text_color: if matches!(s, button::Status::Hovered) { p.acc } else { p.muted },
                border: iced::border::rounded(5), shadow: iced::Shadow { color: Color::from_rgba8(0, 0, 0, 0.2), offset: iced::Vector::new(0.0, 1.0), blur_radius: 4.0 }, ..Default::default() }
        });
    tooltip(b, container(text(tip).size(12)).padding([3, 7]).style(tip_box()), tooltip::Position::Top).into()
}

fn slide_list(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let d = a.deck.as_ref().unwrap();
    let w = layout::edit_left(a.size.width, a.edit_left_ratio);
    let tw = (w - 16.0 - 8.0 - 18.0 - 6.0 - 12.0).max(60.0);
    let mut list = Column::new().spacing(0).padding(iced::Padding { top: 8.0, right: 12.0, bottom: 8.0, left: 8.0 });
    for i in 0..d.slides.len() {
        let cur = i == a.idx;
        let multi = a.multi_slides.contains(&i);
        let item = row![
            container(text(format!("{}", i + 1)).size(11).font(if cur || multi { BOLD } else { UI }).color(if cur || multi { p.acc } else { p.muted })).width(18).align_x(Alignment::End),
            button(thumb_face(a, i, tw, false)).padding(1).style(thumb(cur || multi)).on_press(Msg::Select(i)),
        ].spacing(6);
        let mut st = iced::widget::stack![container(item).padding([5, 4])];
        if multi {
            st = st.push(
                container(
                    container(text("✓").size(10).font(BOLD).color(Color::WHITE))
                        .center(16)
                        .style(panel(p.acc, 999.0, None))
                )
                .padding(iced::Padding { top: 9.0, left: 32.0, bottom: 0.0, right: 0.0 }),
            );
        }
        if let Some(badges) = super::collab::thumb_badges(a, i) {
            st = st.push(
                container(badges)
                    .height(Length::Fill)
                    .align_y(Alignment::End)
                    .padding(iced::Padding { top: 0.0, left: 32.0, bottom: 9.0, right: 0.0 }),
            );
        }
        if a.hover_strip == Some(i) {
            st = st.push(container(row![
                small_icon(ic::VEDUP, "Nhân bản", Msg::SlideAct("dup", i)),
                small_icon(ic::VEDEL, "Xoá", Msg::SlideAct("del", i)),
            ].spacing(3)).width(Length::Fill).align_x(Alignment::End).padding(iced::Padding { top: 9.0, right: 8.0, bottom: 0.0, left: 0.0 }));
        }
        list = list.push(mouse_area(st).on_enter(Msg::HoverStrip(Some(i))).on_exit(Msg::HoverStrip(None)));
    }
    column![
        scrollable(list).height(Length::Fill),
        container(button(container(row![text("+").size(16), text("Slide mới").size(14).font(SEMI)].spacing(6).align_y(Alignment::Center)).center_x(Length::Fill))
            .width(Length::Fill).height(36).padding(0).on_press(Msg::SlideAct("add", a.idx))
            .style(|_, s| {
                let p = pal();
                button::Style { background: Some(if matches!(s, button::Status::Hovered) { p.hov } else { p.surface }.into()), text_color: p.muted,
                    border: iced::Border { color: p.line2, width: 1.0, radius: 8.0.into() }, ..Default::default() }
            })).padding(8),
    ].into()
}

fn comp_list(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let add = |src: &'static str, label: &'static str, m: Msg| button(container(row![icon(src, 16.0, p.ink), text(label).size(14).font(SEMI)].spacing(7).align_y(Alignment::Center)).center_x(Length::Fill))
        .width(Length::Fill).height(38).padding(0).style(small).on_press(m);
    let mut c = Column::new().spacing(8).padding([12, 10]);
    c = c.push(row![add(ic::BTEXT, "Chữ", Msg::InsertComp("para".into())), add(ic::BIMAGE, "Ảnh", Msg::AddImage)].spacing(8));
    c = c.push(row![
        button(container(text("Kho").size(12).font(SEMI).color(p.acc)).center_x(Length::Fill))
            .width(Length::FillPortion(2))
            .padding([6, 6])
            .style(outline)
            .on_press(Msg::Vault(super::vault::VaultMsg::Open)),
        button(container(text("Gợi ý").size(12).font(SEMI).color(p.blue)).center_x(Length::Fill))
            .width(Length::FillPortion(2))
            .padding([6, 6])
            .style(outline)
            .on_press(Msg::Vault(super::vault::VaultMsg::OpenSuggest(super::vault::SuggestSource::CurrentSlide))),
        button(container(text("Lưu khối").size(12).font(SEMI).color(p.ink)).center_x(Length::Fill))
            .width(Length::FillPortion(3))
            .padding([6, 6])
            .style(small)
            .on_press(Msg::Vault(super::vault::VaultMsg::CaptureSelected)),
    ].spacing(5));
    c = c.push(text("Bấm chọn thành phần rồi rê & bấm đúng chỗ trên slide để đặt · Esc huỷ.").size(11).color(p.muted2).line_height(1.35));
    let mut group = String::new();
    for comp in &a.ed.comps {
        if comp.group != group {
            group = comp.group.clone();
            c = c.push(container(text(group.to_uppercase()).size(11).font(BOLD).color(p.muted2)).padding(iced::Padding { top: 8.0, ..Default::default() }));
        }
        let mut r = row![
            button(text(comp.name.clone()).size(13).color(p.ink))
                .width(Length::Fill)
                .padding([7, 6])
                .style(flat)
                .on_press(Msg::PlaceComp(comp.id.clone(), comp.name.clone())),
            tooltip(
                button(text("+").size(13).font(BOLD).color(p.muted)).padding([4, 7]).style(flat).on_press(Msg::InsertComp(comp.id.clone())),
                container(text("Chèn vào giữa slide").size(11.5)).padding([3, 7]).style(tip_box()),
                tooltip::Position::Top,
            ),
        ].align_y(Alignment::Center);
        if !comp.builtin { r = r.push(button(text("×").size(14).color(p.muted2)).padding([0, 6]).style(flat).on_press(Msg::DeleteComp(comp.id.clone()))); }
        c = c.push(container(r).width(Length::Fill).padding([1, 4]).style(panel(p.surface, 8.0, Some(p.line))));
    }
    scrollable(c).height(Length::Fill).into()
}

fn notes(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let nh = layout::edit_notes_h(a.size.height, a.notes_ratio);
    let head = row![
        text("Lời đọc · ghi chú").size(13).font(SEMI).color(p.ink),
        text("Hiện trên màn người trình bày và dùng làm lời đọc khi tạo video").size(12).color(p.muted),
        Space::new().width(Length::Fill),
        text(a.ed.notes_state.clone()).size(12).color(p.muted2),
    ].spacing(10).align_y(Alignment::Center);
    let ed = text_editor(&a.ed.notes).placeholder("Viết điều bạn sẽ nói ở slide này…").on_action(Msg::NotesEdit).size(14.5).height(Length::Fill).padding([4, 0]).style(editor_plain);
    column![
        h_splitter(a, DragSplit::Notes, p.tray_line),
        container(column![head, ed].spacing(6)).padding(iced::Padding { top: 6.0, right: 14.0, bottom: 10.0, left: 14.0 }).width(Length::Fill).height(Length::Fill).style(fill(p.tray)),
    ].height(nh).width(Length::Fill).into()
}

pub fn view(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let lw = layout::edit_left(a.size.width, a.edit_left_ratio);
    let rw = layout::edit_right(a.size.width, a.edit_right_ratio);
    let props = a.ed.right == RightTab::Props;
    let mut body = row![];
    if a.side {
        let left = column![
            tabs(tab("Slide", a.ed.left == LeftTab::Slides, Msg::EditLeft(LeftTab::Slides)), tab("Thành phần", a.ed.left == LeftTab::Comps, Msg::EditLeft(LeftTab::Comps))),
            if a.ed.left == LeftTab::Slides { slide_list(a) } else { comp_list(a) },
        ];
        body = body.push(row![
            container(left).width((lw - layout::SPLIT_HIT).max(80.0)).height(Length::Fill).style(fill(p.bg)),
            v_splitter(a, DragSplit::EditLeft, p.line),
        ]);
    }
    let right_tabs = || container(tabs(tab("Thuộc tính", props, Msg::EditRight(RightTab::Props)), tab("Trợ lý AI", !props, Msg::EditRight(RightTab::Ai)))).width((rw - layout::SPLIT_HIT).max(180.0)).style(fill(p.bg));
    let tabs_row = row![container(Space::new()).width(Length::Fill).height(EDIT_TABS).style(fill(p.stage)), right_tabs()];
    let center: Element<Msg> = if props {
        column![tabs_row, drag_preview_stage(a), container(notes(a)).style(fill(p.stage))].into()
    } else {
        row![
            column![container(Space::new()).width(Length::Fill).height(EDIT_TABS).style(fill(p.stage)), drag_preview_stage(a), container(notes(a)).style(fill(p.stage))].width(Length::Fill),
            v_splitter(a, DragSplit::EditRight, p.line),
            column![right_tabs(), container(super::ai::chat(a)).width((rw - layout::SPLIT_HIT).max(180.0)).height(Length::Fill).style(fill(p.surface))].width((rw - layout::SPLIT_HIT).max(180.0)),
        ].into()
    };
    let saved = a.ed.saved.as_ref().map(|(t, _)| t.clone()).unwrap_or_default();
    let other_lock = if a.collab.connected { a.collab.is_locked_by_other(a.idx) } else { None };
    let status: Element<'_, Msg> = if let Some(lock) = other_lock {
        let unlock_btn = button(text("Xin mở khoá").size(11.0).font(SEMI).color(Color::WHITE))
            .padding([2, 8])
            .style(|_, s| iced::widget::button::Style {
                background: Some(if matches!(s, iced::widget::button::Status::Hovered) {
                    rgba(0xffffff, 0.28)
                } else {
                    rgba(0xffffff, 0.18)
                }.into()),
                text_color: Color::WHITE,
                border: iced::Border {
                    color: rgba(0xffffff, 0.35),
                    width: 1.0,
                    radius: 5.0.into(),
                },
                ..Default::default()
            })
            .on_press(Msg::Collab(crate::collabctl::CollabMsg::RequestUnlock(a.idx)));
        let mut r = row![
            text(format!("⚠ {} đang giữ khoá Slide {} — tránh sửa trùng", lock.holder_name, a.idx + 1))
                .size(11.5)
                .font(SEMI)
                .color(Color::WHITE),
            unlock_btn,
            Space::new().width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !saved.is_empty() {
            r = r.push(text(saved).size(11.0).color(rgba(0xffffff, 0.9)));
        }
        container(r)
            .padding([0, 12])
            .height(EDIT_STATUS)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .style(fill(rgb(0xd97706)))
            .into()
    } else {
        container(row![
            text(a.ed.sel_label.clone()).size(11.5).color(p.muted2),
            Space::new().width(Length::Fill),
            text(saved).size(11.5).color(p.ok),
        ])
        .padding([0, 12])
        .height(EDIT_STATUS)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .style(fill(p.bg))
        .into()
    };
    column![body.push(container(center).width(Length::Fill).height(Length::Fill)).height(Length::Fill), status].into()
}

/// Bấm ra ngoài để đóng (dùng chung cho lớp phủ).
#[allow(dead_code)]
pub fn backdrop<'a>(m: Msg) -> Element<'a, Msg> { mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(m).into() }
