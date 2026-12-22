//! Màu, cỡ, 5 theme sáng/tối (paper, ocean, emerald, midnight, sunset) và kiểu nút
//! lấy theo CSS của bản Electron (`app.css`, `header.css`, `home.css`, `presenter.css`).

use iced::widget::{button, container, overlay, svg, text_editor, text_input};
use iced::{border, Background, Border, Color, Font, Shadow, Theme, Vector};
use std::sync::atomic::{AtomicU8, Ordering};

pub const fn rgb(hex: u32) -> Color { Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8) }
pub const fn rgba(hex: u32, a: f32) -> Color { let c = rgb(hex); Color { a, ..c } }

// ── 5 theme sáng/tối (đồng bộ với src/ui/app.css & theme.js) ──
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeId {
    #[default]
    Paper,
    Ocean,
    Emerald,
    Midnight,
    Sunset,
}

impl ThemeId {
    pub const ALL: [ThemeId; 5] = [ThemeId::Paper, ThemeId::Ocean, ThemeId::Emerald, ThemeId::Midnight, ThemeId::Sunset];

    pub fn id(self) -> &'static str {
        match self {
            ThemeId::Paper => "paper",
            ThemeId::Ocean => "ocean",
            ThemeId::Emerald => "emerald",
            ThemeId::Midnight => "midnight",
            ThemeId::Sunset => "sunset",
        }
    }

    pub fn from_id(s: &str) -> Self {
        match s {
            "ocean" => ThemeId::Ocean,
            "emerald" => ThemeId::Emerald,
            "midnight" => ThemeId::Midnight,
            "sunset" => ThemeId::Sunset,
            _ => ThemeId::Paper,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            ThemeId::Paper => 0,
            ThemeId::Ocean => 1,
            ThemeId::Emerald => 2,
            ThemeId::Midnight => 3,
            ThemeId::Sunset => 4,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => ThemeId::Ocean,
            2 => ThemeId::Emerald,
            3 => ThemeId::Midnight,
            4 => ThemeId::Sunset,
            _ => ThemeId::Paper,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    #[allow(dead_code)]
    pub id: ThemeId,
    pub name: &'static str,
    pub desc: &'static str,
    pub dark: bool,
    pub acc: Color,
    pub acc2: Color,
    pub acc_soft: Color,
    pub bg: Color,
    pub card: Color,
    pub surface: Color,
    pub surface2: Color,
    pub stage: Color,
    pub tray: Color,
    pub tray_line: Color,
    pub hair: Color,
    pub line: Color,
    pub line2: Color,
    pub hov: Color,
    pub ink: Color,
    pub ico: Color,
    pub muted: Color,
    pub muted2: Color,
    pub sel: Color,
    pub blue: Color,
    pub blue_soft: Color,
    pub danger: Color,
    pub danger_bg: Color,
    pub danger_line: Color,
    pub ok: Color,
    pub ok_bg: Color,
    pub ok_line: Color,
    pub sw_bg: Color,
    pub sw_acc: Color,
}

pub const fn palette(id: ThemeId) -> Palette {
    match id {
        ThemeId::Paper => Palette {
            id,
            name: "Sáng ấm",
            desc: "Tinh tế · Cam san hô",
            dark: false,
            acc: rgb(0xc43e1c),
            acc2: rgb(0xd9532f),
            acc_soft: rgb(0xfdf0ec),
            bg: rgb(0xfbfaf9),
            card: rgb(0xffffff),
            surface: rgb(0xffffff),
            surface2: rgb(0xfaf9f8),
            stage: rgb(0xeceef1),
            tray: rgb(0xe3e6ea),
            tray_line: rgb(0xd7dbe0),
            hair: rgb(0xededed),
            line: rgb(0xe6e5e4),
            line2: rgb(0xd2d1d0),
            hov: rgb(0xf1f1f2),
            ink: rgb(0x17191e),
            ico: rgb(0x5f646d),
            muted: rgb(0x5a5f69),
            muted2: rgb(0x7c828d),
            sel: rgba(0xc43e1c, 0.10),
            blue: rgb(0x2563eb),
            blue_soft: rgb(0xeef3fe),
            danger: rgb(0xb3261e),
            danger_bg: rgb(0xfde7e9),
            danger_line: rgb(0xf5c2c0),
            ok: rgb(0x15803d),
            ok_bg: rgb(0xe7f4ea),
            ok_line: rgb(0xbfe3d4),
            sw_bg: rgb(0xfffaf7),
            sw_acc: rgb(0xc43e1c),
        },
        ThemeId::Ocean => Palette {
            id,
            name: "Biển xanh",
            desc: "Trong trẻo · Xanh lam",
            dark: false,
            acc: rgb(0x1e5fe0),
            acc2: rgb(0x3b7cff),
            acc_soft: rgb(0xeaf2ff),
            bg: rgb(0xf6f9ff),
            card: rgb(0xffffff),
            surface: rgb(0xffffff),
            surface2: rgb(0xf2f6fc),
            stage: rgb(0xe6edf7),
            tray: rgb(0xdde6f3),
            tray_line: rgb(0xc7d4e8),
            hair: rgb(0xdde6f3),
            line: rgb(0xdde6f3),
            line2: rgb(0xc7d4e8),
            hov: rgb(0xedf2fa),
            ink: rgb(0x121b2d),
            ico: rgb(0x4c5c75),
            muted: rgb(0x4c5c75),
            muted2: rgb(0x71829c),
            sel: rgba(0x1e5fe0, 0.10),
            blue: rgb(0x1e5fe0),
            blue_soft: rgb(0xeaf2ff),
            danger: rgb(0xb3261e),
            danger_bg: rgb(0xfde7e9),
            danger_line: rgb(0xf5c2c0),
            ok: rgb(0x15803d),
            ok_bg: rgb(0xe7f4ea),
            ok_line: rgb(0xbfe3d4),
            sw_bg: rgb(0xf2f7ff),
            sw_acc: rgb(0x1e5fe0),
        },
        ThemeId::Emerald => Palette {
            id,
            name: "Rừng xanh",
            desc: "Tươi mát · Ngọc lục bảo",
            dark: false,
            acc: rgb(0x0f7a5a),
            acc2: rgb(0x149970),
            acc_soft: rgb(0xe7f6f0),
            bg: rgb(0xf6fbf8),
            card: rgb(0xffffff),
            surface: rgb(0xffffff),
            surface2: rgb(0xf2f8f5),
            stage: rgb(0xe4efe9),
            tray: rgb(0xdcebe3),
            tray_line: rgb(0xc5dbd0),
            hair: rgb(0xdcebe3),
            line: rgb(0xdcebe3),
            line2: rgb(0xc5dbd0),
            hov: rgb(0xeaf3ee),
            ink: rgb(0x10231b),
            ico: rgb(0x496357),
            muted: rgb(0x496357),
            muted2: rgb(0x6e887c),
            sel: rgba(0x0f7a5a, 0.10),
            blue: rgb(0x0f7a5a),
            blue_soft: rgb(0xe7f6f0),
            danger: rgb(0xb3261e),
            danger_bg: rgb(0xfde7e9),
            danger_line: rgb(0xf5c2c0),
            ok: rgb(0x0f7a5a),
            ok_bg: rgb(0xe7f4ea),
            ok_line: rgb(0xbfe3d4),
            sw_bg: rgb(0xf2faf6),
            sw_acc: rgb(0x0f7a5a),
        },
        ThemeId::Midnight => Palette {
            id,
            name: "Đêm sâu",
            desc: "Tối hiện đại · Đêm mượt",
            dark: true,
            acc: rgb(0xff6b4a),
            acc2: rgb(0xff8266),
            acc_soft: rgba(0xff6b4a, 0.18),
            bg: rgb(0x0d1017),
            card: rgb(0x141822),
            surface: rgb(0x181d29),
            surface2: rgb(0x1e2433),
            stage: rgb(0x0b0e14),
            tray: rgb(0x181d29),
            tray_line: rgb(0x272e3f),
            hair: rgb(0x272e3f),
            line: rgb(0x272e3f),
            line2: rgb(0x363f56),
            hov: rgb(0x222938),
            ink: rgb(0xedf1f8),
            ico: rgb(0x9ea8bc),
            muted: rgb(0x9ea8bc),
            muted2: rgb(0x748099),
            sel: rgba(0x60a5fa, 0.18),
            blue: rgb(0x60a5fa),
            blue_soft: rgba(0x60a5fa, 0.16),
            danger: rgb(0xf87171),
            danger_bg: rgba(0xef4444, 0.16),
            danger_line: rgba(0xf87171, 0.34),
            ok: rgb(0x34d399),
            ok_bg: rgba(0x10b981, 0.16),
            ok_line: rgba(0x34d399, 0.32),
            sw_bg: rgb(0x121621),
            sw_acc: rgb(0xff6b4a),
        },
        ThemeId::Sunset => Palette {
            id,
            name: "Hoàng hôn",
            desc: "Tối trầm ấm · Tím hồng",
            dark: true,
            acc: rgb(0xf05d7b),
            acc2: rgb(0xff7894),
            acc_soft: rgba(0xf05d7b, 0.18),
            bg: rgb(0x120d1a),
            card: rgb(0x1a1326),
            surface: rgb(0x1f172e),
            surface2: rgb(0x271d38),
            stage: rgb(0x0e0a15),
            tray: rgb(0x1f172e),
            tray_line: rgb(0x312546),
            hair: rgb(0x312546),
            line: rgb(0x312546),
            line2: rgb(0x443461),
            hov: rgb(0x2a203c),
            ink: rgb(0xf5effa),
            ico: rgb(0xb3a5c7),
            muted: rgb(0xb3a5c7),
            muted2: rgb(0x86779d),
            sel: rgba(0xc084fc, 0.18),
            blue: rgb(0xc084fc),
            blue_soft: rgba(0xc084fc, 0.16),
            danger: rgb(0xfb7185),
            danger_bg: rgba(0xf43f5e, 0.18),
            danger_line: rgba(0xfb7185, 0.34),
            ok: rgb(0x34d399),
            ok_bg: rgba(0x10b981, 0.16),
            ok_line: rgba(0x34d399, 0.32),
            sw_bg: rgb(0x161121),
            sw_acc: rgb(0xf05d7b),
        },
    }
}

static ACTIVE_THEME: AtomicU8 = AtomicU8::new(0);

pub fn set_theme(id: ThemeId) {
    ACTIVE_THEME.store(id.as_u8(), Ordering::Relaxed);
}

pub fn current_theme() -> ThemeId {
    ThemeId::from_u8(ACTIVE_THEME.load(Ordering::Relaxed))
}

pub fn pal() -> Palette {
    palette(current_theme())
}

// ── giữ hằng mặc định cho màn người trình bày / đối chiếu ──
pub const BLUE: Color = rgb(0x2563eb);

// ── màn người trình bày (presenter.css — luôn giữ nền tối) ──
pub const P_BG: Color = rgb(0x1b1b1b);
pub const P_BAR: Color = rgb(0x202020);
pub const P_PANEL: Color = rgb(0x242424);
pub const P_PANEL2: Color = rgb(0x2d2d2d);
pub const P_LINE: Color = rgb(0x363636);
pub const P_LINE2: Color = rgb(0x444444);
pub const P_TXT: Color = rgb(0xececec);
pub const P_MUT: Color = rgb(0x9b9b9b);
pub const P_ACC2: Color = rgb(0x6b9bff);
pub const P_OK: Color = rgb(0x4caf7d);
pub const P_POP: Color = rgb(0x2a2a2a);

/// Phông giao diện: Noto Sans (OFL), nhúng sẵn các độ đậm để chữ nửa đậm không rơi sang phông khác.
pub const UI: Font = Font::with_name("Noto Sans");
pub const BOLD: Font = Font { weight: iced::font::Weight::Bold, ..UI };
pub const SEMI: Font = Font { weight: iced::font::Weight::Semibold, ..UI };
pub const MEDIUM: Font = Font { weight: iced::font::Weight::Medium, ..UI };
pub const ITALIC: Font = Font { style: iced::font::Style::Italic, ..UI };
pub const FONTS: [&[u8]; 5] = [
    include_bytes!("../../assets/fonts/NotoSans-Regular.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-Italic.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-Medium.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/NotoSans-Bold.ttf"),
];

pub fn fill(c: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style { background: Some(Background::Color(c)), ..Default::default() }
}
pub fn panel(bg: Color, radius: f32, line: Option<Color>) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border { radius: radius.into(), width: if line.is_some() { 1.0 } else { 0.0 }, color: line.unwrap_or(Color::TRANSPARENT) },
        ..Default::default()
    }
}
/// Hộp nổi (menu, popup): bo 12, viền mảnh, bóng đổ.
pub fn pop(bg: Color, line: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border { radius: 12.0.into(), width: 1.0, color: line },
        shadow: Shadow { color: rgba(0x101828, if pal().dark { 0.45 } else { 0.16 }), offset: Vector::new(0.0, 12.0), blur_radius: 32.0 },
        ..Default::default()
    }
}
pub fn card() -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let p = pal();
        container::Style {
            background: Some(Background::Color(p.surface)),
            border: Border { radius: 20.0.into(), width: 1.0, color: p.line },
            shadow: Shadow { color: rgba(0x000000, if p.dark { 0.35 } else { 0.06 }), offset: Vector::new(0.0, 8.0), blur_radius: 28.0 },
            ..Default::default()
        }
    }
}

fn hovered(s: button::Status) -> bool { matches!(s, button::Status::Hovered | button::Status::Pressed) }

/// Nút biểu tượng / chữ phẳng theo theme hiện tại.
pub fn flat(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style { background: hovered(s).then_some(Background::Color(p.hov)), text_color: p.ink, border: border::rounded(8), ..Default::default() }
}
/// Như `flat` nhưng chữ/icon màu phụ, đậm lên khi rê.
pub fn flat_muted(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style { background: hovered(s).then_some(Background::Color(p.hov)), text_color: if hovered(s) { p.ink } else { p.ico }, border: border::rounded(8), ..Default::default() }
}
/// Mục đang chọn trên rail / header.
pub fn rail_on(_t: &Theme, _s: button::Status) -> button::Style {
    let p = pal();
    button::Style { background: Some(Background::Color(p.sel)), text_color: p.ink, border: border::rounded(8), ..Default::default() }
}
/// Nút viền mảnh ("Trình chiếu").
pub fn outline(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style {
        background: Some(Background::Color(if hovered(s) { p.hov } else { p.surface })),
        text_color: p.ink,
        border: Border { color: p.line2, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}
/// Nút chính theo màu accent của theme, bo tròn hẳn ("Tạo slide").
pub fn ink_pill(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    let off = matches!(s, button::Status::Disabled);
    button::Style {
        background: Some(Background::Color(if off { p.line2 } else if hovered(s) { p.acc2 } else { p.acc })),
        text_color: Color::WHITE,
        border: border::rounded(999),
        ..Default::default()
    }
}
/// Nút nhỏ có viền ("Tải về", "Chỉnh sửa").
pub fn small(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style {
        background: Some(Background::Color(if hovered(s) { p.hov } else { p.surface })),
        text_color: p.ink,
        border: Border { color: p.line2, width: 1.0, radius: 8.0.into() },
        ..Default::default()
    }
}
/// Hàng trong menu thả xuống.
pub fn menu_item(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style { background: hovered(s).then_some(Background::Color(p.hov)), text_color: p.ink, border: border::rounded(8), ..Default::default() }
}
/// Hàng danh sách bộ slide.
pub fn row_item(_t: &Theme, s: button::Status) -> button::Style {
    let p = pal();
    button::Style { background: Some(Background::Color(if hovered(s) { p.surface2 } else { p.surface })), text_color: p.ink, ..Default::default() }
}
/// Ô ảnh thu nhỏ: viền màu nhấn khi chọn.
pub fn thumb(sel: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, s| {
        let p = pal();
        button::Style {
            background: Some(Background::Color(p.surface)),
            border: Border { color: if sel { p.acc } else if hovered(s) { p.line2 } else { p.line }, width: if sel { 2.0 } else { 1.0 }, radius: 4.0.into() },
            ..Default::default()
        }
    }
}

// ── nút trên nền tối (presenter.css) ──
/// `.ib`: nút nhỏ xám
pub fn p_ib(_t: &Theme, s: button::Status) -> button::Style {
    button::Style { background: hovered(s).then_some(Background::Color(P_PANEL2)), text_color: if hovered(s) { P_TXT } else { P_MUT }, border: border::rounded(7), ..Default::default() }
}
/// `.tb`: nút có viền
pub fn p_tb(_t: &Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(if hovered(s) { P_PANEL2 } else { P_PANEL })),
        text_color: P_TXT, border: Border { color: P_LINE2, width: 1.0, radius: 7.0.into() }, ..Default::default()
    }
}
/// `.tb.end`: "Kết thúc trình chiếu"
pub fn p_end(_t: &Theme, s: button::Status) -> button::Style {
    button::Style { background: Some(Background::Color(if hovered(s) { P_ACC2 } else { BLUE })), text_color: Color::WHITE, border: border::rounded(7), ..Default::default() }
}
/// `.tool` (bật = nền xanh)
pub fn p_tool(on: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, s| button::Style {
        background: if on { Some(Background::Color(BLUE)) } else { hovered(s).then_some(Background::Color(P_PANEL2)) },
        text_color: if on || hovered(s) { Color::WHITE } else { rgb(0xcfcfcf) }, border: border::rounded(7), ..Default::default()
    }
}
/// `.navb`: nút tròn ‹ ›
pub fn p_nav(_t: &Theme, s: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(if hovered(s) { BLUE } else { P_PANEL })),
        text_color: if hovered(s) { Color::WHITE } else { P_TXT },
        border: Border { color: if hovered(s) { BLUE } else { P_LINE2 }, width: 1.0, radius: 20.0.into() }, ..Default::default()
    }
}
/// `.pop .it`: hàng trong popup tối
pub fn p_item(_t: &Theme, s: button::Status) -> button::Style {
    button::Style { background: hovered(s).then_some(Background::Color(rgb(0x383838))), text_color: P_TXT, border: border::rounded(7), ..Default::default() }
}
/// Nút xanh đặc nhỏ (Đặt, Mở bình chọn…)
pub fn p_pri(_t: &Theme, s: button::Status) -> button::Style {
    button::Style { background: Some(Background::Color(if hovered(s) { P_ACC2 } else { BLUE })), text_color: Color::WHITE, border: border::rounded(6), ..Default::default() }
}
/// ô ảnh thu nhỏ ở dải dưới / lưới (tối)
pub fn p_thumb(cur: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, s| button::Style {
        background: Some(Background::Color(rgb(0x111111))),
        border: Border { color: if cur { BLUE } else if hovered(s) { rgb(0x777777) } else { Color::TRANSPARENT }, width: 2.0, radius: 6.0.into() },
        ..Default::default()
    }
}

pub fn p_input(_t: &Theme, _s: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(P_BG), border: Border { color: P_LINE2, width: 1.0, radius: 6.0.into() },
        icon: P_MUT, placeholder: rgb(0x777777), value: P_TXT, selection: rgba(0x2563eb, 0.5),
    }
}
pub fn input(_t: &Theme, s: text_input::Status) -> text_input::Style {
    let p = pal();
    let focus = matches!(s, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(p.surface2),
        border: Border { color: if focus { p.acc } else { p.line2 }, width: 1.0, radius: 8.0.into() },
        icon: p.ico,
        placeholder: p.muted2,
        value: p.ink,
        selection: p.sel,
    }
}
pub fn editor_plain(_t: &Theme, _s: text_editor::Status) -> text_editor::Style {
    let p = pal();
    text_editor::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border { width: 0.0, ..Default::default() },
        placeholder: p.muted2,
        value: p.ink,
        selection: p.sel,
    }
}

/// Tooltip sáng/tối tương phản cao theo theme.
pub fn tip_box() -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let p = pal();
        container::Style {
            background: Some(Background::Color(if p.dark { rgb(0x2c3242) } else { rgb(0x17191e) })),
            text_color: Some(Color::WHITE),
            border: Border { radius: 6.0.into(), width: if p.dark { 1.0 } else { 0.0 }, color: p.line2 },
            ..Default::default()
        }
    }
}

/// Kiểu menu thả xuống của `pick_list` đồng bộ 5 theme sáng/tối, bo góc mềm và có bóng.
pub fn menu_style(_t: &Theme) -> overlay::menu::Style {
    let p = pal();
    overlay::menu::Style {
        background: Background::Color(p.surface),
        border: Border { color: p.line2, width: 1.0, radius: 10.0.into() },
        text_color: p.ink,
        selected_text_color: p.acc,
        selected_background: Background::Color(p.acc_soft),
        shadow: Shadow {
            color: rgba(0x000000, if p.dark { 0.42 } else { 0.14 }),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
    }
}

/// Biểu tượng SVG tô màu `c`, cỡ `size`.
pub fn icon<'a>(src: &'static str, size: f32, c: Color) -> iced::widget::Svg<'a> {
    svg(svg::Handle::from_memory(src.as_bytes())).width(size).height(size).style(move |_, _| svg::Style { color: Some(c) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_roundtrip_and_dark_flags() {
        assert_eq!(ThemeId::ALL.len(), 5);
        for t in ThemeId::ALL {
            assert_eq!(ThemeId::from_id(t.id()), t);
            let p = palette(t);
            assert_eq!(p.id, t);
            assert!(!p.name.is_empty() && !p.desc.is_empty());
        }
        assert_eq!(ThemeId::from_id("unknown"), ThemeId::Paper);
        assert!(!palette(ThemeId::Paper).dark);
        assert!(palette(ThemeId::Midnight).dark);
        assert!(palette(ThemeId::Sunset).dark);
    }
}
