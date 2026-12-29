//! Applying an accepted fix: select just the changed words, then type the replacement (or
//! paste it), and only when every guard passes right before the keystrokes go out.

use crate::clip;
use crate::field::{clone_range, focused, Base, Field, Focus, Inner, Read, Ui};
use crate::locate::Range;
use crate::policy::Policy;
use nitpicky_engine::edits::Suggestion;
use std::time::{Duration, Instant};
use uiautomation::patterns::{UIScrollPattern, UITextEditPattern, UITextPattern};
use uiautomation::types::TextPatternRangeEndpoint::{End, Start};
use uiautomation::UIElement;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Method {
    Type,
    Paste,
}

/// How `text` goes into app `exe` (an Accept's replacement or the selection's Replace): typed, except in Windows 11 Notepad,
/// where every non-empty text is pasted. A typed batch there is not safe at any length: once a 96-character
/// sentence came out as its first 13 characters and then 83 dots, and once (a test, right after a select had scrolled
/// the view) "receive" came out as "reeeeee": the first character, then the last one repeated (Notepad seems to look up each
/// queued key's character only after the whole batch has come). A paste is one message, and with the text on the clipboard at
/// once (`clip::paste_with`) it takes 30 ms. An empty text is a Delete key, which a paste can't be.
pub fn method_for(exe: &str, text: &str) -> Method {
    if exe.eq_ignore_ascii_case("notepad.exe") && !text.is_empty() { Method::Paste } else { Method::Type }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApplyError {
    NotFocused,
    TextChanged,
    NotFound,
    KeysDown,
    Composing,
    ClipboardBusy,
    /// Sent, but the text afterwards isn't the expected one; `now` is what the field holds.
    Unverified { now: String },
    /// The paste went out (and, where it can be read back, landed), but the writer's clipboard
    /// couldn't be put back.
    ClipboardLost,
    Failed(String),
}

impl ApplyError {
    pub fn message(&self) -> String {
        match self {
            ApplyError::NotFocused => "The text box isn't in front any more, so the fix wasn't applied.".into(),
            ApplyError::TextChanged => "Your text changed, so the fix wasn't applied. Checking again.".into(),
            ApplyError::NotFound => "Those words aren't where they were, so the fix wasn't applied. Checking again.".into(),
            ApplyError::KeysDown => "Let go of Shift, Ctrl, Alt and the Windows key, then try again.".into(),
            ApplyError::Composing => "Finish typing first, then try again.".into(),
            ApplyError::ClipboardBusy => "Another app is using the clipboard, so the fix wasn't applied. Try again.".into(),
            ApplyError::Unverified { .. } => "The fix may not have gone in as expected. Please check your text.".into(),
            ApplyError::ClipboardLost => "The fix went in, but another app kept the clipboard, so yours couldn't be put back.".into(),
            ApplyError::Failed(why) => format!("The fix wasn't applied ({why})."),
        }
    }
}

/// Everything that must hold before a keystroke goes out.
pub struct Guard {
    pub same_field: bool,
    pub same_foreground: bool,
    pub text_same: bool,
    pub range_found: bool,
    pub keys_down: bool,
    pub composing: bool,
}

pub fn guard(g: &Guard) -> Result<(), ApplyError> {
    if !g.same_field || !g.same_foreground {
        Err(ApplyError::NotFocused)
    } else if !g.text_same {
        Err(ApplyError::TextChanged)
    } else if !g.range_found {
        Err(ApplyError::NotFound)
    } else if g.keys_down {
        Err(ApplyError::KeysDown)
    } else if g.composing {
        Err(ApplyError::Composing)
    } else {
        Ok(())
    }
}

/// Shift, Ctrl, Alt or Win held: our keystrokes would become shortcuts.
pub(crate) fn keys_down() -> bool {
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0.into()) } < 0)
}

/// An IME composition is open in the element. Only providers with the TextEdit pattern can
/// tell. Without it (a null pattern) a composition can't be seen, so this says false: such a
/// field is not refused (PowerPoint's slide pane is one). With it, an error or an unreadable
/// composition counts as composing.
pub(crate) fn composing(element: &UIElement) -> bool {
    match element.get_pattern::<UITextEditPattern>() {
        // A null pattern (code 0): not supported, nothing to ask; an HRESULT failure: composing.
        Err(e) => e.code() < 0,
        Ok(p) => match p.get_active_composition() {
            Ok(r) => r.get_text(-1).map_or(true, |t| !t.is_empty()),
            Err(e) => e.code() < 0, // a null range (code 0): no composition
        },
    }
}

pub(crate) fn foreground_is(hwnd: windows::Win32::Foundation::HWND) -> bool {
    (unsafe { GetForegroundWindow() }) == hwnd
}

pub(crate) fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

/// One `SendInput` call for the whole batch. None sent = `Failed`; some sent = `Unverified`
/// (with an empty `now`: the caller fills it in).
pub(crate) fn send(inputs: &[INPUT]) -> Result<(), ApplyError> {
    match unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize {
        n if n == inputs.len() => Ok(()),
        0 => Err(ApplyError::Failed("Windows blocked the keystrokes".into())),
        _ => Err(ApplyError::Unverified { now: String::new() }),
    }
}

/// The keystrokes for `text`: a Unicode key down and up for each character, and for a line break Shift+Enter, which is a new line in editors and chat boxes alike
/// (a bare Enter would send a chat message; a "\n" character is ignored by some controls).
fn text_inputs(text: &str) -> Vec<INPUT> {
    let none = VIRTUAL_KEY(0);
    let mut inputs = vec![];
    let mut units = [0u16; 2];
    for ch in text.chars() {
        if ch == '\n' {
            inputs.extend([key(VK_SHIFT, 0, Default::default()), key(VK_RETURN, 0, Default::default()), key(VK_RETURN, 0, KEYEVENTF_KEYUP), key(VK_SHIFT, 0, KEYEVENTF_KEYUP)]);
        } else {
            for &u in ch.encode_utf16(&mut units).iter() {
                inputs.extend([key(none, u, KEYEVENTF_UNICODE), key(none, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
            }
        }
    }
    inputs
}

/// Types `text` over the selection in one `SendInput` batch; an empty `text` presses Delete.
pub(crate) fn send_text(text: &str) -> Result<(), ApplyError> {
    let inputs: Vec<INPUT> = if text.is_empty() {
        let flags = KEYEVENTF_EXTENDEDKEY;
        vec![key(VK_DELETE, 0, flags), key(VK_DELETE, 0, flags | KEYEVENTF_KEYUP)]
    } else {
        text_inputs(text)
    };
    send(&inputs)
}

/// How often a wait for the app polls (the app handles its keys within a few ms; each poll costs a UI Automation read).
pub(crate) const POLL: Duration = Duration::from_millis(15);

/// Polls `done` every 50 ms until it holds or `limit` has passed.
pub(crate) fn wait(limit: Duration, done: impl FnMut() -> bool) -> bool {
    wait_every(limit, Duration::from_millis(50), done)
}

/// Polls `done` every `every` until it holds or `limit` has passed.
pub(crate) fn wait_every(limit: Duration, every: Duration, mut done: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    loop {
        if done() {
            return true;
        }
        if t.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(every);
    }
}

/// The field's vertical scroll position when an apply began, put back when it ends. Selecting words that sit on a line only
/// partly in view scrolls the app to show them (measured in Notepad and Word: one line per accept), and typing or
/// pasting there scrolls again; the writer's view must stay where it was.
struct ScrollKeeper {
    pattern: UIScrollPattern,
    percent: f64,
}

impl ScrollKeeper {
    /// The field's (or one of its ancestors') ScrollPattern; None for a field with no vertical scrolling.
    fn new(ui: &Ui, field: &UIElement) -> Option<ScrollKeeper> {
        let has = |e: &UIElement| e.get_pattern::<UIScrollPattern>().ok().and_then(|p| p.get_vertical_scroll_percent().ok().map(|v| (p, v)));
        let found = has(field).or_else(|| {
            let walker = ui.auto.get_raw_view_walker().ok()?;
            let mut at = field.clone();
            (0..4).find_map(|_| {
                at = walker.get_parent(&at).ok()?;
                has(&at)
            })
        });
        // UIA_ScrollPatternNoScroll (-1): no vertical scrolling at all.
        found.filter(|(_, v)| *v >= 0.0).map(|(pattern, percent)| ScrollKeeper { pattern, percent })
    }
}

impl Drop for ScrollKeeper {
    fn drop(&mut self) {
        if self.pattern.get_vertical_scroll_percent().is_ok_and(|now| moved(self.percent, now)) {
            // -1: leave the horizontal position alone.
            let _ = self.pattern.set_scroll_percent(-1.0, self.percent);
        }
    }
}

/// A scroll position changed (percent of the scrollable range, 0-100; float noise is not a scroll).
fn moved(before: f64, now: f64) -> bool {
    (before - now).abs() > 0.005
}

impl Field {
    /// Keyboard focus is somewhere else in the field's own window (a tab, a button, our own page took UI Automation's focus):
    /// the field is asked to take it back, since the writer clicked Accept for this text. Only while the field's window is the
    /// foreground one; whatever is true afterwards is checked by the guards, as always.
    fn take_focus_back(&self, ui: &Ui, element: &UIElement, hwnd: windows::Win32::Foundation::HWND) {
        if !self.still_focused(ui) && foreground_is(hwnd) && element.set_focus().is_ok() {
            wait_every(Duration::from_millis(300), POLL, || self.still_focused(ui));
        }
    }

    /// The field's selection is one range holding `words`, exactly at `target`: the same text
    /// alone could be an identical word elsewhere, or (an insertion's "") any caret, such as the
    /// stale one Chromium reads back for a moment after `select`.
    #[doc(hidden)] // pub for tests
    pub fn selection_is(&self, target: &Range, words: &str) -> bool {
        let Inner::Uia { element, .. } = &self.inner else { return false };
        let t = &target.0;
        let at = |r: &uiautomation::patterns::UITextRange| {
            r.compare_endpoints(Start, t, Start).is_ok_and(|c| c == 0) && r.compare_endpoints(End, t, End).is_ok_and(|c| c == 0)
        };
        element
            .get_pattern::<UITextPattern>()
            .and_then(|tp| tp.get_selection())
            .is_ok_and(|sel| matches!(sel.as_slice(), [r] if at(r) && r.get_text(-1).is_ok_and(|t| t == words)))
    }

    /// The focused element is still this field, in the same foreground window.
    pub(crate) fn still_focused(&self, ui: &Ui) -> bool {
        let any_app = Policy { never: vec![], builtin: false, ..Policy::default() };
        matches!(focused(ui, &any_app), Focus::Field(f) if f.same_as(self))
    }

    /// The field now holds `want` where `read.text` was: the whole text for a full read, the
    /// window from the same paragraph start for a truncated one.
    fn holds(&self, ui: &Ui, read: &Read, want: &str) -> bool {
        if !read.truncated {
            return self.read(ui).is_ok_and(|r| r.text == want);
        }
        let Base::Paragraph(b) = &read.base else { return false };
        let Ok(base) = clone_range(b) else { return false };
        let r = Read { id: read.id, text: want.to_string(), truncated: true, base: Base::Paragraph(base) };
        self.range(&r, 0, want.chars().count(), false).is_some()
    }

    /// Replaces the suggestion's words: re-reads and checks every guard, selects the words,
    /// checks the selection and the guards again, then sends the replacement (`Type`: one
    /// `SendInput` batch; `Paste`: `clip::paste`). Ok once the field holds the fixed text (1 s).
    pub fn apply(&self, ui: &Ui, read: &Read, s: &Suggestion, method: Method) -> Result<(), ApplyError> {
        let (element, hwnd) = match &self.inner {
            Inner::Uia { element, hwnd } => (element, *hwnd),
            Inner::PowerPoint(b) => return b.apply(self, ui, read, s, method),
        };
        if s.start == s.end && s.replacement.is_empty() {
            return Ok(()); // nothing to do; Delete would remove the next character
        }
        self.take_focus_back(ui, element, hwnd);
        let now = self.read(ui).map_err(ApplyError::Failed)?;
        let range = self.range(read, s.start, s.end, true);
        guard(&Guard {
            same_field: self.still_focused(ui),
            // As in `last_check`: a truncated read's window can't be compared whole; the
            // prefix-checked range is the check.
            text_same: read.truncated || now.text == read.text,
            range_found: range.is_some(),
            keys_down: keys_down(),
            composing: composing(element),
            same_foreground: foreground_is(hwnd),
        })?;
        let Some(range) = range else { return Err(ApplyError::NotFound) };
        let words: String = read.text.chars().skip(s.start).take(s.end - s.start).collect();
        let before: String = read.text.chars().take(s.start).collect();
        let after: String = read.text.chars().skip(s.end).collect();
        let want = format!("{before}{}{after}", s.replacement);
        let now = || self.read(ui).map(|r| r.text).unwrap_or_default();
        let selected = || self.selection_is(&range, &words);
        let _scroll = ScrollKeeper::new(ui, element); // put back when this returns, whatever it returns
        range.select().map_err(ApplyError::Failed)?;
        // Chromium: `select` returns before the renderer has moved the selection, which reads
        // back as the old caret for some 5-40 ms. Wait for it here; `last_check` still requires it.
        wait_every(Duration::from_millis(500), POLL, selected);
        // Every guard again, run right before the keystrokes (by `paste` too, after it has saved
        // the clipboard). Field order is evaluation order: the instant foreground check comes last.
        let last_check = || {
            let selected = selected();
            guard(&Guard {
                // A truncated read's window can't be re-read as is; the prefix-checked range covers it.
                text_same: read.truncated || self.read(ui).is_ok_and(|r| r.text == read.text),
                range_found: selected && self.range(read, s.start, s.end, true).is_some(),
                same_field: self.still_focused(ui),
                keys_down: keys_down(),
                composing: composing(element),
                same_foreground: foreground_is(hwnd),
            })
        };
        let sent = match method {
            Method::Type => last_check().and_then(|()| send_text(&s.replacement)),
            // `holds` reads the field back, so the text may go on the clipboard at once (`clip::paste_with`).
            Method::Paste => last_check().and_then(|()| match clip::paste_with(&s.replacement, true, last_check, || self.holds(ui, read, &want)) {
                // A clipboard too big to save and put back is left alone (nothing was sent): the text is typed instead.
                Err(ApplyError::Failed(why)) if why == clip::TOO_BIG => last_check().and_then(|()| send_text(&s.replacement)),
                other => other,
            }),
        };
        let lost = sent == Err(ApplyError::ClipboardLost);
        match sent {
            Ok(()) | Err(ApplyError::ClipboardLost) => {}
            // Part of it went out.
            Err(ApplyError::Unverified { .. }) => return Err(ApplyError::Unverified { now: now() }),
            // Refused with the words selected: the writer's next key would replace them, so
            // leave just a caret at their end.
            Err(e) => {
                let r = &range.0;
                let _ = r.move_endpoint_by_range(Start, r, End).and_then(|()| r.select());
                return Err(e);
            }
        }
        if wait_every(Duration::from_secs(1), POLL, || self.holds(ui, read, &want)) {
            if lost { Err(ApplyError::ClipboardLost) } else { Ok(()) }
        } else {
            Err(ApplyError::Unverified { now: now() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Guard {
        Guard { same_field: true, same_foreground: true, text_same: true, range_found: true, keys_down: false, composing: false }
    }

    #[test]
    fn a_line_break_is_shift_enter_and_a_letter_is_a_key_down_and_up() {
        assert_eq!(text_inputs("ab").len(), 4);
        assert_eq!(text_inputs("a\n\nb").len(), 2 + 4 + 4 + 2, "each line break is Shift down, Enter down and up, Shift up");
        assert_eq!(text_inputs("\u{1F600}").len(), 4, "a character outside the basic plane is two units, each down and up");
    }

    #[test]
    fn notepad_pastes_every_non_empty_replacement_and_others_type() {
        // A typed batch came out as "reeeeee" in Notepad ("receive", 7 characters), so nothing is typed there.
        assert_eq!(method_for("notepad.exe", "a"), Method::Paste, "1 character");
        assert_eq!(method_for("notepad.exe", "receive"), Method::Paste, "7 characters");
        assert_eq!(method_for("Notepad.exe", "goes"), Method::Paste, "exe names without case");
        assert_eq!(method_for("notepad.exe", &"\u{e9}".repeat(8)), Method::Paste);
        assert_eq!(method_for("notepad.exe", "him literally everything"), Method::Paste);
        for spaced in ["goes ", " goes", "a b", "a\nb", "a\u{A0}b"] {
            assert_eq!(method_for("notepad.exe", spaced), Method::Paste, "{spaced:?}");
        }
        // A deletion presses Delete, which no paste can do.
        assert_eq!(method_for("notepad.exe", ""), Method::Type);
        // Every other app keeps typing.
        for exe in ["winword.exe", "chrome.exe", "wordpad.exe"] {
            for text in ["", "goes", "receive", "him literally everything"] {
                assert_eq!(method_for(exe, text), Method::Type, "{exe} {text:?}");
            }
        }
    }

    #[test]
    fn a_scroll_is_a_change_of_more_than_float_noise() {
        assert!(!moved(72.688, 72.688));
        assert!(!moved(72.688, 72.6881));
        assert!(moved(72.688, 73.1), "one line of a long text");
    }

    #[test]
    fn every_guard_refuses_on_its_own() {
        assert_eq!(guard(&ok()), Ok(()));
        assert_eq!(guard(&Guard { same_field: false, ..ok() }), Err(ApplyError::NotFocused));
        assert_eq!(guard(&Guard { same_foreground: false, ..ok() }), Err(ApplyError::NotFocused));
        assert_eq!(guard(&Guard { text_same: false, ..ok() }), Err(ApplyError::TextChanged));
        assert_eq!(guard(&Guard { range_found: false, ..ok() }), Err(ApplyError::NotFound));
        assert_eq!(guard(&Guard { keys_down: true, ..ok() }), Err(ApplyError::KeysDown));
        assert_eq!(guard(&Guard { composing: true, ..ok() }), Err(ApplyError::Composing));
    }
}
