//! PowerPoint text boxes, through PowerPoint's own object model (COM). PowerPoint: the slide
//! pane is a bare UI Automation Pane with no TextPattern, even while editing, so the text and
//! its place on screen come from COM; a fix is selected through COM and typed like everywhere
//! else (never set through `.Text`), so PowerPoint's own undo takes it.
//!
//! PowerPoint: TextRange positions (`Start`, `Characters`) count UTF-16 units from 1, and
//! paragraphs end in "\r". The conversions to engine characters go through units.rs.

use crate::apply::{composing, foreground_is, guard, keys_down, send_text, wait, ApplyError, Guard, Method};
use crate::clip;
use crate::com::{self, Arg, Object, Value};
use crate::field::{whole_paragraphs, Base, Field, FieldInfo, Focus, Inner, Read, Rect, Ui, MAX_READ, NEXT_READ};
use crate::policy::Skip;
use crate::units::{chars_at, utf16_at};
use nitpicky_engine::edits::Suggestion;
use std::sync::atomic::Ordering;
use std::time::Duration;
use uiautomation::UIElement;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetGUIThreadInfo, GetWindowThreadProcessId, SendMessageTimeoutW, GUITHREADINFO, SMTO_ABORTIFHUNG, WM_NULL,
};

pub(crate) const EXE: &str = "powerpnt.exe";
const PP_SELECTION_TEXT: i32 = 3;
const PP_VIEW_SLIDE: i32 = 1;

/// The text box being edited in the foreground PowerPoint window.
#[derive(Debug)]
pub(crate) struct TextBox {
    /// The foreground (frame) window.
    hwnd: HWND,
    /// UI Automation's focus (the slide pane): asked only about an IME composition.
    element: UIElement,
    /// The DocumentWindow behind the slide pane.
    window: Object,
    shape: Object,
    /// Identity: the presentation, the slide's SlideID (stable when slides move) and the
    /// shape's Id (unique on its slide; names can repeat).
    id: (String, i32, i32),
}

fn get(o: &Object, name: &str) -> Result<Object, String> {
    o.get(name, &[])?.obj()
}

fn int(v: Result<Value, String>) -> Result<i32, String> {
    match v? {
        Value::I32(n) => Ok(n),
        v => Err(format!("expected a number, got {v:?}")),
    }
}

fn num(v: Result<Value, String>) -> Result<f64, String> {
    match v? {
        Value::I32(n) => Ok(n.into()),
        Value::F64(n) => Ok(n),
        v => Err(format!("expected a number, got {v:?}")),
    }
}

fn string(v: Result<Value, String>) -> Result<String, String> {
    match v? {
        Value::Str(s) => Ok(s),
        v => Err(format!("expected text, got {v:?}")),
    }
}

/// A round trip to `hwnd`'s thread within 1 s.
// ponytail: catches a PowerPoint that already hangs; one that hangs in the middle of a COM call
// blocks this thread for com.rs's CALL_LIMIT (10 s), then the call is cancelled and fails.
fn responsive(hwnd: HWND) -> bool {
    unsafe { SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None) }.0 != 0
}

const HUNG: &str = "PowerPoint isn't responding";

/// The focused PowerPoint text box, for `field::focused` once the policy has allowed the app and
/// `element` (UI Automation's focus) is known not to be a password field. Anything other than
/// text being edited in the slide pane (a shape or slide selected, the notes or thumbnail pane,
/// a table cell) is `NoText`: the shortcut path still covers it.
pub(crate) fn focused(hwnd: HWND, element: UIElement, app: String) -> Focus {
    if !responsive(hwnd) {
        return Focus::Skipped(Skip::Unreadable(HUNG.into()));
    }
    let Ok((b, rect)) = TextBox::find(hwnd, element) else { return Focus::Skipped(Skip::NoText) };
    // The COM calls above take a while: the user may have switched windows meanwhile.
    if !foreground_is(hwnd) {
        return Focus::None;
    }
    Focus::Field(Field { info: FieldInfo { app, rect, box_id: None }, inner: Inner::PowerPoint(b) })
}

impl TextBox {
    fn find(hwnd: HWND, element: UIElement) -> Result<(TextBox, Rect), String> {
        let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut gui) }.map_err(|e| e.message())?;
        // The slide pane ("mdiClass") answers with its DocumentWindow; other panes don't.
        let window = com::window(gui.hwndFocus)?;
        let sel = get(&window, "Selection")?;
        if int(sel.get("Type", &[]))? != PP_SELECTION_TEXT || int(get(&window, "ActivePane")?.get("ViewType", &[]))? != PP_VIEW_SLIDE {
            return Err("no text being edited in the slide pane".into());
        }
        let shape = get(&sel, "ShapeRange")?.call("Item", &[Arg::I32(1)])?.obj()?;
        let id = (
            string(get(&window, "Presentation")?.get("FullName", &[]))?,
            int(get(&sel, "SlideRange")?.get("SlideID", &[]))?,
            int(shape.get("Id", &[]))?,
        );
        let b = TextBox { hwnd, element, window, shape, id };
        b.text()?; // a shape without text (a table) fails here
        let [l, t, w, h] = ["Left", "Top", "Width", "Height"].map(|p| num(b.shape.get(p, &[])));
        let rect = b.on_screen(l?, t?, w?, h?)?;
        Ok((b, rect))
    }

    pub(crate) fn element(&self) -> &UIElement {
        &self.element
    }

    pub(crate) fn window(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn same_as(&self, other: &TextBox) -> bool {
        self.hwnd == other.hwnd && self.id == other.id
    }

    /// The box's whole text.
    fn text(&self) -> Result<String, String> {
        string(get(&get(&self.shape, "TextFrame")?, "TextRange")?.get("Text", &[]))
    }

    /// A rectangle in slide points, in physical screen pixels.
    fn on_screen(&self, left: f64, top: f64, width: f64, height: f64) -> Result<Rect, String> {
        let px = |axis: &str, p: f64| num(self.window.call(axis, &[Arg::F64(p)])).map(|v| v.round() as i32);
        let (l, t) = (px("PointsToScreenPixelsX", left)?, px("PointsToScreenPixelsY", top)?);
        let (r, b) = (px("PointsToScreenPixelsX", left + width)?, px("PointsToScreenPixelsY", top + height)?);
        Ok(Rect { left: l, top: t, width: r - l, height: b - t })
    }

    /// As `Field::read`: the whole text, or past `MAX_READ` a window of whole paragraphs
    /// around the caret.
    pub(crate) fn read(&self) -> Result<Read, String> {
        if !responsive(self.hwnd) {
            return Err(HUNG.into());
        }
        let full = self.text()?;
        let id = NEXT_READ.fetch_add(1, Ordering::Relaxed);
        let caret = || {
            let start = int(get(&get(&self.window, "Selection").ok()?, "TextRange").ok()?.get("Start", &[])).ok()?;
            chars_at(&full, usize::try_from(start - 1).ok()?)
        };
        let (base, text, truncated) = window(&full, || caret().unwrap_or(0));
        Ok(Read { id, text, truncated, base: Base::Chars(base) })
    }

    /// Characters `start..end` of `read.text` in the box, when they still hold the same words:
    /// the TextRange and its (1-based start, length) in UTF-16 units.
    fn span(&self, read: &Read, start: usize, end: usize) -> Option<(Object, i32, i32)> {
        let Base::Chars(base) = read.base else { return None };
        if start > end || end > read.text.chars().count() {
            return None;
        }
        let before = if base == 0 { 0 } else { utf16_at(&self.text().ok()?, base) };
        let from = i32::try_from(before + utf16_at(&read.text, start)).ok()?;
        let len = i32::try_from(utf16_at(&read.text, end)).ok()? - i32::try_from(utf16_at(&read.text, start)).ok()?;
        let words: String = read.text.chars().skip(start).take(end - start).collect();
        let r = self.characters(from + 1, len).ok()?;
        (string(r.get("Text", &[])).ok()? == words).then_some((r, from + 1, len))
    }

    /// The box's `Characters(from, len)`: 1-based, in UTF-16 units.
    fn characters(&self, from: i32, len: i32) -> Result<Object, String> {
        get(&get(&self.shape, "TextFrame")?, "TextRange")?.call("Characters", &[Arg::I32(from), Arg::I32(len)])?.obj()
    }

    /// The span's bounding box on screen; empty when the words moved or for an insertion.
    pub(crate) fn rects(&self, read: &Read, start: usize, end: usize) -> Vec<Rect> {
        let Some((r, ..)) = self.span(read, start, end).filter(|&(_, _, len)| len > 0) else { return vec![] };
        let [l, t, w, h] = ["BoundLeft", "BoundTop", "BoundWidth", "BoundHeight"].map(|p| num(r.get(p, &[])));
        match (l, t, w, h) {
            (Ok(l), Ok(t), Ok(w), Ok(h)) => self.on_screen(l, t, w, h).into_iter().collect(),
            _ => vec![],
        }
    }

    /// The box holds `text` where `read.text` was: the whole text, or for a truncated read,
    /// from the window's start.
    fn holds(&self, read: &Read, text: &str) -> bool {
        let (Base::Chars(base), Ok(full)) = (&read.base, self.text()) else { return false };
        if read.truncated { full.chars().skip(*base).take(text.chars().count()).eq(text.chars()) } else { full == text }
    }

    /// PowerPoint's selection is text in this box, exactly 1-based `from` for `len` UTF-16 units.
    fn selection_is(&self, from: i32, len: i32) -> bool {
        let sel = || -> Result<bool, String> {
            let sel = get(&self.window, "Selection")?;
            if int(sel.get("Type", &[]))? != PP_SELECTION_TEXT || int(get(&sel, "ShapeRange")?.call("Item", &[Arg::I32(1)])?.obj()?.get("Id", &[]))? != self.id.2 {
                return Ok(false);
            }
            let r = get(&sel, "TextRange")?;
            Ok(int(r.get("Start", &[]))? == from && int(r.get("Length", &[]))? == len)
        };
        sel().unwrap_or(false)
    }

    /// As the UI Automation `Field::apply`: every guard, the words selected through COM, every
    /// guard again right before the one `SendInput` batch (or the paste), then the box read back
    /// through COM.
    pub(crate) fn apply(&self, field: &Field, ui: &Ui, read: &Read, s: &Suggestion, method: Method) -> Result<(), ApplyError> {
        if s.start == s.end && s.replacement.is_empty() {
            return Ok(()); // nothing to do; Delete would remove the next character
        }
        let still = || field.still_focused(ui);
        let range = self.span(read, s.start, s.end);
        guard(&Guard {
            same_field: still(),
            text_same: self.holds(read, &read.text),
            range_found: range.is_some(),
            keys_down: keys_down(),
            composing: composing(&self.element),
            same_foreground: foreground_is(self.hwnd),
        })?;
        let Some((range, from, len)) = range else { return Err(ApplyError::NotFound) };
        range.call("Select", &[]).map_err(ApplyError::Failed)?;
        let want = {
            let t = &read.text;
            let (before, after): (String, String) = (t.chars().take(s.start).collect(), t.chars().skip(s.end).collect());
            format!("{before}{}{after}", s.replacement)
        };
        // Field order is evaluation order: the instant foreground check comes last.
        let last_check = || {
            guard(&Guard {
                text_same: self.holds(read, &read.text),
                range_found: self.selection_is(from, len) && self.span(read, s.start, s.end).is_some(),
                same_field: still(),
                keys_down: keys_down(),
                composing: composing(&self.element),
                same_foreground: foreground_is(self.hwnd),
            })
        };
        let sent = match method {
            Method::Type => last_check().and_then(|()| send_text(&s.replacement)),
            Method::Paste => last_check().and_then(|()| clip::paste(&s.replacement, last_check, || self.holds(read, &want))),
        };
        let now = || self.text().unwrap_or_default();
        let lost = sent == Err(ApplyError::ClipboardLost);
        match sent {
            Ok(()) | Err(ApplyError::ClipboardLost) => {}
            Err(ApplyError::Unverified { .. }) => return Err(ApplyError::Unverified { now: now() }),
            // Refused with the words selected: leave a caret at their end, if they still are.
            Err(e) => {
                if self.selection_is(from, len) {
                    let _ = self.characters(from + len, 0).and_then(|r| r.call("Select", &[]));
                }
                return Err(e);
            }
        }
        if wait(Duration::from_secs(1), || self.holds(read, &want)) {
            if lost { Err(ApplyError::ClipboardLost) } else { Ok(()) }
        } else {
            Err(ApplyError::Unverified { now: now() })
        }
    }

    /// The shortcut's selection, read through COM: no Ctrl+C, so the writer's words never
    /// reach the clipboard (nor Win+V history or cloud sync).
    pub(crate) fn selection(&self) -> Result<(String, Place), String> {
        let r = get(&get(&self.window, "Selection")?, "TextRange")?;
        let (from, len) = (int(r.get("Start", &[]))?, int(r.get("Length", &[]))?);
        Ok((string(r.get("Text", &[]))?, Place { hwnd: self.hwnd.0 as isize, id: self.id.clone(), from, len }))
    }

    /// Types `new_text` over the selection if it is still `text` at `at` in this box, every guard
    /// checked right before the one `SendInput` batch; Ok once the box reads as expected (1 s).
    pub(crate) fn replace_selection(&self, field: &Field, ui: &Ui, text: &str, at: &Place, new_text: &str) -> Result<(), ApplyError> {
        let full = self.text().map_err(ApplyError::Failed)?;
        let units: Vec<u16> = full.encode_utf16().collect();
        let (a, b) = (usize::try_from(at.from - 1).unwrap_or(usize::MAX), usize::try_from(at.from - 1 + at.len).unwrap_or(usize::MAX));
        let (Some(before), Some(after)) = (units.get(..a), units.get(b..)) else { return Err(ApplyError::TextChanged) };
        let want = format!("{}{new_text}{}", String::from_utf16_lossy(before), String::from_utf16_lossy(after));
        // Field order is evaluation order: the instant foreground check comes last.
        guard(&Guard {
            same_field: at.hwnd == self.hwnd.0 as isize && at.id == self.id && field.still_focused(ui),
            text_same: self.text().is_ok_and(|t| t == full) && self.selection().is_ok_and(|(t, p)| t == text && p == *at),
            range_found: true,
            keys_down: keys_down(),
            composing: composing(&self.element),
            same_foreground: foreground_is(self.hwnd),
        })?;
        let now = || self.text().unwrap_or_default();
        send_text(new_text).map_err(|e| match e {
            ApplyError::Unverified { .. } => ApplyError::Unverified { now: now() },
            e => e,
        })?;
        if wait(Duration::from_secs(1), || self.text().is_ok_and(|t| t == want)) {
            Ok(())
        } else {
            Err(ApplyError::Unverified { now: now() })
        }
    }
}

/// Where the shortcut's selection was: the window, the box, and the selection's 1-based start
/// and length in UTF-16 units.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Place {
    hwnd: isize,
    id: (String, i32, i32),
    from: i32,
    len: i32,
}

/// `full` if it has at most `MAX_READ` characters; otherwise a window of whole paragraphs from
/// the paragraph start about `MAX_READ / 2` characters before the caret (asked only then).
/// Returns (characters before the window, its text, truncated).
fn window(full: &str, caret: impl FnOnce() -> usize) -> (usize, String, bool) {
    if full.chars().count() <= MAX_READ {
        return (0, full.to_string(), false);
    }
    let chars: Vec<char> = full.chars().collect();
    let from = caret().saturating_sub(MAX_READ / 2).min(chars.len());
    let start = chars[..from].iter().rposition(|&c| c == '\r').map_or(0, |i| i + 1);
    let rest: String = chars[start..].iter().collect();
    (start, whole_paragraphs(&rest, MAX_READ), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_read_as_whole_paragraphs_around_the_caret() {
        assert_eq!(window("a\rb", || unreachable!()), (0, "a\rb".to_string(), false));
        let para = "x".repeat(9_999); // 10,000 characters with its "\r"
        let full = format!("{para}\r{para}\r{para}\r{para}");
        // Caret in the third paragraph: the window starts at the second (10,000 before the caret).
        let (base, text, truncated) = window(&full, || 25_000);
        assert!(truncated);
        assert_eq!(base, 10_000);
        assert_eq!(text, format!("{para}\r{para}"), "cut at the last paragraph break within MAX_READ");
        assert_eq!(window(&full, || 0).0, 0);
    }
}
