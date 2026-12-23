//! Giao diện Iced, chia theo màn như bản Electron.

pub mod ai;
pub mod collab;
pub mod connect;
pub mod guide;
pub mod i18n;
pub mod deckview;
pub mod diff_review;
pub mod editview;
pub mod engage;
pub mod icons;
pub mod presenter;
pub mod shell;
pub mod skills;
pub mod start;
pub mod style;
pub mod vault;

use crate::app::{App, Msg, Page};
use iced::widget::{column, container, row, stack};
use iced::{window, Element, Length};

pub fn view(a: &App, id: window::Id) -> Element<'_, Msg> {
    if a.showing.as_ref().is_some_and(|s| s.audience == id) { return presenter::audience(a) }
    if id != a.main { return container(iced::widget::Space::new()).into() }
    if a.showing.is_some() { return resize_edges(presenter::view(a)) }
    let page: Element<Msg> = match a.page {
        Page::Deck if a.deck.is_some() => deckview::view(a),
        Page::Edit if a.deck.is_some() => editview::view(a),
        Page::Vault => vault::page_view(a),
        _ => start::view(a),
    };
    // màn sửa không có thanh biểu tượng rail (editor.html)
    let base = if a.page == Page::Edit && a.deck.is_some() {
        column![shell::header(a), container(page).width(Length::Fill).height(Length::Fill)]
    } else if a.rail_right {
        column![shell::header(a), row![container(page).width(Length::Fill).height(Length::Fill), shell::rail(a)]]
    } else {
        column![shell::header(a), row![shell::rail(a), container(page).width(Length::Fill).height(Length::Fill)]]
    };
    let p = style::pal();
    let mut st = stack![container(base).width(Length::Fill).height(Length::Fill).style(style::fill(p.card))];
    if let Some(m) = shell::menu_layer(a) { st = st.push(m); }
    if let Some(x) = shell::export_layer(a) { st = st.push(x); }
    if let Some(c) = connect::layer(a) { st = st.push(c); }
    if let Some(s) = diff_review::layer(a) { st = st.push(s); }
    if let Some(k) = skills::layer(a) { st = st.push(k); }
    if a.page != Page::Vault {
        if let Some(v) = vault::layer(a) { st = st.push(v); }
    }
    if let Some(st_el) = shell::settings_layer(a) { st = st.push(st_el); }
    if let Some(cb) = collab::layer(a) { st = st.push(cb); }
    if let Some(il) = i18n::layer(a) { st = st.push(il); }
    if let Some(ac) = ai::confirm_layer(a) { st = st.push(ac); }
    if let Some(g) = guide::layer(a) { st = st.push(g); }
    if let Some(t) = shell::toast_layer(a) { st = st.push(t); }
    resize_edges(st.into())
}

/// Viền 5px quanh cửa sổ để kéo đổi cỡ (cửa sổ không có khung hệ thống).
fn resize_edges(e: Element<'_, Msg>) -> Element<'_, Msg> {
    use crate::app::WinAct;
    use iced::mouse::Interaction as I;
    use iced::widget::{mouse_area, Space};
    use iced::window::Direction as D;
    use iced::Length::{Fill, Fixed};
    const T: f32 = 5.0;
    let strip = |w: iced::Length, h: iced::Length, d: D, i: I| -> Element<'_, Msg> {
        mouse_area(Space::new().width(w).height(h)).interaction(i).on_press(Msg::Win(WinAct::Resize(d))).into()
    };
    let top = row![strip(Fixed(T), Fixed(T), D::NorthWest, I::ResizingDiagonallyDown), strip(Fill, Fixed(T), D::North, I::ResizingVertically), strip(Fixed(T), Fixed(T), D::NorthEast, I::ResizingDiagonallyUp)];
    let bottom = row![strip(Fixed(T), Fixed(T), D::SouthWest, I::ResizingDiagonallyUp), strip(Fill, Fixed(T), D::South, I::ResizingVertically), strip(Fixed(T), Fixed(T), D::SouthEast, I::ResizingDiagonallyDown)];
    let middle = row![strip(Fixed(T), Fill, D::West, I::ResizingHorizontally), Space::new().width(Fill).height(Fill), strip(Fixed(T), Fill, D::East, I::ResizingHorizontally)];
    stack![e, column![top, middle, bottom]].into()
}
