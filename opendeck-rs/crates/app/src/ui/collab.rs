//! Hộp thoại Cộng tác phòng thiết kế (`Co-Space-Design`, GĐ 3b):
//! Khoá từng slide (heartbeat 15s / timeout 45s / xin mở khoá 1 chạm), bình luận ghim `(x, y)`,
//! `<ghi-nho>` chung và dòng `AiTurnSummary` giữa các thành viên.

use super::style::*;
use crate::app::{App, Msg};
use crate::collabctl::CollabMsg;
use iced::widget::{button, checkbox, column, container, mouse_area, row, scrollable, stack, text, text_input, Column, Space};
use iced::{Alignment, Border, Color, Element, Length};

/// Huy hiệu nhỏ góc dưới-trái của ảnh thu nhỏ slide (tránh đè `✓` góc trên-trái và nút hover góc trên-phải).
pub fn thumb_badges(a: &App, i: usize) -> Option<Element<'_, Msg>> {
    if !a.collab.connected {
        return None;
    }
    let p = pal();
    let lock = a.collab.lock_on(i);
    let open_cnt = a.collab.open_comment_count(i);
    if lock.is_none() && open_cnt == 0 {
        return None;
    }
    let mut r = row![].spacing(4).align_y(Alignment::Center);
    if let Some(l) = lock {
        let mine = l.holder_id == a.collab.user_id;
        let lbl: String = if mine {
            "Bạn".into()
        } else {
            l.holder_name.chars().take(10).collect()
        };
        let bg = if mine { p.ok } else { rgb(0xd97706) };
        r = r.push(
            container(text(lbl).size(9.5).font(BOLD).color(Color::WHITE))
                .padding([1, 5])
                .style(panel(bg, 4.0, None)),
        );
    }
    if open_cnt > 0 {
        r = r.push(
            container(text(format!("{open_cnt}")).size(9.5).font(BOLD).color(Color::WHITE))
                .padding([1, 5])
                .style(panel(p.blue, 999.0, None)),
        );
    }
    Some(r.into())
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.collab.open {
        return None;
    }
    let p = pal();
    let cs = &a.collab;
    let slide = a.idx;
    let cur_lock = cs.lock_on(slide);
    let held_by_me = cur_lock.is_some_and(|l| l.holder_id == cs.user_id);

    let head = row![
        column![
            text("Cộng tác phòng (Co-Space-Design)").size(17).font(BOLD).color(p.ink),
            text(if cs.connected {
                let mode = if cs.ws_online { "WS trực tiếp" } else { "HTTP dự phòng" };
                format!("Đang nối phòng {} ({mode}) · Slide {}", cs.room_id.to_ascii_uppercase(), slide + 1)
            } else {
                "Kết nối qua máy chủ opendeck-relay để khoá slide, ghim góp ý và chia sẻ <ghi-nho>".into()
            })
            .size(12)
            .color(if cs.connected { p.ok } else { p.muted }),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Collab(CollabMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let conn_row = column![
        row![
            text_input("Địa chỉ Relay (vd: http://127.0.0.1:8787)", &cs.url)
                .on_input(|s| Msg::Collab(CollabMsg::Url(s)))
                .padding([7, 10])
                .size(12.5)
                .width(Length::FillPortion(3))
                .style(input),
            text_input("Mã phòng", &cs.room_id)
                .on_input(|s| Msg::Collab(CollabMsg::RoomId(s)))
                .padding([7, 10])
                .size(12.5)
                .width(Length::FillPortion(1))
                .style(input),
        ]
        .spacing(8),
        row![
            text_input("Khoá phòng (Room Key)", &cs.room_key)
                .on_input(|s| Msg::Collab(CollabMsg::RoomKey(s)))
                .secure(true)
                .padding([7, 10])
                .size(12.5)
                .width(Length::FillPortion(2))
                .style(input),
            text_input("Tên hiển thị", &cs.user_name)
                .on_input(|s| Msg::Collab(CollabMsg::UserName(s)))
                .padding([7, 10])
                .size(12.5)
                .width(Length::FillPortion(2))
                .style(input),
            if cs.connected {
                row![
                    button(text("Làm mới").size(12.5)).padding([7, 12]).style(outline).on_press(Msg::Collab(CollabMsg::Refresh)),
                    button(text("Ngắt").size(12.5)).padding([7, 12]).style(small).on_press(Msg::Collab(CollabMsg::Disconnect)),
                ].spacing(6)
            } else {
                row![button(text(if cs.busy { "Đang nối…" } else { "Kết nối" }).size(12.5).font(SEMI)).padding([7, 14]).style(ink_pill).on_press(Msg::Collab(CollabMsg::Connect))]
            },
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(7);

    let mut body = Column::new().spacing(12);
    body = body.push(conn_row);

    if !cs.error.is_empty() {
        body = body.push(
            container(text(cs.error.clone()).size(12).color(p.danger))
                .width(Length::Fill)
                .padding([7, 10])
                .style(panel(p.surface2, 8.0, Some(p.danger))),
        );
    } else if !cs.status.is_empty() {
        body = body.push(
            container(text(cs.status.clone()).size(12).color(p.ok))
                .width(Length::Fill)
                .padding([6, 10])
                .style(panel(p.surface2, 8.0, Some(p.line))),
        );
    }

    if cs.connected {
        // 1. Khoá slide hiện tại
        let (lock_text, lock_col, lock_btn): (String, Color, Element<Msg>) = match cur_lock {
            None => (
                format!("Slide {} đang trống — có thể khoá để sửa an toàn.", slide + 1),
                p.muted,
                button(text("Khoá slide này").size(12.5).font(SEMI)).padding([6, 12]).style(ink_pill).on_press(Msg::Collab(CollabMsg::LockSlide)).into(),
            ),
            Some(_) if held_by_me => (
                format!("Bạn đang giữ khoá Slide {} (tự gia hạn mỗi 15s).", slide + 1),
                p.ok,
                button(text("Trả khoá").size(12.5).font(SEMI)).padding([6, 12]).style(outline).on_press(Msg::Collab(CollabMsg::ReleaseSlide)).into(),
            ),
            Some(l) => (
                format!("{} đang chỉnh sửa Slide {} (tự mở nếu mất mạng > 45s).", l.holder_name, slide + 1),
                p.acc,
                button(text("Xin mở khoá").size(12.5).font(SEMI)).padding([6, 12]).style(outline).on_press(Msg::Collab(CollabMsg::RequestUnlock(slide))).into(),
            ),
        };
        let mut lock_card = column![
            text("KHOÁ SLIDE (PER-SLIDE LOCK)").size(11).font(BOLD).color(p.muted),
            row![text(lock_text).size(12.5).color(lock_col).width(Length::Fill), lock_btn].spacing(8).align_y(Alignment::Center),
        ].spacing(6);
        for req in cs.snapshot.lock_requests.iter().filter(|r| r.holder_id == cs.user_id).take(3) {
            lock_card = lock_card.push(
                container(
                    row![
                        text(format!("{} xin mở khoá Slide {}: {}", req.requester_name, req.slide_index + 1, req.message)).size(11.5).color(p.ink).width(Length::Fill),
                        button(text("Nhả ngay").size(11.5).font(SEMI)).padding([4, 10]).style(outline).on_press(Msg::Collab(CollabMsg::ReleaseSlide)),
                    ].spacing(8).align_y(Alignment::Center),
                ).padding([6, 8]).style(panel(p.acc_soft, 7.0, Some(p.acc))),
            );
        }
        body = body.push(container(lock_card).width(Length::Fill).padding(12).style(panel(p.surface2, 10.0, Some(p.line))));

        // 2. Bình luận ghim (x, y) trên slide hiện tại
        let mut c_list = Column::new().spacing(6);
        let slide_comments: Vec<_> = cs.snapshot.comments.iter().filter(|c| c.slide_index == slide).collect();
        if slide_comments.is_empty() {
            c_list = c_list.push(text("Chưa có góp ý ghim nào trên slide này.").size(12).color(p.muted2));
        } else {
            for c in slide_comments {
                let tag_col = if c.resolved { p.ok } else { p.acc };
                let cid = c.id.clone();
                let next_res = !c.resolved;
                c_list = c_list.push(
                    container(
                        row![
                            column![
                                row![
                                    button(text(format!("({:.0}, {:.0})", c.x, c.y)).size(11).font(BOLD).color(tag_col))
                                        .padding([0, 2])
                                        .style(flat)
                                        .on_press(Msg::Collab(CollabMsg::FocusPin(cid.clone()))),
                                    text(format!("· {}", c.author_name)).size(11).color(p.muted),
                                ].spacing(4).align_y(Alignment::Center),
                                text(c.body.clone()).size(12.5).color(if c.resolved { p.muted2 } else { p.ink }),
                            ].spacing(2).width(Length::Fill),
                            button(text(if c.resolved { "Mở lại" } else { "Xong" }).size(11.5)).padding([4, 10]).style(small).on_press(Msg::Collab(CollabMsg::ToggleComment(cid, next_res))),
                        ].spacing(8).align_y(Alignment::Center),
                    ).padding([7, 10]).style(panel(p.surface, 8.0, Some(p.line))),
                );
            }
        }
        let comments_box = column![
            row![
                text(format!("GÓP Ý GHIM SLIDE {} (1920×1080)", slide + 1)).size(11).font(BOLD).color(p.muted).width(Length::Fill),
                button(text("Chấm ghim trên slide").size(11).font(SEMI).color(p.acc)).padding([2, 8]).style(outline).on_press(Msg::Collab(CollabMsg::StartPinMode)),
                button(text("Làm mới").size(11).color(p.muted)).padding(0).style(flat).on_press(Msg::Collab(CollabMsg::Refresh)),
            ].spacing(8).align_y(Alignment::Center),
            c_list,
            row![
                text_input("x", &cs.comment_x).on_input(|s| Msg::Collab(CollabMsg::CommentX(s))).width(64).padding([6, 8]).size(12).style(input),
                text_input("y", &cs.comment_y).on_input(|s| Msg::Collab(CollabMsg::CommentY(s))).width(64).padding([6, 8]).size(12).style(input),
                text_input("Nhập góp ý ghim…", &cs.comment_draft).on_input(|s| Msg::Collab(CollabMsg::CommentDraft(s))).padding([6, 10]).size(12.5).width(Length::Fill).style(input),
                button(text("Ghim").size(12).font(SEMI)).padding([6, 12]).style(outline).on_press(Msg::Collab(CollabMsg::AddComment)),
            ].spacing(6).align_y(Alignment::Center),
        ].spacing(6);
        body = body.push(container(comments_box).width(Length::Fill).padding(12).style(panel(p.surface2, 10.0, Some(p.line))));

        // 3. Shared <ghi-nho> & AiTurnSummary
        let brief_card = column![
            row![
                text("<GHI-NHO> CHUNG").size(11).font(BOLD).color(p.muted).width(Length::Fill),
                button(text("Nạp cục bộ").size(11.5)).padding([4, 8]).style(small).on_press(Msg::Collab(CollabMsg::LoadLocalBrief)),
                button(text("Đồng bộ lên phòng").size(11.5).font(SEMI)).padding([4, 10]).style(outline).on_press(Msg::Collab(CollabMsg::PushBrief)),
            ].spacing(6).align_y(Alignment::Center),
            text_input("Mục tiêu, đối tượng nghe, giọng văn, ràng buộc chung của cả nhóm…", &cs.brief_draft)
                .on_input(|s| Msg::Collab(CollabMsg::BriefDraft(s)))
                .padding([7, 10])
                .size(12.5)
                .style(input),
            row![
                if let Some(b) = &cs.snapshot.brief {
                    text(format!("Cập nhật gần nhất bởi {}", b.updated_by)).size(11).color(p.muted2)
                } else {
                    text("Chưa có <ghi-nho> chung trên phòng.").size(11).color(p.muted2)
                },
                Space::new().width(Length::Fill),
                checkbox(cs.auto_sync).label("Tự đồng bộ <ghi-nho> & lượt AI").size(13).text_size(11.5).on_toggle(|on| Msg::Collab(CollabMsg::ToggleAutoSync(on))),
            ].spacing(8).align_y(Alignment::Center),
        ].spacing(6);
        body = body.push(container(brief_card).width(Length::Fill).padding(12).style(panel(p.surface2, 10.0, Some(p.line))));

        let mut ai_rows = Column::new().spacing(5);
        for t in cs.snapshot.ai_turns.iter().take(4) {
            let s_btn: Element<Msg> = match t.slide_index {
                Some(idx) => button(text(format!("Slide {}", idx + 1)).size(11).color(p.acc)).padding([2, 6]).style(flat).on_press(Msg::Collab(CollabMsg::JumpSlide(idx))).into(),
                None => Space::new().width(0).into(),
            };
            ai_rows = ai_rows.push(
                container(
                    row![
                        column![
                            text(format!("{} · {}", t.author_name, if t.provider.is_empty() { "AI" } else { &t.provider })).size(11).font(BOLD).color(p.muted),
                            text(t.summary.clone()).size(12).color(p.ink),
                        ].spacing(2).width(Length::Fill),
                        s_btn,
                    ].spacing(6).align_y(Alignment::Center),
                ).padding([6, 8]).style(panel(p.surface, 7.0, Some(p.line))),
            );
        }
        let ai_card = column![
            row![
                text("NHẬT KÝ LƯỢT AI (AiTurnSummary)").size(11).font(BOLD).color(p.muted).width(Length::Fill),
                button(text("Lấy lượt gần nhất").size(11.5)).padding([4, 8]).style(small).on_press(Msg::Collab(CollabMsg::LoadLastAiTurn)),
            ].align_y(Alignment::Center),
            row![
                text_input("Tóm tắt ngắn việc AI vừa làm để cả nhóm biết…", &cs.ai_summary_draft)
                    .on_input(|s| Msg::Collab(CollabMsg::AiSummaryDraft(s)))
                    .padding([6, 10])
                    .size(12.5)
                    .width(Length::Fill)
                    .style(input),
                button(text("Chia sẻ").size(12).font(SEMI)).padding([6, 12]).style(outline).on_press(Msg::Collab(CollabMsg::PushAiTurn)),
            ].spacing(6),
            ai_rows,
        ].spacing(6);
        body = body.push(container(ai_card).width(Length::Fill).padding(12).style(panel(p.surface2, 10.0, Some(p.line))));
    }

    let modal = container(
        column![
            head,
            container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
            container(scrollable(body)).max_height(520.0),
        ]
        .spacing(12)
        .width(660),
    )
    .padding(20)
    .style(pop(p.surface, p.line));

    let bg = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Color::from_rgba8(0, 0, 0, 0.35).into()),
                border: Border::default(),
                ..Default::default()
            }),
    )
    .on_press(Msg::Collab(CollabMsg::Close));
    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}
