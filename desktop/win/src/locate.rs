//! A suggestion's words in the field, verified against the read, and their place on screen; the field's visible lines; and
//! whether a spot for the pill covers one of the app's controls.

use crate::field::{clone_range, collapse, uia, Base, Field, Inner, Read, Rect, Ui};
use crate::units::{room, span_candidates};
use uiautomation::patterns::{UITextPattern, UITextRange};
use uiautomation::types::{ControlType, Point, TextPatternRangeEndpoint::{End, Start}, TextUnit};
use uiautomation::variants::SafeArray;
use std::cell::{Cell, OnceCell};
use uiautomation::UIElement;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Accessibility::IUIAutomationTextRange;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, WindowFromPoint, GA_ROOT};

/// Some words of the field, found and verified by `Field::range`.
pub struct Range(pub(crate) UITextRange);

impl Range {
    /// An error stays an error: "" would pass for an insertion's (empty) words.
    pub fn text(&self) -> Result<String, String> {
        self.0.get_text(-1).map_err(uia)
    }

    /// Where these words are on screen, one rect per line (one UI Automation call); empty when off screen, None when UI
    /// Automation failed (a busy or hung app's timeout).
    pub fn rects(&self) -> Option<Vec<Rect>> {
        try_bounds(&self.0)
    }

    /// Makes these words the field's selection.
    pub fn select(&self) -> Result<(), String> {
        self.0.select().map_err(uia)
    }
}

impl Field {
    /// A degenerate range where `read.text` starts.
    fn base(&self, read: &Read) -> Result<UITextRange, String> {
        match &read.base {
            Base::Paragraph(r) => clone_range(r),
            Base::Chars(_) => Err("not a UI Automation read".into()),
            Base::Document => {
                let Inner::Uia { element, .. } = &self.inner else { return Err("not a UI Automation field".into()) };
                let r = element.get_pattern::<UITextPattern>().map_err(uia)?.get_document_range().map_err(uia)?;
                collapse(&r)?;
                Ok(r)
            }
        }
    }

    /// Characters `start..end` of `read.text` in the field, or None when the field no longer
    /// holds them there. Tries each unit count `units::span_candidates` offers; a match needs the
    /// same text and, with `check_prefix`, the same text from `read.text`'s start up to it.
    /// A zero-length span (an insertion) matches on the prefix alone, `check_prefix` or not.
    ///
    /// UI Automation fields only: a PowerPoint box always gives None (`rects` and `apply`
    /// find its words through COM).
    ///
    /// Any UI Automation error (a hung app's timeout) gives up at once rather than trying the
    /// next count, so one hung field costs one timeout.
    pub fn range(&self, read: &Read, start: usize, end: usize, check_prefix: bool) -> Option<Range> {
        if start > end || end > read.text.chars().count() {
            return None;
        }
        let want: String = read.text.chars().skip(start).take(end - start).collect();
        let prefix: String = read.text.chars().take(start).collect();
        let check_prefix = check_prefix || start == end;
        let base = self.base(read).ok()?;
        for (sc, ec) in span_candidates(&read.text, start, end) {
            let (sc, ec) = (i32::try_from(sc).ok()?, i32::try_from(ec).ok()?);
            let r = clone_range(&base).ok()?;
            // The end first: moving the start past the end would drag the end along.
            if r.move_endpoint_by_unit(End, TextUnit::Character, ec).ok()? != ec
                || r.move_endpoint_by_unit(Start, TextUnit::Character, sc).ok()? != sc
                || r.get_text(room(end - start)).ok()? != want
            {
                continue;
            }
            if check_prefix {
                let p = clone_range(&base).ok()?;
                p.move_endpoint_by_range(End, &r, Start).ok()?;
                if p.get_text(room(start)).ok()? != prefix {
                    continue;
                }
            }
            return Some(Range(r));
        }
        None
    }

    /// Where the caret is in `read.text`, in characters, when nothing is selected; None with a selection, in PowerPoint, or on any
    /// error (a hung app's timeout). One UI Automation read of the selection and one of the text before it: made when a mouse click
    /// ends (the cards, hover.rs), never on a timer.
    pub fn caret(&self, read: &Read) -> Option<usize> {
        let Inner::Uia { element, .. } = &self.inner else { return None };
        let sel = element.get_pattern::<UITextPattern>().ok()?.get_selection().ok()?.into_iter().next()?;
        if !sel.get_text(1).ok()?.is_empty() {
            return None;
        }
        let before = clone_range(&self.base(read).ok()?).ok()?;
        before.move_endpoint_by_range(End, &sel, Start).ok()?;
        let chars = read.text.chars().count();
        Some(before.get_text(room(chars)).ok()?.chars().count()).filter(|n| *n <= chars)
    }

    /// Where the selection is in `read.text`, in characters (start, end); None with nothing selected, in PowerPoint, or on any error. The same two reads
    /// as `caret`, made only when the pill asks for the selection's count (a pause after an update), never on a timer.
    pub fn selection_span(&self, read: &Read) -> Option<(usize, usize)> {
        let Inner::Uia { element, .. } = &self.inner else { return None };
        let sel = element.get_pattern::<UITextPattern>().ok()?.get_selection().ok()?.into_iter().next()?;
        let chars = read.text.chars().count();
        let len = sel.get_text(room(chars)).ok()?.chars().count();
        let before = clone_range(&self.base(read).ok()?).ok()?;
        before.move_endpoint_by_range(End, &sel, Start).ok()?;
        let start = before.get_text(room(chars)).ok()?.chars().count();
        Some((start, start + len)).filter(|(s, e)| s < e && *e <= chars)
    }

    /// The field's visible lines of text on screen, one rect per line: the geometry of its TextPattern's visible ranges, never
    /// their text. Empty for PowerPoint, or on any error.
    // ponytail: PowerPoint's lines could come through COM (TextRange.Lines' BoundLeft/Top/Width/Height) if the pill sits on them.
    pub fn lines(&self) -> Vec<Rect> {
        let Inner::Uia { element, .. } = &self.inner else { return vec![] };
        let Ok(ranges) = element.get_pattern::<UITextPattern>().and_then(|tp| tp.get_visible_ranges()) else { return vec![] };
        // An empty line's rect is 0 or 1 px wide (the extension's textLines drops those too).
        ranges.iter().flat_map(bounds).filter(|r| r.width > 1 && r.height > 1).collect()
    }

    /// The span's rectangles on screen, one per line; empty when not found or off screen.
    pub fn rects(&self, read: &Read, start: usize, end: usize) -> Vec<Rect> {
        self.located(read, start, end).0
    }

    /// `rects`, with the words' range (a UI Automation field's: `scroll::Anchors` measures a scroll by it).
    pub fn located(&self, read: &Read, start: usize, end: usize) -> (Vec<Rect>, Option<Range>) {
        if let Inner::PowerPoint(b) = &self.inner {
            return (b.rects(read, start, end), None);
        }
        let Some(r) = self.range(read, start, end, false) else { return (vec![], None) };
        (bounds(&r.0), Some(r))
    }
}

/// A range's rectangles on screen, one per line (none on an error).
fn bounds(r: &UITextRange) -> Vec<Rect> {
    try_bounds(r).unwrap_or_default()
}

/// A range's rectangles on screen, one per line; None when UI Automation failed.
fn try_bounds(r: &UITextRange) -> Option<Vec<Rect>> {
    let raw: &IUIAutomationTextRange = r.as_ref();
    // [left, top, width, height] per line, as doubles.
    let sa = unsafe { raw.GetBoundingRectangles() }.ok()?;
    let v: Vec<f64> = SafeArray::from(sa).try_into().unwrap_or_default();
    let px = |d: f64| d.round() as i32;
    Some(v.as_chunks::<4>().0.iter().map(|&[l, t, w, h]| Rect { left: px(l), top: px(t), width: px(w), height: px(h) }).collect())
}

/// What people click that the pill must not cover (the extension's PAGE_CONTROL).
const CONTROLS: [ControlType; 7] =
    [ControlType::Button, ControlType::Hyperlink, ControlType::MenuItem, ControlType::Edit, ControlType::CheckBox, ControlType::ComboBox, ControlType::TabItem];

/// Whether the pill at `spot` would cover one of the app's controls: the element under each corner (2 px in) and the centre,
/// other than the field, its ancestors and descendants, is a button, link, menu item, edit, check box, combo box or tab item.
/// Only points in the writer's window are asked about (`is_control`). The spec's one exception to "only the focused text
/// box": of each element only its *control type* is asked, and its parent chain compared with the field; never a name, value
/// or text. Our own pill is made click-through by the app around the check, so they're seen through. None: UI Automation
/// failed (a hung app's timeout) before a control was found.
pub(crate) fn covers_control(ui: &Ui, field: &Field, ancestors: &[UIElement], spot: Rect) -> Option<bool> {
    let (l, t, r, b) = (spot.left + 2, spot.top + 2, spot.left + spot.width - 2, spot.top + spot.height - 2);
    let window = field.window();
    for (x, y) in [(l, t), (r, t), (l, b), (r, b), ((l + r) / 2, (t + b) / 2)] {
        let in_window = root_at(x, y) == window;
        let (element, failed) = (OnceCell::new(), Cell::new(false));
        let kind = || match ui.auto.element_from_point(Point::new(x, y)) {
            Ok(e) => element.get_or_init(|| e).get_control_type().ok(),
            Err(_) => {
                failed.set(true);
                None
            }
        };
        let part_of_field = || element.get().is_some_and(|e| part_of(ui, field.element(), ancestors, e));
        // Asked again after ElementFromPoint: if our pill came back meanwhile, the element may be its button.
        let its_window_is_the_writers = || root_at(x, y) == window;
        if is_control(in_window, kind, part_of_field, its_window_is_the_writers) {
            return Some(true);
        }
        // A hung app's timeout gives up at once: one timeout, not five.
        if failed.get() {
            return None;
        }
    }
    Some(false)
}

/// The covers decision for one point: a control other than the field, looked for only inside the writer's window (other
/// windows are answered without UI Automation). The closures ask Windows, so each runs only when needed. The window at the
/// point is asked again after ElementFromPoint: our pill can come back under the point in between (tao re-applies the
/// window's styles when it shows it), and its WebView2 button must not count.
fn is_control(in_field_window: bool, kind: impl FnOnce() -> Option<ControlType>, part_of_field: impl FnOnce() -> bool, its_window_is_the_writers: impl FnOnce() -> bool) -> bool {
    in_field_window && kind().is_some_and(|k| CONTROLS.contains(&k)) && !part_of_field() && its_window_is_the_writers()
}

/// The top-level window at screen point (x, y).
fn root_at(x: i32, y: i32) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }
}

/// The field's ancestors in the raw view (32 levels at most), for `part_of`.
pub(crate) fn ancestors_of(ui: &Ui, field: &UIElement) -> Vec<UIElement> {
    let Ok(walker) = ui.auto.get_raw_view_walker() else { return vec![] };
    let mut out: Vec<UIElement> = vec![];
    while out.len() < 32 {
        match walker.get_parent(out.last().unwrap_or(field)) {
            Ok(p) => out.push(p),
            Err(_) => break,
        }
    }
    out
}

/// `e` is the field, inside it, or one of its `ancestors`. The field first: the element under a spot inside the field is most
/// often the field itself.
fn part_of(ui: &Ui, field: &UIElement, ancestors: &[UIElement], e: &UIElement) -> bool {
    let same = |a: &UIElement, b: &UIElement| ui.auto.compare_elements(a, b).unwrap_or(false);
    if same(field, e) || ancestors.iter().any(|a| same(a, e)) {
        return true;
    }
    // Up from `e`'s parent (32 levels at most), meeting the field?
    let Ok(walker) = ui.auto.get_raw_view_walker() else { return false };
    let mut at = e.clone();
    for _ in 0..32 {
        match walker.get_parent(&at) {
            Ok(p) => at = p,
            Err(_) => return false,
        }
        if same(&at, field) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_control_in_the_writers_window_that_isnt_the_field_counts() {
        let never = || -> Option<ControlType> { panic!("UI Automation asked about another window") };
        let no = || -> bool { panic!("asked more than needed") };
        assert!(!is_control(false, never, no, no));
        assert!(is_control(true, || Some(ControlType::Button), || false, || true));
        assert!(!is_control(true, || Some(ControlType::Button), || true, no), "the field's own button (or the field)");
        assert!(!is_control(true, || Some(ControlType::Document), no, no), "not a control");
        assert!(!is_control(true, || None, no, no), "a point UI Automation couldn't answer");
        assert!(!is_control(true, || Some(ControlType::Button), || false, || false), "a button in another window (our pill's)");
    }
}
