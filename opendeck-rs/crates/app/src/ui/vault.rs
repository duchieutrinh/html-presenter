//! Giao diện Kho tài sản offline (Asset Vault): `<dataDir>/vault/` (`index.json` + `assets/`).
//! Hỗ trợ 3 loại tài sản: SVG minh hoạ, Block bố cục HTML sạch, Ảnh offline (≤ 5 MB).
//! Chèn thẳng vào slide đang sửa (**0 token**), lọc an toàn qua cả `deck::vault` lẫn `ai::guard::scan()`,
//! và sẵn sàng xuất/nhập gói `.zip` cho Brand Kit `.odkit` (GĐ 3a).

use super::style::*;
use crate::app::{App, Msg, Page};
use ai::DeckOps;
use deck::vault::{self, Vault, VaultItem, VaultKind, DEFAULT_TAGS};
use iced::widget::{button, checkbox, column, container, image, mouse_area, row, scrollable, stack, svg, text, text_editor, text_input, Column, Row, Space};
use iced::{Alignment, Border, Color, ContentFit, Element, Length};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VaultTab {
    #[default]
    Library,
    Suggest,
    BrandKit,
    BrandKitAi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuggestSource {
    #[default]
    CurrentSlide,
    WholeDeck,
    AiTurn,
}

#[derive(Debug, Clone)]
pub enum VaultMsg {
    Open,
    OpenSuggest(SuggestSource),
    Close,
    Tab(VaultTab),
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
    PlaceAt(String),
    DeleteAsk(String),
    DeleteConfirm(String),
    ExportPack,
    ExportPackTo(Option<PathBuf>),
    ImportPack,
    ImportPackFrom(Option<PathBuf>),
    // Đề xuất từ slide / lượt AI (0 token)
    Scan(SuggestSource),
    ToggleSuggest(String, bool),
    SuggestAll(bool),
    SuggestName(String, String),
    SaveSuggestion(String),
    SaveSelectedSuggestions,
    EditSuggestionCode(String),
    DismissAiBanner,
    // Team Brand Kit (.odkit, GĐ 3a)
    KitName(String),
    KitAuthor(String),
    KitVersion(String),
    KitDesc(String),
    KitColors(String),
    KitFonts(String),
    KitIncludeVault(bool),
    KitToggleSkill(String, bool),
    KitPickStyle,
    KitStylePicked(Option<PathBuf>),
    KitClearStyle,
    KitExport,
    KitExportTo(Option<PathBuf>),
    KitImportPick,
    KitImportLoaded(Option<PathBuf>),
    KitImportCancel,
    KitImportInstall,
    KitRemove(String),
    // Tạo Brand Kit (.odkit) cùng AI
    KitAiBrief(String),
    KitAiHintName(String),
    KitAiHintColors(String),
    KitAiRun,
    KitAiCancel,
    KitAiDone(Result<ai::brandkit_ai::BrandKitDraft, String>),
    KitAiEditName(String),
    KitAiEditColors(String),
    KitAiEditFonts(String),
    KitAiEditCss(text_editor::Action),
    KitAiEditSkill(text_editor::Action),
    KitAiDropItem(usize),
    KitAiInstall,
    KitAiExport,
    KitAiExportTo(Option<PathBuf>),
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
    pub tab: VaultTab,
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
    // Đề xuất từ slide đang mở / cả bộ / lượt AI
    pub suggest_src: SuggestSource,
    pub suggestions: Vec<ai::vault_suggest::VaultSuggestion>,
    pub suggest_checked: HashSet<String>,
    pub suggest_names: HashMap<String, String>,
    suggest_svg_cache: HashMap<String, svg::Handle>,
    /// Đề xuất riêng tích luỹ từ lượt AI vừa tạo/sửa slide
    pub ai_changed_files: Vec<PathBuf>,
    pub ai_suggestions: Vec<ai::vault_suggest::VaultSuggestion>,
    pub ai_banner_dismissed: bool,
    // Brand Kit (.odkit, GĐ 3a)
    pub kit_name: String,
    pub kit_author: String,
    pub kit_version: String,
    pub kit_desc: String,
    pub kit_colors: String,
    pub kit_fonts: String,
    pub kit_include_vault: bool,
    pub kit_picked_skills: HashSet<String>,
    pub kit_style_path: Option<PathBuf>,
    pub kit_pending_bytes: Option<Vec<u8>>,
    pub kit_pending_preview: Option<ai::brandkit::BrandKitPreview>,
    pub installed_kits: Vec<ai::brandkit::InstalledBrandKit>,
    // AI Brand Kit Studio
    pub kit_ai_brief: String,
    pub kit_ai_hint_name: String,
    pub kit_ai_hint_colors: String,
    pub kit_ai_running: bool,
    pub kit_ai_cancel: Option<ai::CancellationToken>,
    pub kit_ai_draft: Option<ai::brandkit_ai::BrandKitDraft>,
    pub kit_ai_colors_edit: String,
    pub kit_ai_fonts_edit: String,
    pub kit_ai_css: text_editor::Content,
    pub kit_ai_skill: text_editor::Content,
    kit_ai_svg_cache: HashMap<usize, svg::Handle>,
}

impl Default for VaultState {
    fn default() -> Self {
        Self {
            open: false,
            tab: VaultTab::Library,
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
            suggest_src: SuggestSource::CurrentSlide,
            suggestions: Vec::new(),
            suggest_checked: HashSet::new(),
            suggest_names: HashMap::new(),
            suggest_svg_cache: HashMap::new(),
            ai_changed_files: Vec::new(),
            ai_suggestions: Vec::new(),
            ai_banner_dismissed: false,
            kit_name: String::new(),
            kit_author: String::new(),
            kit_version: "1.0.0".into(),
            kit_desc: String::new(),
            kit_colors: "#0f172a, #d35230".into(),
            kit_fonts: "Be Vietnam Pro".into(),
            kit_include_vault: true,
            kit_picked_skills: HashSet::new(),
            kit_style_path: None,
            kit_pending_bytes: None,
            kit_pending_preview: None,
            installed_kits: Vec::new(),
            kit_ai_brief: String::new(),
            kit_ai_hint_name: String::new(),
            kit_ai_hint_colors: String::new(),
            kit_ai_running: false,
            kit_ai_cancel: None,
            kit_ai_draft: None,
            kit_ai_colors_edit: String::new(),
            kit_ai_fonts_edit: String::new(),
            kit_ai_css: text_editor::Content::new(),
            kit_ai_skill: text_editor::Content::new(),
            kit_ai_svg_cache: HashMap::new(),
        }
    }
}

impl VaultState {
    pub fn ai_banner_count(&self) -> usize {
        self.ai_suggestions.iter().filter(|s| !s.already_in_vault).count()
    }

    fn rebuild_suggest_caches(&mut self) {
        self.suggest_svg_cache.clear();
        self.suggest_names.clear();
        self.suggest_checked.retain(|k| self.suggestions.iter().any(|s| &s.key == k && !s.already_in_vault));
        for s in &self.suggestions {
            self.suggest_names.insert(s.key.clone(), s.name.clone());
            if s.kind == VaultKind::Svg {
                self.suggest_svg_cache.insert(s.key.clone(), svg::Handle::from_memory(s.content.as_bytes().to_vec()));
            }
        }
    }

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
            a.vault.tab = VaultTab::Library;
            a.vault.error = None;
            a.vault.status = None;
            a.vault.del_sure = None;
            a.vault.refresh(&a.dirs.data);
            a.vault.installed_kits = ai::brandkit::list_installed_kits(&a.dirs.data);
            a.sync()
        }
        VaultMsg::OpenSuggest(src) => {
            a.menu = None;
            a.vault.open = true;
            a.vault.tab = VaultTab::Suggest;
            a.vault.form = None;
            a.vault.error = None;
            a.vault.status = None;
            a.vault.del_sure = None;
            a.vault.refresh(&a.dirs.data);
            run_scan(a, src);
            a.sync()
        }
        VaultMsg::Tab(t) => {
            a.vault.tab = t;
            a.vault.form = None;
            a.vault.error = None;
            if t == VaultTab::Suggest && a.vault.suggestions.is_empty() {
                let src = if a.vault.ai_banner_count() > 0 { SuggestSource::AiTurn } else { SuggestSource::CurrentSlide };
                run_scan(a, src);
            }
            if t == VaultTab::BrandKit {
                a.vault.installed_kits = ai::brandkit::list_installed_kits(&a.dirs.data);
                a.skills.list = a.ai.svc.library().list();
            }
            iced::Task::none()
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
        VaultMsg::PlaceAt(id) => {
            if a.deck.is_none() || a.page != Page::Edit {
                a.vault.error = Some("Mở màn Chỉnh sửa để chọn vị trí đặt trực tiếp trên slide.".into());
                return iced::Task::none();
            }
            let v = Vault::new(&a.dirs.data);
            let Ok(item) = v.find(&id) else {
                a.vault.error = Some("Không tìm thấy tài sản trong Kho.".into());
                return iced::Task::none();
            };
            if item.kind == VaultKind::Image {
                return update(a, VaultMsg::Insert(id));
            }
            let Ok(content) = v.read_text(&id) else {
                a.vault.error = Some("Không đọc được nội dung tài sản.".into());
                return iced::Task::none();
            };
            if let Err(e) = ai::guard::check_vault_fragment(kind_key(item.kind), &content) {
                a.vault.error = Some(e);
                return iced::Task::none();
            }
            let html = vault::prepare_insert_html(item.kind, &content);
            a.vault.open = false;
            let js = crate::web::call(
                "edit_cmd",
                &[
                    "beginPlace".into(),
                    serde_json::json!({"kind": "html", "html": html, "label": item.name}).to_string().into(),
                ],
            );
            iced::Task::batch([a.sync(), crate::web::with(a.main, crate::web::Slot::Edit, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); })])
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
        VaultMsg::Scan(src) => {
            run_scan(a, src);
            iced::Task::none()
        }
        VaultMsg::ToggleSuggest(key, on) => {
            if on {
                a.vault.suggest_checked.insert(key);
            } else {
                a.vault.suggest_checked.remove(&key);
            }
            iced::Task::none()
        }
        VaultMsg::SuggestAll(on) => {
            a.vault.suggest_checked.clear();
            if on {
                for s in &a.vault.suggestions {
                    if !s.already_in_vault {
                        a.vault.suggest_checked.insert(s.key.clone());
                    }
                }
            }
            iced::Task::none()
        }
        VaultMsg::SuggestName(key, name) => {
            a.vault.suggest_names.insert(key, name);
            iced::Task::none()
        }
        VaultMsg::SaveSuggestion(key) => {
            save_suggestions_by_keys(a, &[key]);
            iced::Task::none()
        }
        VaultMsg::SaveSelectedSuggestions => {
            let keys: Vec<String> = a.vault.suggestions.iter().filter(|s| a.vault.suggest_checked.contains(&s.key)).map(|s| s.key.clone()).collect();
            if keys.is_empty() {
                a.vault.error = Some("Hãy tick chọn ít nhất 1 đề xuất để lưu vào Kho.".into());
            } else {
                save_suggestions_by_keys(a, &keys);
            }
            iced::Task::none()
        }
        VaultMsg::EditSuggestionCode(key) => {
            if let Some(s) = a.vault.suggestions.iter().find(|x| x.key == key).cloned() {
                let custom_name = a.vault.suggest_names.get(&key).cloned().unwrap_or(s.name);
                a.vault.error = None;
                a.vault.status = Some("Chỉnh sửa tên, tag hoặc mã rồi bấm Lưu vào Kho.".into());
                a.vault.form = Some(VaultForm {
                    edit_id: None,
                    name: custom_name,
                    kind: s.kind,
                    tags: s.tags.join(", "),
                    body: text_editor::Content::with_text(&s.content),
                });
            }
            iced::Task::none()
        }
        VaultMsg::DismissAiBanner => {
            a.vault.ai_banner_dismissed = true;
            iced::Task::none()
        }
        VaultMsg::KitName(s) => { a.vault.kit_name = s; iced::Task::none() }
        VaultMsg::KitAuthor(s) => { a.vault.kit_author = s; iced::Task::none() }
        VaultMsg::KitVersion(s) => { a.vault.kit_version = s; iced::Task::none() }
        VaultMsg::KitDesc(s) => { a.vault.kit_desc = s; iced::Task::none() }
        VaultMsg::KitColors(s) => { a.vault.kit_colors = s; iced::Task::none() }
        VaultMsg::KitFonts(s) => { a.vault.kit_fonts = s; iced::Task::none() }
        VaultMsg::KitIncludeVault(on) => { a.vault.kit_include_vault = on; iced::Task::none() }
        VaultMsg::KitToggleSkill(id, on) => {
            if on { a.vault.kit_picked_skills.insert(id); } else { a.vault.kit_picked_skills.remove(&id); }
            iced::Task::none()
        }
        VaultMsg::KitPickStyle => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Chọn file style (CSS / Markdown / JSON)")
                    .add_filter("Style text", &["css", "md", "txt", "json"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            |p| Msg::Vault(VaultMsg::KitStylePicked(p)),
        ),
        VaultMsg::KitStylePicked(p) => { a.vault.kit_style_path = p; iced::Task::none() }
        VaultMsg::KitClearStyle => { a.vault.kit_style_path = None; iced::Task::none() }
        VaultMsg::KitExport => {
            if a.vault.kit_name.trim().is_empty() {
                a.vault.error = Some("Nhập tên Brand Kit trước khi xuất file .odkit.".into());
                return iced::Task::none();
            }
            let default_name = format!("{}.odkit", ai::brandkit::slugify(&a.vault.kit_name));
            iced::Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_title("Xuất gói Brand Kit (.odkit)")
                        .set_file_name(default_name)
                        .add_filter("OpenDeck Brand Kit", &["odkit"])
                        .save_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |p| Msg::Vault(VaultMsg::KitExportTo(p)),
            )
        }
        VaultMsg::KitExportTo(None) => iced::Task::none(),
        VaultMsg::KitExportTo(Some(out_path)) => {
            let style_files = match &a.vault.kit_style_path {
                Some(p) => match std::fs::read(p) {
                    Ok(bytes) => {
                        let fname = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "theme.css".into());
                        vec![(fname, bytes)]
                    }
                    Err(e) => {
                        a.vault.error = Some(format!("Không đọc được file style: {e}"));
                        return iced::Task::none();
                    }
                },
                None => Vec::new(),
            };
            let lib = a.ai.svc.library();
            let picked_entries: Vec<ai::library::SkillEntry> = a
                .vault
                .kit_picked_skills
                .iter()
                .filter_map(|id| lib.find(id).ok())
                .collect();
            let vault_bytes = if a.vault.kit_include_vault {
                let v = Vault::new(&a.dirs.data);
                v.export_vault_pack_bytes().ok()
            } else {
                None
            };
            let colors: Vec<String> = a.vault.kit_colors.split(',').map(|s| s.trim().to_string()).collect();
            let fonts: Vec<String> = a.vault.kit_fonts.split(',').map(|s| s.trim().to_string()).collect();
            match ai::brandkit::export_odkit_bytes(ai::brandkit::BrandKitExportInput {
                name: &a.vault.kit_name,
                description: &a.vault.kit_desc,
                author: &a.vault.kit_author,
                version: &a.vault.kit_version,
                colors,
                fonts,
                style_files,
                skills: &picked_entries,
                vault_pack_bytes: vault_bytes.as_deref(),
            }) {
                Ok((manifest, bytes)) => match std::fs::write(&out_path, bytes) {
                    Ok(()) => {
                        a.vault.error = None;
                        a.vault.status = Some(format!(
                            "Đã xuất Brand Kit \"{}\" ({} kỹ năng, {} tài sản Kho) ra {}",
                            manifest.name, manifest.skill_count, manifest.vault_count, out_path.display()
                        ));
                    }
                    Err(e) => a.vault.error = Some(format!("Không ghi được file .odkit: {e}")),
                },
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::KitImportPick => iced::Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Mở gói Brand Kit (.odkit)")
                    .add_filter("OpenDeck Brand Kit", &["odkit", "zip"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            },
            |p| Msg::Vault(VaultMsg::KitImportLoaded(p)),
        ),
        VaultMsg::KitImportLoaded(None) => iced::Task::none(),
        VaultMsg::KitImportLoaded(Some(path)) => {
            match std::fs::read(&path) {
                Ok(bytes) => match ai::brandkit::inspect_odkit_bytes(&bytes) {
                    Ok(prev) => {
                        a.vault.kit_pending_bytes = Some(bytes);
                        a.vault.kit_pending_preview = Some(prev);
                        a.vault.error = None;
                        a.vault.status = Some("Đã quét an toàn gói .odkit — xem trước rồi bấm Cài đặt vào máy.".into());
                    }
                    Err(e) => {
                        a.vault.kit_pending_bytes = None;
                        a.vault.kit_pending_preview = None;
                        a.vault.error = Some(e);
                    }
                },
                Err(e) => a.vault.error = Some(format!("Không đọc được file .odkit: {e}")),
            }
            iced::Task::none()
        }
        VaultMsg::KitImportCancel => {
            a.vault.kit_pending_bytes = None;
            a.vault.kit_pending_preview = None;
            iced::Task::none()
        }
        VaultMsg::KitImportInstall => {
            let Some(bytes) = a.vault.kit_pending_bytes.take() else { return iced::Task::none() };
            a.vault.kit_pending_preview = None;
            let lib = a.ai.svc.library();
            let v = Vault::new(&a.dirs.data);
            match ai::brandkit::install_odkit_bytes(&bytes, &a.dirs.data, &lib, &v) {
                Ok(rep) => {
                    a.vault.refresh(&a.dirs.data);
                    a.vault.installed_kits = ai::brandkit::list_installed_kits(&a.dirs.data);
                    a.skills.list = lib.list();
                    a.vault.error = None;
                    a.vault.status = Some(format!(
                        "Đã cài Brand Kit \"{}\" v{}: {} kỹ năng, {} tài sản Kho, {} file style.",
                        rep.name, rep.version, rep.skills_imported.len(), rep.vault_imported, rep.style_files_saved
                    ));
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::KitRemove(id) => {
            match ai::brandkit::remove_installed_kit(&a.dirs.data, &id) {
                Ok(()) => {
                    a.vault.installed_kits = ai::brandkit::list_installed_kits(&a.dirs.data);
                    a.vault.status = Some("Đã gỡ bản ghi Brand Kit đã cài.".into());
                    a.vault.error = None;
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::KitAiBrief(s) => { a.vault.kit_ai_brief = s; iced::Task::none() }
        VaultMsg::KitAiHintName(s) => { a.vault.kit_ai_hint_name = s; iced::Task::none() }
        VaultMsg::KitAiHintColors(s) => { a.vault.kit_ai_hint_colors = s; iced::Task::none() }
        VaultMsg::KitAiRun => {
            if a.vault.kit_ai_running {
                return iced::Task::none();
            }
            let brief = a.vault.kit_ai_brief.trim().to_string();
            if brief.is_empty() {
                a.vault.error = Some("Nhập mô tả ngắn về thương hiệu trước khi nhờ AI thiết kế.".into());
                return iced::Task::none();
            }
            let rp = ai::router::RouterPrefs {
                slot_strong: a.prefs.ai_slot_strong(),
                slot_fast: a.prefs.ai_slot_fast(),
                auto_route: a.prefs.ai_auto_route(),
                low_spec_mode: a.prefs.low_spec_mode(),
                confirm_threshold: a.prefs.ai_confirm_threshold(),
            };
            let avail: HashMap<String, Vec<String>> = a
                .ai
                .conn
                .models
                .iter()
                .map(|(k, v)| (k.clone(), v.iter().map(|(mid, _)| mid.clone()).collect()))
                .collect();
            let pref_acc = (!a.ai.account.is_empty()).then(|| a.ai.account.clone());
            let hint_name = a.vault.kit_ai_hint_name.clone();
            let hint_colors = a.vault.kit_ai_hint_colors.clone();
            let author = a.vault.kit_author.clone();
            let cancel = ai::CancellationToken::new();
            a.vault.kit_ai_running = true;
            a.vault.kit_ai_cancel = Some(cancel.clone());
            a.vault.error = None;
            a.vault.status = Some("Đang nhờ AI phác thảo Brand Kit .odkit (màu, font, CSS, kỹ năng, SVG mẫu)…".into());
            let svc = a.ai.svc.clone();
            iced::Task::perform(
                async move { svc.generate_brand_kit(&rp, pref_acc.as_deref(), &avail, brief, hint_name, hint_colors, author, cancel).await },
                |r| Msg::Vault(VaultMsg::KitAiDone(r)),
            )
        }
        VaultMsg::KitAiCancel => {
            if let Some(c) = a.vault.kit_ai_cancel.take() {
                c.cancel();
            }
            a.vault.kit_ai_running = false;
            a.vault.status = Some("Đã dừng tạo Brand Kit.".into());
            iced::Task::none()
        }
        VaultMsg::KitAiDone(res) => {
            a.vault.kit_ai_running = false;
            a.vault.kit_ai_cancel = None;
            match res {
                Ok(d) => {
                    a.vault.kit_ai_colors_edit = d.colors.join(", ");
                    a.vault.kit_ai_fonts_edit = d.fonts.join(", ");
                    a.vault.kit_ai_css = text_editor::Content::with_text(&d.style_css);
                    a.vault.kit_ai_skill = text_editor::Content::with_text(&d.skill_body);
                    a.vault.kit_ai_svg_cache.clear();
                    for (idx, it) in d.vault_items.iter().enumerate() {
                        if it.kind == "svg" {
                            a.vault.kit_ai_svg_cache.insert(idx, svg::Handle::from_memory(it.content.as_bytes().to_vec()));
                        }
                    }
                    let dropped = d.dropped_unsafe_items;
                    let note = if dropped > 0 { format!(" (đã tự loại {dropped} mục không an toàn)") } else { String::new() };
                    a.vault.status = Some(format!("AI ({}) đã tạo bản nháp trong {:.1}s · ~{} token{note}. Xem/chỉnh rồi cài hoặc xuất .odkit.", d.model_short, d.elapsed_ms as f64 / 1000.0, d.est_tokens));
                    a.vault.error = None;
                    a.vault.kit_ai_draft = Some(d);
                }
                Err(e) => {
                    a.vault.status = None;
                    a.vault.error = Some(e);
                }
            }
            iced::Task::none()
        }
        VaultMsg::KitAiEditName(s) => {
            if let Some(d) = &mut a.vault.kit_ai_draft {
                d.name = s;
            }
            iced::Task::none()
        }
        VaultMsg::KitAiEditColors(s) => {
            a.vault.kit_ai_colors_edit = s.clone();
            if let Some(d) = &mut a.vault.kit_ai_draft {
                d.colors = s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            }
            iced::Task::none()
        }
        VaultMsg::KitAiEditFonts(s) => {
            a.vault.kit_ai_fonts_edit = s.clone();
            if let Some(d) = &mut a.vault.kit_ai_draft {
                d.fonts = s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            }
            iced::Task::none()
        }
        VaultMsg::KitAiEditCss(act) => {
            a.vault.kit_ai_css.perform(act);
            if let Some(d) = &mut a.vault.kit_ai_draft {
                d.style_css = a.vault.kit_ai_css.text();
            }
            iced::Task::none()
        }
        VaultMsg::KitAiEditSkill(act) => {
            a.vault.kit_ai_skill.perform(act);
            if let Some(d) = &mut a.vault.kit_ai_draft {
                d.skill_body = a.vault.kit_ai_skill.text();
            }
            iced::Task::none()
        }
        VaultMsg::KitAiDropItem(idx) => {
            if let Some(d) = &mut a.vault.kit_ai_draft {
                if idx < d.vault_items.len() {
                    d.vault_items.remove(idx);
                    a.vault.kit_ai_svg_cache.clear();
                    for (i, it) in d.vault_items.iter().enumerate() {
                        if it.kind == "svg" {
                            a.vault.kit_ai_svg_cache.insert(i, svg::Handle::from_memory(it.content.as_bytes().to_vec()));
                        }
                    }
                }
            }
            iced::Task::none()
        }
        VaultMsg::KitAiInstall => {
            let Some(draft) = a.vault.kit_ai_draft.clone() else { return iced::Task::none() };
            match ai::brandkit_ai::draft_to_odkit_bytes(&draft) {
                Ok((_, bytes)) => {
                    let lib = a.ai.svc.library();
                    let v = Vault::new(&a.dirs.data);
                    match ai::brandkit::install_odkit_bytes(&bytes, &a.dirs.data, &lib, &v) {
                        Ok(rep) => {
                            a.vault.refresh(&a.dirs.data);
                            a.vault.installed_kits = ai::brandkit::list_installed_kits(&a.dirs.data);
                            a.skills.list = lib.list();
                            a.vault.error = None;
                            a.vault.status = Some(format!(
                                "Đã cài Brand Kit \"{}\" vào máy: {} kỹ năng, {} tài sản Kho, {} style.",
                                rep.name, rep.skills_imported.len(), rep.vault_imported, rep.style_files_saved
                            ));
                        }
                        Err(e) => a.vault.error = Some(e),
                    }
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
        VaultMsg::KitAiExport => {
            let Some(draft) = &a.vault.kit_ai_draft else { return iced::Task::none() };
            let fname = format!("{}.odkit", ai::brandkit::slugify(&draft.name));
            iced::Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_title("Xuất Brand Kit do AI tạo (.odkit)")
                        .set_file_name(fname)
                        .add_filter("OpenDeck Brand Kit", &["odkit"])
                        .save_file()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                |p| Msg::Vault(VaultMsg::KitAiExportTo(p)),
            )
        }
        VaultMsg::KitAiExportTo(None) => iced::Task::none(),
        VaultMsg::KitAiExportTo(Some(out_path)) => {
            let Some(draft) = a.vault.kit_ai_draft.clone() else { return iced::Task::none() };
            match ai::brandkit_ai::draft_to_odkit_bytes(&draft).and_then(|(m, b)| std::fs::write(&out_path, b).map(|_| m).map_err(|e| e.to_string())) {
                Ok(m) => {
                    a.vault.error = None;
                    a.vault.status = Some(format!("Đã xuất Brand Kit \"{}\" ra {}", m.name, out_path.display()));
                }
                Err(e) => a.vault.error = Some(e),
            }
            iced::Task::none()
        }
    }
}

/// Xoá danh sách file tạm khi bắt đầu một lượt AI mới.
pub fn reset_ai_turn(a: &mut App) {
    a.vault.ai_changed_files.clear();
}

/// Ghi nhận & quét tự động (0 token) các slide HTML AI vừa tạo/sửa trong lượt đang chạy.
pub fn scan_ai_changed(a: &mut App, files: &[PathBuf]) {
    let mut added_file = false;
    for p in files {
        let is_html = p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
        if is_html && !a.vault.ai_changed_files.contains(p) {
            a.vault.ai_changed_files.push(p.clone());
            added_file = true;
        }
    }
    if added_file || !a.vault.ai_changed_files.is_empty() {
        refresh_ai_suggestions(a);
    }
}

/// Quét lại `ai_changed_files` thành danh sách đề xuất mới (bỏ qua mục đã có trong Kho).
pub fn refresh_ai_suggestions(a: &mut App) {
    if a.vault.ai_changed_files.is_empty() {
        return;
    }
    let deck_root = a.deck.as_ref().map(|d| d.root.clone()).or_else(|| a.ai.deck.inner.deck().map(|d| d.root));
    let Some(root) = deck_root else { return };
    let slides_meta: Vec<String> = a.deck.as_ref().map(|d| d.slides.iter().map(|s| s.file.clone()).collect()).or_else(|| a.ai.deck.inner.deck().map(|d| d.slides.into_iter().map(|s| s.file).collect())).unwrap_or_default();
    let v = Vault::new(&a.dirs.data);
    let existing = ai::vault_suggest::existing_vault_hashes(&v);
    let mut pairs: Vec<(usize, String)> = Vec::new();
    for abs in &a.vault.ai_changed_files {
        if let Ok(rel) = abs.strip_prefix(&root) {
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            let num = slides_meta.iter().position(|f| f == &rel_s).map(|i| i + 1).unwrap_or(0);
            pairs.push((num, rel_s));
        }
    }
    if pairs.is_empty() {
        return;
    }
    let found = ai::vault_suggest::suggest_from_files(&root, &pairs, &existing, 24);
    let new_cnt = found.iter().filter(|s| !s.already_in_vault).count();
    a.vault.ai_suggestions = found;
    if new_cnt > 0 {
        a.vault.ai_banner_dismissed = false;
    }
    if a.vault.open && a.vault.tab == VaultTab::Suggest && a.vault.suggest_src == SuggestSource::AiTurn {
        a.vault.suggestions = a.vault.ai_suggestions.clone();
        a.vault.rebuild_suggest_caches();
    }
}

fn run_scan(a: &mut App, src: SuggestSource) {
    a.vault.suggest_src = src;
    a.vault.error = None;
    let v = Vault::new(&a.dirs.data);
    let existing = ai::vault_suggest::existing_vault_hashes(&v);
    match src {
        SuggestSource::AiTurn => {
            refresh_ai_suggestions(a);
            a.vault.suggestions = a.vault.ai_suggestions.clone();
            a.vault.rebuild_suggest_caches();
            let n = a.vault.suggestions.iter().filter(|s| !s.already_in_vault).count();
            a.vault.status = Some(if a.vault.suggestions.is_empty() {
                "Lượt AI gần nhất chưa tạo khối HTML/SVG mới nào cần đưa vào Kho.".into()
            } else {
                format!("Lượt AI vừa rồi có {} đề xuất ({} mục mới chưa có trong Kho).", a.vault.suggestions.len(), n)
            });
        }
        SuggestSource::CurrentSlide => {
            let Some(d) = a.deck.clone() else {
                a.vault.suggestions.clear();
                a.vault.rebuild_suggest_caches();
                a.vault.error = Some("Mở 1 bộ slide để quét đề xuất khối HTML/SVG.".into());
                return;
            };
            let Some(s) = d.slides.get(a.idx) else { return };
            let Some(abs) = deck::resolve(&d.root, &s.file) else { return };
            let Ok(html) = std::fs::read_to_string(&abs) else {
                a.vault.error = Some("Không đọc được file slide hiện tại.".into());
                return;
            };
            a.vault.suggestions = ai::vault_suggest::suggest_from_slide(a.idx + 1, &s.file, &html, &existing, 20);
            a.vault.rebuild_suggest_caches();
            let n = a.vault.suggestions.iter().filter(|x| !x.already_in_vault).count();
            a.vault.status = Some(format!("Quét Slide {} (0 token): {} khối HTML/SVG đẹp ({} mới).", a.idx + 1, a.vault.suggestions.len(), n));
        }
        SuggestSource::WholeDeck => {
            let Some(d) = a.deck.clone() else {
                a.vault.suggestions.clear();
                a.vault.rebuild_suggest_caches();
                a.vault.error = Some("Mở 1 bộ slide để quét cả bộ.".into());
                return;
            };
            let pairs: Vec<(usize, String)> = d.slides.iter().enumerate().map(|(i, s)| (i + 1, s.file.clone())).collect();
            a.vault.suggestions = ai::vault_suggest::suggest_from_files(&d.root, &pairs, &existing, 36);
            a.vault.rebuild_suggest_caches();
            let n = a.vault.suggestions.iter().filter(|x| !x.already_in_vault).count();
            a.vault.status = Some(format!("Quét cả bộ {} slide (0 token): {} đề xuất ({} mới).", d.slides.len(), a.vault.suggestions.len(), n));
        }
    }
}

fn save_suggestions_by_keys(a: &mut App, keys: &[String]) {
    let v = Vault::new(&a.dirs.data);
    let mut saved = 0usize;
    let mut errs = Vec::new();
    let mut saved_keys = HashSet::new();
    for key in keys {
        let Some(s) = a.vault.suggestions.iter().find(|x| &x.key == key).cloned() else { continue };
        let name = a.vault.suggest_names.get(key).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or(s.name);
        let res = ai::guard::check_vault_fragment(kind_key(s.kind), &s.content)
            .and_then(|_| v.add_text(&name, s.kind, s.tags.clone(), &s.content));
        match res {
            Ok(_) => {
                saved += 1;
                saved_keys.insert(key.clone());
            }
            Err(e) => errs.push(format!("{name}: {e}")),
        }
    }
    if saved > 0 {
        for s in &mut a.vault.suggestions {
            if saved_keys.contains(&s.key) {
                s.already_in_vault = true;
            }
        }
        for s in &mut a.vault.ai_suggestions {
            if saved_keys.contains(&s.key) {
                s.already_in_vault = true;
            }
        }
        a.vault.suggest_checked.retain(|k| !saved_keys.contains(k));
        a.vault.refresh(&a.dirs.data);
        a.vault.status = Some(format!("Đã lưu {saved} tài sản vào Kho offline."));
        a.toast(format!("Đã lưu {saved} khối vào Kho tài sản."));
    }
    a.vault.error = (!errs.is_empty()).then(|| errs.join("\n"));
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
        button(text("Chèn").size(11.5).font(SEMI)).padding([4, 9]).style(ink_pill).on_press(Msg::Vault(VaultMsg::Insert(it.id.clone()))),
        button(text("Đặt…").size(11.5).font(SEMI)).padding([4, 8]).style(outline).on_press(Msg::Vault(VaultMsg::PlaceAt(it.id.clone()))),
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

/// Giao diện đầy đủ khi mở mục **Kho & Brand Kit** từ thanh rail (`Page::Vault`).
pub fn page_view(a: &App) -> Element<'_, Msg> {
    let p = pal();
    container(vault_body(a, true)).padding(24).width(Length::Fill).height(Length::Fill).style(fill(p.bg)).into()
}

pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.vault.open {
        return None;
    }
    let p = pal();
    let mw = (a.size.width * 0.90).clamp(580.0, 980.0);
    let mh = (a.size.height * 0.86).clamp(420.0, 780.0);
    let modal = container(vault_body(a, false))
        .width(mw)
        .height(mh)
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

fn vault_body(a: &App, full_page: bool) -> Element<'_, Msg> {
    let p = pal();
    let vt = &a.vault;

    let mut head = row![
        column![
            text(if full_page { "Kho tài sản & Brand Kit" } else { "Kho tài sản offline (Asset Vault)" }).size(if full_page { 24 } else { 18 }).font(BOLD).color(p.ink),
            text("Lưu cục bộ SVG, block HTML sạch, ảnh (≤ 5 MB) · Brand Kit .odkit & đồng sáng tạo cùng AI").size(12.5).color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
    ]
    .align_y(Alignment::Center);
    if !full_page {
        head = head.push(button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Vault(VaultMsg::Close)));
    }

    let tabs_bar = row![
        chip(format!("Kho của bạn ({})", vt.items.len()), vt.tab == VaultTab::Library, Msg::Vault(VaultMsg::Tab(VaultTab::Library))),
        chip(
            if vt.ai_banner_count() > 0 {
                format!("Đề xuất từ slide ({} mới)", vt.ai_banner_count())
            } else {
                "Đề xuất từ slide".into()
            },
            vt.tab == VaultTab::Suggest,
            Msg::Vault(VaultMsg::Tab(VaultTab::Suggest)),
        ),
        chip(
            format!("Brand Kit (.odkit) ({})", vt.installed_kits.len()),
            vt.tab == VaultTab::BrandKit,
            Msg::Vault(VaultMsg::Tab(VaultTab::BrandKit)),
        ),
        chip("✨ Tạo với AI", vt.tab == VaultTab::BrandKitAi, Msg::Vault(VaultMsg::Tab(VaultTab::BrandKitAi))),
        Space::new().width(Length::Fill),
    ]
    .spacing(6)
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
    } else if vt.tab == VaultTab::Suggest {
        let src_row = row![
            chip("Slide đang mở", vt.suggest_src == SuggestSource::CurrentSlide, Msg::Vault(VaultMsg::Scan(SuggestSource::CurrentSlide))),
            chip("Cả bộ slide", vt.suggest_src == SuggestSource::WholeDeck, Msg::Vault(VaultMsg::Scan(SuggestSource::WholeDeck))),
            chip(
                if vt.ai_banner_count() > 0 { format!("Lượt AI vừa rồi ({})", vt.ai_banner_count()) } else { "Lượt AI vừa rồi".into() },
                vt.suggest_src == SuggestSource::AiTurn,
                Msg::Vault(VaultMsg::Scan(SuggestSource::AiTurn)),
            ),
            Space::new().width(Length::Fill),
            button(text("Chọn tất cả mới").size(11.5).color(p.muted)).padding([4, 9]).style(outline).on_press(Msg::Vault(VaultMsg::SuggestAll(true))),
            button(text("Bỏ chọn").size(11.5).color(p.muted)).padding([4, 9]).style(outline).on_press(Msg::Vault(VaultMsg::SuggestAll(false))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut body = Column::new().spacing(8);
        if let Some(st) = &vt.status {
            body = body.push(container(text(st.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.ok_bg, 8.0, Some(p.ok_line))));
        }
        if let Some(e) = &vt.error {
            body = body.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        }

        if vt.suggestions.is_empty() {
            body = body.push(
                container(
                    column![
                        text("Chưa có khối HTML/SVG đẹp nào được phát hiện.").size(14).font(SEMI).color(p.ink),
                        text("Thử bấm “Cả bộ slide”, hoặc mở trình sửa / tạo slide mới bằng AI — mọi khối hợp lệ sẽ tự được đề xuất (0 token).").size(12.5).color(p.muted),
                        button(text("Quét cả bộ slide").size(12.5).font(SEMI)).padding([7, 14]).style(ink_pill).on_press(Msg::Vault(VaultMsg::Scan(SuggestSource::WholeDeck))),
                    ]
                    .spacing(8)
                    .align_x(Alignment::Center),
                )
                .padding(32)
                .center_x(Length::Fill)
                .style(panel(p.surface2, 12.0, Some(p.hair))),
            );
        } else {
            for s in &vt.suggestions {
                let checked = vt.suggest_checked.contains(&s.key);
                let name_val = vt.suggest_names.get(&s.key).map(String::as_str).unwrap_or(s.name.as_str());
                let (fg, bg) = if s.kind == VaultKind::Svg { (p.acc, p.acc_soft) } else { (p.blue, p.blue_soft) };
                let preview: Element<Msg> = if s.kind == VaultKind::Svg {
                    match vt.suggest_svg_cache.get(&s.key) {
                        Some(h) => container(svg(h.clone()).width(116).height(70).content_fit(ContentFit::Contain))
                            .width(124)
                            .height(74)
                            .padding(4)
                            .center_x(124)
                            .center_y(74)
                            .style(panel(p.surface2, 8.0, Some(p.hair)))
                            .into(),
                        None => container(text("SVG").size(12).font(BOLD).color(p.acc)).width(124).height(74).center_x(124).center_y(74).style(panel(p.acc_soft, 8.0, Some(p.hair))).into(),
                    }
                } else {
                    container(text("</>").size(16).font(BOLD).color(p.blue))
                        .width(124)
                        .height(74)
                        .center_x(124)
                        .center_y(74)
                        .style(panel(p.blue_soft, 8.0, Some(p.hair)))
                        .into()
                };

                let k_toggle = s.key.clone();
                let k_name = s.key.clone();
                let k_save = s.key.clone();
                let k_edit = s.key.clone();
                let src_lbl = if s.slide_num > 0 { format!("Slide {}", s.slide_num) } else { s.slide_file.clone() };
                let meta_lbl = format!("{src_lbl} · {} · {}", fmt_bytes(s.bytes), if s.tags.is_empty() { "chưa tag".into() } else { s.tags.join(", ") });

                let mut top_row = row![
                    checkbox(checked).on_toggle(move |v| Msg::Vault(VaultMsg::ToggleSuggest(k_toggle.clone(), v))),
                    container(text(s.kind.label()).size(10.0).font(BOLD).color(fg)).padding([2, 6]).style(panel(bg, 999.0, None)),
                    text(meta_lbl).size(11.0).color(p.muted2).width(Length::Fill),
                ]
                .spacing(6)
                .align_y(Alignment::Center);
                if s.already_in_vault {
                    top_row = top_row.push(container(text("Đã có").size(10.0).font(BOLD).color(p.ok)).padding([2, 6]).style(panel(p.ok_bg, 999.0, None)));
                }

                let mut mid_col = column![
                    top_row,
                    text_input("Tên lưu vào Kho", name_val)
                        .on_input(move |v| Msg::Vault(VaultMsg::SuggestName(k_name.clone(), v)))
                        .padding([5, 8])
                        .size(12.5)
                        .style(input),
                ]
                .spacing(5)
                .width(Length::Fill);
                if !s.preview_text.is_empty() {
                    mid_col = mid_col.push(text(s.preview_text.as_str()).size(11.5).color(p.muted));
                }
                mid_col = mid_col.push(
                    row![
                        button(text("Xem / sửa mã").size(11.5).color(p.blue)).padding([3, 8]).style(flat).on_press(Msg::Vault(VaultMsg::EditSuggestionCode(k_edit))),
                        Space::new().width(Length::Fill),
                        if s.already_in_vault {
                            Element::from(button(text("Lưu bản mới").size(11.5)).padding([4, 10]).style(outline).on_press(Msg::Vault(VaultMsg::SaveSuggestion(k_save))))
                        } else {
                            Element::from(button(text("+ Lưu vào Kho").size(11.5).font(SEMI)).padding([4, 11]).style(ink_pill).on_press(Msg::Vault(VaultMsg::SaveSuggestion(k_save))))
                        },
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                );

                body = body.push(
                    container(row![preview, mid_col].spacing(10).align_y(Alignment::Center))
                        .padding(10)
                        .width(Length::Fill)
                        .style(panel(p.card, 10.0, Some(p.hair))),
                );
            }
        }

        let sel_n = vt.suggest_checked.len();
        column![
            src_row,
            scrollable(body.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill),
            row![
                text(format!("Đã chọn {sel_n} mục · Tự động lọc an toàn qua guard::scan (0 token)")).size(12).color(p.muted2),
                Space::new().width(Length::Fill),
                button(text(if sel_n > 0 { format!("Lưu {sel_n} mục đã chọn") } else { "Lưu mục đã chọn".into() }).size(12.5).font(SEMI))
                    .padding([7, 14])
                    .style(ink_pill)
                    .on_press(Msg::Vault(VaultMsg::SaveSelectedSuggestions)),
                button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::Close)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .height(Length::Fill)
        .into()
    } else if vt.tab == VaultTab::BrandKit {
        let mut col = Column::new().spacing(12);

        // 1. Nhập gói .odkit
        let mut imp = column![
            row![
                text("Nhập gói Brand Kit (.odkit)").size(14.5).font(SEMI).color(p.ink),
                Space::new().width(Length::Fill),
                button(text("Mở file .odkit…").size(12.5).font(SEMI)).padding([6, 14]).style(ink_pill).on_press(Msg::Vault(VaultMsg::KitImportPick)),
            ].align_y(Alignment::Center),
            text("Tự động quét an toàn (chặn file chạy, symlink, path traversal & prompt-injection) trước khi cài 1 chạm.").size(11.5).color(p.muted2),
        ].spacing(6);

        if let Some(prev) = &vt.kit_pending_preview {
            let mut pc = column![
                row![
                    text(format!("{} · v{}", prev.manifest.name, prev.manifest.version)).size(14).font(BOLD).color(p.ink),
                    Space::new().width(Length::Fill),
                    text(format!("{} kỹ năng · {} Kho · {} style", prev.skill_slugs.len(), prev.vault_items, prev.style_files.len())).size(12).color(p.muted),
                ].align_y(Alignment::Center),
            ].spacing(6);
            if !prev.manifest.description.is_empty() {
                pc = pc.push(text(prev.manifest.description.as_str()).size(12).color(p.muted));
            }
            if !prev.risks.is_empty() {
                pc = pc.push(text(format!("⚠ Cảnh báo {} dấu hiệu rủi ro trong SKILL.md", prev.risks.len())).size(12).color(p.danger));
            }
            if !prev.blocked_files.is_empty() {
                pc = pc.push(text(format!("Đã chặn {} file không hợp lệ trong gói.", prev.blocked_files.len())).size(11.5).color(p.danger));
            }
            pc = pc.push(row![
                Space::new().width(Length::Fill),
                button(text("Huỷ").size(12.5)).padding([5, 12]).style(outline).on_press(Msg::Vault(VaultMsg::KitImportCancel)),
                button(text("Cài đặt vào máy").size(12.5).font(SEMI)).padding([5, 14]).style(ink_pill).on_press(Msg::Vault(VaultMsg::KitImportInstall)),
            ].spacing(8));
            imp = imp.push(container(pc).padding(10).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.acc))));
        }
        col = col.push(container(imp).padding(12).width(Length::Fill).style(panel(p.surface, 10.0, Some(p.line2))));

        // 2. Xuất gói .odkit từ máy hiện tại
        let style_label = vt
            .kit_style_path
            .as_ref()
            .and_then(|x| x.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Chưa đính kèm file style".into());
        let mut skill_box = Row::new().spacing(6);
        for sk in a.skills.list.iter().filter(|s| s.src == ai::library::SkillSrc::User) {
            let picked = vt.kit_picked_skills.contains(&sk.id);
            let sid = sk.id.clone();
            skill_box = skill_box.push(chip(
                format!("{}{}", if picked { "✓ " } else { "" }, sk.name),
                picked,
                Msg::Vault(VaultMsg::KitToggleSkill(sid, !picked)),
            ));
        }
        let exp = column![
            text("Đóng gói Brand Kit mới (.odkit)").size(14.5).font(SEMI).color(p.ink),
            row![
                text_input("Tên Brand Kit (vd: HITEX Brand)", &vt.kit_name).on_input(|s| Msg::Vault(VaultMsg::KitName(s))).padding([7, 10]).size(13).width(Length::FillPortion(2)).style(input),
                text_input("Tác giả", &vt.kit_author).on_input(|s| Msg::Vault(VaultMsg::KitAuthor(s))).padding([7, 10]).size(13).width(Length::FillPortion(1)).style(input),
                text_input("Phiên bản", &vt.kit_version).on_input(|s| Msg::Vault(VaultMsg::KitVersion(s))).padding([7, 10]).size(13).width(90).style(input),
            ].spacing(8),
            text_input("Mô tả ngắn…", &vt.kit_desc).on_input(|s| Msg::Vault(VaultMsg::KitDesc(s))).padding([7, 10]).size(13).style(input),
            row![
                text_input("Màu hex (cách nhau dấu phẩy)", &vt.kit_colors).on_input(|s| Msg::Vault(VaultMsg::KitColors(s))).padding([7, 10]).size(12.5).width(Length::FillPortion(1)).style(input),
                text_input("Font (cách nhau dấu phẩy)", &vt.kit_fonts).on_input(|s| Msg::Vault(VaultMsg::KitFonts(s))).padding([7, 10]).size(12.5).width(Length::FillPortion(1)).style(input),
            ].spacing(8),
            row![
                checkbox(vt.kit_include_vault).label(format!("Kèm Kho tài sản ({} mục)", vt.items.len())).on_toggle(|b| Msg::Vault(VaultMsg::KitIncludeVault(b))).size(16).text_size(12.5),
                Space::new().width(Length::Fill),
                text(style_label).size(12).color(p.muted),
                button(text("Chọn style…").size(12)).padding([4, 10]).style(outline).on_press(Msg::Vault(VaultMsg::KitPickStyle)),
                if vt.kit_style_path.is_some() {
                    Element::from(button(text("×").size(12)).padding([4, 8]).style(outline).on_press(Msg::Vault(VaultMsg::KitClearStyle)))
                } else {
                    Space::new().into()
                },
            ].spacing(8).align_y(Alignment::Center),
            if a.skills.list.iter().any(|s| s.src == ai::library::SkillSrc::User) {
                Element::from(column![text("Kỹ năng cá nhân đính kèm:").size(12).color(p.muted), skill_box.wrap()].spacing(6))
            } else {
                Element::from(text("Chưa có kỹ năng riêng (mục Của bạn) để đính kèm.").size(11.5).color(p.muted2))
            },
            row![
                Space::new().width(Length::Fill),
                button(text("Xuất gói .odkit").size(13).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::Vault(VaultMsg::KitExport)),
            ],
        ].spacing(8);
        col = col.push(container(exp).padding(12).width(Length::Fill).style(panel(p.surface, 10.0, Some(p.line2))));

        // 3. Danh sách Brand Kit đã cài
        let mut inst = column![text(format!("Brand Kit đã cài ({})", vt.installed_kits.len())).size(13.5).font(SEMI).color(p.ink)].spacing(6);
        if vt.installed_kits.is_empty() {
            inst = inst.push(text("Chưa cài Brand Kit nào trên máy này.").size(12).color(p.muted2));
        } else {
            for k in &vt.installed_kits {
                let m = &k.manifest;
                let kid = m.id.clone();
                inst = inst.push(
                    container(
                        row![
                            column![
                                text(format!("{} · v{}", m.name, m.version)).size(13).font(SEMI).color(p.ink),
                                text(format!("{} kỹ năng · {} Kho · {} style · {}", m.skill_count, m.vault_count, m.style_files.len(), if m.author.is_empty() { "Nội bộ" } else { m.author.as_str() })).size(11.5).color(p.muted),
                            ].spacing(2).width(Length::Fill),
                            button(text("Xoá").size(11.5).color(p.danger)).padding([4, 10]).style(outline).on_press(Msg::Vault(VaultMsg::KitRemove(kid))),
                        ].align_y(Alignment::Center)
                    ).padding([8, 10]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.line)))
                );
            }
        }
        col = col.push(container(inst).padding(12).width(Length::Fill).style(panel(p.surface, 10.0, Some(p.line2))));

        let mut wrap = Column::new().spacing(8);
        if let Some(e) = &vt.error {
            wrap = wrap.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        } else if let Some(s) = &vt.status {
            wrap = wrap.push(container(text(s.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.line2))));
        }
        wrap = wrap.push(scrollable(col.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill));
        wrap = wrap.push(row![
            Space::new().width(Length::Fill),
            button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::Close)),
        ]);
        wrap.height(Length::Fill).into()
    } else if vt.tab == VaultTab::BrandKitAi {
        let mut col = Column::new().spacing(12);
        let form = column![
            text("Mô tả thương hiệu để AI đồng sáng tạo gói .odkit").size(14.5).font(SEMI).color(p.ink),
            text_input("Vd: Trung tâm đào tạo AI cho sinh viên, phong cách trẻ trung, rõ ràng, nền sáng tương phản cao…", &vt.kit_ai_brief)
                .on_input(|s| Msg::Vault(VaultMsg::KitAiBrief(s)))
                .on_submit(Msg::Vault(VaultMsg::KitAiRun))
                .padding([8, 10])
                .size(13)
                .style(input),
            row![
                text_input("Tên gợi ý (tuỳ chọn)", &vt.kit_ai_hint_name)
                    .on_input(|s| Msg::Vault(VaultMsg::KitAiHintName(s)))
                    .padding([7, 10])
                    .size(12.5)
                    .width(Length::FillPortion(1))
                    .style(input),
                text_input("Màu ưu tiên (tuỳ chọn, vd: #0f172a, #2563eb)", &vt.kit_ai_hint_colors)
                    .on_input(|s| Msg::Vault(VaultMsg::KitAiHintColors(s)))
                    .padding([7, 10])
                    .size(12.5)
                    .width(Length::FillPortion(1))
                    .style(input),
                if vt.kit_ai_running {
                    button(text("Dừng").size(13).font(SEMI)).padding([7, 16]).style(outline).on_press(Msg::Vault(VaultMsg::KitAiCancel))
                } else {
                    button(text("✨ Tạo Brand Kit bằng AI").size(13).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::Vault(VaultMsg::KitAiRun))
                },
            ].spacing(8).align_y(Alignment::Center),
        ].spacing(8);
        col = col.push(container(form).padding(12).width(Length::Fill).style(panel(p.surface, 10.0, Some(p.line2))));

        if let Some(d) = &vt.kit_ai_draft {
            let mut swatches = Row::new().spacing(6).align_y(Alignment::Center);
            for hex in &d.colors {
                if let Some(c) = parse_hex_color(hex) {
                    swatches = swatches.push(
                        row![
                            container(Space::new()).width(18).height(18).style(panel(c, 4.0, Some(p.line2))),
                            text(hex.as_str()).size(11).color(p.muted),
                        ].spacing(4).align_y(Alignment::Center),
                    );
                }
            }
            let mut draft_box = column![
                row![
                    text("Bản nháp Brand Kit (có thể chỉnh trước khi lưu)").size(14).font(SEMI).color(p.ink),
                    Space::new().width(Length::Fill),
                    text(format!("{} · {} SVG/HTML", d.model_short, d.vault_items.len())).size(11.5).color(p.muted),
                ].align_y(Alignment::Center),
                text_input("Tên Brand Kit", &d.name).on_input(|s| Msg::Vault(VaultMsg::KitAiEditName(s))).padding([7, 10]).size(13).style(input),
                swatches.wrap(),
                row![
                    text_input("Bảng màu hex (ngăn dấu phẩy)", &vt.kit_ai_colors_edit).on_input(|s| Msg::Vault(VaultMsg::KitAiEditColors(s))).padding([6, 9]).size(12.5).width(Length::FillPortion(1)).style(input),
                    text_input("Font (ngăn dấu phẩy)", &vt.kit_ai_fonts_edit).on_input(|s| Msg::Vault(VaultMsg::KitAiEditFonts(s))).padding([6, 9]).size(12.5).width(Length::FillPortion(1)).style(input),
                ].spacing(8),
                text("style/theme.css").size(11.5).font(BOLD).color(p.muted),
                container(text_editor(&vt.kit_ai_css).on_action(|a| Msg::Vault(VaultMsg::KitAiEditCss(a))).size(12).height(76).padding([6, 8]).style(editor_plain)).style(panel(p.surface2, 8.0, Some(p.line2))),
                text(format!("skills/{}/SKILL.md", ai::brandkit::slugify(&d.skill_name))).size(11.5).font(BOLD).color(p.muted),
                container(text_editor(&vt.kit_ai_skill).on_action(|a| Msg::Vault(VaultMsg::KitAiEditSkill(a))).size(12).height(88).padding([6, 8]).style(editor_plain)).style(panel(p.surface2, 8.0, Some(p.line2))),
            ].spacing(7);

            if !d.vault_items.is_empty() {
                draft_box = draft_box.push(text("Tài sản mẫu đã lọc an toàn (guard::scan)").size(11.5).font(BOLD).color(p.muted));
                for (i, it) in d.vault_items.iter().enumerate() {
                    let preview: Element<Msg> = if let Some(h) = vt.kit_ai_svg_cache.get(&i) {
                        svg(h.clone()).width(48).height(48).content_fit(ContentFit::Contain).into()
                    } else {
                        container(text("HTML").size(10.5).font(BOLD).color(p.muted)).center(48).style(panel(p.surface2, 6.0, Some(p.line))).into()
                    };
                    draft_box = draft_box.push(
                        container(
                            row![
                                preview,
                                column![
                                    text(it.name.as_str()).size(12.5).font(SEMI).color(p.ink),
                                    text(format!("{} · {}", it.kind.to_uppercase(), it.tags.join(", "))).size(11).color(p.muted),
                                ].spacing(2).width(Length::Fill),
                                button(text("Bỏ").size(11.5).color(p.danger)).padding([4, 8]).style(outline).on_press(Msg::Vault(VaultMsg::KitAiDropItem(i))),
                            ].spacing(10).align_y(Alignment::Center),
                        ).padding([6, 10]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.line))),
                    );
                }
            }
            draft_box = draft_box.push(row![
                Space::new().width(Length::Fill),
                button(text("Xuất file .odkit…").size(12.5).font(SEMI)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::KitAiExport)),
                button(text("Cài đặt vào máy").size(12.5).font(SEMI)).padding([7, 16]).style(ink_pill).on_press(Msg::Vault(VaultMsg::KitAiInstall)),
            ].spacing(8));
            col = col.push(container(draft_box).padding(12).width(Length::Fill).style(panel(p.surface, 10.0, Some(p.line2))));
        }

        let mut wrap = Column::new().spacing(8);
        if let Some(e) = &vt.error {
            wrap = wrap.push(container(text(e.as_str()).size(12.5).color(p.danger)).padding([7, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
        } else if let Some(s) = &vt.status {
            wrap = wrap.push(container(text(s.as_str()).size(12.5).color(p.ok)).padding([7, 12]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.line2))));
        }
        wrap = wrap.push(scrollable(col.padding(iced::Padding { top: 2.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill));
        if !full_page {
            wrap = wrap.push(row![
                Space::new().width(Length::Fill),
                button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Vault(VaultMsg::Close)),
            ]);
        }
        wrap.height(Length::Fill).into()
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

    column![
        head,
        tabs_bar,
        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
        inner,
    ]
    .spacing(10)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn parse_hex_color(raw: &str) -> Option<Color> {
    let h = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if h.len() == 6 {
        let r = u8::from_str_radix(&h[0..2], 16).ok()?;
        let g = u8::from_str_radix(&h[2..4], 16).ok()?;
        let b = u8::from_str_radix(&h[4..6], 16).ok()?;
        Some(Color::from_rgb8(r, g, b))
    } else if h.len() == 3 {
        let r = u8::from_str_radix(&h[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&h[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&h[2..3], 16).ok()? * 17;
        Some(Color::from_rgb8(r, g, b))
    } else {
        None
    }
}
