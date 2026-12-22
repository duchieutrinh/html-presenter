//! Hộp thoại Rà soát chính tả & Duyệt thay đổi (Diff/Staging Mode).
//! Tầng 0: quét offline thuần Rust (0 token, chạy tức thì trên máy yếu hoặc khi chưa đăng nhập AI).
//! Tầng 1: gửi 1 batch JSON gọn (`Title` + `Body` + `Notes`, bỏ HTML/CSS/SVG/comment) khi người dùng bấm nút.
//! Mọi thay đổi được tick duyệt mới áp dụng, bọc trong 1 `Turn` để hoàn tác 1 chạm.

use super::style::*;
use crate::app::{App, Msg};
use ai::spell::ReviewDepth;
use ai::CancellationToken;
use edit::spell::{SlideText, TextIssue, TextScope};
use iced::widget::{button, checkbox, column, container, mouse_area, pick_list, row, scrollable, stack, text, text_input, Row, Space};
use iced::{Alignment, Border, Color, Element, Length};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
struct AccOpt {
    id: String,
    label: String,
}
impl std::fmt::Display for AccOpt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
pub enum SpellMsg {
    Open,
    Close,
    PickAccount(String),
    ToggleScope(bool),
    SetDepth(ReviewDepth),
    TogglePicker,
    RangeInput(String),
    ApplyRange,
    SlideDragStart(usize),
    SlideDragEnter(usize),
    SelectPreset(&'static str),
    SelectAllSlides,
    SelectOnlyCurrent,
    RunOffline,
    RunAi,
    CancelAi,
    AiDone(Result<(Vec<TextIssue>, String), String>),
    Toggle(usize, bool),
    JumpToSlide(usize),
    SelectFixable,
    SelectNone,
    Apply,
    UndoLast,
}

#[derive(Default)]
pub struct SpellState {
    pub open: bool,
    pub running_ai: bool,
    pub ai_started: Option<Instant>,
    pub ai_last_sec: u64,
    pub ai_account_id: Option<String>,
    pub ai_running_label: String,
    pub ai_running_est: usize,
    pub ai_running_count: usize,
    pub ai_running_depth: ReviewDepth,
    pub status: String,
    pub error: Option<String>,
    pub deck_key: String,
    pub slides: Vec<SlideText>,
    pub hashes: HashMap<usize, String>,
    pub stale_slides: HashSet<usize>,
    pub issues: Vec<TextIssue>,
    pub checked: Vec<bool>,
    pub est_tokens: usize,
    pub saved_pct: usize,
    pub only_current: bool,
    pub selected_slides: BTreeSet<usize>,
    pub last_pick_anchor: Option<usize>,
    pub drag_pick: Option<(usize, bool)>,
    pub range_text: String,
    pub show_picker: bool,
    pub depth: ReviewDepth,
    pub ai_ran: bool,
    pub last_undo: Option<String>,
    pub cancel: Option<CancellationToken>,
}

impl SpellState {
    pub fn reset_results(&mut self, deck_key: String, slides: Vec<SlideText>, issues: Vec<TextIssue>) {
        self.deck_key = deck_key;
        self.hashes = slides.iter().map(|s| (s.slide, s.hash.clone())).collect();
        self.stale_slides.clear();
        self.est_tokens = ai::spell::estimate_review_tokens_depth(&slides, self.depth);
        self.saved_pct = ai::spell::saved_percent(&slides);
        let max_s = slides.len();
        self.selected_slides.retain(|&n| n >= 1 && n <= max_s);
        self.range_text = format_range(&self.selected_slides);
        self.slides = slides;
        self.checked = issues.iter().map(|i| i.replace.is_some()).collect();
        self.issues = issues;
    }

    pub fn merge_ai_issues(&mut self, extra: Vec<TextIssue>) {
        for it in extra {
            let dup = self.issues.iter().any(|x| x.slide == it.slide && x.block_id == it.block_id && x.find == it.find && x.replace == it.replace);
            if !dup {
                let tick = it.replace.is_some() && !self.stale_slides.contains(&it.slide);
                self.issues.push(it);
                self.checked.push(tick);
            }
        }
        self.issues.sort_by_key(|i| (i.slide, scope_rank(i.scope)));
        self.checked = self.issues.iter().map(|i| i.replace.is_some() && !self.stale_slides.contains(&i.slide)).collect();
    }

    pub fn selected_count(&self) -> usize {
        self.issues
            .iter()
            .zip(self.checked.iter())
            .filter(|(i, &c)| c && i.replace.is_some() && !self.stale_slides.contains(&i.slide))
            .count()
    }

    pub fn fixable_count(&self) -> usize {
        self.issues.iter().filter(|i| i.replace.is_some() && !self.stale_slides.contains(&i.slide)).count()
    }

    fn to_cache(&self) -> ai::spell::SpellCache {
        ai::spell::SpellCache {
            deck_key: self.deck_key.clone(),
            scanned_at_ms: ai::util::now_ms() as i64,
            hashes: self.hashes.clone(),
            issues: self.issues.clone(),
            checked: self.checked.clone(),
            status: strip_saved_prefix(&self.status).to_string(),
            ai_ran: self.ai_ran,
            est_tokens: self.est_tokens,
            saved_pct: self.saved_pct,
        }
    }
}

/// Gỡ tiền tố `"Kết quả đã lưu · "` bị lặp khi mở/lưu cache nhiều lần.
fn strip_saved_prefix(mut s: &str) -> &str {
    while let Some(rest) = s.strip_prefix("Kết quả đã lưu · ") {
        s = rest;
    }
    s
}

fn persist_cache(a: &App) {
    if !a.spell.deck_key.is_empty() {
        a.ai.svc.save_spell_cache(&a.spell.to_cache());
    }
}

fn load_or_scan(a: &mut App) {
    let Ok((cur_key, live_slides)) = a.ai.svc.current_deck_slides() else {
        run_offline_into(a);
        return;
    };
    let live_hashes: HashMap<usize, String> = live_slides.iter().map(|s| (s.slide, s.hash.clone())).collect();
    let live_est = ai::spell::estimate_review_tokens(&live_slides);
    let live_saved = ai::spell::saved_percent(&live_slides);

    let cached = if a.spell.deck_key == cur_key && (!a.spell.issues.is_empty() || a.spell.ai_ran) {
        Some(a.spell.to_cache())
    } else {
        a.ai.svc.load_spell_cache()
    };

    if let Some(c) = cached {
        let mut stale = HashSet::new();
        for it in &c.issues {
            match (c.hashes.get(&it.slide), live_hashes.get(&it.slide)) {
                (Some(old_h), Some(new_h)) if old_h == new_h => {}
                _ => {
                    stale.insert(it.slide);
                }
            }
        }
        let checked: Vec<bool> = c
            .issues
            .iter()
            .enumerate()
            .map(|(i, it)| !stale.contains(&it.slide) && it.replace.is_some() && c.checked.get(i).copied().unwrap_or(false))
            .collect();
        a.spell.deck_key = cur_key;
        a.spell.slides = live_slides;
        a.spell.hashes = c.hashes;
        a.spell.stale_slides = stale.clone();
        a.spell.issues = c.issues;
        a.spell.checked = checked;
        a.spell.ai_ran = c.ai_ran;
        a.spell.est_tokens = live_est;
        a.spell.saved_pct = live_saved;
        let clean_status = strip_saved_prefix(&c.status);
        a.spell.status = if !stale.is_empty() {
            format!(
                "Đã nạp lại kết quả lần quét trước ({} slide đã chỉnh sửa được làm mờ). Bấm Kiểm nhanh hoặc Phân tích sâu để cập nhật.",
                stale.len()
            )
        } else if !clean_status.is_empty() {
            format!("Kết quả đã lưu · {clean_status}")
        } else {
            format!("Đã nạp lại {} mục từ lần quét trước.", a.spell.issues.len())
        };
    } else {
        run_offline_into(a);
    }
}

fn scope_rank(s: TextScope) -> u8 {
    match s {
        TextScope::Title => 0,
        TextScope::Body => 1,
        TextScope::Notes => 2,
    }
}

fn scope_badge(s: TextScope) -> (&'static str, Color, Color) {
    let p = pal();
    match s {
        TextScope::Title => ("Tiêu đề", p.acc, p.acc_soft),
        TextScope::Body => ("Nội dung", p.blue, p.blue_soft),
        TextScope::Notes => ("Ghi chú", p.ok, p.ok_bg),
    }
}

fn format_range(nums: &BTreeSet<usize>) -> String {
    if nums.is_empty() {
        return String::new();
    }
    let v: Vec<usize> = nums.iter().copied().collect();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        if start == end {
            parts.push(start.to_string());
        } else {
            parts.push(format!("{start}-{end}"));
        }
        i += 1;
    }
    parts.join(", ")
}

fn target_slides(sp: &SpellState, cur_idx: usize) -> Vec<SlideText> {
    if sp.only_current {
        let target = cur_idx + 1;
        sp.slides.iter().filter(|s| s.slide == target).cloned().collect()
    } else if !sp.selected_slides.is_empty() {
        sp.slides.iter().filter(|s| sp.selected_slides.contains(&s.slide)).cloned().collect()
    } else {
        sp.slides.clone()
    }
}

fn kind_badge(k: &str) -> (&'static str, Color, Color) {
    let p = pal();
    match k {
        "logic" => ("Logic bài", p.acc, p.acc_soft),
        "placeholder" => ("Chữ mẫu", p.muted, p.surface2),
        "spacing" => ("Khoảng trắng", p.muted, p.surface2),
        "punctuation" => ("Dấu câu", p.muted, p.surface2),
        "duplicate" => ("Lặp từ", p.muted, p.surface2),
        "missing_notes" => ("Thiếu ghi chú", p.muted, p.surface2),
        "consistency" => ("Lệch số liệu", p.blue, p.blue_soft),
        "spell" => ("Chính tả", p.muted, p.surface2),
        "grammar" => ("Ngữ pháp", p.muted, p.surface2),
        _ => ("Gợi ý", p.muted, p.surface2),
    }
}

fn best_account_id(a: &App) -> Option<String> {
    if let Some(id) = a.spell.ai_account_id.as_deref().filter(|s| !s.is_empty()) {
        if a.ai.accounts.iter().any(|x| x["id"].as_str() == Some(id) && x["status"]["loggedIn"].as_bool().unwrap_or(false)) {
            return Some(id.to_string());
        }
    }
    if !a.ai.account.is_empty()
        && a.ai.accounts.iter().any(|x| x["id"].as_str() == Some(a.ai.account.as_str()) && x["status"]["loggedIn"].as_bool().unwrap_or(false))
    {
        return Some(a.ai.account.clone());
    }
    let rank = |p: &str| match p {
        "gemini" => 0,
        "openai" => 1,
        "anthropic" => 2,
        "claude" | "codex" => 3,
        "ollama" => 4,
        _ => 5,
    };
    let mut cands: Vec<(u8, String)> = a
        .ai
        .accounts
        .iter()
        .filter(|x| x["status"]["loggedIn"].as_bool().unwrap_or(false))
        .filter_map(|x| Some((rank(x["provider"].as_str().unwrap_or("")), x["id"].as_str()?.to_string())))
        .collect();
    cands.sort_by_key(|(r, _)| *r);
    cands.into_iter().next().map(|(_, id)| id)
}

fn account_label(a: &App, id: &str) -> String {
    if let Some(x) = a.ai.accounts.iter().find(|x| x["id"].as_str() == Some(id)) {
        let lbl = x["label"].as_str().unwrap_or(id);
        let model = x["model"].as_str().filter(|s| !s.is_empty());
        return match model {
            Some(m) => format!("{lbl} · {m}"),
            None => lbl.to_string(),
        };
    }
    id.to_string()
}

pub fn tick_status(a: &mut App) {
    if !a.spell.running_ai {
        return;
    }
    if let Some(started) = a.spell.ai_started {
        let secs = started.elapsed().as_secs();
        if secs != a.spell.ai_last_sec {
            a.spell.ai_last_sec = secs;
            let mode = match a.spell.ai_running_depth {
                ReviewDepth::Spell => "kiểm nhanh chính tả",
                ReviewDepth::DeepLogic => "phân tích sâu logic bài",
            };
            a.spell.status = format!(
                "Đang {mode} bằng {}… {secs}s / tối đa {}s (~{} token, {} slide)",
                a.spell.ai_running_label,
                ai::spell::REQUEST_TIMEOUT_SECS,
                a.spell.ai_running_est,
                a.spell.ai_running_count
            );
        }
    }
}

pub fn update(a: &mut App, msg: SpellMsg) -> iced::Task<Msg> {
    match msg {
        SpellMsg::Open => {
            if a.deck.is_none() {
                a.toast("Mở một bộ slide trước khi rà soát.");
                return iced::Task::none();
            }
            a.menu = None;
            a.spell.open = true;
            a.spell.error = None;
            if a.spell.ai_account_id.is_none() {
                a.spell.ai_account_id = best_account_id(a);
            }
            if !a.spell.running_ai {
                load_or_scan(a);
            }
            // Đồng bộ nhanh danh sách slide người dùng đang Ctrl+Click ở cột thumbnail
            if !a.multi_slides.is_empty() {
                let max_s = a.spell.slides.len();
                a.spell.only_current = false;
                a.spell.selected_slides = a.multi_slides.iter().map(|i| i + 1).filter(|&n| n >= 1 && n <= max_s).collect();
                a.spell.range_text = format_range(&a.spell.selected_slides);
            }
            a.sync()
        }
        SpellMsg::Close => {
            a.spell.open = false;
            a.spell.drag_pick = None;
            a.sync()
        }
        SpellMsg::JumpToSlide(slide_num) => {
            a.spell.open = false;
            let idx = slide_num.saturating_sub(1);
            if a.page != crate::app::Page::Edit {
                a.idx = idx;
                return a.update(Msg::EditOpen);
            }
            a.update(Msg::Select(idx))
        }
        SpellMsg::PickAccount(id) => {
            a.spell.ai_account_id = Some(id);
            iced::Task::none()
        }
        SpellMsg::ToggleScope(only_cur) => {
            a.spell.only_current = only_cur;
            a.spell.selected_slides.clear();
            a.spell.range_text.clear();
            a.spell.show_picker = false;
            iced::Task::none()
        }
        SpellMsg::SetDepth(depth) => {
            a.spell.depth = depth;
            a.spell.est_tokens = ai::spell::estimate_review_tokens_depth(&a.spell.slides, depth);
            iced::Task::none()
        }
        SpellMsg::TogglePicker => {
            a.spell.show_picker = !a.spell.show_picker;
            if a.spell.show_picker {
                a.spell.only_current = false;
                a.spell.range_text = format_range(&a.spell.selected_slides);
            }
            iced::Task::none()
        }
        SpellMsg::RangeInput(s) => {
            a.spell.range_text = s;
            iced::Task::none()
        }
        SpellMsg::ApplyRange => {
            let total = a.spell.slides.len();
            let parsed = ai::spell::parse_slide_selection(&a.spell.range_text, total);
            if parsed.is_empty() {
                a.toast(format!("Chưa nhập dải slide hợp lệ (1-{total}, vd: 1-5, 13, 19)."));
            } else {
                a.spell.only_current = false;
                a.spell.selected_slides = parsed.into_iter().collect();
                a.spell.range_text = format_range(&a.spell.selected_slides);
            }
            iced::Task::none()
        }
        SpellMsg::SlideDragStart(num) => {
            a.spell.only_current = false;
            if a.shift {
                if let Some(anc) = a.spell.last_pick_anchor {
                    let (lo, hi) = if anc <= num { (anc, num) } else { (num, anc) };
                    for k in lo..=hi {
                        a.spell.selected_slides.insert(k);
                    }
                    a.spell.drag_pick = None;
                    a.spell.range_text = format_range(&a.spell.selected_slides);
                    return iced::Task::none();
                }
            }
            let new_on = !a.spell.selected_slides.contains(&num);
            if new_on {
                a.spell.selected_slides.insert(num);
            } else {
                a.spell.selected_slides.remove(&num);
            }
            a.spell.last_pick_anchor = Some(num);
            a.spell.drag_pick = Some((num, new_on));
            a.spell.range_text = format_range(&a.spell.selected_slides);
            iced::Task::none()
        }
        SpellMsg::SlideDragEnter(num) => {
            if let Some((start, on)) = a.spell.drag_pick {
                let (lo, hi) = if start <= num { (start, num) } else { (num, start) };
                for k in lo..=hi {
                    if on {
                        a.spell.selected_slides.insert(k);
                    } else {
                        a.spell.selected_slides.remove(&k);
                    }
                }
                a.spell.last_pick_anchor = Some(num);
                a.spell.range_text = format_range(&a.spell.selected_slides);
            }
            iced::Task::none()
        }
        SpellMsg::SelectPreset(preset) => {
            let total = a.spell.slides.len();
            a.spell.only_current = false;
            a.spell.selected_slides.clear();
            match preset {
                "first5" => {
                    for n in 1..=total.min(5) {
                        a.spell.selected_slides.insert(n);
                    }
                }
                "first10" => {
                    for n in 1..=total.min(10) {
                        a.spell.selected_slides.insert(n);
                    }
                }
                "last5" => {
                    let start = total.saturating_sub(4).max(1);
                    for n in start..=total {
                        a.spell.selected_slides.insert(n);
                    }
                }
                "clear" => {}
                _ => {}
            }
            a.spell.range_text = format_range(&a.spell.selected_slides);
            iced::Task::none()
        }
        SpellMsg::SelectAllSlides => {
            a.spell.only_current = false;
            a.spell.selected_slides = a.spell.slides.iter().map(|s| s.slide).collect();
            a.spell.range_text = format_range(&a.spell.selected_slides);
            iced::Task::none()
        }
        SpellMsg::SelectOnlyCurrent => {
            let cur = a.idx + 1;
            a.spell.only_current = false;
            a.spell.selected_slides.clear();
            if cur >= 1 && cur <= a.spell.slides.len() {
                a.spell.selected_slides.insert(cur);
            }
            a.spell.range_text = format_range(&a.spell.selected_slides);
            iced::Task::none()
        }
        SpellMsg::RunOffline => {
            a.spell.error = None;
            a.spell.ai_ran = false;
            run_offline_into(a);
            iced::Task::none()
        }
        SpellMsg::RunAi => {
            if a.spell.running_ai {
                return iced::Task::none();
            }
            if a.spell.slides.is_empty() {
                run_offline_into(a);
            }
            let slides = target_slides(&a.spell, a.idx);
            if slides.is_empty() {
                a.toast("Chưa chọn slide nào để phân tích.");
                return iced::Task::none();
            }
            let depth = a.spell.depth;
            let scope_est = ai::spell::estimate_review_tokens_depth(&slides, depth);
            let acc_id = best_account_id(a);
            let used_label = acc_id.as_deref().map(|id| account_label(a, id)).unwrap_or_else(|| "AI sẵn sàng".into());
            let cancel = CancellationToken::new();
            a.spell.cancel = Some(cancel.clone());
            a.spell.running_ai = true;
            a.spell.ai_started = Some(Instant::now());
            a.spell.ai_last_sec = 0;
            a.spell.ai_running_label = used_label.clone();
            a.spell.ai_running_est = scope_est;
            a.spell.ai_running_count = slides.len();
            a.spell.ai_running_depth = depth;
            a.spell.error = None;
            let mode = match depth {
                ReviewDepth::Spell => "kiểm nhanh chính tả",
                ReviewDepth::DeepLogic => "phân tích sâu logic bài",
            };
            a.spell.status = format!(
                "Đang {mode} bằng {used_label}… 0s / tối đa {}s (~{scope_est} token, {} slide)",
                ai::spell::REQUEST_TIMEOUT_SECS,
                slides.len()
            );
            let svc = a.ai.svc.clone();
            iced::Task::perform(
                async move { svc.review_ai(acc_id.as_deref(), slides, depth, cancel).await },
                |r| Msg::Spell(SpellMsg::AiDone(r)),
            )
        }
        SpellMsg::CancelAi => {
            if let Some(c) = a.spell.cancel.take() {
                c.cancel();
            }
            a.spell.running_ai = false;
            a.spell.ai_started = None;
            a.spell.status = "Đã dừng phân tích AI.".into();
            iced::Task::none()
        }
        SpellMsg::AiDone(res) => {
            let elapsed = a.spell.ai_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            a.spell.cancel = None;
            a.spell.running_ai = false;
            a.spell.ai_started = None;
            match res {
                Ok((list, used_model)) => {
                    let added = list.len();
                    a.spell.ai_ran = true;
                    a.spell.merge_ai_issues(list);
                    let mode_lbl = match a.spell.ai_running_depth {
                        ReviewDepth::Spell => "chính tả",
                        ReviewDepth::DeepLogic => "chính tả & logic bài",
                    };
                    a.spell.status = if added == 0 {
                        format!("{used_model} ({elapsed}s · {mode_lbl}): không phát hiện thêm điểm cần sửa nào.")
                    } else {
                        format!("{used_model} ({elapsed}s · {mode_lbl}): đề xuất thêm {added} điểm cần xem lại.")
                    };
                    persist_cache(a);
                }
                Err(e) => {
                    a.spell.error = Some(e);
                    a.spell.status = format!("Phân tích AI dừng sau {elapsed}s. Giữ nguyên kết quả trước đó.");
                }
            }
            iced::Task::none()
        }
        SpellMsg::Toggle(i, on) => {
            let stale = a.spell.issues.get(i).is_some_and(|it| a.spell.stale_slides.contains(&it.slide));
            if !stale {
                if let Some(c) = a.spell.checked.get_mut(i) {
                    *c = on;
                }
                persist_cache(a);
            }
            iced::Task::none()
        }
        SpellMsg::SelectFixable => {
            a.spell.checked = a
                .spell
                .issues
                .iter()
                .map(|i| i.replace.is_some() && !a.spell.stale_slides.contains(&i.slide))
                .collect();
            persist_cache(a);
            iced::Task::none()
        }
        SpellMsg::SelectNone => {
            a.spell.checked.fill(false);
            persist_cache(a);
            iced::Task::none()
        }
        SpellMsg::Apply => {
            let patches: Vec<(usize, edit::spell::TextPatch)> = a
                .spell
                .issues
                .iter()
                .zip(a.spell.checked.iter())
                .filter_map(|(it, &c)| {
                    if !c || a.spell.stale_slides.contains(&it.slide) {
                        return None;
                    }
                    let rep = it.replace.clone()?;
                    Some((it.slide, edit::spell::TextPatch { block_id: it.block_id.clone(), find: it.find.clone(), replace: rep }))
                })
                .collect();
            if patches.is_empty() {
                a.toast("Chưa chọn mục nào có thể sửa tự động.");
                return iced::Task::none();
            }
            match a.ai.svc.apply_review_patches(&patches, &a.spell.hashes) {
                Ok((rep, undo_id)) => {
                    if rep.applied > 0 {
                        a.spell.last_undo = Some(undo_id);
                    }
                    let mut msg = format!("Đã sửa {} lỗi ở {} slide.", rep.applied, rep.changed_slides.len());
                    if !rep.skipped.is_empty() {
                        msg.push_str(&format!(" Bỏ qua {} mục.", rep.skipped.len()));
                    }
                    a.toast(msg);
                    a.spell.error = (!rep.skipped.is_empty()).then(|| rep.skipped.join("\n"));
                    // Quét lại offline để danh sách phản ánh ngay hiện trạng mới
                    run_offline_into(a);
                }
                Err(e) => {
                    a.spell.error = Some(e);
                }
            }
            iced::Task::none()
        }
        SpellMsg::UndoLast => {
            let Some(id) = a.spell.last_undo.take() else { return iced::Task::none() };
            match a.ai.svc.undo_review_turn(&id) {
                Ok(()) => {
                    a.toast("Đã hoàn tác lần sửa chính tả vừa rồi.");
                    a.spell.error = None;
                    run_offline_into(a);
                }
                Err(e) => {
                    a.spell.error = Some(e);
                }
            }
            iced::Task::none()
        }
    }
}

fn run_offline_into(a: &mut App) {
    let key = a.ai.svc.current_deck_slides().map(|(k, _)| k).unwrap_or_default();
    match a.ai.svc.review_offline() {
        Ok((slides, issues)) => {
            let n_slides = slides.len();
            let n_err = issues.len();
            a.spell.reset_results(key, slides, issues);
            a.spell.status = if n_err == 0 {
                format!("Offline (0 token): không thấy lỗi quy tắc trên {n_slides} slide. Có thể bấm Phân tích sâu bằng AI.")
            } else {
                format!("Offline (0 token): thấy {n_err} điểm trên {n_slides} slide (đã quét Tiêu đề + Nội dung + Ghi chú, bỏ comment/CSS/SVG).")
            };
            persist_cache(a);
        }
        Err(e) => {
            a.spell.error = Some(e);
            a.spell.status = "Không đọc được bộ slide.".into();
        }
    }
}

fn pill<'a>(label: &'a str, fg: Color, bg: Color) -> Element<'a, Msg> {
    container(text(label).size(11).font(SEMI).color(fg))
        .padding([2, 7])
        .style(panel(bg, 999.0, None))
        .into()
}

/// Lớp phủ hộp thoại Diff/Staging rà soát chính tả.
pub fn layer(a: &App) -> Option<Element<'_, Msg>> {
    if !a.spell.open {
        return None;
    }
    let p = pal();
    let sp = &a.spell;
    let opts: Vec<AccOpt> = a
        .ai
        .accounts
        .iter()
        .filter(|x| x["status"]["loggedIn"].as_bool().unwrap_or(false))
        .filter_map(|x| {
            let id = x["id"].as_str()?.to_string();
            Some(AccOpt { label: account_label(a, &id), id })
        })
        .collect();
    let has_ai = !opts.is_empty();
    let chosen_id = best_account_id(a);
    let sel_opt = chosen_id.as_deref().and_then(|id| opts.iter().find(|o| o.id == id).cloned());

    let target = target_slides(sp, a.idx);
    let active_tok = ai::spell::estimate_review_tokens_depth(&target, sp.depth);
    let is_custom = !sp.only_current && !sp.selected_slides.is_empty();
    let head = row![
        column![
            text("Rà soát chính tả & nội dung").size(18).font(BOLD).color(p.ink),
            text(format!(
                "Đã lọc bỏ {}% HTML/CSS/SVG/comment · {} slide được chọn · Ước tính ~{active_tok} token",
                sp.saved_pct,
                target.len()
            ))
            .size(12.5)
            .color(p.muted),
        ]
        .spacing(2)
        .width(Length::Fill),
        button(text("×").size(18).color(p.muted)).padding([2, 10]).style(flat).on_press(Msg::Spell(SpellMsg::Close)),
    ]
    .align_y(Alignment::Center);

    let scope_cur = button(text(format!("Slide {}", a.idx + 1)).size(12).font(SEMI))
        .padding([5, 9])
        .style(if sp.only_current { rail_on } else { outline })
        .on_press(Msg::Spell(SpellMsg::ToggleScope(true)));
    let multi_lbl = if is_custom {
        format!("Chọn nhiều ({})", sp.selected_slides.len())
    } else {
        "Chọn nhiều…".into()
    };
    let scope_multi = button(text(multi_lbl).size(12).font(SEMI))
        .padding([5, 9])
        .style(if is_custom || sp.show_picker { rail_on } else { outline })
        .on_press(Msg::Spell(SpellMsg::TogglePicker));
    let scope_all = button(text(format!("Cả bộ ({})", sp.slides.len())).size(12).font(SEMI))
        .padding([5, 9])
        .style(if !sp.only_current && !is_custom { rail_on } else { outline })
        .on_press(Msg::Spell(SpellMsg::ToggleScope(false)));

    let mut actions = Row::new()
        .push(button(text("Kiểm nhanh offline (0 token)").size(12.5).font(SEMI)).padding([6, 11]).style(outline).on_press(Msg::Spell(SpellMsg::RunOffline)))
        .push(scope_cur)
        .push(scope_multi)
        .push(scope_all)
        .spacing(6)
        .align_y(Alignment::Center);

    if sp.running_ai {
        actions = actions.push(button(text("Dừng AI").size(12.5).font(SEMI).color(p.danger)).padding([6, 11]).style(outline).on_press(Msg::Spell(SpellMsg::CancelAi)));
    } else if has_ai {
        if opts.len() > 1 {
            actions = actions.push(
                pick_list(opts, sel_opt, |o: AccOpt| Msg::Spell(SpellMsg::PickAccount(o.id)))
                    .text_size(12)
                    .padding([5, 9])
                    .menu_style(menu_style)
                    .style(|t, st| {
                        let pp = pal();
                        let mut x = pick_list::default(t, st);
                        x.background = pp.surface2.into();
                        x.border = Border { color: pp.line2, width: 1.0, radius: 8.0.into() };
                        x.text_color = pp.ink;
                        x.handle_color = pp.muted;
                        x
                    }),
            );
        }
        let run_lbl = match sp.depth {
            ReviewDepth::Spell => "Phân tích nhanh bằng AI",
            ReviewDepth::DeepLogic => "Phân tích sâu + Logic",
        };
        actions = actions.push(button(text(run_lbl).size(12.5).font(SEMI)).padding([6, 12]).style(ink_pill).on_press(Msg::Spell(SpellMsg::RunAi)));
    } else {
        actions = actions.push(text("Chưa kết nối AI — vẫn dùng tốt kiểm nhanh offline").size(12).color(p.muted2));
    }

    let depth_row = row![
        text("Chế độ AI:").size(12).color(p.muted),
        button(text("Chính tả (nhanh)").size(11.5).font(SEMI))
            .padding([4, 9])
            .style(if sp.depth == ReviewDepth::Spell { rail_on } else { outline })
            .on_press(Msg::Spell(SpellMsg::SetDepth(ReviewDepth::Spell))),
        button(text("Sâu hơn: Logic bài").size(11.5).font(SEMI))
            .padding([4, 9])
            .style(if sp.depth == ReviewDepth::DeepLogic { rail_on } else { outline })
            .on_press(Msg::Spell(SpellMsg::SetDepth(ReviewDepth::DeepLogic))),
        text(match sp.depth {
            ReviewDepth::Spell => "Nhanh, ít token (tắt suy luận sâu)",
            ReviewDepth::DeepLogic => "Mạch bài, trùng ý, mâu thuẫn số liệu (bật suy luận sâu)",
        })
        .size(11.5)
        .color(p.muted2),
        Space::new().width(Length::Fill),
        button(text("Chọn mục sửa được").size(12).color(p.muted)).padding([3, 7]).style(flat).on_press(Msg::Spell(SpellMsg::SelectFixable)),
        button(text("Bỏ chọn").size(12).color(p.muted)).padding([3, 7]).style(flat).on_press(Msg::Spell(SpellMsg::SelectNone)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let picker_box: Option<Element<Msg>> = sp.show_picker.then(|| {
        let mut chips = Row::new().spacing(4);
        for s in &sp.slides {
            let n = s.slide;
            let on = sp.selected_slides.contains(&n);
            let box_el = container(
                text(format!("{n}"))
                    .size(11.5)
                    .font(if on { BOLD } else { UI })
                    .color(if on { Color::WHITE } else { p.muted }),
            )
            .width(32)
            .height(26)
            .center_x(32)
            .center_y(26)
            .style(panel(
                if on { p.acc } else { p.surface },
                6.0,
                Some(if on { p.acc } else { p.line2 }),
            ));
            chips = chips.push(
                mouse_area(box_el)
                    .interaction(iced::mouse::Interaction::Pointer)
                    .on_press(Msg::Spell(SpellMsg::SlideDragStart(n)))
                    .on_enter(Msg::Spell(SpellMsg::SlideDragEnter(n))),
            );
        }
        let preset_btn = |lbl: String, msg: SpellMsg| {
            button(text(lbl).size(11.5).font(SEMI).color(p.muted))
                .padding([3, 8])
                .style(outline)
                .on_press(Msg::Spell(msg))
        };
        container(
            column![
                Row::new()
                    .push(text("Dải slide:").size(12).font(SEMI).color(p.ink))
                    .push(
                        text_input("vd: 1-5, 13, 19", &sp.range_text)
                            .on_input(|s| Msg::Spell(SpellMsg::RangeInput(s)))
                            .on_submit(Msg::Spell(SpellMsg::ApplyRange))
                            .size(12)
                            .padding([4, 8])
                            .width(160)
                            .style(input),
                    )
                    .push(button(text("Áp dụng").size(12).font(SEMI)).padding([4, 10]).style(outline).on_press(Msg::Spell(SpellMsg::ApplyRange)))
                    .push(preset_btn(format!("Chỉ {}", a.idx + 1), SpellMsg::SelectOnlyCurrent))
                    .push(preset_btn("5 đầu".into(), SpellMsg::SelectPreset("first5")))
                    .push(preset_btn("5 cuối".into(), SpellMsg::SelectPreset("last5")))
                    .push(preset_btn("10 đầu".into(), SpellMsg::SelectPreset("first10")))
                    .push(preset_btn("Tất cả".into(), SpellMsg::SelectAllSlides))
                    .push(preset_btn("Xoá".into(), SpellMsg::SelectPreset("clear")))
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .wrap(),
                text("Mẹo: giữ Shift+Click chọn dải · kéo chuột quét qua nhiều ô số (hoặc Ctrl/Shift+Click ảnh thu nhỏ bên trái).").size(11).color(p.muted2),
                container(scrollable(chips.wrap())).max_height(96),
            ]
            .spacing(7),
        )
        .padding([10, 12])
        .width(Length::Fill)
        .style(panel(p.surface2, 9.0, Some(p.hair)))
        .into()
    });

    let mut body = column![].spacing(8);
    if !sp.status.is_empty() {
        body = body.push(container(text(sp.status.as_str()).size(12.5).color(p.ink)).padding([8, 12]).width(Length::Fill).style(panel(p.surface2, 8.0, Some(p.hair))));
    }
    if let Some(err) = &sp.error {
        body = body.push(container(text(err.as_str()).size(12.5).color(p.danger)).padding([8, 12]).width(Length::Fill).style(panel(p.danger_bg, 8.0, Some(p.danger_line))));
    }

    if sp.issues.is_empty() {
        body = body.push(
            container(text("Không có lỗi nào cần xử lý lúc này.").size(13.5).color(p.muted))
                .padding([28, 16])
                .center_x(Length::Fill),
        );
    } else {
        for (i, it) in sp.issues.iter().enumerate() {
            let stale = sp.stale_slides.contains(&it.slide);
            let (s_lbl, s_fg, s_bg) = scope_badge(it.scope);
            let can_fix = it.replace.is_some() && !stale;
            let ticked = !stale && sp.checked.get(i).copied().unwrap_or(false);
            let left_ctrl: Element<Msg> = if can_fix {
                checkbox(ticked).on_toggle(move |v| Msg::Spell(SpellMsg::Toggle(i, v))).into()
            } else if stale {
                container(text("•").size(13).font(BOLD).color(p.muted2)).center_x(18).into()
            } else {
                container(text("!").size(12).font(BOLD).color(p.muted2)).center_x(18).into()
            };
            let diff_row: Element<Msg> = match &it.replace {
                Some(rep) => row![
                    container(text(it.find.as_str()).size(12.5).color(if stale { p.muted2 } else { p.danger }))
                        .padding([2, 6])
                        .style(panel(if stale { p.surface2 } else { p.danger_bg }, 5.0, None)),
                    text("→").size(13).color(p.muted2),
                    container(text(rep.as_str()).size(12.5).font(SEMI).color(if stale { p.muted2 } else { p.ok }))
                        .padding([2, 6])
                        .style(panel(if stale { p.surface2 } else { p.ok_bg }, 5.0, None)),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                None => {
                    if it.find.is_empty() {
                        Space::new().into()
                    } else {
                        container(text(it.find.as_str()).size(12.5).color(if stale { p.muted2 } else { p.muted })).padding([2, 6]).style(panel(p.surface2, 5.0, None)).into()
                    }
                }
            };
            let (k_lbl, k_fg, k_bg) = kind_badge(&it.kind);
            let mut top = row![
                text(format!("Slide {}", it.slide)).size(12.5).font(BOLD).color(if stale { p.muted2 } else { p.ink }),
                pill(s_lbl, if stale { p.muted2 } else { s_fg }, if stale { p.surface2 } else { s_bg }),
                pill(k_lbl, if stale { p.muted2 } else { k_fg }, if stale { p.surface2 } else { k_bg }),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if stale {
                top = top.push(pill("Đã sửa sau khi quét", p.muted2, p.surface2));
            }
            top = top
                .push(Space::new().width(Length::Fill))
                .push(text(format!("{} · {} · mở slide →", it.block_id, it.source)).size(11).color(p.muted2));

            let slide_num = it.slide;
            let jump_btn = button(
                column![top, diff_row, text(it.reason.as_str()).size(12).color(if stale { p.muted2 } else { p.muted })]
                    .spacing(5)
                    .width(Length::Fill),
            )
            .padding(0)
            .width(Length::Fill)
            .style(move |_, s| {
                let pp = pal();
                let hov = matches!(s, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: hov.then(|| pp.hov.into()),
                    text_color: if stale { pp.muted2 } else { pp.ink },
                    border: Border { radius: 6.0.into(), ..Default::default() },
                    ..Default::default()
                }
            })
            .on_press(Msg::Spell(SpellMsg::JumpToSlide(slide_num)));

            let card_row = container(
                row![left_ctrl, jump_btn]
                    .spacing(10)
                    .align_y(Alignment::Start),
            )
            .padding([10, 12])
            .width(Length::Fill)
            .style(panel(if stale { p.surface2 } else { p.card }, 10.0, Some(p.hair)));
            body = body.push(card_row);
        }
    }

    let sel = sp.selected_count();
    let fixable = sp.fixable_count();
    let mut foot = row![].spacing(8).align_y(Alignment::Center);
    if sp.last_undo.is_some() {
        foot = foot.push(button(text("Hoàn tác lần áp dụng trước").size(13).font(SEMI)).padding([7, 12]).style(outline).on_press(Msg::Spell(SpellMsg::UndoLast)));
    }
    foot = foot
        .push(Space::new().width(Length::Fill))
        .push(text(format!("{sel}/{fixable} mục sửa tự động được chọn")).size(12).color(p.muted2))
        .push(button(text("Đóng").size(13)).padding([7, 14]).style(outline).on_press(Msg::Spell(SpellMsg::Close)));
    let apply_btn = button(text(format!("Áp dụng ({sel})")).size(13).font(SEMI)).padding([7, 16]).style(ink_pill);
    foot = foot.push(if sel > 0 { apply_btn.on_press(Msg::Spell(SpellMsg::Apply)) } else { apply_btn });

    let modal_w = (a.size.width * 0.88).clamp(520.0, 960.0);
    let modal_h = (a.size.height * 0.84).clamp(380.0, 760.0);
    let mut top_col = column![
        head,
        container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
        actions.wrap(),
        depth_row,
    ]
    .spacing(8);
    if let Some(pb) = picker_box {
        top_col = top_col.push(pb);
    }
    let modal = container(
        column![
            top_col,
            scrollable(body.padding(iced::Padding { top: 4.0, right: 6.0, bottom: 4.0, left: 0.0 })).height(Length::Fill),
            container(Space::new()).width(Length::Fill).height(1).style(fill(p.hair)),
            foot,
        ]
        .spacing(10)
        .width(modal_w)
        .height(modal_h),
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
    .on_press(Msg::Spell(SpellMsg::Close));

    Some(stack![bg, container(modal).center_x(Length::Fill).center_y(Length::Fill)].into())
}

#[cfg(test)]
mod tests {
    use super::strip_saved_prefix;

    #[test]
    fn strip_saved_prefix_khong_lap_lai() {
        assert_eq!(strip_saved_prefix("Kết quả đã lưu · Kết quả đã lưu · Gemini (22s): OK"), "Gemini (22s): OK");
        assert_eq!(strip_saved_prefix("Offline (0 token): OK"), "Offline (0 token): OK");
    }
}

