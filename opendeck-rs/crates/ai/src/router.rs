//! Hybrid Smart Routing & Đồng hồ ước tính token offline (GĐ 2a).
//!
//! Thứ tự ưu tiên chọn tài khoản/model cho mỗi lượt:
//! 1. 2 slot thủ công (`aiSlotStrong` / `aiSlotFast`) nếu người dùng đã đặt và tài khoản sẵn sàng.
//! 2. Tự động phân tầng trong cùng họ model theo danh sách model THỰC TẾ (`list_*_models()`) của API Key — không hardcode model cũ đã ngừng hỗ trợ.
//! 3. Tự chọn tài khoản rẻ nhất trong các tài khoản đã đăng nhập (bỏ qua `ollama` khi chưa cấu hình URL hoặc bật `lowSpecMode`).
//!
//! Đồng hồ token offline:
//! - Tiếng Việt ≈ `chars / 3.0`
//! - JSON / HTML ≈ `chars / 3.6`
//! - Ảnh đính kèm: `+850` token/ảnh
//! - Cảnh báo xác nhận khi vượt `aiConfirmThreshold` (mặc định `8.000` token).

use serde::{Deserialize, Serialize};

pub const TOKENS_PER_IMAGE: usize = 850;
pub const DEFAULT_CONFIRM_THRESHOLD: usize = 8_000;
pub const MIN_CONFIRM_THRESHOLD: usize = 1_000;
pub const MAX_CONFIRM_THRESHOLD: usize = 100_000;

/// Phân tầng độ phức tạp của tác vụ gửi cho trợ lý AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskTier {
    /// Tác vụ nhẹ/nhanh: chính tả, sửa chữ ngắn, viết ghi chú 1 slide, tóm tắt gọn.
    Fast,
    /// Tác vụ cân bằng: chỉnh sửa nội dung/bố cục 1–2 slide, hỏi đáp thường.
    Balanced,
    /// Tác vụ nặng/thiết kế: tạo bộ mới, làm đẹp toàn bộ, bố cục/biểu đồ phức tạp.
    Design,
}

impl TaskTier {
    pub fn label(self) -> &'static str {
        match self {
            TaskTier::Fast => "Nhanh",
            TaskTier::Balanced => "Cân bằng",
            TaskTier::Design => "Thiết kế",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            TaskTier::Fast => "⚡",
            TaskTier::Balanced => "○",
            TaskTier::Design => "◆",
        }
    }
}

/// Thông tin gọn của 1 tài khoản để bộ định tuyến quyết định (không chứa API Key).
#[derive(Debug, Clone, Default)]
pub struct CandidateAccount {
    pub id: String,
    pub provider: String,
    pub label: String,
    pub model: Option<String>,
    pub has_custom_base: bool,
    pub logged_in: bool,
    /// Danh sách ID model thực tế đã tải từ `list_*_models()` (nếu có).
    pub available_models: Vec<String>,
}

/// Cấu hình định tuyến đọc từ `prefs.json`.
#[derive(Debug, Clone)]
pub struct RouterPrefs {
    pub slot_strong: Option<String>,
    pub slot_fast: Option<String>,
    pub auto_route: bool,
    pub low_spec_mode: bool,
    pub confirm_threshold: usize,
}

impl Default for RouterPrefs {
    fn default() -> Self {
        Self {
            slot_strong: None,
            slot_fast: None,
            auto_route: true,
            low_spec_mode: false,
            confirm_threshold: DEFAULT_CONFIRM_THRESHOLD,
        }
    }
}

/// Ước tính chi tiết token cho 1 lượt gửi (offline, 0 chi phí).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenEstimate {
    pub system: usize,
    pub prompt: usize,
    pub context: usize,
    pub skills: usize,
    pub images: usize,
    pub total: usize,
    pub threshold: usize,
    pub exceeds_threshold: bool,
}

/// Quyết định định tuyến cho 1 lượt gửi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecision {
    pub account_id: String,
    pub account_label: String,
    pub provider: String,
    /// `Some(id)` nếu ghi đè model riêng cho lượt này (không sửa `accounts.json`).
    pub model_override: Option<String>,
    /// Tên ngắn gọn của model hiển thị lên badge cạnh nút Gửi (vd: `Flash`, `Pro`, `Sonnet`).
    pub model_short: String,
    pub tier: TaskTier,
    pub reason: String,
}

impl RouteDecision {
    pub fn badge(&self, tokens: usize) -> String {
        format!("{} {} · ~{} token", self.tier.glyph(), self.model_short, format_count(tokens))
    }
}

/// Định dạng số kiểu `1,450` gọn dễ đọc trên badge.
pub fn format_count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

/// Ước tính token cho văn bản tiếng Việt / tự nhiên (`chars / 3.0`).
pub fn estimate_text_tokens(text: &str) -> usize {
    let chars = text.chars().count();
    ((chars as f64) / 3.0).ceil() as usize
}

/// Ước tính token cho mã JSON / HTML (`chars / 3.6`).
pub fn estimate_code_tokens(text: &str) -> usize {
    let chars = text.chars().count();
    ((chars as f64) / 3.6).ceil() as usize
}

/// Ước tính tổng token cho 1 lượt gửi ở ô chat Trợ lý AI.
#[allow(clippy::too_many_arguments)]
pub fn estimate_turn_tokens(
    prompt: &str,
    skills_bytes: usize,
    attached_images: usize,
    attached_doc_chars: usize,
    selected_slides_html_chars: usize,
    history_chars: usize,
    threshold: usize,
) -> TokenEstimate {
    let system = 780; // system_prompt.txt + danh mục skill rút gọn
    let p_tok = estimate_text_tokens(prompt);
    let ctx_tok = ((selected_slides_html_chars as f64) / 3.6).ceil() as usize
        + ((attached_doc_chars as f64) / 3.0).ceil() as usize
        + ((history_chars as f64) / 3.2).ceil() as usize;
    let skill_tok = ((skills_bytes as f64) / 3.2).ceil() as usize;
    let img_tok = attached_images.saturating_mul(TOKENS_PER_IMAGE);
    let total = system + p_tok + ctx_tok + skill_tok + img_tok;
    let thr = threshold.clamp(MIN_CONFIRM_THRESHOLD, MAX_CONFIRM_THRESHOLD);
    TokenEstimate {
        system,
        prompt: p_tok,
        context: ctx_tok,
        skills: skill_tok,
        images: img_tok,
        total,
        threshold: thr,
        exceeds_threshold: total > thr,
    }
}

/// Phân loại độ phức tạp tác vụ từ prompt + kỹ năng đã chọn + số slide/file.
pub fn classify_task(prompt: &str, picked_skills: &[String], page_count: usize, file_count: usize) -> TaskTier {
    let lo = prompt.trim().to_lowercase();
    let design_skills = [
        "thiet-ke",
        "dan-y",
        "lam-slide-dep",
        "ve-bieu-do",
        "slide-dau-tu",
        "bao-cao-dieu-hanh",
        "bai-giang",
        "su-kien",
        "ho-so-nang-luc",
        "case-study",
    ];
    let has_design_skill = picked_skills.iter().any(|s| design_skills.iter().any(|k| s.contains(k)));
    let is_design = has_design_skill
        || page_count >= 4
        || file_count >= 2
        || [
            "tạo bài",
            "tao bai",
            "làm bài",
            "lam bai",
            "làm mới",
            "bộ slide mới",
            "thiết kế lại",
            "thiet ke lai",
            "làm đẹp lại toàn bộ",
            "đổi giao diện",
            "biểu đồ",
            "bieu do",
            "sơ đồ",
            "infographic",
            "10 slide",
            "15 slide",
            "20 slide",
            "pitch deck",
        ]
        .iter()
        .any(|k| lo.contains(k));
    if is_design {
        return TaskTier::Design;
    }

    let is_fast = page_count <= 1
        && file_count == 0
        && lo.chars().count() <= 220
        && [
            "chính tả",
            "chinh ta",
            "lỗi chính tả",
            "sửa chữ",
            "đổi chữ",
            "đổi tên",
            "viết lại tiêu đề",
            "rút gọn",
            "rut gon",
            "ngắn gọn",
            "viết ghi chú",
            "ghi chu",
            "tóm tắt",
            "tom tat",
            "dịch",
            "spell",
            "kiểm tra nhanh",
            "xóa slide",
            "xoá slide",
            "chuyển slide",
            "căn giữa",
            "đổi màu",
        ]
        .iter()
        .any(|k| lo.contains(k));
    if is_fast {
        return TaskTier::Fast;
    }

    TaskTier::Balanced
}

/// Rút gọn tên model cho badge gọn cạnh nút Gửi.
pub fn short_model_name(provider: &str, model: Option<&str>) -> String {
    let raw = model.map(str::trim).filter(|m| !m.is_empty());
    let Some(m) = raw else {
        return match provider {
            "gemini" => "Gemini Flash".into(),
            "openai" => "GPT mini".into(),
            "anthropic" => "Claude Sonnet".into(),
            "claude" => "Claude".into(),
            "codex" => "ChatGPT".into(),
            "ollama" => "Ollama".into(),
            other => other.into(),
        };
    };
    let clean = m.trim_start_matches("models/");
    let lo = clean.to_ascii_lowercase();
    if lo.contains("flash-lite") {
        return "Flash Lite".into();
    }
    if lo.contains("flash") {
        return "Flash".into();
    }
    if lo.contains("gemini") && lo.contains("pro") {
        return "Gemini Pro".into();
    }
    if lo.contains("haiku") {
        return "Haiku".into();
    }
    if lo.contains("opus") {
        return "Opus".into();
    }
    if lo.contains("sonnet") {
        return "Sonnet".into();
    }
    if lo.contains("gpt-4.1-mini") || lo.contains("4o-mini") || lo.contains("mini") {
        return "Mini".into();
    }
    if lo.contains("gpt-4.1") {
        return "GPT-4.1".into();
    }
    if lo.contains("gpt-4o") {
        return "GPT-4o".into();
    }
    let last = clean.rsplit('/').next().unwrap_or(clean);
    last.chars().take(18).collect()
}

fn is_usable(a: &CandidateAccount, prefs: &RouterPrefs) -> bool {
    if !a.logged_in {
        return false;
    }
    if a.provider == "ollama" && (prefs.low_spec_mode || !a.has_custom_base) {
        return false;
    }
    true
}

/// Chọn model phù hợp nhất trong cùng họ tài khoản từ danh sách `available_models` thực tế.
fn pick_family_model(a: &CandidateAccount, tier: TaskTier) -> Option<String> {
    if a.provider == "claude" {
        return Some(
            match tier {
                TaskTier::Fast => "haiku",
                TaskTier::Balanced => "sonnet",
                TaskTier::Design => "opus",
            }
            .to_string(),
        );
    }
    if a.available_models.is_empty() {
        return a.model.clone().filter(|m| !m.trim().is_empty());
    }
    let pick_matching = |pats: &[&str], avoid: &[&str]| -> Option<String> {
        a.available_models
            .iter()
            .filter(|id| {
                let lo = id.to_ascii_lowercase();
                !lo.contains("embed") && !lo.contains("tts") && !lo.contains("image") && !lo.contains("audio") && !lo.contains("live")
                    && avoid.iter().all(|av| !lo.contains(av))
                    && pats.iter().any(|p| lo.contains(p))
            })
            .max()
            .cloned()
    };
    match a.provider.as_str() {
        "gemini" => match tier {
            TaskTier::Fast => pick_matching(&["flash-lite", "flash"], &["pro", "exp"])
                .or_else(|| pick_matching(&["flash"], &["pro"])),
            TaskTier::Balanced => pick_matching(&["flash-latest", "2.5-flash", "flash"], &["lite", "exp"])
                .or_else(|| pick_matching(&["flash"], &[])),
            TaskTier::Design => pick_matching(&["pro-latest", "2.5-pro", "pro"], &["lite", "exp"])
                .or_else(|| pick_matching(&["pro"], &[]))
                .or_else(|| pick_matching(&["flash"], &["lite"])),
        },
        "openai" => match tier {
            TaskTier::Fast => pick_matching(&["nano", "mini", "flash", "haiku"], &[]),
            TaskTier::Balanced => pick_matching(&["4.1-mini", "4o-mini", "mini"], &[]),
            TaskTier::Design => pick_matching(&["gpt-5", "gpt-4.1", "gpt-4o", "sonnet", "claude", "o3"], &["mini", "nano"]),
        },
        "anthropic" => match tier {
            TaskTier::Fast => pick_matching(&["haiku"], &[]),
            TaskTier::Balanced => pick_matching(&["sonnet"], &[]),
            TaskTier::Design => pick_matching(&["opus"], &[]).or_else(|| pick_matching(&["sonnet"], &[])),
        },
        _ => a.model.clone().filter(|m| !m.trim().is_empty()),
    }
    .or_else(|| a.model.clone().filter(|m| !m.trim().is_empty()))
}

fn find_slot<'a>(slot: Option<&str>, accounts: &'a [CandidateAccount], prefs: &RouterPrefs) -> Option<(&'a CandidateAccount, Option<String>)> {
    let raw = slot?.trim();
    if raw.is_empty() {
        return None;
    }
    let (acc_id, model_opt) = match raw.split_once("::") {
        Some((id, m)) => (id.trim(), (!m.trim().is_empty()).then(|| m.trim().to_string())),
        None => (raw, None),
    };
    let acc = accounts.iter().find(|a| a.id == acc_id && is_usable(a, prefs))?;
    Some((acc, model_opt))
}

/// Quyết định tài khoản + model tối ưu cho 1 lượt gửi.
pub fn resolve_route(
    tier: TaskTier,
    accounts: &[CandidateAccount],
    prefs: &RouterPrefs,
    selected_account_id: Option<&str>,
) -> Option<RouteDecision> {
    let build = |acc: &CandidateAccount, model: Option<String>, reason: &str| {
        let short = short_model_name(&acc.provider, model.as_deref().or(acc.model.as_deref()));
        RouteDecision {
            account_id: acc.id.clone(),
            account_label: acc.label.clone(),
            provider: acc.provider.clone(),
            model_override: model,
            model_short: short,
            tier,
            reason: reason.to_string(),
        }
    };

    // Nếu người dùng tắt tự định tuyến → giữ nguyên tài khoản đang chọn ở dropdown
    if !prefs.auto_route {
        let acc = selected_account_id
            .and_then(|id| accounts.iter().find(|a| a.id == id && is_usable(a, prefs)))
            .or_else(|| accounts.iter().find(|a| is_usable(a, prefs)))?;
        return Some(build(acc, acc.model.clone(), "Đang dùng tài khoản chọn tay"));
    }

    // 1. Ưu tiên 2 slot thủ công (`aiSlotFast` / `aiSlotStrong`)
    let slot_raw = match tier {
        TaskTier::Fast => prefs.slot_fast.as_deref(),
        TaskTier::Design => prefs.slot_strong.as_deref(),
        TaskTier::Balanced => None,
    };
    if let Some((acc, slot_model)) = find_slot(slot_raw, accounts, prefs) {
        let model = slot_model.or_else(|| pick_family_model(acc, tier));
        let lbl = if tier == TaskTier::Fast { "Slot Nhanh/Rẻ" } else { "Slot Mạnh" };
        return Some(build(acc, model, lbl));
    }

    // 2. Chọn tài khoản tốt nhất/rẻ nhất trong các tài khoản đã sẵn sàng
    let chosen = match tier {
        TaskTier::Fast => {
            let rank = |p: &str| match p {
                "gemini" => 0,
                "openai" => 1,
                "anthropic" => 2,
                "claude" => 3,
                "codex" => 4,
                "ollama" => 5,
                _ => 6,
            };
            accounts.iter().filter(|a| is_usable(a, prefs)).min_by_key(|a| rank(&a.provider))
        }
        TaskTier::Design => {
            let rank = |p: &str| match p {
                "claude" => 0,
                "anthropic" => 1,
                "gemini" => 2,
                "openai" => 3,
                "codex" => 4,
                "ollama" => 5,
                _ => 6,
            };
            // Nếu user đã đặt tay tài khoản và nó thuộc nhóm mạnh/REST, ưu tiên dùng đúng họ đó
            selected_account_id
                .and_then(|id| accounts.iter().find(|a| a.id == id && is_usable(a, prefs)))
                .or_else(|| accounts.iter().filter(|a| is_usable(a, prefs)).min_by_key(|a| rank(&a.provider)))
        }
        TaskTier::Balanced => selected_account_id
            .and_then(|id| accounts.iter().find(|a| a.id == id && is_usable(a, prefs)))
            .or_else(|| {
                let rank = |p: &str| match p {
                    "gemini" => 0,
                    "openai" => 1,
                    "anthropic" => 2,
                    "claude" => 3,
                    "codex" => 4,
                    "ollama" => 5,
                    _ => 6,
                };
                accounts.iter().filter(|a| is_usable(a, prefs)).min_by_key(|a| rank(&a.provider))
            }),
    }?;

    // 3. Tự phân tầng model trong cùng họ từ danh sách model thực tế của API Key
    let fam_model = pick_family_model(chosen, tier);
    let reason = match tier {
        TaskTier::Fast => "Tự chọn nhanh/rẻ",
        TaskTier::Balanced => "Tự chọn cân bằng",
        TaskTier::Design => "Tự chọn mạnh cho thiết kế",
    };
    Some(build(chosen, fam_model, reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(id: &str, provider: &str, logged_in: bool, models: &[&str]) -> CandidateAccount {
        CandidateAccount {
            id: id.into(),
            provider: provider.into(),
            label: id.into(),
            model: None,
            has_custom_base: provider != "ollama",
            logged_in,
            available_models: models.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn phan_tang_tac_vu_va_token_estimator() {
        assert_eq!(classify_task("Rà soát chính tả trang này", &[], 1, 0), TaskTier::Fast);
        assert_eq!(classify_task("Tạo bài trình bày 10 slide về AI", &[], 0, 0), TaskTier::Design);
        assert_eq!(classify_task("Sửa lại đoạn mở đầu cho hay hơn", &[], 1, 0), TaskTier::Balanced);
        assert_eq!(classify_task("Chỉnh trang này", &["thiet-ke".into()], 1, 0), TaskTier::Design);

        let est = estimate_turn_tokens("Xin chào Việt Nam", 0, 2, 0, 3600, 0, 8000);
        assert_eq!(est.images, 1700);
        assert!(!est.exceeds_threshold);

        let big = estimate_turn_tokens("a", 0, 10, 0, 0, 0, 8000);
        assert!(big.exceeds_threshold);
        assert_eq!(format_count(12_345), "12,345");
    }

    #[test]
    fn uu_tien_slot_thu_cong_va_cung_ho_model_thuc_te() {
        let list = vec![
            acc("gemini", "gemini", true, &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.5-flash-lite"]),
            acc("openai", "openai", true, &["gpt-4.1-mini", "gpt-4.1"]),
            acc("ollama", "ollama", true, &["qwen2.5:7b"]),
        ];
        let mut prefs = RouterPrefs::default();
        // Fast tự chọn Gemini flash-lite từ list thực tế
        let fast = resolve_route(TaskTier::Fast, &list, &prefs, Some("openai")).unwrap();
        assert_eq!(fast.account_id, "gemini");
        assert_eq!(fast.model_override.as_deref(), Some("gemini-2.5-flash-lite"));

        // Design trên tài khoản OpenAI đang chọn → tự chọn gpt-4.1 (không lấy mini)
        let des = resolve_route(TaskTier::Design, &list, &prefs, Some("openai")).unwrap();
        assert_eq!(des.account_id, "openai");
        assert_eq!(des.model_override.as_deref(), Some("gpt-4.1"));

        // Slot thủ công thắng auto
        prefs.slot_fast = Some("openai::gpt-4.1-mini".into());
        let fast2 = resolve_route(TaskTier::Fast, &list, &prefs, Some("gemini")).unwrap();
        assert_eq!(fast2.account_id, "openai");
        assert_eq!(fast2.model_override.as_deref(), Some("gpt-4.1-mini"));

        // low_spec_mode bỏ qua ollama kể cả khi là slot
        prefs.low_spec_mode = true;
        prefs.slot_fast = Some("ollama".into());
        let fast3 = resolve_route(TaskTier::Fast, &list, &prefs, None).unwrap();
        assert_ne!(fast3.account_id, "ollama");
    }

    #[test]
    fn badge_gon_dep() {
        let d = RouteDecision {
            account_id: "gemini".into(),
            account_label: "Gemini".into(),
            provider: "gemini".into(),
            model_override: Some("gemini-2.5-flash".into()),
            model_short: short_model_name("gemini", Some("gemini-2.5-flash")),
            tier: TaskTier::Fast,
            reason: "Tự chọn nhanh/rẻ".into(),
        };
        assert_eq!(d.badge(1450), "⚡ Flash · ~1,450 token");
    }
}
