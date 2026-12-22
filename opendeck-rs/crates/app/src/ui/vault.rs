//! Giao diện Kho tài sản offline (Asset Vault): `<dataDir>/vault/` (`index.json` + `assets/`).
//! Hỗ trợ 3 loại tài sản: SVG minh hoạ, Block bố cục HTML sạch, Ảnh offline (≤ 5 MB).
//! Chèn thẳng vào slide đang sửa (**0 token**), lọc an toàn qua cả `deck::vault` lẫn `ai::guard::scan()`,
//! và sẵn sàng xuất/nhập gói `.zip` cho Brand Kit `.odkit` (GĐ 3a).

use super::style::*;
use crate::app::{App, Msg, Page};
use deck::vault::{self, Vault, VaultItem, VaultKind, DEFAULT_TAGS};
use iced::widget::{button, column, container, image, mouse_area, row, scrollable, stack, svg, text, text_editor, text_input, Column, Row, Space};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum VaultMsg {
    Open,
    Close,
    Search(String),
    FilterKind(Option<VaultKind>),
    FilterTag(Option<String>),
    SeedSamples,
    PickFiles,
    FilesLoaded(Vec<PathBuf>),
    CaptureSelected,
    NewTextForm(VaultKind),
    EditMeta(String),
    FormCancel,
    FormName(String),
    FormKind(VaultKind),
    FormTags(String),
    FormBody(text_editor::Action),
    FormSave,
    Insert(String),
    DeleteAsk(String),
    DeleteConfirm(String),
    ExportPack,
    ExportPackTo(Option<PathBuf>),
    ImportPack,
    ImportPackFrom(Option<PathBuf>),
}

pub struct VaultForm {
    /// `Some(id)` nếu đang sửa tên/tag tài sản có sẵn; `None` nếu thêm mới SVG/HTML.
    pub edit_id: Option<String>,
    pub name: String,
    pub kind: VaultKind,
    pub tags: String,
    pub body: text_editor::Content,
}

pub struct VaultState {
    pub open: bool,
    pub items: Vec<VaultItem>,
    pub tags: Vec<String>,
    pub search: String,
    pub kind_filter: Option<VaultKind>,
    pub tag_filter: Option<String>,
    pub form: Option<VaultForm>,
    pub del_sure: Option<String>,
    pub status: Option<String>,
    pub error: Option<String>,
    /// Cache ảnh xem trước SVG/PNG/JPG/WebP theo `id` (siêu nhẹ, không cần WebView2).
    svg_cache: HashMap<String, svg::Handle>,
    img_cache: HashMap<String, image::Handle>,
}

impl Default for VaultState {
    fn default() -> Self {
        Self {
            open: false,
            items: Vec::new(),
            tags: DEFAULT_TAGS.iter().map(|t| (*t).to_string()).collect(),
            search: String::new(),
            kind_filter: None,
            tag_filter: None,
            form: None,
            del_sure: None,
            status: None,
            error: None,
            svg_cache: HashMap::new(),
            img_cache: HashMap::new(),
        }
    }
}

impl VaultState {
    pub fn refresh(&mut self, data_dir: &std::path::Path) {
        let v = Vault::new(data_dir);
        self.items = v.list();
        self.tags = v.all_tags();
        self.svg_cache.clear();
        self.img_cache.clear();
        for it in &self.items {
            if let Ok(bytes) = v.read_bytes(&it.id) {
                match it.kind {
                    VaultKind::Svg => {
                        self.svg_cache.insert(it.id.clone(), svg::Handle::from_memory(bytes));
                    }
                    VaultKind::Image => {
                        self.img_cache.insert(it.id.clone(), image::Handle::from_bytes(bytes));
                    }
                    VaultKind::Html => {}
                }
            }
        }
    }
}

fn kind_key(k: VaultKind) -> &'static str {
    match k {
        VaultKind::Svg => "svg",
        VaultKind::Html => "html",
        VaultKind::Image => "image",
    }
}

fn fmt_bytes(b: usize) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{:.2} MB", b as f64 / (1024.0 * 1024.0))
    }
}

fn chip<'a>(label: impl Into<String>, on: bool, m: Msg) -> Element<'a, Msg> {
    let p = pal();
    button(text(label.into()).size(11.5).font(if on { BOLD } else { MEDIUM }).color(if on { p.acc } else { p.muted }))
        .padding([4, 10])
        .style(move |_, st| {
            let pp = pal();
            let hov = matches!(st, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(if on { pp.acc_soft } else if hov { pp.hov } else { pp.surface2 }.into()),
                border: Border { color: if on { pp.acc } else { pp.line2 }, width: 1.0, radius: 999.0.into() },
                text_color: if on { pp.acc } else { pp.muted },
                ..Default::default()
            }
        })
        .on_press(m)
        .into()
}

pub fn update(a: &mut App, msg: VaultMsg) -> iced::Task<Msg> {
    match msg {
        VaultMsg::Open => {
            a.menu = None;
            a.vault.open = true;
            a.vault.error = None;
            a.vault.status = None;
            a.vault.del_sure = None;
            a.vault.refresh(&a.dirs.data);
            a.sync()
        }
        VaultMsg::Close => {
            a.vault.open = false;
            a.vault.form = None;
            a.vault.del_sure = None;
            a.sync()
        }
        VaultMsg::Search(s) => {
            a.vault.search = s;
            iced::Task::none()
        }
        VaultMsg::FilterKind(k) => {
            a.vault.kind_filter = k;
            iced::Task::none()
        }
        VaultMsg::FilterTag(t) => {
            a.vault.tag_filter = if a.vault.tag_filter == t { None } else { t };
            iced::Task::none()
        }
        VaultMsg::SeedSamples => {
            let v = Vault::new(&a.dirs.data);
            match v.seed_samples() {
                Ok(n) => {
                    a.vault.refresh(&a.dirs.data);
                    a.vault.status = Some(format!("Đã nạp {n} mẫu SVG minh hoạ offline (0 token)."));
                    a.vault.error = None;
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::PickFiles => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Thêm vào Kho tài sản offline")
                    .add_filter("Tài sản hỗ trợ", &["svg", "html", "htm", "png", "jpg", "jpeg", "webp"])
                    .pick_files()
                    .await
                    .map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect())
                    .unwrap_or_default()
            },
            |v| Msg::Vault(VaultMsg::FilesLoaded(v)),
        ),
        VaultMsg::FilesLoaded(paths) => {
            if paths.is_empty() {
                return iced::Task::none();
            }
            let v = Vault::new(&a.dirs.data);
            let mut added = Vec::new();
            let mut errs = Vec::new();
            for p in paths {
                let fname = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let stem = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Tài sản".into());
                let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                let bytes = match std::fs::read(&p) {
                    Ok(b) => b,
                    Err(e) => {
                        errs.push(format!("{fname}: {e}"));
                        continue;
                    }
                };
                let res = match ext.as_str() {
                    "svg" => std::str::from_utf8(&bytes)
                        .map_err(|_| "File SVG không phải UTF-8.".to_string())
                        .and_then(|s| {
                            ai::guard::check_vault_fragment("svg", s)?;
                            v.add_text(&stem, VaultKind::Svg, vec!["icon".into()], s)
                        }),
                    "html" | "htm" => std::str::from_utf8(&bytes)
                        .map_err(|_| "File HTML không phải UTF-8.".to_string())
                        .and_then(|s| {
                            ai::guard::check_vault_fragment("html", s)?;
                            v.add_text(&stem, VaultKind::Html, vec![], s)
                        }),
                    "png" | "jpg" | "jpeg" | "webp" => v.add_image(&stem, &fname, vec![], &bytes),
                    _ => Err("Chỉ hỗ trợ .svg, .html, .png, .jpg, .webp.".into()),
                };
                match res {
                    Ok(it) => added.push(it.name),
                    Err(e) => errs.push(format!("{fname}: {e}")),
                }
            }
            if !added.is_empty() {
                a.vault.refresh(&a.dirs.data);
                a.vault.status = Some(format!("Đã thêm {} tài sản: {}", added.len(), added.join(", ")));
            }
            a.vault.error = (!errs.is_empty()).then(|| errs.join("\n"));
            iced::Task::none()
        }
        VaultMsg::CaptureSelected => {
            if a.page != Page::Edit || a.deck.is_none() {
                a.toast("Mở màn Chỉnh sửa và chọn 1 khối trên slide để lưu vào Kho.");
                return iced::Task::none();
            }
            a.vault.open = false;
            a.menu = None;
            let js = crate::web::call("edit_cmd", &["captureSel".into(), "{}".into()]);
            iced::Task::batch([a.sync(), crate::web::with(a.main, crate::web::Slot::Edit, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); })])
        }
        VaultMsg::NewTextForm(kind) => {
            a.vault.error = None;
            a.vault.status = None;
            a.vault.form = Some(VaultForm {
                edit_id: None,
                name: String::new(),
                kind: if kind == VaultKind::Image { VaultKind::Svg } else { kind },
                tags: if kind == VaultKind::Svg { "icon".into() } else { "quy trình".into() },
                body: text_editor::Content::new(),
            });
            iced::Task::none()
        }
        VaultMsg::EditMeta(id) => {
            if let Some(it) = a.vault.items.iter().find(|x| x.id == id) {
                a.vault.error = None;
                a.vault.form = Some(VaultForm {
                    edit_id: Some(it.id.clone()),
                    name: it.name.clone(),
                    kind: it.kind,
                    tags: it.tags.join(", "),
                    body: text_editor::Content::new(),
                });
            }
            iced::Task::none()
        }
        VaultMsg::FormCancel => {
            a.vault.form = None;
            iced::Task::none()
        }
        VaultMsg::FormName(s) => {
            if let Some(f) = a.vault.form.as_mut() { f.name = s; }
            iced::Task::none()
        }
        VaultMsg::FormKind(k) => {
            if let Some(f) = a.vault.form.as_mut() { f.kind = k; }
            iced::Task::none()
        }
        VaultMsg::FormTags(s) => {
            if let Some(f) = a.vault.form.as_mut() { f.tags = s; }
            iced::Task::none()
        }
        VaultMsg::FormBody(act) => {
            if let Some(f) = a.vault.form.as_mut() { f.body.perform(act); }
            iced::Task::none()
        }
        VaultMsg::FormSave => {
            let Some(f) = a.vault.form.as_ref() else { return iced::Task::none() };
            let v = Vault::new(&a.dirs.data);
            let tags = vault::parse_tags_csv(&f.tags);
            let res = if let Some(id) = f.edit_id.as_deref() {
                v.update_meta(id, &f.name, tags).map(|_| "Đã cập nhật thông tin tài sản.".to_string())
            } else {
                let raw = f.body.text();
                let clean = vault::strip_editor_attrs(&raw);
                ai::guard::check_vault_fragment(kind_key(f.kind), &clean)
                    .and_then(|_| v.add_text(&f.name, f.kind, tags, &clean))
                    .map(|it| format!("Đã lưu “{}” vào Kho offline.", it.name))
            };
            match res {
                Ok(msg) => {
                    a.vault.refresh(&a.dirs.data);
                    a.vault.form = None;
                    a.vault.error = None;
                    a.vault.status = Some(msg);
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::Insert(id) => {
            if a.deck.is_none() {
                a.vault.error = Some("Mở 1 bộ slide trước khi chèn tài sản.".into());
                return iced::Task::none();
            }
            if a.page != Page::Edit {
                a.vault.error = Some("Chuyển sang màn Chỉnh sửa để chèn tài sản trực tiếp vào slide (0 token).".into());
                return iced::Task::none();
            }
            let v = Vault::new(&a.dirs.data);
            let item = match v.find(&id) {
                Ok(it) => it,
                Err(e) => {
                    a.vault.error = Some(e);
                    return iced::Task::none();
                }
            };
            match item.kind {
                VaultKind::Svg | VaultKind::Html => {
                    let content = match v.read_text(&id) {
                        Ok(s) => s,
                        Err(e) => {
                            a.vault.error = Some(e);
                            return iced::Task::none();
                        }
                    };
                    if let Err(e) = ai::guard::check_vault_fragment(kind_key(item.kind), &content) {
                        a.vault.error = Some(e);
                        return iced::Task::none();
                    }
                    let html = vault::prepare_insert_html(item.kind, &content);
                    a.vault.open = false;
                    a.toast(format!("Đã chèn “{}” (0 token)", item.name));
                    let js = crate::web::call("edit_cmd", &["insertHtml".into(), serde_json::json!({"html": html}).to_string().into()]);
                    iced::Task::batch([a.sync(), crate::web::with(a.main, crate::web::Slot::Edit, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); })])
                }
                VaultKind::Image => {
                    let Some((slide_file, _)) = a.ed.loaded.clone() else {
                        a.vault.error = Some("Slide đang tải, thử chèn lại sau 1 giây.".into());
                        return iced::Task::none();
                    };
                    let bytes = match v.read_bytes(&id) {
                        Ok(b) => b,
                        Err(e) => {
                            a.vault.error = Some(e);
                            return iced::Task::none();
                        }
                    };
                    let filename = format!("{}.{}", item.id, item.ext);
                    let r = crate::web::EDITOR.lock().ok().and_then(|mut g| {
                        g.as_mut().map(|e| e.call("edit:upload", &[slide_file.into(), filename.into(), serde_json::Value::Array(bytes.into_iter().map(serde_json::Value::from).collect())]))
                    });
                    match r {
                        Some(r) if r["ok"].as_bool() == Some(true) => {
                            let path = r["path"].as_str().unwrap_or("").to_string();
                            a.vault.open = false;
                            a.toast(format!("Đã chèn ảnh “{}” (0 token)", item.name));
                            let js = crate::web::call("edit_cmd", &["addImage".into(), serde_json::json!({"path": path}).to_string().into()]);
                            iced::Task::batch([a.sync(), crate::web::with(a.main, crate::web::Slot::Edit, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); })])
                        }
                        Some(r) => {
                            a.vault.error = Some(r["error"].as_str().unwrap_or("Không chèn được ảnh vào bộ slide.").to_string());
                            iced::Task::none()
                        }
                        None => {
                            a.vault.error = Some("Trình sửa chưa sẵn sàng.".into());
                            iced::Task::none()
                        }
                    }
                }
            }
        }
        VaultMsg::DeleteAsk(id) => {
            a.vault.del_sure = Some(id);
            iced::Task::none()
        }
        VaultMsg::DeleteConfirm(id) => {
            a.vault.del_sure = None;
            let v = Vault::new(&a.dirs.data);
            match v.remove(&id) {
                Ok(()) => {
                    a.vault.refresh(&a.dirs.data);
                    a.vault.status = Some("Đã xoá tài sản khỏi Kho.".into());
                    a.vault.error = None;
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::ExportPack => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Xuất gói Kho tài sản (.zip)")
                    .set_file_name("opendeck-vault.zip")
                    .add_filter("Gói Kho tài sản", &["zip"])
                    .save_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            |p| Msg::Vault(VaultMsg::ExportPackTo(p)),
        ),
        VaultMsg::ExportPackTo(None) => iced::Task::none(),
        VaultMsg::ExportPackTo(Some(p)) => {
            let v = Vault::new(&a.dirs.data);
            match v.export_vault_pack(&p) {
                Ok(n) => {
                    a.vault.status = Some(format!("Đã xuất {n} tài sản ra {}", p.display()));
                    a.vault.error = None;
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::ImportPack => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Nhập gói Kho tài sản (.zip)")
                    .add_filter("Gói Kho tài sản", &["zip"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            |p| Msg::Vault(VaultMsg::ImportPackFrom(p)),
        ),
        VaultMsg::ImportPackFrom(None) => iced::Task::none(),
        VaultMsg::ImportPackFrom(Some(p)) => {
            let v = Vault::new(&a.dirs.data);
            match v.import_vault_pack(&p) {
                Ok(n) => {
                    a.vault.refresh(&a.dirs.data);
                    a.vault.status = Some(format!("Đã nhập {n} tài sản hợp lệ từ gói."));
                    a.vault.error = None;
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
    }
}

/// Xử lý thông điệp `vault-sel` từ `bridge::editor` sau khi người dùng bấm *Lưu khối chọn*.
pub fn on_editor_selection(a: &mut App, id: usize, tag: &str) -> iced::Task<Msg> {
    let Some((rel, _)) = a.ed.loaded.clone() else { return iced::Task::none() };
    let Some(d) = a.deck.clone() else { return iced::Task::none() };
    let Some(abs) = deck::resolve(&d.root, &rel) else { return iced::Task::none() };
    let Ok(html) = std::fs::read_to_string(&abs) else {
        a.toast("Không đọc được file slide hiện tại.");
        return iced::Task::none();
    };
    let Ok(raw) = edit::outer_of(&html, id) else {
        a.toast("Không lấy được HTML của phần tử đang chọn.");
        return iced::Task::none();
    };
    let clean = vault::strip_editor_attrs(&raw);
    let is_svg = tag.eq_ignore_ascii_case("svg") || clean.trim_start().to_ascii_lowercase().starts_with("<svg");
    let kind = if is_svg { VaultKind::Svg } else { VaultKind::Html };
    a.vault.open = true;
    a.vault.refresh(&a.dirs.data);
    a.vault.error = ai::guard::check_vault_fragment(kind_key(kind), &clean).err();
    a.vault.status = Some("Đã lấy khối đang chọn từ slide (đã gỡ thuộc tính tạm data-hp).".into());
    a.vault.form = Some(VaultForm {
        edit_id: None,
        name: if is_svg { "Hình SVG từ slide".into() } else { "Block bố cục từ slide".into() },
        kind,
        tags: if is_svg { "icon".into() } else { "quy trình".into() },
        body: text_editor::Content::with_text(&clean),
    });
    a.sync()
}

fn asset_card<'a>(a: &'a App, it: &'a VaultItem) -> Element<'a, Msg> {
    let p = pal();
    let preview: Element<Msg> = match it.kind {
        VaultKind::Svg => match a.vault.svg_cache.get(&it.id) {
            Some(h) => container(svg(h.clone()).width(Length::Fill).height(Length::Fill).content_fit(ContentFit::Contain))
                .width(Length::Fill)
                .height(92)
                .padding(8)
                .center_x(Length::Fill)
                .center_y(92)
                .style(panel(p.surface2, 8.0, Some(p.hair)))
                .into(),
            None => container(text("SVG").size(13).font(BOLD).color(p.muted)).height(92).center_x(Length::Fill).center_y(92).style(panel(p.surface2, 8.0, Some(p.hair))).into(),
        },
        VaultKind::Image => match a.vault.img_cache.get(&it.id) {
            Some(h) => container(image(h.clone()).width(Length::Fill).height(Length::Fill).content_fit(ContentFit::Contain))
                .width(Length::Fill)
                .height(92)
                .padding(4)
                .center_x(Length::Fill)
                .center_y(92)
                .style(panel(p.surface2, 8.0, Some(p.hair)))
                .into(),
            None => container(text("Ảnh").size(13).font(BOLD).color(p.muted)).height(92).center_x(Length::Fill).center_y(92).style(panel(p.surface2, 8.0, Some(p.hair))).into(),
        },
        VaultKind::Html => container(
            column![
                text("</>").size(18).font(BOLD).color(p.blue),
                text("Block bố cục HTML sạch").size(11).color(p.muted),
            ]
            .spacing(3)
            .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(92)
        .center_x(Length::Fill)
        .center_y(92)
        .style(panel(p.blue_soft, 8.0, Some(p.hair)))
        .into(),
    };

    let (fg, bg) = match it.kind {
        VaultKind::Svg => (p.acc, p.acc_soft),
        VaultKind::Html => (p.blue, p.blue_soft),
        VaultKind::Image => (p.ok, p.ok_bg),
    };
    let badge = container(text(it.kind.label()).size(10.0).font(BOLD).color(fg))
        .padding([2, 6])
        .style(panel(bg, 999.0, None));
    let tags_txt = if it.tags.is_empty() { "Chưa gắn tag".to_string() } else { it.tags.join(" · ") };
    let del_sure = a.vault.del_sure.as_deref() == Some(it.id.as_str());
    let del_btn = button(text(if del_sure { "Xác nhận?" } else { "Xoá" }).size(11.0).color(p.danger))
        .padding([3, 6])
        .style(flat)
        .on_press(if del_sure { Msg::Vault(VaultMsg::DeleteConfirm(it.id.clone())) } else { Msg::Vault(VaultMsg::DeleteAsk(it.id.clone())) });

    let actions = row![
        button(text("Chèn").size(11.5).font(SEMI)).padding([4, 11]).style(ink_pill).on_press(Msg::Vault(VaultMsg::Insert(it.id.clone()))),
        button(text("Sửa").size(11.0).color(p.blue)).padding([3, 6]).style(flat).on_press(Msg::Vault(VaultMsg::EditMeta(it.id.clone()))),
        Space::new().width(Length::Fill),
        del_btn,
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    container(
        column![
            preview,
            row![text(it.name.as_str()).size(12.5).font(BOLD).color(p.ink).width(Length::Fill), badge].spacing(6).align_y(Alignment::Center),
            row![text(tags_txt).size(11.0).color(p.muted).width(Length::Fill), text(fmt_bytes(it.bytes)).size(10.5).color(p.muted2)].spacing(6).align_y(Alignment::Center),
            actions,
        ]
        .spacing(6),
    )
    .padding(10)
    .width(Length::Fill)
    .style(panel(p.card, 10.0, Some(p.hair)))
    .into()
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.vault.open {
        return None;
    }
    let p = pal();
    let vt = &a.vault;

    let head = row![
        column![
            text("Kho tài sản offline (Asset Vault)").size(18).font(BOLD).color(p.ink),
            text("Lưu cục bộ SVG, block HTML sạch và ảnh (≤ 5 MB) · Chèn trực tiếp 0 token · Sẵn đóng gói .odkit").size(12.5).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Vault(VaultMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let inner: Element<Msg> = if let Some(f) = &vt.form {
        let is_edit = f.edit_id.is_some();
        let mut form_col = column![
            text(if is_edit { "Sửa tên & tag tài sản" } else { "Thêm tài sản SVG / HTML sạch" }).size(15).font(SEMI).color(p.ink),
            text_input("Tên tài sản (vd: Sơ đồ 3 bước xanh)", &f.name)
                .on_input(|s| Msg::Vault(VaultMsg::FormName(s)))
                .padding([8, 10])
                .size(13.5)
                .style(input),
            text_input("Tag (ngăn cách dấu phẩy, vd: quy trình, biểu đồ, icon)", &f.tags)
                .on_input(|s| Msg::Vault(VaultMsg::FormTags(s)))
                .padding([8, 10])
                .size(13)
                .style(input),
        ]
        .spacing(10);

        if !is_edit {
            form_col = form_col.push(
                row![
                    text("Loại:").size(12.5).color(p.muted),
                    chip("SVG minh hoạ", f.kind == VaultKind::Svg, Msg::Vault(VaultMsg::FormKind(VaultKind::Svg))),
                    chip("Block HTML sạch", f.kind == VaultKind::Html, Msg::Vault(VaultMsg::FormKind(VaultKind::Html))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
            form_col = form_col.push(text("Mọi SVG/HTML đều tự động lọc qua bộ quét guard::scan (chặn script, on*, iframe, URL ngoài).").size(11.5).color(p.muted2));
            form_col = form_col.push(
                container(
                    text_editor(&f.body)
                        .placeholder(if f.kind == VaultKind::Svg { "<svg viewBox=\"0 0 200 120\">...</svg>" } else { "<div class=\"card\">...</div>" })
                        .on_action(|act| Msg::Vault(VaultMsg::FormBody(act)))
                        .size(13)
                        .height(Length::Fill)
                        .padding([8, 10])
                        .style(editor_plain),
                )
                .height(Length::Fill)
                .width(Length::Fill)
                .style(panel(p.surface2, 8.0, Some(p.line2))),
            );
        } else {
            form_col = form_col.push(Space::new().height(Length::Fill));
        }

        if let Some(e) = &vt.error {
            form_col = form_col.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        }
        form_col = form_col.push(
            row![
                Space::new().width(Length::Fill),
                button(text("Huỷ").size(13)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::FormCancel)),
                button(text("Lưu vào Kho").size(13).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::Vault(VaultMsg::FormSave)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        form_col.height(Length::Fill).into()
    } else {
        let filtered = vault::filter_items(&vt.items, &vt.search, vt.kind_filter, vt.tag_filter.as_deref());

        let toolbar = row![
            text_input("Tìm tài sản (gõ không dấu cũng khớp)…", &vt.search)
                .on_input(|s| Msg::Vault(VaultMsg::Search(s)))
                .padding([7, 10])
                .size(13)
                .width(Length::Fill)
                .style(input),
            button(text("Nhập file").size(12.5).font(SEMI)).padding([7, 11]).style(outline).on_press(Msg::Vault(VaultMsg::PickFiles)),
            button(text("+ SVG/HTML").size(12.5).font(SEMI)).padding([7, 11]).style(ink_pill).on_press(Msg::Vault(VaultMsg::NewTextForm(VaultKind::Svg))),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let kind_row = row![
            chip("Tất cả", vt.kind_filter.is_none(), Msg::Vault(VaultMsg::FilterKind(None))),
            chip("SVG", vt.kind_filter == Some(VaultKind::Svg), Msg::Vault(VaultMsg::FilterKind(Some(VaultKind::Svg)))),
            chip("Block HTML", vt.kind_filter == Some(VaultKind::Html), Msg::Vault(VaultMsg::FilterKind(Some(VaultKind::Html)))),
            chip("Ảnh", vt.kind_filter == Some(VaultKind::Image), Msg::Vault(VaultMsg::FilterKind(Some(VaultKind::Image)))),
            Space::new().width(Length::Fill),
            button(text("Nhập .zip").size(11.5).color(p.muted)).padding([4, 9]).style(outline).on_press(Msg::Vault(VaultMsg::ImportPack)),
            button(text("Xuất .zip").size(11.5).color(p.muted)).padding([4, 9]).style(outline).on_press(Msg::Vault(VaultMsg::ExportPack)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut tag_row = Row::new().spacing(5).align_y(Alignment::Center);
        for t in vt.tags.iter().take(12) {
            let active = vt.tag_filter.as_deref() == Some(t.as_str());
            tag_row = tag_row.push(chip(format!("#{t}"), active, Msg::Vault(VaultMsg::FilterTag(Some(t.clone())))));
        }

        let mut body = Column::new().spacing(10);
        if let Some(st) = &vt.status {
            body = body.push(container(text(st.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.ok_bg, 8.0, Some(p.ok_line))));
        }
        if let Some(e) = &vt.error {
            body = body.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        }

        if filtered.is_empty() {
            let empty = column![
                text(if vt.items.is_empty() { "Kho tài sản chưa có mục nào." } else { "Không tìm thấy tài sản khớp bộ lọc." }).size(14).font(SEMI).color(p.ink),
                text("Thêm file SVG/HTML/PNG/JPG/WebP hoặc nạp 4 mẫu SVG có sẵn để dùng thử ngay.").size(12.5).color(p.muted),
                row![
                    button(text("Nạp 4 mẫu SVG").size(12.5).font(SEMI)).padding([7, 14]).style(ink_pill).on_press(Msg::Vault(VaultMsg::SeedSamples)),
                    button(text("Chọn file từ máy").size(12.5)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::PickFiles)),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            body = body.push(container(empty).padding(36).center_x(Length::Fill).style(panel(p.surface2, 12.0, Some(p.hair))));
        } else {
            let cols = 3usize;
            for chunk in filtered.chunks(cols) {
                let mut r = Row::new().spacing(10);
                for it in chunk {
                    r = r.push(container(asset_card(a, it)).width(Length::FillPortion(1)));
                }
                for _ in chunk.len()..cols {
                    r = r.push(Space::new().width(Length::FillPortion(1)));
                }
                body = body.push(r);
            }
        }

        column![
            toolbar,
            kind_row,
            tag_row.wrap(),
            scrollable(body.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill),
            row![
                text(format!("{} / {} tài sản", filtered.len(), vt.items.len())).size(12).color(p.muted2),
                Space::new().width(Length::Fill),
                if a.page == Page::Edit {
                    Element::from(button(text("Lưu khối đang chọn").size(12.5).font(SEMI)).padding([6, 12]).style(outline).on_press(Msg::Vault(VaultMsg::CaptureSelected)))
                } else {
                    Space::new().into()
                },
                button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::Close)),
            ]
            .spacing(8)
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
    .on_press(Msg::Vault(VaultMsg::Close));

    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}
