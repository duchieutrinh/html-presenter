//! Màn bộ slide đã mở: cột ảnh thu nhỏ, slide xem trước (webview), khay ghi chú (home.html #deckView).

use super::style::*;
use crate::app::{App, Msg};
use crate::layout::{self, NOTES};
use iced::widget::{button, column, container, image, row, scrollable, text, Column, Space};
use iced::{Alignment, Element, Length};

pub const EMPTY_NOTES: &str = "Slide này chưa có ghi chú. Thêm \"notes\" trong deck.json hoặc <aside class=\"notes\"> trong slide.";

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
        let sw = layout::side(a.size.width);
        let tw = sw - 65.0; // .list 8+12, .it2 4+4, số 20, khe 6, thanh cuộn
        let mut list = Column::new().spacing(10).padding(iced::Padding { top: 18.0, right: 16.0, bottom: 20.0, left: 12.0 });
        for i in 0..d.slides.len() {
            let sel = i == a.idx;
            list = list.push(row![
                container(text(format!("{}", i + 1)).size(13).font(if sel { BOLD } else { UI }).color(if sel { p.acc } else { p.muted })).width(20).align_x(Alignment::End),
                button(thumb_face(a, i, tw, false)).padding(1).style(thumb(sel)).on_press(Msg::Select(i)),
            ].spacing(6));
        }
        body = body.push(row![
            container(scrollable(list).height(Length::Fill)).width(sw - 1.0).height(Length::Fill).style(fill(p.bg)),
            container(Space::new()).width(1).height(Length::Fill).style(fill(p.hair)),
        ]);
    }
    let slide = d.slides.get(a.idx);
    let notes = slide.map(|s| s.notes.trim().to_string()).unwrap_or_default();
    let notes_el: Element<Msg> = if notes.is_empty() {
        text(EMPTY_NOTES).size(15).font(ITALIC).color(p.muted).into()
    } else {
        scrollable(text(notes).size(16).color(p.ink).line_height(1.5)).height(Length::Fill).into()
    };
    let tray = column![
        container(Space::new()).height(1).width(Length::Fill).style(fill(p.tray_line)),
        container(column![text("GHI CHÚ").size(12).font(BOLD).color(p.muted), notes_el].spacing(8))
            .padding([14, 14]).width(Length::Fill).height(NOTES - 1.0).style(fill(p.tray)),
    ];
    // vùng slide: webview phủ lên (layout::deck_preview); để trống cùng màu nền sân khấu
    let stage = container(Space::new()).width(Length::Fill).height(Length::Fill).style(fill(p.stage));
    body.push(column![stage, tray].width(Length::Fill)).into()
}
