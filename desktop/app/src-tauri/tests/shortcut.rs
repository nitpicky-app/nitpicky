//! The check shortcut opens the panel on the selection, and its Replace puts the fixed text in with the writer's window kept in
//! front and their clipboard untouched; a shortcut another program holds gives a notice and the app runs on (UI tests:
//! NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{wait_until, Fixture};
use std::time::{Duration, Instant};
use ui::{click, click_held, front, screen_locked, window_of, App, TestSettings};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    VIRTUAL_KEY, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, IsWindowVisible, WindowFromPoint, GA_ROOT};

const N: VIRTUAL_KEY = VIRTUAL_KEY(b'N' as u16);

fn visible(w: HWND) -> bool {
    unsafe { IsWindowVisible(w).as_bool() }
}

/// Ctrl+Shift+N (the default check shortcut) in one SendInput batch.
fn press_check_shortcut() {
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } } };
    let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
    let inputs = [key(VK_CONTROL, down), key(VK_SHIFT, down), key(N, down), key(N, up), key(VK_SHIFT, up), key(VK_CONTROL, up)];
    assert_eq!(unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) }, inputs.len() as u32);
}

/// The app's selection panel once it shows (10 s limit).
fn panel_shown(pid: u32) -> HWND {
    let mut panel = HWND::default();
    wait_until(Duration::from_secs(10), || {
        panel = window_of(pid, w!("nitpicky-panel")).filter(|&w| visible(w)).unwrap_or_default();
        !panel.is_invalid()
    })
    .expect("the check shortcut didn't show nitpicky-panel within 10 s");
    panel
}

/// Button `name`'s centre in the newest layout (`button <name> 0 <x> <y>`, physical screen pixels), at least 1 s after the panel
/// showed (a freshly shown window can drop a click), checked to be on the panel.
fn button(app: &App, panel: HWND, shown: Instant, name: &str) -> (i32, i32) {
    let mut at: Option<(i32, i32)> = None;
    let deadline = Instant::now() + Duration::from_secs(15);
    while at.is_none() || shown.elapsed() < Duration::from_secs(1) {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = app.lines.recv_timeout(left.min(Duration::from_millis(100))) else {
            assert!(Instant::now() < deadline, "the panel never reported a {name} button");
            continue;
        };
        // Then the newest of any reported meanwhile.
        for line in std::iter::once(line).chain(app.lines.try_iter()) {
            if let ["button", b, _, x, y] = line.split(' ').collect::<Vec<_>>()[..] {
                if b == name {
                    at = Some((x.parse().unwrap(), y.parse().unwrap()));
                }
            }
        }
    }
    let (x, y) = at.unwrap();
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    let rect = common::window_rect(panel);
    assert_eq!(under, panel, "the panel ({rect:?}) isn't under its {name} button ({x}, {y}): {under:?} {:?}", common::title_of(under));
    (x, y)
}

#[test]
fn the_check_shortcut_opens_the_selection_and_replace_fixes_it() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-shortcut") else { return };
    let settings = TestSettings::new("shortcut", &grammar);
    // (The int8 model leaves the shorter "She go home." alone.)
    let f = Fixture::start("rich", "She go home every day.");
    f.send("select 0 22");
    let (before, _owner) = common::set_test_clipboard(); // _owner puts the real clipboard back
    let app = App::start(&["--settings", settings.path(), "--test-report-layout"]);
    let pid = app.child.id();

    // The pill up: the app has started (its shortcuts are registered before the checks start).
    wait_until(Duration::from_secs(15), || window_of(pid, w!("nitpicky-pill")).is_some_and(visible)).expect("no nitpicky-pill window showed within 15 s");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no keys ({})", front());
    press_check_shortcut();

    let panel = panel_shown(pid);
    let shown = Instant::now();
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "opening the panel took the foreground: {} is in front", front());
    let (x, y) = button(&app, panel, shown, "replace");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    click(x, y);

    wait_until(Duration::from_secs(5), || f.text() == "She goes home every day.").unwrap_or_else(|| panic!("the text is {:?} 5 s after Replace", f.text()));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "Replace took the foreground: {} is in front", front());
    wait_until(Duration::from_secs(5), || !visible(panel)).expect("the panel stayed open after Replace");
    assert_eq!(common::read_clipboard_ignoring_exclusions(), before, "the writer's clipboard changed");
}

/// A selection panel can always be dismissed: its Close button (the text untouched), a click outside it, or the writer's window leaving the front
/// (even with no pill to click).
#[test]
fn the_selection_panel_closes_with_its_close_button_and_when_the_writer_leaves() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-close") else { return };
    let settings = TestSettings::new("close", &grammar);
    let f = Fixture::start("rich", "She go home every day.");
    f.send("select 0 22");
    let app = App::start(&["--settings", settings.path(), "--test-report-layout"]);
    let pid = app.child.id();
    wait_until(Duration::from_secs(15), || window_of(pid, w!("nitpicky-pill")).is_some_and(visible)).expect("no nitpicky-pill window showed within 15 s");

    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no keys ({})", front());
    press_check_shortcut();
    let panel = panel_shown(pid);
    let (x, y) = button(&app, panel, Instant::now(), "close");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    click(x, y);
    wait_until(Duration::from_secs(5), || !visible(panel)).expect("Close didn't close the panel");
    assert_eq!(f.text(), "She go home every day.");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "Close took the foreground: {} is in front", front());

    // A click outside it (in the fixture's text, checked to be the fixture): closed, and the click reached the fixture.
    press_check_shortcut();
    let panel = panel_shown(pid);
    std::thread::sleep(Duration::from_secs(1));
    let c = common::window_rect(f.control);
    let (x, y) = (c.left + 6, c.top + 14);
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, f.hwnd, "the fixture isn't under ({x}, {y}): no click ({:?})", common::title_of(under));
    click_held(x, y, Duration::from_millis(60));
    wait_until(Duration::from_secs(2), || !visible(panel)).expect("a click outside didn't close the selection panel");
    assert_eq!((f.selection(), f.text().as_str()), ((0, 0), "She go home every day."));
    f.send("select 0 22");

    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no keys ({})", front());
    press_check_shortcut();
    panel_shown(pid);
    let other = Fixture::start_another("edit", "Another window.");
    assert_eq!(unsafe { GetForegroundWindow() }, other.hwnd);
    wait_until(Duration::from_secs(5), || !visible(panel)).expect("the panel stayed open with another window in front");
}

/// Holds Ctrl+Shift+N as another program would (RegisterHotKey on this thread) until dropped.
struct Held(bool);

impl Held {
    fn check_shortcut() -> Held {
        // Already taken (the user's own Nitpicky, say): it is held either way.
        Held(unsafe { RegisterHotKey(None, 0x4E50, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, N.0 as u32) }.is_ok())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.0 {
            let _ = unsafe { UnregisterHotKey(None, 0x4E50) };
        }
    }
}

/// No screen needed: nothing is clicked or typed.
#[test]
fn a_shortcut_another_program_holds_gives_a_notice_and_the_app_runs() {
    if !common::ui_tests_on() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-taken") else { return };
    let settings = TestSettings::new("taken", &grammar);
    let _held = Held::check_shortcut();
    let mut app = App::start(&["--settings", settings.path()]);
    let mut notices = vec![];
    let deadline = Instant::now() + Duration::from_secs(20);
    while !notices.iter().any(|n: &String| n.contains("Ctrl+Shift+N")) {
        assert!(app.child.try_wait().unwrap().is_none(), "the app exited (another Nitpicky running?)");
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no notice for the taken shortcut within 20 s: {notices:?}");
        if let Ok(line) = app.lines.recv_timeout(left.min(Duration::from_millis(200))) {
            notices.extend(line.strip_prefix("notice: ").map(String::from));
        }
    }
    // The pause shortcut's would come right after.
    std::thread::sleep(Duration::from_secs(1));
    notices.extend(app.lines.try_iter().filter_map(|l| l.strip_prefix("notice: ").map(String::from)));
    assert_eq!(notices.len(), 1, "only the check shortcut is taken: {notices:?}");
    assert!(notices[0].contains("another program"), "{}", notices[0]);
    assert!(app.child.try_wait().unwrap().is_none(), "the app stopped after the notice");
}
