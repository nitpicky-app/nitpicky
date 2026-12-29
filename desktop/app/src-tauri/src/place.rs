//! Where the floating windows go: the pill on or beside the field (off its text and the app's controls), on the monitor holding
//! most of it, and the panel beside the pill.

use nitpicky_win::field::Rect;
use nitpicky_win::session::{Status, Update};
use tauri::{PhysicalPosition, PhysicalSize};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

fn px(v: f64, scale: f64) -> i32 {
    (v * scale).round() as i32
}

/// The pill's sizes, biggest first, as the extension's: `Full` shows a dot and a number for the fixes and for the suggestions, `Compact` one
/// number, `Mini` a small chip. The window is a little wider than the pill (30 px tall like the extension's, centred in a transparent
/// window): two groups of up to three digits fit in `Full`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// With the word and character count after the numbers (the Always show word and character count setting).
    Wide,
    Full,
    Compact,
    Mini,
    /// The same with the mic beside the count (`MIC_W` wider): Dictation is on and the pill is hovered, focused or dictating. Never the chip.
    WideMic,
    FullMic,
    CompactMic,
}

/// What the mic adds to the pill window's width, in CSS px: `Compact` plus it stays under the 80 px where the page's layout switches to the full one.
const MIC_W: f64 = 16.0;

impl Size {
    /// At 100 % scale.
    fn css(self) -> (f64, f64) {
        match self {
            Size::Wide => (300.0, 30.0),
            Size::Full => (96.0, 30.0),
            Size::Compact => (62.0, 30.0),
            Size::Mini => (28.0, 20.0),
            Size::WideMic => (300.0 + MIC_W, 30.0),
            Size::FullMic => (96.0 + MIC_W, 30.0),
            Size::CompactMic => (62.0 + MIC_W, 30.0),
        }
    }

    pub fn has_mic(self) -> bool {
        matches!(self, Size::WideMic | Size::FullMic | Size::CompactMic)
    }

    /// `choices` with the mic's sizes tried first, each size before its plain one is given up for a smaller; when no mic size is clear anywhere the
    /// plain ones follow (and finally the chip), so a cramped field shows the pill as it was, with no mic.
    pub fn choices_with_mic(count: usize, wide: bool) -> &'static [Size] {
        match (count > 0, wide) {
            (true, true) => &[Size::WideMic, Size::FullMic, Size::CompactMic, Size::Wide, Size::Full, Size::Compact, Size::Mini],
            (false, true) => &[Size::WideMic, Size::CompactMic, Size::Wide, Size::Compact, Size::Mini],
            (true, false) => &[Size::FullMic, Size::CompactMic, Size::Full, Size::Compact, Size::Mini],
            (false, false) => &[Size::CompactMic, Size::Compact, Size::Mini],
        }
    }

    /// On a monitor at `scale`.
    pub fn px(self, scale: f64) -> PhysicalSize<u32> {
        let (w, h) = self.css();
        PhysicalSize::new(px(w, scale) as u32, px(h, scale) as u32)
    }

    /// The sizes to try for `count` suggestions: at 0 there are no words to show (the quiet dot). `wide` (the word count setting) tries the wide pill
    /// first, with its count, then the others as before.
    pub fn choices(count: usize, wide: bool) -> &'static [Size] {
        match (count > 0, wide) {
            (true, true) => &[Size::Wide, Size::Full, Size::Compact, Size::Mini],
            (false, true) => &[Size::Wide, Size::Compact, Size::Mini],
            (true, false) => &[Size::Full, Size::Compact, Size::Mini],
            (false, false) => &[Size::Compact, Size::Mini],
        }
    }
}

/// Whether the pill takes the wide size: the Always show word and character count setting is on, or text is selected (the pill then shows the
/// selection's count, as the extension's pill does).
pub fn wide_pill(always_count: bool, selecting: bool) -> bool {
    always_count || selecting
}

/// Gaps at 100 % scale: the panel's from the pill (and the pill's outside the field).
const GAP: f64 = 6.0;

/// Where the pill goes and at what size: the extension's findPillSpot (content.js). For each size, biggest first, it tries
/// inside the field's bottom-right corner (8 px in), its top-right, its bottom-left, just below the right end, just above it,
/// and just right of the bottom (6 px out); it takes the first spot 4 px inside `work` that is off every line of text (4 px
/// to the sides, 2 above and below) and doesn't `covers` a control. A spot `covers` can't answer for (None: a busy or hung app)
/// ends the search too: use the smallest chip without another wait. Nothing clear: a mini chip in the bottom-right corner.
pub fn pill_spot(field: Rect, lines: &[Rect], work: Rect, scale: f64, sizes: &[Size], covers: impl Fn(Rect) -> Option<bool>) -> (PhysicalPosition<i32>, Size) {
    let p = |v: f64| px(v, scale);
    let (inset, gap, edge) = (p(8.0), p(GAP), p(4.0));
    let (right, bottom) = (field.left + field.width, field.top + field.height);
    let (work_right, work_bottom) = (work.left + work.width, work.top + work.height);
    let fits = |s: &Rect| s.left >= work.left + edge && s.top >= work.top + edge && s.left + s.width <= work_right - edge && s.top + s.height <= work_bottom - edge;
    let (side, above) = (p(4.0), p(2.0));
    let on_text = |s: &Rect| {
        lines.iter().any(|l| s.left < l.left + l.width + side && s.left + s.width > l.left - side && s.top < l.top + l.height + above && s.top + s.height > l.top - above)
    };
    'search: for &size in sizes {
        let PhysicalSize { width, height } = size.px(scale);
        let (w, h) = (width as i32, height as i32);
        let (x, y) = (right - w - inset, bottom - h - inset);
        let spots = [(x, y), (x, field.top + inset), (field.left + inset, y), (right - w, bottom + gap), (right - w, field.top - h - gap), (right + gap, bottom - h)];
        // `covers` last: it asks the watcher.
        for s in spots.map(|(left, top)| Rect { left, top, width: w, height: h }) {
            if !fits(&s) || on_text(&s) { continue; }
            match covers(s) {
                Some(false) => return (PhysicalPosition::new(s.left, s.top), size),
                Some(true) => continue,
                None => break 'search,
            }
        }
    }
    let PhysicalSize { width, height } = Size::Mini.px(scale);
    let (w, h) = (width as i32, height as i32);
    // min then max: a work area smaller than the chip (never seen) pins it to the top-left instead of panicking.
    let x = (right - w - edge).min(work_right - w - edge).max(work.left + edge);
    let y = (bottom - h - edge).min(work_bottom - h - edge).max(work.top + edge);
    (PhysicalPosition::new(x, y), Size::Mini)
}

/// Where the pill was put: its rect, the work area it was kept inside, and that monitor's scale. The panel anchors to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub pill: Rect,
    pub work: Rect,
    pub scale: f64,
}

/// The panel's height in physical pixels for a page `css` pixels tall: never taller than the work area (the page scrolls).
pub fn panel_height(css: f64, scale: f64, work: Rect) -> i32 {
    ((css * scale).ceil() as i32).min(work.height)
}

/// The panel's window width at 100 % scale: its body (360 px) and the page's frame round it (10 px each side, room for the shadow: Panel.svelte).
const PANEL_WIDTH: f64 = 380.0;

pub fn panel_width(scale: f64) -> i32 {
    px(PANEL_WIDTH, scale)
}

/// Which side of the pill the panel opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
    Right,
    Left,
}

impl Side {
    /// What the page is told (`panel-open`): it slides in from the pill's side.
    pub fn name(self) -> &'static str {
        match self {
            Side::Above => "above",
            Side::Below => "below",
            Side::Right => "right",
            Side::Left => "left",
        }
    }
}

/// Where the panel goes: its top-left, its height in physical pixels (the content's, or what the side has room for: the page scrolls
/// the rest) and the side of the pill it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelSpot {
    pub at: PhysicalPosition<i32>,
    pub height: i32,
    pub side: Side,
}

/// The panel for `pill` with a page `content` physical pixels tall, inside `work` (the monitor's work area, taskbar left out). It opens
/// above the pill, else below, else beside it (right, then left), on the first side that holds all of its content; with none that does,
/// on the side that shows most of it (the page scrolls). `keep`, the side it is on now, is tried first, so a panel that shrinks as
/// suggestions go doesn't jump to another side. Above or below it is right-aligned with the pill (left-aligned when the pill is in the left
/// half of `work`); beside it is top-aligned. Never covers the pill and never leaves `work`.
pub fn panel_spot(pill: Rect, content: i32, work: Rect, scale: f64, keep: Option<Side>) -> PanelSpot {
    let w = panel_width(scale).min(work.width);
    let (right, bottom) = (pill.left + pill.width, pill.top + pill.height);
    let (work_right, work_bottom) = (work.left + work.width, work.top + work.height);
    // How much of the content each side shows: a vertical side its room, a side beside the pill the work area's height if it is wide enough.
    let shows = |side: Side| match side {
        Side::Above => content.min(pill.top - work.top),
        Side::Below => content.min(work_bottom - bottom),
        Side::Right => if work_right - right >= w { content.min(work.height) } else { 0 },
        Side::Left => if pill.left - work.left >= w { content.min(work.height) } else { 0 },
    }
    .max(0);
    let order = [Side::Above, Side::Below, Side::Right, Side::Left];
    let fits = |side: Side| shows(side) == content;
    let side = keep
        .filter(|&s| fits(s))
        .or_else(|| order.into_iter().find(|&s| fits(s)))
        .or_else(|| order.into_iter().rev().max_by_key(|&s| shows(s)))
        .unwrap_or(Side::Below);
    // Nothing showed anywhere (a work area smaller than the pill): as tall as the work area allows, pinned inside it.
    let height = if shows(side) > 0 { shows(side) } else { content.min(work.height) };
    let across = if pill.left + pill.width / 2 > work.left + work.width / 2 { right - w } else { pill.left };
    let at = match side {
        Side::Above => PhysicalPosition::new(across, pill.top - height),
        Side::Below => PhysicalPosition::new(across, bottom),
        Side::Right => PhysicalPosition::new(right, pill.top),
        Side::Left => PhysicalPosition::new(pill.left - w, pill.top),
    };
    PanelSpot { at: clamp_to(at, (w, height), work), height, side }
}

/// The suggestion card's body width at 100 % scale (the extension's `.card`), and the page's frame around it (room for its shadow:
/// Card.svelte's padding, 8 px each side, 4 px above, 20 below). The window is body plus frame.
const CARD_BODY: f64 = 320.0;
/// The word card's (the extension's `.word-card`): wider, in the same frame.
const WORD_BODY: f64 = 360.0;
const CARD_FRAME: (f64, f64, f64) = (8.0, 4.0, 20.0);
/// The card's distance from the underline (the extension's `placeCard` gap).
const CARD_GAP: f64 = 8.0;

pub fn card_width(scale: f64) -> i32 {
    px(CARD_BODY + 2.0 * CARD_FRAME.0, scale)
}

pub fn word_width(scale: f64) -> i32 {
    px(WORD_BODY + 2.0 * CARD_FRAME.0, scale)
}

/// The card window's top-left (`height` physical pixels tall) for the underline `anchor`: its body left-aligned with the
/// underline and 8 px below it, or above it when there is no room below inside `work` (the monitor's work area), as the
/// extension's card does; then kept inside `work`. Whether it is below.
pub fn card_spot(anchor: Rect, height: i32, work: Rect, scale: f64) -> (PhysicalPosition<i32>, bool) {
    spot(card_width(scale), anchor, height, work, scale)
}

/// `card_spot` for the word card, by the double-clicked word.
pub fn word_spot(anchor: Rect, height: i32, work: Rect, scale: f64) -> (PhysicalPosition<i32>, bool) {
    spot(word_width(scale), anchor, height, work, scale)
}

fn spot(w: i32, anchor: Rect, height: i32, work: Rect, scale: f64) -> (PhysicalPosition<i32>, bool) {
    let (fx, ftop, fbottom, gap) = (px(CARD_FRAME.0, scale), px(CARD_FRAME.1, scale), px(CARD_FRAME.2, scale), px(CARD_GAP, scale));
    let x = (anchor.left - fx).min(work.left + work.width - w).max(work.left);
    let below = anchor.top + anchor.height + gap - ftop;
    let above = anchor.top - gap + fbottom - height;
    let fits_below = below + height - fbottom <= work.top + work.height;
    let fits_above = above + ftop >= work.top;
    let (y, is_below) = if fits_below || !fits_above { (below, true) } else { (above, false) };
    (PhysicalPosition::new(x, y.min(work.top + work.height - height).max(work.top)), is_below)
}

/// The selection row's frame around its buttons (SelBar.svelte's padding: room for the shadow), and its gap from the selection and the
/// extension's rule for where it goes (content.js `updateRewriteButton`): `BAR_ABOVE_MIN` px of room above the selection.
const BAR_FRAME: f64 = 4.0;
const BAR_GAP: f64 = 8.0;
const BAR_ABOVE_MIN: f64 = 44.0;

/// The selection row window's top-left (`size` physical pixels, frame included) for the selection box `sel`: its buttons left-aligned
/// with the selection and 8 px above it, or 8 px below when the selection is within 44 px of the top of `work`, as the extension's
/// row; then kept inside `work`.
pub fn bar_spot(sel: Rect, size: (i32, i32), work: Rect, scale: f64) -> PhysicalPosition<i32> {
    let (f, gap) = (px(BAR_FRAME, scale), px(BAR_GAP, scale));
    let x = (sel.left - f).min(work.left + work.width - size.0).max(work.left);
    let y = if sel.top - work.top > px(BAR_ABOVE_MIN, scale) { sel.top - gap - size.1 + f } else { sel.top + sel.height + gap - f };
    PhysicalPosition::new(x, y.min(work.top + work.height - size.1).max(work.top))
}

/// The tray popup's body width and height at 100 % scale (the extension popup's 372 x 480), and the page's frame round it (room for its
/// shadow: Popup.svelte's padding). The window is body plus frame.
const POPUP_BODY: (f64, f64) = (372.0, 480.0);
const POPUP_FRAME: f64 = 10.0;

/// The popup window's size in physical pixels on a monitor at `scale` with work area `work`: never taller or wider than the work area (the
/// page's tabs scroll).
pub fn popup_size(scale: f64, work: Rect) -> (i32, i32) {
    (px(POPUP_BODY.0 + 2.0 * POPUP_FRAME, scale).min(work.width), px(POPUP_BODY.1 + 2.0 * POPUP_FRAME, scale).min(work.height))
}

/// The popup window's top-left (`size` physical pixels, frame included) for the tray icon at `icon`: centred on it, above it when the icon is
/// in the lower half of `work` (a taskbar along the bottom, the usual), else below it; then kept inside `work` (an icon at the screen's
/// edge, or a taskbar at the side).
pub fn popup_spot(icon: Rect, size: (i32, i32), work: Rect) -> PhysicalPosition<i32> {
    let x = icon.left + icon.width / 2 - size.0 / 2;
    let below = icon.top + icon.height / 2 < work.top + work.height / 2;
    let y = if below { icon.top + icon.height } else { icon.top - size.1 };
    clamp_to(PhysicalPosition::new(x, y), size, work)
}

/// `at` moved, never resized, so that a window of `size` (physical pixels) is inside `work`; a window bigger than `work` is pinned to its
/// top-left corner.
pub fn clamp_to(at: PhysicalPosition<i32>, size: (i32, i32), work: Rect) -> PhysicalPosition<i32> {
    PhysicalPosition::new(at.x.min(work.left + work.width - size.0).max(work.left), at.y.min(work.top + work.height - size.1).max(work.top))
}

/// `clamp_to` the work area (the taskbar left out) of the monitor holding most of the window at `at`, wherever the writer's own window
/// has gone: the pill and the panel follow it as it is dragged, and must never be carried off the screen with it. Unchanged when Windows
/// can't describe the monitor.
pub fn keep_inside(at: PhysicalPosition<i32>, size: (i32, i32)) -> PhysicalPosition<i32> {
    match work_area_for(Rect { left: at.x, top: at.y, width: size.0, height: size.1 }) {
        Some((work, _)) => clamp_to(at, size, work),
        None => at,
    }
}

/// The work area of the monitor holding most of `field`, and that monitor's scale; None if Windows can't say.
pub fn work_area_for(field: Rect) -> Option<(Rect, f64)> {
    let rect = RECT { left: field.left, top: field.top, right: field.left + field.width, bottom: field.top + field.height };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi_x, mut dpi_y) = (96, 96);
    unsafe {
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        // On failure the scale stays 1.0.
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    let w = info.rcWork;
    Some((Rect { left: w.left, top: w.top, width: w.right - w.left, height: w.bottom - w.top }, dpi_x as f64 / 96.0))
}

/// Whether the pill is up for `u`: whenever a field is checked (a quiet dot at 0 items); hidden for no field, a skipped one, or a pause.
pub fn pill_shows(u: &Update) -> bool {
    u.field.is_some() && !matches!(u.status, Status::Skipped(_) | Status::Paused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, width: i32, height: i32) -> Rect {
        Rect { left, top, width, height }
    }

    const WORK: Rect = Rect { left: 0, top: 0, width: 1920, height: 1040 };

    fn inside(outer: Rect, at: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
        at.x >= outer.left && at.y >= outer.top && at.x + size.width as i32 <= outer.left + outer.width && at.y + size.height as i32 <= outer.top + outer.height
    }

    #[test]
    fn the_selection_row_sits_above_the_selection_or_below_near_the_top() {
        // 100 %: 4 px frame, 8 px gap. Above: its buttons' bottom 8 px over the selection.
        let sel = r(300, 400, 200, 40);
        let at = bar_spot(sel, (260, 38), WORK, 1.0);
        assert_eq!((at.x, at.y), (296, 400 - 8 - 38 + 4));
        // Within 44 px of the work area's top: below the selection.
        let near = r(300, 30, 200, 40);
        let at = bar_spot(near, (260, 38), WORK, 1.0);
        assert_eq!(at.y, 30 + 40 + 8 - 4);
        // Exactly 44 px of room is still below (the extension's `rect.top > 44`); 45 is above.
        assert_eq!(bar_spot(r(300, 44, 50, 20), (260, 38), WORK, 1.0).y, 44 + 20 + 8 - 4);
        assert_eq!(bar_spot(r(300, 45, 50, 20), (260, 38), WORK, 1.0).y, 45 - 8 - 38 + 4);
    }

    #[test]
    fn the_selection_row_stays_inside_the_work_area_on_any_monitor_and_scale() {
        // Right edge: moved left. Left edge: not off the monitor.
        assert_eq!(bar_spot(r(1900, 400, 20, 20), (260, 38), WORK, 1.0).x, 1920 - 260);
        assert_eq!(bar_spot(r(0, 400, 20, 20), (260, 38), WORK, 1.0).x, 0);
        // A second monitor to the right, at 150 %: the room above and the gaps scale, and the row stays on that monitor.
        let work = r(1920, 0, 2560, 1400);
        let at = bar_spot(r(3000, 600, 90, 27), (390, 57), work, 1.5);
        assert_eq!((at.x, at.y), (3000 - 6, 600 - 12 - 57 + 6));
        assert_eq!(bar_spot(r(4470, 600, 10, 27), (390, 57), work, 1.5).x, 1920 + 2560 - 390);
        // Below with no room (a selection at the bottom edge): clamped in.
        let at = bar_spot(r(300, 20, 50, 1400), (260, 38), WORK, 1.0);
        assert!(at.y + 38 <= 1040 && at.y >= 0);
    }

    const ALL: &[Size] = &[Size::Full, Size::Compact, Size::Mini];
    const FIELD: Rect = Rect { left: 100, top: 100, width: 400, height: 200 };

    fn clear(_: Rect) -> Option<bool> {
        Some(false)
    }

    #[test]
    fn a_clear_field_gets_the_pill_inside_its_bottom_right_corner() {
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, ALL, clear), (PhysicalPosition::new(500 - 96 - 8, 300 - 30 - 8), Size::Full));
        // Scaled: the sizes and the gap grow with the monitor.
        assert_eq!(Size::Compact.px(1.5), PhysicalSize::new(93, 45));
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.5, &[Size::Compact], clear), (PhysicalPosition::new(500 - 93 - 12, 300 - 45 - 12), Size::Compact));
    }

    #[test]
    fn a_line_of_text_there_moves_the_pill() {
        // A line along the bottom: the top-right corner next.
        let line = r(110, 260, 380, 20);
        assert_eq!(pill_spot(FIELD, &[line], WORK, 1.0, ALL, clear), (PhysicalPosition::new(396, 108), Size::Full));
        // Lines at the top and the bottom, short ones on the left: the bottom-left corner is clear.
        let lines = [r(110, 104, 380, 20), r(300, 260, 190, 20)];
        assert_eq!(pill_spot(FIELD, &lines, WORK, 1.0, ALL, clear), (PhysicalPosition::new(108, 262), Size::Full));
        // A line 5 px away is clear; 3 px away is not (4 px margin left and right).
        let beside = |gap: i32| r(500 - 96 - 8 - gap - 50, 264, 50, 20);
        assert_eq!(pill_spot(FIELD, &[beside(5)], WORK, 1.0, ALL, clear).0, PhysicalPosition::new(396, 262));
        assert_ne!(pill_spot(FIELD, &[beside(3)], WORK, 1.0, ALL, clear).0, PhysicalPosition::new(396, 262));
    }

    #[test]
    fn a_control_there_moves_the_pill() {
        // The app's buttons along the field's bottom edge (a chat box's Send).
        let asked = std::cell::RefCell::new(vec![]);
        let covers = |s: Rect| {
            asked.borrow_mut().push(s);
            Some(s.top + s.height > 250)
        };
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, ALL, covers), (PhysicalPosition::new(396, 108), Size::Full));
        // Asked about each spot it considered, with the pill's size.
        assert_eq!(asked.borrow()[0], r(396, 262, 96, 30));
    }

    #[test]
    fn a_covers_timeout_uses_the_small_fallback_and_asks_no_more() {
        // An unknown spot must not be treated as a verified place for the full pill.
        let asked = std::cell::Cell::new(0);
        let covers = |_: Rect| {
            asked.set(asked.get() + 1);
            if asked.get() == 1 { Some(true) } else { None }
        };
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, ALL, covers).1, Size::Mini);
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn the_word_count_setting_tries_the_wide_pill_first_and_falls_back_to_the_others() {
        assert_eq!(Size::choices(3, true), &[Size::Wide, Size::Full, Size::Compact, Size::Mini]);
        assert_eq!(Size::choices(0, true), &[Size::Wide, Size::Compact, Size::Mini]);
        assert_eq!(Size::choices(3, false), &[Size::Full, Size::Compact, Size::Mini]);
        assert_eq!(Size::Wide.px(1.0), PhysicalSize::new(300, 30));
        // A clear field gets it in its corner; a narrow field (no room for 300 px) gets the next size down.
        let wide = Size::choices(3, true);
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, wide, clear), (PhysicalPosition::new(500 - 300 - 8, 300 - 30 - 8), Size::Wide));
        let (cramped, lines): (Rect, Vec<Rect>) = (r(0, 0, 400, 100), (0..5).map(|i| r(0, i * 20, 320, 20)).collect());
        assert_eq!(pill_spot(cramped, &lines, cramped, 1.0, wide, clear).1, Size::Compact, "text across the field: the wide pill doesn't fit, the compact one does");
    }

    /// The mic (Dictation on): shown while the pill is hovered or focused, or dictating. The window grows by the mic's width (16 px: Compact
    /// stays under the 80 px that picks the full layout) and the right or left edge stays; nothing clear for it: the plain sizes, as before.
    #[test]
    fn the_mic_widens_the_pill_and_falls_back_to_the_plain_sizes_when_cramped() {
        assert_eq!((Size::FullMic.px(1.0), Size::CompactMic.px(1.0), Size::WideMic.px(2.0)), (PhysicalSize::new(112, 30), PhysicalSize::new(78, 30), PhysicalSize::new(632, 60)));
        assert!(Size::CompactMic.px(1.0).width < 80, "the compact layout's media query still applies");
        assert_eq!([Size::Wide, Size::WideMic, Size::Full, Size::FullMic, Size::Compact, Size::CompactMic, Size::Mini].map(Size::has_mic), [false, true, false, true, false, true, false]);
        assert_eq!(Size::choices_with_mic(3, false), &[Size::FullMic, Size::CompactMic, Size::Full, Size::Compact, Size::Mini]);
        assert_eq!(Size::choices_with_mic(0, false), &[Size::CompactMic, Size::Compact, Size::Mini]);
        assert_eq!(Size::choices_with_mic(3, true), &[Size::WideMic, Size::FullMic, Size::CompactMic, Size::Wide, Size::Full, Size::Compact, Size::Mini]);
        // Room: the corner, as for the plain pill, with its right edge where it was.
        let (at, size) = pill_spot(FIELD, &[], WORK, 1.0, Size::choices_with_mic(3, false), clear);
        assert_eq!((at, size), (PhysicalPosition::new(500 - 112 - 8, 300 - 30 - 8), Size::FullMic));
        // A field with text across it and 80 px free at the right: the mic's pill doesn't fit; the plain compact one (62) does.
        let (cramped, lines): (Rect, Vec<Rect>) = (r(0, 0, 400, 100), (0..5).map(|i| r(0, i * 20, 320, 20)).collect());
        assert_eq!(pill_spot(cramped, &lines, cramped, 1.0, Size::choices_with_mic(3, false), clear).1, Size::Compact);
        // Nothing clear at all: the chip, with no mic.
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, Size::choices_with_mic(3, false), |_| Some(true)).1, Size::Mini);
    }

    #[test]
    fn a_selection_gets_the_wide_pill_even_with_the_word_count_setting_off() {
        assert!(!wide_pill(false, false));
        assert!(wide_pill(true, false), "the setting");
        assert!(wide_pill(false, true), "a selection: its count shows");
        assert!(wide_pill(true, true));
    }

    #[test]
    fn a_cramped_field_gets_a_smaller_pill() {
        // Text on every line but the last 60 px of each, and no room outside (the field fills the work area).
        let field = r(0, 0, 400, 100);
        let lines: Vec<Rect> = (0..5).map(|i| r(0, i * 20, 320, 20)).collect();
        assert_eq!(pill_spot(field, &lines, field, 1.0, ALL, clear), (PhysicalPosition::new(400 - 62 - 8, 100 - 30 - 8), Size::Compact));
        // 0 suggestions: no words, so the compact dot even when there is room.
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, Size::choices(0, false), clear).1, Size::Compact);
    }

    #[test]
    fn with_nowhere_clear_the_pill_is_a_chip_in_the_bottom_right_corner() {
        assert_eq!(pill_spot(FIELD, &[], WORK, 1.0, ALL, |_| Some(true)), (PhysicalPosition::new(500 - 28 - 4, 300 - 20 - 4), Size::Mini));
    }

    #[test]
    fn the_pill_is_always_inside_the_work_area() {
        // A second monitor's work area, not at the origin, and fields partly off each edge (and off all of them).
        let work = r(1920, 40, 2560, 1400);
        for field in [r(1800, 300, 400, 50), r(4300, 300, 400, 50), r(2000, 0, 400, 50), r(2000, 1420, 400, 50), r(1000, -100, 5000, 2000), r(4400, 1430, 50, 10)] {
            for scale in [1.0, 1.5] {
                for covers in [clear as fn(Rect) -> Option<bool>, |_| Some(true), |_| None] {
                    let (at, size) = pill_spot(field, &[field], work, scale, ALL, covers);
                    assert!(inside(work, at, size.px(scale)), "{field:?} at {scale}: the pill at {at:?} is outside {work:?}");
                }
            }
        }
    }

    /// A pill (the compact one, 62 x 30 at 100 %) with its top-left at (x, y).
    fn pill_at(x: i32, y: i32, scale: f64) -> Rect {
        let s = Size::Compact.px(scale);
        r(x, y, s.width as i32, s.height as i32)
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.left < b.left + b.width && b.left < a.left + a.width && a.top < b.top + b.height && b.top < a.top + a.height
    }

    #[test]
    fn the_panel_opens_above_the_pill_then_below_then_beside() {
        // Room above: above, right-aligned with a pill in the right half and left-aligned with one in the left half.
        let p = pill_at(1500, 600, 1.0);
        let spot = panel_spot(p, 300, WORK, 1.0, None);
        assert_eq!((spot.side, spot.height, spot.at), (Side::Above, 300, PhysicalPosition::new(1500 + 62 - 380, 600 - 300)));
        let spot = panel_spot(pill_at(200, 600, 1.0), 300, WORK, 1.0, None);
        assert_eq!((spot.side, spot.at), (Side::Above, PhysicalPosition::new(200, 300)));
        // Near the top: not enough room above, so below the pill.
        let spot = panel_spot(pill_at(1500, 100, 1.0), 300, WORK, 1.0, None);
        assert_eq!((spot.side, spot.at.y), (Side::Below, 130));
        // Tall content with room above and below for neither: beside the pill, on the side with room for its width, top-aligned (moved up to fit).
        let spot = panel_spot(pill_at(1000, 500, 1.0), 800, WORK, 1.0, None);
        assert_eq!((spot.side, spot.height, spot.at), (Side::Right, 800, PhysicalPosition::new(1062, 240)));
        let spot = panel_spot(pill_at(1500, 500, 1.0), 800, WORK, 1.0, None);
        assert_eq!((spot.side, spot.at.x), (Side::Left, 1500 - 380), "no room for 380 px on the right of a pill at 1500: the left");
        // Content taller than the work area: as tall as the work area, beside the pill, scrolling.
        let spot = panel_spot(pill_at(1000, 500, 1.0), 5000, WORK, 1.0, None);
        assert_eq!((spot.side, spot.height, spot.at.y), (Side::Right, 1040, 0));
    }

    #[test]
    fn a_panel_keeps_its_side_while_it_still_fits_and_shows_most_of_its_content_when_nothing_does() {
        let p = pill_at(1500, 600, 1.0);
        // Opened below (a tall list); once it shrinks it could go above, but stays.
        assert_eq!(panel_spot(p, 300, WORK, 1.0, Some(Side::Below)).side, Side::Below);
        // Its side no longer holds it: another side is chosen.
        assert_eq!(panel_spot(p, 500, WORK, 1.0, Some(Side::Below)).side, Side::Above);
        // A pill in a short work area: neither above nor below holds 600, nor does beside (shorter work area): the side showing most.
        let short = r(0, 0, 1280, 500);
        let spot = panel_spot(pill_at(600, 240, 1.0), 600, short, 1.0, None);
        assert_eq!((spot.side, spot.height), (Side::Right, 500));
        // A work area too narrow for beside: above or below, whichever shows more.
        let narrow = r(0, 0, 400, 900);
        let spot = panel_spot(pill_at(100, 600, 1.0), 800, narrow, 1.0, None);
        assert_eq!((spot.side, spot.height), (Side::Above, 600));
    }

    #[test]
    fn the_panel_is_never_taller_than_the_work_area() {
        assert_eq!(panel_height(300.0, 1.5, WORK), 450);
        assert_eq!(panel_height(900.0, 1.5, WORK), 1040);
        for content in [100, 900, 3000] {
            assert!(panel_spot(pill_at(500, 500, 1.0), content, WORK, 1.0, None).height <= WORK.height);
        }
        assert_eq!(panel_width(1.0), 380);
        assert_eq!(panel_width(1.5), 570);
    }

    /// Taskbars on each edge of a 1920 x 1080 screen (work area = the rest), the screen at 100, 125 and 150 % (so 1920 / 1536 / 1280 logical),
    /// and a second monitor beside it at 150 %: pills near every corner and the middle of each edge, and contents from a line to a very long list.
    #[test]
    fn the_panel_is_inside_the_work_area_and_off_the_pill_for_every_taskbar_corner_scale_and_monitor() {
        let screens: [(&str, Rect, f64); 7] = [
            ("taskbar bottom", r(0, 0, 1920, 1040), 1.0),
            ("taskbar top", r(0, 40, 1920, 1040), 1.25),
            ("taskbar left", r(60, 0, 1860, 1080), 1.5),
            ("taskbar right", r(0, 0, 1860, 1080), 1.0),
            ("second monitor", r(1920, 0, 2560, 1400), 1.5),
            ("left monitor", r(-1920, 40, 1920, 1040), 1.25),
            ("small laptop", r(0, 0, 1280, 672), 1.5),
        ];
        for (name, work, scale) in screens {
            let w = panel_width(scale);
            let (l, t, rt, b) = (work.left, work.top, work.left + work.width, work.top + work.height);
            let pill = pill_at(0, 0, scale);
            let spots = [(l + 4, t + 4), (rt - pill.width - 4, t + 4), (l + 4, b - pill.height - 4), (rt - pill.width - 4, b - pill.height - 4), ((l + rt) / 2, t + 4), ((l + rt) / 2, b - pill.height - 4), (l + 4, (t + b) / 2), (rt - pill.width - 4, (t + b) / 2), ((l + rt) / 2, (t + b) / 2)];
            for (x, y) in spots {
                let pill = pill_at(x, y, scale);
                for css in [40.0, 220.0, 520.0, 900.0, 5000.0] {
                    let content = (css * scale).ceil() as i32;
                    let spot = panel_spot(pill, content, work, scale, None);
                    let win = r(spot.at.x, spot.at.y, w.min(work.width), spot.height);
                    let said = format!("{name}: a pill at ({x}, {y}), content {content}: {spot:?}");
                    assert!(win.left >= l && win.top >= t && win.left + win.width <= rt && win.top + win.height <= b, "outside the work area: {said}");
                    assert!(!overlaps(win, pill), "covers the pill: {said}");
                    assert!(spot.height <= content.min(work.height) && spot.height > 0, "{said}");
                    // It shows everything when any side can hold it (a side beside the pill holds up to the work area's height).
                    let holds = [Side::Above, Side::Below, Side::Right, Side::Left].into_iter().any(|s| {
                        let again = panel_spot(pill, content, work, scale, Some(s));
                        again.side == s && again.height == content
                    });
                    assert_eq!(spot.height == content, holds, "{said}");
                }
            }
        }
    }

    #[test]
    fn the_screenshots_scenes_are_placed_as_the_pictures_show_them() {
        // ui-test/panel-test.ts `screen()`: a 1280 x 720 screen with a 40 px taskbar along the bottom, the compact pill at 100 %, a 520 px panel.
        let work = r(0, 0, 1280, 680);
        let scene = |x: i32, y: i32, content: i32| panel_spot(r(x, y, 62, 30), content, work, 1.0, None);
        // Near the bottom of the screen: above the pill, right-aligned with it.
        let spot = scene(1100, 636, 520);
        assert_eq!((spot.side, spot.at, spot.height), (Side::Above, PhysicalPosition::new(1100 + 62 - 380, 636 - 520), 520));
        // The pill at the right edge: no room above or below or on its right, so to its left, moved up to fit.
        let spot = scene(1212, 300, 520);
        assert_eq!((spot.side, spot.at, spot.height), (Side::Left, PhysicalPosition::new(1212 - 380, 160), 520));
        // The corner: above, right-aligned, and inside the work area.
        let spot = scene(1206, 630, 520);
        assert_eq!((spot.side, spot.at), (Side::Above, PhysicalPosition::new(1206 + 62 - 380, 110)));
        // A very long list: the side that shows most of it, as tall as that side allows, scrolling.
        let spot = scene(1100, 636, 2000);
        assert_eq!((spot.side, spot.height), (Side::Left, 680));
    }

    #[test]
    fn the_panel_opens_on_the_pills_own_monitor_whatever_the_taskbar() {
        // A taskbar on the left: a pill at its edge opens its panel to its right, not under the taskbar.
        let work = r(60, 0, 1860, 1080);
        let spot = panel_spot(pill_at(64, 500, 1.0), 900, work, 1.0, None);
        assert_eq!((spot.side, spot.at.x >= 60), (Side::Right, true));
        // A taskbar along the top: a pill just under it opens below.
        let top = r(0, 40, 1920, 1040);
        let spot = panel_spot(pill_at(900, 44, 1.0), 300, top, 1.0, None);
        assert_eq!((spot.side, spot.at.y), (Side::Below, 74));
        // Along the bottom: a pill just over it opens above.
        let spot = panel_spot(pill_at(900, 1000, 1.0), 300, WORK, 1.0, None);
        assert_eq!((spot.side, spot.at.y), (Side::Above, 700));
    }

    #[test]
    fn the_card_opens_below_its_underline_with_its_body_on_the_words() {
        let underline = r(300, 400, 80, 18);
        let (at, below) = card_spot(underline, 200, WORK, 1.0);
        // Body 8 px under the underline (the window's 4 px frame above it), left edges level (8 px frame).
        assert_eq!((at, below), (PhysicalPosition::new(300 - 8, 400 + 18 + 8 - 4), true));
        assert_eq!(card_width(1.0), 336);
        assert_eq!(card_width(1.5), 504);
    }

    #[test]
    fn near_the_bottom_of_the_monitor_it_opens_above() {
        let underline = r(300, 940, 80, 18);
        let (at, below) = card_spot(underline, 200, WORK, 1.0);
        assert!(!below);
        // Its body (without the 20 px under it) ends 8 px above the underline.
        assert_eq!(at.y + 200 - 20, 940 - 8);
    }

    #[test]
    fn the_word_card_is_the_extensions_width_and_stays_on_the_screen() {
        assert_eq!(word_width(1.0), 376, "a 360 px card and its frame");
        let (at, _) = word_spot(r(WORK.left + WORK.width - 20, 300, 16, 18), 300, WORK, 1.0);
        assert_eq!(at.x + word_width(1.0), WORK.left + WORK.width, "pushed in from the right edge");
    }

    #[test]
    fn it_slides_in_from_the_right_edge_and_never_leaves_the_work_area() {
        assert_eq!(card_spot(r(1900, 100, 20, 18), 200, WORK, 1.0).0.x, 1920 - 336);
        // A second monitor, to the right of the first and lower, at scale 1.5: every underline in or beside its work area gets a
        // card inside that work area, so it is on the monitor the underline is on.
        let work = r(1920, 40, 2560, 1400);
        for underline in [r(1925, 50, 60, 27), r(4400, 600, 80, 27), r(3000, 1400, 80, 27), r(3000, 45, 80, 27), r(4470, 1420, 10, 27)] {
            for height in [300, 780] {
                let (at, _) = card_spot(underline, height, work, 1.5);
                assert!(inside(work, at, PhysicalSize::new(card_width(1.5) as u32, height as u32)), "{underline:?}: the card at {at:?} is outside {work:?}");
            }
        }
        let (at, below) = card_spot(r(3000, 600, 90, 27), 300, work, 1.5);
        assert_eq!((at, below), (PhysicalPosition::new(3000 - 12, 600 + 27 + 12 - 6), true), "frame and gap scale with the monitor");
    }

    #[test]
    fn the_pill_stays_up_while_a_field_is_checked() {
        use nitpicky_win::field::FieldInfo;
        use nitpicky_win::session::Item;
        let field = Some(FieldInfo { app: "notepad.exe".into(), rect: r(0, 0, 10, 10), box_id: None });
        let item = Item { id: 1, start: 0, end: 1, original: "a".into(), replacement: "b".into(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() };
        let u = |field: Option<FieldInfo>, items: Vec<Item>, status| Update { field, items, status, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() };
        // A quiet dot at 0 items: shown through the checks and after them, so it doesn't pop in and out on every pause.
        for status in [Status::Idle, Status::Checking, Status::Careful, Status::Done { partial: false }, Status::Error("x".into())] {
            assert!(pill_shows(&u(field.clone(), vec![], status.clone())), "{status:?} with 0 items");
        }
        assert!(pill_shows(&u(field.clone(), vec![item.clone()], Status::Done { partial: false })));
        assert!(!pill_shows(&u(None, vec![item.clone()], Status::Done { partial: false })));
        assert!(!pill_shows(&u(field.clone(), vec![], Status::Skipped("Not checked".into()))));
        assert!(!pill_shows(&u(field, vec![], Status::Paused)));
    }
    /// The monitors the tests below put things near the edges of: a taskbar along the bottom of the first (work area 1040 of 1080), a
    /// second at 150 % to its right, and a third on the left at 100 % with its taskbar along the top (so its work area starts at y 40).
    const MONITORS: [(Rect, f64); 3] = [
        (Rect { left: 0, top: 0, width: 1920, height: 1040 }, 1.0),
        (Rect { left: 1920, top: 0, width: 2560, height: 1400 }, 1.5),
        (Rect { left: -1920, top: 40, width: 1920, height: 1040 }, 1.0),
    ];

    /// Anchors (a field, an underline or a selection) in every corner and the middle of each edge of `work`, and a little outside it.
    fn anchors(work: Rect) -> Vec<Rect> {
        let (l, t, r_, b) = (work.left, work.top, work.left + work.width, work.top + work.height);
        let mut all = vec![];
        for x in [l - 30, l, l + 5, (l + r_) / 2, r_ - 80, r_ - 10, r_ + 20] {
            for y in [t - 30, t, t + 5, (t + b) / 2, b - 40, b - 10, b + 20] {
                all.push(r(x, y, 70, 22));
            }
        }
        all
    }

    #[test]
    fn nothing_the_app_shows_is_ever_cut_off_by_a_screen_edge_or_the_taskbar() {
        for &(work, scale) in &MONITORS {
            for anchor in anchors(work) {
                let in_work = |what: &str, at: PhysicalPosition<i32>, w: i32, h: i32| {
                    assert!(at.x >= work.left && at.y >= work.top && at.x + w <= work.left + work.width && at.y + h <= work.top + work.height, "{what} at {at:?} {w}x{h} for {anchor:?} on {work:?} at {scale}");
                };
                // The pill, whatever field it is for (a field that overhangs the screen included).
                let field = r(anchor.left, anchor.top, 400, 300);
                for sizes in [Size::choices(0, false), Size::choices(5, false)] {
                    let (at, size) = pill_spot(field, &[], work, scale, sizes, |_| Some(false));
                    let s = size.px(scale);
                    in_work("pill", at, s.width as i32, s.height as i32);
                }
                // The panel beside a pill that is inside the work area, at the tallest it can be.
                let (at, size) = pill_spot(field, &[], work, scale, Size::choices(3, false), |_| Some(false));
                let s = size.px(scale);
                let pill = r(at.x, at.y, s.width as i32, s.height as i32);
                for css in [60.0, 380.0, 5000.0] {
                    let spot = panel_spot(pill, panel_height(css, scale, work), work, scale, None);
                    in_work("panel", spot.at, panel_width(scale).min(work.width), spot.height);
                    // The card by an underline (a word card too), and the selection row.
                    let h = panel_height(css, scale, work);
                    in_work("card", card_spot(anchor, h, work, scale).0, card_width(scale), h);
                }
                in_work("selection row", bar_spot(anchor, (px(260.0, scale), px(38.0, scale)), work, scale), px(260.0, scale), px(38.0, scale));
            }
        }
    }

    #[test]
    fn a_card_opens_above_its_anchor_when_there_is_no_room_below_and_below_when_there_is() {
        for &(work, scale) in &MONITORS {
            let h = (200.0 * scale) as i32;
            let (bottom, top) = (work.top + work.height, work.top);
            // On the last line above the taskbar: not enough room below, plenty above.
            let near_bottom = r(work.left + 100, bottom - px(22.0, scale) - 4, 70, px(22.0, scale));
            let (at, below) = card_spot(near_bottom, h, work, scale);
            assert!(!below && at.y + h - px(CARD_FRAME.2, scale) <= near_bottom.top, "{work:?}: {at:?} should be above {near_bottom:?}");
            // Right under the top edge: below.
            let near_top = r(work.left + 100, top + 2, 70, px(22.0, scale));
            let (at, below) = card_spot(near_top, h, work, scale);
            assert!(below && at.y >= near_top.top + near_top.height, "{work:?}: {at:?} should be below {near_top:?}");
        }
    }

    #[test]
    fn the_popup_sits_above_a_tray_icon_on_the_taskbar_and_below_one_in_a_top_taskbar() {
        let size = (392, 500);
        // A taskbar along the bottom (work area 1040 of 1080): the icon at its right end; the popup centred on it and above.
        let icon = r(1700, 1040, 24, 40);
        let at = popup_spot(icon, size, WORK);
        assert_eq!((at.x, at.y), (1712 - 196, 1040 - 500));
        // A taskbar along the top (work area starts at y 40): below the icon.
        let top = r(0, 40, 1920, 1040);
        let at = popup_spot(r(1700, 0, 24, 40), size, top);
        assert_eq!((at.x, at.y), (1712 - 196, 40));
    }

    #[test]
    fn the_popup_is_always_inside_the_work_area_on_any_monitor_and_scale() {
        for &(work, scale) in &MONITORS {
            let size = popup_size(scale, work);
            for icon in anchors(work) {
                let at = popup_spot(icon, size, work);
                assert!(at.x >= work.left && at.y >= work.top && at.x + size.0 <= work.left + work.width && at.y + size.1 <= work.top + work.height, "{icon:?} on {work:?} at {scale}: the popup at {at:?} {size:?}");
            }
        }
    }

    #[test]
    fn the_popup_is_never_bigger_than_a_small_work_area() {
        // 372 + frame at 150 % is 588 wide, 750 tall: a 1280 x 566 work area (768 px at 125 %) takes it down to 566 tall.
        let small = r(0, 0, 1280, 566);
        assert_eq!(popup_size(1.0, WORK), (392, 500));
        assert_eq!(popup_size(1.5, WORK), (588, 750));
        assert_eq!(popup_size(1.25, small), (490, 566));
        let at = popup_spot(r(1200, 540, 24, 26), popup_size(1.25, small), small);
        assert_eq!(at.y, 0);
    }

    #[test]
    fn a_window_dragged_off_the_screen_does_not_take_the_pill_or_the_panel_with_it() {
        let size = (96, 30);
        for &(work, _) in &MONITORS {
            let (right, bottom) = (work.left + work.width, work.top + work.height);
            // Past each edge and the taskbar: back inside, on the same side.
            assert_eq!(clamp_to(PhysicalPosition::new(right - 20, 300), size, work).x, right - 96);
            assert_eq!(clamp_to(PhysicalPosition::new(work.left - 50, 300), size, work).x, work.left);
            assert_eq!(clamp_to(PhysicalPosition::new(300, bottom - 5), size, work).y, bottom - 30);
            assert_eq!(clamp_to(PhysicalPosition::new(300, work.top - 9), size, work).y, work.top);
            // Already inside: untouched.
            let inside = PhysicalPosition::new(work.left + 100, work.top + 100);
            assert_eq!(clamp_to(inside, size, work), inside);
            // Bigger than the work area: pinned to its top-left, never panicking.
            assert_eq!(clamp_to(PhysicalPosition::new(work.left + 3, work.top + 3), (work.width + 10, work.height + 10), work), PhysicalPosition::new(work.left, work.top));
        }
    }
}
