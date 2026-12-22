//! Thiết lập và dữ liệu dùng CHUNG với bản Electron: `prefs.json` trong thư mục dữ liệu của app
//! ("HTML Presenter") và thư mục bộ slide `~/Documents/HTML Presenter`. Giữ nguyên các khoá lạ
//! để bản Electron đọc lại không mất gì.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const MAX_RECENT: usize = 60;

#[derive(Debug, Clone)]
pub struct Dirs {
    /// thư mục dữ liệu app (prefs.json, components.json, ai/, gamma.key…)
    pub data: PathBuf,
    /// thư mục bộ slide của người dùng
    pub decks: PathBuf,
    /// thư mục đệm (giải nén .zip, ảnh thu nhỏ)
    pub cache: PathBuf,
}

impl Dirs {
    pub fn detect() -> Self {
        // OPENDECK_HOME: dùng khi tự kiểm tra, không đụng dữ liệu thật
        if let Some(h) = std::env::var_os("OPENDECK_HOME").map(PathBuf::from) {
            return Dirs { data: h.join("data"), decks: h.join("decks"), cache: h.join("cache") };
        }
        let base = directories::BaseDirs::new();
        let data = base.as_ref().map(|b| b.config_dir().join("HTML Presenter")).unwrap_or_else(|| std::env::temp_dir().join("HTML Presenter"));
        let cache = base.as_ref().map(|b| b.cache_dir().join("opendeck")).unwrap_or_else(|| std::env::temp_dir().join("opendeck-cache"));
        let docs = directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf))
            .or_else(|| base.as_ref().map(|b| b.home_dir().join("Documents"))).unwrap_or_else(std::env::temp_dir);
        Dirs { data, decks: docs.join("HTML Presenter"), cache }
    }
    pub fn videos(&self) -> PathBuf { self.decks.join("videos") }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecentItem { pub path: PathBuf, pub title: String, pub count: usize }

#[derive(Debug, Clone, Default)]
pub struct Prefs { raw: Map<String, Value> }

impl Prefs {
    pub fn load(file: &Path) -> Self {
        let raw = std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_object().cloned()).unwrap_or_default();
        Prefs { raw }
    }
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() { std::fs::create_dir_all(d)?; }
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&Value::Object(self.raw.clone())).unwrap_or_default())?;
        std::fs::rename(tmp, file)
    }
    pub fn recent(&self) -> Vec<RecentItem> {
        self.raw.get("recent").and_then(Value::as_array).map(|a| a.iter().filter_map(|r| Some(RecentItem {
            path: PathBuf::from(r.get("path")?.as_str()?),
            title: r.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
            count: r.get("count").and_then(Value::as_u64).unwrap_or(0) as usize,
        })).collect()).unwrap_or_default()
    }
    /// Đưa lên đầu danh sách gần đây (trùng đường dẫn thì thay), giữ tối đa 60.
    pub fn push_recent(&mut self, it: RecentItem) {
        let mut list = self.recent();
        list.retain(|r| r.path != it.path);
        list.insert(0, it);
        list.truncate(MAX_RECENT);
        self.set_recent(list);
    }
    pub fn forget_recent(&mut self, p: &Path) {
        let mut list = self.recent();
        list.retain(|r| r.path != p);
        self.set_recent(list);
    }
    fn set_recent(&mut self, list: Vec<RecentItem>) {
        self.raw.insert("recent".into(), Value::Array(list.into_iter().map(|r| json!({"path": r.path.to_string_lossy(), "title": r.title, "count": r.count})).collect()));
    }
    pub fn notes_size(&self) -> f32 { self.raw.get("notesSize").and_then(Value::as_f64).unwrap_or(22.0).clamp(14.0, 48.0) as f32 }
    pub fn set_notes_size(&mut self, v: f32) { self.raw.insert("notesSize".into(), json!(v.clamp(14.0, 48.0).round())); }
    /// Tỉ lệ chiều cao khay ghi chú theo cửa sổ (mặc định 0.19).
    pub fn notes_ratio(&self) -> f32 {
        self.raw.get("notesRatio").and_then(Value::as_f64).unwrap_or(crate::layout::DEFAULT_NOTES_RATIO as f64)
            .clamp(crate::layout::MIN_NOTES_RATIO as f64, crate::layout::MAX_NOTES_RATIO as f64) as f32
    }
    pub fn set_notes_ratio(&mut self, v: f32) {
        let clamped = (v.clamp(crate::layout::MIN_NOTES_RATIO, crate::layout::MAX_NOTES_RATIO) * 1000.0).round() / 1000.0;
        self.raw.insert("notesRatio".into(), json!(clamped));
    }
    pub fn deck_left_ratio(&self) -> f32 {
        self.raw.get("deckLeftRatio").and_then(Value::as_f64).unwrap_or(crate::layout::DEFAULT_DECK_LEFT_RATIO as f64)
            .clamp(crate::layout::MIN_DECK_LEFT_RATIO as f64, crate::layout::MAX_DECK_LEFT_RATIO as f64) as f32
    }
    pub fn set_deck_left_ratio(&mut self, v: f32) {
        let clamped = (v.clamp(crate::layout::MIN_DECK_LEFT_RATIO, crate::layout::MAX_DECK_LEFT_RATIO) * 1000.0).round() / 1000.0;
        self.raw.insert("deckLeftRatio".into(), json!(clamped));
    }
    pub fn edit_left_ratio(&self) -> f32 {
        self.raw.get("editLeftRatio").and_then(Value::as_f64).unwrap_or(crate::layout::DEFAULT_EDIT_LEFT_RATIO as f64)
            .clamp(crate::layout::MIN_EDIT_LEFT_RATIO as f64, crate::layout::MAX_EDIT_LEFT_RATIO as f64) as f32
    }
    pub fn set_edit_left_ratio(&mut self, v: f32) {
        let clamped = (v.clamp(crate::layout::MIN_EDIT_LEFT_RATIO, crate::layout::MAX_EDIT_LEFT_RATIO) * 1000.0).round() / 1000.0;
        self.raw.insert("editLeftRatio".into(), json!(clamped));
    }
    pub fn edit_right_ratio(&self) -> f32 {
        self.raw.get("editRightRatio").and_then(Value::as_f64).unwrap_or(crate::layout::DEFAULT_EDIT_RIGHT_RATIO as f64)
            .clamp(crate::layout::MIN_EDIT_RIGHT_RATIO as f64, crate::layout::MAX_EDIT_RIGHT_RATIO as f64) as f32
    }
    pub fn set_edit_right_ratio(&mut self, v: f32) {
        let clamped = (v.clamp(crate::layout::MIN_EDIT_RIGHT_RATIO, crate::layout::MAX_EDIT_RIGHT_RATIO) * 1000.0).round() / 1000.0;
        self.raw.insert("editRightRatio".into(), json!(clamped));
    }
    pub fn swapped(&self) -> bool { self.raw.get("swapped").and_then(Value::as_bool).unwrap_or(false) }
    pub fn set_swapped(&mut self, v: bool) { self.raw.insert("swapped".into(), json!(v)); }
    /// Màn cho khán giả đã chọn ("x,y" của màn); None = tự động
    pub fn audience_display(&self) -> Option<String> { self.raw.get("audienceDisplayId").and_then(|v| v.as_str().map(str::to_string)) }
    pub fn set_audience_display(&mut self, v: Option<String>) { self.raw.insert("audienceDisplayId".into(), v.map(Value::String).unwrap_or(Value::Null)); }
    pub fn qr_pos(&self) -> (f64, f64) {
        let p = self.raw.get("audienceQrPos");
        let g = |k| p.and_then(|p| p.get(k)).and_then(Value::as_f64).unwrap_or(0.9).clamp(0.05, 0.95);
        (g("x"), g("y"))
    }
    pub fn set_qr_pos(&mut self, x: f64, y: f64) { self.raw.insert("audienceQrPos".into(), json!({"x": x.clamp(0.05, 0.95), "y": y.clamp(0.05, 0.95)})); }
    pub fn ai_account(&self) -> Option<String> { self.raw.get("aiAccount").and_then(Value::as_str).map(str::to_string) }
    pub fn set_ai_account(&mut self, id: &str) { self.raw.insert("aiAccount".into(), json!(id)); }
    /// Lần hỏi thử AI gần nhất trả lời được (hp-ai-ok): còn trong 6 giờ?
    pub fn ai_ok_recent(&self, id: &str) -> bool {
        let v = self.raw.get("aiOk");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0);
        v.and_then(|v| v.get("id")).and_then(Value::as_str) == Some(id) && v.and_then(|v| v.get("at")).and_then(Value::as_f64).is_some_and(|at| now - at < 6.0 * 3600e3)
    }
    pub fn set_ai_ok(&mut self, id: &str) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.raw.insert("aiOk".into(), json!({"id": id, "at": now}));
    }
    /// ô Tạo slide ở trang chủ dùng Gamma (hp-home-gen)
    pub fn home_gen_gamma(&self) -> bool { self.raw.get("homeGen").and_then(Value::as_str) == Some("gamma") }
    pub fn set_home_gen_gamma(&mut self, on: bool) { if on { self.raw.insert("homeGen".into(), json!("gamma")); } else { self.raw.remove("homeGen"); } }
    /// đã xem hướng dẫn (hp-guide-done)
    pub fn guide_done(&self) -> bool { self.raw.contains_key("guideDone") }
    pub fn set_guide_done(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        self.raw.insert("guideDone".into(), json!(now));
    }
    pub fn bool(&self, k: &str) -> bool { self.raw.get(k).and_then(Value::as_bool).unwrap_or(false) }
    pub fn set_bool(&mut self, k: &str, v: bool) { self.raw.insert(k.into(), json!(v)); }
    /// Giao diện màu (5 theme Sáng/Tối: paper, ocean, emerald, midnight, sunset).
    pub fn ui_theme(&self) -> String { self.raw.get("uiTheme").and_then(Value::as_str).unwrap_or("paper").to_string() }
    pub fn set_ui_theme(&mut self, id: &str) { self.raw.insert("uiTheme".into(), json!(id)); }
    /// Kích thước & vị trí thanh điều hướng (Rail): kéo co dãn 56–220px, đặt bên trái hoặc bên phải.
    pub fn rail_width(&self) -> f32 {
        self.raw.get("railWidth").and_then(Value::as_f64).map(|v| v as f32).unwrap_or(crate::layout::RAIL).clamp(crate::layout::RAIL_MIN, crate::layout::RAIL_MAX)
    }
    pub fn set_rail_width(&mut self, w: f32) {
        self.raw.insert("railWidth".into(), json!(w.clamp(crate::layout::RAIL_MIN, crate::layout::RAIL_MAX)));
    }
    pub fn rail_right(&self) -> bool {
        self.raw.get("railSide").and_then(Value::as_str) == Some("right")
    }
    pub fn set_rail_right(&mut self, right: bool) {
        self.raw.insert("railSide".into(), json!(if right { "right" } else { "left" }));
    }
    /// Hybrid Smart Routing (GĐ 2a): 2 slot thủ công + tự định tuyến + chế độ máy yếu + ngưỡng xác nhận token.
    pub fn ai_slot_strong(&self) -> Option<String> { self.raw.get("aiSlotStrong").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string) }
    pub fn set_ai_slot_strong(&mut self, v: Option<&str>) {
        match v.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => { self.raw.insert("aiSlotStrong".into(), json!(s)); }
            None => { self.raw.remove("aiSlotStrong"); }
        }
    }
    pub fn ai_slot_fast(&self) -> Option<String> { self.raw.get("aiSlotFast").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string) }
    pub fn set_ai_slot_fast(&mut self, v: Option<&str>) {
        match v.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => { self.raw.insert("aiSlotFast".into(), json!(s)); }
            None => { self.raw.remove("aiSlotFast"); }
        }
    }
    pub fn ai_auto_route(&self) -> bool { self.raw.get("aiAutoRoute").and_then(Value::as_bool).unwrap_or(true) }
    pub fn set_ai_auto_route(&mut self, on: bool) { self.raw.insert("aiAutoRoute".into(), json!(on)); }
    pub fn low_spec_mode(&self) -> bool { self.raw.get("lowSpecMode").and_then(Value::as_bool).unwrap_or(false) }
    pub fn set_low_spec_mode(&mut self, on: bool) { self.raw.insert("lowSpecMode".into(), json!(on)); }
    pub fn ai_confirm_threshold(&self) -> usize {
        self.raw
            .get("aiConfirmThreshold")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(ai::router::DEFAULT_CONFIRM_THRESHOLD)
            .clamp(ai::router::MIN_CONFIRM_THRESHOLD, ai::router::MAX_CONFIRM_THRESHOLD)
    }
    pub fn set_ai_confirm_threshold(&mut self, v: usize) {
        self.raw.insert("aiConfirmThreshold".into(), json!(v.clamp(ai::router::MIN_CONFIRM_THRESHOLD, ai::router::MAX_CONFIRM_THRESHOLD)));
    }
    /// Máy chủ phòng: địa chỉ, token quản trị, phòng đang dùng.
    pub fn relay_url(&self) -> String { self.raw.get("relayUrl").and_then(Value::as_str).unwrap_or("").to_string() }
    pub fn relay_token(&self) -> String { self.raw.get("relayToken").and_then(Value::as_str).unwrap_or("").to_string() }
    pub fn set_relay(&mut self, url: &str, token: &str) { self.raw.insert("relayUrl".into(), json!(url)); self.raw.insert("relayToken".into(), json!(token)); }
    pub fn relay_room(&self) -> Option<remote::relay::RelayRoom> { self.raw.get("relayRoom").and_then(|v| serde_json::from_value(v.clone()).ok()) }
    pub fn set_relay_room(&mut self, r: Option<&remote::relay::RelayRoom>) {
        match r { Some(r) => { self.raw.insert("relayRoom".into(), json!(r)); } None => { self.raw.remove("relayRoom"); } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_keys_and_limits_recent() {
        let d = std::env::temp_dir().join(format!("od-prefs-{}", std::process::id()));
        let f = d.join("prefs.json");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(&f, r#"{"recent":[{"path":"/a","title":"A","count":3}],"lạ":{"x":1},"notesSize":30}"#).unwrap();
        let mut p = Prefs::load(&f);
        assert_eq!(p.recent()[0].count, 3);
        assert_eq!(p.notes_size(), 30.0);
        for i in 0..70 { p.push_recent(RecentItem { path: format!("/p{i}").into(), title: String::new(), count: 1 }) }
        p.push_recent(RecentItem { path: "/p5".into(), title: "mới".into(), count: 2 });
        assert_eq!(p.recent().len(), MAX_RECENT);
        assert_eq!(p.recent()[0].title, "mới");
        p.save(&f).unwrap();
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains("\"lạ\""));
        assert_eq!(Prefs::load(&f).recent().len(), MAX_RECENT);
        p.set_ui_theme("midnight");
        p.save(&f).unwrap();
        assert_eq!(Prefs::load(&f).ui_theme(), "midnight");
    }
}
