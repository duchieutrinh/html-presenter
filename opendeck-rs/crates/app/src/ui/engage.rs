//! Popup "Điện thoại / QR" và "Tương tác" trên màn người trình bày (renderRemote / renderEngage).

use super::style::*;
use crate::app::{App, Msg};
use crate::remotectl::{ETab, RTab};
use iced::widget::{button, column, container, row, svg, text, text_input, Column, Row, Space};
use iced::{Alignment, Color, Element, Length};
use serde_json::json;

/// Trạng thái AI Co-pilot gợi ý Q&A trên màn diễn giả (chỉ chạy thủ công khi bấm nút).
#[derive(Default)]
pub struct CopilotState {
    pub running: bool,
    pub result: Option<ai::copilot::CopilotResult>,
    pub error: Option<String>,
    pub status: Option<String>,
    pub cancel: Option<ai::CancellationToken>,
}

fn seg_btn<'a>(label: String, on: bool, m: Option<Msg>) -> Element<'a, Msg> {
    let b = button(container(text(label).size(12).font(SEMI)).center_x(Length::Fill)).width(Length::Fill).height(30).padding([0, 8])
        .style(move |_, s| button::Style {
            background: Some(if on { BLUE } else if matches!(s, button::Status::Hovered) { rgb(0x2a2a2a) } else { rgb(0x1f1f1f) }.into()),
            text_color: if on { Color::WHITE } else if matches!(s, button::Status::Disabled) { rgb(0x666666) } else { P_MUT },
            border: iced::Border { color: if on { BLUE } else { P_LINE2 }, width: 1.0, radius: 7.0.into() }, ..Default::default()
        });
    match m { Some(m) => b.on_press(m).into(), None => b.into() }
}

fn wide<'a>(label: String, primary: bool, m: Option<Msg>) -> Element<'a, Msg> {
    let b = button(container(text(label).size(13.5).font(SEMI)).center_x(Length::Fill)).width(Length::Fill).padding([8, 12]).style(if primary { p_end } else { p_tb });
    match m { Some(m) => b.on_press(m).into(), None => b.into() }
}

fn head<'a>(t: &'a str) -> Element<'a, Msg> { text(t).size(11).font(BOLD).color(P_MUT).into() }
fn tip<'a>(t: String) -> Element<'a, Msg> { text(t).size(12.5).color(P_MUT).line_height(1.45).into() }

fn qr_seg(a: &App) -> Element<'_, Msg> {
    let m = a.remote.qr_mode.as_str();
    column![
        head("QR KHÁN GIẢ TRÊN MÀN CHIẾU (PHÍM Q)"),
        row![
            seg_btn("Ẩn".into(), m == "hidden", Some(Msg::QrMode("hidden".into()))),
            seg_btn("Nút mờ".into(), m == "pill", Some(Msg::QrMode("pill".into()))),
            seg_btn("Mở QR".into(), m == "card", Some(Msg::QrMode("card".into()))),
        ].spacing(6),
    ].spacing(6).into()
}

pub fn remote_pop(a: &App) -> Column<'_, Msg> {
    let r = &a.remote;
    if !r.running() {
        let mut c = column![qr_seg(a), tip("Bật máy chủ để tạo 2 mã QR riêng: Khán giả xem trực tiếp (không lộ ghi chú) và Điện thoại điều khiển cho diễn giả.".into())].spacing(8);
        if !r.error.is_empty() { c = c.push(text(r.error.clone()).size(12).color(rgb(0xff6b5e))); }
        return c.push(wide(if r.starting { "Đang bật máy chủ…".into() } else { "Bật máy chủ QR".into() }, true, (!r.starting).then_some(Msg::RemoteStart)));
    }
    let info = &r.info;
    let aud = r.tab == RTab::Audience;
    let (qr, url) = if aud { (&info.audience_qr_svg, &info.audience_url) } else { (&info.presenter_qr_svg, &info.presenter_url) };
    let t = &r.tunnel_status;
    let tun: Element<Msg> = if t.downloading {
        wide(format!("Đang tải cloudflared {}%…", t.download_pct), false, None)
    } else if !t.installed {
        wide("Tải Cloudflare Tunnel (~35 MB, miễn phí)".into(), false, Some(Msg::TunnelDownload))
    } else {
        let on = t.running && t.mode.as_deref() == Some("cloudflared");
        let label = if t.starting { if t.stage.is_empty() { "Đang mở tunnel…".into() } else { t.stage.clone() } }
            else if on { "Tắt chia sẻ Internet".into() } else { "Chia sẻ qua Internet (Cloudflare)".into() };
        wide(label, on, (!t.starting).then_some(Msg::TunnelToggle))
    };
    let mut c = column![
        row![
            seg_btn(format!("Khán giả ({})", info.audience_count), aud, Some(Msg::RemoteTab(RTab::Audience))),
            seg_btn(format!("Diễn giả ({})", info.clients), !aud, Some(Msg::RemoteTab(RTab::Presenter))),
        ].spacing(6),
    ].spacing(8);
    if aud { c = c.push(qr_seg(a)); }
    c = c.push(container(container(svg(svg::Handle::from_memory(qr.clone().into_bytes())).width(174).height(174)).padding(6).style(panel(Color::WHITE, 10.0, None))).center_x(Length::Fill));
    c = c.push(container(text(url.clone()).size(11.5).font(iced::Font::MONOSPACE).color(rgb(0xcccccc))).padding([7, 9]).width(Length::Fill).center_x(Length::Fill).style(panel(P_BG, 6.0, None)));
    c = c.push(container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE)));
    c = c.push(head("MÁY CHỦ PHÒNG · QR CỐ ĐỊNH"));
    c = c.push(relay_box(a));
    c = c.push(container(Space::new()).height(1).width(Length::Fill).style(fill(P_LINE)));
    c = c.push(head("PHÁT RA INTERNET (HỌP ONLINE)"));
    c = c.push(tun);
    c = c.push(row![
        text_input("Hoặc URL tùy chỉnh (ngrok / Tailscale)…", &r.custom_url).on_input(Msg::CustomUrl).on_submit(Msg::CustomUrlSet).size(12.5).padding([6, 8]).style(p_input),
        button(text("Đặt").size(13)).padding([6, 12]).style(p_tb).on_press(Msg::CustomUrlSet),
    ].spacing(6));
    if !t.error.is_empty() { c = c.push(text(t.error.clone()).size(12).color(rgb(0xff6b5e))); }
    c.push(wide("Tắt máy chủ QR".into(), false, Some(Msg::RemoteStop)))
}

fn hm(ms: i64) -> String { crate::library::when(ms.max(0) as u64).split(' ').next().unwrap_or("").to_string() }

pub fn engage_pop(a: &App) -> Column<'_, Msg> {
    let r = &a.remote;
    let qa = r.qa();
    let pending = qa.iter().filter(|q| !q.answered).count();
    let mut c = column![row![
        seg_btn(format!("Q&A ({pending})"), r.etab == ETab::Qa, Some(Msg::EngageTab(ETab::Qa))),
        seg_btn("Bình chọn".into(), r.etab == ETab::Poll, Some(Msg::EngageTab(ETab::Poll))),
    ].spacing(6)].spacing(8);
    if !r.running() {
        c = c.push(tip("Khán giả gửi câu hỏi và bình chọn qua mã QR. Mở “Điện thoại / QR” để bật máy chủ.".into()));
    }
    let cur = a.showing.as_ref().map(|s| s.show.index + 1).unwrap_or(0);
    if r.etab == ETab::Qa {
        c = c.push(row![
            seg_btn(format!("{}Nhận câu hỏi", if r.qa_open { "✓ " } else { "" }), r.qa_open, Some(Msg::AudCmd("qaToggle".into(), json!(null)))),
            seg_btn(format!("{}Cảm xúc bay", if r.reactions_on { "✓ " } else { "" }), r.reactions_on, Some(Msg::AudCmd("reactionsToggle".into(), json!(null)))),
        ].spacing(6));
        c = c.push(row![
            seg_btn(
                if a.copilot.running { "Dừng gợi ý AI…".into() } else { "✨ Gợi ý Q&A (AI nhanh)".into() },
                a.copilot.running,
                Some(if a.copilot.running { Msg::CopilotCancel } else { Msg::CopilotRun }),
            ),
            button(container(text("Xuất .md").size(12).font(SEMI)).center_x(Length::Shrink))
                .height(30)
                .padding([0, 10])
                .style(p_tb)
                .on_press(Msg::QaExport),
        ].spacing(6).align_y(Alignment::Center));
        if let Some(st) = &a.copilot.status {
            c = c.push(text(st.clone()).size(11.5).color(P_MUT));
        }
        if let Some(err) = &a.copilot.error {
            c = c.push(text(err.clone()).size(12).color(rgb(0xff6b5e)).line_height(1.4));
        }
        if let Some(res) = &a.copilot.result {
            let scope_lbl = if res.unanswered_only { "chưa trả lời" } else { "tất cả" };
            let mut box_c = column![
                row![
                    text(format!("✨ Gợi ý Q&A ({} nhóm · {})", res.clusters.len(), res.model_short)).size(12.5).font(SEMI).color(P_TXT),
                    Space::new().width(Length::Fill),
                    button(text("×").size(13).color(P_MUT)).padding([0, 6]).style(p_ib).on_press(Msg::CopilotClear),
                ].align_y(Alignment::Center),
                text(format!(
                    "{} câu {scope_lbl} · ~{} token · {:.1}s · chỉ bám ghi chú",
                    res.total_questions,
                    ai::router::format_count(res.est_tokens),
                    res.elapsed_ms as f64 / 1000.0
                )).size(11).color(P_MUT),
            ].spacing(6);
            if res.clusters.is_empty() {
                box_c = box_c.push(tip("AI chưa gom được nhóm câu hỏi rõ ràng nào.".into()));
            }
            for cl in &res.clusters {
                let border_c = if cl.from_notes { BLUE } else { P_LINE2 };
                let badge = container(text(format!("×{} câu", cl.count.max(1))).size(10.5).font(BOLD).color(Color::WHITE))
                    .padding([2, 6])
                    .style(panel(if cl.from_notes { BLUE } else { rgb(0x3a3a3a) }, 999.0, None));
                let mut card = column![
                    row![text(cl.topic.clone()).size(12.5).font(SEMI).color(P_TXT), Space::new().width(Length::Fill), badge].spacing(6).align_y(Alignment::Center),
                    text(format!("“{}”", cl.representative)).size(11.5).font(ITALIC).color(P_MUT).line_height(1.35),
                    text(cl.suggested_answer.clone()).size(12.5).color(P_TXT).line_height(1.45),
                ].spacing(4);
                let first_id = cl.question_ids.first().cloned();
                let first_spot = first_id
                    .as_deref()
                    .is_some_and(|fid| qa.iter().any(|q| q.id == fid && q.spotlight));
                let mut foot = Row::new().spacing(5).align_y(Alignment::Center);
                if let Some(fid) = first_id {
                    foot = foot.push(
                        button(text(if first_spot { "Bỏ chiếu" } else { "Chiếu câu" }).size(11).font(SEMI))
                            .padding([4, 8])
                            .on_press(Msg::AudCmd("qaSpotlight".into(), json!(fid)))
                            .style(move |_, _| button::Style {
                                background: Some(if first_spot { BLUE } else { rgb(0x292929) }.into()),
                                text_color: P_TXT,
                                border: iced::Border { color: if first_spot { BLUE } else { P_LINE2 }, width: 1.0, radius: 6.0.into() },
                                ..Default::default()
                            }),
                    );
                }
                if !cl.question_ids.is_empty() {
                    let ids = cl.question_ids.clone();
                    foot = foot.push(
                        button(text("Đã xong").size(11).font(SEMI))
                            .padding([4, 8])
                            .on_press(Msg::AudCmd("qaAnswerBatch".into(), json!(ids)))
                            .style(|_, _| button::Style {
                                background: Some(rgb(0x292929).into()),
                                text_color: P_TXT,
                                border: iced::Border { color: P_LINE2, width: 1.0, radius: 6.0.into() },
                                ..Default::default()
                            }),
                    );
                }
                foot = foot.push(Space::new().width(Length::Fill));
                if let Some(n) = cl.related_slide {
                    foot = foot.push(
                        button(text(format!("Slide {n} →")).size(11).font(SEMI))
                            .padding([4, 8])
                            .style(p_pri)
                            .on_press(Msg::CopilotJump(n)),
                    );
                }
                if !cl.from_notes {
                    card = card.push(text("Chưa thấy trong ghi chú").size(11).color(rgb(0xf5a623)));
                }
                if !cl.question_ids.is_empty() || cl.related_slide.is_some() {
                    card = card.push(foot);
                }
                box_c = box_c.push(container(card).padding([8, 10]).width(Length::Fill).style(panel(rgb(0x1f1f1f), 8.0, Some(border_c))));
            }
            c = c.push(container(box_c).padding([9, 10]).width(Length::Fill).style(panel(rgb(0x161616), 10.0, Some(P_LINE2))));
        }
        if !a.engage.qa_prep.is_empty() {
            let mut prep = column![text(format!("💡 Gợi ý trả lời Q&A chuẩn bị trước ({})", a.engage.qa_prep.len())).size(12.5).font(SEMI).color(P_TXT)].spacing(6);
            for (slide, q, ans) in &a.engage.qa_prep {
                let here = *slide == cur;
                let mut it = column![].spacing(3);
                if *slide > 0 { it = it.push(text(format!("Slide {slide}{}", if here { " · Hiện tại" } else { "" })).size(10.5).font(BOLD).color(if here { P_ACC2 } else { P_MUT })); }
                it = it.push(text(q.clone()).size(12.5).font(SEMI).color(P_TXT)).push(text(ans.clone()).size(12).color(P_MUT));
                prep = prep.push(container(it).padding([7, 9]).width(Length::Fill).style(panel(rgb(0x1f1f1f), 8.0, Some(if here { BLUE } else { P_LINE }))));
            }
            c = c.push(prep);
        }
        if qa.is_empty() {
            c = c.push(container(tip("Chưa có câu hỏi nào.".into())).center_x(Length::Fill).padding(8));
        }
        for q in qa.iter().rev() {
            let id = q.id.clone();
            let btn = |label: &str, on: bool, m: Msg| button(container(text(label.to_string()).size(11.5)).center_x(Length::Fill)).width(Length::Fill).height(26).padding(0).on_press(m)
                .style(move |_, _| button::Style { background: Some(if on { BLUE } else { rgb(0x292929) }.into()), text_color: P_TXT,
                    border: iced::Border { color: if on { BLUE } else { P_LINE2 }, width: 1.0, radius: 6.0.into() }, ..Default::default() });
            let mut meta = Row::new().spacing(6).align_y(Alignment::Center);
            meta = meta.push(text(if q.author.is_empty() { "Ẩn danh".to_string() } else { q.author.clone() }).size(11).color(P_MUT));
            if let Some(sl_num) = q.slide {
                meta = meta.push(
                    button(text(format!("Slide {sl_num}")).size(10.5).font(SEMI).color(P_ACC2))
                        .padding([1, 6])
                        .on_press(Msg::CopilotJump(sl_num))
                        .style(|_, s| button::Style {
                            background: Some(if matches!(s, button::Status::Hovered) { rgb(0x303642) } else { rgb(0x252830) }.into()),
                            text_color: P_ACC2,
                            border: iced::Border { color: P_LINE2, width: 1.0, radius: 999.0.into() },
                            ..Default::default()
                        }),
                );
            }
            meta = meta.push(Space::new().width(Length::Fill));
            meta = meta.push(text(hm(q.at)).size(11).color(P_MUT));
            let card = column![
                meta,
                text(q.text.clone()).size(13).color(P_TXT).line_height(1.4),
                row![
                    btn(if q.spotlight { "Bỏ chiếu" } else { "Chiếu lên màn" }, q.spotlight, Msg::AudCmd("qaSpotlight".into(), json!(id))),
                    btn("Đã trả lời", q.answered, Msg::AudCmd("qaAnswer".into(), json!(id))),
                    btn("✕", false, Msg::AudCmd("qaDelete".into(), json!(id))),
                ].spacing(6),
            ].spacing(6);
            let (spot, ans) = (q.spotlight, q.answered);
            // câu đã trả lời: nền tối hơn (Electron làm mờ 55%)
            c = c.push(container(card).padding([9, 10]).width(Length::Fill).style(move |_| container::Style {
                background: Some(if ans { rgb(0x191919) } else { rgb(0x1f1f1f) }.into()), text_color: ans.then_some(P_MUT),
                border: iced::Border { color: if spot { BLUE } else { P_LINE }, width: 1.0, radius: 9.0.into() }, ..Default::default()
            }));
        }
        return c;
    }
    // bình chọn
    fn prep<'a>(a: &'a App, cur: usize, c: Column<'a, Msg>) -> Column<'a, Msg> {
        if a.engage.polls.is_empty() { return c }
        let mut c = c.push(head("BÌNH CHỌN ĐÃ CHUẨN BỊ SẴN (1 CHẠM)"));
        for (i, (slide, q, opts)) in a.engage.polls.iter().enumerate() {
            let here = *slide == cur;
            let badge = if *slide > 0 { format!("Slide {slide}{}", if here { " · Hiện tại" } else { "" }) } else { format!("Câu #{}", i + 1) };
            c = c.push(container(column![
                row![text(badge).size(10.5).font(BOLD).color(if here { P_ACC2 } else { P_MUT }), Space::new().width(Length::Fill),
                    button(text("▶ Mở ngay").size(12)).padding([3, 9]).style(p_pri).on_press(Msg::AudCmd("pollCreate".into(), json!({"question": q, "options": opts})))].align_y(Alignment::Center),
                text(q.clone()).size(12.5).font(SEMI).color(P_TXT),
                text(opts.join(" · ")).size(11.5).color(P_MUT),
            ].spacing(4)).padding([7, 9]).width(Length::Fill).style(panel(rgb(0x1f1f1f), 8.0, Some(if here { BLUE } else { P_LINE }))));
        }
        c
    }
    match r.poll() {
        None => {
            c = prep(a, cur, c);
            let ph = ["Lựa chọn 1", "Lựa chọn 2", "Lựa chọn 3 (tuỳ chọn)", "Lựa chọn 4 (tuỳ chọn)"];
            let mut f = column![text_input("Câu hỏi bình chọn…", &r.poll_q).on_input(Msg::PollQ).size(13).padding([7, 9]).style(p_input)].spacing(6);
            for (i, p) in ph.iter().enumerate() {
                f = f.push(text_input(p, &r.poll_opts[i]).on_input(move |s| Msg::PollOpt(i, s)).size(13).padding([7, 9]).style(p_input));
            }
            c.push(f.push(wide("Mở bình chọn".into(), true, Some(Msg::PollCreate))))
        }
        Some(p) => {
            let tot: u32 = p.options.iter().map(|o| o.votes).sum();
            c = c.push(row![text(p.question.clone()).size(13.5).font(BOLD).color(P_TXT), text(format!(" ({tot})")).size(12).color(P_MUT)]);
            for o in &p.options {
                let pct = if tot > 0 { (o.votes as f32 / tot as f32 * 100.0).round() } else { 0.0 };
                c = c.push(column![
                    row![text(o.text.clone()).size(12).color(P_TXT), Space::new().width(Length::Fill), text(format!("{pct}% ({})", o.votes)).size(12).font(BOLD).color(P_TXT)],
                    iced::widget::progress_bar(0.0..=100.0, pct).girth(8).style(|_| iced::widget::progress_bar::Style { background: rgb(0x1a1a1a).into(), bar: P_OK.into(), border: iced::border::rounded(999) }),
                ].spacing(2));
            }
            c = c.push(row![
                seg_btn(if p.show_on_audience { "Đang hiện màn chiếu".into() } else { "Hiện màn chiếu".into() }, p.show_on_audience, Some(Msg::AudCmd("pollToggleShow".into(), json!(null)))),
                seg_btn(if p.open { "Đóng bình chọn".into() } else { "Đã đóng".into() }, false, p.open.then(|| Msg::AudCmd("pollClose".into(), json!(null)))),
            ].spacing(6));
            c = c.push(wide("Tạo bình chọn mới".into(), false, Some(Msg::AudCmd("pollClear".into(), json!(null)))));
            prep(a, cur, c)
        }
    }
}

/// Mục máy chủ phòng: tạo phòng, QR do máy chủ cấp, mở/khoá phòng, quản lý.
fn relay_box(a: &App) -> Element<'_, Msg> {
    use remote::relay::HostStatus;
    let r = &a.remote;
    let err = (!r.relay_err.is_empty()).then(|| text(r.relay_err.clone()).size(12).color(rgb(0xff6b5e)));
    let Some(room) = &r.room else {
        let mut c = column![
            text_input("Địa chỉ máy chủ (vd: phong.congty.vn)", &r.relay_url).on_input(Msg::RelayUrl).size(12.5).padding([6, 8]).style(p_input),
            text_input("Token quản trị", &r.relay_token).on_input(Msg::RelayToken).on_submit(Msg::RelayCreate).secure(true).size(12.5).padding([6, 8]).style(p_input),
            wide(if r.relay_busy { "Đang tạo phòng…".into() } else { "Tạo phòng · dùng QR của máy chủ".into() }, false, (!r.relay_busy).then_some(Msg::RelayCreate)),
        ].spacing(6);
        if let Some(e) = err { c = c.push(e) }
        return c.into();
    };
    let (dot, label) = match &r.relay_status {
        Some(HostStatus::Online) => (rgb(0x22c55e), "Đã nối".to_string()),
        Some(HostStatus::Offline(m)) => (rgb(0xff6b5e), m.clone()),
        _ => (rgb(0xf59e0b), "Đang nối…".to_string()),
    };
    let state = if !room.enabled { "Đang khoá: khán giả chưa vào được".to_string() }
        else if !room.active { "Đã hết hạn".to_string() }
        else { format!("Đang mở · {} người xem", a.remote.info.audience_count) };
    let admin = format!("{}/admin", remote::relay::norm_base(&r.room_link.as_ref().map(|l| l.server.clone()).unwrap_or_default()));
    let mut c = column![
        row![
            text("Phòng").size(13).color(P_MUT),
            text(room.id.clone()).size(15).font(BOLD).color(P_TXT),
            Space::new().width(Length::Fill),
            container(Space::new()).width(8).height(8).style(panel(dot, 4.0, None)),
            text(label).size(12).color(P_MUT).wrapping(iced::widget::text::Wrapping::None),
        ].spacing(8).align_y(Alignment::Center),
        text(state).size(12.5).color(if room.enabled && room.active { rgb(0x86efac) } else { P_MUT }),
        row![
            seg_btn(if room.enabled { "Khoá phòng".into() } else { "Mở phòng".into() }, !room.enabled, (!r.relay_busy).then_some(Msg::RelayToggle)),
            seg_btn("Quản lý".into(), false, Some(Msg::OpenUrl(admin))),
            seg_btn("Rời phòng".into(), false, Some(Msg::RelayLeave)),
        ].spacing(6),
    ].spacing(7);
    if let Some(e) = err { c = c.push(e) }
    c.into()
}
