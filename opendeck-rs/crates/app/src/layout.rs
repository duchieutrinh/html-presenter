//! Kích thước các vùng (px logic), lấy theo CSS của bản Electron. Giao diện Iced và webview dùng
//! chung số liệu này để webview nằm khớp vào chỗ trống mà Iced chừa ra.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct R { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

#[cfg(test)]
impl R {
    pub fn right(&self) -> f32 { self.x + self.w }
    pub fn bottom(&self) -> f32 { self.y + self.h }
}

/// Thanh trên của cửa sổ chính (header.css)
pub const HEADER: f32 = 36.0;
/// Rail biểu tượng mặc định (--rail), có thể kéo co dãn và chuyển Trái/Phải.
pub const RAIL: f32 = 56.0;
pub const RAIL_MIN: f32 = 56.0;
pub const RAIL_MAX: f32 = 220.0;
pub const RAIL_LABEL_THRESHOLD: f32 = 110.0;
/// Tỉ lệ mặc định các khối panel (có thể kéo thả tự do để thay đổi và lưu vào `prefs.json`).
pub const DEFAULT_NOTES_RATIO: f32 = 0.19;
pub const MIN_NOTES_RATIO: f32 = 0.10;
pub const MAX_NOTES_RATIO: f32 = 0.55;

pub const DEFAULT_DECK_LEFT_RATIO: f32 = 0.18;
pub const MIN_DECK_LEFT_RATIO: f32 = 0.12;
pub const MAX_DECK_LEFT_RATIO: f32 = 0.36;

pub const DEFAULT_EDIT_LEFT_RATIO: f32 = 0.16;
pub const MIN_EDIT_LEFT_RATIO: f32 = 0.11;
pub const MAX_EDIT_LEFT_RATIO: f32 = 0.32;

pub const DEFAULT_EDIT_RIGHT_RATIO: f32 = 0.24;
pub const MIN_EDIT_RIGHT_RATIO: f32 = 0.18;
pub const MAX_EDIT_RIGHT_RATIO: f32 = 0.44;

/// Độ dày vùng kéo thả splitter (px logic; vạch nhìn thấy vẫn chỉ 1px).
pub const SPLIT_HIT: f32 = 6.0;

/// Chiều cao khay ghi chú linh động theo chiều cao cửa sổ (màn tổng quan).
pub fn notes_h(win_h: f32, ratio: f32) -> f32 {
    (win_h * ratio.clamp(MIN_NOTES_RATIO, MAX_NOTES_RATIO)).clamp(84.0, (win_h - HEADER - 160.0).max(96.0))
}

/// Cột ảnh thu nhỏ ở màn tổng quan (kéo thả đổi tỉ lệ).
pub fn side(win_w: f32, ratio: f32) -> f32 {
    (win_w * ratio.clamp(MIN_DECK_LEFT_RATIO, MAX_DECK_LEFT_RATIO)).clamp(160.0, (win_w - RAIL - 280.0).max(180.0))
}

/// Vùng slide xem trước ở màn bộ slide (webview phủ cả vùng, sân khấu tự chừa lề 28px).
#[cfg(test)]
pub fn deck_preview(win_w: f32, win_h: f32, side_shown: bool, left_w: f32, notes: f32) -> R {
    deck_preview_at(win_w, win_h, side_shown, left_w, notes, RAIL, false)
}

/// Như `deck_preview` nhưng tôn trọng độ rộng và vị trí Trái/Phải của thanh rail.
pub fn deck_preview_at(win_w: f32, win_h: f32, side_shown: bool, left_w: f32, notes: f32, rail_w: f32, rail_right: bool) -> R {
    let side_w = if side_shown { left_w } else { 0.0 };
    let x = if rail_right { side_w } else { rail_w + side_w };
    let w = (win_w - side_w - rail_w).max(1.0);
    R { x, y: HEADER, w, h: (win_h - HEADER - notes).max(1.0) }
}

// ── màn sửa slide (editor.css) ──
/// cột trái (Slide / Thành phần) — kéo thả đổi tỉ lệ.
pub fn edit_left(win_w: f32, ratio: f32) -> f32 {
    (win_w * ratio.clamp(MIN_EDIT_LEFT_RATIO, MAX_EDIT_LEFT_RATIO)).clamp(150.0, (win_w * 0.4).max(160.0))
}
/// cột phải (Thuộc tính / Trợ lý AI) — kéo thả đổi tỉ lệ.
pub fn edit_right(win_w: f32, ratio: f32) -> f32 {
    (win_w * ratio.clamp(MIN_EDIT_RIGHT_RATIO, MAX_EDIT_RIGHT_RATIO)).clamp(240.0, (win_w * 0.48).max(260.0))
}
/// hàng thẻ "Thuộc tính | Trợ lý AI"
pub const EDIT_TABS: f32 = 40.0;
pub const EDIT_STATUS: f32 = 26.0;

/// Chiều cao khung lời đọc linh động theo chiều cao cửa sổ (màn chỉnh sửa).
pub fn edit_notes_h(win_h: f32, ratio: f32) -> f32 {
    let max_h = (win_h - HEADER - EDIT_TABS - EDIT_STATUS - 140.0).max(96.0);
    (win_h * ratio.clamp(MIN_NOTES_RATIO, MAX_NOTES_RATIO)).clamp(84.0, max_h)
}

/// Webview màn sửa: khung slide (+ bảng thuộc tính khi `with_inspector`).
pub fn edit_view(win_w: f32, win_h: f32, side: bool, with_inspector: bool, left_w: f32, right_w: f32, notes: f32) -> R {
    let x = if side { left_w } else { 0.0 };
    let right = if with_inspector { 0.0 } else { right_w };
    // có bảng thuộc tính: trang sửa tự vẽ hàng thẻ "Thuộc tính | Trợ lý AI" → phủ cả hàng thẻ
    let top = if with_inspector { HEADER } else { HEADER + EDIT_TABS };
    R { x, y: top, w: (win_w - x - right).max(1.0), h: (win_h - top - notes - EDIT_STATUS).max(1.0) }
}

// ── màn người trình bày (presenter.css) ──
pub const P_TOP: f32 = 52.0;
pub const P_STRIP: f32 = 112.0;
pub const P_PAD: f32 = 18.0;
pub const P_TOOLS: f32 = 56.0;
pub const P_LABEL: f32 = 23.0;

/// Bề rộng cột phải: minmax(320px, 32%)
pub fn presenter_right_w(win_w: f32) -> f32 { (0.32 * (win_w - 2.0 * P_PAD)).max(320.0).min((win_w - 3.0 * P_PAD - 120.0).max(1.0)) }

/// (slide hiện tại, slide kế tiếp)
pub fn presenter(win_w: f32, win_h: f32) -> (R, R) {
    let rw = presenter_right_w(win_w);
    let lw = (win_w - 3.0 * P_PAD - rw).max(1.0);
    let cur = R { x: P_PAD, y: P_TOP + P_PAD, w: lw, h: (win_h - P_TOP - P_PAD - P_TOOLS - 12.0 - P_STRIP).max(1.0) };
    let next = R { x: 2.0 * P_PAD + lw, y: P_TOP + P_PAD + P_LABEL, w: rw, h: rw * 9.0 / 16.0 };
    (cur, next)
}

/// Cửa sổ chiếu: cả cửa sổ (sân khấu tự căn giữa, viền đen).
pub fn audience(win_w: f32, win_h: f32) -> R { R { x: 0.0, y: 0.0, w: win_w, h: win_h } }

/// Ảnh thu nhỏ trong dải dưới màn người trình bày: cao 112 − 24 − viền.
pub const STRIP_THUMB_H: f32 = 84.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_column_clamps() {
        assert_eq!(side(1000.0, DEFAULT_DECK_LEFT_RATIO), 180.0);
        assert!((side(1400.0, DEFAULT_DECK_LEFT_RATIO) - 252.0).abs() < 0.01);
        assert!(side(1400.0, 0.30) > side(1400.0, DEFAULT_DECK_LEFT_RATIO));
    }

    #[test]
    fn preview_fills_right_of_side() {
        let lw = side(1280.0, DEFAULT_DECK_LEFT_RATIO);
        let nh = notes_h(820.0, DEFAULT_NOTES_RATIO);
        let r = deck_preview(1280.0, 820.0, true, lw, nh);
        assert_eq!((r.x, r.y), (RAIL + lw, HEADER));
        assert_eq!(r.right(), 1280.0);
        assert_eq!(r.bottom(), 820.0 - nh);
        assert_eq!(deck_preview(1280.0, 820.0, false, lw, nh).x, RAIL);
        assert!(notes_h(1080.0, DEFAULT_NOTES_RATIO) > nh);
        assert!(notes_h(820.0, 0.35) > nh);
    }

    #[test]
    fn presenter_regions_do_not_overlap() {
        for (w, h) in [(1440.0, 860.0), (1000.0, 640.0), (2560.0, 1440.0)] {
            let (c, n) = presenter(w, h);
            assert!(c.right() + P_PAD <= n.x + 0.5, "{w}: {c:?} {n:?}");
            assert!(n.right() <= w - P_PAD + 0.5);
            assert!(c.bottom() <= h - P_STRIP - P_TOOLS + 0.5);
            assert!(n.w >= 320.0);
        }
    }
}
