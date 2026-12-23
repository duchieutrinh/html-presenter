//! Màn bộ slide đã mở: cột ảnh thu nhỏ, slide xem trước (webview), khay ghi chú (home.html #deckView).

use super::style::*;
use crate::app::{App, DragSplit, Msg};
use crate::layout;
use iced::mouse::Interaction;
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, stack, text, Column, Space};
use iced::{Alignment, Element, Length};

pub const EMPTY_NOTES: &str = "Slide này chưa có ghi chú. Thêm \"notes\" trong deck.json hoặc <aside class=\"notes\"> trong slide.";

/// Thanh kéo dọc để co giãn bề rộng cột bằng chuột (hiện vạch màu nhấn khi rê/kéo).
pub fn v_splitter(a: &App, kind: DragSplit, line_color: iced::Color) -> Element<'_, Msg> {
    let active = a.drag_split == Some(kind) || a.hover_split == Some(kind);
    let p = pal();
    let bar = container(
        container(Space::new())
            .width(if active { 3.0 } else { 1.0 })
            .height(Length::Fill)
            .style(fill(if active { p.acc } else { line_color })),
    )
    .width(layout::SPLIT_HIT)
    .height(Length::Fill)
    .center_x(layout::SPLIT_HIT)
    .style(fill(p.bg));
    mouse_area(bar)
        .interaction(Interaction::ResizingHorizontally)
        .on_press(Msg::SplitStart(kind))
        .on_enter(Msg::SplitHover(Some(kind)))
        .on_exit(Msg::SplitHover(None))
        .into()
}

/// Thanh kéo ngang để co giãn chiều cao khay ghi chú bằng chuột.
pub fn h_splitter(a: &App, kind: DragSplit, line_color: iced::Color) -> Element<'_, Msg> {
    let active = a.drag_split == Some(kind) || a.hover_split == Some(kind);
    let p = pal();
    let bar = container(
        container(Space::new())
            .width(Length::Fill)
            .height(if active { 3.0 } else { 1.0 })
            .style(fill(if active { p.acc } else { line_color })),
    )
    .width(Length::Fill)
    .height(layout::SPLIT_HIT)
    .center_y(layout::SPLIT_HIT)
    .style(fill(p.tray));
    mouse_area(bar)
        .interaction(Interaction::ResizingVertically)
        .on_press(Msg::SplitStart(kind))
        .on_enter(Msg::SplitHover(Some(kind)))
        .on_exit(Msg::SplitHover(None))
        .into()
}

/// Khung giữ chỗ mượt mà (hiện thumbnail slide đang chọn) khi kéo thả đổi kích thước vùng WebView2.
pub fn drag_preview_stage(a: &App) -> Element<'_, Msg> {
    let p = pal();
    if a.drag_split.is_none() {
        return container(Space::new()).width(Length::Fill).height(Length::Fill).style(fill(p.stage)).into();
    }
    let w = (a.size.width * 0.42).clamp(240.0, 640.0);
    container(thumb_face(a, a.idx, w, false))
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(fill(p.stage))
        .into()
}

/// Ô ảnh thu nhỏ: ảnh thật nếu đã chụp, không thì thẻ chữ (tên slide).
pub fn thumb_face<'a>(a: &'a App, i: usize, w: f32, dark: bool) -> Element<'a, Msg> {
    let p = pal();
    let h = w / a.ratio();
    if let Some(Some(img)) = a.thumbs.get(i) {
        return image(img.clone()).width(w).height(h).content_fit(iced::ContentFit::Cover).into();
    }
    let title = a.deck.as_ref().and_then(|d| d.slides.get(i)).map(|s| s.title.clone()).unwrap_or_default();
    container(text(title).size((w / 16.0).clamp(9.0, 13.0)).color(if dark { P_MUT } else { p.muted }))
        .padding(8).width(w).height(h).align_y(Alignment::End)
        .style(fill(if dark { rgb(0x2b2b2b) } else { p.surface2 })).into()
}

pub fn view(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let Some(d) = &a.deck else { return Space::new().into() };
    let mut body = row![];
    if a.side {
        let sw = layout::side(a.size.width, a.deck_left_ratio);
        let tw = (sw - 65.0).max(60.0); // .list 8+12, .it2 4+4, số 20, khe 6, thanh cuộn
        let mut list = Column::new().spacing(10).padding(iced::Padding { top: 18.0, right: 14.0, bottom: 20.0, left: 12.0 });
        for i in 0..d.slides.len() {
            let sel = i == a.idx;
            let multi = a.multi_slides.contains(&i);
            let btn = button(thumb_face(a, i, tw, false)).padding(1).style(thumb(sel || multi)).on_press(Msg::Select(i));
            let badges = super::collab::thumb_badges(a, i);
            let cell: Element<Msg> = if multi || badges.is_some() {
                let mut st = stack![btn];
                if multi {
                    st = st.push(
                        container(
                            container(text("✓").size(10).font(BOLD).color(iced::Color::WHITE))
                                .center(16)
                                .style(panel(p.acc, 999.0, None))
                        )
                        .padding(4),
                    );
                }
                if let Some(b) = badges {
                    st = st.push(
                        container(b)
                            .height(Length::Fill)
                            .align_y(Alignment::End)
                            .padding(4),
                    );
                }
                st.into()
            } else {
                btn.into()
            };
            list = list.push(row![
                container(text(format!("{}", i + 1)).size(13).font(if sel || multi { BOLD } else { UI }).color(if sel || multi { p.acc } else { p.muted })).width(20).align_x(Alignment::End),
                cell,
            ].spacing(6));
        }
        body = body.push(row![
            container(scrollable(list).height(Length::Fill)).width((sw - layout::SPLIT_HIT).max(80.0)).height(Length::Fill).style(fill(p.bg)),
            v_splitter(a, DragSplit::DeckLeft, p.hair),
        ]);
    }
    let slide = d.slides.get(a.idx);
    let notes = slide.map(|s| s.notes.trim().to_string()).unwrap_or_default();
    let notes_el: Element<Msg> = if notes.is_empty() {
        text(EMPTY_NOTES).size(15).font(ITALIC).color(p.muted).into()
    } else {
        scrollable(text(notes).size(16).color(p.ink).line_height(1.5)).height(Length::Fill).into()
    };
    let nh = layout::notes_h(a.size.height, a.notes_ratio);
    let tray = column![
        h_splitter(a, DragSplit::Notes, p.tray_line),
        container(column![text("GHI CHÚ").size(12).font(BOLD).color(p.muted), notes_el].spacing(8))
            .padding([8, 14]).width(Length::Fill).height((nh - layout::SPLIT_HIT).max(40.0)).style(fill(p.tray)),
    ];
    let stage = drag_preview_stage(a);
    body.push(column![stage, tray].width(Length::Fill)).into()
}
