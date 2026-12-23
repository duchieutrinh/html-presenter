//! Điều khiển Đa ngôn ngữ slide (`i18n/<lang>.json`) không phá huỷ file gốc.
//! Cho phép bật/tắt ngôn ngữ hiển thị tạm thời trên webview Xem trước & 2 màn hình Trình chiếu,
//! tạo khung dịch offline (0 token), hoặc gọi AI nhanh dịch hàng loạt theo đúng `(slide.file, block_id)`.

use crate::app::{App, Msg};
use edit::i18n::{build_template, delete_lang, label_for_lang, list_langs, load_lang, sanitize_lang_code, save_lang, LangSummary};
use edit::spell::extract_slide_text;
use iced::Task;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub enum I18nMsg {
    Open,
    Close,
    SelectLang(Option<String>),
    ToggleAudienceOpen,
    ToggleAudienceLang(String),
    TargetCode(String),
    TargetLabel(String),
    CreateTemplate,
    TranslateAi,
    AiDone(Result<(edit::i18n::DeckTranslation, usize, String), String>),
    DeleteLang(String),
    EditLang(String),
    EditSelectSlide(usize),
    EditBlock(String, String),
    SaveEditing,
    CloseEditor,
    OpenFile(String),
    OpenFolder,
}

pub struct I18nState {
    pub open: bool,
    pub active_lang: Option<String>,
    /// Bật/tắt chế độ cho khán giả tự chọn ngôn ngữ trên điện thoại (QR).
    pub audience_open: bool,
    /// Danh sách mã ngôn ngữ được diễn giả MỞ cho khán giả.
    pub audience_allowed: BTreeSet<String>,
    pub audience_configured: bool,
    pub langs: Vec<LangSummary>,
    pub stale_counts: HashMap<String, usize>,
    pub target_code: String,
    pub target_label: String,
    /// Trình soạn thảo bản dịch trực tiếp ngay trong app (không tự mở trình soạn thảo ngoài).
    pub editing: Option<edit::i18n::DeckTranslation>,
    pub edit_slide: usize,
    pub edit_dirty: bool,
    pub source_blocks: HashMap<String, Vec<edit::spell::TextBlock>>,
    pub busy: bool,
    pub status: String,
    pub error: String,
}

impl Default for I18nState {
    fn default() -> Self {
        Self {
            open: false,
            active_lang: None,
            audience_open: true,
            audience_allowed: BTreeSet::new(),
            audience_configured: false,
            langs: Vec::new(),
            stale_counts: HashMap::new(),
            target_code: String::new(),
            target_label: String::new(),
            editing: None,
            edit_slide: 0,
            edit_dirty: false,
            source_blocks: HashMap::new(),
            busy: false,
            status: String::new(),
            error: String::new(),
        }
    }
}

impl I18nState {
    pub fn all_lang_options(&self) -> Vec<remote::LangOption> {
        self.langs
            .iter()
            .map(|l| remote::LangOption { code: l.lang.clone(), label: l.label.clone() })
            .collect()
    }

    pub fn allowed_lang_options(&self) -> Vec<remote::LangOption> {
        self.langs
            .iter()
            .filter(|l| self.audience_allowed.contains(&l.lang))
            .map(|l| remote::LangOption { code: l.lang.clone(), label: l.label.clone() })
            .collect()
    }

    pub fn toggle_audience_lang(&mut self, code: &str) {
        if let Some(norm) = sanitize_lang_code(code) {
            self.audience_configured = true;
            if !self.audience_allowed.remove(&norm) && self.langs.iter().any(|l| l.lang == norm) {
                self.audience_allowed.insert(norm);
            }
        }
    }

    pub fn refresh(&mut self, root: &std::path::Path, slides: &[deck::Slide]) {
        self.langs = list_langs(root);
        self.stale_counts.clear();
        for ls in &self.langs {
            if let Some(tr) = load_lang(root, &ls.lang) {
                let mut stale = 0usize;
                for sl in slides {
                    if let Some(str_tr) = tr.slides.get(&sl.file) {
                        if let Ok(raw) = std::fs::read_to_string(root.join(&sl.file)) {
                            let cur = extract_slide_text(1, &sl.file, &raw, None, None);
                            if cur.hash != str_tr.hash {
                                stale += 1;
                            }
                        }
                    }
                }
                self.stale_counts.insert(ls.lang.clone(), stale);
            }
        }
        if !self.audience_configured {
            self.audience_allowed = self.langs.iter().map(|l| l.lang.clone()).collect();
        } else {
            self.audience_allowed.retain(|c| self.langs.iter().any(|l| &l.lang == c));
        }
        if let Some(cur) = &self.active_lang {
            if !self.langs.iter().any(|l| &l.lang == cur) {
                self.active_lang = None;
                crate::web::set_active_lang(None);
            }
        }
    }

    pub fn reset_for_deck(&mut self) {
        self.active_lang = None;
        self.audience_open = true;
        self.audience_allowed.clear();
        self.audience_configured = false;
        self.langs.clear();
        self.stale_counts.clear();
        self.editing = None;
        self.edit_slide = 0;
        self.edit_dirty = false;
        self.source_blocks.clear();
        self.error.clear();
        self.status.clear();
        self.busy = false;
        crate::web::set_active_lang(None);
    }
}

fn extract_deck_slides(d: &deck::Deck) -> Vec<edit::spell::SlideText> {
    let mut out = Vec::new();
    for (i, sl) in d.slides.iter().enumerate() {
        if let Ok(html) = std::fs::read_to_string(d.root.join(&sl.file)) {
            let meta_title = (!sl.title.trim().is_empty()).then_some(sl.title.as_str());
            let meta_notes = (!sl.notes.trim().is_empty()).then_some(sl.notes.as_str());
            out.push(extract_slide_text(i + 1, &sl.file, &html, meta_title, meta_notes));
        }
    }
    out
}

pub fn handle(a: &mut App, m: I18nMsg) -> Task<Msg> {
    match m {
        I18nMsg::Open => {
            a.menu = None;
            if let Some(d) = &a.deck {
                a.i18n.refresh(&d.root, &d.slides);
            }
            if a.i18n.target_code.is_empty() {
                a.i18n.target_code = "en".into();
                a.i18n.target_label = "English".into();
            }
            a.i18n.open = true;
            a.sync()
        }
        I18nMsg::Close => {
            a.i18n.open = false;
            a.sync()
        }
        I18nMsg::SelectLang(lang) => {
            let norm = lang.and_then(|s| sanitize_lang_code(&s));
            let loaded_tr = match (&norm, &a.deck) {
                (Some(code), Some(d)) => load_lang(&d.root, code),
                _ => None,
            };
            a.i18n.active_lang = loaded_tr.as_ref().map(|t| t.lang.clone());
            crate::web::set_active_translation(loaded_tr);
            let msg = match &a.i18n.active_lang {
                Some(code) => format!("Đang hiển thị bản dịch «{}» (file gốc giữ nguyên).", code.to_ascii_uppercase()),
                None => "Đã chuyển về ngôn ngữ gốc của bộ slide.".into(),
            };
            a.i18n.status = msg.clone();
            a.i18n.error.clear();
            a.toast(msg);
            if matches!(a.ppop, Some(crate::app::PPop::I18n)) {
                a.ppop = None;
            }
            a.ed.loaded = None;
            refresh_stage_iframes(a)
        }
        I18nMsg::ToggleAudienceOpen => {
            a.i18n.audience_open = !a.i18n.audience_open;
            let msg = if a.i18n.audience_open {
                "Đã bật chọn ngôn ngữ cho khán giả."
            } else {
                "Đã tạm tắt chọn ngôn ngữ cho khán giả."
            };
            a.i18n.status = msg.into();
            a.toast(msg);
            a.sync()
        }
        I18nMsg::ToggleAudienceLang(code) => {
            a.i18n.toggle_audience_lang(&code);
            a.sync()
        }
        I18nMsg::TargetCode(s) => {
            let auto_lbl = sanitize_lang_code(&s).map(|c| label_for_lang(&c)).unwrap_or_default();
            if a.i18n.target_label.is_empty()
                || edit::i18n::PRESET_LANGS.iter().any(|(_, l)| *l == a.i18n.target_label)
            {
                a.i18n.target_label = auto_lbl;
            }
            a.i18n.target_code = s;
            Task::none()
        }
        I18nMsg::TargetLabel(s) => {
            a.i18n.target_label = s;
            Task::none()
        }
        I18nMsg::CreateTemplate => {
            let Some(d) = a.deck.clone() else {
                a.i18n.error = "Chưa mở bộ slide nào.".into();
                return Task::none();
            };
            let slides = extract_deck_slides(&d);
            let total_blocks: usize = slides.iter().map(|s| s.blocks.len()).sum();
            if total_blocks == 0 {
                let err = "Không tìm thấy khối chữ nào trong bộ slide để tạo khung dịch.";
                a.i18n.error = err.into();
                a.toast(err);
                return Task::none();
            }
            let lbl = (!a.i18n.target_label.trim().is_empty()).then_some(a.i18n.target_label.as_str());
            match build_template(&slides, &a.i18n.target_code, lbl, now_ms())
                .and_then(|tr| save_lang(&d.root, &tr).map(|_| tr))
            {
                Ok(tr) => {
                    let code = tr.lang.clone();
                    let slide_n = tr.slides.len();
                    a.i18n.refresh(&d.root, &d.slides);
                    a.i18n.audience_allowed.insert(code.clone());
                    a.i18n.source_blocks = slides.into_iter().map(|s| (s.file, s.blocks)).collect();
                    a.i18n.edit_slide = a.idx.min(d.slides.len().saturating_sub(1));
                    a.i18n.editing = Some(tr);
                    a.i18n.edit_dirty = false;
                    let msg = format!("Đã tạo khung i18n/{code}.json ({slide_n} slide · {total_blocks} khối) — chỉnh trực tiếp bên dưới!");
                    a.i18n.status = msg.clone();
                    a.i18n.error.clear();
                    a.toast(msg);
                    return a.sync();
                }
                Err(e) => {
                    a.toast(e.clone());
                    a.i18n.error = e;
                }
            }
            Task::none()
        }
        I18nMsg::EditLang(code) => {
            let Some(d) = a.deck.clone() else { return Task::none() };
            let Some(tr) = load_lang(&d.root, &code) else {
                a.i18n.error = format!("Không đọc được gói i18n/{code}.json.");
                return Task::none();
            };
            let slides = extract_deck_slides(&d);
            a.i18n.source_blocks = slides.into_iter().map(|s| (s.file, s.blocks)).collect();
            a.i18n.edit_slide = a.idx.min(d.slides.len().saturating_sub(1));
            a.i18n.editing = Some(tr);
            a.i18n.edit_dirty = false;
            a.i18n.status = format!("Đang sửa trực tiếp bản dịch «{}».", code.to_ascii_uppercase());
            a.i18n.error.clear();
            Task::none()
        }
        I18nMsg::EditSelectSlide(idx) => {
            a.i18n.edit_slide = idx;
            Task::none()
        }
        I18nMsg::EditBlock(bid, val) => {
            if let (Some(d), Some(tr)) = (&a.deck, a.i18n.editing.as_mut()) {
                if let Some(sl) = d.slides.get(a.i18n.edit_slide) {
                    let entry = tr.slides.entry(sl.file.clone()).or_insert_with(|| edit::i18n::SlideTranslation {
                        hash: String::new(),
                        blocks: std::collections::BTreeMap::new(),
                    });
                    entry.blocks.insert(bid, val);
                    a.i18n.edit_dirty = true;
                }
            }
            Task::none()
        }
        I18nMsg::SaveEditing => {
            let (Some(d), Some(mut tr)) = (a.deck.clone(), a.i18n.editing.clone()) else {
                return Task::none();
            };
            tr.updated_ms = now_ms();
            match save_lang(&d.root, &tr) {
                Ok(_) => {
                    let code = tr.lang.clone();
                    a.i18n.edit_dirty = false;
                    a.i18n.active_lang = Some(code.clone());
                    a.i18n.audience_allowed.insert(code.clone());
                    crate::web::set_active_translation(Some(tr.clone()));
                    a.i18n.editing = Some(tr);
                    a.i18n.refresh(&d.root, &d.slides);
                    let msg = format!("Đã lưu i18n/{code}.json & áp dụng hiển thị ngay!");
                    a.i18n.status = msg.clone();
                    a.i18n.error.clear();
                    a.toast(msg);
                    a.ed.loaded = None;
                    return refresh_stage_iframes(a);
                }
                Err(e) => {
                    a.i18n.error = e.clone();
                    a.toast(e);
                }
            }
            Task::none()
        }
        I18nMsg::CloseEditor => {
            a.i18n.editing = None;
            a.i18n.edit_dirty = false;
            Task::none()
        }
        I18nMsg::TranslateAi => {
            let Some(d) = a.deck.clone() else { return Task::none() };
            let Some(code) = sanitize_lang_code(&a.i18n.target_code) else {
                a.i18n.error = "Mã ngôn ngữ đích không hợp lệ (vd: en, ja, ko, zh, fr).".into();
                return Task::none();
            };
            let slides = extract_deck_slides(&d);
            if slides.is_empty() {
                a.i18n.error = "Không tìm thấy chữ nào trong bộ slide.".into();
                return Task::none();
            }
            let svc = a.ai.svc.clone();
            let rp = ai::router::RouterPrefs {
                slot_strong: a.prefs.ai_slot_strong(),
                slot_fast: a.prefs.ai_slot_fast(),
                auto_route: a.prefs.ai_auto_route(),
                low_spec_mode: a.prefs.low_spec_mode(),
                confirm_threshold: a.prefs.ai_confirm_threshold(),
            };
            let pref_acc = (!a.ai.account.is_empty()).then(|| a.ai.account.clone());
            let avail: HashMap<String, Vec<String>> = a
                .ai
                .conn
                .models
                .iter()
                .map(|(k, v)| (k.clone(), v.iter().map(|(mid, _)| mid.clone()).collect()))
                .collect();
            let lbl = (!a.i18n.target_label.trim().is_empty()).then(|| a.i18n.target_label.clone());
            let cancel = ai::CancellationToken::new();
            a.i18n.busy = true;
            a.i18n.error.clear();
            a.i18n.status = format!("Đang dịch {} slide sang «{code}»…", slides.len());
            Task::perform(
                async move {
                    svc.translate_deck(&rp, pref_acc.as_deref(), &avail, slides, code, lbl, cancel).await
                },
                |r| Msg::I18n(I18nMsg::AiDone(r)),
            )
        }
        I18nMsg::AiDone(res) => {
            a.i18n.busy = false;
            match res {
                Ok((tr, blocks, model)) => {
                    if let Some(d) = a.deck.clone() {
                        match save_lang(&d.root, &tr) {
                            Ok(_) => {
                                let code = tr.lang.clone();
                                a.i18n.active_lang = Some(code.clone());
                                crate::web::set_active_translation(Some(tr));
                                a.i18n.refresh(&d.root, &d.slides);
                                a.i18n.audience_allowed.insert(code.clone());
                                let msg = format!("Đã dịch {blocks} khối chữ sang «{}» ({model})!", code.to_ascii_uppercase());
                                a.i18n.status = msg.clone();
                                a.i18n.error.clear();
                                a.toast(msg);
                                a.ed.loaded = None;
                                return refresh_stage_iframes(a);
                            }
                            Err(e) => a.i18n.error = e,
                        }
                    }
                }
                Err(e) => a.i18n.error = e,
            }
            Task::none()
        }
        I18nMsg::DeleteLang(code) => {
            if let Some(d) = a.deck.clone() {
                if let Err(e) = delete_lang(&d.root, &code) {
                    a.i18n.error = e;
                } else {
                    if a.i18n.active_lang.as_deref() == Some(code.as_str()) {
                        a.i18n.active_lang = None;
                        crate::web::set_active_lang(None);
                    }
                    a.i18n.refresh(&d.root, &d.slides);
                    let msg = format!("Đã xoá bản dịch i18n/{code}.json.");
                    a.i18n.status = msg.clone();
                    a.i18n.error.clear();
                    a.toast(msg);
                    return refresh_stage_iframes(a);
                }
            }
            Task::none()
        }
        I18nMsg::OpenFile(code) => {
            if let Some(d) = &a.deck {
                if let Some(p) = edit::i18n::lang_path(&d.root, &code) {
                    if p.is_file() {
                        let _ = open::that_detached(&p);
                    }
                }
            }
            Task::none()
        }
        I18nMsg::OpenFolder => {
            if let Some(d) = &a.deck {
                let dir: PathBuf = edit::i18n::lang_dir(&d.root);
                let _ = std::fs::create_dir_all(&dir);
                let _ = open::that_detached(&dir);
            }
            Task::none()
        }
    }
}

/// Làm mới CHỈ các `iframe` slide bên trong `stage.html` (KHÔNG gọi `location.reload()`),
/// giữ nguyên cầu nối WASM, trạng thái `ready` và tránh chớp đen/giật trên màn diễn giả & khán giả.
fn refresh_stage_iframes(a: &mut App) -> Task<Msg> {
    const JS: &str = "document.querySelectorAll('iframe.sv-frame').forEach(f => { if (f.getAttribute('src')) { f.src = f.src; } })";
    let mut ts = vec![a.sync()];
    for s in [crate::web::Slot::Preview, crate::web::Slot::Cur, crate::web::Slot::Next] {
        ts.push(crate::web::with(a.main, s, Msg::Ignore, |v| {
            let _ = v.evaluate_script(JS);
        }));
    }
    if let Some(sh) = &a.showing {
        ts.push(crate::web::with(sh.audience, crate::web::Slot::Audience, Msg::Ignore, |v| {
            let _ = v.evaluate_script(JS);
        }));
    }
    Task::batch(ts)
}

/// Callback dịch HTML slide gắn vào `RemoteServer` (giữ crate `remote` 0 dep nội bộ).
pub fn make_translator() -> remote::SlideTranslator {
    std::sync::Arc::new(|root: &std::path::Path, rel: &str, lang: &str, html: &str| {
        if let Some(tr) = load_lang(root, lang) {
            if let Some(slide_tr) = tr.slides.get(rel) {
                let (out, applied, _) = edit::i18n::apply_translation_to_html(html, rel, None, slide_tr);
                if applied > 0 {
                    return out;
                }
            }
        }
        html.to_string()
    })
}
