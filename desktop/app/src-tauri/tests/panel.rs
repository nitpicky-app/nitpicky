//! Clicking the pill opens the panel; its Accept fixes the text with the writer's window kept in front, and the panel closes
//! once nothing is left (UI test: NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{wait_until, Fixture};
use std::time::{Duration, Instant};
use ui::{click, click_held, focused_control, front, screen_locked, window_of, App, TestSettings};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, IsWindowVisible, WindowFromPoint, GA_ROOT};

fn visible(w: HWND) -> bool {
    unsafe { IsWindowVisible(w).as_bool() }
}

/// The window's centre, after checking it is the window under that point.
fn centre_of(w: HWND) -> (i32, i32) {
    let r = common::window_rect(w);
    let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, w, "{:?} isn't the window under its own centre ({x}, {y}): {under:?} {:?}", common::title_of(w), common::title_of(under));
    (x, y)
}

#[test]
fn accept_in_the_panel_fixes_the_text_and_keeps_the_writer_in_front() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-panel") else { return };
    let settings = TestSettings::new("panel", &grammar);
    let f = Fixture::start("rich", "She go to school every day.");
    let app = App::start(&["--settings", settings.path(), "--test-report-layout"]);
    let pid = app.child.id();

    let mut pill = HWND::default();
    wait_until(Duration::from_secs(15), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| visible(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no nitpicky-pill window showed within 15 s");
    // A freshly shown window can drop a click for up to ~1 s.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    let (x, y) = centre_of(pill);
    click(x, y);

    let mut panel = HWND::default();
    wait_until(Duration::from_secs(5), || {
        panel = window_of(pid, w!("nitpicky-panel")).filter(|&w| visible(w)).unwrap_or_default();
        !panel.is_invalid()
    })
    .expect("clicking the pill didn't show nitpicky-panel within 5 s");
    let shown = Instant::now();
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "opening the panel took the foreground: {} is in front", front());

    // Each layout the page reports prints `layout`, then each button's centre (physical screen pixels) in list order as
    // `button <accept|dismiss> <id> <x> <y>`. The first item's Accept of the newest layout is the one to click (the panel
    // resizes as the check's items arrive).
    let mut accept: Option<(i32, i32)> = None;
    let mut newest = None;
    let deadline = Instant::now() + Duration::from_secs(15);
    while accept.is_none() || shown.elapsed() < Duration::from_secs(1) {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = app.lines.recv_timeout(left.min(Duration::from_millis(100))) else {
            assert!(Instant::now() < deadline, "the panel never reported an Accept button");
            continue;
        };
        match line.split(' ').collect::<Vec<_>>()[..] {
            ["layout"] => newest = None,
            ["button", "accept", _id, x, y] if newest.is_none() => {
                newest = Some((x.parse().unwrap(), y.parse().unwrap()));
                accept = newest;
            }
            _ => {}
        }
    }
    let (x, y) = accept.unwrap();
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, panel, "the panel isn't under its Accept button ({x}, {y}): {under:?} {:?}", common::title_of(under));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    click(x, y);

    wait_until(Duration::from_secs(5), || f.text() == "She goes to school every day.").unwrap_or_else(|| panic!("the text is {:?} 5 s after Accept", f.text()));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "Accept took the foreground: {} is in front", front());
    assert_eq!(focused_control(f.hwnd), f.control, "the fixture's control lost keyboard focus");
    // Nothing left to fix: the panel closes by itself.
    wait_until(Duration::from_secs(5), || !visible(panel)).expect("the panel stayed open with nothing left to fix");
    assert_eq!(f.text(), "She goes to school every day.");
}

/// What one `layout` report said: the Accept buttons' item ids, and the items shown dimmed (their words changed).
#[derive(Debug, Default, Clone)]
struct Layout {
    accepts: Vec<u64>,
    dimmed: Vec<u64>,
}

/// Reads the app's lines until a complete layout report satisfies `pred` (within `limit`).
fn layout_until(app: &App, limit: Duration, mut pred: impl FnMut(&Layout) -> bool) -> Option<Layout> {
    let deadline = Instant::now() + limit;
    let mut now: Option<Layout> = None;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let Ok(line) = app.lines.recv_timeout(left) else { continue };
        let words: Vec<&str> = line.split(' ').collect();
        match words[..] {
            ["layout"] => now = Some(Layout::default()),
            ["button", "accept", id, _, _] => now.get_or_insert_with(Layout::default).accepts.push(id.parse().unwrap()),
            // The report's last line.
            ["dimmed", ref ids @ ..] => {
                let mut l = now.take().unwrap_or_default();
                l.dimmed = ids.iter().filter(|i| !i.is_empty()).map(|i| i.parse().unwrap()).collect();
                if pred(&l) {
                    return Some(l);
                }
            }
            _ => {}
        }
    }
}

/// With the panel open, typing more, or selecting text and deleting it, didn't update the panel at once.
/// Typed text: the new fix shows within 1.5 s. Selected and deleted words with a fix: that item dims at once (the first
/// keystroke), and the list without it shows within 1.5 s.
#[test]
fn the_open_panel_follows_typing_and_a_deleted_fix() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-panel-edits") else { return };
    let settings = TestSettings::new("panel-edits", &grammar);
    let first = "She go to school every day.";
    let f = Fixture::start("rich", first);
    let app = App::start(&["--settings", settings.path(), "--test-report-layout", "--underline-apps", "fixture.exe"]);
    let pid = app.child.id();
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(15), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| visible(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no nitpicky-pill window showed within 15 s");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    let (x, y) = centre_of(pill);
    click(x, y);
    layout_until(&app, Duration::from_secs(10), |l| l.accepts.len() == 1).expect("the panel never showed the first fix");

    // Typed at the end: nothing shown is dimmed (its words are still there), and the new fix comes within 1.5 s.
    let second = " He go home.";
    f.type_text(second);
    let typed = Instant::now();
    let two = layout_until(&app, Duration::from_secs(5), |l| l.accepts.len() == 2).expect("the typed sentence's fix never showed");
    println!("typed: the new fix showed after {:?}", typed.elapsed());
    assert!(typed.elapsed() <= Duration::from_millis(1500), "the new fix took {:?}", typed.elapsed());
    assert!(two.dimmed.is_empty(), "{two:?}");

    // Selected and deleted: its fix dims at once, then goes.
    let start = first.chars().count();
    f.send(&format!("select {start} {}", start + second.chars().count()));
    std::thread::sleep(Duration::from_millis(300));
    f.press_delete();
    let deleted = Instant::now();
    assert_eq!(f.text(), first);
    let dim = layout_until(&app, Duration::from_secs(5), |l| !l.dimmed.is_empty()).expect("the deleted words' fix was never dimmed");
    println!("deleted: dimmed after {:?}: {dim:?}", deleted.elapsed());
    assert!(deleted.elapsed() <= Duration::from_millis(500), "dimming took {:?}", deleted.elapsed());
    assert_eq!(dim.dimmed, [two.accepts[1]], "only the deleted words' fix dims: {dim:?}");
    let one = layout_until(&app, Duration::from_secs(5), |l| l.accepts.len() == 1 && l.dimmed.is_empty()).expect("the deleted fix stayed in the list");
    println!("deleted: the list without it showed after {:?}", deleted.elapsed());
    assert!(deleted.elapsed() <= Duration::from_millis(1500), "the list took {:?}", deleted.elapsed());
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture left the front: {}", front());

    // Typing resumes after the pause's list: 150 ms after it (about 750 ms after the last key, inside the 900 ms the pill stays
    // faded: `typing` never went off) and 600 ms after it (it did). Either way the words typed over dim at once.
    let mut shown = one.accepts[0];
    for after in [150, 600] {
        std::thread::sleep(Duration::from_millis(1500)); // the burst before is over
        let end = f.text().len();
        f.send(&format!("caret {end}"));
        f.type_text(" So");
        let fresh = |l: &Layout| !l.accepts.is_empty() && l.dimmed.is_empty() && l.accepts[0] != shown; // each recheck gives new ids
        layout_until(&app, Duration::from_secs(5), fresh).expect("the pause's list never came");
        std::thread::sleep(Duration::from_millis(after));
        f.send("caret 6");
        while app.lines.try_recv().is_ok() {} // only layouts from here on
        f.type_text("x"); // "She gox to school ..."
        let resumed = Instant::now();
        let dim = layout_until(&app, Duration::from_millis(400), |l| !l.dimmed.is_empty());
        println!("resumed {after} ms after the list: dimmed after {:?}: {dim:?}", resumed.elapsed());
        assert!(dim.is_some() && resumed.elapsed() <= Duration::from_millis(300), "typing resumed {after} ms after the list: no dim within 300 ms");
        f.press(windows::Win32::UI::Input::KeyboardAndMouse::VK_BACK);
        std::thread::sleep(Duration::from_millis(1500)); // the pause after it
        let mut last = None;
        while layout_until(&app, Duration::from_millis(100), |l| { last = Some(l.clone()); false }).is_some() {}
        let last: Layout = last.expect("no list after the undo");
        assert!(last.dimmed.is_empty(), "still dimmed after the undo: {last:?}");
        shown = last.accepts[0];
    }

    // The writer's window moves: the open panel goes with it at once (follow.rs), as the pill does.
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    let panel = window_of(pid, w!("nitpicky-panel")).filter(|&w| visible(w)).expect("the panel isn't up");
    let (p, w) = (common::window_rect(panel), f.window_rect());
    unsafe { SetWindowPos(f.hwnd, None, w.left - 40, w.top + 30, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    let moved = Instant::now();
    let followed = wait_until(Duration::from_millis(1000), || {
        let n = common::window_rect(panel);
        (n.left, n.top) == (p.left - 40, p.top + 30)
    });
    assert!(followed.is_some(), "the panel {:?} didn't follow the window's move from {p:?}", common::window_rect(panel));
    println!("moved: the panel followed after {:?}", moved.elapsed());
    assert!(moved.elapsed() <= Duration::from_millis(150), "following took {:?}", moved.elapsed());
}

/// An open panel closes like any popup, on a press outside it or Escape; the press reaches the app under it.
#[test]
fn a_click_outside_or_escape_closes_the_panel() {
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    const PRESS: Duration = Duration::from_millis(60); // as by hand
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-panel-dismiss") else { return };
    let settings = TestSettings::new("panel-dismiss", &grammar);
    let text = "She go to school every day.";
    let f = Fixture::start("rich", text);
    let app = App::start(&["--settings", settings.path()]);
    let pid = app.child.id();
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(15), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| visible(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no nitpicky-pill window showed within 15 s");
    std::thread::sleep(Duration::from_secs(1));
    // Where the pill is, once it is the window there (the covers check makes it see-through for a moment).
    let on_pill = || {
        let there = || {
            let r = common::window_rect(pill);
            let (x, y) = (r.left + r.width / 2, r.top + r.height / 2);
            (unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) } == pill).then_some((x, y))
        };
        wait_until(Duration::from_secs(2), || there().is_some());
        centre_of(pill)
    };
    let open = || {
        assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
        let (x, y) = on_pill();
        click_held(x, y, PRESS);
        let mut panel = HWND::default();
        wait_until(Duration::from_secs(5), || {
            panel = window_of(pid, w!("nitpicky-panel")).filter(|&w| visible(w)).unwrap_or_default();
            !panel.is_invalid()
        })
        .expect("clicking the pill didn't show the panel");
        std::thread::sleep(Duration::from_secs(1)); // grown, and the pill's own click long over
        assert!(visible(panel), "the click that opened the panel closed it");
        panel
    };
    // Hidden once the shrink (150 ms) is over.
    let closes = |panel: HWND, what: &str, limit: u64, press: &dyn Fn()| {
        let t = Instant::now();
        let watch = {
            let panel = panel.0 as isize;
            std::thread::spawn(move || {
                let hidden = || !visible(HWND(panel as *mut _));
                while !hidden() && t.elapsed() < Duration::from_secs(2) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                (hidden(), t.elapsed())
            })
        };
        press();
        let (hidden, took) = watch.join().unwrap();
        println!("{what}: hidden {took:?} after the press");
        assert!(hidden && took <= Duration::from_millis(limit), "{what} didn't close the panel in time ({took:?})");
    };

    // A click in the panel keeps it; one at the start of the fixture's text (checked to be the fixture) closes it and moves
    // the caret.
    let panel = open();
    let p = common::window_rect(panel);
    let (x, y) = (p.left + p.width / 2, p.top + 14);
    assert_eq!(unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }, panel);
    click_held(x, y, PRESS);
    std::thread::sleep(Duration::from_millis(400));
    assert!(visible(panel), "a click in the panel closed it");
    assert_eq!(f.selection(), (text.len(), text.len()));
    let c = common::window_rect(f.control);
    let (x, y) = (c.left + 6, c.top + 14);
    let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    assert_eq!(under, f.hwnd, "the fixture isn't under ({x}, {y}): no click ({:?})", common::title_of(under));
    closes(panel, "a click outside", 200, &|| click_held(x, y, PRESS));
    assert_eq!(f.selection(), (0, 0), "the click didn't reach the fixture");

    // Escape.
    let panel = open();
    closes(panel, "Escape", 200, &|| f.press_held(VK_ESCAPE, PRESS));

    // The pill's own click still toggles: closed once, not closed and opened again.
    let panel = open();
    let (x, y) = on_pill();
    closes(panel, "the pill", 400, &|| click_held(x, y, PRESS));
    std::thread::sleep(Duration::from_millis(500));
    assert!(!visible(panel), "the pill's click opened the panel again");
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture left the front: {}", front());
    assert_eq!(f.text(), text);
}
