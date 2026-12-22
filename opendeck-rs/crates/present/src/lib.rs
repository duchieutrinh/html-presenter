//! Trạng thái buổi trình chiếu: slide hiện tại, màn đen/trắng, đồng hồ, phím tắt.
//! Không phụ thuộc giao diện: app gọi `Show::run(Cmd)` và vẽ lại theo trạng thái.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen { Black, White, /** đã qua slide cuối: bấm tiếp lần nữa để kết thúc */ End }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Draw { Laser, Pen }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Next, Prev, First, Last,
    /// gõ số rồi Enter để nhảy tới slide đó (đếm từ 1)
    Digit(u8),
    Black, White,
    /// tải lại slide hiện tại (chạy lại hiệu ứng)
    Replay,
    /// đổi màn chiếu ↔ màn người trình bày
    Swap,
    TimerToggle, TimerReset,
    /// đi tới slide (đếm từ 0)
    Goto(usize),
    /// số bước hiện dần (data-step) của slide đang chiếu, do màn chiếu báo
    StepTotal(u32),
    /// mục tiêu đếm ngược (giây), 0 = đếm xuôi
    TimerTarget(u64),
    Interact,
    Laser, Pen, ClearInk,
    Grid,
    /// Enter: nhảy tới số đang gõ, không có số thì như Next
    Enter,
    End,
}

/// Phím (tên theo chuẩn KeyboardEvent.key) → lệnh. Ctrl/Alt/Meta để hệ thống xử lý.
pub fn key_cmd(key: &str, ctrl_alt_meta: bool) -> Option<Cmd> {
    if ctrl_alt_meta { return None }
    Some(match key {
        "Enter" => Cmd::Enter,
        "ArrowRight" | "ArrowDown" | "PageDown" | " " | "n" | "N" => Cmd::Next,
        "ArrowLeft" | "ArrowUp" | "PageUp" | "Backspace" | "p" | "P" => Cmd::Prev,
        "Home" => Cmd::First,
        "End" => Cmd::Last,
        "b" | "B" | "." => Cmd::Black,
        "w" | "W" | "," => Cmd::White,
        "r" | "R" => Cmd::Replay,
        "Tab" => Cmd::Swap,
        "g" | "G" | "-" => Cmd::Grid,
        "i" | "I" => Cmd::Interact,
        "l" | "L" => Cmd::Laser,
        "d" | "D" => Cmd::Pen,
        "c" | "C" => Cmd::ClearInk,
        "Escape" => Cmd::End,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => Cmd::Digit(k.as_bytes()[0] - b'0'),
        _ => return None,
    })
}

#[derive(Debug, Clone, Default)]
pub struct Timer { acc: Duration, started: Option<Instant> }

impl Timer {
    pub fn running(&self) -> bool { self.started.is_some() }
    pub fn start_at(&mut self, now: Instant) { if self.started.is_none() { self.started = Some(now) } }
    pub fn pause_at(&mut self, now: Instant) { if let Some(s) = self.started.take() { self.acc += now - s } }
    pub fn toggle_at(&mut self, now: Instant) { if self.running() { self.pause_at(now) } else { self.start_at(now) } }
    pub fn reset(&mut self) { self.acc = Duration::ZERO; self.started = None }
    pub fn elapsed_at(&self, now: Instant) -> Duration { self.acc + self.started.map(|s| now - s).unwrap_or_default() }
}

/// "h:mm:ss" như đồng hồ của bản Electron.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Đồng hồ đếm ngược: còn lại (có thể âm) và trạng thái màu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerTone { Normal, Warn, Over }

/// Chuỗi hiện và sắc thái: đếm ngược khi có mục tiêu (cảnh báo khi còn ≤ 2 phút, đỏ khi quá giờ).
pub fn timer_display(elapsed: Duration, target_s: u64) -> (String, TimerTone) {
    if target_s == 0 { return (clock(elapsed), TimerTone::Normal) }
    let e = elapsed.as_secs() as i64;
    let left = target_s as i64 - e;
    if left >= 0 {
        let tone = if left <= 120 { TimerTone::Warn } else { TimerTone::Normal };
        (clock(Duration::from_secs(left as u64)), tone)
    } else {
        (format!("-{}", clock(Duration::from_secs((-left) as u64))), TimerTone::Over)
    }
}

#[derive(Debug, Clone)]
pub struct Show {
    pub index: usize,
    pub total: usize,
    pub screen: Option<Screen>,
    pub timer: Timer,
    /// số đang gõ dở (nhảy slide)
    pub typed: Option<usize>,
    /// slide xa nhất đã tới
    pub max_reached: usize,
    /// đếm số lần "chạy lại" để app biết phải tải lại
    pub replay: u32,
    pub swapped: bool,
    pub ended: bool,
    pub step: u32,
    pub step_total: u32,
    pub target_s: u64,
    /// khoá chuyển slide khi bấm nền để tương tác tự do trong slide
    pub interact: bool,
    pub draw: Option<Draw>,
    pub draw_color: String,
    /// tăng mỗi lần xoá nét vẽ
    pub clear_ink: u32,
    pub grid: bool,
}

impl Show {
    pub fn new(total: usize, start: usize, now: Instant) -> Self {
        let index = start.min(total.saturating_sub(1));
        let mut timer = Timer::default();
        timer.start_at(now);
        Show { index, total, screen: None, timer, typed: None, max_reached: index, replay: 0, swapped: false, ended: false,
            step: 0, step_total: 0, target_s: 0, interact: false, draw: None, draw_color: "#ff3b30".into(), clear_ink: 0, grid: false }
    }

    fn go(&mut self, i: usize) {
        if self.total == 0 { return }
        let to = i.min(self.total - 1);
        if to != self.index { self.step = 0; self.step_total = 0; }
        self.index = to;
        self.max_reached = self.max_reached.max(self.index);
        self.screen = None;
    }

    pub fn run(&mut self, c: Cmd, now: Instant) {
        // Enter sau khi gõ số = nhảy; lệnh khác thì bỏ số đang gõ
        let c = if c == Cmd::Enter && self.typed.is_none() { Cmd::Next } else { c };
        if let (Cmd::Enter, Some(n)) = (c, self.typed) {
            self.typed = None;
            if n >= 1 { self.go(n - 1) }
            return;
        }
        if !matches!(c, Cmd::Digit(_)) { self.typed = None }
        match c {
            Cmd::Next => {
                if self.screen == Some(Screen::End) { self.timer.pause_at(now); self.ended = true }
                else if self.screen.is_some() { self.screen = None }
                else if self.step < self.step_total { self.step += 1 }
                else if self.index + 1 >= self.total { self.screen = Some(Screen::End) }
                else { self.go(self.index + 1) }
            }
            Cmd::Prev => {
                if self.screen.is_some() { self.screen = None }
                else if self.step > 0 { self.step -= 1 }
                else { self.go(self.index.saturating_sub(1)) }
            }
            Cmd::Goto(i) => { self.grid = false; self.go(i) }
            Cmd::StepTotal(n) => { self.step_total = n; self.step = self.step.min(n) }
            Cmd::TimerTarget(s) => self.target_s = s,
            Cmd::Interact => {
                self.interact = !self.interact;
                if self.interact {
                    self.draw = None;
                }
            }
            Cmd::Laser => {
                self.draw = if self.draw == Some(Draw::Laser) { None } else { Some(Draw::Laser) };
                if self.draw.is_some() {
                    self.interact = false;
                }
            }
            Cmd::Pen => {
                self.draw = if self.draw == Some(Draw::Pen) { None } else { Some(Draw::Pen) };
                if self.draw.is_some() {
                    self.interact = false;
                }
            }
            Cmd::ClearInk => self.clear_ink += 1,
            Cmd::Grid => self.grid = !self.grid,
            Cmd::Enter => {}
            Cmd::First => self.go(0),
            Cmd::Last => self.go(self.total.saturating_sub(1)),
            Cmd::Digit(d) => self.typed = Some((self.typed.unwrap_or(0) * 10 + d as usize).min(99_999)),
            Cmd::Black => self.screen = if self.screen == Some(Screen::Black) { None } else { Some(Screen::Black) },
            Cmd::White => self.screen = if self.screen == Some(Screen::White) { None } else { Some(Screen::White) },
            Cmd::Replay => self.replay += 1,
            Cmd::Swap => self.swapped = !self.swapped,
            Cmd::TimerToggle => self.timer.toggle_at(now),
            Cmd::TimerReset => { let running = self.timer.running(); self.timer.reset(); if running { self.timer.start_at(now) } }
            Cmd::End => { if self.grid { self.grid = false } else { self.timer.pause_at(now); self.ended = true } }
        }
    }

    pub fn next_index(&self) -> Option<usize> { (self.index + 1 < self.total).then_some(self.index + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interact_toggles_and_excludes_draw_tools() {
        assert_eq!(key_cmd("i", false), Some(Cmd::Interact));
        assert_eq!(key_cmd("I", false), Some(Cmd::Interact));
        assert_eq!(key_cmd("i", true), None);
        let now = Instant::now();
        let mut s = Show::new(5, 0, now);
        assert!(!s.interact);
        s.run(Cmd::Laser, now);
        assert_eq!(s.draw, Some(Draw::Laser));
        s.run(Cmd::Interact, now);
        assert!(s.interact);
        assert_eq!(s.draw, None);
        s.run(Cmd::Pen, now);
        assert_eq!(s.draw, Some(Draw::Pen));
        assert!(!s.interact);
        s.run(Cmd::Interact, now);
        assert!(s.interact);
        assert_eq!(s.draw, None);
        s.run(Cmd::Interact, now);
        assert!(!s.interact);
    }
}
