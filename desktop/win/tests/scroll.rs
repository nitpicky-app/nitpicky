//! A scroll's settle in the run loop: the fixes are located again once the text stops scrolling, but not while the writer's
//! typing is what scrolls it (UI test: NITPICKY_TEST_UI=1).

mod common;

use common::Fixture;
use nitpicky_win::run::{start, Config, LOCATES};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

/// As the app's scroll hook does (follow.rs): a measure for the frame, and the settle QUIET (150 ms) after the last one.
fn scroll_frame_and_settle(handle: &nitpicky_win::run::Handle) {
    handle.scrolled();
    std::thread::sleep(Duration::from_millis(150));
    handle.scroll_settled();
}

#[test]
fn a_scroll_settles_with_a_relocate_but_typing_that_scrolls_the_text_runs_none() {
    if !common::ui_tests_on() {
        return;
    }
    let Some(grammar) = common::grammar_folder("scroll") else { return };
    let mut text: Vec<String> = (0..120).map(|k| format!("Line {k} is here.")).collect();
    text[110] = "She go to school every day.".into();
    // Windows 11 Notepad's own control, the caret (and the view) at the end.
    let f = Fixture::start("notepad", &text.join("\r\n"));
    let (handle, updates) = start(Config { grammar, threads: 2, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec!["fixture.exe".into()] }).unwrap();
    common::wait_for(&updates, Duration::from_secs(30), |u| u.items.iter().any(|i| !i.rects.is_empty())).expect("the fix located");
    std::thread::sleep(Duration::from_millis(1000));

    // A scroll with the text unchanged (a wheel's, a scroll bar's): it settles with a relocate.
    let before = LOCATES.load(Relaxed);
    unsafe { SendMessageW(f.control, 0x00B6, Some(WPARAM(0)), Some(LPARAM(-3))) }; // EM_LINESCROLL
    scroll_frame_and_settle(&handle);
    common::wait_until(Duration::from_millis(500), || LOCATES.load(Relaxed) > before).expect("no relocate after a scroll that settled");

    // Enter at the bottom of the view, every 250 ms (no typing pause): each scrolls the text a line, and no settle relocates.
    std::thread::sleep(Duration::from_millis(300));
    let before = LOCATES.load(Relaxed);
    for _ in 0..6 {
        f.press(VK_RETURN);
        std::thread::sleep(Duration::from_millis(50));
        scroll_frame_and_settle(&handle);
        std::thread::sleep(Duration::from_millis(50));
    }
    let during = LOCATES.load(Relaxed) - before;
    println!("relocates while typing: {during}");
    assert_eq!(during, 0, "a settle relocated while the writer typed");
    handle.stop();
}
