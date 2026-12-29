//! The selection, for the shortcut path: read the foreground app's selected text and replace
//! it, with the same guards as `Field::apply` right before anything is typed or pasted.

use crate::apply::{composing, foreground_is, guard, keys_down, method_for, send_text, wait, wait_every, ApplyError, Guard, Method, POLL};
use crate::clip;
use crate::field::{clone_range, focused, foreground_exe, uia, Field, Focus, Inner, Rect, Ui, MAX_READ};
use crate::selwatch::{union, Memo, Sel};
use crate::policy::{BoxId, Policy, Skip};
use crate::powerpoint::Place;
use crate::units::room;
use serde::Serialize;
use std::cell::RefCell;
use std::time::Duration;
use uiautomation::patterns::UITextPattern;
use uiautomation::types::TextPatternRangeEndpoint::{End, Start};
use uiautomation::UIElement;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub enum Via {
    /// Read through the field's TextPattern, replaced by typing.
    Field,
    /// Copied with Ctrl+C, replaced by pasting: for fields with no TextPattern. The copy is the
    /// target's own clipboard write, so it can reach Win+V history and cloud sync.
    Clipboard,
    /// A PowerPoint text box: read and checked through PowerPoint's object model, replaced by typing.
    PowerPoint,
}

/// The selected text and where it was: replacing it later checks it is still there.
#[derive(Debug, Clone)]
pub struct Selected {
    pub text: String,
    pub via: Via,
    hwnd: isize,
    id: Vec<i32>,
    /// The app's exe name: how a Replace goes in (`apply::method_for`).
    exe: String,
    /// `Via::PowerPoint`: the box and the selection's place in it.
    place: Option<Place>,
}

impl Selected {
    /// The window it was read in (the foreground window then).
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }
}

const NONE: &str = "Select some text first.";

/// The first selection range's text; empty when nothing is selected.
fn field_selection(element: &UIElement) -> Result<String, String> {
    let ranges = element.get_pattern::<UITextPattern>().and_then(|tp| tp.get_selection()).map_err(uia)?;
    ranges.first().map_or(Ok(String::new()), |r| r.get_text(-1).map_err(uia))
}

pub fn selection(ui: &Ui, policy: &Policy) -> Result<Selected, String> {
    selection_with(ui, policy, false)
}

/// The shortcut's read, forced through Ctrl+C: for a field whose selection can't be read through a TextPattern (`peek` says
/// `readable: false`). Only ever from a click on "Use selected text": the copy is the target's own clipboard write.
pub fn selection_by_copy(ui: &Ui, policy: &Policy) -> Result<Selected, String> {
    selection_with(ui, policy, true)
}

/// What the 200 ms poll sees (selwatch.rs): the focused, editable, non-password field's selection text and its box on screen,
/// through the TextPattern only; never Ctrl+C, never the clipboard. None: no such field, or its selection is off screen.
/// `readable: false`: a field here whose selection can't be read without a copy (no selection pattern, a PowerPoint box).
/// A box turned off gets nothing. The text read is at most `MAX_READ` characters; the rects are read only when `memo` says (selwatch.rs `Memo`).
pub fn peek(ui: &Ui, policy: &Policy, window: Option<Rect>, memo: &mut Memo) -> Option<Sel> {
    let unreadable = || Some(Sel { text: String::new(), rect: Rect::default(), readable: false });
    let field = match focused(ui, policy) {
        Focus::Field(f) => f,
        _ => return None,
    };
    unless_off(policy, field.box_id(), || {
        let Inner::Uia { element, .. } = field.inner else { return unreadable() };
        let Some(range) = element.get_pattern::<UITextPattern>().and_then(|tp| tp.get_selection()).ok().and_then(|r| r.into_iter().next()) else {
            return unreadable();
        };
        let text = range.get_text(MAX_READ as i32).unwrap_or_default();
        if text.trim().is_empty() {
            return Some(Sel { text, rect: Rect::default(), readable: true });
        }
        if let Some(same) = memo.same(&text, window) {
            return Some(same);
        }
        let rect = union(&crate::locate::Range(range).rects()?)?;
        let sel = Sel { text, rect, readable: true };
        memo.remember(&sel, window);
        Some(sel)
    })
}

/// `read`, unless the box was turned off ("Never check this box"): then it is not called, and nothing of the box is read.
fn unless_off<T>(policy: &Policy, id: Option<BoxId>, read: impl FnOnce() -> Option<T>) -> Option<T> {
    if policy.box_off(id.as_ref()) {
        None
    } else {
        read()
    }
}

/// The guard right before the shortcut's Ctrl+C: the same element focused (not a password field),
/// no key down, the checked window in front.
fn copy_ready(ui: &Ui, hwnd: HWND, id: &[i32]) -> Result<(), ApplyError> {
    let element = ui.auto.get_focused_element().ok();
    // Field order is evaluation order: the instant foreground check comes last.
    guard(&Guard {
        same_field: element.is_some_and(|e| matches!(e.is_password(), Ok(false)) && e.get_runtime_id().is_ok_and(|x| x == id)),
        text_same: true,
        range_found: true,
        keys_down: keys_down(),
        composing: false,
        same_foreground: foreground_is(hwnd),
    })
}

/// `selection`, with `clipboard` forcing the Ctrl+C path (for tests: the fixture's controls
/// all have a TextPattern).
#[doc(hidden)]
pub fn selection_with(ui: &Ui, policy: &Policy, clipboard: bool) -> Result<Selected, String> {
    let hwnd = unsafe { GetForegroundWindow() };
    // `focused` has refused a password field before this point.
    let field = match focused(ui, policy) {
        Focus::Field(f) => Some(f),
        // No TextPattern: the clipboard path. Read-only text (`Skip::ReadOnly`) is refused below
        // with every other skip: a Ctrl+C there would put it into Win+V history.
        Focus::Skipped(Skip::NoText) => None,
        Focus::Skipped(skip) => return Err(skip.message()),
        Focus::None => return Err("No text box is in front.".into()),
    };
    if let Some(Field { inner: Inner::PowerPoint(b), .. }) = &field {
        let (text, place) = b.selection()?;
        if text.is_empty() {
            return Err(NONE.into());
        }
        return Ok(Selected { text, via: Via::PowerPoint, hwnd: hwnd.0 as isize, id: vec![], exe: crate::powerpoint::EXE.into(), place: Some(place) });
    }
    let exe = field.as_ref().map(|f| f.info.app.clone()).or_else(foreground_exe).unwrap_or_default();
    let (via, element) = match field {
        Some(Field { inner: Inner::Uia { element, .. }, .. }) if !clipboard => (Via::Field, element),
        // The clipboard path fetches the focused element itself; it is checked below.
        _ => (Via::Clipboard, ui.auto.get_focused_element().map_err(uia)?),
    };
    let id = element.get_runtime_id().map_err(uia)?;
    let text = match via {
        Via::Clipboard => {
            // The writer may still hold the shortcut's modifiers (Ctrl+C would become
            // Ctrl+Shift+C): waited for first, so every check comes after it.
            if !wait(Duration::from_secs(1), || !keys_down()) {
                return Err(ApplyError::KeysDown.message());
            }
            // `copy_selection` sends Ctrl+C to whatever is in front: this element must not be a
            // password field, and it and the window must still be the checked ones right before the keys.
            if element.is_password().unwrap_or(true) {
                return Err(Skip::Password.message());
            }
            let ready = || copy_ready(ui, hwnd, &id);
            ready().map_err(|e| e.message())?;
            clip::copy_selection(ready).map_err(|e| match e {
                ApplyError::Failed(w) if w == clip::NOTHING_COPIED => NONE.to_string(),
                e => e.message(),
            })?
        }
        _ => field_selection(&element)?,
    };
    if text.is_empty() {
        return Err(NONE.into());
    }
    Ok(Selected { text, via, hwnd: hwnd.0 as isize, id, exe, place: None })
}

/// The document's text.
fn document(element: &UIElement) -> Result<String, String> {
    let tp = element.get_pattern::<UITextPattern>().map_err(uia)?;
    tp.get_document_range().and_then(|d| d.get_text(room(MAX_READ))).map_err(uia)
}

/// The selection's text and, when the document has at most `MAX_READ` characters, what the
/// document reads once `new_text` has replaced that selection (None: over the cap or unreadable).
fn plan(element: &UIElement, new_text: &str) -> Result<(String, Option<String>), String> {
    let tp = element.get_pattern::<UITextPattern>().map_err(uia)?;
    let doc = tp.get_document_range().map_err(uia)?;
    let all = doc.get_text(room(MAX_READ)).map_err(uia)?;
    let sel = tp.get_selection().map_err(uia)?.into_iter().next().ok_or("no selection")?;
    let old = sel.get_text(-1).map_err(uia)?;
    let want = (|| {
        if all.chars().count() > MAX_READ {
            return None;
        }
        // The text before the selection: the document up to the selection's start.
        let pre = clone_range(&doc).ok()?;
        pre.move_endpoint_by_range(End, &sel, Start).ok()?;
        let before = pre.get_text(-1).ok()?.chars().count();
        Some(all.chars().take(before).chain(new_text.chars()).chain(all.chars().skip(before + old.chars().count())).collect())
    })();
    Ok((old, want))
}

/// Replaces the selection with `new_text` if it is still `expected.text`, in the same field.
/// Every guard runs immediately before the keystrokes. The clipboard path can't re-read the
/// selection at that moment (the clipboard is ours then), so it compares first and guards the rest.
///
/// A field with a TextPattern is verified: Ok means the document now reads as expected, else
/// `Unverified`. A field without one (the clipboard path in a plain control) can't be read back:
/// Ok means only that the paste was sent and the target read our text (or 5 s passed).
/// A PowerPoint box is read back through COM.
pub fn replace_selection(ui: &Ui, expected: &Selected, new_text: &str) -> Result<(), ApplyError> {
    // What the document should read afterwards, worked out from the very selection the last
    // guard saw (set by `check`, so a selection that moved can't leave a stale expectation).
    let want: RefCell<Option<String>> = RefCell::new(None);
    // The element the last guard validated: the one read back afterwards.
    let checked: RefCell<Option<UIElement>> = RefCell::new(None);
    if expected.via == Via::PowerPoint {
        let any_app = Policy { never: vec![], builtin: false, ..Policy::default() };
        return match (focused(ui, &any_app), &expected.place) {
            (Focus::Field(f), Some(at)) => match &f.inner {
                Inner::PowerPoint(b) => b.replace_selection(&f, ui, &expected.text, at, new_text),
                Inner::Uia { .. } => Err(ApplyError::NotFocused),
            },
            _ => Err(ApplyError::NotFocused),
        };
    }
    let check = |text_same: bool| {
        let element = ui.auto.get_focused_element().ok();
        // A field that can't say whether it is a password counts as one. Nothing is read from
        // the element (the text, the selection) before it is known to be the same, non-password field.
        let same_field = element
            .as_ref()
            .is_some_and(|e| matches!(e.is_password(), Ok(false)) && e.get_runtime_id().is_ok_and(|id| id == expected.id));
        let valid = element.as_ref().filter(|_| same_field);
        let planned = valid.and_then(|e| plan(e, new_text).ok()).filter(|p| p.0 == expected.text);
        *want.borrow_mut() = planned.as_ref().and_then(|p| p.1.clone());
        *checked.borrow_mut() = valid.cloned();
        guard(&Guard {
            text_same: text_same || planned.is_some(),
            range_found: true,
            same_field,
            keys_down: keys_down(),
            composing: valid.is_some_and(composing),
            same_foreground: foreground_is(HWND(expected.hwnd as *mut _)),
        })
    };
    let doc = || checked.borrow().as_ref().ok_or("no field".to_string()).and_then(document);
    let now = || doc().unwrap_or_default();
    let holds = |w: &String| doc().is_ok_and(|t| t == *w);
    // Typing is asynchronous: `SendInput` returns before the target has handled the keys.
    let verify = |settle: Duration| match want.borrow().as_ref() {
        Some(w) if !wait_every(Duration::from_secs(1), POLL, || holds(w)) => Err(ApplyError::Unverified { now: now() }),
        Some(_) => Ok(()),
        // ponytail: a text over MAX_READ (or a field with no TextPattern) can't be compared;
        // a short wait for the keys to land instead. Compare a window around the selection if
        // this proves flaky.
        None => {
            std::thread::sleep(settle);
            Ok(())
        }
    };
    let landed = || want.borrow().as_ref().is_some_and(holds);
    let typed = expected.via == Via::Field && method_for(&expected.exe, new_text) == Method::Type;
    let sent = match expected.via {
        Via::Field if typed => check(false).and_then(|()| send_text(new_text)),
        // A text the field can be read back for (`want`) goes on the clipboard at once: promised, Notepad asks for it only
        // after 3.3 s (`clip::paste_with`). One it can't be read back for keeps the promise: the target's read is the signal.
        Via::Field => check(false).and_then(|()| {
            let readable = want.borrow().is_some();
            clip::paste_with(new_text, readable, || check(false), landed)
        }),
        Via::Clipboard => {
            // Every guard right before the Ctrl+C (it goes to whatever is in front): the same
            // field, not a password, in the same foreground window, no key down.
            if clip::copy_selection(|| check(true))? != expected.text {
                return Err(ApplyError::TextChanged);
            }
            clip::paste(new_text, || check(true), landed)
        }
        Via::PowerPoint => unreachable!("handled above"),
    };
    let settle = Duration::from_millis(if typed { 300 } else { 0 });
    match sent {
        // Sent: what the field reads decides; a lost clipboard is said after that.
        Ok(()) => verify(settle),
        Err(ApplyError::ClipboardLost) => verify(settle).and(Err(ApplyError::ClipboardLost)),
        // Part of it went out.
        Err(ApplyError::Unverified { .. }) => Err(ApplyError::Unverified { now: now() }),
        Err(e) => Err(e),
    }
}

/// The whole text of the field `expected` was read in (Add citation asks it, to see whether a source is already listed). Only
/// through the TextPattern, only if it is still the same non-password field, and only up to `MAX_READ` characters.
pub fn field_text(ui: &Ui, expected: &Selected) -> Result<String, String> {
    if expected.via != Via::Field {
        return Err("This app's text can't be read in full.".into());
    }
    let element = ui.auto.get_focused_element().map_err(uia)?;
    if !matches!(element.is_password(), Ok(false)) || !element.get_runtime_id().is_ok_and(|id| id == expected.id) {
        return Err(ApplyError::NotFocused.message());
    }
    let all = document(&element)?;
    if all.chars().count() > MAX_READ {
        return Err("This text is too long to read in full.".into());
    }
    Ok(all)
}

/// Adds `addition` at the very end of the field `expected` was read in (Add citation's reference list), by pasting at the end of
/// its document, with the guards of `replace_selection` right before the keys. Always pasted, never typed: it holds line breaks.
/// Only for a field with a TextPattern. Ok means the document now contains the addition.
pub fn append_to_field(ui: &Ui, expected: &Selected, addition: &str) -> Result<(), ApplyError> {
    if expected.via != Via::Field {
        return Err(ApplyError::Failed("this app's text can't be added to at its end".into()));
    }
    let checked: RefCell<Option<UIElement>> = RefCell::new(None);
    let check = || {
        let element = ui.auto.get_focused_element().ok();
        let same_field = element
            .as_ref()
            .is_some_and(|e| matches!(e.is_password(), Ok(false)) && e.get_runtime_id().is_ok_and(|id| id == expected.id));
        let valid = element.as_ref().filter(|_| same_field);
        *checked.borrow_mut() = valid.cloned();
        guard(&Guard {
            text_same: true,
            range_found: true,
            same_field,
            keys_down: keys_down(),
            composing: valid.is_some_and(composing),
            same_foreground: foreground_is(HWND(expected.hwnd as *mut _)),
        })
    };
    check()?;
    let element = checked.borrow().clone().ok_or(ApplyError::NotFocused)?;
    let doc = element.get_pattern::<UITextPattern>().and_then(|tp| tp.get_document_range()).map_err(|e| ApplyError::Failed(uia(e)))?;
    // A caret after the last character.
    let end = clone_range(&doc).map_err(ApplyError::Failed)?;
    end.move_endpoint_by_range(Start, &doc, End).and_then(|()| end.select()).map_err(|e| ApplyError::Failed(uia(e)))?;
    let landed = || document(&element).is_ok_and(|t| t.contains(addition.trim_end()));
    let sent = clip::paste(addition, check, landed);
    let lost = sent == Err(ApplyError::ClipboardLost);
    match sent {
        Ok(()) | Err(ApplyError::ClipboardLost) => {}
        Err(ApplyError::Unverified { .. }) => return Err(ApplyError::Unverified { now: document(&element).unwrap_or_default() }),
        Err(e) => return Err(e),
    }
    if !wait(Duration::from_secs(1), landed) {
        return Err(ApplyError::Unverified { now: document(&element).unwrap_or_default() });
    }
    if lost { Err(ApplyError::ClipboardLost) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::box_id;

    /// A box turned off gets no selection row and no word card: the poll's read is never made for it.
    #[test]
    fn a_box_turned_off_is_not_read_and_its_sibling_is() {
        let body = box_id("mail.exe", "Body", "", "").unwrap();
        let to = box_id("mail.exe", "To", "", "").unwrap();
        let policy = Policy { boxes: vec![body.clone()], ..Policy::default() };
        let mut read = 0;
        assert_eq!(unless_off(&policy, Some(body), || { read += 1; Some(1) }), None);
        assert_eq!(read, 0, "nothing of the box was read");
        assert_eq!(unless_off(&policy, Some(to), || { read += 1; Some(2) }), Some(2));
        assert_eq!(unless_off(&policy, None, || Some(3)), Some(3), "a box with no identity is never on the list");
        assert_eq!(read, 1);
    }

    /// The poll goes through `unless_off` with the focused field's own identity, and caps the text read.
    #[test]
    fn peek_checks_the_box_and_caps_the_read() {
        let src = include_str!("select.rs");
        let from = src.find("pub fn peek(").unwrap();
        let body = &src[from..from + src[from..].find("\n}").unwrap()];
        assert!(body.contains("unless_off(policy, field.box_id()"));
        assert!(body.contains("get_text(MAX_READ as i32)"));
    }
}
