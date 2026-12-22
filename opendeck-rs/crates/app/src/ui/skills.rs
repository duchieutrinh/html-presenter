//! Hộp thoại Quản lý Kỹ năng AI (3 nguồn: Của bạn / 24 Có sẵn / Có trên máy).
//! Hỗ trợ tìm kiếm, bật/tắt, tự viết, nhập file `.md/.txt/.zip/.skill`, đính kèm nhanh vào khung chat,
//! và hiển thị rõ badge `Inline ≤ 4 KB` vs `Lazy` cùng cảnh báo prompt-injection nếu có.

use super::style::*;
use crate::app::{App, Msg};
use ai::library::{SkillInfo, SkillSrc};
use iced::widget::{button, column, container, mouse_area, row, scrollable, stack, text, text_editor, text_input, Space};
use iced::{Alignment, Border, Color, Element, Length};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum SkillMsg {
    Open,
    Close,
    Search(String),
    Toggle(String, bool),
    PickForChat(String),
    UnpickForChat(String),
    ImportPick,
    ImportLoaded(Vec<PathBuf>),
    NewForm,
    EditForm(String),
    FormCancel,
    FormName(String),
    FormDesc(String),
    FormGroup(String),
    FormGuide(text_editor::Action),
    FormSave,
    DeleteAsk(String),
    DeleteConfirm(String),
}

pub struct SkillForm {
    pub id: Option<String>,
    pub name: String,
    pub desc: String,
    pub group: String,
    pub guide: text_editor::Content,
}

#[derive(Default)]
pub struct SkillState {
    pub open: bool,
    pub list: Vec<SkillInfo>,
    pub search: String,
    pub form: Option<SkillForm>,
    pub del_sure: Option<String>,
    pub status: Option<String>,
    pub error: Option<String>,
}

impl SkillState {
    pub fn refresh(&mut self, svc: &ai::AiService) {
        self.list = svc.skills_list();
    }
}

pub fn update(a: &mut App, msg: SkillMsg) -> iced::Task<Msg> {
    match msg {
        SkillMsg::Open => {
            a.menu = None;
            a.skills.open = true;
            a.skills.error = None;
            a.skills.status = None;
            a.skills.del_sure = None;
            a.skills.refresh(&a.ai.svc);
            a.sync()
        }
        SkillMsg::Close => {
            a.skills.open = false;
            a.skills.form = None;
            a.skills.del_sure = None;
            a.sync()
        }
        SkillMsg::Search(s) => {
            a.skills.search = s;
            iced::Task::none()
        }
        SkillMsg::Toggle(id, on) => {
            match a.ai.svc.skill_toggle(&id, on) {
                Ok(list) => {
                    a.skills.list = list;
                    if !on {
                        a.ai.picked_skills.retain(|x| x != &id);
                    }
                    a.skills.error = None;
                }
                Err(e) => a.skills.error = Some(e),
            }
            iced::Task::none()
        }
        SkillMsg::PickForChat(id) => {
            if !a.ai.picked_skills.contains(&id) {
                if a.ai.picked_skills.len() >= 6 {
                    a.skills.error = Some("Tối đa 6 kỹ năng mỗi lượt gửi.".into());
                    return iced::Task::none();
                }
                if a.ai.svc.library().active(&id).is_err() {
                    let _ = a.ai.svc.skill_toggle(&id, true);
                    a.skills.refresh(&a.ai.svc);
                }
                a.ai.picked_skills.push(id);
            }
            // Xoá lệnh `/...` đang gõ dở nếu người dùng chọn kỹ năng từ menu gợi ý nhanh
            let cur_txt = a.ai.input.text();
            let trimmed = cur_txt.trim_end_matches(['\r', '\n']);
            if let Some(rest) = trimmed.strip_prefix('/') {
                if !rest.contains(' ') {
                    a.ai.input = text_editor::Content::new();
                }
            }
            a.skills.open = false;
            a.skills.form = None;
            a.toast("Đã gắn kỹ năng vào khung Trợ lý AI.");
            a.sync()
        }
        SkillMsg::UnpickForChat(id) => {
            a.ai.picked_skills.retain(|x| x != &id);
            iced::Task::none()
        }
        SkillMsg::ImportPick => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Nhập kỹ năng (.md, .zip, .skill)")
                    .add_filter("Kỹ năng", &["md", "txt", "zip", "skill"])
                    .pick_files()
                    .await
                    .map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect())
                    .unwrap_or_default()
            },
            |v| Msg::Skill(SkillMsg::ImportLoaded(v)),
        ),
        SkillMsg::ImportLoaded(paths) => {
            if paths.is_empty() {
                return iced::Task::none();
            }
            let mut added = Vec::new();
            let mut errs = Vec::new();
            for p in paths {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| a.ai.svc.skill_import(&name, &b)) {
                    Ok((names, list)) => {
                        added.extend(names);
                        a.skills.list = list;
                    }
                    Err(e) => errs.push(format!("{name}: {e}")),
                }
            }
            if !added.is_empty() {
                a.skills.status = Some(format!("Đã nhập {} kỹ năng: {}", added.len(), added.join(", ")));
            }
            a.skills.error = (!errs.is_empty()).then(|| errs.join("\n"));
            iced::Task::none()
        }
        SkillMsg::NewForm => {
            a.skills.error = None;
            a.skills.status = None;
            a.skills.form = Some(SkillForm {
                id: None,
                name: String::new(),
                desc: String::new(),
                group: "Của bạn".into(),
                guide: text_editor::Content::new(),
            });
            iced::Task::none()
        }
        SkillMsg::EditForm(id) => {
            match a.ai.svc.skill_read(&id) {
                Ok(v) => {
                    a.skills.error = None;
                    a.skills.form = Some(SkillForm {
                        id: Some(id),
                        name: v["name"].as_str().unwrap_or("").into(),
                        desc: v["desc"].as_str().unwrap_or("").into(),
                        group: v["group"].as_str().unwrap_or("Của bạn").into(),
                        guide: text_editor::Content::with_text(v["guide"].as_str().unwrap_or("")),
                    });
                }
                Err(e) => a.skills.error = Some(e),
            }
            iced::Task::none()
        }
        SkillMsg::FormCancel => {
            a.skills.form = None;
            iced::Task::none()
        }
        SkillMsg::FormName(v) => {
            if let Some(f) = a.skills.form.as_mut() { f.name = v; }
            iced::Task::none()
        }
        SkillMsg::FormDesc(v) => {
            if let Some(f) = a.skills.form.as_mut() { f.desc = v; }
            iced::Task::none()
        }
        SkillMsg::FormGroup(v) => {
            if let Some(f) = a.skills.form.as_mut() { f.group = v; }
            iced::Task::none()
        }
        SkillMsg::FormGuide(act) => {
            if let Some(f) = a.skills.form.as_mut() { f.guide.perform(act); }
            iced::Task::none()
        }
        SkillMsg::FormSave => {
            let Some(f) = a.skills.form.as_ref() else { return iced::Task::none() };
            let guide = f.guide.text();
            match a.ai.svc.skill_save(f.id.as_deref(), &f.name, &f.desc, &f.group, &guide) {
                Ok((_, list)) => {
                    a.skills.list = list;
                    a.skills.form = None;
                    a.skills.error = None;
                    a.skills.status = Some("Đã lưu kỹ năng.".into());
                }
                Err(e) => a.skills.error = Some(e),
            }
            iced::Task::none()
        }
        SkillMsg::DeleteAsk(id) => {
            a.skills.del_sure = Some(id);
            iced::Task::none()
        }
        SkillMsg::DeleteConfirm(id) => {
            a.skills.del_sure = None;
            match a.ai.svc.skill_remove(&id) {
                Ok(list) => {
                    a.skills.list = list;
                    a.ai.picked_skills.retain(|x| x != &id);
                    a.skills.status = Some("Đã xoá kỹ năng.".into());
                }
                Err(e) => a.skills.error = Some(e),
            }
            iced::Task::none()
        }
    }
}

fn tag<'a>(label: impl Into<String>, fg: Color, bg: Color) -> Element<'a, Msg> {
    container(text(label.into()).size(10.5).font(SEMI).color(fg))
        .padding([2, 6])
        .style(panel(bg, 999.0, None))
        .into()
}

fn skill_row<'a>(a: &'a App, s: &'a SkillInfo) -> Element<'a, Msg> {
    let p = pal();
    let picked = a.ai.picked_skills.contains(&s.id);
    let mode_tag = if s.inline_ready {
        tag("Inline ≤4KB", p.ok, p.ok_bg)
    } else {
        tag("Lazy", p.blue, p.blue_soft)
    };
    let toggle_btn = button(text(if s.on { "Đang bật" } else { "Đang tắt" }).size(11.5).font(SEMI).color(if s.on { p.ok } else { p.muted2 }))
        .padding([4, 9])
        .style(move |_, st| {
            let pp = pal();
            let hov = matches!(st, button::Status::Hovered);
            button::Style {
                background: Some(if s.on { pp.ok_bg } else if hov { pp.hov } else { pp.surface2 }.into()),
                border: Border { color: if s.on { pp.ok_line } else { pp.line2 }, width: 1.0, radius: 7.0.into() },
                text_color: if s.on { pp.ok } else { pp.muted2 },
                ..Default::default()
            }
        })
        .on_press(Msg::Skill(SkillMsg::Toggle(s.id.clone(), !s.on)));

    let use_btn = button(text(if picked { "Đã gắn" } else { "Dùng" }).size(11.5).font(SEMI))
        .padding([4, 10])
        .style(if picked { outline } else { ink_pill })
        .on_press(if picked { Msg::Skill(SkillMsg::UnpickForChat(s.id.clone())) } else { Msg::Skill(SkillMsg::PickForChat(s.id.clone())) });

    let mut head_line = row![
        text(s.name.as_str()).size(13.5).font(BOLD).color(if s.on { p.ink } else { p.muted }),
        mode_tag,
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if !s.risks.is_empty() {
        head_line = head_line.push(tag(format!("{} cảnh báo", s.risks.len()), p.danger, p.danger_bg));
    }
    head_line = head_line.push(Space::new().width(Length::Fill)).push(use_btn).push(toggle_btn);

    let mut col = column![head_line].spacing(4);
    if !s.desc.is_empty() {
        col = col.push(text(s.desc.as_str()).size(12).color(p.muted));
    }
    if !s.risks.is_empty() {
        let warn: String = s.risks.iter().map(|r| r.message.as_str()).collect::<Vec<_>>().join(" · ");
        col = col.push(text(format!("⚠ {warn}")).size(11.5).color(p.danger));
    }
    if s.src == SkillSrc::User {
        let del_sure = a.skills.del_sure.as_deref() == Some(s.id.as_str());
        let del_btn = button(text(if del_sure { "Bấm lần nữa để xoá" } else { "Xoá" }).size(11.5).color(p.danger))
            .padding([2, 8])
            .style(flat)
            .on_press(if del_sure { Msg::Skill(SkillMsg::DeleteConfirm(s.id.clone())) } else { Msg::Skill(SkillMsg::DeleteAsk(s.id.clone())) });
        col = col.push(row![
            button(text("Sửa").size(11.5).color(p.blue)).padding([2, 8]).style(flat).on_press(Msg::Skill(SkillMsg::EditForm(s.id.clone()))),
            del_btn,
            Space::new().width(Length::Fill),
            text(format!("{} B", s.bytes)).size(11).color(p.muted2),
        ].spacing(4).align_y(Alignment::Center));
    }

    container(col).padding([10, 12]).width(Length::Fill).style(panel(p.card, 10.0, Some(p.hair))).into()
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.skills.open {
        return None;
    }
    let p = pal();
    let sk = &a.skills;

    let head = row![
        column![
            text("Kỹ năng AI (Skills)").size(18).font(BOLD).color(p.ink),
            text("3 nguồn: Của bạn · 24 có sẵn (offline) · Trên máy (.claude/.codex/.agents — mặc định tắt)").size(12.5).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Skill(SkillMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let inner: Element<Msg> = if let Some(f) = &sk.form {
        column![
            text(if f.id.is_some() { "Sửa kỹ năng" } else { "Tự viết kỹ năng mới" }).size(15).font(SEMI).color(p.ink),
            text_input("Tên kỹ năng (vd: Báo cáo tháng công ty)", &f.name)
                .on_input(|s| Msg::Skill(SkillMsg::FormName(s)))
                .padding([8, 10])
                .size(13.5)
                .style(input),
            row![
                text_input("Mô tả ngắn (AI dựa vào đây để chọn đúng lúc)", &f.desc)
                    .on_input(|s| Msg::Skill(SkillMsg::FormDesc(s)))
                    .padding([8, 10])
                    .size(13)
                    .width(Length::FillPortion(3))
                    .style(input),
                text_input("Nhóm", &f.group)
                    .on_input(|s| Msg::Skill(SkillMsg::FormGroup(s)))
                    .padding([8, 10])
                    .size(13)
                    .width(Length::FillPortion(1))
                    .style(input),
            ]
            .spacing(8),
            text("Hướng dẫn (SKILL.md) — ≤ 4 KB sẽ tự nhúng thẳng khi bạn chọn dùng trong chat").size(12).color(p.muted2),
            container(
                text_editor(&f.guide)
                    .placeholder("Viết hướng dẫn rõ ràng cho trợ lý AI…")
                    .on_action(|act| Msg::Skill(SkillMsg::FormGuide(act)))
                    .size(13.5)
                    .height(Length::Fill)
                    .padding([8, 10])
                    .style(editor_plain),
            )
            .height(Length::Fill)
            .width(Length::Fill)
            .style(panel(p.surface2, 8.0, Some(p.line2))),
            row![
                if let Some(e) = &sk.error { text(e.as_str()).size(12.5).color(p.danger).width(Length::Fill) } else { text("").width(Length::Fill) },
                button(text("Huỷ").size(13)).padding([7, 14]).style(outline).on_press(Msg::Skill(SkillMsg::FormCancel)),
                button(text("Lưu kỹ năng").size(13).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::Skill(SkillMsg::FormSave)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .height(Length::Fill)
        .into()
    } else {
        let q = sk.search.trim().to_lowercase();
        let filtered: Vec<&SkillInfo> = sk
            .list
            .iter()
            .filter(|s| q.is_empty() || s.name.to_lowercase().contains(&q) || s.desc.to_lowercase().contains(&q) || s.group.to_lowercase().contains(&q) || s.id.to_lowercase().contains(&q))
            .collect();

        let toolbar = row![
            text_input("Tìm kỹ năng…", &sk.search)
                .on_input(|s| Msg::Skill(SkillMsg::Search(s)))
                .padding([7, 10])
                .size(13)
                .width(Length::Fill)
                .style(input),
            button(text("Nhập file").size(13).font(SEMI)).padding([7, 12]).style(outline).on_press(Msg::Skill(SkillMsg::ImportPick)),
            button(text("Tự viết").size(13).font(SEMI)).padding([7, 14]).style(ink_pill).on_press(Msg::Skill(SkillMsg::NewForm)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut body = column![].spacing(8);
        if let Some(st) = &sk.status {
            body = body.push(container(text(st.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.ok_bg, 8.0, Some(p.ok_line))));
        }
        if let Some(e) = &sk.error {
            body = body.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        }

        let user_items: Vec<&SkillInfo> = filtered.iter().copied().filter(|s| s.src == SkillSrc::User).collect();
        let app_items: Vec<&SkillInfo> = filtered.iter().copied().filter(|s| s.src == SkillSrc::App).collect();
        let machine_items: Vec<&SkillInfo> = filtered.iter().copied().filter(|s| s.src == SkillSrc::Machine).collect();

        for (title, items) in [
            ("Của bạn", user_items),
            ("Có sẵn (tích hợp offline)", app_items),
            ("Có trên máy này (mặc định tắt)", machine_items),
        ] {
            if items.is_empty() {
                continue;
            }
            body = body.push(container(text(format!("{title} ({})", items.len())).size(11.5).font(BOLD).color(p.muted2)).padding(iced::Padding { top: 8.0, right: 0.0, bottom: 2.0, left: 2.0 }));
            for it in items {
                body = body.push(skill_row(a, it));
            }
        }

        if filtered.is_empty() {
            body = body.push(container(text("Không tìm thấy kỹ năng phù hợp.").size(13).color(p.muted)).padding(24).center_x(Length::Fill));
        }

        column![
            toolbar,
            scrollable(body.padding(iced::Padding { top: 4.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill),
            row![
                text(format!("Đã gắn {} / 6 kỹ năng vào khung chat", a.ai.picked_skills.len())).size(12).color(p.muted2),
                Space::new().width(Length::Fill),
                button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Skill(SkillMsg::Close)),
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .height(Length::Fill)
        .into()
    };

    let mw = (a.size.width * 0.88).clamp(540.0, 940.0);
    let mh = (a.size.height * 0.84).clamp(400.0, 760.0);
    let modal = container(
        column![
            head,
            container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
            inner,
        ]
        .spacing(12)
        .width(mw)
        .height(mh),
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
    .on_press(Msg::Skill(SkillMsg::Close));

    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}
