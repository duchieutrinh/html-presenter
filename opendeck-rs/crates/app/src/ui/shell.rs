//! Khung cửa sổ chính: thanh trên 36px + rail co dãn, menu thả xuống, hộp thoại Cài đặt (gồm 5 theme, vị trí & độ rộng rail).

use super::icons as ic;
use super::style::*;
use crate::app::{App, Menu, Msg, Page, XState};
use crate::layout::{self, HEADER};
use iced::widget::{button, column, container, mouse_area, row, stack, text, tooltip, Column, Space};
#[allow(unused_imports)]
use serde_json;
use iced::{Alignment, Border, Element, Length, Padding};

fn icon_btn<'a>(src: &'static str, tip: &'a str, m: Option<Msg>) -> Element<'a, Msg> {
    icon_btn_pos(src, tip, m, tooltip::Position::Right)
}

fn icon_btn_pos<'a>(src: &'static str, tip: &'a str, m: Option<Msg>, pos: tooltip::Position) -> Element<'a, Msg> {
    let p = pal();
    let b = button(icon(src, 18.0, if m.is_some() { p.ico } else { p.line2 })).padding([5, 7]).style(flat);
    let b = match m { Some(m) => b.on_press(m), None => b };
    // Thanh header cao 36px nằm sát WebView2 (Slot::Preview / Slot::Edit):
    // đặt Position::Right/Left giữ tooltip gọn bên trong dải 36px, tránh bị HWND con che mất.
    tooltip(b, container(text(tip).size(12)).padding([3, 8]).style(tip_box()), pos).padding(0.0).gap(6.0).into()
}

/// Kéo header để di chuyển cửa sổ, bấm đúp để phóng to/thu lại.
pub fn drag_bar<'a>(e: impl Into<Element<'a, Msg>>) -> Element<'a, Msg> {
    iced::widget::mouse_area(e).on_press(Msg::Win(crate::app::WinAct::Drag)).on_double_click(Msg::Win(crate::app::WinAct::Max)).into()
}

/// Ba nút thu nhỏ / phóng to / đóng ở góc phải header (cửa sổ không có thanh tiêu đề hệ thống).
pub fn win_controls<'a>(dark: bool) -> Element<'a, Msg> {
    use crate::app::WinAct;
    let fg = if dark { iced::Color::WHITE } else { pal().ink };
    let b = |src: &'static str, act: WinAct, close: bool| -> Element<'a, Msg> {
        button(container(icon(src, 10.0, fg)).center_x(46).center_y(HEADER - 1.0)).padding(0).width(46).height(HEADER - 1.0)
            .style(move |_, s| {
                let hov = matches!(s, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hov.then(|| (if close { rgb(0xe81123) } else if dark { iced::Color::from_rgba8(255, 255, 255, 0.1) } else { iced::Color::from_rgba8(0, 0, 0, 0.06) }).into()),
                    ..Default::default()
                }
            }).on_press(Msg::Win(act)).into()
    };
    row![b(ic::WMIN, WinAct::Min, false), b(ic::WMAX, WinAct::Max, false), b(ic::WCLOSE, WinAct::Close, true)].into()
}

fn menu_btn<'a>(label: &'a str, m: Msg, on: bool) -> Element<'a, Msg> {
    let p = pal();
    button(text(label).size(14).color(if on { p.ink } else { p.muted })).padding([4, 9]).style(if on { rail_on } else { flat }).on_press(m).into()
}

/// Ô tròn 2 màu đại diện cho theme.
fn theme_dot<'a>(bg: iced::Color, acc: iced::Color, size: f32) -> Element<'a, Msg> {
    row![
        container(Space::new()).width(size / 2.0).height(size).style(fill(bg)),
        container(Space::new()).width(size / 2.0).height(size).style(fill(acc)),
    ].into()
}

/// Thanh trên ở màn sửa slide (editor.html .top).
fn edit_header(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let title = a.deck.as_ref().map(|d| d.title.clone()).unwrap_or_default();
    let left = row![
        text("OpenDeck").size(14).font(BOLD).color(p.ink), Space::new().width(10),
        icon_btn(ic::BSIDE, "Ẩn/hiện cột slide", Some(Msg::ToggleSide)),
        icon_btn(ic::BBACK, "Về màn chính", Some(Msg::Page(Page::Deck))),
        Space::new().width(14),
        menu_btn("Tệp", Msg::Menu(Some(Menu::EFile)), a.menu == Some(Menu::EFile)),
        menu_btn("Sửa", Msg::Menu(Some(Menu::EEdit)), a.menu == Some(Menu::EEdit)),
        menu_btn("Xem", Msg::Menu(Some(Menu::EView)), a.menu == Some(Menu::EView)),
        menu_btn("Xuất", Msg::Menu(Some(Menu::Export)), a.menu == Some(Menu::Export)),
    ].spacing(6).align_y(Alignment::Center);
    let undo = icon_btn_pos(ic::BUNDO, "Hoàn tác (Ctrl/⌘Z)", a.ed.undo.then(|| Msg::EditCmd("undo", serde_json::Value::Null)), tooltip::Position::Left);
    let redo = icon_btn_pos(ic::BREDO, "Làm lại (Ctrl/⌘⇧Z)", a.ed.redo.then(|| Msg::EditCmd("redo", serde_json::Value::Null)), tooltip::Position::Left);
    let right = row![
        undo, redo, Space::new().width(6),
        {
            let lang_lbl = a.i18n.active_lang.as_deref().map(|s| format!("Ngôn ngữ: {}", s.to_ascii_uppercase())).unwrap_or_else(|| "Ngôn ngữ".into());
            button(text(lang_lbl).size(12.5).font(MEDIUM).color(if a.i18n.active_lang.is_some() { p.acc } else { p.ink }))
                .padding([4, 10])
                .style(if a.i18n.active_lang.is_some() { rail_on } else { outline })
                .on_press(Msg::I18n(crate::i18nctl::I18nMsg::Open))
        },
        Space::new().width(4),
        button(text(if a.collab.connected { "Cộng tác ●" } else { "Cộng tác" }).size(12.5).font(MEDIUM).color(if a.collab.connected { p.ok } else { p.ink }))
            .padding([4, 10])
            .style(if a.collab.open { rail_on } else { outline })
            .on_press(Msg::Collab(crate::collabctl::CollabMsg::Open)),
        if a.collab.connected {
            Element::from(
                button(text("Ghim góp ý").size(12.5).font(MEDIUM).color(rgb(0xd97706)))
                    .padding([4, 10])
                    .style(outline)
                    .on_press(Msg::Collab(crate::collabctl::CollabMsg::StartPinMode)),
            )
        } else {
            Space::new().width(0).into()
        },
        Space::new().width(4),
        button(row![icon(ic::BPLAY, 15.0, p.ink), text("Trình chiếu").size(14)].spacing(6).align_y(Alignment::Center)).padding([4, 12]).style(outline).on_press(Msg::Start(a.idx)),
    ].spacing(4).align_y(Alignment::Center);
    column![
        drag_bar(container(
            row![
                left,
                container(text(title).size(13.5).color(p.muted).wrapping(iced::widget::text::Wrapping::None)).width(Length::Fill).clip(true).center_x(Length::Fill).padding([0, 10]),
                right,
                Space::new().width(8),
                win_controls(p.dark),
            ].align_y(Alignment::Center).height(HEADER - 1.0)
        ).padding(Padding { left: 12.0, right: 0.0, top: 0.0, bottom: 0.0 }).height(HEADER - 1.0).width(Length::Fill).style(fill(p.bg))),
        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
    ].into()
}

/// Thanh trên của cửa sổ chính.
pub fn header(a: &App) -> Element<'_, Msg> {
    if a.page == Page::Edit && a.deck.is_some() { return edit_header(a) }
    let p = pal();
    let has = a.deck.is_some();
    let in_deck = a.page == Page::Deck && has;
    let mut left = row![text("OpenDeck").size(14).font(BOLD).color(p.ink)].spacing(4).align_y(Alignment::Center);
    left = left.push(Space::new().width(4));
    if in_deck { left = left.push(icon_btn(ic::BSIDE, "Ẩn/hiện cột slide", Some(Msg::ToggleSide))); }
    left = left.push(icon_btn(ic::BAINEW, "Về trang cá nhân", if in_deck { Some(Msg::Page(Page::Start)) } else { None }));
    left = left.push(icon_btn(ic::BBACKDECK, "Tới bộ slide đang mở", if has && !in_deck { Some(Msg::Page(Page::Deck)) } else { None }));
    if in_deck {
        left = left.push(menu_btn("Tệp", Msg::Menu(Some(Menu::File)), a.menu == Some(Menu::File)));
        left = left.push(menu_btn("Chỉnh sửa", Msg::EditOpen, false));
        left = left.push(menu_btn("Tạo video", Msg::Soon("Tạo video"), false));
        left = left.push(menu_btn("Xuất", Msg::Menu(Some(Menu::Export)), a.menu == Some(Menu::Export)));
        left = left.push(button(icon(ic::BADD, 18.0, p.ico)).padding([5, 7]).style(if a.menu == Some(Menu::Add) { rail_on } else { flat }).on_press(Msg::Menu(Some(Menu::Add))));
    }
    let mut right = row![].spacing(8).align_y(Alignment::Center);
    if in_deck {
        let lang_lbl = a.i18n.active_lang.as_deref().map(|s| format!("Ngôn ngữ: {}", s.to_ascii_uppercase())).unwrap_or_else(|| "Ngôn ngữ".into());
        right = right.push(
            button(text(lang_lbl).size(12.5).font(MEDIUM).color(if a.i18n.active_lang.is_some() { p.acc } else { p.ink }))
                .padding([4, 10])
                .style(if a.i18n.active_lang.is_some() { rail_on } else { outline })
                .on_press(Msg::I18n(crate::i18nctl::I18nMsg::Open)),
        );
        right = right.push(button(row![icon(ic::BPLAY, 15.0, p.ink), text("Trình chiếu").size(14)].spacing(6).align_y(Alignment::Center))
            .padding([4, 12]).style(outline).on_press(Msg::Start(a.idx)));
    }
    column![
        drag_bar(container(row![left, Space::new().width(Length::Fill), right, Space::new().width(10), win_controls(p.dark)].align_y(Alignment::Center))
            .padding(Padding { left: 12.0, right: 0.0, top: 0.0, bottom: 0.0 }).height(HEADER - 1.0).align_y(Alignment::Center).width(Length::Fill).style(fill(p.bg))),
        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
    ].into()
}

fn rail_btn<'a>(src: &'static str, label: &'a str, on: bool, expanded: bool, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    let ico = icon(src, 19.0, if on { p.ink } else { p.ico });
    if expanded {
        let content = row![ico, text(label).size(13).font(if on { SEMI } else { MEDIUM }).color(if on { p.ink } else { p.muted }).wrapping(iced::widget::text::Wrapping::None)]
            .spacing(10)
            .align_y(Alignment::Center);
        button(container(content).width(Length::Fill).align_x(Alignment::Start))
            .padding([8, 10])
            .width(Length::Fill)
            .style(if on { rail_on } else { flat })
            .on_press(m)
            .into()
    } else {
        let b = button(container(ico).center(36))
            .padding(0)
            .width(36)
            .height(36)
            .style(if on { rail_on } else { flat })
            .on_press(m);
        let pos = tooltip::Position::Right;
        tooltip(b, container(text(label).size(12)).padding([4, 8]).style(tip_box()), pos).into()
    }
}

/// Rail điều hướng có thể kéo co dãn (56–220px), tự hiện nhãn khi đủ rộng và đặt được bên Trái/Phải.
pub fn rail(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let rw = a.rail_w.clamp(layout::RAIL_MIN, layout::RAIL_MAX);
    let expanded = rw >= layout::RAIL_LABEL_THRESHOLD;
    let body_w = (rw - layout::SPLIT_HIT).max(46.0);
    let col = column![
        rail_btn(ic::HOME, "Trang chủ", a.page == Page::Start, expanded, Msg::Page(Page::Start)),
        rail_btn(ic::SLIDES, "Slides của tôi", a.page == Page::Slides, expanded, Msg::Page(Page::Slides)),
        rail_btn(ic::VIDEOS, "Videos của tôi", a.page == Page::Videos, expanded, Msg::Page(Page::Videos)),
        rail_btn(ic::BZIP, "Kho & Brand Kit", a.page == Page::Vault, expanded, Msg::Page(Page::Vault)),
        Space::new().height(Length::Fill),
        rail_btn(ic::AIGEAR, "Cài đặt", a.settings_open, expanded, Msg::SettingsOpen(true)),
        rail_btn(ic::BHELP, "Hướng dẫn sử dụng", false, expanded, Msg::Guide(crate::app::Guide::Open)),
    ]
    .spacing(4)
    .padding(if expanded { [10, 8] } else { [10, 5] })
    .align_x(if expanded { Alignment::Start } else { Alignment::Center });

    let panel_el = container(col).width(body_w).height(Length::Fill).style(fill(p.bg));
    let splitter = super::deckview::v_splitter(a, crate::app::DragSplit::Rail, p.hair);
    if a.rail_right {
        row![splitter, panel_el].width(rw).height(Length::Fill).into()
    } else {
        row![panel_el, splitter].width(rw).height(Length::Fill).into()
    }
}

/// Hộp thoại Cài đặt: chọn giao diện màu (5 theme Sáng/Tối), vị trí đặt thanh rail (Trái / Phải) và độ rộng nhanh.
pub fn settings_layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.settings_open {
        return None;
    }
    let p = pal();
    let cur_theme = current_theme();
    let pick_btn = |label: &'static str, on: bool, m: Msg| -> Element<Msg> {
        button(container(text(label).size(13).font(if on { SEMI } else { MEDIUM }).color(if on { p.acc } else { p.muted })).center_x(Length::Fill))
            .width(Length::Fill)
            .padding([9, 12])
            .style(move |_, st| {
                let pp = pal();
                button::Style {
                    background: Some(if on { pp.acc_soft } else if matches!(st, button::Status::Hovered) { pp.hov } else { pp.surface2 }.into()),
                    border: Border { color: if on { pp.acc } else { pp.line2 }, width: 1.0, radius: 9.0.into() },
                    text_color: if on { pp.acc } else { pp.muted },
                    ..Default::default()
                }
            })
            .on_press(m)
            .into()
    };
    let mut theme_list = column![].spacing(4);
    for t in ThemeId::ALL {
        let tp = palette(t);
        let on = t == cur_theme;
        let sw = container(theme_dot(tp.sw_bg, tp.sw_acc, 22.0)).clip(true).style(panel(tp.sw_bg, 6.0, Some(p.line2)));
        let r = row![
            sw,
            column![
                text(tp.name).size(13).font(SEMI).color(p.ink),
                text(tp.desc).size(11.5).color(p.muted),
            ].width(Length::Fill),
            container(if on { Element::from(icon(ic::CHECK, 15.0, p.acc)) } else { Space::new().into() }).width(18),
        ].spacing(10).align_y(Alignment::Center);
        let st = move |_: &iced::Theme, s: button::Status| {
            let pp = pal();
            let hov = matches!(s, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if on { pp.acc_soft } else if hov { pp.hov } else { pp.surface2 }.into()),
                text_color: pp.ink,
                border: Border { color: if on { pp.acc } else { pp.line }, width: 1.0, radius: 9.0.into() },
                ..Default::default()
            }
        };
        theme_list = theme_list.push(button(r).width(Length::Fill).padding([7, 10]).style(st).on_press(Msg::SetTheme(t)));
    }
    let modal = container(
        column![
            row![
                column![
                    text("Cài đặt giao diện").size(17).font(BOLD).color(p.ink),
                    text("Tự động lưu vào prefs.json").size(12).color(p.muted),
                ].spacing(2).width(Length::Fill),
                button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::SettingsOpen(false)),
            ].align_y(Alignment::Center),
            container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
            column![
                text("CHỦ ĐỀ GIAO DIỆN (THEMES)").size(11.5).font(BOLD).color(p.muted),
                theme_list,
            ].spacing(6),
            column![
                text("VỊ TRÍ THANH ĐIỀU HƯỚNG (RAIL)").size(11.5).font(BOLD).color(p.muted),
                row![
                    pick_btn("Cạnh trái", !a.rail_right, Msg::SetRailSide(false)),
                    pick_btn("Cạnh phải", a.rail_right, Msg::SetRailSide(true)),
                ].spacing(8),
            ].spacing(6),
            column![
                text(format!("ĐỘ RỘNG THANH RAIL ({:.0}px)", a.rail_w)).size(11.5).font(BOLD).color(p.muted),
                row![
                    pick_btn("Gọn (56px)", a.rail_w < layout::RAIL_LABEL_THRESHOLD, Msg::SetRailWidth(layout::RAIL_MIN)),
                    pick_btn("Mở rộng hiện nhãn (188px)", a.rail_w >= layout::RAIL_LABEL_THRESHOLD, Msg::SetRailWidth(188.0)),
                ].spacing(8),
                text("Mẹo: bạn cũng có thể kéo trực tiếp cạnh thanh rail để co dãn tự do.").size(11.5).color(p.muted2),
            ].spacing(6),
            row![
                button(text("Mở log").size(12.5)).padding([7, 12]).style(outline).on_press(Msg::OpenLog),
                Space::new().width(Length::Fill),
                button(text("Tài khoản AI…").size(13)).padding([7, 14]).style(outline).on_press(Msg::Ac(crate::app::Ac::Open)),
                button(text("Đóng").size(13).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::SettingsOpen(false)),
            ].spacing(8),
        ]
        .spacing(14)
        .width(460),
    )
    .padding(20)
    .style(pop(p.surface, p.line));

    let bg = mouse_area(
        container(Space::new()).width(Length::Fill).height(Length::Fill).style(|_| container::Style {
            background: Some(iced::Color::from_rgba8(0, 0, 0, 0.35).into()),
            ..Default::default()
        }),
    )
    .on_press(Msg::SettingsOpen(false));
    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}

fn item<'a>(icon_src: Option<&'static str>, title: &'a str, sub: Option<&'a str>, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    let mut r = row![].spacing(10).align_y(Alignment::Center);
    if let Some(s) = icon_src { r = r.push(icon(s, 16.0, p.ico)); }
    let mut c = column![text(title).size(14).color(p.ink)];
    if let Some(s) = sub { c = c.push(text(s).size(12).color(p.muted2)); }
    r = r.push(c);
    button(r).width(Length::Fill).padding([7, 10]).style(menu_item).on_press(m).into()
}

fn sep<'a>() -> Element<'a, Msg> {
    container(Space::new()).height(1).width(Length::Fill).style(fill(pal().hair)).padding([0, 4]).into()
}

/// Hộp menu thả xuống đang mở (vẽ đè, bấm ra ngoài để đóng).
pub fn menu_layer(a: &App) -> Option<Element<'_, Msg>> {
    let p = pal();
    let m = a.menu?;
    let (x, body): (f32, Column<Msg>) = match m {
        Menu::File => (190.0, column![
            item(Some(ic::BOPEN), "Mở thư mục gói slide…", Some("Ctrl O"), Msg::PickFolder),
            item(Some(ic::BZIP), "Mở gói .zip / .hpdeck / .pptx…", None, Msg::PickFile),
            item(Some(ic::BADDUP), "Nhập PowerPoint / Google Slides…", Some(".pptx, .ppt, .odp"), Msg::PickPowerPoint),
            item(Some(ic::BIMAGE), "Kho tài sản offline…", Some("SVG, HTML, ảnh · 0 token"), Msg::Vault(super::vault::VaultMsg::Open)),
            item(Some(ic::BTEXT), "Đa ngôn ngữ slide (i18n)…", Some("i18n/<lang>.json · không sửa file gốc"), Msg::I18n(crate::i18nctl::I18nMsg::Open)),
            sep(),
            item(None, "Mở thư mục gói", None, Msg::RevealDeck),
            item(None, "Tải lại gói", Some("Ctrl R"), Msg::ReloadDeck),
            sep(),
            item(Some(ic::MHOME), "Trang chủ", None, Msg::Page(Page::Start)),
            item(Some(ic::MGUIDE), "Hướng dẫn sử dụng", None, Msg::Guide(crate::app::Guide::Open)),
        ]),
        Menu::Export => (395.0, column![
            item(None, "PDF", Some("In, gửi đi"), Msg::Export(export::Kind::Pdf)),
            item(None, "PowerPoint", Some(".pptx, sửa được chữ"), Msg::Export(export::Kind::Pptx)),
            item(None, "Một file HTML", Some("Mở bằng trình duyệt"), Msg::Export(export::Kind::Html)),
        ]),
        Menu::Add => {
            let mut c = column![container(text("Mở bộ slide có sẵn").size(12).font(SEMI).color(p.muted2)).padding([6, 10])];
            for d in a.library.iter().filter(|d| !d.missing && Some(&d.path) != a.deck_path.as_ref()).take(8) {
                c = c.push(item(None, d.title.as_str(), None, Msg::Open(d.path.clone())));
            }
            c = c.push(sep()).push(item(Some(ic::BADDUP), "Tải lên từ máy…", None, Msg::PickFile));
            (440.0, c)
        }
        Menu::Ai => return ai_menu(a),
        Menu::EFile => (190.0, column![
            item(Some(ic::BZIP), "Lưu gói .zip", Some("Mở lại để sửa tiếp"), Msg::SaveZip),
            item(Some(ic::BADDUP), "Nhập PowerPoint / Google Slides…", Some(".pptx, .ppt, .odp"), Msg::PickPowerPoint),
            item(Some(ic::BIMAGE), "Kho tài sản offline…", Some("SVG, HTML, ảnh · 0 token"), Msg::Vault(super::vault::VaultMsg::Open)),
            item(Some(ic::BTEXT), "Đa ngôn ngữ slide (i18n)…", Some("i18n/<lang>.json · không sửa file gốc"), Msg::I18n(crate::i18nctl::I18nMsg::Open)),
            item(Some(ic::BADDUP), "Cộng tác phòng…", Some("Khoá slide, góp ý ghim, <ghi-nho>"), Msg::Collab(crate::collabctl::CollabMsg::Open)),
            sep(),
            item(Some(ic::MHOME), "Về màn chính", None, Msg::Page(Page::Deck)),
        ]),
        Menu::EEdit => (240.0, column![
            item(Some(ic::BUNDO), "Hoàn tác", Some("Ctrl Z"), Msg::EditCmd("undo", serde_json::Value::Null)),
            item(Some(ic::BREDO), "Làm lại", Some("Ctrl Shift Z"), Msg::EditCmd("redo", serde_json::Value::Null)),
        ]),
        Menu::EView => (285.0, column![
            item(Some(ic::BPREVIEW), "Xem hiệu ứng", Some("P"), Msg::EditCmd("preview", serde_json::Value::Null)),
            item(Some(ic::BSIDE), "Ẩn/hiện cột slide", None, Msg::ToggleSide),
        ]),
    };
    let boxed = container(body.spacing(2).width(280)).padding(6).style(pop(p.surface, p.line));
    let layer = column![Space::new().height(HEADER + 2.0), row![Space::new().width(x), boxed]];
    Some(stack![mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(Msg::Menu(None)), layer].into())
}

/// Bảng chọn AI ở trang chủ (ai-home.js .amMenu), mở ngay dưới nút chọn.
fn ai_menu(a: &App) -> Option<Element<'_, Msg>> {
    use super::start::{badge, model_name, paren, provider};
    let p_col = pal();
    let hd = |t: &'static str| container(text(t).size(11.5).font(BOLD).color(p_col.muted2)).padding([6, 10]);
    let mut c = column![hd("AI viết slide trong app")].spacing(2);
    for x in &a.ai.accounts {
        let id = x["id"].as_str().unwrap_or("").to_string();
        let p = x["provider"].as_str().unwrap_or("");
        let on = x["status"]["loggedIn"].as_bool().unwrap_or(false);
        let pending = x["status"]["pending"].as_bool().unwrap_or(false);
        let label = x["label"].as_str().unwrap_or("");
        let model = x["model"].as_str().filter(|m| !m.is_empty()).map(|m| format!("Mô hình {}", model_name(m))).unwrap_or_else(|| "Mô hình mặc định".into());
        let desc = [Some(model), paren(label).map(str::to_string)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let (st, col) = if on { ("Sẵn sàng", p_col.ok) } else if pending { ("Đang kiểm tra", p_col.muted2) } else { ("Chưa kết nối", p_col.danger) };
        let chosen = id == a.ai.account && !a.gm.selected;
        let r = row![
            badge(p),
            column![text(provider(p).0).size(14).font(SEMI).color(p_col.ink), text(desc).size(12).color(p_col.muted2)].width(Length::Fill),
            text(st).size(11.5).color(col),
            container(if chosen { Element::from(icon(ic::CHECK, 15.0, p_col.acc)) } else { Space::new().into() }).width(18),
        ].spacing(10).align_y(Alignment::Center);
        let m = if !on && !pending { Msg::Ac(crate::app::Ac::Open) } else { Msg::AiAccount(id) };
        c = c.push(button(r).width(Length::Fill).padding([7, 10]).style(menu_item).on_press(m));
    }
    c = c.push(hd("Tạo trên dịch vụ ngoài"));
    let (st, col) = if a.gm.has_key { ("Sẵn sàng", p_col.ok) } else { ("Cần khoá API", p_col.danger) };
    c = c.push(button(row![
        badge("gamma"),
        column![text("Gamma").size(14).font(SEMI).color(p_col.ink), text("gamma.app · PowerPoint/PDF").size(12).color(p_col.muted2)].width(Length::Fill),
        text(st).size(11.5).color(col),
        container(if a.gm.selected { Element::from(icon(ic::CHECK, 15.0, p_col.acc)) } else { Space::new().into() }).width(18),
    ].spacing(10).align_y(Alignment::Center)).width(Length::Fill).padding([7, 10]).style(menu_item).on_press(Msg::Gm(crate::app::Gm::Select(true))));
    c = c.push(sep()).push(item(Some(ic::AIGEAR), "Cài đặt AI, mô hình mặc định…", None, Msg::Ac(crate::app::Ac::Open)));
    let avail = a.size.width - a.rail_w;
    let rail_off = if a.rail_right { 0.0 } else { a.rail_w };
    let left = rail_off + ((avail - 820.0) / 2.0).max(24.0) + 8.0 + 112.0;
    let top = HEADER + 56.0 + 38.0 + 24.0 + 8.0 + 92.0 + 6.0 + 40.0 + if a.error.is_some() { 60.0 } else { 0.0 };
    let boxed = container(scrollable_opt(c)).width(370).padding(6).style(pop(p_col.surface, p_col.line));
    let layer = column![Space::new().height(top), row![Space::new().width(left.min(a.size.width - 382.0).max(8.0)), boxed]];
    Some(stack![mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill)).on_press(Msg::Menu(None)), layer].into())
}

fn scrollable_opt<'a>(c: Column<'a, Msg>) -> Element<'a, Msg> {
    iced::widget::scrollable(c).height(Length::Shrink).into()
}

/// Thông báo ngắn dưới đáy.
pub fn toast_layer(a: &App) -> Option<Element<'_, Msg>> {
    let (t, _) = a.toast.as_ref()?;
    Some(container(container(text(t.clone()).size(13)).padding([9, 16]).style(tip_box()))
        .width(Length::Fill).height(Length::Fill).align_x(Alignment::Center).align_y(Alignment::End).padding(28).into())
}

/// Bảng tiến độ xuất file, góc phải dưới (export.js `.xp`).
pub fn export_layer(a: &App) -> Option<Element<'_, Msg>> {
    let p = pal();
    let x = a.export.as_ref()?;
    let act = |t: &'static str, m: Msg| button(text(t).size(13.5).font(MEDIUM)).padding([6, 13]).on_press(m)
        .style(|_, s| {
            let pp = pal();
            button::Style { background: Some(if matches!(s, button::Status::Hovered | button::Status::Pressed) { pp.line } else { pp.hov }.into()), text_color: pp.ink, border: iced::border::rounded(999), ..Default::default() }
        });
    let acts: Element<Msg> = match &x.state {
        XState::Running => row![act("Dừng", Msg::ExportStop)].into(),
        XState::Failed => row![act("Thử lại", Msg::Export(x.kind)), act("Đóng", Msg::ExportClose)].spacing(6).into(),
        XState::Done(path) => row![act("Mở thư mục", Msg::ExportShow(path.clone())), act("Đóng", Msg::ExportClose)].spacing(6).into(),
    };
    let mut c = column![text(x.text.clone()).size(14).color(p.ink)].spacing(10);
    if let Some(part) = x.part {
        c = c.push(iced::widget::progress_bar(0.0..=1.0, part).girth(5).style(|_| {
            let pp = pal();
            iced::widget::progress_bar::Style { background: pp.hov.into(), bar: pp.acc.into(), border: iced::border::rounded(3) }
        }));
    }
    c = c.push(container(acts).width(Length::Fill).align_x(Alignment::End));
    let card = container(c).width(320).padding([14, 16]).style(pop(p.surface, p.hair));
    Some(container(card).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).align_y(Alignment::End).padding(Padding { right: 18.0, bottom: 44.0, top: 0.0, left: 0.0 }).into())
}
