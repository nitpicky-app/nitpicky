//! The keys dictation sends into the app the writer is in. Typing the words (as an accepted fix is typed: one SendInput batch, or a
//! paste in Windows 11 Notepad, which drops typed batches), Backspace for the checked removal of what was typed, and which window has focus.
//! The one read here is `before_caret`: a fresh TextPattern read of the text right before the caret, for the checked removal of what was typed.
use crate::apply::{key, keys_down, method_for, send, send_text, ApplyError, Method};
use crate::clip;
use crate::policy::App;
use std::time::Duration;
use windows::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_BACK};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

/// The foreground window's handle and its process, if they can be found.
pub fn foreground() -> Option<(isize, App)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    crate::field::foreground_app(hwnd).ok().map(|app| (hwnd.0 as isize, app))
}

/// Types `text` at the caret of the foreground window. Refused while Shift, Ctrl, Alt or the Windows key is down: the letters would become shortcuts
/// (`ApplyError::KeysDown`, the caller waits and tries again). A paste in Notepad is over in about 30 ms; the writer's clipboard is put back.
pub fn type_text(text: &str) -> Result<(), ApplyError> {
    if text.is_empty() {
        return Ok(());
    }
    if keys_down() {
        return Err(ApplyError::KeysDown);
    }
    let exe = foreground().map(|(_, app)| app.exe).unwrap_or_default();
    match method_for(&exe, text) {
        Method::Type => send_text(text),
        Method::Paste => clip::paste_with(
            text,
            true,
            || if keys_down() { Err(ApplyError::KeysDown) } else { Ok(()) },
            || {
                std::thread::sleep(Duration::from_millis(30));
                true
            },
        ),
    }
}

/// Backspace `n` times, in one batch.
pub fn backspaces(n: usize) -> Result<(), ApplyError> {
    if n == 0 {
        return Ok(());
    }
    if keys_down() {
        return Err(ApplyError::KeysDown);
    }
    let inputs: Vec<_> = (0..n).flat_map(|_| [key(VK_BACK, 0, Default::default()), key(VK_BACK, 0, KEYEVENTF_KEYUP)]).collect();
    send(&inputs)
}

/// At least `chars` characters right before the caret of the focused field, read now through UI Automation's TextPattern (as the selection watcher reads the
/// selection; never a copy, never the checks' last read). None when no field is focused, it has no TextPattern, the read fails, or something is selected.
pub fn before_caret(chars: usize) -> Option<String> {
    use uiautomation::patterns::UITextPattern;
    use uiautomation::types::{TextPatternRangeEndpoint::Start, TextUnit};
    let ui = crate::field::Ui::new().ok()?;
    let element = ui.auto.get_focused_element().ok()?;
    let text = element.get_pattern::<UITextPattern>().ok()?;
    let caret = text.get_selection().ok()?.into_iter().next()?;
    if !caret.get_text(1).ok()?.is_empty() {
        return None; // a selection: typing would replace it
    }
    let before = crate::field::clone_range(&caret).ok()?;
    before.move_endpoint_by_unit(Start, TextUnit::Character, -(chars as i32)).ok()?;
    before.get_text(2 * chars as i32 + 1).ok()
}

/// Mail clients: Outlook (classic, and the new one), Thunderbird, Windows Mail, eM Client and Mailbird, by the lowercase file name of their process. Where
/// dictation's "Lay out emails" is Automatic, the greeting and sign-off are laid out only in these.
pub fn is_mail_app(exe: &str) -> bool {
    matches!(exe.to_lowercase().as_str(), "outlook.exe" | "olk.exe" | "thunderbird.exe" | "hxoutlook.exe" | "hxmail.exe" | "mailclient.exe" | "mailbird.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_mail_clients_are_mail_apps_and_nothing_else_is() {
        for exe in ["outlook.exe", "OLK.EXE", "thunderbird.exe", "HxOutlook.exe", "mailclient.exe", "mailbird.exe"] {
            assert!(is_mail_app(exe), "{exe}");
        }
        for exe in ["notepad.exe", "chrome.exe", "outlookfake.exe", "slack.exe", ""] {
            assert!(!is_mail_app(exe), "{exe}");
        }
    }
}
