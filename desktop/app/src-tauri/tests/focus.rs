//! Clicking the pill leaves the writer's window in front with its keyboard focus (UI test: NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::Fixture;
use std::time::{Duration, Instant};
use ui::{click, focused_control, front, screen_locked, App};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, WindowFromPoint, GA_ROOT};

#[test]
fn clicking_the_pill_leaves_the_writer_in_front() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let f = Fixture::start("rich", "She go home.");
    let app = App::start(&["--test-pill"]);
    let rx = &app.lines;
    let ready = rx.recv_timeout(Duration::from_secs(30)).expect("the app never showed the pill");
    let hwnd = ready.strip_prefix("ready ").unwrap_or_else(|| panic!("the app said {ready:?}"));
    let pill = HWND(hwnd.parse::<isize>().unwrap() as *mut _);
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "showing the pill took the foreground: {} is in front (the app is pid {})", front(), app.child.id());

    let r = common::window_rect(pill);
    let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, pill, "the pill isn't the window under its own centre ({x}, {y}): {under:?} {:?}", common::title_of(under));
    // WebView2 can drop a click that comes within moments of the window being shown (measured: 4 of 8 runs
    // clicking at once got no click; 6 of 6 after 1 s). A person never clicks that fast; this test is about focus.
    std::thread::sleep(Duration::from_secs(1));
    let t = Instant::now();
    click(x, y);
    let line = rx.recv_timeout(Duration::from_secs(1)).expect("the click never reached the pill's page");
    assert_eq!(line, "pill-clicked");
    // Checked when the page reports the click and again 1 s after it (a late activation counts too).
    for _ in 0..2 {
        assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture lost the foreground: {} is in front (the pill is {pill:?})", front());
        assert_eq!(focused_control(f.hwnd), f.control, "the fixture's control lost keyboard focus");
        std::thread::sleep(Duration::from_secs(1).saturating_sub(t.elapsed()));
    }
}
