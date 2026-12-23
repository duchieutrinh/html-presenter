//! OpenDeck (bản Rust): mở bộ slide HTML, xem ghi chú, trình chiếu hai màn hình.
//! Giao diện gốc bằng Iced; slide hiển thị trong webview của hệ điều hành (wry).
#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

mod aictl;
mod app;
mod collabctl;
mod i18nctl;
mod jobs;
mod layout;
mod library;
mod monitors;
mod prefs;
mod remotectl;
mod ui;
mod web;

use app::App;

fn theme(_: &App, _: iced::window::Id) -> iced::Theme {
    let p = ui::style::pal();
    iced::Theme::custom("OpenDeck", iced::theme::Palette {
        background: p.card,
        text: p.ink,
        primary: p.acc,
        success: p.ok,
        warning: ui::style::rgb(0xf5a623),
        danger: p.danger,
    })
}

fn title(a: &App, id: iced::window::Id) -> String {
    if a.showing.as_ref().is_some_and(|s| s.audience == id) { return "OpenDeck — Màn chiếu".into() }
    match &a.deck { Some(d) if !d.title.is_empty() => format!("{} — OpenDeck", d.title), _ => "OpenDeck".into() }
}

fn main() -> iced::Result {
    // Trên Windows, wgpu (DX12) dễ xung đột DirectComposition/WS_CHILD với WebView2 con,
    // gây kẹt khung hình cũ, vùng đen chữ L và cắt popup trên màn người trình bày.
    // Mặc định dùng tiny-skia (softbuffer) ổn định; vẫn ghi đè được qua biến môi trường ICED_BACKEND=wgpu.
    #[cfg(target_os = "windows")]
    if std::env::var_os("ICED_BACKEND").is_none() {
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }
    let mut d = iced::daemon(App::boot, App::update, ui::view).default_font(ui::style::UI);
    for f in ui::style::FONTS { d = d.font(f); }
    d.title(title)
        .theme(theme)
        .subscription(App::subscription)
        .run()
}
