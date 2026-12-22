//! Trang chủ / thư viện Slides / Videos (home.html: #start, #lib-videos).

use super::icons as ic;
use super::style::*;
use crate::app::{App, Msg, Page};
use crate::library::{when, DeckItem, VideoItem};
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, stack, text, text_editor, Column, Row, Space};
use iced::{Alignment, Element, Length};

const SPEC: &str = r#"{
  "title": "Tên bài trình bày",
  "size": [1920, 1080],
  "slides": [
    { "file": "slides/01-bia.html", "title": "Trang bìa",
      "notes": "Ghi chú người nói…" },
    "slides/02-noi-dung.html"
  ]
}"#;

pub fn view(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let inner: Element<Msg> = match a.page {
        Page::Videos => videos(a),
        _ => slides(a),
    };
    let maxw = if a.page == Page::Videos { 960.0 } else { 820.0 };
    container(scrollable(container(container(inner).max_width(maxw)).center_x(Length::Fill).padding([56, 24])).height(Length::Fill))
        .width(Length::Fill).height(Length::Fill).style(fill(p.bg)).into()
}

/// Màu và tên của từng nhà cung cấp (ai-home.js PV).
pub fn provider(p: &str) -> (&'static str, iced::Color) {
    match p {
        "claude" => ("Claude", rgb(0xd97757)),
        "codex" => ("ChatGPT", rgb(0x10a37f)),
        "gemini" => ("Gemini", rgb(0x4285f4)),
        "openai" => ("OpenAI / API", rgb(0x0ea5e9)),
        "ollama" => ("Ollama / Offline", rgb(0x475569)),
        "anthropic" => ("Claude API", rgb(0xc26a4a)),
        "gamma" => ("Gamma", rgb(0x7c3aed)),
        _ => ("AI", rgb(0x888888)),
    }
}

pub fn model_name(m: &str) -> String {
    match m { "opus" => "Opus".into(), "sonnet" => "Sonnet".into(), "haiku" => "Haiku".into(), _ => m.to_string() }
}

/// Phần trong ngoặc của nhãn tài khoản, vd "Claude (máy này)" → "máy này".
pub fn paren(label: &str) -> Option<&str> {
    let a = label.find('(')?;
    let b = label[a..].find(')')? + a;
    Some(&label[a + 1..b])
}

pub fn badge<'a>(p: &str) -> Element<'a, Msg> {
    let (n, c) = provider(p);
    container(text(n.chars().next().unwrap_or('?').to_string()).size(11).font(BOLD).color(iced::Color::WHITE)).center(18).style(panel(c, 5.0, None)).into()
}

fn ai_picker(a: &App) -> Element<'_, Msg> {
    let pl = pal();
    if a.gm.selected {
        let r = row![badge("gamma"), text("Gamma").size(14).font(SEMI).color(if a.gm.has_key { pl.ink } else { pl.muted }), text("gamma.app").size(12).color(pl.muted2), icon(ic::CHEV, 14.0, pl.ico)].spacing(6).align_y(Alignment::Center);
        return button(r).padding([6, 10]).style(flat).on_press(Msg::Menu(Some(crate::app::Menu::Ai))).into();
    }
    let cur = a.ai.accounts.iter().find(|x| x["id"].as_str() == Some(a.ai.account.as_str()));
    let (p, sub, on) = match cur {
        Some(x) => {
            let p = x["provider"].as_str().unwrap_or("");
            let sub = x["model"].as_str().filter(|m| !m.is_empty()).map(model_name)
                .or_else(|| paren(x["label"].as_str().unwrap_or("")).map(str::to_string)).unwrap_or_default();
            (p.to_string(), sub, x["status"]["loggedIn"].as_bool().unwrap_or(false))
        }
        None => ("claude".to_string(), String::new(), false),
    };
    let name = provider(&p).0;
    let mut r = row![badge(&p), text(name).size(14).font(SEMI).color(if on { pl.ink } else { pl.muted })].spacing(6).align_y(Alignment::Center);
    if !sub.is_empty() { r = r.push(text(sub).size(12).color(pl.muted2)) }
    r = r.push(icon(ic::CHEV, 14.0, pl.ico));
    button(r).padding([6, 10]).style(flat).on_press(Msg::Menu(Some(crate::app::Menu::Ai))).into()
}

fn ai_box(a: &App) -> Element<'_, Msg> {
    let pl = pal();
    let editor = text_editor(&a.ai_text)
        .placeholder("Vd: Làm 10 slide giới thiệu ứng dụng ghi chú cuộc họp cho ban giám đốc, tông xanh đậm, giọng trang trọng")
        .on_action(Msg::AiEdit).size(15.5).padding([12, 14]).height(92).style(editor_plain);
    let mut files = Row::new().spacing(6);
    for (i, f) in a.ai_files.iter().enumerate() {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        files = files.push(container(row![text(name).size(12).color(pl.ink), button(text("×").size(12).color(pl.muted)).padding([0, 4]).style(flat).on_press(Msg::AiUnattach(i))].spacing(4).align_y(Alignment::Center))
            .padding([3, 8]).style(panel(pl.hov, 999.0, Some(pl.line))));
    }
    let picker = ai_picker(a);
    let busy = a.gm.selected && a.gm.busy;
    let go = button(text(if busy { "Gamma đang tạo…" } else { "Tạo slide" }).size(14).font(SEMI)).padding([8, 18]).style(ink_pill);
    let go = if busy { go } else { go.on_press(Msg::AiGo) };
    let mut bar = row![].spacing(6).align_y(Alignment::Center);
    if !a.gm.selected {
        bar = bar.push(button(row![icon(ic::AICLIP, 16.0, pl.ico), text("Đính kèm").size(14).color(pl.ico)].spacing(7).align_y(Alignment::Center)).padding([8, 12]).style(flat_muted).on_press(Msg::AiAttach));
    }
    let bar = bar.push(picker).push(Space::new().width(Length::Fill)).push(go);
    let mut col = column![editor];
    if !a.ai_files.is_empty() && !a.gm.selected { col = col.push(container(files).padding([0, 8])); }
    let boxed: Element<Msg> = container(col.push(bar).spacing(6)).padding(8).style(card()).into();
    let mut out = column![boxed].spacing(14);
    if let Some(e) = &a.ai.home_err {
        out = out.push(container(text(e.clone()).size(13.5).color(pl.danger)).padding([9, 12]).width(Length::Fill).style(panel(pl.danger_bg, 9.0, Some(pl.danger_line))));
    }
    if let (true, Some(j)) = (a.gm.selected, &a.gm.job) { out = out.push(gamma_job(j)) }
    out.into()
}

/// Kết quả một lần tạo bằng Gamma (.gmOut).
fn gamma_job(j: &gamma::JobView) -> Element<'_, Msg> {
    use crate::app::Gm;
    let pl = pal();
    let (bg, line) = match j.status.as_str() {
        "done" => (pl.ok_bg, pl.ok_line),
        "failed" => (pl.danger_bg, pl.danger_line),
        _ => (pl.surface2, pl.line),
    };
    let head = row![text(j.title.clone()).size(15).font(BOLD).color(pl.ink), text(crate::app::gammactl_status(j)).size(13).color(pl.muted)].spacing(12).align_y(Alignment::End);
    let mut acts = Row::new().spacing(8).align_y(Alignment::Center);
    if j.status == "failed" { acts = acts.push(text(j.error.clone()).size(13.5).color(pl.danger)) }
    if !j.gamma_url.is_empty() { acts = acts.push(button(text("Mở trên Gamma").size(13.5).font(SEMI)).padding([6, 12]).style(ink_pill).on_press(Msg::Gm(Gm::Open(j.gamma_url.clone())))) }
    if !j.file.is_empty() {
        let kind = if j.file.ends_with(".pdf") { "PDF" } else { "PowerPoint" };
        acts = acts.push(button(text(format!("Mở {kind}")).size(13.5)).padding([6, 12]).style(small).on_press(Msg::Gm(Gm::OpenFile(j.file.clone()))));
        acts = acts.push(button(text("Hiện trong thư mục").size(13.5)).padding([6, 12]).style(small).on_press(Msg::Gm(Gm::Show(j.file.clone()))));
    }
    if j.status == "pending" { acts = acts.push(button(text("Huỷ theo dõi").size(13.5)).padding([6, 12]).style(small).on_press(Msg::Gm(Gm::Cancel(j.id.clone())))) }
    container(column![head, acts.wrap()].spacing(10)).padding([14, 16]).width(Length::Fill).style(panel(bg, 14.0, Some(line))).into()
}

fn deck_row<'a>(a: &'a App, d: &'a DeckItem) -> Element<'a, Msg> {
    let pl = pal();
    let badge = container(text(if d.zip { "ZIP" } else { "HTML" }).size(11).font(BOLD).color(pl.blue)).center_x(38).center_y(28).style(panel(pl.blue_soft, 4.0, None));
    let sub = if d.missing { "Không còn trên máy".to_string() } else if d.at > 0 { format!("Sửa lần cuối {}", when(d.at)) } else { String::new() };
    let asking = a.confirm_remove.as_ref() == Some(&d.path);
    let right: Element<Msg> = if asking {
        row![
            text(if d.own { "Chuyển vào thùng rác?" } else { "Bỏ khỏi danh sách?" }).size(13).color(pl.danger),
            button(text("Có").size(13)).padding([3, 10]).style(small).on_press(Msg::Remove(d.path.clone())),
            button(text("Không").size(13)).padding([3, 10]).style(small).on_press(Msg::AskRemove(None)),
        ].spacing(6).align_y(Alignment::Center).into()
    } else {
        row![
            text(format!("{} slide", d.count)).size(13).color(pl.muted2),
            if a.hover_deck.as_ref() == Some(&d.path) {
                Element::from(button(text("×").size(16).color(pl.muted2)).padding([2, 9]).style(flat).on_press(Msg::AskRemove(Some(d.path.clone()))))
            } else { Space::new().width(30).into() },
        ].spacing(8).align_y(Alignment::Center).into()
    };
    let body = row![
        badge,
        column![text(d.title.clone()).size(14).font(SEMI).color(if d.missing { pl.muted2 } else { pl.ink }), text(sub).size(12).color(pl.muted2)].spacing(2),
        Space::new().width(Length::Fill),
        right,
    ].spacing(14).align_y(Alignment::Center);
    let b = button(body).width(Length::Fill).padding([12, 16]).style(row_item);
    let b: Element<Msg> = if d.missing { b.into() } else { b.on_press(Msg::Open(d.path.clone())).into() };
    mouse_area(b).on_enter(Msg::HoverDeck(Some(d.path.clone()))).on_exit(Msg::HoverDeck(None)).into()
}

fn slides(a: &App) -> Element<'_, Msg> {
    let pl = pal();
    let mut col = Column::new().spacing(0);
    if let Some(e) = &a.error {
        col = col.push(container(text(e.clone()).size(14).color(pl.danger)).padding(12).width(Length::Fill).style(panel(pl.danger_bg, 10.0, Some(pl.danger_line)))).push(Space::new().height(16));
    }
    col = col.push(container(text("Bạn muốn trình bày về điều gì?").size(28).font(SEMI).color(pl.ink)).center_x(Length::Fill)).push(Space::new().height(24));
    col = col.push(ai_box(a));
    col = col.push(container(row![
        icon(ic::BOPEN, 18.0, pl.ico),
        text("Kéo thả thư mục slide, .zip hoặc PowerPoint (.pptx, .ppt) vào đây").size(14).color(pl.ico),
        text("hoặc").size(14).color(pl.ico),
        button(text("chọn thư mục…").size(14).font(MEDIUM).color(pl.acc)).padding(0).style(|_, _| button::Style::default()).on_press(Msg::PickFolder),
        text("·").size(14).color(pl.muted2),
        button(text("chọn file (.zip/.pptx)…").size(14).font(MEDIUM).color(pl.acc)).padding(0).style(|_, _| button::Style::default()).on_press(Msg::PickFile),
    ].spacing(6).align_y(Alignment::Center).wrap()).center_x(Length::Fill).padding([20, 16]));

    // Tạo nhanh từ bộ mẫu chuẩn (0 token, không cần nhập prompt)
    let mut tpl_head = row![
        text("Tạo nhanh từ mẫu chuẩn (0 token)").size(14).font(SEMI).color(pl.ink),
        Space::new().width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if !a.vault.installed_kits.is_empty() {
        tpl_head = tpl_head.push(text("Áp màu:").size(12).color(pl.muted));
        let none_on = a.template_kit.is_none();
        tpl_head = tpl_head.push(
            button(text("Mặc định").size(11.5).font(if none_on { BOLD } else { MEDIUM }).color(if none_on { pl.acc } else { pl.muted }))
                .padding([3, 8])
                .style(if none_on { rail_on } else { outline })
                .on_press(Msg::PickTemplateKit(None)),
        );
        for k in a.vault.installed_kits.iter().take(4) {
            let on = a.template_kit.as_deref() == Some(k.manifest.id.as_str());
            let kid = k.manifest.id.clone();
            tpl_head = tpl_head.push(
                button(text(k.manifest.name.as_str()).size(11.5).font(if on { BOLD } else { MEDIUM }).color(if on { pl.acc } else { pl.muted }))
                    .padding([3, 8])
                    .style(if on { rail_on } else { outline })
                    .on_press(Msg::PickTemplateKit(Some(kid))),
            );
        }
    }
    let mut tpl_row = Row::new().spacing(8);
    for meta in deck::templates::TEMPLATES {
        let tid = meta.id.to_string();
        let acc = parse_hex(meta.accent_hex);
        let card = column![
            row![
                container(Space::new()).width(18).height(5).style(panel(acc, 3.0, None)),
                Space::new().width(Length::Fill),
                text(format!("{} slide", meta.slide_count)).size(10.5).color(pl.muted2),
            ]
            .align_y(Alignment::Center),
            text(meta.name).size(13).font(SEMI).color(pl.ink),
            text(meta.subtitle).size(11).color(pl.muted2).line_height(1.3),
        ]
        .spacing(5)
        .width(150);
        tpl_row = tpl_row.push(button(card).padding([10, 12]).style(small).on_press(Msg::NewFromTemplate(tid)));
    }
    col = col.push(tpl_head).push(Space::new().height(8)).push(tpl_row.wrap()).push(Space::new().height(20));

    col = col.push(text("Bộ slide của tôi").size(14).font(SEMI).color(pl.ink)).push(Space::new().height(10));
    if a.library.is_empty() {
        col = col.push(container(text("Chưa có bộ slide nào. Mở một gói slide hoặc nhờ AI tạo.").size(14).color(pl.muted2)).padding(16).width(Length::Fill).style(panel(pl.surface, 14.0, Some(pl.line))));
    } else {
        let mut list = Column::new();
        for (i, d) in a.library.iter().enumerate() {
            if i > 0 { list = list.push(container(Space::new()).height(1).width(Length::Fill).style(fill(pl.line))); }
            list = list.push(deck_row(a, d));
        }
        col = col.push(container(list).padding(1).clip(true).style(panel(pl.surface, 14.0, Some(pl.line))));
    }
    col = col.push(Space::new().height(18));
    col = col.push(button(row![text(if a.spec_open { "▾" } else { "▸" }).size(12).color(pl.ico), text("Chuẩn gói slide").size(14).color(pl.ico)].spacing(6)).padding(0).style(|_, _| button::Style::default()).on_press(Msg::SpecToggle));
    if a.spec_open {
        col = col.push(column![
            text("Một thư mục (hoặc file .zip) có deck.json ở gốc. Mỗi slide là một file HTML 1920×1080:").size(14).color(pl.muted),
            container(text(SPEC).size(13).font(iced::Font::MONOSPACE).color(pl.ink)).padding(12).width(Length::Fill).style(panel(pl.surface2, 10.0, Some(pl.line))),
            text("Có thể viết ghi chú ngay trong slide bằng <aside class=\"notes\">…</aside>. Phần này không hiện trên màn chiếu. Gói kiểu assets/config.js (window.SLIDES) cũng mở được.").size(14).color(pl.muted),
            text("Để hiệu ứng chạy đúng lúc slide xuất hiện, slide có thể gửi parent.postMessage({deck:'ready'},'*') khi đã tải xong và lắng nghe {deck:'play'} để bắt đầu hiệu ứng.").size(14).color(pl.muted),
        ].spacing(10).padding([10, 0]));
    }
    col.into()
}

fn parse_hex(raw: &str) -> iced::Color {
    let h = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (u8::from_str_radix(&h[0..2], 16), u8::from_str_radix(&h[2..4], 16), u8::from_str_radix(&h[4..6], 16)) {
            return iced::Color::from_rgb8(r, g, b);
        }
    }
    rgb(0xd35230)
}

fn duration(s: f64) -> String { let s = s.round() as u64; format!("{}:{:02}", s / 60, s % 60) }
fn mb(b: u64) -> String { format!("{:.1} MB", b as f64 / 1_048_576.0) }
fn date(ms: u64) -> String { let w = when(ms); let d = w.split(' ').nth(1).unwrap_or(""); let p: Vec<&str> = d.split('/').collect(); if p.len() == 3 { format!("{}/{}/20{}", p[0], p[1], p[2]) } else { d.to_string() } }

fn video_card<'a>(a: &'a App, v: &'a VideoItem, cw: f32) -> Element<'a, Msg> {
    let pl = pal();
    let ph = cw * 9.0 / 16.0;
    let poster: Element<Msg> = if v.has_poster {
        image(image::Handle::from_path(v.dir.join("poster.jpg"))).width(Length::Fill).height(ph).content_fit(iced::ContentFit::Cover).into()
    } else { container(Space::new()).width(Length::Fill).height(ph).style(fill(rgb(0x1f2937))).into() };
    let mut over = stack![poster];
    if v.status == "done" {
        over = over.push(container(container(text("▶").size(16).color(iced::Color::WHITE)).center(52).style(panel(rgba(0x000000, 0.45), 26.0, None))).center(Length::Fill));
        over = over.push(container(container(text(duration(v.duration)).size(12).font(SEMI).color(iced::Color::WHITE)).padding([2, 6]).style(panel(rgba(0x000000, 0.75), 4.0, None))).width(Length::Fill).height(172).align_x(Alignment::End).align_y(Alignment::End).padding(8));
    }
    let poster = mouse_area(container(over).height(172).clip(true)).on_press(if v.status == "done" { Msg::VideoOpen(v.dir.join("video.mp4")) } else { Msg::Ignore });
    let meta = format!("{} · {} slide · {} · từ “{}”", date(v.created_at), v.count, mb(v.bytes), v.deck_title);
    let status: Element<Msg> = match v.status.as_str() {
        "done" => row![
            button(text("Tải về").size(13)).padding([5, 12]).style(small).on_press(Msg::VideoSave(v.dir.clone(), v.title.clone())),
            button(text("Chỉnh sửa").size(13)).padding([5, 12]).style(small).on_press(Msg::Soon("Chỉnh sửa video")),
            Space::new().width(Length::Fill),
            if a.confirm_video.as_ref() == Some(&v.dir) {
                button(text("Bấm lần nữa để xoá").size(13).color(pl.danger)).padding([5, 12]).style(small).on_press(Msg::VideoRemove(v.dir.clone()))
            } else {
                button(text("Xoá").size(13)).padding([5, 12]).style(small).on_press(Msg::VideoRemove(v.dir.clone()))
            },
        ].spacing(6).into(),
        "error" => text(if v.error.is_empty() { "Lỗi khi làm video".to_string() } else { v.error.clone() }).size(12).color(pl.danger).into(),
        s => text(format!("{} · {:.0}%", if s == "draft" { "Bản nháp" } else { "Đang làm" }, v.progress * 100.0)).size(12).color(pl.muted2).into(),
    };
    container(column![
        poster,
        column![text(v.title.clone()).size(14).font(SEMI).color(pl.ink), text(meta).size(12).color(pl.muted2).wrapping(iced::widget::text::Wrapping::None), Space::new().height(6), status].spacing(4).padding([12, 12]),
    ]).width(cw).clip(true).style(panel(pl.surface, 12.0, Some(pl.line))).into()
}

fn videos(a: &App) -> Element<'_, Msg> {
    let pl = pal();
    let mut col = column![text("Video của tôi").size(30).font(BOLD).color(pl.ink), Space::new().height(12)];
    if a.videos.is_empty() {
        col = col.push(container(text("Chưa có video nào. Mở một bộ slide rồi bấm “Tạo video”.").size(14).color(pl.muted2)).padding(24).width(Length::Fill).style(panel(pl.surface, 14.0, Some(pl.line))));
    } else {
        let avail = (a.size.width - a.rail_w - 48.0).min(960.0);
        let cols = (((avail + 18.0) / (270.0 + 18.0)).floor() as usize).max(1);
        let mut grid = Column::new().spacing(18);
        for ch in a.videos.chunks(cols) {
            let mut r = Row::new().spacing(18);
            let cw = ((avail - 18.0 * (cols as f32 - 1.0)) / cols as f32).floor();
            for v in ch { r = r.push(video_card(a, v, cw)); }
            grid = grid.push(r);
        }
        col = col.push(grid);
    }
    col.into()
}
