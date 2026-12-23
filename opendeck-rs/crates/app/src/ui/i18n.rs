//! Hộp thoại Đa ngôn ngữ slide (`i18n/<lang>.json`) — chuyển ngôn ngữ tạm khi xem trước & trình chiếu
//! mà không bao giờ ghi đè file HTML gốc của bộ slide.

use super::style::*;
use crate::app::{App, Msg};
use crate::i18nctl::I18nMsg;
use edit::i18n::PRESET_LANGS;
use iced::widget::{button, column, container, mouse_area, row, scrollable, stack, text, text_input, Column, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.i18n.open {
        return None;
    }
    let p = pal();
    let st = &a.i18n;

    let head = row![
        column![
            text("Đa ngôn ngữ slide (i18n)").size(17).font(BOLD).color(p.ink),
            text("Lưu riêng tại i18n/<mã>.json · Vá tạm khi xem & trình chiếu, giữ nguyên file gốc").size(12).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::I18n(I18nMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let banner: Option<Element<'_, Msg>> = if !st.error.is_empty() {
        Some(container(text(st.error.clone()).size(12).color(p.danger)).width(Length::Fill).padding([7, 10]).style(panel(p.surface2, 8.0, Some(p.danger))).into())
    } else if !st.status.is_empty() {
        Some(container(text(st.status.clone()).size(12).color(p.ok)).width(Length::Fill).padding([6, 10]).style(panel(p.surface2, 8.0, Some(p.line))).into())
    } else {
        None
    };

    let mut body = Column::new().spacing(12);
    let mut modal_w = 560.0_f32;

    if let Some(editing) = &st.editing {
        modal_w = 780.0;
        let deck_slides = a.deck.as_ref().map(|d| d.slides.as_slice()).unwrap_or(&[]);
        let cur_idx = st.edit_slide.min(deck_slides.len().saturating_sub(1));
        let mut s_tabs = Row::new().spacing(5);
        for (i, sl) in deck_slides.iter().enumerate() {
            let on = i == cur_idx;
            let short = if sl.title.trim().is_empty() { format!("Slide {}", i + 1) } else { format!("{}", i + 1) };
            s_tabs = s_tabs.push(
                button(text(short).size(12).font(if on { SEMI } else { MEDIUM }).color(if on { p.acc } else { p.ink }))
                    .padding([5, 10])
                    .style(move |_, s| {
                        let pp = pal();
                        button::Style {
                            background: Some(if on { pp.acc_soft } else if matches!(s, button::Status::Hovered) { pp.hov } else { pp.surface2 }.into()),
                            border: Border { color: if on { pp.acc } else { pp.line2 }, width: 1.0, radius: 7.0.into() },
                            text_color: if on { pp.acc } else { pp.ink },
                            ..Default::default()
                        }
                    })
                    .on_press(Msg::I18n(I18nMsg::EditSelectSlide(i))),
            );
        }
        let mut rows = Column::new().spacing(8);
        if let Some(sl) = deck_slides.get(cur_idx) {
            let src_blks = st.source_blocks.get(&sl.file).map(Vec::as_slice).unwrap_or(&[]);
            let tr_map = editing.slides.get(&sl.file).map(|s| &s.blocks);
            if src_blks.is_empty() {
                rows = rows.push(text("Slide này không có khối chữ nào.").size(12.5).color(p.muted2));
            } else {
                for b in src_blks {
                    let bid = b.id.clone();
                    let val = tr_map.and_then(|m| m.get(&b.id)).cloned().unwrap_or_default();
                    let scope_lbl = match b.scope {
                        edit::spell::TextScope::Title => "Tiêu đề",
                        edit::spell::TextScope::Body => "Nội dung",
                        edit::spell::TextScope::Notes => "Ghi chú",
                    };
                    rows = rows.push(
                        container(
                            row![
                                column![
                                    text(format!("{scope_lbl} · {}", b.id)).size(10.5).font(BOLD).color(p.muted2),
                                    text(b.text.clone()).size(12.5).color(p.muted),
                                ]
                                .spacing(2)
                                .width(Length::FillPortion(2)),
                                text_input("Nhập bản dịch…", &val)
                                    .on_input(move |nv| Msg::I18n(I18nMsg::EditBlock(bid.clone(), nv)))
                                    .padding([7, 10])
                                    .size(12.5)
                                    .width(Length::FillPortion(3))
                                    .style(input),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        )
                        .padding([8, 10])
                        .style(panel(p.surface2, 8.0, Some(p.line))),
                    );
                }
            }
        }
        let code_file = editing.lang.clone();
        body = body.push(
            row![
                button(text("← Danh sách").size(12.5)).padding([6, 12]).style(small).on_press(Msg::I18n(I18nMsg::CloseEditor)),
                column![
                    text(format!("Chỉnh bản dịch: {} ({})", editing.label, editing.lang.to_ascii_uppercase())).size(14).font(BOLD).color(p.ink),
                    text(if st.edit_dirty { "Có thay đổi chưa lưu" } else { "Khớp dữ liệu đã lưu" }).size(11.5).color(if st.edit_dirty { p.acc } else { p.muted }),
                ]
                .spacing(1)
                .width(Length::Fill),
                button(text("Mở JSON").size(12)).padding([6, 10]).style(flat).on_press(Msg::I18n(I18nMsg::OpenFile(code_file))),
                button(text("Lưu & áp dụng").size(12.5).font(SEMI)).padding([6, 14]).style(ink_pill).on_press(Msg::I18n(I18nMsg::SaveEditing)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        body = body.push(s_tabs.wrap());
        body = body.push(rows);
    } else {

    // 1. Chọn ngôn ngữ đang hiển thị
    let mut active_row = Row::new().spacing(6);
    let orig_on = st.active_lang.is_none();
    active_row = active_row.push(
        button(text("Gốc (mặc định)").size(12.5).font(if orig_on { SEMI } else { MEDIUM }).color(if orig_on { p.acc } else { p.ink }))
            .padding([6, 12])
            .style(move |_, s| {
                let pp = pal();
                button::Style {
                    background: Some(if orig_on { pp.acc_soft } else if matches!(s, button::Status::Hovered) { pp.hov } else { pp.surface2 }.into()),
                    border: Border { color: if orig_on { pp.acc } else { pp.line2 }, width: 1.0, radius: 999.0.into() },
                    text_color: if orig_on { pp.acc } else { pp.ink },
                    ..Default::default()
                }
            })
            .on_press(Msg::I18n(I18nMsg::SelectLang(None))),
    );
    for l in &st.langs {
        let on = st.active_lang.as_deref() == Some(l.lang.as_str());
        let code = l.lang.clone();
        active_row = active_row.push(
            button(text(format!("{} ({})", l.label, l.lang.to_ascii_uppercase())).size(12.5).font(if on { SEMI } else { MEDIUM }).color(if on { p.acc } else { p.ink }))
                .padding([6, 12])
                .style(move |_, s| {
                    let pp = pal();
                    button::Style {
                        background: Some(if on { pp.acc_soft } else if matches!(s, button::Status::Hovered) { pp.hov } else { pp.surface2 }.into()),
                        border: Border { color: if on { pp.acc } else { pp.line2 }, width: 1.0, radius: 999.0.into() },
                        text_color: if on { pp.acc } else { pp.ink },
                        ..Default::default()
                    }
                })
                .on_press(Msg::I18n(I18nMsg::SelectLang(Some(code)))),
        );
    }
    body = body.push(
        column![
            text("NGÔN NGỮ HIỂN THỊ (XEM TRƯỚC & TRÌNH CHIẾU)").size(11).font(BOLD).color(p.muted),
            active_row.wrap(),
        ]
        .spacing(6),
    );

    // 1b. Tuỳ chọn cho phép khán giả tự chọn ngôn ngữ khi trình chiếu (QR / Relay)
    let mut aud_langs_row = Row::new().spacing(6);
    for l in &st.langs {
        let on = st.audience_allowed.contains(&l.lang);
        let code = l.lang.clone();
        aud_langs_row = aud_langs_row.push(
            button(text(format!("{}{}", if on { "✓ " } else { "" }, l.label)).size(12).color(if on { p.ok } else { p.muted }))
                .padding([5, 10])
                .style(move |_, s| {
                    let pp = pal();
                    button::Style {
                        background: Some(if on { pp.acc_soft } else if matches!(s, button::Status::Hovered) { pp.hov } else { pp.surface }.into()),
                        border: Border { color: if on { pp.ok } else { pp.line2 }, width: 1.0, radius: 999.0.into() },
                        text_color: if on { pp.ok } else { pp.muted },
                        ..Default::default()
                    }
                })
                .on_press(Msg::I18n(I18nMsg::ToggleAudienceLang(code))),
        );
    }
    body = body.push(
        container(
            column![
                row![
                    column![
                        text("ĐA NGÔN NGỮ KHÁN GIẢ (MÀN HÌNH QR)").size(11).font(BOLD).color(p.muted),
                        text(if st.audience_open {
                            "Mỗi khán giả tự chọn ngôn ngữ riêng trên điện thoại, không ảnh hưởng màn chiếu chính."
                        } else {
                            "Đang tạm tắt — khán giả chỉ xem ngôn ngữ gốc của bộ slide."
                        }).size(11.5).color(p.muted2),
                    ].spacing(2).width(Length::Fill),
                    button(text(if st.audience_open { "Đang BẬT" } else { "Đang TẮT" }).size(12).font(SEMI))
                        .padding([5, 12])
                        .style(if st.audience_open { ink_pill } else { outline })
                        .on_press(Msg::I18n(I18nMsg::ToggleAudienceOpen)),
                ].spacing(8).align_y(Alignment::Center),
                if st.langs.is_empty() {
                    Element::from(text("Tạo ít nhất 1 gói dịch để mở cho khán giả chọn.").size(11.5).color(p.muted2))
                } else {
                    aud_langs_row.wrap().into()
                },
            ].spacing(7),
        )
        .width(Length::Fill)
        .padding(10)
        .style(panel(p.surface2, 10.0, Some(p.line))),
    );

    // 2. Danh sách các bản dịch hiện có
    let mut list_col = Column::new().spacing(6);
    if st.langs.is_empty() {
        list_col = list_col.push(text("Chưa có gói ngôn ngữ nào trong thư mục i18n/.").size(12).color(p.muted2));
    } else {
        for l in &st.langs {
            let stale = st.stale_counts.get(&l.lang).copied().unwrap_or(0);
            let sub = if stale > 0 {
                format!("{} slide · {} khối chữ · ⚠ {stale} slide gốc đã sửa", l.slide_count, l.block_count)
            } else {
                format!("{} slide · {} khối chữ · khớp hash gốc", l.slide_count, l.block_count)
            };
            let code_sel = l.lang.clone();
            let code_edit = l.lang.clone();
            let code_open = l.lang.clone();
            let code_del = l.lang.clone();
            list_col = list_col.push(
                container(
                    row![
                        column![
                            text(format!("{} ({})", l.label, l.lang)).size(13).font(SEMI).color(p.ink),
                            text(sub).size(11.5).color(if stale > 0 { p.acc } else { p.muted }),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(text("Sửa").size(12).font(SEMI)).padding([4, 10]).style(outline).on_press(Msg::I18n(I18nMsg::EditLang(code_edit))),
                        button(text("Dùng").size(12)).padding([4, 10]).style(small).on_press(Msg::I18n(I18nMsg::SelectLang(Some(code_sel)))),
                        button(text("JSON").size(11.5)).padding([4, 8]).style(flat).on_press(Msg::I18n(I18nMsg::OpenFile(code_open))),
                        button(text("Xoá").size(12).color(p.danger)).padding([4, 10]).style(small).on_press(Msg::I18n(I18nMsg::DeleteLang(code_del))),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([8, 10])
                .style(panel(p.surface2, 8.0, Some(p.line))),
            );
        }
    }
    body = body.push(
        column![
            row![
                text("GÓI DỊCH ĐÃ LƯU").size(11).font(BOLD).color(p.muted).width(Length::Fill),
                button(text("Mở thư mục i18n").size(11.5)).padding([3, 8]).style(flat).on_press(Msg::I18n(I18nMsg::OpenFolder)),
            ]
            .align_y(Alignment::Center),
            list_col,
        ]
        .spacing(6),
    );

    // 3. Tạo khung dịch / Dịch bằng AI nhanh
    let mut preset_row = Row::new().spacing(5);
    for (c, lbl) in PRESET_LANGS {
        let code = (*c).to_string();
        preset_row = preset_row.push(
            button(text(*lbl).size(11.5)).padding([4, 9]).style(small).on_press(Msg::I18n(I18nMsg::TargetCode(code))),
        );
    }
    body = body.push(
        container(
            column![
                text("TẠO HOẶC DỊCH NGÔN NGỮ MỚI").size(11).font(BOLD).color(p.muted),
                preset_row.wrap(),
                row![
                    text_input("Mã (vd: en, ja)", &st.target_code).on_input(|s| Msg::I18n(I18nMsg::TargetCode(s))).width(130).padding([7, 10]).size(12.5).style(input),
                    text_input("Tên hiển thị (vd: English)", &st.target_label).on_input(|s| Msg::I18n(I18nMsg::TargetLabel(s))).width(Length::Fill).padding([7, 10]).size(12.5).style(input),
                ]
                .spacing(8),
                row![
                    button(text("Tạo khung dịch (0 token)").size(12.5)).padding([7, 12]).style(outline).on_press(Msg::I18n(I18nMsg::CreateTemplate)),
                    button(text(if st.busy { "Đang dịch…" } else { "✨ Dịch bằng AI nhanh" }).size(12.5).font(SEMI))
                        .padding([7, 14])
                        .style(ink_pill)
                        .on_press_maybe((!st.busy).then_some(Msg::I18n(I18nMsg::TranslateAi))),
                ]
                .spacing(8),
            ]
            .spacing(8),
        )
        .width(Length::Fill)
        .padding(12)
        .style(panel(p.surface2, 10.0, Some(p.line))),
    );
    }

    let mut shell_col = column![
        head,
        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
    ].spacing(10);
    if let Some(b) = banner {
        shell_col = shell_col.push(b);
    }
    shell_col = shell_col.push(container(scrollable(body)).max_height(480.0));
    let modal = container(shell_col.width(modal_w))
        .padding(20)
        .style(pop(p.surface, p.line));

    let bg = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Color::from_rgba8(0, 0, 0, 0.35).into()),
                ..Default::default()
            }),
    )
    .on_press(Msg::I18n(I18nMsg::Close));
    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}
