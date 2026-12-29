//! The tray popup and the setup window are the windows of ours that take focus; the floating ones still never do: shown while the popup is in
//! front, or clicked after it closes. The popup opens above the tray inside the work area, and closes on Escape and on a click outside; the
//! setup window keeps Windows' own title bar behaviour (UI test: NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{wait_until, Fixture};
use std::time::{Duration, Instant};
use ui::{click, focused_control, front, screen_locked, App};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, IsWindow, IsWindowVisible, PostMessageW, WindowFromPoint, GA_ROOT, WM_CLOSE};

fn hwnd(n: &str) -> HWND {
    HWND(n.parse::<isize>().unwrap() as *mut _)
}

/// Clicks the pill's centre (checked to be the pill first, and at least 1 s after it showed) and waits for its page to
/// report the click.
fn click_pill(app: &App, pill: HWND) {
    let r = common::window_rect(pill);
    let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, pill, "the pill isn't the window under its own centre ({x}, {y}): {under:?} {:?}", common::title_of(under));
    click(x, y);
    let line = app.lines.recv_timeout(Duration::from_secs(2)).expect("the click never reached the pill's page");
    assert_eq!(line, "pill-clicked");
}

/// Starts the app with its popup open (--open-popup) and the pill: the popup's and the pill's windows.
fn start_with_popup(extra: &[&str]) -> (App, HWND, HWND) {
    let mut args = vec!["--test-pill", "--open-popup"];
    args.extend_from_slice(extra);
    let app = App::start(&args);
    let (mut popup, mut pill) = (None, None);
    let deadline = Instant::now() + Duration::from_secs(30);
    while popup.is_none() || pill.is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = app.lines.recv_timeout(left).expect("the app never showed the popup and the pill");
        if let Some(h) = line.strip_prefix("popup ") {
            popup = Some(hwnd(h));
        } else if let Some(h) = line.strip_prefix("ready ") {
            pill = Some(hwnd(h));
        } else {
            panic!("the app said {line:?}");
        }
    }
    (app, popup.unwrap(), pill.unwrap())
}

#[test]
fn showing_the_pill_leaves_the_popup_in_front_and_a_click_after_it_closes_leaves_the_writer() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let f = Fixture::start("rich", "She go home.");
    let (app, popup, pill) = start_with_popup(&[]);
    let shown = Instant::now();
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == popup).unwrap_or_else(|| panic!("the popup didn't come to the front: {}", front()));

    // Shown with the popup in front: our own process has the foreground, so only a show that never activates (windows::place) keeps it
    // there. Not clicked meanwhile: with our process in front, WebView2 takes focus on a click.
    std::thread::sleep(Duration::from_secs(1).saturating_sub(shown.elapsed()));
    assert!(unsafe { IsWindowVisible(pill) }.as_bool(), "the pill didn't show");
    assert_eq!(unsafe { GetForegroundWindow() }, popup, "showing the pill took the foreground: {} is in front", front());

    // Escape closes it (hidden, not destroyed); the app lives on, and the writer's window keeps the foreground through a pill click.
    chord(popup, &[VK_ESCAPE]);
    wait_until(Duration::from_secs(5), || !unsafe { IsWindowVisible(popup) }.as_bool()).expect("Escape didn't close the popup");
    if unsafe { GetForegroundWindow() } != f.hwnd {
        common::bring_to_front(f.hwnd);
    }
    wait_until(Duration::from_secs(3), || unsafe { GetForegroundWindow() } == f.hwnd).unwrap_or_else(|| panic!("the fixture isn't in front: no click ({})", front()));
    click_pill(&app, pill);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "clicking the pill took the foreground: {} is in front", front());
    assert_eq!(focused_control(f.hwnd), f.control, "the fixture's control lost keyboard focus");
}

/// The popup opens inside the work area of its monitor, at the size place.rs gives it (372 x 480 and its frame), and a click outside closes it.
#[test]
fn the_popup_opens_inside_the_work_area_and_a_click_outside_closes_it() {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let f = Fixture::start("rich", "She go home.");
    let (_app, popup, _pill) = start_with_popup(&[]);
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == popup).unwrap_or_else(|| panic!("the popup didn't come to the front: {}", front()));
    std::thread::sleep(Duration::from_millis(600));
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    assert!(unsafe { GetMonitorInfoW(MonitorFromWindow(popup, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool());
    let (w, r) = (info.rcWork, common::window_rect(popup));
    println!("popup {r:?} in work area ({}, {}, {}, {})", w.left, w.top, w.right, w.bottom);
    assert!(r.left >= w.left && r.top >= w.top && r.left + r.width <= w.right && r.top + r.height <= w.bottom, "the popup {r:?} isn't inside the work area");
    assert!(r.width >= 392 && r.height >= 300, "the popup is the wrong size: {r:?}");

    // A click on the writer's window (outside the popup) takes the focus from it: it closes. (Still up until then.)
    assert!(unsafe { IsWindowVisible(popup) }.as_bool(), "the popup closed by itself");
    let fr = f.window_rect();
    let (x, y) = (fr.left + fr.width / 2, fr.top + fr.height / 2);
    assert!(x < r.left || x > r.left + r.width || y < r.top || y > r.top + r.height, "the fixture's centre is under the popup");
    click(x, y);
    wait_until(Duration::from_secs(5), || !unsafe { IsWindowVisible(popup) }.as_bool()).unwrap_or_else(|| panic!("a click outside didn't close the popup: {} is in front", front()));
}

/// Presses `keys` in order and lets go in reverse (one SendInput batch) if `w` is in front.
fn chord(w: HWND, keys: &[windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
    let key = |vk, flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    let inputs: Vec<INPUT> = keys.iter().map(|&k| key(k, KEYBD_EVENT_FLAGS(0))).chain(keys.iter().rev().map(|&k| key(k, KEYEVENTF_KEYUP))).collect();
    assert_eq!(unsafe { GetForegroundWindow() }, w, "our window isn't in front: no keys ({})", front());
    assert_eq!(unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize, inputs.len());
}

/// The setup window draws its own title bar (no system frame) and keeps Windows' own: the system menu on Alt+Space, closing
/// on Alt+F4 (the app lives on), and the resizable frame snapping needs.
#[test]
fn the_setup_title_bar_keeps_the_keyboard_and_snap() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F4, VK_MENU, VK_SPACE};
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GetWindowLongPtrW, GetWindowThreadProcessId, GUITHREADINFO, GUI_SYSTEMMENUMODE, GWL_STYLE, WS_CAPTION, WS_MAXIMIZEBOX, WS_SYSMENU, WS_THICKFRAME};
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let _screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!("nitpicky-app-title-bar-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(&["--test-pill", "--settings", path.to_str().unwrap()]);
    let deadline = Instant::now() + Duration::from_secs(30);
    let settings = loop {
        let line = app.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("the app never showed the setup window");
        if let Some(h) = line.strip_prefix("welcome ") {
            break hwnd(h);
        }
    };
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == settings).unwrap_or_else(|| panic!("the setup window didn't come to the front: {}", front()));
    std::thread::sleep(Duration::from_millis(500)); // its page loaded and settled

    // No system caption (ours is drawn), but the frame Windows snaps and resizes, and the system menu.
    let style = unsafe { GetWindowLongPtrW(settings, GWL_STYLE) } as u32;
    println!("style {style:#x}");
    assert!(style & WS_THICKFRAME.0 != 0 && style & WS_MAXIMIZEBOX.0 != 0, "no resizable frame (snap needs it): {style:#x}");
    assert!(style & WS_SYSMENU.0 != 0, "no system menu: {style:#x}");
    let caption = style & WS_CAPTION.0 == WS_CAPTION.0;
    println!("WS_CAPTION {caption} (a frameless window may keep it for Windows' animations; nothing of it is drawn)");

    // Alt+Space opens the system menu; Escape closes it.
    chord(settings, &[VK_MENU, VK_SPACE]);
    let thread = unsafe { GetWindowThreadProcessId(settings, None) };
    let in_menu = || {
        let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        unsafe { GetGUIThreadInfo(thread, &mut gui) }.is_ok() && gui.flags.0 & GUI_SYSTEMMENUMODE.0 != 0
    };
    let opened = wait_until(Duration::from_secs(2), in_menu).is_some();
    // The first Escape closes the menu, the second leaves menu mode.
    chord(settings, &[VK_ESCAPE]);
    assert!(opened, "Alt+Space didn't open the system menu");
    if wait_until(Duration::from_millis(500), || !in_menu()).is_none() {
        chord(settings, &[VK_ESCAPE]);
    }
    wait_until(Duration::from_secs(2), || !in_menu()).expect("Escape didn't close the system menu");
    wait_until(Duration::from_secs(2), || unsafe { GetForegroundWindow() } == settings).expect("the setup window left the front");

    // Alt+F4 closes it; the app lives on in the tray.
    chord(settings, &[VK_MENU, VK_F4]);
    wait_until(Duration::from_secs(5), || !unsafe { IsWindow(Some(settings)) }.as_bool()).expect("Alt+F4 didn't close the setup window");
    std::thread::sleep(Duration::from_millis(500));
    assert!(app.child.try_wait().unwrap().is_none(), "closing the setup window ended the app");
    drop(app);
    let _ = std::fs::remove_file(&path);
}

/// No settings file: the first-run window shows (in front, our own title bar); closing it saves the settings, so the next start
/// with that file shows none; one with --after-setup (the installer's Run Nitpicky) shows it again.
#[test]
fn the_first_run_window_shows_once_and_closing_it_saves_the_settings() {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_STYLE, WS_THICKFRAME};
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let _screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!("nitpicky-app-first-run-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let app = App::start(&["--test-pill", "--settings", path.to_str().unwrap()]);
    let deadline = Instant::now() + Duration::from_secs(30);
    let welcome = loop {
        let line = app.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())).expect("the app never showed the first-run window");
        if let Some(h) = line.strip_prefix("welcome ") {
            break hwnd(h);
        }
    };
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == welcome).unwrap_or_else(|| panic!("the first-run window didn't come to the front: {}", front()));
    let style = unsafe { GetWindowLongPtrW(welcome, GWL_STYLE) } as u32;
    assert!(style & WS_THICKFRAME.0 != 0, "no resizable frame (snap needs it): {style:#x}");
    assert!(!path.exists(), "the settings were saved before the window closed");

    unsafe { PostMessageW(Some(welcome), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let line = loop {
        let line = app.lines.recv_timeout(until.saturating_duration_since(Instant::now())).expect("closing the first-run window said nothing");
        if line.starts_with("welcome closed") {
            break line;
        }
    };
    assert_eq!(line, "welcome closed, saved: true");
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["grammar_model"], "standard", "{saved}");
    drop(app);

    // With the file there: no first-run window.
    let app = App::start(&["--test-pill", "--settings", path.to_str().unwrap()]);
    let until = Instant::now() + Duration::from_secs(8);
    while let Ok(line) = app.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
        assert!(!line.starts_with("welcome"), "the first-run window showed again: {line}");
    }
    drop(app);

    // The installer's Run Nitpicky (--after-setup): the setup window, with the file there.
    let app = App::start(&["--test-pill", "--settings", path.to_str().unwrap(), "--after-setup"]);
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let line = app.lines.recv_timeout(until.saturating_duration_since(Instant::now())).expect("--after-setup didn't show the setup window");
        if line.starts_with("welcome ") {
            break;
        }
    }
    drop(app);
    let _ = std::fs::remove_file(&path);
}
