//! Hộp thoại Quản lý Kỹ năng AI (3 nguồn: Của bạn / 24 Có sẵn / Có trên máy) +
//! tab **Thử nghiệm (Sandbox / Eval)** chạy thử trên bản sao trong RAM của 1 slide mẫu,
//! đo token (`system`/`skill`/`input`/`output`), cảnh báo `SKILL.md > 8.000` ký tự,
//! xem diff chữ thuần / HTML, tuỳ chọn chụp ảnh *Xem hình*, và *Áp dụng* bọc trong `Turn`.

use super::style::*;
use crate::app::{App, Msg};
use ai::library::{SkillInfo, SkillSrc};
use ai::sandbox::{DiffKind, SandboxRequest, SandboxResult, LONG_SKILL_WARN_CHARS};
use ai::CancellationToken;
use iced::widget::{button, column, container, image, mouse_area, pick_list, row, scrollable, stack, text, text_editor, text_input, Column, Space};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkillTab {
    #[default]
    Library,
    Sandbox,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PickOpt {
    id: String,
    label: String,
}
impl std::fmt::Display for PickOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SlideOpt {
    num: usize,
    label: String,
}
impl std::fmt::Display for SlideOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
pub enum SkillMsg {
    Open,
    Close,
    Tab(SkillTab),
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
    // Sandbox / Eval
    SandboxOpen(String),
    SandboxSkill(String),
    SandboxSlide(usize),
    SandboxAccount(String),
    SandboxPrompt(String),
    SandboxRun,
    SandboxCancel,
    SandboxDone(Result<SandboxResult, String>),
    SandboxDiffMode(bool), // true = HTML diff, false = chữ thuần
    SandboxPreview,
    SandboxPreviewDone(Result<Vec<u8>, String>),
    SandboxApply,
    SandboxUndo,
}

pub struct SkillForm {
    pub id: Option<String>,
    pub name: String,
    pub desc: String,
    pub group: String,
    pub guide: text_editor::Content,
}

#[derive(Default)]
pub struct SandboxState {
    pub skill_id: String,
    pub slide_num: usize,
    pub account_id: Option<String>,
    pub prompt: String,
    pub running: bool,
    pub cancel: Option<CancellationToken>,
    pub result: Option<SandboxResult>,
    pub show_html_diff: bool,
    pub preview_busy: bool,
    pub preview_img: Option<image::Handle>,
    pub last_undo: Option<String>,
    pub status: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct SkillState {
    pub open: bool,
    pub tab: SkillTab,
    pub list: Vec<SkillInfo>,
    pub search: String,
    pub form: Option<SkillForm>,
    pub del_sure: Option<String>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub sandbox: SandboxState,
}

impl SkillState {
    pub fn refresh(&mut self, svc: &ai::AiService) {
        self.list = svc.skills_list();
    }
}

fn ensure_sandbox_defaults(a: &mut App) {
    if a.skills.sandbox.skill_id.is_empty() {
        if let Some(first) = a.skills.list.iter().find(|s| s.on).or_else(|| a.skills.list.first()) {
            a.skills.sandbox.skill_id = first.id.clone();
        }
    }
    let total = a.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0);
    if total > 0 && (a.skills.sandbox.slide_num == 0 || a.skills.sandbox.slide_num > total) {
        a.skills.sandbox.slide_num = (a.idx + 1).clamp(1, total);
    }
    if a.skills.sandbox.account_id.is_none() && !a.ai.account.is_empty() {
        a.skills.sandbox.account_id = Some(a.ai.account.clone());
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
            ensure_sandbox_defaults(a);
            a.sync()
        }
        SkillMsg::Close => {
            a.skills.open = false;
            a.skills.form = None;
            a.skills.del_sure = None;
            a.sync()
        }
        SkillMsg::Tab(t) => {
            a.skills.tab = t;
            a.skills.form = None;
            if t == SkillTab::Sandbox {
                ensure_sandbox_defaults(a);
            }
            iced::Task::none()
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
        // ───── Sandbox / Eval ─────
        SkillMsg::SandboxOpen(skill_id) => {
            a.skills.form = None;
            a.skills.tab = SkillTab::Sandbox;
            a.skills.sandbox.skill_id = skill_id;
            a.skills.sandbox.error = None;
            a.skills.sandbox.status = None;
            ensure_sandbox_defaults(a);
            iced::Task::none()
        }
        SkillMsg::SandboxSkill(id) => {
            a.skills.sandbox.skill_id = id;
            a.skills.sandbox.error = None;
            iced::Task::none()
        }
        SkillMsg::SandboxSlide(num) => {
            a.skills.sandbox.slide_num = num;
            a.skills.sandbox.preview_img = None;
            iced::Task::none()
        }
        SkillMsg::SandboxAccount(id) => {
            a.skills.sandbox.account_id = (!id.is_empty()).then_some(id);
            iced::Task::none()
        }
        SkillMsg::SandboxPrompt(s) => {
            a.skills.sandbox.prompt = s;
            iced::Task::none()
        }
        SkillMsg::SandboxRun => {
            if a.skills.sandbox.running {
                return iced::Task::none();
            }
            if a.deck.is_none() {
                a.skills.sandbox.error = Some("Mở 1 bộ slide trước để chọn slide mẫu.".into());
                return iced::Task::none();
            }
            ensure_sandbox_defaults(a);
            let entry = match a.ai.svc.library().find(&a.skills.sandbox.skill_id) {
                Ok(e) => e,
                Err(e) => {
                    a.skills.sandbox.error = Some(e);
                    return iced::Task::none();
                }
            };
            let prompt = a.skills.sandbox.prompt.trim().to_string();
            if prompt.is_empty() {
                a.skills.sandbox.error = Some("Nhập yêu cầu ngắn (vd: Rút gọn còn 3 gạch đầu dòng súc tích).".into());
                return iced::Task::none();
            }
            let cancel = CancellationToken::new();
            let req = SandboxRequest {
                skill_id: entry.info.id,
                skill_name: entry.info.name,
                skill_body: entry.body,
                skill_risks: entry.info.risks,
                slide_num: a.skills.sandbox.slide_num,
                slide_file: String::new(),
                prompt,
                account_id: a.skills.sandbox.account_id.clone(),
            };
            a.skills.sandbox.running = true;
            a.skills.sandbox.cancel = Some(cancel.clone());
            a.skills.sandbox.error = None;
            a.skills.sandbox.status = Some("Đang chạy thử trên bản sao trong RAM (không chạm file gốc)…".into());
            a.skills.sandbox.preview_img = None;
            let svc = a.ai.svc.clone();
            iced::Task::perform(async move { svc.sandbox_eval(req, cancel).await }, |r| Msg::Skill(SkillMsg::SandboxDone(r)))
        }
        SkillMsg::SandboxCancel => {
            if let Some(c) = a.skills.sandbox.cancel.take() {
                c.cancel();
            }
            a.skills.sandbox.running = false;
            a.skills.sandbox.status = Some("Đã dừng thử nghiệm.".into());
            iced::Task::none()
        }
        SkillMsg::SandboxDone(res) => {
            a.skills.sandbox.running = false;
            a.skills.sandbox.cancel = None;
            match res {
                Ok(sr) => {
                    a.skills.sandbox.status = Some(format!("Hoàn tất trong {:.1}s bằng {} — {} token tổng.", sr.elapsed_ms as f64 / 1000.0, sr.account_label, sr.tokens.total));
                    a.skills.sandbox.error = sr.guard_error.clone().map(|e| format!("Cảnh báo an toàn (đã khoá nút Áp dụng): {e}"));
                    a.skills.sandbox.result = Some(sr);
                }
                Err(e) => {
                    a.skills.sandbox.status = None;
                    a.skills.sandbox.error = Some(e);
                }
            }
            iced::Task::none()
        }
        SkillMsg::SandboxDiffMode(html) => {
            a.skills.sandbox.show_html_diff = html;
            iced::Task::none()
        }
        SkillMsg::SandboxPreview => {
            let (Some(d), Some(sr)) = (a.deck.clone(), a.skills.sandbox.result.clone()) else {
                return iced::Task::none();
            };
            if a.skills.sandbox.preview_busy {
                return iced::Task::none();
            }
            a.skills.sandbox.preview_busy = true;
            a.skills.sandbox.status = Some("Đang chụp ảnh bản thử nghiệm (chạy Chrome nền)…".into());
            let cache_dir = a.dirs.cache.join("sandbox-preview");
            iced::Task::perform(
                async move { capture_sandbox_preview(&d.root, d.size, &sr.slide_file, &sr.after_html, &cache_dir).await },
                |r| Msg::Skill(SkillMsg::SandboxPreviewDone(r)),
            )
        }
        SkillMsg::SandboxPreviewDone(res) => {
            a.skills.sandbox.preview_busy = false;
            match res {
                Ok(png) => {
                    a.skills.sandbox.preview_img = Some(image::Handle::from_bytes(png));
                    a.skills.sandbox.status = Some("Đã chụp ảnh xem trước bản thử nghiệm (slide gốc vẫn nguyên vẹn).".into());
                    a.skills.sandbox.error = None;
                }
                Err(e) => {
                    a.skills.sandbox.error = Some(format!("Không chụp được ảnh xem trước: {e}"));
                }
            }
            iced::Task::none()
        }
        SkillMsg::SandboxApply => {
            let Some(sr) = a.skills.sandbox.result.clone() else {
                return iced::Task::none();
            };
            match a.ai.svc.sandbox_apply(&sr) {
                Ok(turn_id) => {
                    a.skills.sandbox.last_undo = Some(turn_id);
                    a.skills.sandbox.status = Some(format!("Đã áp dụng lên slide {} (bọc trong 1 lượt hoàn tác).", sr.slide_num));
                    a.skills.sandbox.error = None;
                    a.toast("Đã áp dụng kết quả Sandbox lên slide thật.");
                }
                Err(e) => a.skills.sandbox.error = Some(e),
            }
            iced::Task::none()
        }
        SkillMsg::SandboxUndo => {
            let Some(tid) = a.skills.sandbox.last_undo.take() else {
                return iced::Task::none();
            };
            match a.ai.svc.undo_review_turn(&tid) {
                Ok(()) => {
                    a.skills.sandbox.status = Some("Đã hoàn tác thay đổi vừa áp dụng từ Sandbox.".into());
                    a.toast("Đã hoàn tác thay đổi từ Sandbox.");
                }
                Err(e) => a.skills.sandbox.error = Some(e),
            }
            iced::Task::none()
        }
    }
}

/// Chỉ chạy khi người dùng bấm nút *Xem hình*: tạo bản sao tạm tối thiểu của bộ slide (kèm CSS/assets),
/// thay đúng file slide mẫu bằng `after_html`, chụp PNG 1 slide qua `capture::Capturer`, rồi xoá thư mục tạm.
async fn capture_sandbox_preview(
    deck_root: &std::path::Path,
    size: (u32, u32),
    slide_file: &str,
    after_html: &str,
    cache_root: &std::path::Path,
) -> Result<Vec<u8>, String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let tmp = cache_root.join(format!("run-{stamp}"));
    let _ = std::fs::remove_dir_all(&tmp);
    copy_dir_shallow_assets(deck_root, &tmp)?;
    let target = deck::resolve(&tmp, slide_file).ok_or("Đường dẫn slide không hợp lệ.")?;
    if let Some(p) = target.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    std::fs::write(&target, after_html).map_err(|e| e.to_string())?;
    let dj = serde_json::json!({ "title": "Sandbox", "size": [size.0, size.1], "slides": [{ "file": slide_file }] });
    std::fs::write(tmp.join("deck.json"), serde_json::to_vec(&dj).unwrap_or_default()).map_err(|e| e.to_string())?;
    let d = deck::load(&tmp).map_err(|e| e.to_string())?;
    let cap = capture::Capturer::launch(capture::LaunchOpts::default()).await.map_err(|e| e.to_string())?;
    let out = std::sync::Arc::new(std::sync::Mutex::new(None::<Vec<u8>>));
    let out2 = out.clone();
    let _ = cap
        .capture_slides(&d, &[0], &capture::CaptureOpts::ai_still(), &capture::Cancel::new(), move |_, r| {
            if let Ok(b) = r {
                if let Ok(mut g) = out2.lock() {
                    *g = Some(b);
                }
            }
        })
        .await;
    cap.close().await;
    let _ = std::fs::remove_dir_all(&tmp);
    out.lock().ok().and_then(|mut g| g.take()).ok_or_else(|| "Không nhận được ảnh từ trình duyệt nền.".into())
}

fn copy_dir_shallow_assets(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let assets_src = src.join("assets");
    if assets_src.is_dir() {
        copy_tree(&assets_src, &dst.join("assets"), 0)?;
    }
    Ok(())
}

fn copy_tree(src: &std::path::Path, dst: &std::path::Path, depth: usize) -> Result<(), String> {
    if depth > 4 {
        return Ok(());
    }
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let Ok(rd) = std::fs::read_dir(src) else { return Ok(()) };
    for e in rd.flatten() {
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let name = e.file_name();
        let to = dst.join(&name);
        if ft.is_dir() {
            copy_tree(&e.path(), &to, depth + 1)?;
        } else if ft.is_file() {
            let _ = std::fs::copy(e.path(), &to);
        }
    }
    Ok(())
}

fn tag<'a>(label: impl Into<String>, fg: Color, bg: Color) -> Element<'a, Msg> {
    container(text(label.into()).size(10.5).font(SEMI).color(fg))
        .padding([2, 6])
        .style(panel(bg, 999.0, None))
        .into()
}

fn tab_btn<'a>(label: impl Into<String>, on: bool, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    button(text(label.into()).size(12.5).font(if on { BOLD } else { SEMI }).color(if on { p.acc } else { p.muted }))
        .padding([6, 12])
        .style(move |_, st| {
            let pp = pal();
            let hov = matches!(st, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if on { pp.acc_soft } else if hov { pp.hov } else { pp.surface2 }.into()),
                border: Border { color: if on { pp.acc } else { pp.line2 }, width: 1.0, radius: 8.0.into() },
                text_color: if on { pp.acc } else { pp.muted },
                ..Default::default()
            }
        })
        .on_press(m)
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

    let eval_btn = button(text("Thử").size(11.5).font(SEMI).color(p.blue))
        .padding([4, 9])
        .style(outline)
        .on_press(Msg::Skill(SkillMsg::SandboxOpen(s.id.clone())));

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
    head_line = head_line.push(Space::new().width(Length::Fill)).push(eval_btn).push(use_btn).push(toggle_btn);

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

fn sandbox_view(a: &App) -> Element<'_, Msg> {
    let p = pal();
    let sb = &a.skills.sandbox;

    let skill_opts: Vec<PickOpt> = a.skills.list.iter().map(|s| PickOpt { id: s.id.clone(), label: format!("{} ({} B)", s.name, s.bytes) }).collect();
    let cur_skill = skill_opts.iter().find(|o| o.id == sb.skill_id).cloned();

    let slide_opts: Vec<SlideOpt> = a
        .deck
        .as_ref()
        .map(|d| {
            d.slides
                .iter()
                .enumerate()
                .map(|(i, s)| SlideOpt { num: i + 1, label: format!("Slide {} — {}", i + 1, if s.title.is_empty() { s.file.as_str() } else { s.title.as_str() }) })
                .collect()
        })
        .unwrap_or_default();
    let cur_slide = slide_opts.iter().find(|o| o.num == sb.slide_num).cloned();

    let acc_opts: Vec<PickOpt> = a
        .ai
        .accounts
        .iter()
        .map(|x| {
            let ok = x["status"]["loggedIn"].as_bool().unwrap_or(false) || x["status"]["pending"].as_bool().unwrap_or(false);
            PickOpt {
                id: x["id"].as_str().unwrap_or("").into(),
                label: format!("{}{}", x["label"].as_str().unwrap_or(""), if ok { "" } else { " · chưa nối" }),
            }
        })
        .collect();
    let cur_acc = sb.account_id.as_deref().and_then(|id| acc_opts.iter().find(|o| o.id == id).cloned());

    let selected_info = a.skills.list.iter().find(|s| s.id == sb.skill_id);
    let long_warn = selected_info.and_then(|s| (s.bytes > LONG_SKILL_WARN_CHARS).then(|| format!("⚠ Kỹ năng này khá dài ({} B > 8.000) — nên rút gọn để tiết kiệm token.", s.bytes)));

    let controls = column![
        row![
            column![
                text("Kỹ năng thử nghiệm").size(11.5).font(SEMI).color(p.muted2),
                pick_list(skill_opts, cur_skill, |o: PickOpt| Msg::Skill(SkillMsg::SandboxSkill(o.id)))
                    .placeholder("Chọn kỹ năng")
                    .text_size(12.5)
                    .padding([6, 9])
                    .width(Length::Fill)
                    .menu_style(menu_style),
            ]
            .spacing(3)
            .width(Length::FillPortion(2)),
            column![
                text("Slide mẫu (chỉ chép trong RAM)").size(11.5).font(SEMI).color(p.muted2),
                pick_list(slide_opts, cur_slide, |o: SlideOpt| Msg::Skill(SkillMsg::SandboxSlide(o.num)))
                    .placeholder(if a.deck.is_some() { "Chọn slide" } else { "Chưa mở bộ slide" })
                    .text_size(12.5)
                    .padding([6, 9])
                    .width(Length::Fill)
                    .menu_style(menu_style),
            ]
            .spacing(3)
            .width(Length::FillPortion(2)),
            column![
                text("Tài khoản AI").size(11.5).font(SEMI).color(p.muted2),
                pick_list(acc_opts, cur_acc, |o: PickOpt| Msg::Skill(SkillMsg::SandboxAccount(o.id)))
                    .placeholder("Tự chọn nhanh/rẻ")
                    .text_size(12.5)
                    .padding([6, 9])
                    .width(Length::Fill)
                    .menu_style(menu_style),
            ]
            .spacing(3)
            .width(Length::FillPortion(2)),
        ]
        .spacing(8),
        row![
            text_input("Prompt ngắn để thử kỹ năng (vd: Cô đọng lại thành 3 ý chính dễ nhớ)", &sb.prompt)
                .on_input(|s| Msg::Skill(SkillMsg::SandboxPrompt(s)))
                .on_submit(Msg::Skill(SkillMsg::SandboxRun))
                .padding([8, 10])
                .size(13)
                .width(Length::Fill)
                .style(input),
            if sb.running {
                Element::from(button(text("Dừng").size(13).font(SEMI).color(p.danger)).padding([8, 16]).style(outline).on_press(Msg::Skill(SkillMsg::SandboxCancel)))
            } else {
                Element::from(button(text("Chạy thử").size(13).font(SEMI)).padding([8, 18]).style(ink_pill).on_press(Msg::Skill(SkillMsg::SandboxRun)))
            },
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    let mut body = Column::new().spacing(8);
    if let Some(lw) = long_warn {
        body = body.push(container(text(lw).size(12).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
    }
    if let Some(st) = &sb.status {
        body = body.push(container(text(st.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.ok_bg, 8.0, Some(p.ok_line))));
    }
    if let Some(e) = &sb.error {
        body = body.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
    }

    if let Some(sr) = &sb.result {
        let tok_bar = container(
            row![
                tag(format!("System: ~{}", sr.tokens.system), p.muted, p.surface2),
                tag(format!("Skill: ~{}", sr.tokens.skill), p.blue, p.blue_soft),
                tag(format!("Input: ~{}", sr.tokens.input), p.muted, p.surface2),
                tag(format!("Output: ~{}", sr.tokens.output), p.ok, p.ok_bg),
                tag(format!("Tổng: ~{} token", sr.tokens.total), p.acc, p.acc_soft),
                Space::new().width(Length::Fill),
                text(format!("{:.1}s", sr.elapsed_ms as f64 / 1000.0)).size(11.5).color(p.muted2),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(panel(p.card, 8.0, Some(p.hair)));
        body = body.push(tok_bar);

        if let Some(lw) = &sr.long_skill_warning {
            body = body.push(container(text(format!("⚠ {lw}")).size(12).color(p.danger)).padding([6, 10]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        }
        if !sr.guard_warnings.is_empty() {
            body = body.push(container(text(format!("Lưu ý: {}", sr.guard_warnings.join(" · "))).size(12).color(p.muted)).padding([6, 10]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.line))));
        }
        body = body.push(container(text(format!("Tóm tắt: {}", sr.summary)).size(12.5).font(SEMI).color(p.ink)).padding([7, 10]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.hair))));

        let mode_row = row![
            tab_btn("Diff chữ thuần", !sb.show_html_diff, Msg::Skill(SkillMsg::SandboxDiffMode(false))),
            tab_btn("Diff HTML", sb.show_html_diff, Msg::Skill(SkillMsg::SandboxDiffMode(true))),
            Space::new().width(Length::Fill),
            button(text(if sb.preview_busy { "Đang chụp…" } else { "Xem hình" }).size(12).font(SEMI))
                .padding([5, 11])
                .style(outline)
                .on_press(Msg::Skill(SkillMsg::SandboxPreview)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        body = body.push(mode_row);

        if let Some(img) = &sb.preview_img {
            body = body.push(
                container(image(img.clone()).width(Length::Fill).height(240).content_fit(ContentFit::Contain))
                    .padding(8)
                    .width(Length::Fill)
                    .style(panel(p.stage, 8.0, Some(p.hair))),
            );
        }

        let lines = if sb.show_html_diff { &sr.html_diff } else { &sr.text_diff };
        let mut diff_col = Column::new().spacing(2);
        for l in lines {
            let (prefix, bg, fg) = match l.kind {
                DiffKind::Same => (" ", Color::TRANSPARENT, p.muted),
                DiffKind::Del => ("−", p.danger_bg, p.danger),
                DiffKind::Add => ("+", p.ok_bg, p.ok),
            };
            diff_col = diff_col.push(
                container(text(format!("{prefix} {}", l.text)).size(12).color(fg))
                    .padding([2, 8])
                    .width(Length::Fill)
                    .style(fill(bg)),
            );
        }
        body = body.push(container(diff_col).padding(8).width(Length::Fill).style(panel(p.card, 8.0, Some(p.hair))));
    } else {
        body = body.push(
            container(
                column![
                    text("Sandbox an toàn trong RAM").size(14).font(BOLD).color(p.ink),
                    text("Chọn 1 kỹ năng + 1 slide mẫu, gõ prompt ngắn rồi bấm Chạy thử.\nKhông ghi đè slide gốc, không chụp ảnh tự động để nhẹ máy yếu.").size(12.5).color(p.muted),
                ]
                .spacing(6)
                .align_x(Alignment::Center),
            )
            .padding(32)
            .center_x(Length::Fill)
            .style(panel(p.surface2, 10.0, Some(p.hair))),
        );
    }

    let can_apply = sb.result.as_ref().is_some_and(|r| r.guard_error.is_none()) && !sb.running;
    let apply_btn = {
        let b = button(text("Áp dụng lên slide thật").size(12.5).font(SEMI)).padding([7, 14]).style(ink_pill);
        if can_apply { b.on_press(Msg::Skill(SkillMsg::SandboxApply)) } else { b }
    };

    let mut foot = row![text("Mọi thay đổi chỉ áp dụng khi bạn bấm Áp dụng (bọc trong 1 Turn hoàn tác).").size(11.5).color(p.muted2), Space::new().width(Length::Fill)].spacing(8).align_y(Alignment::Center);
    if sb.last_undo.is_some() {
        foot = foot.push(button(text("Hoàn tác vừa áp dụng").size(12.5).color(p.danger)).padding([7, 12]).style(outline).on_press(Msg::Skill(SkillMsg::SandboxUndo)));
    }
    foot = foot.push(apply_btn).push(button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Skill(SkillMsg::Close)));

    column![
        controls,
        scrollable(body.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill),
        foot,
    ]
    .spacing(10)
    .height(Length::Fill)
    .into()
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
            text("3 nguồn: Của bạn · 24 có sẵn · Trên máy (.claude/.codex/.agents — mặc định tắt) · Sandbox thử nghiệm").size(12.5).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Skill(SkillMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let tabs_bar = row![
        tab_btn(format!("Thư viện ({})", sk.list.len()), sk.tab == SkillTab::Library, Msg::Skill(SkillMsg::Tab(SkillTab::Library))),
        tab_btn("Thử nghiệm (Sandbox)", sk.tab == SkillTab::Sandbox, Msg::Skill(SkillMsg::Tab(SkillTab::Sandbox))),
        Space::new().width(Length::Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let inner: Element<Msg> = if sk.tab == SkillTab::Sandbox {
        sandbox_view(a)
    } else if let Some(f) = &sk.form {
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

    let mw = (a.size.width * 0.90).clamp(580.0, 980.0);
    let mh = (a.size.height * 0.86).clamp(420.0, 780.0);
    let modal = container(
        column![
            head,
            tabs_bar,
            container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
            inner,
        ]
        .spacing(10)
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
