mod common;

use common::{no_policy, set_test_clipboard, Fixture};
use nitpicky_win::apply::ApplyError;
use nitpicky_win::field::Ui;
use nitpicky_win::select::{replace_selection, selection, selection_with, Via};
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_SHIFT};

/// Shift held down (injected) until dropped.
struct ShiftDown;

impl ShiftDown {
    fn new() -> ShiftDown {
        ShiftDown::send(KEYBD_EVENT_FLAGS(0));
        ShiftDown
    }
    fn send(flags: KEYBD_EVENT_FLAGS) {
        let ki = KEYBDINPUT { wVk: VK_SHIFT, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 };
        let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
        unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
    }
}

impl Drop for ShiftDown {
    fn drop(&mut self) {
        ShiftDown::send(KEYEVENTF_KEYUP);
    }
}

#[test]
fn reads_and_replaces_the_selected_words() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    f.send("select 4 6");
    let ui = Ui::new().unwrap();
    let sel = selection(&ui, &no_policy()).unwrap();
    assert_eq!((sel.text.as_str(), sel.via), ("go", Via::Field));
    replace_selection(&ui, &sel, "goes").unwrap();
    assert_eq!(f.text(), "She goes home.");
}

/// A whole sentence (~100 characters) replaced in Windows 11
/// A ~100-character replacement typed (the fixture isn't notepad.exe: only Notepad pastes more than one word,
/// `apply::method_for`) lands exactly, in Notepad's own control too, and the clipboard is left as it was.
#[test]
fn a_long_replacement_lands_exactly_and_the_clipboard_is_untouched() {
    if !common::ui_tests_on() { return; }
    let old = "I told him literaly everything about the trip and he still went ahead and booked the wrong flight.";
    let new = "I told him literally everything about the trip, and he still went ahead and booked the wrong flight.";
    // "notepad": Windows 11 Notepad's own control (RichEditD2DPT), spell checking on as in Notepad.
    for (kind, opts) in [("edit", 0), ("rich", 0), ("notepad", 0x800)] {
        let f = Fixture::start(kind, old);
        let (before, _owner) = set_test_clipboard();
        if opts != 0 {
            f.send(&format!("langopts {opts}"));
        }
        f.send(&format!("select 0 {}", old.chars().count()));
        let ui = Ui::new().unwrap();
        let sel = selection(&ui, &no_policy()).unwrap();
        assert_eq!(sel.text, old, "{kind}");
        let r = replace_selection(&ui, &sel, new);
        assert_eq!((r, f.text()), (Ok(()), new.to_string()), "{kind}");
        assert_eq!(common::read_clipboard_ignoring_exclusions(), before, "{kind}");
    }
}

#[test]
fn a_changed_selection_is_not_replaced() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    f.send("select 4 6");
    let ui = Ui::new().unwrap();
    let sel = selection(&ui, &no_policy()).unwrap();
    f.send("select 0 3");
    assert_eq!(replace_selection(&ui, &sel, "goes"), Err(ApplyError::TextChanged));
    assert_eq!(f.text(), "She go home.");
}

#[test]
fn a_password_selection_is_refused() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("password", "secret");
    f.send("select 0 6");
    assert!(selection(&Ui::new().unwrap(), &no_policy()).is_err());
    // Even with the clipboard path forced.
    let (_, _owner) = set_test_clipboard();
    assert!(selection_with(&Ui::new().unwrap(), &no_policy(), true).is_err());
}

/// A selection in read-only text (a page, a chat history, a reading pane) is refused: no Ctrl+C,
/// which would put it into Win+V history through the app's own copy.
#[test]
fn a_read_only_selection_is_refused_without_a_copy() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    f.send("select 4 6");
    f.send("readonly 1");
    let seq = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    let r = selection(&Ui::new().unwrap(), &no_policy());
    assert_eq!(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }, seq, "nothing went through the clipboard");
    assert_eq!(r.map(|s| s.text), Err("Not checked: read-only text".to_string()));
}

#[test]
fn no_selection_asks_for_one() {
    if !common::ui_tests_on() { return; }
    let _f = Fixture::start("rich", "She go home."); // caret at the end, nothing selected
    assert_eq!(selection(&Ui::new().unwrap(), &no_policy()).unwrap_err(), "Select some text first.");
}

#[test]
fn the_clipboard_path_copies_and_pastes_and_gives_the_clipboard_back() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("edit", "She go home.");
    let (before, _owner) = set_test_clipboard(); // _owner puts the real clipboard back
    f.send("select 4 6");
    let ui = Ui::new().unwrap();
    let sel = selection_with(&ui, &no_policy(), true).unwrap();
    assert_eq!((sel.text.as_str(), sel.via), ("go", Via::Clipboard));
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before);
    f.send("select 0 3");
    assert_eq!(replace_selection(&ui, &sel, "goes"), Err(ApplyError::TextChanged));
    assert_eq!(f.text(), "She go home.");
    f.send("select 4 6");
    replace_selection(&ui, &sel, "goes").unwrap();
    assert_eq!(f.text(), "She goes home.");
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before);
}

#[test]
fn a_paste_that_does_not_land_is_reported_not_ok() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("edit", "She go home.");
    let (before, _owner) = set_test_clipboard();
    f.send("select 4 6");
    let ui = Ui::new().unwrap();
    let sel = selection_with(&ui, &no_policy(), true).unwrap();
    f.send("readonly 1"); // the target ignores the paste
    // (a multi-line EDIT's UI Automation text ends with a line break)
    assert!(matches!(replace_selection(&ui, &sel, "goes"), Err(ApplyError::Unverified { now }) if now.trim_end() == "She go home."));
    assert_eq!(f.text(), "She go home.");
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before);
}

/// The writer still holds the shortcut's keys while another window comes to the front: the
/// Ctrl+C must not go to that window.
#[test]
fn a_window_that_comes_to_the_front_during_the_modifier_wait_is_not_copied() {
    if !common::ui_tests_on() { return; }
    let a = Fixture::start("edit", "She go home.");
    let b = Fixture::start_another("edit", "Other window.");
    b.send("select 0 5");
    common::bring_to_front(a.hwnd);
    assert!(common::wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == a.hwnd).is_some(), "a never came back to the front");
    a.send("select 4 6");
    let (before, _owner) = set_test_clipboard();
    let ui = Ui::new().unwrap();
    let held = ShiftDown::new();
    let bh = b.hwnd.0 as isize;
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let b = HWND(bh as *mut _);
        common::bring_to_front(b);
        let front = common::wait_until(Duration::from_secs(3), || unsafe { GetForegroundWindow() } == b).is_some();
        drop(held);
        front
    });
    let r = selection_with(&ui, &no_policy(), true);
    assert!(t.join().unwrap(), "b never came to the front: the test proves nothing");
    assert_eq!(r.map(|s| s.text), Err(ApplyError::NotFocused.message()));
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before);
    assert_eq!((a.text(), b.text()), ("She go home.".to_string(), "Other window.".to_string()));
}

#[test]
fn a_held_modifier_refuses_the_copy_instead_of_sending_ctrl_shift_c() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("edit", "She go home.");
    let (before, _owner) = set_test_clipboard();
    f.send("select 4 6");
    let ui = Ui::new().unwrap();
    let held = ShiftDown::new();
    let err = selection_with(&ui, &no_policy(), true).unwrap_err();
    assert_eq!(err, ApplyError::KeysDown.message());
    drop(held);
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before, "nothing was copied");
    // Released in time (within a second) the copy goes ahead.
    let held = ShiftDown::new();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
    });
    assert_eq!(selection_with(&ui, &no_policy(), true).unwrap().text, "go");
}

/// The panel's Copy: our text on the clipboard (to stay there) as a normal entry, in Win+V history
/// like any app's Copy: none of the exclusion formats.
#[test]
fn copy_puts_the_text_on_the_clipboard_as_a_normal_entry() {
    if !common::ui_tests_on() { return; }
    let _screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner()); // the tests' clipboard lock
    let (before, _owner) = set_test_clipboard(); // _owner puts the real clipboard back
    nitpicky_win::clip::set_text("She goes home.").unwrap();
    let now = common::read_clipboard_ignoring_exclusions();
    let wide: Vec<u8> = "She goes home.\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(now.contains(&(13, wide)), "not our text: {now:?}");
    // The writer's HTML, private format and file list are gone (TEXT, OEMTEXT and LOCALE are made by Windows from ours).
    assert!(before.iter().filter(|(f, _)| ![1, 7, 13, 16].contains(f)).all(|(f, _)| now.iter().all(|(g, _)| g != f)), "{now:?}");
    for name in common::EXCLUSIONS {
        assert!(!common::clipboard_has(name), "{name} is there");
    }
}
