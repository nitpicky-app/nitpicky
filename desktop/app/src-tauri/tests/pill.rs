//! The pill shows up beside the text box being typed in, without taking the foreground, and takes a click
//! 300 ms after it reappears (UI test: NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{wait_until, Fixture};
use nitpicky_win::field::Rect;
use std::time::{Duration, Instant};
use ui::{click, front, screen_locked, window_of, App, TestSettings};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GetWindowLongW, IsWindowVisible, WindowFromPoint, GA_ROOT, GWL_EXSTYLE, WS_EX_TRANSPARENT};

/// Visible and taking clicks (a pill kept on screen but "hidden" lets clicks through).
fn shown(w: HWND) -> bool {
    unsafe { IsWindowVisible(w).as_bool() && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 == 0 }
}

fn work_area(w: HWND) -> Rect {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    let r = info.rcWork;
    Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top }
}

/// Pixels between two rects (0 when they touch or overlap).
fn gap(a: &Rect, b: &Rect) -> i32 {
    let dx = (a.left - (b.left + b.width)).max(b.left - (a.left + a.width)).max(0);
    let dy = (a.top - (b.top + b.height)).max(b.top - (a.top + a.height)).max(0);
    dx.max(dy)
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.left < b.left + b.width && b.left < a.left + a.width && a.top < b.top + b.height && b.top < a.top + a.height
}

/// The shown pill's window in the app `pid`, within 15 s.
fn shown_pill(pid: u32) -> HWND {
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(15), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| shown(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no nitpicky-pill window showed within 15 s");
    pill
}

/// Placed like the extension's pill: inside the field's bottom-right corner while that is clear, and never over a visible line
/// of the field's text.
#[test]
fn the_pill_sits_in_a_clear_corner_of_the_field_and_never_over_its_text() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-spot") else { return };
    let settings = TestSettings::new("spot", &grammar);

    // One short line at the top: the bottom-right corner is clear (8 px in, at most 200 % scale).
    let f = Fixture::start("rich", "She go to school every day.");
    let app = App::start(&["--settings", settings.path()]);
    let pill = shown_pill(app.child.id());
    let control = common::window_rect(f.control);
    let in_corner = |r: &Rect| {
        let (dx, dy) = (control.left + control.width - (r.left + r.width), control.top + control.height - (r.top + r.height));
        common::inside(&control, r) && dx <= 16 && dy <= 16
    };
    let placed = wait_until(Duration::from_secs(10), || in_corner(&common::window_rect(pill)));
    assert!(placed.is_some(), "the pill {:?} isn't inside the field's bottom-right corner {control:?}", common::window_rect(pill));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the pill took the foreground: {} is in front", front());

    // Text on every visible line (another fixture in front, the screen lock still held): the pill goes elsewhere, off the lines.
    let f = Fixture::start_another("rich", &"She go to school every day. ".repeat(200));
    let (_ui, field, _) = common::focused_read(&f);
    let lines = field.lines();
    assert!(lines.len() > 5, "the fixture's visible lines: {lines:?}");
    std::thread::sleep(Duration::from_millis(1500)); // the first read and check, and the glide
    let pill = shown_pill(app.child.id());
    for _ in 0..10 {
        let r = common::window_rect(pill);
        assert!(common::inside(&work_area(pill), &r), "the pill {r:?} isn't inside the work area");
        let over: Vec<_> = lines.iter().filter(|l| overlaps(&r, l)).collect();
        assert!(over.is_empty(), "the pill {r:?} is over the lines {over:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the pill took the foreground: {} is in front", front());
}

#[test]
fn the_pill_shows_beside_the_field_and_takes_a_click_300_ms_after_it_reappears() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-pill") else { return };
    let settings = TestSettings::new("pill", &grammar);

    let f = Fixture::start("rich", "She go to school every day.");
    let app = App::start(&["--settings", settings.path()]);
    let pid = app.child.id();
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(15), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| shown(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no nitpicky-pill window showed within 15 s");

    let (r, work, control) = (common::window_rect(pill), work_area(pill), common::window_rect(f.control));
    assert!(common::inside(&work, &r), "the pill {r:?} isn't inside the work area {work:?}");
    assert!(gap(&r, &control) <= 60, "the pill {r:?} is {} px from the field {control:?}", gap(&r, &control));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the pill took the foreground: {} is in front", front());

    // Hidden while a password box is in front (skipped), back when the fixture is.
    let password = Fixture::start_another("password", "secret");
    wait_until(Duration::from_secs(10), || !shown(pill)).expect("the pill stayed up over a password box");
    drop(password);
    // No input is sent to bring the fixture back: it has to come to the front by itself.
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == f.hwnd).unwrap_or_else(|| panic!("the fixture didn't come back to the front: {}", front()));
    wait_until(Duration::from_secs(15), || shown(pill)).expect("the pill didn't come back");
    let back = Instant::now();

    let r = common::window_rect(pill);
    let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
    std::thread::sleep(Duration::from_millis(300).saturating_sub(back.elapsed()));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, pill, "the pill isn't the window under its own centre ({x}, {y}): {under:?} {:?}", common::title_of(under));
    click(x, y);
    let line = app.lines.recv_timeout(Duration::from_secs(1)).expect("a click 300 ms after the pill came back never reached its page");
    assert_eq!(line, "pill-clicked");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "clicking the pill took the foreground: {} is in front", front());
}

/// Selected text gives the pill its wide window (it shows the selection's word and character count, as the extension's pill does) even with the
/// "Always show word and character count" setting off; when the selection ends the pill is compact again, still in the field's clear corner.
#[test]
fn a_selection_widens_the_pill_and_it_narrows_again_when_the_selection_ends() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-pill-selected") else { return };
    let settings = TestSettings::new("pill-selected", &grammar);

    let text = "She go to school every day.";
    let f = Fixture::start("rich", text);
    let app = App::start(&["--settings", settings.path()]);
    let pill = shown_pill(app.child.id());
    let width = || common::window_rect(pill).width;
    std::thread::sleep(Duration::from_millis(1500)); // the first read, the check and the glide
    let normal = width();

    f.send(&format!("select 0 {}", text.chars().count()));
    wait_until(Duration::from_secs(5), || width() > normal * 2).unwrap_or_else(|| panic!("the pill stayed {} px wide with text selected (was {normal})", width()));
    let (r, control) = (common::window_rect(pill), common::window_rect(f.control));
    assert!(common::inside(&control, &r) || gap(&r, &control) <= 60, "the wide pill {r:?} isn't by the field {control:?}");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the pill took the foreground: {} is in front", front());

    f.send("select 0 0");
    wait_until(Duration::from_secs(5), || width() == normal).unwrap_or_else(|| panic!("the pill stayed {} px wide after the selection ended (was {normal})", width()));
}
