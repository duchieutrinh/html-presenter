//! Trạng thái và xử lý của app (thay `main.js` của bản Electron).

mod connect;
mod gammactl;
pub use connect::{Ac, Connect};
pub use gammactl::{status_text as gammactl_status, Gm, GammaUi};

use crate::layout::{self, R};
use crate::library::{self, DeckItem, VideoItem};
use crate::prefs::{Dirs, Prefs, RecentItem};
use crate::web::{self, Slot};
use crate::monitors;
use crate::jobs;
use crate::remotectl::{self, ETab, Engage, RTab, Remote};
use deck::Deck;
use iced::widget::{image, text_editor};
use iced::{keyboard, mouse, window, Point, Size, Subscription, Task};
use present::{Cmd, Screen, Show};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page { Start, Slides, Videos, Vault, Deck, Edit }

/// Cạnh panel đang kéo thả để đổi kích thước tự do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragSplit { Rail, DeckLeft, EditLeft, EditRight, Notes }

/// Menu thả xuống trên thanh trên.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu { File, Export, Add, Ai, EFile, EEdit, EView }

/// Popup trên thanh của màn người trình bày.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PPop { Timer, Engage, I18n, Remote, Display }

/// Bảng nhỏ góc phải khi xuất file (export.js).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftTab { Slides, Comps }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightTab { Props, Ai }

/// Trạng thái màn sửa slide.
pub struct EditState {
    pub left: LeftTab,
    pub right: RightTab,
    pub undo: bool,
    pub redo: bool,
    pub ready: bool,
    pub loaded: Option<(String, usize)>,
    pub sel_label: String,
    pub saved: Option<(String, Instant)>,
    pub notes: text_editor::Content,
    pub notes_file: Option<String>,
    pub notes_at: Option<Instant>,
    pub notes_state: String,
    pub comps: Vec<edit::Component>,
}

pub struct ExportPanel {
    pub kind: export::Kind,
    pub text: String,
    /// tiến độ 0..1; None = không có thanh
    pub part: Option<f32>,
    pub state: XState,
    pub shown_at: Instant,
}
#[derive(Clone, PartialEq)]
pub enum XState { Running, Failed, Done(PathBuf) }

pub fn kind_name(k: export::Kind) -> &'static str { match k { export::Kind::Pdf => "PDF", export::Kind::Pptx => "PowerPoint", export::Kind::Html => "file HTML" } }

/// Hướng dẫn cho người mới.
/// Thao tác cửa sổ từ header tự vẽ.
#[derive(Debug, Clone, Copy)]
pub enum WinAct { Drag, Max, Min, Close, Resize(window::Direction) }

#[derive(Debug, Clone, Copy)]
pub enum Guide { Open, Go(i32), Close }

/// Sự kiện trợ lý AI (bọc cho gọn Debug).
#[derive(Clone)]
pub struct Ai(pub ai::AiEvent);
impl std::fmt::Debug for Ai { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("AiEvent") } }

/// Máy chủ đang chạy (bọc để `Msg` in được bằng Debug).
#[derive(Clone)]
pub struct Srv(pub Arc<remote::RemoteServer>);
impl std::fmt::Debug for Srv { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("RemoteServer") } }

pub struct Showing {
    pub show: Show,
    pub audience: window::Id,
    pub audience_size: Size,
    pub audience_ready: bool,
    pub typed_at: Option<Instant>,
    /// chỉ một màn hình: cửa sổ chiếu đang thu nhỏ để xem màn người trình bày
    pub audience_hidden: bool,
}

/// Những gì đã gửi cho một webview (để không gửi lặp).
#[derive(Default, Clone)]
struct ViewSt {
    ready: bool,
    rect: Option<R>,
    visible: Option<bool>,
    file: Option<String>,
    prefetch: Option<String>,
    step: Option<u32>,
    cover: Option<(String, String)>,
    jump: Option<String>,
    replay: u32,
    /// trạng thái lớp phủ đã gửi (màn chiếu)
    overlay: Option<String>,
    /// chế độ bút đã gửi (màn người trình bày)
    draw_mode: Option<(String, String)>,
    interact: Option<bool>,
    clear_ink: u32,
}

pub struct App {
    pub main: window::Id,
    pub size: Size,
    pub dirs: Dirs,
    pub prefs: Prefs,
    pub page: Page,
    pub menu: Option<Menu>,
    pub side: bool,
    pub library: Vec<DeckItem>,
    pub videos: Vec<VideoItem>,
    pub confirm_remove: Option<PathBuf>,
    pub spec_open: bool,
    pub deck: Option<Arc<Deck>>,
    pub deck_path: Option<PathBuf>,
    pub current: web::Current,
    pub idx: usize,
    pub thumbs: Vec<Option<image::Handle>>,
    pub showing: Option<Showing>,
    pub ppop: Option<PPop>,
    pub timer_custom: String,
    pub error: Option<String>,
    pub toast: Option<(String, Instant)>,
    pub ai_text: text_editor::Content,
    pub ai_files: Vec<PathBuf>,
    pub notes_size: f32,
    pub notes_ratio: f32,
    pub rail_w: f32,
    pub rail_right: bool,
    pub settings_open: bool,
    pub template_kit: Option<String>,
    pub deck_left_ratio: f32,
    pub edit_left_ratio: f32,
    pub edit_right_ratio: f32,
    pub drag_split: Option<DragSplit>,
    pub hover_split: Option<DragSplit>,
    pub export: Option<ExportPanel>,
    pub remote: Remote,
    pub ed: EditState,
    pub ai: crate::aictl::AiUi,
    pub spell: crate::ui::diff_review::SpellState,
    pub skills: crate::ui::skills::SkillState,
    pub vault: crate::ui::vault::VaultState,
    pub collab: crate::collabctl::CollabState,
    pub i18n: crate::i18nctl::I18nState,
    pub multi_slides: std::collections::BTreeSet<usize>,
    pub select_anchor: Option<usize>,
    pub shift: bool,
    pub ctrl: bool,
    pub gm: GammaUi,
    /// bước hướng dẫn đang hiện
    pub guide: Option<usize>,
    /// lần đầu mở app (xem xong thì kiểm tra kết nối AI)
    pub guide_first: bool,
    /// video đang chờ bấm "Xoá" lần hai
    pub confirm_video: Option<PathBuf>,
    /// dòng bộ slide đang rê chuột (hiện nút ×)
    pub hover_deck: Option<PathBuf>,
    pub hover_strip: Option<usize>,
    pub engage: Engage,
    pub copilot: crate::ui::engage::CopilotState,
    export_cancel: Option<capture::Cancel>,
    thumb_gen: u64,
    thumb_cancel: Option<capture::Cancel>,
    thumb_error_shown: bool,
    jobs_tx: mpsc::Sender<jobs::Event>,
    jobs_rx: mpsc::Receiver<jobs::Event>,
    main_ready: bool,
    /// hệ số phóng của từng cửa sổ (Iced vẽ theo px logic, webview đặt theo px vật lý)
    scales: HashMap<window::Id, f32>,
    views: HashMap<Slot, ViewSt>,
    tx: mpsc::Sender<(Slot, String)>,
    rx: mpsc::Receiver<(Slot, String)>,
    selftest: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum Msg {
    MainOpened,
    /// (cửa sổ, hệ số phóng, cỡ logic thật)
    Scale(window::Id, f32, Size),
    Resized(window::Id, Size),
    CloseRequested(window::Id),
    Win(WinAct),
    AudienceOpened(window::Id),
    CloseAudience(window::Id),
    Tick,
    Key(keyboard::Key, keyboard::Modifiers),
    Mods { shift: bool, ctrl: bool },
    Dropped(PathBuf),
    Ignore,
    // trang chủ, thư viện
    Page(Page),
    Menu(Option<Menu>),
    SetTheme(crate::ui::style::ThemeId),
    SettingsOpen(bool),
    OpenLog,
    SetRailSide(bool),
    SetRailWidth(f32),
    PickTemplateKit(Option<String>),
    NewFromTemplate(String),
    PlaceComp(String, String),
    ToggleSide,
    PickFolder,
    PickFile,
    PickPowerPoint,
    Picked(Option<PathBuf>),
    Open(PathBuf),
    AskRemove(Option<PathBuf>),
    Remove(PathBuf),
    SpecToggle,
    AiEdit(text_editor::Action),
    AiAttach,
    AiAttached(Vec<PathBuf>),
    AiUnattach(usize),
    AiGo,
    VideoOpen(PathBuf),
    VideoSave(PathBuf, String),
    VideoSaveTo(PathBuf, Option<PathBuf>),
    VideoRemove(PathBuf),
    Soon(&'static str),
    Toast(String),
    // bộ slide
    Select(usize),
    Start(usize),
    // trình chiếu
    Show(Cmd),
    PPop(Option<PPop>),
    TimerCustom(String),
    TimerCustomSet,
    NotesSize(f32),
    SplitStart(DragSplit),
    SplitHover(Option<DragSplit>),
    CursorMove(Point),
    MouseDown(window::Id),
    MouseUp,
    SetDisplay(Option<String>),
    DrawColor(String),
    // xuất file
    Export(export::Kind),
    ExportTo(export::Kind, Option<PathBuf>),
    ExportStop,
    ExportClose,
    ExportShow(PathBuf),
    // trợ lý AI
    AiEv(Ai),
    AiAccounts(serde_json::Value),
    AiInput(text_editor::Action),
    AiSend,
    AiConfirmSend,
    AiCancelSend,
    AiQuick(String),
    Spell(crate::ui::diff_review::SpellMsg),
    Skill(crate::ui::skills::SkillMsg),
    Vault(crate::ui::vault::VaultMsg),
    Collab(crate::collabctl::CollabMsg),
    I18n(crate::i18nctl::I18nMsg),
    ClearMultiSlides,
    AiFiles,
    AiFilesPicked(Vec<PathBuf>),
    AiUnfile(usize),
    AiUndo(String),
    AiChatOpen(String),
    AiChatNew,
    AiChatDel,
    AiAccount(String),
    AiBriefToggle,
    AiBriefRm(String),
    AiUnqueue(String, bool),
    AiDone(Result<serde_json::Value, String>),
    Ac(Ac),
    OpenUrl(String),
    Gm(Gm),
    Guide(Guide),
    RevealDeck,
    HoverDeck(Option<PathBuf>),
    HoverStrip(Option<usize>),
    ReloadDeck,
    // màn sửa slide
    EditOpen,
    EditLeft(LeftTab),
    EditRight(RightTab),
    EditCmd(&'static str, serde_json::Value),
    SlideAct(&'static str, usize),
    NotesEdit(text_editor::Action),
    InsertComp(String),
    DeleteComp(String),
    AddImage,
    ImagePicked(String, Option<PathBuf>),
    SaveZip,
    ZipPicked(Option<PathBuf>),
    // điện thoại / QR / tương tác
    RemoteStarted(Result<Srv, String>),
    RemoteEv(remote::RemoteEvent),
    RemoteStart,
    RemoteStop,
    RemoteStopped,
    RemoteTab(RTab),
    QrMode(String),
    TunnelDownload,
    RelayUrl(String),
    RelayToken(String),
    RelayCreate,
    /// phòng + QR SVG do máy chủ vẽ + khoá phòng
    RelayJoined(Result<(remote::relay::RoomInfo, String, remote::relay::RelayRoom), String>),
    RelayHost(tokio::task::AbortHandle),
    RelayToggle,
    RelayToggled(Result<remote::relay::RoomInfo, String>),
    RelayLeave,
    TunnelToggle,
    TunnelDone(remote::TunnelStatus),
    CustomUrl(String),
    CustomUrlSet,
    EngageTab(ETab),
    /// lệnh hỏi đáp / bình chọn của diễn giả (tên, đối số) như điện thoại gửi
    AudCmd(String, serde_json::Value),
    QaExport,
    CopilotRun,
    CopilotCancel,
    CopilotDone(Result<ai::copilot::CopilotResult, String>),
    CopilotJump(usize),
    CopilotClear,
    PollQ(String),
    PollOpt(usize, String),
    PollCreate,
}

/// Hỏi hệ số phóng và cỡ thật của cửa sổ rồi gửi `then`.
fn measure(id: window::Id, then: Msg) -> Task<Msg> {
    window::scale_factor(id).then(move |s| { let then = then.clone(); window::size(id).map(move |sz| Msg::Scale(id, s, sz)).chain(Task::done(then)) })
}

/// Tên phím theo chuẩn KeyboardEvent.key (dùng chung bảng phím với sân khấu trong webview).
fn key_name(k: &keyboard::Key) -> Option<String> {
    use keyboard::key::Named as N;
    Some(match k {
        keyboard::Key::Character(c) => c.to_string(),
        keyboard::Key::Named(n) => match n {
            N::ArrowRight => "ArrowRight", N::ArrowLeft => "ArrowLeft", N::ArrowUp => "ArrowUp", N::ArrowDown => "ArrowDown",
            N::PageDown => "PageDown", N::PageUp => "PageUp", N::Home => "Home", N::End => "End", N::Tab => "Tab",
            N::Space => " ", N::Enter => "Enter", N::Backspace => "Backspace", N::Escape => "Escape", N::F5 => "F5",
            _ => return None,
        }.to_string(),
        _ => return None,
    })
}

impl App {
    pub fn boot() -> (Self, Task<Msg>) {
        #[cfg(target_os = "linux")]
        {
            // WebKitGTK dựng bằng DMA-BUF thì đụng bộ bắt lỗi X11 của winit (GLXBadWindow) → tắt riêng chế độ đó
            if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1"); }
            gtk::init().expect("Không khởi động được GTK");
        }
        let dirs = Dirs::detect();
        let log_file = crate::diag::init(&dirs.data);
        crate::diag::log("BOOT", &format!(
            "os={} arch={} data={} ICED_BACKEND={:?} WGPU_BACKEND={:?} ICED_PRESENT_MODE={:?} monitors={:?}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            dirs.data.display(),
            std::env::var("ICED_BACKEND").ok(),
            std::env::var("WGPU_BACKEND").ok(),
            std::env::var("ICED_PRESENT_MODE").ok(),
            monitors::list(),
        ));
        let _ = log_file;
        web::set_cache_dir(dirs.cache.join("webview2"));
        let bin_dir = dirs.data.join("bin");
        let (ai_data, ai_decks) = (dirs.data.clone(), dirs.decks.clone());
        let (gm_data, gm_decks) = (dirs.data.clone(), dirs.decks.clone());
        let prefs = Prefs::load(&dirs.data.join("prefs.json"));
        crate::ui::style::set_theme(crate::ui::style::ThemeId::from_id(&prefs.ui_theme()));
        let gm_sel = prefs.home_gen_gamma();
        let (tx, rx) = mpsc::channel();
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let size = Size::new(1280.0, 820.0);
        let (main, open) = window::open(window::Settings {
            size, min_size: Some(Size::new(900.0, 600.0)), exit_on_close_request: false,
            // như Electron titleBarStyle:'hidden': không có thanh tiêu đề hệ thống, nút cửa sổ nằm trong header
            decorations: false,
            icon: window::icon::from_rgba(include_bytes!("../assets/icon-64.rgba").to_vec(), 64, 64).ok(),
            ..Default::default()
        });
        let selftest = std::env::var("OPENDECK_SELFTEST").ok().map(|_| 0);
        let arg = std::env::args_os().nth(1).map(PathBuf::from);
        let notes_size = prefs.notes_size();
        let notes_ratio = prefs.notes_ratio();
        let rail_w = prefs.rail_width();
        let rail_right = prefs.rail_right();
        let deck_left_ratio = prefs.deck_left_ratio();
        let edit_left_ratio = prefs.edit_left_ratio();
        let edit_right_ratio = prefs.edit_right_ratio();
        let side = !prefs.bool("noSide");
        let mut app = App {
            main, size, dirs, prefs, page: Page::Start, menu: None, side, library: vec![], videos: vec![], confirm_remove: None, spec_open: false,
            deck: None, deck_path: None, current: Arc::new(RwLock::new(None)), idx: 0, thumbs: vec![], showing: None, ppop: None,
            timer_custom: String::new(), error: None, toast: None, ai_text: text_editor::Content::new(), ai_files: vec![], notes_size, notes_ratio, rail_w, rail_right, settings_open: false, template_kit: None, deck_left_ratio, edit_left_ratio, edit_right_ratio, drag_split: None, hover_split: None,
            export: None, remote: Remote::new(&bin_dir), ai: crate::aictl::AiUi::new(&ai_data, &ai_decks), spell: crate::ui::diff_review::SpellState::default(), skills: crate::ui::skills::SkillState::default(), vault: crate::ui::vault::VaultState::default(), collab: crate::collabctl::CollabState::default(), i18n: crate::i18nctl::I18nState::default(), multi_slides: std::collections::BTreeSet::new(), select_anchor: None, shift: false, ctrl: false, gm: GammaUi::new(&gm_data, &gm_decks, gm_sel), guide: None, guide_first: false, confirm_video: None, hover_deck: None, hover_strip: None, ed: EditState { left: LeftTab::Slides, right: RightTab::Props, undo: false, redo: false, ready: false, loaded: None, sel_label: String::new(), saved: None, notes: text_editor::Content::new(), notes_file: None, notes_at: None, notes_state: String::new(), comps: vec![] }, engage: Engage::default(), copilot: Default::default(), export_cancel: None, thumb_gen: 0, thumb_cancel: None, thumb_error_shown: false, jobs_tx, jobs_rx, main_ready: false, scales: HashMap::new(), views: HashMap::new(), tx, rx, selftest,
        };
        app.vault.installed_kits = ai::brandkit::list_installed_kits(&app.dirs.data);
        app.remote.relay_url = app.prefs.relay_url();
        app.remote.relay_token = app.prefs.relay_token();
        app.refresh_library();
        let mut t = vec![open.then(move |id| measure(id, Msg::MainOpened))];
        // sự kiện của trợ lý AI
        let rx = app.ai.svc.events();
        t.push(Task::run(futures::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(e) => return Some((Msg::AiEv(Ai(e)), rx)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return None,
                }
            }
        }), |m| m));
        let svc = app.ai.svc.clone();
        t.push(Task::perform(async move { svc.accounts_view(true).await }, Msg::AiAccounts));
        app.ai.refresh();
        app.skills.refresh(&app.ai.svc);
        if app.selftest.is_none() && !app.prefs.guide_done() { app.guide = Some(0); app.guide_first = true; }
        if let Some(p) = arg { t.push(Task::done(Msg::Open(p))) }
        (app, Task::batch(t))
    }

    pub fn refresh_library(&mut self) {
        self.library = library::library(&self.prefs.recent(), &self.dirs.decks);
        self.videos = library::videos(&self.dirs.videos());
    }

    fn save_prefs(&self) {
        if let Err(e) = self.prefs.save(&self.dirs.data.join("prefs.json")) {
            crate::diag::log("ERR", &format!("prefs.save: {e}"));
            eprintln!("Không lưu được thiết lập: {e}");
        }
    }

    pub fn toast(&mut self, s: impl Into<String>) { self.toast = Some((s.into(), Instant::now())) }

    pub fn ratio(&self) -> f32 { self.deck.as_ref().map(|d| d.size.0 as f32 / d.size.1.max(1) as f32).unwrap_or(16.0 / 9.0) }

    pub fn deck_size(&self) -> (u32, u32) { self.deck.as_ref().map(|d| d.size).unwrap_or((1920, 1080)) }

    fn file(&self, i: usize) -> Option<String> { self.deck.as_ref().and_then(|d| d.slides.get(i)).map(|s| s.file.clone()) }

    /// Có lớp phủ Iced nào che vùng webview (menu, popup, lưới, hoặc đang kéo splitter) không.
    fn covered(&self) -> bool { self.menu.is_some() || self.confirm_remove.is_some() || self.settings_open || self.collab.open || self.i18n.open || self.ai.conn.open || self.ai.pending_send.is_some() || self.spell.open || self.skills.open || (self.vault.open && self.page != Page::Vault) || self.guide.is_some() || self.drag_split.is_some() }

    /// Webview mong muốn: (chỗ, cửa sổ, vùng, hiện?, file, tải sẵn, bước, lớp phủ, ô gõ số)
    #[allow(clippy::type_complexity)]
    fn wanted(&self) -> Vec<(Slot, window::Id, R, bool, Option<String>, Option<String>, u32, (String, String), String)> {
        let mut v = Vec::new();
        let (w, h) = (self.size.width, self.size.height);
        let none = || (String::new(), String::new());
        match &self.showing {
            None => {
                let lw = layout::side(w, self.deck_left_ratio);
                let elw = layout::edit_left(w, self.edit_left_ratio);
                let erw = layout::edit_right(w, self.edit_right_ratio);
                let nh = layout::notes_h(h, self.notes_ratio);
                let enh = layout::edit_notes_h(h, self.notes_ratio);
                let vis = self.deck.is_some() && self.page == Page::Deck && !self.covered();
                v.push((Slot::Preview, self.main, layout::deck_preview_at(w, h, self.side, lw, nh, self.rail_w, self.rail_right), vis, self.file(self.idx), self.file(self.idx + 1), 0, none(), String::new()));
                let evis = self.deck.is_some() && self.page == Page::Edit && !self.covered();
                v.push((Slot::Edit, self.main, layout::edit_view(w, h, self.side, self.ed.right == RightTab::Props, elw, erw, enh), evis, None, None, 0, none(), String::new()));
                for s in [Slot::Cur, Slot::Next] { v.push((s, self.main, R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, false, None, None, 0, none(), String::new())) }
            }
            Some(s) => {
                let sh = &s.show;
                let (cur, next) = layout::presenter(w, h);
                let calm = self.ppop.is_none() && !sh.grid;
                let cover = match sh.screen {
                    Some(Screen::Black) => ("black".to_string(), "Màn chiếu đang đen. Bấm B để tiếp tục.".to_string()),
                    Some(Screen::White) => ("white".into(), "Màn chiếu đang trắng. Bấm W để tiếp tục.".into()),
                    Some(Screen::End) => ("end".into(), "Hết slide. Bấm tiếp để thoát.".into()),
                    None => none(),
                };
                let jump = sh.typed.map(|n| format!("Tới slide {n} ↵")).unwrap_or_default();
                v.push((Slot::Preview, self.main, R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, false, None, None, 0, none(), String::new()));
                v.push((Slot::Edit, self.main, R { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, false, None, None, 0, none(), String::new()));
                v.push((Slot::Cur, self.main, cur, calm, self.file(sh.index), self.file(sh.index + 1), sh.step, cover.clone(), jump));
                v.push((Slot::Next, self.main, next, calm && sh.next_index().is_some(), sh.next_index().and_then(|n| self.file(n)), None, 0, none(), String::new()));
                if s.audience_ready {
                    let acover = match sh.screen { Some(Screen::Black) | Some(Screen::End) => ("black".to_string(), String::new()), Some(Screen::White) => ("white".into(), String::new()), None => none() };
                    v.push((Slot::Audience, s.audience, layout::audience(s.audience_size.width, s.audience_size.height), true, self.file(sh.index), self.file(sh.index + 1), sh.step, acover, String::new()));
                }
            }
        }
        v
    }

    /// Đồng bộ mọi webview với trạng thái: tạo nếu cần, đặt chỗ, ẩn/hiện, gửi lệnh cho sân khấu.
    pub fn sync(&mut self) -> Task<Msg> {
        let mut t = Vec::new();
        let size = self.deck_size();
        let replay = self.showing.as_ref().map(|s| s.show.replay).unwrap_or(0);
        let clear_ink = self.showing.as_ref().map(|s| s.show.clear_ink).unwrap_or(0);
        let overlay = self.overlay_json();
        let draw_mode = self.showing.as_ref().map(|s| (match s.show.draw { Some(present::Draw::Laser) => "laser", Some(present::Draw::Pen) => "pen", None => "" }.to_string(), s.show.draw_color.clone())).unwrap_or_default();
        let interact = self.showing.as_ref().is_some_and(|s| s.show.interact);
        for (slot, win, r, vis, file, pre, step, cover, jump) in self.wanted() {
            let k = self.scales.get(&win).copied().unwrap_or(1.0);
            let r = R { x: r.x * k, y: r.y * k, w: r.w * k, h: r.h * k };
            if self.deck.is_none() && !self.views.contains_key(&slot) { continue }
            if !self.views.contains_key(&slot) {
                if !vis || (win == self.main && !self.main_ready) { continue }
                self.views.insert(slot, ViewSt { rect: Some(r), visible: Some(true), ..Default::default() });
                t.push(web::create(win, slot, self.current.clone(), self.tx.clone(), size, r, true, Msg::Ignore));
                continue;
            }
            let st = self.views.get_mut(&slot).unwrap();
            let mut js: Vec<String> = Vec::new();
            let bounds = (st.rect != Some(r)).then_some(r);
            st.rect = Some(r);
            let visible = (st.visible != Some(vis)).then_some(vis);
            st.visible = Some(vis);
            if st.ready && slot != Slot::Edit {
                if file != st.file {
                    if let Some(f) = &file { js.push(web::call("show", &[f.clone().into(), "".into(), 0.into()])) }
                    st.file = file.clone(); st.step = Some(0);
                }
                if pre != st.prefetch { js.push(web::call("prefetch", &[pre.clone().unwrap_or_default().into()])); st.prefetch = pre; }
                if st.step != Some(step) { js.push(web::call("set_step", &[step.into()])); st.step = Some(step); }
                if st.cover.as_ref() != Some(&cover) { js.push(web::call("cover", &[cover.0.clone().into(), cover.1.clone().into()])); st.cover = Some(cover); }
                if st.jump.as_ref() != Some(&jump) { js.push(web::call("jump", &[jump.clone().into()])); st.jump = Some(jump); }
                if (slot == Slot::Audience || slot == Slot::Cur) && st.replay != replay { st.replay = replay; js.push(web::call("replay", &[])) }
                if slot == Slot::Audience && st.overlay.as_ref() != Some(&overlay) { js.push(web::call("overlay", &[overlay.clone().into()])); st.overlay = Some(overlay.clone()); }
                if slot == Slot::Cur && st.draw_mode.as_ref() != Some(&draw_mode) { js.push(web::call("draw_mode", &[draw_mode.0.clone().into(), draw_mode.1.clone().into()])); st.draw_mode = Some(draw_mode.clone()); }
                if (slot == Slot::Audience || slot == Slot::Cur) && st.interact != Some(interact) {
                    st.interact = Some(interact);
                    js.push(web::call("set_interact", &[interact.into()]));
                }
                if (slot == Slot::Audience || slot == Slot::Cur) && st.clear_ink != clear_ink {
                    st.clear_ink = clear_ink;
                    if slot == Slot::Cur { js.push(web::call("clear_ink", &[])) } else { js.push(web::call("draw", &[r#"{"type":"clear"}"#.into()])) }
                    if slot == Slot::Cur { if let Some(srv) = &self.remote.server { srv.broadcast_draw(serde_json::json!({"type": "clear"})) } }
                }
            }
            if bounds.is_none() && visible.is_none() && js.is_empty() { continue }
            if bounds.is_some() || visible.is_some() || !js.is_empty() {
                let js_head: Vec<&str> = js.iter().map(|s| s.split('(').next().unwrap_or(s.as_str())).collect();
                crate::diag::log("WEB", &format!(
                    "sync slot={slot:?} win={win:?} bounds={:?} vis={visible:?} js={js_head:?}",
                    bounds.map(|b| (b.x.round() as i32, b.y.round() as i32, b.w.round() as i32, b.h.round() as i32))
                ));
            }
            t.push(web::with(win, slot, Msg::Ignore, move |v| {
                if let Some(r) = bounds {
                    if let Err(e) = v.set_bounds(web::rect(r)) {
                        crate::diag::log("ERR", &format!("set_bounds slot={slot:?}: {e}"));
                    }
                }
                if let Some(b) = visible {
                    if let Err(e) = v.set_visible(b) {
                        crate::diag::log("ERR", &format!("set_visible slot={slot:?} b={b}: {e}"));
                    }
                }
                for s in js {
                    if let Err(e) = v.evaluate_script(&s) {
                        crate::diag::log("ERR", &format!("eval slot={slot:?}: {e}"));
                    }
                }
            }));
        }
        Task::batch(t)
    }

    fn reset_views(&mut self) {
        // bộ slide khác: sân khấu phải nạp lại từ đầu (kích thước có thể khác)
        for (_, st) in self.views.iter_mut() { st.file = None; st.prefetch = None; st.step = None; }
    }

    fn open(&mut self, p: PathBuf) -> Task<Msg> {
        self.error = None;
        self.menu = None;
        match deck::open_package(&p, &self.dirs.cache.join("goi")) {
            Ok(d) if d.slides.is_empty() => { self.error = Some("Bộ slide không có slide nào.".into()); Task::none() }
            Ok(d) => {
                let p = std::fs::canonicalize(&p).unwrap_or(p);
                let title = if d.title.is_empty() { p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { d.title.clone() };
                self.prefs.push_recent(RecentItem { path: p.clone(), title, count: d.slides.len() });
                self.save_prefs();
                let size_changed = self.deck.as_ref().map(|o| o.size != d.size).unwrap_or(false);
                let d = Arc::new(d);
                *self.current.write().unwrap() = Some(d.clone());
                self.thumbs = vec![None; d.slides.len()];
                self.start_thumbs(&d);
                self.engage = remotectl::read_engage(&d.root);
                self.i18n.reset_for_deck();
                self.i18n.refresh(&d.root, &d.slides);
                if let Ok(mut g) = web::EDITOR.lock() { *g = None }
                if let Err(e) = self.ai.deck.inner.open_dir(&d.root) { eprintln!("AI: {e}") }
                self.ai.refresh();
                self.ed.loaded = None;
                self.ed.notes_file = None;
                if let Some(srv) = &self.remote.server { srv.set_deck(Some(remotectl::remote_deck(&d))) }
                self.deck = Some(d);
                self.deck_path = Some(p.clone());
                crate::diag::log("DECK", &format!("open ok path={} title={:?} slides={}", p.display(), self.deck.as_ref().map(|x| x.title.as_str()).unwrap_or(""), self.deck.as_ref().map(|x| x.slides.len()).unwrap_or(0)));
                self.idx = 0;
                self.multi_slides.clear();
                self.select_anchor = None;
                self.page = Page::Deck;
                if let Some(fonts) = deck::read_deck_fonts(&self.deck.as_ref().unwrap().root) {
                    if let Some(ws) = fonts.get("warnings").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
                        let first = ws[0].as_str().unwrap_or("");
                        let extra = if ws.len() > 1 { format!(" (+{} lưu ý khác)", ws.len() - 1) } else { String::new() };
                        self.toast(format!("Lưu ý font: {first}{extra} — mở Trợ lý AI để chuyển đổi đồng bộ."));
                    }
                }
                self.refresh_library();
                self.reset_views();
                let mut t = Vec::new();
                if size_changed {
                    // sân khấu dựng theo cỡ slide: tạo lại
                    for s in [Slot::Preview, Slot::Cur, Slot::Next] {
                        if self.views.remove(&s).is_some() { t.push(web::with(self.main, s, Msg::Ignore, |v| { let _ = v.set_visible(false); })); web::drop_slot(s); }
                    }
                }
                t.push(self.sync());
                Task::batch(t)
            }
            Err(e) => { self.error = Some(format!("Không mở được {}: {e}", p.display())); self.page = Page::Start; Task::none() }
        }
    }

    /// Ảnh thu nhỏ: lấy từ đệm, còn thiếu thì chụp nền bằng Chrome ẩn.
    fn start_thumbs(&mut self, d: &Arc<deck::Deck>) {
        if let Some(c) = self.thumb_cancel.take() { c.cancel() }
        self.thumb_gen += 1;
        let cache = self.dirs.cache.clone();
        let mut missing = vec![];
        for i in 0..d.slides.len() {
            match jobs::thumb_path(&cache, d, i).filter(|p| p.is_file()) {
                Some(p) => self.thumbs[i] = Some(image::Handle::from_path(p)),
                None => missing.push(i),
            }
        }
        if std::env::var_os("OPENDECK_NO_THUMBS").is_some() { return }
        self.thumb_cancel = Some(jobs::thumbnails(self.thumb_gen, d.clone(), cache, missing, self.jobs_tx.clone()));
    }

    fn job_event(&mut self, e: jobs::Event) {
        match e {
            jobs::Event::Thumb(g, i, b) if g == self.thumb_gen => { if let Some(t) = self.thumbs.get_mut(i) { *t = Some(image::Handle::from_bytes(b)) } }
            jobs::Event::ThumbError(g, e) if g == self.thumb_gen => {
                crate::diag::log("ERR", &format!("thumb: {e}"));
                eprintln!("Ảnh thu nhỏ: {e}");
                if !self.thumb_error_shown { self.thumb_error_shown = true; self.toast(format!("Không làm được ảnh thu nhỏ: {e}")) }
            }
            jobs::Event::ExportProgress(k, done, total) => {
                if let Some(x) = self.export.as_mut().filter(|x| x.state == XState::Running) {
                    x.text = format!("Đang xuất {}…  {done}/{total} slide", kind_name(k));
                    x.part = Some(if total > 0 { done as f32 / total as f32 } else { 0.0 });
                }
            }
            jobs::Event::ExportDone(k, r) => {
                self.export_cancel = None;
                let (text, state) = match r {
                    Ok(p) => (format!("Đã xuất xong: {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), XState::Done(p)),
                    Err(e) if e == "Đã dừng" => ("Đã dừng xuất.".into(), XState::Failed),
                    Err(e) => (format!("Không xuất được: {e}"), XState::Failed),
                };
                self.export = Some(ExportPanel { kind: k, text, part: None, state, shown_at: Instant::now() });
            }
            _ => {}
        }
    }

    /// Trình sửa cho bộ slide đang mở (tạo khi cần).
    fn ensure_editor(&mut self) -> bool {
        let Some(d) = self.deck.clone() else { return false };
        let Ok(mut g) = web::EDITOR.lock() else { return false };
        if g.as_ref().is_none_or(|e| e.deck().root != d.root) {
            *g = Some(edit::Editor::new((*d).clone(), self.dirs.data.join("components.json")));
        }
        true
    }

    pub(crate) fn edit_js(&self, js: String) -> Task<Msg> { web::with(self.main, Slot::Edit, Msg::Ignore, move |v| { let _ = v.evaluate_script(&js); }) }

    /// Nạp slide đang chọn vào khung sửa.
    fn edit_load(&mut self, select: &str) -> Task<Msg> {
        if !self.ed.ready { return Task::none() }
        let Some(f) = self.file(self.idx) else { return Task::none() };
        self.ed.loaded = Some((f.clone(), self.idx));
        self.fill_notes();
        let meta = self.deck.as_ref().and_then(|d| d.slides.get(self.idx).map(|sl| {
            let config = !d.root.join("deck.json").exists() && d.root.join("assets/config.js").exists();
            serde_json::json!({"title": sl.title, "transition": sl.transition, "transitionDuration": sl.transition_duration, "config": config}).to_string()
        })).unwrap_or_default();
        self.edit_js(web::call("edit_load", &[f.into(), (self.idx as u32).into(), select.into(), meta.into()]))
    }

    /// Đồng bộ bộ slide từ trình sửa (tiêu đề, ghi chú, thứ tự slide đổi).
    fn deck_from_editor(&mut self) {
        let d = web::EDITOR.lock().ok().and_then(|g| g.as_ref().map(|e| e.deck().clone()));
        let Some(d) = d else { return };
        let d = Arc::new(d);
        *self.current.write().unwrap() = Some(d.clone());
        let n = d.slides.len();
        self.thumbs.resize(n, None);
        self.thumbs.iter_mut().for_each(|t| *t = None);
        self.idx = self.idx.min(n.saturating_sub(1));
        self.start_thumbs(&d);
        self.deck = Some(d);
        // màn xem trước phải nạp lại slide
        if let Some(st) = self.views.get_mut(&Slot::Preview) { st.file = None; st.prefetch = None; }
    }

    fn fill_notes(&mut self) {
        let Some(s) = self.deck.as_ref().and_then(|d| d.slides.get(self.idx)).cloned() else { return };
        if self.ed.notes_file.as_deref() == Some(s.file.as_str()) { return }
        self.save_notes();
        self.ed.notes_file = Some(s.file.clone());
        self.ed.notes = text_editor::Content::with_text(&s.notes);
        self.ed.notes_state.clear();
    }

    fn save_notes(&mut self) {
        self.ed.notes_at = None;
        let Some(file) = self.ed.notes_file.clone() else { return };
        let Some(d) = self.deck.clone() else { return };
        let Some(i) = d.slides.iter().position(|s| s.file == file) else { return };
        let v = self.ed.notes.text().trim().to_string();
        if v == d.slides[i].notes.trim() { return }
        let r = web::EDITOR.lock().ok().and_then(|mut g| g.as_mut().map(|e| e.call("edit:slides", &[serde_json::json!("meta"), serde_json::json!({"i": i, "notes": v})])));
        match r {
            Some(r) if r["ok"].as_bool() == Some(true) => { self.ed.notes_state = "Đã lưu".into(); self.deck_from_editor(); self.ed.notes_file = Some(file); }
            Some(r) => { let e = r["error"].as_str().unwrap_or("Không lưu được ghi chú").to_string(); self.toast(e) }
            None => {}
        }
    }

    fn edit_msg(&mut self, v: &serde_json::Value) -> Task<Msg> {
        match v["kind"].as_str().unwrap_or("") {
            "edit-ready" => { self.ed.ready = true; self.edit_load("") }
            "rpc" => {
                let id = v["id"].as_u64().unwrap_or(0) as u32;
                let name = v["name"].as_str().unwrap_or("").to_string();
                let args: Vec<serde_json::Value> = v["args"].as_array().cloned().unwrap_or_default();
                let args = self.rpc_args(&name, args);
                let r = web::EDITOR.lock().ok().and_then(|mut g| g.as_mut().map(|e| e.call(&name, &args)))
                    .unwrap_or_else(|| serde_json::json!({"ok": false, "error": "Chưa mở trình sửa"}));
                if r["ok"].as_bool() == Some(true) && matches!(name.as_str(), "edit:slides" | "edit:setDeck" | "edit:undo" | "edit:redo") { self.deck_from_editor() }
                if name == "edit:slides" { if let Some(i) = r["select"].as_u64() { self.idx = i as usize } }
                self.edit_js(web::call("rpc_reply", &[id.into(), r.to_string().into()]))
            }
            "edit-loaded" => crate::collabctl::sync_pins_to_editor(self),
            "collab-pin-add" => {
                let x = v["x"].as_f64().unwrap_or(960.0) as f32;
                let y = v["y"].as_f64().unwrap_or(240.0) as f32;
                let body = v["body"].as_str().unwrap_or("").to_string();
                crate::collabctl::handle(self, crate::collabctl::CollabMsg::PinCommentAt { x, y, body })
            }
            "collab-pin-resolve" => {
                let comment_id = v["commentId"].as_str().unwrap_or("").to_string();
                let resolved = v["resolved"].as_bool().unwrap_or(true);
                crate::collabctl::handle(self, crate::collabctl::CollabMsg::ResolvePin { comment_id, resolved })
            }
            "edit-sel" => { self.ed.sel_label = v["label"].as_str().unwrap_or("").to_string(); Task::none() }
            "status" => { self.ed.sel_label = v["text"].as_str().unwrap_or("").to_string(); Task::none() }
            "component-saved" => {
                self.ed.comps = web::EDITOR.lock().ok().and_then(|g| g.as_ref().map(|e| e.components())).unwrap_or_default();
                self.toast("Đã lưu thành component (tab Thành phần)");
                Task::none()
            }
            "vault-sel" => {
                let id = v["id"].as_u64().or_else(|| v["id"].as_str().and_then(|s| s.parse().ok())).unwrap_or(0) as usize;
                let tag = v["tag"].as_str().unwrap_or("");
                crate::ui::vault::on_editor_selection(self, id, tag)
            }
            "tab" if v["tab"] == "ai" => self.update(Msg::EditRight(RightTab::Ai)),
            "edit-saved" => { self.ed.saved = Some((format!("✓ Đã lưu vào {}", v["file"].as_str().unwrap_or("")), Instant::now())); Task::none() }
            "edit-history" => { self.ed.undo = v["undo"].as_bool().unwrap_or(false); self.ed.redo = v["redo"].as_bool().unwrap_or(false); Task::none() }
            "toast" => { self.toast(v["text"].as_str().unwrap_or("").to_string()); Task::none() }
            "edit-changed" => { self.deck_from_editor(); Task::none() }
            "pick-image" => {
                let mode = v["for"].as_str().unwrap_or("add").to_string();
                Task::perform(async { rfd::AsyncFileDialog::new().set_title("Chọn ảnh").add_filter("Ảnh", &["png", "jpg", "jpeg", "webp", "gif", "svg"]).pick_file().await.map(|h| h.path().to_path_buf()) }, move |p| Msg::ImagePicked(mode.clone(), p))
            }
            "key" => {
                let k = v["key"].as_str().unwrap_or("").to_string();
                let mods = v["mods"].as_bool().unwrap_or(false);
                if let Some(t) = self.app_shortcut(&k, mods, self.shift) { return t }
                // không chọn gì: mũi tên / PageUp / PageDown đổi slide
                if !mods {
                    let last = self.deck.as_ref().map(|d| d.slides.len().saturating_sub(1)).unwrap_or(0);
                    match k.as_str() {
                        "ArrowDown" | "ArrowRight" | "PageDown" => return self.update(Msg::Select((self.idx + 1).min(last))),
                        "ArrowUp" | "ArrowLeft" | "PageUp" => return self.update(Msg::Select(self.idx.saturating_sub(1))),
                        _ => {}
                    }
                }
                self.key(&k, mods)
            }
            _ => Task::none(),
        }
    }

    /// edit:upload: trang gửi nội dung file dạng base64 → đổi sang mảng byte cho crate edit.
    fn rpc_args(&self, name: &str, mut args: Vec<serde_json::Value>) -> Vec<serde_json::Value> {
        use base64::Engine;
        if name == "edit:upload" {
            if let Some(b64) = args.get(2).and_then(|v| v.as_str()).map(str::to_string) {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                    args[2] = serde_json::Value::Array(bytes.into_iter().map(serde_json::Value::from).collect());
                }
            }
        }
        args
    }

    fn ai_call(&self, name: &'static str, args: Vec<serde_json::Value>) -> Task<Msg> {
        let svc = self.ai.svc.clone();
        Task::perform(async move { svc.api(name, args).await.map_err(|e| e.to_string()) }, Msg::AiDone)
    }

    /// Gửi yêu cầu cho trợ lý (ask() của ai.js). `fresh` = tạo bộ slide mới (trang chủ).
    /// Tích hợp Hybrid Smart Routing & xác nhận khi vượt ngưỡng `aiConfirmThreshold`.
    fn ai_send(&mut self, text: String, fresh: bool) -> Task<Msg> {
        if text.trim().is_empty() && self.ai.files.is_empty() { return Task::none() }
        if self.ai.uploading > 0 { self.toast("Đang tải file lên, chờ một chút"); return Task::none() }
        // AiConnect.need(): chưa có tài khoản nào dùng được (và không còn cái nào đang kiểm tra) thì mở hộp kết nối
        let any = self.ai.accounts.iter().any(|a| self.ai.conn.usable(a));
        let pending = self.ai.accounts.iter().any(|a| a["status"]["pending"].as_bool().unwrap_or(false));
        if !any && !pending && !self.ai.accounts.is_empty() { return self.update(Msg::Ac(Ac::Open)) }
        let (route, est) = crate::ui::ai::preview_route(self, &text, fresh);
        let (acc_id, model_override, route_badge, route_reason) = match route {
            Some(r) => {
                let badge = r.badge(est.total);
                (r.account_id, r.model_override, badge, r.reason)
            }
            None => (self.ai.account.clone(), None, format!("~{} token", ai::router::format_count(est.total)), "Tài khoản mặc định".into()),
        };
        if est.exceeds_threshold {
            self.ai.pending_send = Some(crate::aictl::PendingSend {
                text,
                fresh,
                account_id: acc_id,
                model_override,
                route_badge,
                route_reason,
                estimate: est,
            });
            return self.sync();
        }
        self.ai_send_now(text, fresh, acc_id, model_override)
    }

    fn ai_send_now(&mut self, text: String, fresh: bool, account_id: String, model_override: Option<String>) -> Task<Msg> {
        let mut args = serde_json::json!({"text": text.trim(), "accountId": account_id, "files": self.ai.files});
        if let Some(m) = model_override.filter(|s| !s.is_empty()) {
            args["model"] = serde_json::json!(m);
        }
        if !fresh && self.page == Page::Edit && self.ai.auto {
            args["slide"] = serde_json::json!(self.idx);
            if !self.multi_slides.is_empty() {
                let pages: Vec<usize> = self.multi_slides.iter().copied().collect();
                args["pages"] = serde_json::json!(pages);
            } else {
                args["pages"] = serde_json::json!([self.idx]);
            }
        }
        if !self.ai.picked_skills.is_empty() {
            args["skills"] = serde_json::json!(self.ai.picked_skills);
        }
        self.ai.files.clear();
        self.ai.picked_skills.clear();
        self.ai.input = text_editor::Content::new();
        self.ai_call(if fresh { "newDeck" } else { "send" }, vec![args])
    }

    fn ai_event(&mut self, e: ai::AiEvent) -> Task<Msg> {
        match e {
            ai::AiEvent::Ui(u) => {
                let mut follow = Vec::new();
                match &u {
                    ai::UiEvent::Running { on: true } => {
                        crate::ui::vault::reset_ai_turn(self);
                        self.collab.pending_ai_files.clear();
                    }
                    ai::UiEvent::Running { on: false } => {
                        crate::ui::vault::refresh_ai_suggestions(self);
                    }
                    _ => {}
                }
                if let Some(t) = self.ai.on_ui(&u) { self.toast(t) }
                match &u {
                    ai::UiEvent::Running { on: false } => follow.push(crate::collabctl::on_ai_turn_finished(self)),
                    ai::UiEvent::Brief { .. } => follow.push(crate::collabctl::on_local_brief_changed(self)),
                    _ => {}
                }
                Task::batch(follow)
            }
            ai::AiEvent::Changed(files) => {
                // Nếu đang chạy lượt AI (gồm cả tạo bộ mới bằng create_deck), ghi nhận file để gợi ý HTML/SVG đẹp (0 token)
                if self.ai.running {
                    crate::ui::vault::scan_ai_changed(self, &files);
                    crate::collabctl::record_ai_files(self, &files);
                }
                // trợ lý đã sửa file: đọc lại bộ slide, ảnh nhỏ, khung sửa
                let Some(d) = self.deck.clone() else { return Task::none() };
                if let Ok(mut g) = web::EDITOR.lock() { if let Some(e) = g.as_mut() { let _ = e.reload(); } }
                if web::EDITOR.lock().map(|g| g.is_some()).unwrap_or(false) { self.deck_from_editor() }
                else if let Ok(nd) = deck::load(&d.root) {
                    let nd = Arc::new(nd);
                    *self.current.write().unwrap() = Some(nd.clone());
                    self.thumbs = vec![None; nd.slides.len()];
                    self.start_thumbs(&nd);
                    self.idx = self.idx.min(nd.slides.len().saturating_sub(1));
                    let n_slides = nd.slides.len();
                    self.multi_slides.retain(|&k| k < n_slides);
                    self.deck = Some(nd);
                    if let Some(st) = self.views.get_mut(&Slot::Preview) { st.file = None; st.prefetch = None; }
                }
                self.ed.notes_file = None;
                let t = if self.page == Page::Edit { self.edit_load("") } else { Task::none() };
                Task::batch([t, self.sync()])
            }
        }
    }

    fn remote_start(&mut self) -> Task<Msg> {
        use futures::StreamExt;
        if self.remote.running() || self.remote.starting { return Task::none() }
        self.remote.starting = true;
        self.remote.error.clear();
        let mut cfg = remote::RemoteConfig { audience: self.remote.audience.clone(), ..Default::default() };
        if self.selftest.is_some() {
            // tự kiểm tra: chỉ mở trên máy này, không ra mạng LAN
            let lo = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
            cfg.bind = std::net::SocketAddr::new(lo, 0);
            cfg.lan_ip = Some(lo);
        }
        let s = futures::stream::once(async move { remote::RemoteServer::start(cfg).await }).flat_map(|r| match r {
            Ok((srv, rx)) => {
                let first = futures::stream::once(futures::future::ready(Msg::RemoteStarted(Ok(Srv(Arc::new(srv))))));
                let ev = futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (Msg::RemoteEv(e), rx)) });
                first.chain(ev).boxed()
            }
            Err(e) => futures::stream::once(futures::future::ready(Msg::RemoteStarted(Err(format!("Không bật được máy chủ: {e}"))))).boxed(),
        });
        Task::run(s, |m| m)
    }

    /// Lớp phủ trên màn chiếu: QR khán giả, câu hỏi đang chiếu, kết quả bình chọn.
    fn overlay_json(&self) -> String {
        let r = &self.remote;
        let (x, y) = self.prefs.qr_pos();
        let qr = if r.running() {
            serde_json::json!({"mode": r.qr_mode, "svg": r.info.audience_qr_svg, "url": r.info.audience_url, "code": r.info.audience_code, "x": x, "y": y, "count": r.info.audience_count})
        } else { serde_json::json!({"mode": "hidden"}) };
        let spot = r.spotlight().map(|q| serde_json::json!({"author": q.author, "text": q.text}));
        let poll = r.poll().filter(|p| p.show_on_audience).map(|p| serde_json::json!({"question": p.question, "open": p.open,
            "options": p.options.iter().map(|o| serde_json::json!({"text": o.text, "votes": o.votes})).collect::<Vec<_>>()}));
        serde_json::json!({"qr": qr, "spotlight": spot, "poll": poll, "lang": "vi"}).to_string()
    }

    /// Trạng thái gọn của AI Co-pilot để đồng bộ 2 chiều sang điện thoại diễn giả (không gửi khán giả).
    fn copilot_snapshot(&self) -> Option<serde_json::Value> {
        let c = &self.copilot;
        if !c.running && c.status.is_none() && c.error.is_none() && c.result.is_none() {
            return None;
        }
        Some(serde_json::json!({
            "running": c.running,
            "status": c.status,
            "error": c.error,
            "result": c.result,
        }))
    }

    /// Trạng thái gửi cho điện thoại (snapshot() của main.js).
    pub fn snapshot(&self) -> remote::Snapshot {
        let mut s = remote::Snapshot { total: self.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0), audience_qr: self.remote.qr_mode.clone(),
            qa_open: self.remote.qa_open, reactions_on: self.remote.reactions_on, index: self.idx,
            i18n_open: self.i18n.audience_open, i18n_langs: self.i18n.allowed_lang_options(), i18n_all_langs: self.i18n.all_lang_options(),
            copilot: self.copilot_snapshot(), ..Default::default() };
        if let Some(sh) = &self.showing {
            let v = &sh.show;
            s.index = v.index;
            s.showing = true;
            s.single = monitors::list().len() < 2;
            s.screen = v.screen.map(|x| match x { Screen::Black => "black", Screen::White => "white", Screen::End => "end" }.to_string());
            let el = v.timer.elapsed_at(Instant::now()).as_millis() as i64;
            s.timer = if v.timer.running() { remote::Timer { running: true, started_at: remotectl::now_ms() - el, acc: 0, target_ms: v.target_s as i64 * 1000 } }
                else { remote::Timer { running: false, started_at: 0, acc: el, target_ms: v.target_s as i64 * 1000 } };
            s.step = v.step;
            s.step_total = v.step_total;
            s.draw = remote::Draw { mode: v.draw.map(|d| match d { present::Draw::Laser => "laser", present::Draw::Pen => "pen" }.to_string()), color: v.draw_color.clone() };
            s.max_reached = v.max_reached;
            s.digits = v.typed.map(|n| n.to_string()).unwrap_or_default();
        }
        if let Ok(a) = self.remote.audience.lock() { a.fill(&mut s) }
        s
    }

    /// Lệnh từ điện thoại diễn giả.
    fn remote_cmd(&mut self, name: &str, arg: &serde_json::Value) -> Task<Msg> {
        let c = match name {
            "next" => Some(Cmd::Next), "prev" => Some(Cmd::Prev), "first" => Some(Cmd::First), "last" => Some(Cmd::Last),
            "goto" => arg.as_u64().map(|n| Cmd::Goto(n as usize)),
            "black" => Some(Cmd::Black), "white" => Some(Cmd::White), "replay" => Some(Cmd::Replay), "clearInk" => Some(Cmd::ClearInk),
            "timerToggle" => Some(Cmd::TimerToggle), "timerReset" => Some(Cmd::TimerReset), "end" => Some(Cmd::End),
            _ => None,
        };
        if let Some(c) = c {
            if self.showing.is_some() { return self.show_cmd(c) }
            // chưa trình chiếu: điều hướng ở màn bộ slide
            let last = self.deck.as_ref().map(|d| d.slides.len().saturating_sub(1)).unwrap_or(0);
            let i = match c { Cmd::Next => self.idx + 1, Cmd::Prev => self.idx.saturating_sub(1), Cmd::First => 0, Cmd::Last => last, Cmd::Goto(n) => n, _ => return Task::none() };
            return self.update(Msg::Select(i.min(last)));
        }
        match name {
            "audienceQrMode" => { if let Some(m) = arg.as_str().filter(|m| ["hidden", "pill", "card"].contains(m)) { self.remote.qr_mode = m.into() } }
            "audienceQrCycle" => self.remote.cycle_qr(),
            "qaToggle" => self.remote.qa_open = !self.remote.qa_open,
            "reactionsToggle" => self.remote.reactions_on = !self.remote.reactions_on,
            "i18nToggle" => self.i18n.audience_open = !self.i18n.audience_open,
            "i18nAllow" => { if let Some(code) = arg.as_str() { self.i18n.toggle_audience_lang(code); } }
            "copilotRun" => return self.update(Msg::CopilotRun),
            "copilotCancel" => return self.update(Msg::CopilotCancel),
            "copilotClear" => return self.update(Msg::CopilotClear),
            n => { self.remote.apply(n, arg); }
        }
        self.sync()
    }

    /// Gửi trạng thái cho điện thoại khi có thay đổi.
    fn remote_tick(&mut self) {
        while let Ok(st) = self.remote.tunnel_rx.try_recv() { self.tunnel_changed(st) }
        while let Ok(st) = self.remote.relay_rx.try_recv() {
            if let (Some(room), remote::relay::HostStatus::Online) = (self.remote.room.as_mut(), &st) { room.host_online = true }
            self.remote.relay_status = Some(st);
        }
        let Some(srv) = self.remote.server.clone() else { return };
        let snap = self.snapshot();
        if self.remote.last_sent.as_ref().is_some_and(|l| remotectl::same(l, &snap)) { return }
        srv.broadcast(&snap);
        self.remote.last_sent = Some(snap);
    }

    /// Vào lại phòng đã lưu (kiểm tra phòng còn trên máy chủ, lấy QR mới).
    fn relay_rejoin(&mut self, link: remote::relay::RelayRoom) -> Task<Msg> {
        self.remote.relay_busy = true;
        Task::perform(async move {
            let r = remote::relay::get_room(&link.server, &link.id, &link.key).await?;
            let svg = remote::relay::fetch_qr(&r.qr_url).await.unwrap_or_default();
            Ok((r, svg, link))
        }, Msg::RelayJoined)
    }

    fn tunnel_changed(&mut self, st: remote::TunnelStatus) {
        if let Some(srv) = &self.remote.server {
            let base = (st.running && !st.url.is_empty()).then(|| st.url.clone());
            if base != self.remote.info.public_base { self.remote.info = srv.set_public_base(base.as_deref()) }
        }
        if self.remote.custom_url.is_empty() { self.remote.custom_url = st.custom_url.clone() }
        self.remote.tunnel_status = st;
    }

    fn start(&mut self, from: usize) -> Task<Msg> {
        if self.showing.is_some() || self.deck.is_none() { return Task::none() }
        self.menu = None;
        let total = self.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0);
        let ms = monitors::list();
        let target = monitors::pick(&ms, self.prefs.audience_display().as_deref(), self.prefs.swapped());
        let position = match target {
            Some(m) => {
                let k = monitors::primary_scale();
                window::Position::Specific(iced::Point::new((m.x as f32 + 40.0) / k, (m.y as f32 + 40.0) / k))
            }
            // tự kiểm tra trên màn ảo không có trình quản lý cửa sổ: đặt cạnh cửa sổ chính để chụp được cả hai
            None if self.selftest.is_some() => window::Position::Specific(iced::Point::new(self.size.width + 20.0, 0.0)),
            None => window::Position::Centered,
        };
        let single = target.is_none();
        let size = Size::new(1280.0, 720.0);
        crate::diag::log("SHOW", &format!("start from={from} total={total} single={single} size=({:.0},{:.0}) monitors={}", size.width, size.height, ms.len()));
        let (id, open) = window::open(window::Settings {
            size,
            position,
            // Mở không viền & chuyển Fullscreen ngay khi AudienceOpened (1 màn hình: nhấn Tab để ẩn/hiện màn diễn giả)
            decorations: false,
            exit_on_close_request: false,
            ..Default::default()
        });
        self.showing = Some(Showing { show: Show::new(total, from, Instant::now()), audience: id, audience_size: size, audience_ready: false, typed_at: None, audience_hidden: false });
        self.ppop = None;
        Task::batch([open.then(|id| measure(id, Msg::AudienceOpened(id))), self.sync()])
    }

    fn end_show(&mut self) -> Task<Msg> {
        let Some(s) = self.showing.take() else { return Task::none() };
        self.idx = s.show.index;
        self.ppop = None;
        if let Some(c) = self.copilot.cancel.take() {
            c.cancel();
        }
        self.copilot.running = false;
        self.copilot.status = None;
        web::drop_slot(Slot::Audience);
        self.views.remove(&Slot::Audience);
        // đóng ở vòng sau, khi GTK đã gỡ xong webview con; rồi vào ngay trình sửa tại slide đang chiếu (endShow)
        Task::batch([Task::done(Msg::CloseAudience(s.audience)), self.sync(), Task::done(Msg::EditOpen)])
    }

    fn show_cmd(&mut self, c: Cmd) -> Task<Msg> {
        let single = monitors::list().len() < 2;
        let Some(s) = self.showing.as_mut() else { return Task::none() };
        let was_swapped = s.show.swapped;
        s.show.run(c, Instant::now());
        s.typed_at = s.show.typed.map(|_| Instant::now());
        if s.show.ended { return self.end_show() }
        let mut t = vec![];
        if s.show.swapped != was_swapped {
            let id = s.audience;
            if single {
                // một màn hình: Tab ẩn/hiện cửa sổ khán giả toàn màn hình để xem màn người trình bày
                s.audience_hidden = !s.audience_hidden;
                if s.audience_hidden {
                    t.push(window::minimize(id, true));
                    t.push(window::gain_focus(self.main));
                } else {
                    t.push(window::minimize(id, false));
                    t.push(window::set_mode(id, window::Mode::Fullscreen));
                    t.push(window::gain_focus(id));
                }
            } else {
                self.prefs.set_swapped(!self.prefs.swapped());
                self.save_prefs();
                if let Some(m) = monitors::pick(&monitors::list(), self.prefs.audience_display().as_deref(), self.prefs.swapped()) {
                    let k = if cfg!(target_os = "windows") { self.scales.get(&id).copied().unwrap_or_else(monitors::primary_scale) } else { 1.0 };
                    t.push(window::set_mode(id, window::Mode::Windowed));
                    t.push(window::move_to(id, iced::Point::new((m.x as f32 + 40.0) / k, (m.y as f32 + 40.0) / k)));
                    t.push(window::set_mode(id, window::Mode::Fullscreen));
                }
            }
        }
        t.push(self.sync());
        t.push(self.scroll_show());
        Task::batch(t)
    }

    /// Giữ slide đang chiếu trong tầm nhìn: dải ảnh dưới đáy (ở giữa) và lưới "Tất cả slide".
    fn scroll_show(&self) -> Task<Msg> {
        use iced::widget::operation::{scroll_to, AbsoluteOffset};
        let Some(s) = &self.showing else { return Task::none() };
        let i = s.show.index as f32;
        let h = layout::STRIP_THUMB_H - 4.0;
        let w = h * self.ratio();
        let x = (18.0 + i * (w + 4.0 + 12.0) + w / 2.0 - self.size.width / 2.0).max(0.0);
        let mut t = vec![scroll_to(crate::ui::presenter::STRIP_ID, AbsoluteOffset { x: Some(x), y: None })];
        if s.show.grid {
            let (gw, rowh) = crate::ui::presenter::grid_cell(self);
            let _ = gw;
            let row = (s.show.index / 5) as f32;
            let y = (row * rowh - 80.0).max(0.0);
            t.push(scroll_to(crate::ui::presenter::GRID_ID, AbsoluteOffset { x: None, y: Some(y) }));
        }
        Task::batch(t)
    }

    /// Phím từ cửa sổ Iced hoặc từ sân khấu trong webview.
    /// Ctrl+O mở gói, Ctrl+R tải lại, Ctrl+E sửa, Ctrl+(Shift+)Enter / F5 trình chiếu, Ctrl+Shift+S đổi màn.
    fn app_shortcut(&mut self, name: &str, ctrl: bool, shift: bool) -> Option<Task<Msg>> {
        if self.guide.is_some() || self.ai.conn.open { return None }
        let showing = self.showing.is_some();
        let lower = name.to_lowercase();
        match (ctrl, shift, lower.as_str()) {
            (true, false, "o") if !showing => Some(self.update(Msg::PickFolder)),
            (true, false, "r") if !showing && self.deck.is_some() => {
                let p = self.deck_path.clone().or_else(|| self.prefs.recent().first().map(|r| PathBuf::from(&r.path)))?;
                Some(self.open(p))
            }
            (true, false, "e") if !showing && self.deck.is_some() && self.page != Page::Edit => Some(self.update(Msg::EditOpen)),
            (true, true, "enter") if self.deck.is_some() && !showing => Some(self.start(0)),
            (true, false, "enter") if self.deck.is_some() && !showing && self.page != Page::Edit => Some(self.start(self.idx)),
            (false, _, "f5") if self.deck.is_some() && !showing => Some(self.start(0)),
            (true, true, "s") if showing => Some(self.show_cmd(present::Cmd::Swap)),
            (true, false, "z") if self.page == Page::Edit && !showing => Some(self.update(Msg::EditCmd("undo", serde_json::Value::Null))),
            (true, true, "z") if self.page == Page::Edit && !showing => Some(self.update(Msg::EditCmd("redo", serde_json::Value::Null))),
            _ => None,
        }
    }

    fn key(&mut self, name: &str, mods: bool) -> Task<Msg> {
        if self.guide.is_some() {
            return match name { "ArrowRight" => self.update(Msg::Guide(Guide::Go(1))), "ArrowLeft" => self.update(Msg::Guide(Guide::Go(-1))), "Escape" => self.update(Msg::Guide(Guide::Close)), _ => Task::none() };
        }
        if name == "Escape" && self.ai.pending_send.is_some() { return self.update(Msg::AiCancelSend) }
        if name == "Escape" && self.settings_open { self.settings_open = false; return self.sync() }
        if name == "Escape" && self.collab.open { return self.update(Msg::Collab(crate::collabctl::CollabMsg::Close)) }
        if name == "Escape" && self.i18n.open { return self.update(Msg::I18n(crate::i18nctl::I18nMsg::Close)) }
        if name == "Escape" && self.vault.open { return self.update(Msg::Vault(crate::ui::vault::VaultMsg::Close)) }
        if name == "Escape" && self.skills.open { return self.update(Msg::Skill(crate::ui::skills::SkillMsg::Close)) }
        if name == "Escape" && self.spell.open { return self.update(Msg::Spell(crate::ui::diff_review::SpellMsg::Close)) }
        if name == "Escape" && self.ai.conn.open { return self.update(Msg::Ac(Ac::Close)) }
        if name == "Escape" && self.menu.is_some() { self.menu = None; return self.sync() }
        if self.showing.is_some() {
            if name == "Escape" && self.ppop.is_some() { self.ppop = None; return self.sync() }
            if !mods && (name == "q" || name == "Q") { self.remote.cycle_qr(); return self.sync() }
            return match present::key_cmd(name, mods) { Some(c) => self.show_cmd(c), None => Task::none() };
        }
        if mods || self.page != Page::Deck { return Task::none() }
        let Some(d) = &self.deck else { return Task::none() };
        let last = d.slides.len().saturating_sub(1);
        match name {
            "ArrowDown" | "ArrowRight" | "PageDown" => self.update(Msg::Select((self.idx + 1).min(last))),
            "ArrowUp" | "ArrowLeft" | "PageUp" => self.update(Msg::Select(self.idx.saturating_sub(1))),
            "Home" => self.update(Msg::Select(0)),
            "End" => self.update(Msg::Select(last)),
            "Enter" => self.start(self.idx),
            "F5" => self.start(0),
            _ => Task::none(),
        }
    }

    fn stage_msg(&mut self, slot: Slot, s: &str) -> Task<Msg> {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else { return Task::none() };
        if slot == Slot::Edit { return self.edit_msg(&v) }
        match v["kind"].as_str() {
            Some("jserr") => {
                crate::diag::log("JSERR", &format!("slot={slot:?} msg={} src={} line={}", v["msg"].as_str().unwrap_or(""), v["src"].as_str().unwrap_or(""), v["line"].as_u64().unwrap_or(0)));
                Task::none()
            }
            Some("stage-ready") => {
                crate::diag::log("WEB", &format!("stage-ready slot={slot:?}"));
                let st = self.views.entry(slot).or_default();
                *st = ViewSt { ready: true, rect: st.rect, visible: st.visible, ..Default::default() };
                self.sync()
            }
            Some("shown") => {
                crate::diag::log("WEB", &format!("shown slot={slot:?} file={} ms={}", v["file"].as_str().unwrap_or(""), v["ms"].as_f64().unwrap_or(0.0)));
                Task::none()
            }
            Some("key") => self.key(v["key"].as_str().unwrap_or(""), v["mods"].as_bool().unwrap_or(false)),
            Some("steps") if slot == Slot::Audience => self.show_cmd(Cmd::StepTotal(v["n"].as_u64().unwrap_or(0) as u32)),
            Some("nav") if slot == Slot::Audience || slot == Slot::Cur => self.show_cmd(if v["delta"].as_f64().unwrap_or(1.0) < 0.0 { Cmd::Prev } else { Cmd::Next }),
            Some("click") => {
                if self.showing.as_ref().is_some_and(|s| s.show.interact) {
                    return Task::none();
                }
                match slot {
                    Slot::Audience => self.show_cmd(if v["button"].as_u64() == Some(2) { Cmd::Prev } else { Cmd::Next }),
                    Slot::Cur if self.showing.as_ref().is_some_and(|s| s.show.draw.is_none()) && v["button"].as_u64() == Some(0) => self.show_cmd(Cmd::Next),
                    _ => Task::none(),
                }
            }
            Some("media") => {
                let idx = v["idx"].as_u64().unwrap_or(0);
                let act = v["act"].as_str().unwrap_or("");
                let t = v["t"].as_f64().unwrap_or(0.0);
                if let Some(s) = &self.showing {
                    if !act.is_empty() {
                        let js = web::call("sync_media", &[idx.into(), act.into(), t.into()]);
                        if slot == Slot::Cur {
                            return web::with(s.audience, Slot::Audience, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); });
                        } else if slot == Slot::Audience {
                            return web::with(self.main, Slot::Cur, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); });
                        }
                    }
                }
                Task::none()
            }
            Some("dblclick") if slot == Slot::Preview => self.start(self.idx),
            Some("draw") if slot == Slot::Cur => {
                // nét vẽ của diễn giả → màn chiếu + điện thoại (không gửi lại cho chính màn người trình bày)
                let ev = v["ev"].clone();
                if let Some(srv) = &self.remote.server { srv.broadcast_draw(ev.clone()) }
                match &self.showing {
                    Some(s) => { let js = web::call("draw", &[ev.to_string().into()]); web::with(s.audience, Slot::Audience, Msg::Ignore, move |w| { let _ = w.evaluate_script(&js); }) }
                    None => Task::none(),
                }
            }
            Some("qrpos") => { self.prefs.set_qr_pos(v["x"].as_f64().unwrap_or(0.92), v["y"].as_f64().unwrap_or(0.88)); self.save_prefs(); self.sync() }
            Some("qrmode") => { if let Some(m) = v["mode"].as_str().filter(|m| ["hidden", "pill", "card"].contains(m)) { self.remote.qr_mode = m.into() } self.sync() }
            _ => Task::none(),
        }
    }

    pub fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::MainOpened => {
                crate::diag::log("WIN", &format!("MainOpened id={:?} size=({:.0},{:.0}) scale={:?}", self.main, self.size.width, self.size.height, self.scales.get(&self.main)));
                self.main_ready = true;
                self.sync()
            }
            Msg::Scale(id, k, size) => {
                crate::diag::log("WIN", &format!("Scale id={id:?} k={k} size=({:.0},{:.0})", size.width, size.height));
                self.scales.insert(id, k);
                if id == self.main { self.size = size } else if let Some(s) = self.showing.as_mut().filter(|s| s.audience == id) { s.audience_size = size }
                self.sync()
            }
            Msg::Resized(id, size) if id == self.main => {
                crate::diag::log("WIN", &format!("Resized main size=({:.0},{:.0})", size.width, size.height));
                if size.width < 1.0 || size.height < 1.0 { return Task::none() }
                self.size = size;
                self.sync()
            }
            Msg::Resized(id, size) => {
                crate::diag::log("WIN", &format!("Resized other id={id:?} size=({:.0},{:.0})", size.width, size.height));
                if size.width < 1.0 || size.height < 1.0 { return Task::none() }
                if let Some(s) = self.showing.as_mut().filter(|s| s.audience == id) { s.audience_size = size; }
                self.sync()
            }
            Msg::AudienceOpened(id) => {
                let Some(s) = self.showing.as_mut().filter(|s| s.audience == id) else { return Task::none() };
                s.audience_ready = true;
                let single = monitors::list().len() < 2;
                crate::diag::log("WIN", &format!("AudienceOpened id={id:?} single={single} size=({:.0},{:.0})", s.audience_size.width, s.audience_size.height));
                // màn ảo khi tự kiểm tra không có trình quản lý cửa sổ: toàn màn hình sẽ kéo cửa sổ về góc
                if self.selftest.is_some() {
                    Task::batch([window::gain_focus(id), self.sync()])
                } else {
                    Task::batch([window::set_mode(id, window::Mode::Fullscreen), window::gain_focus(id), self.sync()])
                }
            }
            Msg::Win(w) => match w {
                WinAct::Drag => window::drag(self.main),
                WinAct::Max => window::toggle_maximize(self.main),
                WinAct::Min => window::minimize(self.main, true),
                WinAct::Resize(d) => window::drag_resize(self.main, d),
                // đang trình chiếu: nút đóng kết thúc buổi chiếu; còn lại: thoát app
                WinAct::Close => if self.showing.is_some() { self.end_show() } else { self.update(Msg::CloseRequested(self.main)) },
            },
            Msg::CloseRequested(id) if id == self.main => { self.collab.close_ws(); web::drop_all(); iced::exit() }
            Msg::CloseRequested(id) => if self.showing.as_ref().is_some_and(|s| s.audience == id) { self.end_show() } else { window::close(id) },
            Msg::CloseAudience(id) => window::close(id),
            Msg::Ignore => Task::none(),
            Msg::Tick => self.tick(),
            Msg::Key(k, mods) => match key_name(&k) {
                Some(n) => {
                    // phím tắt của menu ứng dụng (buildMenu trong main.js)
                    let ctrl = mods.control() || mods.logo();
                    if let Some(t) = self.app_shortcut(&n, ctrl, mods.shift()) { return t }
                    self.key(&n, mods.control() || mods.alt() || mods.logo())
                }
                None => Task::none(),
            },
            Msg::Dropped(p) | Msg::Open(p) => self.open(p),
            Msg::Page(p) => {
                if p == Page::Deck && self.deck.is_none() { return Task::none() }
                if self.page == Page::Edit { self.save_notes() }
                crate::diag::log("PAGE", &format!("{:?} -> {p:?}", self.page));
                self.page = p; self.menu = None; self.confirm_remove = None;
                if p == Page::Vault {
                    self.vault.open = false;
                    self.vault.refresh(&self.dirs.data);
                    self.vault.installed_kits = ai::brandkit::list_installed_kits(&self.dirs.data);
                    self.skills.list = self.ai.svc.library().list();
                } else if p != Page::Deck {
                    self.refresh_library()
                }
                self.sync()
            }
            Msg::Menu(m) => { self.menu = if self.menu == m { None } else { m }; self.sync() }
            Msg::SetTheme(t) => {
                crate::ui::style::set_theme(t);
                self.prefs.set_ui_theme(t.id());
                self.save_prefs();
                self.menu = None;
                self.sync()
            }
            Msg::SettingsOpen(on) => {
                crate::diag::log("UI", &format!("settings_open={on}"));
                self.menu = None;
                self.settings_open = on;
                self.sync()
            }
            Msg::OpenLog => {
                if let Some(p) = crate::diag::log_path() {
                    if let Err(e) = open::that_detached(&p) {
                        self.toast(format!("Không mở được log: {e}"));
                    } else {
                        self.toast(format!("Đã mở log: {}", p.display()));
                    }
                }
                Task::none()
            }
            Msg::SetRailSide(right) => {
                self.rail_right = right;
                self.prefs.set_rail_right(right);
                self.save_prefs();
                self.sync()
            }
            Msg::SetRailWidth(w) => {
                self.rail_w = w.clamp(layout::RAIL_MIN, layout::RAIL_MAX);
                self.prefs.set_rail_width(self.rail_w);
                self.save_prefs();
                self.sync()
            }
            Msg::PickTemplateKit(id) => {
                self.template_kit = id;
                Task::none()
            }
            Msg::NewFromTemplate(tpl_id) => {
                let palette = self.template_kit.as_deref().and_then(|kid| {
                    self.vault
                        .installed_kits
                        .iter()
                        .find(|k| k.manifest.id == kid)
                        .map(|k| {
                            let fallback = deck::templates::TEMPLATES.iter().find(|t| t.id == tpl_id).map(|t| t.accent_hex).unwrap_or("#d35230");
                            deck::templates::palette_from_brand(&k.manifest.colors, &k.manifest.fonts, fallback)
                        })
                });
                match deck::templates::create_deck_from_template(&self.dirs.decks, &tpl_id, None, palette) {
                    Ok(dir) => {
                        self.refresh_library();
                        Task::batch([self.open(dir), Task::done(Msg::EditOpen)])
                    }
                    Err(e) => {
                        self.error = Some(e);
                        Task::none()
                    }
                }
            }
            Msg::PlaceComp(id, name) => {
                let js = web::call(
                    "edit_cmd",
                    &[
                        "beginPlace".into(),
                        serde_json::json!({"kind": "comp", "id": id, "label": name}).to_string().into(),
                    ],
                );
                self.edit_js(js)
            }
            Msg::ToggleSide => { self.side = !self.side; self.prefs.set_bool("noSide", !self.side); self.save_prefs(); self.sync() }
            Msg::PickFolder => { self.menu = None; Task::batch([self.sync(), Task::perform(async { rfd::AsyncFileDialog::new().set_title("Mở thư mục bộ slide").pick_folder().await.map(|h| h.path().to_path_buf()) }, Msg::Picked)]) }
            Msg::PickFile => { self.menu = None; Task::batch([self.sync(), Task::perform(async {
                rfd::AsyncFileDialog::new()
                    .set_title("Mở gói slide hoặc PowerPoint")
                    .add_filter("Tất cả hỗ trợ (.zip, .hpdeck, .pptx, .ppt, .odp)", &["zip", "hpdeck", "pptx", "ppt", "odp"])
                    .add_filter("Gói slide OpenDeck (.zip, .hpdeck)", &["zip", "hpdeck"])
                    .add_filter("PowerPoint / Google Slides (.pptx, .ppt, .odp)", &["pptx", "ppt", "odp"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            }, Msg::Picked)]) }
            Msg::PickPowerPoint => { self.menu = None; Task::batch([self.sync(), Task::perform(async {
                rfd::AsyncFileDialog::new()
                    .set_title("Nhập PowerPoint / Google Slides (.pptx, .ppt, .odp)")
                    .add_filter("PowerPoint / Google Slides (.pptx, .ppt, .odp)", &["pptx", "ppt", "odp"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_path_buf())
            }, Msg::Picked)]) }
            Msg::Picked(Some(p)) => self.open(p),
            Msg::Picked(None) => Task::none(),
            Msg::AskRemove(p) => { self.confirm_remove = p; Task::none() }
            Msg::Remove(p) => {
                self.confirm_remove = None;
                let own = self.library.iter().find(|d| d.path == p).map(|d| d.own).unwrap_or(false);
                if own {
                    match library::trash(&self.dirs.decks, &p) { Ok(true) => self.toast("Đã chuyển vào thùng rác"), _ => self.toast("Không chuyển được vào thùng rác") }
                } else { self.toast("Đã bỏ khỏi danh sách") }
                self.prefs.forget_recent(&p);
                self.save_prefs();
                self.refresh_library();
                Task::none()
            }
            Msg::SpecToggle => { self.spec_open = !self.spec_open; Task::none() }
            Msg::AiEdit(a) => { self.ai_text.perform(a); Task::none() }
            Msg::AiAttach => Task::perform(async {
                rfd::AsyncFileDialog::new().set_title("Đính kèm").add_filter("Tài liệu, ảnh", &["pdf", "docx", "pptx", "xlsx", "txt", "md", "csv", "png", "jpg", "jpeg", "webp", "gif"])
                    .pick_files().await.map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect()).unwrap_or_default()
            }, Msg::AiAttached),
            Msg::AiAttached(v) => { for p in v { if !self.ai_files.contains(&p) { self.ai_files.push(p) } } Task::none() }
            Msg::AiUnattach(i) => { if i < self.ai_files.len() { self.ai_files.remove(i); } Task::none() }
            Msg::AiGo if self.gm.selected => self.update(Msg::Gm(Gm::Generate)),
            Msg::AiGo => {
                self.ai.home_err = None;
                let t = self.ai_text.text();
                if t.trim().is_empty() && self.ai_files.is_empty() { return Task::none() }
                self.ai.files = self.ai_files.iter().filter_map(|p| {
                    let name = p.file_name()?.to_string_lossy().into_owned();
                    let b = std::fs::read(p).ok()?;
                    self.ai.svc.attach(&name, &b).ok().map(|i| serde_json::to_value(i).unwrap_or_default())
                }).collect();
                self.ai_files.clear();
                self.ai_text = text_editor::Content::new();
                self.ai_send(t, true)
            }
            Msg::VideoSave(dir, title) => {
                let name = format!("{}.mp4", title.chars().map(|c| if r#"\/:*?"<>|"#.contains(c) { '-' } else { c }).collect::<String>());
                Task::perform(async move {
                    let f = rfd::AsyncFileDialog::new().set_title("Lưu video").set_file_name(name).add_filter("Video", &["mp4"]);
                    let f = match dirs_next_download() { Some(d) => f.set_directory(d), None => f };
                    f.save_file().await.map(|h| h.path().to_path_buf())
                }, move |p| Msg::VideoSaveTo(dir.clone(), p))
            }
            Msg::VideoSaveTo(_, None) => Task::none(),
            Msg::VideoSaveTo(dir, Some(to)) => {
                match std::fs::copy(dir.join("video.mp4"), &to) { Ok(_) => self.toast(format!("Đã lưu {}", to.display())), Err(e) => self.toast(format!("Không lưu được: {e}")) }
                Task::none()
            }
            Msg::VideoRemove(dir) => {
                if self.confirm_video.as_ref() != Some(&dir) { self.confirm_video = Some(dir); return Task::none() }
                self.confirm_video = None;
                // chuyển vào thùng rác của thư viện (không xoá hẳn)
                match library::trash(&self.dirs.videos(), &dir) {
                    Ok(_) => { self.videos = library::videos(&self.dirs.videos()); self.toast("Đã xoá video") }
                    Err(e) => self.toast(format!("Không xoá được: {e}")),
                }
                Task::none()
            }
            Msg::VideoOpen(p) => { if let Err(e) = open::that_detached(&p) { self.toast(format!("Không mở được: {e}")) } Task::none() }
            Msg::DrawColor(c) => { if let Some(s) = self.showing.as_mut() { s.show.draw_color = c } self.sync() }
            Msg::Toast(t) => { self.toast(t); Task::none() }
            Msg::Soon(what) => { self.menu = None; self.toast(format!("{what}: đang chuyển sang bản Rust, sắp có.")); self.sync() }
            Msg::Select(i) => {
                let last = self.deck.as_ref().map(|d| d.slides.len().saturating_sub(1)).unwrap_or(0);
                let target = i.min(last);
                if self.shift {
                    let anc = self.select_anchor.unwrap_or(self.idx).min(last);
                    let (lo, hi) = if anc <= target { (anc, target) } else { (target, anc) };
                    for k in lo..=hi {
                        self.multi_slides.insert(k);
                    }
                    self.select_anchor = Some(anc);
                } else if self.ctrl {
                    if self.multi_slides.is_empty() && target != self.idx {
                        self.multi_slides.insert(self.idx);
                        self.multi_slides.insert(target);
                    } else if !self.multi_slides.remove(&target) {
                        self.multi_slides.insert(target);
                    }
                    self.select_anchor = Some(target);
                } else {
                    self.multi_slides.clear();
                    self.select_anchor = Some(target);
                }
                self.idx = target;
                if self.page == Page::Edit { return Task::batch([self.edit_load(""), self.sync()]) }
                self.sync()
            }
            Msg::Start(i) => self.start(i),
            Msg::Show(c) => self.show_cmd(c),
            Msg::PPop(p) => {
                self.ppop = if self.ppop == p { None } else { p };
                crate::diag::log("UI", &format!("ppop={:?}", self.ppop));
                let start = if self.ppop == Some(PPop::Remote) { self.remote_start() } else { Task::none() };
                Task::batch([start, self.sync()])
            }
            Msg::TimerCustom(s) => { self.timer_custom = s.chars().filter(|c| c.is_ascii_digit()).take(3).collect(); Task::none() }
            Msg::TimerCustomSet => {
                let m: u64 = self.timer_custom.parse().unwrap_or(0);
                self.ppop = None;
                Task::batch([self.show_cmd(Cmd::TimerTarget(m * 60)), self.sync()])
            }
            Msg::NotesSize(d) => { self.notes_size = (self.notes_size + d).clamp(14.0, 48.0); self.prefs.set_notes_size(self.notes_size); self.save_prefs(); Task::none() }
            Msg::SplitStart(kind) => { self.drag_split = Some(kind); self.sync() }
            Msg::SplitHover(kind) => { self.hover_split = kind; Task::none() }
            Msg::CursorMove(pt) => {
                if let Some(kind) = self.drag_split {
                    let (w, h) = (self.size.width.max(1.0), self.size.height.max(1.0));
                    match kind {
                        DragSplit::Rail => {
                            let raw = if self.rail_right { w - pt.x } else { pt.x };
                            self.rail_w = raw.clamp(layout::RAIL_MIN, layout::RAIL_MAX);
                        }
                        DragSplit::DeckLeft => {
                            let rail_off = if self.rail_right { 0.0 } else { self.rail_w };
                            self.deck_left_ratio = ((pt.x - rail_off) / w).clamp(layout::MIN_DECK_LEFT_RATIO, layout::MAX_DECK_LEFT_RATIO);
                        }
                        DragSplit::EditLeft => {
                            self.edit_left_ratio = (pt.x / w).clamp(layout::MIN_EDIT_LEFT_RATIO, layout::MAX_EDIT_LEFT_RATIO);
                        }
                        DragSplit::EditRight => {
                            self.edit_right_ratio = ((w - pt.x) / w).clamp(layout::MIN_EDIT_RIGHT_RATIO, layout::MAX_EDIT_RIGHT_RATIO);
                        }
                        DragSplit::Notes => {
                            let bottom_pad = if self.page == Page::Edit { layout::EDIT_STATUS } else { 0.0 };
                            self.notes_ratio = ((h - bottom_pad - pt.y) / h).clamp(layout::MIN_NOTES_RATIO, layout::MAX_NOTES_RATIO);
                        }
                    }
                }
                Task::none()
            }
            Msg::MouseDown(id) => {
                if id == self.main && !self.views.is_empty() {
                    return web::focus_host(self.main, Msg::Ignore);
                }
                Task::none()
            }
            Msg::MouseUp => {
                self.spell.drag_pick = None;
                if self.drag_split.take().is_some() {
                    self.prefs.set_rail_width(self.rail_w);
                    self.prefs.set_notes_ratio(self.notes_ratio);
                    self.prefs.set_deck_left_ratio(self.deck_left_ratio);
                    self.prefs.set_edit_left_ratio(self.edit_left_ratio);
                    self.prefs.set_edit_right_ratio(self.edit_right_ratio);
                    self.save_prefs();
                    return self.sync();
                }
                Task::none()
            }
            Msg::Export(k) => {
                self.menu = None;
                if self.export.as_ref().is_some_and(|x| x.state == XState::Running) { return self.sync() }
                let Some(d) = self.deck.clone() else { return self.sync() };
                self.export = Some(ExportPanel { kind: k, text: "Chọn nơi lưu…".into(), part: Some(0.0), state: XState::Running, shown_at: Instant::now() });
                let name = export::file_name(&d, k);
                let dir = directories::UserDirs::new().and_then(|u| u.download_dir().map(|p| p.to_path_buf()));
                let ext = k.ext();
                Task::batch([self.sync(), Task::perform(async move {
                    let mut f = rfd::AsyncFileDialog::new().set_title("Xuất ra file").set_file_name(name).add_filter(ext.to_uppercase(), &[ext]);
                    if let Some(d) = dir { f = f.set_directory(d) }
                    f.save_file().await.map(|h| h.path().to_path_buf())
                }, move |p| Msg::ExportTo(k, p))])
            }
            Msg::ExportTo(_, None) => { self.export = None; Task::none() }
            Msg::ExportTo(k, Some(p)) => {
                let Some(d) = self.deck.clone() else { self.export = None; return Task::none() };
                let total = d.slides.len();
                self.export = Some(ExportPanel { kind: k, text: format!("Đang xuất {}…  0/{total} slide", kind_name(k)), part: Some(0.0), state: XState::Running, shown_at: Instant::now() });
                self.export_cancel = Some(jobs::export(k, d, p, self.jobs_tx.clone()));
                Task::none()
            }
            Msg::ExportStop => { if let Some(c) = &self.export_cancel { c.cancel() } else { self.export = None } Task::none() }
            Msg::ExportClose => { self.export = None; Task::none() }
            Msg::ExportShow(p) => {
                let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or(p);
                if let Err(e) = open::that_detached(&dir) { self.toast(format!("Không mở được thư mục: {e}")) }
                Task::none()
            }
            Msg::Mods { shift, ctrl } => { self.shift = shift; self.ctrl = ctrl; Task::none() }
            Msg::AiEv(Ai(e)) => self.ai_event(e),
            Msg::AiAccounts(v) => {
                let list = v["list"].as_array().cloned().unwrap_or_default();
                let want = self.prefs.ai_account();
                self.ai.set_accounts(list, want);
                // lần đầu đọc nhanh, rồi đọc đủ (kiểm tra đăng nhập)
                if v["quick"].as_bool() != Some(false) && !v.get("full").is_some() {
                    let svc = self.ai.svc.clone();
                    return Task::perform(async move { let mut v = svc.accounts_view(false).await; v["full"] = serde_json::json!(true); v }, Msg::AiAccounts);
                }
                // mở app (AiConnect.boot): chưa nối AI nào thì hiện hộp kết nối; nối rồi thì hỏi thử (6 giờ một lần)
                if self.selftest.is_some() || self.ai.conn.booted || self.guide.is_some() { return Task::none() }
                self.ai.conn.booted = true;
                self.ai.conn.can_install = v["canInstall"].as_bool().unwrap_or(false);
                self.ai.conn.loaded = true;
                let on: Vec<String> = self.ai.accounts.iter().filter(|a| a["status"]["loggedIn"].as_bool().unwrap_or(false)).filter_map(|a| a["id"].as_str().map(str::to_string)).collect();
                if on.is_empty() { return self.update(Msg::Ac(Ac::Open)) }
                let cur = if on.contains(&self.ai.account) { self.ai.account.clone() } else { on[0].clone() };
                if self.prefs.ai_ok_recent(&cur) { return Task::none() }
                self.update(Msg::Ac(Ac::Check(cur)))
            }
            Msg::AiInput(a) => {
                // Enter gửi, Shift+Enter xuống dòng
                if let text_editor::Action::Edit(text_editor::Edit::Enter) = &a {
                    if !self.shift { let t = self.ai.input.text(); return self.ai_send(t, false) }
                }
                let clicked = matches!(a, text_editor::Action::Click(_));
                self.ai.input.perform(a);
                if clicked && !self.views.is_empty() {
                    return web::focus_host(self.main, Msg::Ignore);
                }
                Task::none()
            }
            Msg::AiSend => {
                let t = self.ai.input.text();
                if self.ai.running && t.trim().is_empty() && self.ai.files.is_empty() { self.ai.svc.stop(); return Task::none() }
                self.ai_send(t, false)
            }
            Msg::AiConfirmSend => {
                let Some(p) = self.ai.pending_send.take() else { return Task::none() };
                Task::batch([self.sync(), self.ai_send_now(p.text, p.fresh, p.account_id, p.model_override)])
            }
            Msg::AiCancelSend => {
                self.ai.pending_send = None;
                self.sync()
            }
            Msg::AiQuick(q) => { self.ai.auto = true; self.ai_send(q, false) }
            Msg::Spell(m) => crate::ui::diff_review::update(self, m),
            Msg::Skill(m) => crate::ui::skills::update(self, m),
            Msg::Vault(m) => crate::ui::vault::update(self, m),
            Msg::Collab(m) => crate::collabctl::handle(self, m),
            Msg::I18n(m) => crate::i18nctl::handle(self, m),
            Msg::ClearMultiSlides => { self.multi_slides.clear(); Task::none() }
            Msg::AiFiles => Task::perform(async {
                rfd::AsyncFileDialog::new().set_title("Đính kèm").add_filter("Tài liệu, ảnh", &["pdf", "docx", "pptx", "xlsx", "txt", "md", "csv", "png", "jpg", "jpeg", "webp", "gif"])
                    .pick_files().await.map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect()).unwrap_or_default()
            }, Msg::AiFilesPicked),
            Msg::AiFilesPicked(v) => {
                for p in v {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| self.ai.svc.attach(&name, &b).map_err(|e| e.to_string())) {
                        Ok(info) => self.ai.files.push(serde_json::to_value(info).unwrap_or_default()),
                        Err(e) => self.toast(e),
                    }
                }
                Task::none()
            }
            Msg::AiUnfile(i) => { if i < self.ai.files.len() { self.ai.files.remove(i); } Task::none() }
            Msg::AiUndo(id) => { self.toast("Đã hoàn tác lượt của trợ lý"); self.ai_call("undo", vec![id.into()]) }
            Msg::AiChatOpen(id) => self.ai_call("chatOpen", vec![id.into()]),
            Msg::AiChatNew => self.ai_call("chatNew", vec![]),
            Msg::AiChatDel => {
                if !self.ai.del_sure { self.ai.del_sure = true; self.toast("Bấm lần nữa để xoá cuộc trò chuyện này"); return Task::none() }
                self.ai.del_sure = false;
                let id = self.ai.chat.clone();
                self.ai_call("chatRemove", vec![id.into()])
            }
            Msg::AiAccount(id) => { self.menu = None; if self.gm.selected { self.gm.selected = false; self.prefs.set_home_gen_gamma(false); } self.ai.account = id.clone(); self.prefs.set_ai_account(&id); self.save_prefs(); Task::none() }
            Msg::AiBriefToggle => { self.ai.brief_open = !self.ai.brief_open; Task::none() }
            Msg::AiBriefRm(v) => self.ai_call("briefRemove", vec![v.into()]),
            Msg::AiUnqueue(id, edit) => {
                if let Some(item) = self.ai.svc.unqueue(&id) {
                    if edit {
                        let cur = self.ai.input.text().trim().to_string();
                        let joined = [item.text.clone(), cur].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n");
                        self.ai.input = text_editor::Content::with_text(&joined);
                        for f in item.files { if !self.ai.files.iter().any(|g| g["id"] == f["id"]) { self.ai.files.push(f) } }
                    }
                }
                Task::none()
            }
            Msg::Ac(m) => self.connect_update(m),
            Msg::Gm(m) => self.gamma_update(m),
            Msg::HoverDeck(p) => { self.hover_deck = p; Task::none() }
            Msg::HoverStrip(i) => { self.hover_strip = i; Task::none() }
            Msg::RevealDeck => {
                self.menu = None;
                if let Some(d) = &self.deck { if let Err(e) = open::that_detached(&d.root) { self.toast(format!("Không mở được thư mục: {e}")) } }
                self.sync()
            }
            Msg::ReloadDeck => {
                self.menu = None;
                match self.deck_path.clone() { Some(p) => self.open(p), None => self.sync() }
            }
            Msg::Guide(Guide::Open) => {
                self.menu = None;
                self.guide = Some(0);
                if self.page != Page::Start { self.page = Page::Start }
                self.sync()
            }
            Msg::Guide(Guide::Go(d)) => {
                if let Some(i) = self.guide { let n = i as i32 + d; if n >= 0 && (n as usize) < crate::ui::guide::STEPS.len() { self.guide = Some(n as usize) } }
                Task::none()
            }
            Msg::Guide(Guide::Close) => {
                self.guide = None;
                self.prefs.set_guide_done();
                self.save_prefs();
                let first = std::mem::take(&mut self.guide_first);
                let t = self.sync();
                if first {
                    // lần đầu: xem xong thì kiểm tra kết nối AI (AiConnect.boot)
                    self.ai.conn.booted = false;
                    let svc = self.ai.svc.clone();
                    return Task::batch([t, Task::perform(async move { let mut v = svc.accounts_view(false).await; v["full"] = serde_json::json!(true); v }, Msg::AiAccounts)]);
                }
                t
            }
            Msg::OpenUrl(u) => { if let Err(e) = open::that_detached(&u) { self.toast(format!("Không mở được trình duyệt: {e}")) } Task::none() }
            Msg::AiDone(Ok(_)) => { self.ai.refresh_brief(); Task::none() }
            Msg::AiDone(Err(e)) => { self.toast(e); Task::none() }
            Msg::EditOpen => {
                if self.deck.is_none() || !self.ensure_editor() { return Task::none() }
                self.menu = None;
                self.page = Page::Edit;
                self.ed.comps = web::EDITOR.lock().ok().and_then(|g| g.as_ref().map(|e| e.components())).unwrap_or_default();
                let t = self.edit_load("");
                Task::batch([t, self.sync()])
            }
            Msg::EditLeft(t) => { self.ed.left = t; Task::none() }
            Msg::EditRight(t) => {
                self.ed.right = t;
                let show = t == RightTab::Props;
                let mut tasks = vec![self.edit_js(web::call("edit_cmd", &["inspector".into(), serde_json::json!({"show": show}).to_string().into()])), self.sync()];
                if !show { tasks.push(web::focus_host(self.main, Msg::Ignore)); }
                Task::batch(tasks)
            }
            Msg::EditCmd(name, arg) => { self.menu = None; Task::batch([self.sync(), self.edit_js(web::call("edit_cmd", &[name.into(), arg.to_string().into()]))]) }
            Msg::SlideAct(act, i) => {
                self.save_notes();
                let (action, arg) = match act {
                    "dup" => ("duplicate", serde_json::json!({"i": i})),
                    "del" => {
                        if self.deck.as_ref().is_some_and(|d| d.slides.len() <= 1) { self.toast("Bộ slide phải còn ít nhất 1 slide"); return Task::none() }
                        ("delete", serde_json::json!({"i": i}))
                    }
                    "up" => ("move", serde_json::json!({"from": i, "to": i.saturating_sub(1)})),
                    "down" => ("move", serde_json::json!({"from": i, "to": i + 1})),
                    _ => ("add", serde_json::json!({"after": i})),
                };
                let r = web::EDITOR.lock().ok().and_then(|mut g| g.as_mut().map(|e| e.call("edit:slides", &[action.into(), arg])));
                match r {
                    Some(r) if r["ok"].as_bool() == Some(true) => {
                        if act == "del" { self.toast("Đã xoá slide (bản gốc nằm trong .hp-backup)") }
                        self.deck_from_editor();
                        if let Some(i) = r["select"].as_u64() { self.idx = i as usize }
                        let n_slides = self.deck.as_ref().map(|d| d.slides.len()).unwrap_or(0);
                        self.multi_slides.retain(|&k| k < n_slides);
                        self.ed.notes_file = None;
                        self.edit_load("")
                    }
                    Some(r) => { self.toast(r["error"].as_str().unwrap_or("Không làm được").to_string()); Task::none() }
                    None => Task::none(),
                }
            }
            Msg::NotesEdit(a) => {
                let edit = a.is_edit();
                self.ed.notes.perform(a);
                if edit { self.ed.notes_at = Some(Instant::now()); self.ed.notes_state.clear(); }
                Task::none()
            }
            Msg::InsertComp(id) => self.edit_js(web::call("edit_cmd", &["insertComponent".into(), serde_json::json!({"id": id}).to_string().into()])),
            Msg::DeleteComp(id) => {
                let r = web::EDITOR.lock().ok().and_then(|mut g| g.as_mut().map(|e| e.call("edit:deleteComponent", &[id.into()])));
                if r.is_some_and(|r| r["ok"].as_bool() == Some(true)) { self.ed.comps = web::EDITOR.lock().ok().and_then(|g| g.as_ref().map(|e| e.components())).unwrap_or_default(); }
                Task::none()
            }
            Msg::AddImage => Task::perform(async { rfd::AsyncFileDialog::new().set_title("Chọn ảnh").add_filter("Ảnh", &["png", "jpg", "jpeg", "webp", "gif", "svg"]).pick_file().await.map(|h| h.path().to_path_buf()) }, |p| Msg::ImagePicked("add".into(), p)),
            Msg::ImagePicked(_, None) => Task::none(),
            Msg::ImagePicked(mode, Some(p)) => {
                let Some((file, _)) = self.ed.loaded.clone() else { return Task::none() };
                let Ok(bytes) = std::fs::read(&p) else { self.toast("Không đọc được ảnh"); return Task::none() };
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "anh.png".into());
                let r = web::EDITOR.lock().ok().and_then(|mut g| g.as_mut().map(|e| e.call("edit:upload", &[file.into(), name.into(), serde_json::Value::Array(bytes.into_iter().map(serde_json::Value::from).collect())])));
                match r {
                    Some(r) if r["ok"].as_bool() == Some(true) => {
                        let path = r["path"].as_str().unwrap_or("").to_string();
                        if mode == "add" { self.edit_js(web::call("edit_cmd", &["addImage".into(), serde_json::json!({"path": path}).to_string().into()])) }
                        else { self.edit_js(web::call("edit_image_picked", &[path.into()])) }
                    }
                    Some(r) => { self.toast(r["error"].as_str().unwrap_or("Không tải ảnh lên được").to_string()); Task::none() }
                    None => Task::none(),
                }
            }
            Msg::SaveZip => {
                self.menu = None;
                let Some(d) = &self.deck else { return Task::none() };
                let def = export::default_zip_path(&d.root, self.deck_path.as_deref());
                let name = def.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "bo-slide.zip".into());
                let dir = def.parent().map(|p| p.to_path_buf());
                Task::batch([self.sync(), Task::perform(async move {
                    let mut f = rfd::AsyncFileDialog::new().set_title("Lưu gói .zip").set_file_name(name).add_filter("Gói slide", &["zip"]);
                    if let Some(d) = dir { f = f.set_directory(d) }
                    f.save_file().await.map(|h| h.path().to_path_buf())
                }, Msg::ZipPicked)])
            }
            Msg::ZipPicked(None) => Task::none(),
            Msg::ZipPicked(Some(p)) => {
                let r = web::EDITOR.lock().ok().and_then(|g| g.as_ref().map(|e| e.export_zip(&p).map_err(|e| e.to_string())));
                match r { Some(Ok(p)) => self.toast(format!("Đã lưu {}", p.display())), Some(Err(e)) => self.toast(format!("Không lưu được: {e}")), None => {} }
                Task::none()
            }
            Msg::RemoteStarted(Ok(Srv(srv))) => {
                self.remote.starting = false;
                srv.set_translator(Some(crate::i18nctl::make_translator()));
                if let Some(d) = &self.deck { srv.set_deck(Some(remotectl::remote_deck(d))) }
                self.remote.info = srv.info();
                self.remote.server = Some(srv);
                self.remote.last_sent = None;
                // đã có phòng từ lần trước: vào lại
                match self.prefs.relay_room() { Some(link) => self.relay_rejoin(link), None => Task::none() }
            }
            Msg::RemoteStarted(Err(e)) => { self.remote.starting = false; self.remote.error = e; Task::none() }
            Msg::RemoteEv(e) => match e {
                remote::RemoteEvent::Cmd { name, arg } => self.remote_cmd(&name, &arg),
                remote::RemoteEvent::Reaction { emoji, .. } => {
                    if self.showing.is_some() && self.remote.reactions_on {
                        let js = web::call("react", &[emoji.into()]);
                        let mut t = vec![];
                        if let Some(s) = &self.showing { let js2 = js.clone(); t.push(web::with(s.audience, Slot::Audience, Msg::Ignore, move |v| { let _ = v.evaluate_script(&js2); })); }
                        t.push(web::with(self.main, Slot::Cur, Msg::Ignore, move |v| { let _ = v.evaluate_script(&js); }));
                        Task::batch(t)
                    } else { Task::none() }
                }
                remote::RemoteEvent::Question(_) | remote::RemoteEvent::Vote { .. } => self.sync(),
                remote::RemoteEvent::ClientsChanged { clients, audience_count } => {
                    self.remote.info.clients = clients;
                    self.remote.info.audience_count = audience_count;
                    Task::none()
                }
            },
            Msg::RemoteStop => {
                self.remote.leave_room();
                let Some(srv) = self.remote.server.take() else { return Task::none() };
                self.remote.tunnel.stop();
                self.remote.info = remote::RemoteInfo::default();
                Task::perform(async move { if let Ok(s) = Arc::try_unwrap(srv) { s.stop().await; } }, |_| Msg::RemoteStopped)
            }
            Msg::RemoteStopped => Task::none(),
            Msg::RemoteStart => self.remote_start(),
            Msg::RemoteTab(t) => { self.remote.tab = t; Task::none() }
            Msg::QrMode(m) => { self.remote.qr_mode = m; self.sync() }
            Msg::TunnelDownload => {
                let tm = self.remote.tunnel.clone();
                Task::perform(async move { tm.download().await }, Msg::TunnelDone)
            }
            Msg::TunnelToggle => {
                let tm = self.remote.tunnel.clone();
                let st = tm.status();
                if st.running && st.mode.as_deref() == Some("cloudflared") { let st = tm.stop(); self.tunnel_changed(st); return Task::none() }
                let Some(port) = self.remote.server.as_ref().map(|s| s.port()) else { return Task::none() };
                Task::perform(async move { tm.start(port).await }, Msg::TunnelDone)
            }
            Msg::TunnelDone(st) => { self.tunnel_changed(st); Task::none() }
            Msg::RelayUrl(v) => { self.remote.relay_url = v; Task::none() }
            Msg::RelayToken(v) => { self.remote.relay_token = v; Task::none() }
            Msg::RelayCreate => {
                let (url, token) = (self.remote.relay_url.trim().to_string(), self.remote.relay_token.trim().to_string());
                if url.is_empty() || token.is_empty() { self.remote.relay_err = "Nhập địa chỉ máy chủ và token quản trị.".into(); return Task::none() }
                self.prefs.set_relay(&url, &token);
                self.save_prefs();
                self.remote.relay_busy = true;
                self.remote.relay_err.clear();
                let name = self.deck.as_ref().map(|d| d.title.clone()).unwrap_or_default();
                Task::perform(async move {
                    let r = remote::relay::create_room(&url, &token, &name).await?;
                    let key = r.key.clone().ok_or("Máy chủ không trả khoá phòng.")?;
                    let svg = remote::relay::fetch_qr(&r.qr_url).await.unwrap_or_default();
                    Ok((r.clone(), svg, remote::relay::RelayRoom { server: url, id: r.id, key }))
                }, Msg::RelayJoined)
            }
            Msg::RelayJoined(Err(e)) => { self.remote.relay_busy = false; self.remote.relay_err = e; Task::none() }
            Msg::RelayJoined(Ok((room, svg, link))) => {
                self.remote.relay_busy = false;
                self.remote.relay_err.clear();
                let Some(srv) = self.remote.server.clone() else { return Task::none() };
                if let Some(h) = self.remote.relay_host.take() { h.abort() }
                self.remote.info = srv.set_room(Some(remote::RoomLink { base: room.room_base.clone(), join_url: room.join_url.clone(), join_svg: svg }));
                self.prefs.set_relay_room(Some(&link));
                self.save_prefs();
                self.remote.room = Some(room);
                self.remote.room_link = Some(link.clone());
                self.remote.last_sent = None;
                let (port, code, tx) = (srv.port(), srv.audience_code().to_string(), self.remote.relay_tx.clone());
                Task::batch([self.sync(), Task::perform(async move {
                    remote::relay::spawn_host(link, port, code, move |s| { let _ = tx.lock().map(|t| t.send(s)); }).abort_handle()
                }, Msg::RelayHost)])
            }
            Msg::RelayHost(h) => {
                if self.remote.room.is_some() { self.remote.relay_host = Some(h) } else { h.abort() }
                Task::none()
            }
            Msg::RelayToggle => {
                let (Some(room), Some(link)) = (self.remote.room.clone(), self.remote.room_link.clone()) else { return Task::none() };
                self.remote.relay_busy = true;
                Task::perform(async move { remote::relay::set_enabled(&link.server, &link.id, &link.key, !room.enabled).await }, Msg::RelayToggled)
            }
            Msg::RelayToggled(r) => {
                self.remote.relay_busy = false;
                match r { Ok(room) => { self.remote.room = Some(room); self.remote.relay_err.clear() } Err(e) => self.remote.relay_err = e }
                Task::none()
            }
            Msg::RelayLeave => {
                self.remote.leave_room();
                self.prefs.set_relay_room(None);
                self.save_prefs();
                self.remote.last_sent = None;
                self.sync()
            }
            Msg::CustomUrl(s) => { self.remote.custom_url = s; Task::none() }
            Msg::CustomUrlSet => { let st = self.remote.tunnel.set_custom_url(&self.remote.custom_url.clone()); self.tunnel_changed(st); Task::none() }
            Msg::EngageTab(t) => { self.remote.etab = t; Task::none() }
            Msg::AudCmd(n, a) => self.remote_cmd(&n, &a),
            Msg::QaExport => {
                let md = remote::export_qa_markdown(&self.remote.qa(), self.deck.as_ref().map(|d| d.title.as_str()).unwrap_or(""), "vi");
                Task::perform(async move {
                    if let Some(h) = rfd::AsyncFileDialog::new().set_title("Lưu danh sách hỏi đáp").set_file_name("hoi-dap.md").add_filter("Markdown", &["md"]).save_file().await {
                        std::fs::write(h.path(), md).map(|_| ()).map_err(|e| e.to_string())
                    } else { Ok(()) }
                }, |r| match r { Ok(()) => Msg::Ignore, Err(e) => Msg::Toast(format!("Không lưu được: {e}")) })
            }
            Msg::CopilotRun => {
                if self.copilot.running {
                    return Task::none();
                }
                let all_qa = self.remote.qa();
                if all_qa.is_empty() {
                    self.copilot.error = Some("Chưa có câu hỏi nào từ khán giả để gợi ý.".into());
                    self.copilot.status = None;
                    return self.sync();
                }
                let unanswered: Vec<_> = all_qa.iter().filter(|q| !q.answered).cloned().collect();
                let (picked, unanswered_only) = if !unanswered.is_empty() {
                    (unanswered, true)
                } else {
                    (all_qa, false)
                };
                let qa_in: Vec<ai::copilot::QaInput> = picked
                    .into_iter()
                    .map(|q| ai::copilot::QaInput { id: q.id, author: q.author, text: q.text, slide: q.slide })
                    .collect();
                let notes: Vec<ai::copilot::SlideNote> = self
                    .deck
                    .as_ref()
                    .map(|d| {
                        d.slides
                            .iter()
                            .enumerate()
                            .map(|(i, s)| ai::copilot::SlideNote {
                                slide: i + 1,
                                title: s.title.clone(),
                                notes: s.notes.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let rp = ai::router::RouterPrefs {
                    slot_strong: self.prefs.ai_slot_strong(),
                    slot_fast: self.prefs.ai_slot_fast(),
                    auto_route: self.prefs.ai_auto_route(),
                    low_spec_mode: self.prefs.low_spec_mode(),
                    confirm_threshold: self.prefs.ai_confirm_threshold(),
                };
                let avail: HashMap<String, Vec<String>> = self
                    .ai
                    .conn
                    .models
                    .iter()
                    .map(|(k, v)| (k.clone(), v.iter().map(|(mid, _)| mid.clone()).collect()))
                    .collect();
                let pref_acc = (!self.ai.account.is_empty()).then(|| self.ai.account.clone());
                let cancel = ai::CancellationToken::new();
                self.copilot.running = true;
                self.copilot.error = None;
                self.copilot.status = Some(format!("Đang gom {} câu hỏi & đối chiếu ghi chú bằng AI nhanh…", qa_in.len()));
                self.copilot.cancel = Some(cancel.clone());
                let svc = self.ai.svc.clone();
                let run_task = Task::perform(
                    async move { svc.suggest_qa(&rp, pref_acc.as_deref(), &avail, qa_in, notes, unanswered_only, cancel).await },
                    Msg::CopilotDone,
                );
                Task::batch([run_task, self.sync()])
            }
            Msg::CopilotCancel => {
                if let Some(c) = self.copilot.cancel.take() {
                    c.cancel();
                }
                self.copilot.running = false;
                self.copilot.status = Some("Đã dừng gợi ý Q&A.".into());
                self.sync()
            }
            Msg::CopilotDone(res) => {
                self.copilot.running = false;
                self.copilot.cancel = None;
                match res {
                    Ok(cr) => {
                        self.copilot.status = None;
                        self.copilot.error = None;
                        self.copilot.result = Some(cr);
                    }
                    Err(e) => {
                        self.copilot.status = None;
                        self.copilot.error = Some(e);
                    }
                }
                self.sync()
            }
            Msg::CopilotJump(slide_num) => {
                self.ppop = None;
                let idx = slide_num.saturating_sub(1);
                self.show_cmd(Cmd::Goto(idx))
            }
            Msg::CopilotClear => {
                self.copilot.result = None;
                self.copilot.error = None;
                self.copilot.status = None;
                self.sync()
            }
            Msg::PollQ(s) => { self.remote.poll_q = s; Task::none() }
            Msg::PollOpt(i, s) => { if i < 4 { self.remote.poll_opts[i] = s } Task::none() }
            Msg::PollCreate => {
                let q = self.remote.poll_q.trim().to_string();
                let opts: Vec<String> = self.remote.poll_opts.iter().map(|o| o.trim().to_string()).filter(|o| !o.is_empty()).collect();
                if q.is_empty() || opts.len() < 2 { self.toast("Nhập câu hỏi và ít nhất 2 lựa chọn."); return Task::none() }
                self.remote.apply("pollCreate", &serde_json::json!({"question": q, "options": opts}));
                self.remote.poll_q.clear();
                self.remote.poll_opts = Default::default();
                self.sync()
            }
            Msg::SetDisplay(d) => {
                self.prefs.set_audience_display(d); self.prefs.set_swapped(false); self.save_prefs(); self.ppop = None;
                let mut t = vec![self.sync()];
                if let Some(s) = &self.showing {
                    if let Some(m) = monitors::pick(&monitors::list(), self.prefs.audience_display().as_deref(), false) {
                        let id = s.audience;
                        let k = if cfg!(target_os = "windows") { self.scales.get(&id).copied().unwrap_or_else(monitors::primary_scale) } else { 1.0 };
                        t.push(window::set_mode(id, window::Mode::Windowed));
                        t.push(window::move_to(id, iced::Point::new((m.x as f32 + 40.0) / k, (m.y as f32 + 40.0) / k)));
                        t.push(window::set_mode(id, window::Mode::Fullscreen));
                    }
                }
                Task::batch(t)
            }
        }
    }

    fn tick(&mut self) -> Task<Msg> {
        #[cfg(target_os = "linux")]
        while gtk::events_pending() { gtk::main_iteration_do(false); }
        let mut t = vec![];
        while let Ok((slot, s)) = self.rx.try_recv() { t.push(self.stage_msg(slot, &s)); }
        while let Ok(e) = self.jobs_rx.try_recv() { self.job_event(e); }
        self.remote_tick();
        while let Ok(p) = self.ai.opened_rx.try_recv() {
            // trợ lý vừa tạo bộ slide mới: mở nó ở màn sửa, thẻ Trợ lý AI
            t.push(self.open(p));
            self.ed.right = RightTab::Ai;
            t.push(self.update(Msg::EditOpen));
        }
        t.push(self.ac_poll());
        self.gamma_poll();
        t.push(crate::collabctl::tick(self));
        crate::ui::diff_review::tick_status(self);
        if self.ed.notes_at.is_some_and(|at| at.elapsed() > Duration::from_millis(800)) { self.save_notes() }
        if self.ed.saved.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(4)) { self.ed.saved = None }
        // "Đã xuất xong" tự đóng sau 12 giây
        if self.export.as_ref().is_some_and(|x| matches!(x.state, XState::Done(_)) && x.shown_at.elapsed() > Duration::from_secs(12)) { self.export = None }
        if self.toast.as_ref().is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(3200)) { self.toast = None }
        // số đang gõ tự bỏ sau 2,5 giây
        if let Some(s) = self.showing.as_mut() {
            if s.typed_at.is_some_and(|at| at.elapsed() > Duration::from_millis(2500)) { s.show.typed = None; s.typed_at = None; t.push(self.sync()); }
        }
        if let Some(n) = self.selftest.as_mut() { *n += 1; let n = *n; t.push(self.selftest_step(n)); }
        Task::batch(t)
    }

    /// OPENDECK_SELFTEST=<gói>: chạy kịch bản và in mốc "MARK <tên>" để script bên ngoài chụp màn hình.
    fn selftest_step(&mut self, n: u32) -> Task<Msg> {
        let mark = |s: &str| { use std::io::Write; println!("MARK {s}"); let _ = std::io::stdout().flush(); };
        // mốc in ra trước, bước kế tiếp chạy sau ~40 nhịp để kịp chụp màn hình
        match n {
            120 => { mark("home"); Task::none() }
            160 => self.update(Msg::Page(Page::Videos)),
            200 => { mark("videos"); Task::none() }
            240 => { let p = std::env::var("OPENDECK_SELFTEST").unwrap_or_default(); self.update(Msg::Open(p.into())) }
            300 => self.update(Msg::Select(3)),
            520 => { mark(&format!("thumbs {}/{}", self.thumbs.iter().filter(|t| t.is_some()).count(), self.thumbs.len())); mark("deck"); Task::none() }
            560 => self.update(Msg::Menu(Some(Menu::Export))),
            600 => { mark("menu"); Task::none() }
            640 => {
                let out = std::path::PathBuf::from(std::env::var("OPENDECK_HOME").unwrap_or_default()).join("xuat.html");
                Task::batch([self.update(Msg::Menu(None)), self.update(Msg::ExportTo(export::Kind::Html, Some(out)))])
            }
            700 => { mark(&format!("export {}", self.export.as_ref().map(|x| x.text.clone()).unwrap_or_default())); mark("exportpanel"); Task::none() }
            740 => Task::batch([self.update(Msg::ExportClose), self.update(Msg::Start(3))]),
            860 => self.key("ArrowRight", false),
            920 => { mark("show"); mark(&format!("idx {}", self.showing.as_ref().map(|s| s.show.index).unwrap_or(99))); Task::none() }
            940 => self.update(Msg::PPop(Some(PPop::Remote))),
            1000 => { mark("remotepop"); mark(&format!("url {}", self.remote.info.audience_url)); Task::none() }
            1040 => {
                let id = self.remote.audience.lock().map(|mut a| a.submit_question("Lan", "Câu hỏi thử từ khán giả?").id).unwrap_or_default();
                self.remote.apply("qaSpotlight", &serde_json::json!(id));
                self.remote.apply("pollCreate", &serde_json::json!({"question": "Bạn thích phần nào?", "options": ["Mở đầu", "Số liệu", "Kết luận"]}));
                Task::batch([self.update(Msg::PPop(Some(PPop::Engage))), self.update(Msg::QrMode("card".into()))])
            }
            1100 => { mark("engage"); Task::none() }
            1120 => self.update(Msg::PPop(None)),
            1150 => { mark("overlay"); Task::none() }
            1160 => self.update(Msg::PPop(Some(PPop::Timer))),
            1200 => { mark("timerpop"); Task::none() }
            1240 => Task::batch([self.update(Msg::PPop(None)), self.key("g", false)]),
            1280 => { mark("grid"); Task::none() }
            1320 => Task::batch([self.key("Escape", false), self.key("b", false)]),
            1370 => { mark("black"); Task::none() }
            1410 => Task::batch([self.key("b", false), self.key("End", false)]),
            1460 => self.key("ArrowRight", false),
            1520 => { mark("end"); Task::none() }
            1560 => self.key("Escape", false),
            1620 => { mark(&format!("ended {}", self.showing.is_none())); Task::none() }
            // màn sửa slide + thẻ Trợ lý AI + bảng chọn AI ở trang chủ
            1640 => self.update(Msg::EditOpen),
            1760 => { mark(&format!("edit {} ready={}", self.page == Page::Edit, self.ed.ready)); Task::none() }
            // bấm chọn tiêu đề trên slide (sự kiện chuột giả, trong iframe của trang sửa)
            1780 => self.edit_js(r#"(()=>{const f=document.querySelector('iframe');const d=f&&f.contentDocument;const e=d&&d.querySelector('h1[data-hp],h2[data-hp],p[data-hp]');if(!e)return;const r=e.getBoundingClientRect();const o={bubbles:true,cancelable:true,clientX:r.left+r.width/2,clientY:r.top+r.height/2,button:0,view:f.contentWindow};e.dispatchEvent(new f.contentWindow.MouseEvent('mousedown',o));e.dispatchEvent(new f.contentWindow.MouseEvent('mouseup',o));e.dispatchEvent(new f.contentWindow.MouseEvent('click',o));})()"#.to_string()),
            1820 => { mark(&format!("editsel label={:?}", self.ed.sel_label)); Task::none() }
            1840 => self.update(Msg::EditRight(RightTab::Ai)),
            1920 => { mark(&format!("editai accounts={}", self.ai.accounts.len())); Task::none() }
            2000 => Task::batch([self.update(Msg::EditRight(RightTab::Props)), self.update(Msg::Page(Page::Start))]),
            2040 => self.update(Msg::Menu(Some(Menu::Ai))),
            2100 => { mark("aimenu"); Task::none() }
            2140 => { self.menu = None; self.update(Msg::Ac(Ac::Open)) }
            2260 => { mark(&format!("connect loaded={}", self.ai.conn.loaded)); Task::none() }
            2300 => Task::batch([self.update(Msg::Ac(Ac::Close)), self.update(Msg::Guide(Guide::Open))]),
            2320 => { self.guide = Some(3); Task::none() }
            2400 => { mark("guide"); Task::none() }
            2440 => { self.guide = Some(5); Task::none() }
            2500 => { mark("guide2"); Task::none() }
            2560 => Task::batch([self.update(Msg::Guide(Guide::Close)), self.update(Msg::CloseRequested(self.main))]),
            _ => Task::none(),
        }
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            iced::time::every(Duration::from_millis(16)).map(|_| Msg::Tick),
            window::resize_events().map(|(id, s)| Msg::Resized(id, s)),
            window::close_events().map(|_| Msg::Ignore),
            window::close_requests().map(Msg::CloseRequested),
            window::events().map(|(_, e)| match e { window::Event::FileDropped(p) => Msg::Dropped(p), _ => Msg::Ignore }),
            keyboard::listen().map(|e| match e {
                keyboard::Event::KeyPressed { key, modifiers, .. } => Msg::Key(key, modifiers),
                keyboard::Event::ModifiersChanged(m) => Msg::Mods { shift: m.shift(), ctrl: m.control() || m.logo() },
                _ => Msg::Ignore,
            }),
            iced::event::listen_with(|e, _status, id| match e {
                iced::Event::Mouse(mouse::Event::CursorMoved { position }) => Some(Msg::CursorMove(position)),
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => Some(Msg::MouseDown(id)),
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Msg::MouseUp),
                _ => None,
            }),
        ])
    }
}

/// Thư mục Tải về của người dùng (nơi gợi ý lưu video).
fn dirs_next_download() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let d = home.join("Downloads");
    Some(if d.is_dir() { d } else { home })
}
