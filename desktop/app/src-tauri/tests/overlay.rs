//! The underline overlay: lines under the fixes in the apps it is on for (here the fixture, through --underline-apps), and
//! click-through: a click on a line reaches the writer's text and the writer's window stays in front; the covers check still
//! sees the app's controls under it (UI test: NITPICKY_TEST_UI=1).

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{wait_until, Fixture};
use nitpicky_win::field::Rect;
use nitpicky_win::run::{start, Config};
use std::time::{Duration, Instant};
use ui::{click, front, screen_locked, window_of, App, TestSettings};
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetAncestor, GetForegroundWindow, GetWindow, GetWindowLongW, IsWindowVisible, WindowFromPoint, GA_ROOT, GWL_EXSTYLE, GW_HWNDNEXT, WS_EX_NOACTIVATE,
    WS_EX_TRANSPARENT,
};

fn root_at(x: i32, y: i32) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }
}

/// `lower` comes after `upper` in the z-order (top to bottom).
fn below(lower: HWND, upper: HWND) -> bool {
    let mut w = upper;
    while let Ok(next) = unsafe { GetWindow(w, GW_HWNDNEXT) } {
        if next == lower {
            return true;
        }
        w = next;
    }
    false
}

/// `underline <x> <y> <width>` (physical screen pixels: the line's left end, under the word).
fn underline(line: &str) -> Option<(i32, i32, i32)> {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["underline", x, y, w] => Some((x.parse().ok()?, y.parse().ok()?, w.parse().ok()?)),
        _ => None,
    }
}

fn shown(w: HWND) -> bool {
    unsafe { IsWindowVisible(w).as_bool() }
}

/// The pill and the lines follow a moved window within 100 ms (the WinEvent hook), and are placed exactly again once it stops
/// (150 ms later: `settled`); while the window is minimized both hide, and they come back when it is restored.
#[test]
fn the_pill_and_the_lines_follow_a_moved_window_at_once() {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE};
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-follow") else { return };
    let settings = TestSettings::new("follow", &grammar);
    // Ours, behind the fixture: what comes to the front while the fixture is minimized (a password box: no pill).
    let behind = Fixture::start("password", "secret");
    let f = Fixture::start_another("rich", "She go to school every day.");
    let app = App::start(&["--settings", settings.path(), "--underline-apps", "fixture.exe"]);
    let pid = app.child.id();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut line = loop {
        let left = deadline.checked_duration_since(Instant::now()).expect("no underline within 20 s");
        if let Some(u) = app.lines.recv_timeout(left).ok().as_deref().and_then(underline) {
            break u;
        }
    };
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(5), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| shown(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no pill showed");
    let overlay = window_of(pid, w!("nitpicky-overlay")).expect("the overlay window");
    // Still: the pill's glide done, the check's lines in.
    std::thread::sleep(Duration::from_millis(1500));
    while let Ok(l) = app.lines.try_recv() {
        line = underline(&l).unwrap_or(line);
    }
    let p = common::window_rect(pill);

    // Moved as a drag's step would move it.
    let (dx, dy) = (60, 40);
    let w = f.window_rect();
    let start = Instant::now();
    unsafe { SetWindowPos(f.hwnd, None, w.left + dx, w.top + dy, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    let moved = |l: (i32, i32, i32)| (l.0 - line.0 - dx).abs() <= 2 && (l.1 - line.1 - dy).abs() <= 2;
    let (mut pill_at, mut line_at, mut settled_at) = (None, None, None);
    let mut last = line;
    while start.elapsed() < Duration::from_millis(400) {
        let r = common::window_rect(pill);
        if pill_at.is_none() && (r.left, r.top) == (p.left + dx, p.top + dy) {
            pill_at = Some(start.elapsed());
        }
        while let Ok(l) = app.lines.try_recv() {
            if l == "settled" {
                settled_at = settled_at.or(Some(start.elapsed()));
            } else if let Some(u) = underline(&l) {
                last = u;
                if line_at.is_none() && moved(u) {
                    line_at = Some(start.elapsed());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("follow: pill {pill_at:?}, line {line_at:?}, exact place asked {settled_at:?}");
    let pill_at = pill_at.unwrap_or_else(|| panic!("the pill {:?} didn't follow the window from {p:?}", common::window_rect(pill)));
    let line_at = line_at.unwrap_or_else(|| panic!("the line {last:?} didn't follow the window from {line:?}"));
    assert!(pill_at <= Duration::from_millis(100) && line_at <= Duration::from_millis(100), "too slow: pill {pill_at:?}, line {line_at:?}");
    // The exact place within 400 ms: asked once the window was still for 150 ms, and the pill and the line are where the
    // usual placement puts them for the moved field.
    let settled_at = settled_at.expect("no exact place within 400 ms");
    assert!(settled_at >= Duration::from_millis(150), "the exact place came before the window was still: {settled_at:?}");
    let control = common::window_rect(f.control);
    let r = common::window_rect(pill);
    assert!(common::inside(&control, &r) && (r.left, r.top) == (p.left + dx, p.top + dy), "the pill {r:?} isn't at its spot in the moved field {control:?}");
    assert!(moved(last), "the line {last:?} isn't under the moved word (was {line:?})");
    assert!(common::inside(&control, &Rect { left: last.0, top: last.1 - 2, width: last.2, height: 2 }));

    // Minimized: both hide at once; restored and in front again: both come back.
    let t = Instant::now();
    unsafe {
        let _ = ShowWindow(f.hwnd, SW_MINIMIZE);
    }
    while shown(pill) || shown(overlay) {
        assert!(t.elapsed() < Duration::from_secs(1), "the pill or the lines stayed up over a minimized window");
        std::thread::sleep(Duration::from_millis(2));
    }
    println!("hidden after {:?}", t.elapsed());
    // And they stay hidden past the exact place's 150 ms (nothing is placed on a minimized window).
    while t.elapsed() < Duration::from_millis(500) {
        assert!(!shown(pill) && !shown(overlay), "the pill or the lines came back over a minimized window after {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    // The fixture brings itself back with an Alt press: only while one of ours is in front.
    // (A minimized window can stay the active one.)
    let ours = [behind.hwnd, f.hwnd];
    assert!(ours.contains(&unsafe { GetForegroundWindow() }), "not ours in front: {}", front());
    f.send("front");
    wait_until(Duration::from_secs(5), || unsafe { GetForegroundWindow() } == f.hwnd).unwrap_or_else(|| panic!("the fixture didn't come back: {}", front()));
    wait_until(Duration::from_secs(15), || shown(pill) && shown(overlay)).expect("the pill or the lines didn't come back after the restore");
    // Still followed after the restore: another move, followed within 100 ms.
    std::thread::sleep(Duration::from_millis(1500));
    let (p, w) = (common::window_rect(pill), f.window_rect());
    let start = Instant::now();
    unsafe { SetWindowPos(f.hwnd, None, w.left - 30, w.top - 20, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    let followed = loop {
        let r = common::window_rect(pill);
        if (r.left, r.top) == (p.left - 30, p.top - 20) {
            break start.elapsed();
        }
        assert!(start.elapsed() < Duration::from_millis(400), "the pill {r:?} didn't follow the restored window from {p:?}");
        std::thread::sleep(Duration::from_millis(2));
    };
    println!("after the restore: pill followed in {followed:?}");
    assert!(followed <= Duration::from_millis(100), "too slow after the restore: {followed:?}");
}

/// How long ago the window left the place where something at `abs` (its offset `rel` from the window) belongs: zero while the
/// window is still there, None when it belongs to no place the window has been (`steps`: the window's places, oldest first,
/// with when it got there).
/// `keep` is where the thing really goes for a place of the window (the pill is kept inside the screen's work area, whatever the window does).
fn lag(steps: &[(Instant, Rect)], now: Instant, abs: (i32, i32), rel: (i32, i32), keep: &dyn Fn((i32, i32)) -> (i32, i32)) -> Option<Duration> {
    let k = steps.iter().rposition(|(_, w)| keep((w.left + rel.0, w.top + rel.1)) == abs)?;
    Some(steps.get(k + 1).map_or(Duration::ZERO, |(t, _)| now.saturating_duration_since(*t)))
}

/// A 2 s drag to the right (a step every 16 ms) with updates coming in from typing in the middle of it: the pill and the lines never lag
/// the window by more than a frame or two (32 ms), the updates' placements included.
#[test]
fn the_pill_and_the_lines_stay_with_a_dragged_window_through_updates() {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-drag") else { return };
    let settings = TestSettings::new("drag", &grammar);
    let f = Fixture::start("rich", "She go to school every day.");
    let app = App::start(&["--settings", settings.path(), "--underline-apps", "fixture.exe"]);
    let pid = app.child.id();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut line = loop {
        let left = deadline.checked_duration_since(Instant::now()).expect("no underline within 20 s");
        if let Some(u) = app.lines.recv_timeout(left).ok().as_deref().and_then(underline) {
            break u;
        }
    };
    let mut pill = HWND::default();
    wait_until(Duration::from_secs(5), || {
        pill = window_of(pid, w!("nitpicky-pill")).filter(|&w| shown(w)).unwrap_or_default();
        !pill.is_invalid()
    })
    .expect("no pill showed");
    std::thread::sleep(Duration::from_millis(1500));
    while let Ok(l) = app.lines.try_recv() {
        line = underline(&l).unwrap_or(line);
    }
    let (w0, p0) = (f.window_rect(), common::window_rect(pill));
    // The pill stays inside the work area of its monitor even when the dragged window goes past its edge.
    let work = {
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        unsafe { assert!(GetMonitorInfoW(MonitorFromWindow(pill, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()) };
        info.rcWork
    };
    let keep_pill = |(x, y): (i32, i32)| (x.min(work.right - p0.width).max(work.left), y.min(work.bottom - p0.height).max(work.top));
    let (pill_rel, line_rel) = ((p0.left - w0.left, p0.top - w0.top), (line.0 - w0.left, line.1 - w0.top));

    let mut steps = vec![(Instant::now(), w0)];
    let start = Instant::now();
    let (mut i, mut next) = (0, start);
    let (mut updates, mut lines_seen, mut worst_pill, mut worst_line) = (0, 0, Duration::ZERO, Duration::ZERO);
    while start.elapsed() < Duration::from_secs(2) {
        if Instant::now() >= next {
            i += 1;
            // One way, 2 px a step: every place of the window is a different one, so a lag can't match an older place.
            let x = w0.left + 2 * i;
            unsafe { SetWindowPos(f.hwnd, None, x, w0.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
            steps.push((Instant::now(), f.window_rect()));
            next += Duration::from_millis(16);
            // A key mid-drag: the typing update, then the read, the check and its rects (the text gains a space: the same fix).
            if i == 10 {
                f.type_text(" ");
            }
        }
        let now = Instant::now();
        let r = common::window_rect(pill);
        let late = lag(&steps, now, (r.left, r.top), pill_rel, &keep_pill).unwrap_or_else(|| panic!("the pill {r:?} is at no place of the window's (offset {pill_rel:?})"));
        worst_pill = worst_pill.max(late);
        while let Ok(l) = app.lines.try_recv() {
            if l == "update" {
                updates += 1;
            } else if let Some(u) = underline(&l) {
                lines_seen += 1;
                let late = lag(&steps, now, (u.0, u.1), line_rel, &|p| p).unwrap_or_else(|| panic!("the line {u:?} is at no place of the window's (offset {line_rel:?})"));
                worst_line = worst_line.max(late);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("drag: {} steps, {updates} updates, {lines_seen} lines drawn; worst lag: pill {worst_pill:?}, line {worst_line:?}", steps.len() - 1);
    assert!(updates >= 2, "no updates came during the drag");
    assert!(lines_seen >= 20, "the lines weren't drawn along the drag");
    assert!(worst_pill <= Duration::from_millis(32) && worst_line <= Duration::from_millis(32), "the pill ({worst_pill:?}) or a line ({worst_line:?}) lagged");
}

#[test]
fn a_click_on_an_underline_reaches_the_writers_text() {
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-overlay") else { return };
    let settings = TestSettings::new("overlay", &grammar);
    let f = Fixture::start("rich", "She go to school every day.");
    f.send("button");
    let button = unsafe { FindWindowExW(Some(f.hwnd), None, w!("Button"), None) }.expect("the fixture's button");
    let app = App::start(&["--settings", settings.path(), "--underline-apps", "fixture.exe"]);
    let pid = app.child.id();

    // Under --underline-apps the app prints each line it draws: `underline <x> <y> <width>`, physical screen pixels.
    let deadline = Instant::now() + Duration::from_secs(20);
    let (x, y, width) = loop {
        let left = deadline.checked_duration_since(Instant::now()).expect("no underline within 20 s");
        let Ok(line) = app.lines.recv_timeout(left) else { continue };
        if let ["underline", x, y, w] = line.split(' ').collect::<Vec<_>>()[..] {
            break (x.parse::<i32>().unwrap(), y.parse::<i32>().unwrap(), w.parse::<i32>().unwrap());
        }
    };
    let mut overlay = HWND::default();
    wait_until(Duration::from_secs(5), || {
        overlay = window_of(pid, w!("nitpicky-overlay")).filter(|&w| unsafe { IsWindowVisible(w).as_bool() }).unwrap_or_default();
        !overlay.is_invalid()
    })
    .expect("no nitpicky-overlay window showed");
    let ex = unsafe { GetWindowLongW(overlay, GWL_EXSTYLE) } as u32;
    assert!(ex & WS_EX_TRANSPARENT.0 != 0 && ex & WS_EX_NOACTIVATE.0 != 0, "the overlay isn't click-through and not focusable: {ex:#x}");
    let control = common::window_rect(f.control);
    assert!(common::inside(&control, &Rect { left: x, top: y - 2, width, height: 2 }), "the line {x} {y} {width} isn't on the field {control:?}");
    if let Some(pill) = window_of(pid, w!("nitpicky-pill")).filter(|&w| unsafe { IsWindowVisible(w).as_bool() }) {
        assert!(below(overlay, pill), "the overlay is above the pill");
    }

    // The writer's window is what's under the line and under the button, for clicks and for the covers check alike.
    let (cx, cy) = (x + width / 2, y);
    assert_eq!(root_at(cx, cy), f.hwnd, "under the line: {:?}", common::title_of(root_at(cx, cy)));
    let b = common::window_rect(button);
    assert_eq!(root_at(b.left + b.width / 2, b.top + b.height / 2), f.hwnd);
    let (handle, updates) = start(Config { grammar: grammar.clone(), threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    common::wait_for(&updates, Duration::from_secs(10), |u| u.field.is_some()).expect("the test's watcher on the fixture");
    assert_eq!(handle.covers_control(b), Some(true), "the covers check didn't find the button {b:?} under the overlay");
    assert_eq!(handle.covers_control(Rect { left: control.left + 300, top: control.top + 100, width: 44, height: 28 }), Some(false), "the field itself");
    handle.stop();

    // A click on the line's word (1 px above the line: the bottom row of its text) moves the caret there.
    let before = f.selection();
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no click ({})", front());
    click(cx, cy - 1);
    wait_until(Duration::from_secs(2), || f.selection() != before).unwrap_or_else(|| panic!("the click didn't reach the fixture: caret still at {before:?}"));
    assert_eq!(unsafe { GetForegroundWindow() }, f.hwnd, "the click took the foreground: {} is in front", front());
    assert!(unsafe { IsWindowVisible(overlay).as_bool() });
}

/// One draw's lines (`underline` prints up to a `drawn`), with when its `drawn` came, from `since`.
struct Draw {
    at: Duration,
    lines: Vec<(i32, i32, i32)>,
}

/// Every draw printed within `limit` from `since`.
fn draws(app: &App, since: Instant, limit: Duration) -> Vec<Draw> {
    let (mut out, mut lines) = (vec![], vec![]);
    while since.elapsed() < limit {
        let Ok(l) = app.lines.recv_timeout(Duration::from_millis(2)) else { continue };
        if l == "drawn" {
            out.push(Draw { at: since.elapsed(), lines: std::mem::take(&mut lines) });
        } else if let Some(u) = underline(&l) {
            lines.push(u);
        }
    }
    out
}

/// Where the line under `rects` (a word's, physical pixels) goes: its left end, its bottom, its width.
fn line_of(rects: &[Rect]) -> Option<(i32, i32, i32)> {
    rects.first().map(|r| (r.left, r.top + r.height, r.width))
}

fn near(a: (i32, i32, i32), b: (i32, i32, i32)) -> bool {
    (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2 && (a.2 - b.2).abs() <= 2
}

/// The text scrolls inside the field (Windows 11 Notepad's own control, scrolled by EM_LINESCROLL as a wheel or a scrollbar
/// would, with a key press for the input a wheel turn is to GetLastInputInfo): the lines move with it within 100 ms; a fix
/// scrolled in gets its line once the scroll settles (exact within 400 ms); a fix scrolled out has no line anywhere.
#[test]
fn the_lines_move_with_the_text_while_it_scrolls() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
    if !common::ui_tests_on() || screen_locked() {
        return;
    }
    let Some(grammar) = common::grammar_folder("app-scroll") else { return };
    let settings = TestSettings::new("scroll", &grammar);
    let filler = |n: usize| (0..n).map(|k| format!("Line {k} is here.")).collect::<Vec<_>>();
    let f = Fixture::start("notepad", &filler(200).join("\r\n"));
    // How many lines the field shows (V): the text is 3V lines, the view at its end (the caret's there).
    let (_ui, field, _) = common::focused_read(&f);
    let v = field.lines().len();
    assert!(v >= 12, "the field shows only {v} lines");
    println!("the field shows {v} lines");
    let n = 3 * v;
    // A in the middle of the view; B a quarter view above it (off screen: no line until it comes in).
    let (a, b) = (n - v / 2, n - v - v / 4);
    let mut text = filler(n);
    text[a] = "She go to school every day.".into();
    text[b] = "He go to work every day.".into();
    let text = text.join("\r\n");
    f.set_text(&text);
    f.send(&format!("caret {}", text.chars().count()));
    // The provider's text (RichEdit ends paragraphs with \r), and where each "go" is in it.
    let truth = || {
        let (_ui, field, read) = common::focused_read(&f);
        let at = |needle: &str| {
            let i = read.text.find(needle).expect("the sentence");
            let s = read.text[..i].chars().count() + needle.find("go").unwrap();
            line_of(&field.rects(&read, s, s + 2))
        };
        (at("She go to school"), at("He go to work"))
    };
    let app = App::start(&["--settings", settings.path(), "--underline-apps", "fixture.exe"]);
    let (a0, b0) = truth();
    let a0 = a0.expect("A on screen");
    assert_eq!(b0, None, "B starts off screen");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("no line under A {a0:?} within 30 s"));
        if app.lines.recv_timeout(left).ok().as_deref().and_then(underline).is_some_and(|u| near(u, a0)) {
            break;
        }
    }
    // Still: the check's lines in.
    std::thread::sleep(Duration::from_millis(1500));
    while app.lines.try_recv().is_ok() {}
    let control = common::window_rect(f.control);
    let scroll = |lines: i32| {
        // The input a wheel turn is (GetLastInputInfo), on a key nothing uses; then the scroll itself.
        f.press(VIRTUAL_KEY(0x97));
        unsafe { SendMessageW(f.control, 0x00B6, Some(WPARAM(0)), Some(LPARAM(lines as isize))) }; // EM_LINESCROLL
        Instant::now()
    };

    // Up a third of the view: A moves down with the text, B comes in.
    let t = scroll(-(v as i32 / 3));
    let seen = draws(&app, t, Duration::from_millis(400));
    let (a1, b1) = truth();
    let (a1, b1) = (a1.expect("A still on screen"), b1.expect("B scrolled in"));
    assert!(a1.1 > a0.1, "the text didn't scroll: A {a0:?} -> {a1:?}");
    let first = seen.iter().find(|d| d.lines.iter().any(|&l| near(l, a1)));
    println!("scroll 1: A {a0:?} -> {a1:?}, B {b1:?}; draws {:?}", seen.iter().map(|d| (d.at, d.lines.clone())).collect::<Vec<_>>());
    let first = first.unwrap_or_else(|| panic!("A's line never moved to {a1:?} within 400 ms"));
    assert!(first.at <= Duration::from_millis(100), "A's line moved only after {:?}", first.at);
    let last = seen.last().unwrap();
    assert!(last.lines.iter().any(|&l| near(l, b1)) && last.lines.len() == 2, "not exact within 400 ms: {:?} (A {a1:?}, B {b1:?})", last.lines);

    // Up another third: A goes out at the bottom (no line anywhere), B moves down with the text.
    let t = scroll(-(v as i32 / 3));
    let seen = draws(&app, t, Duration::from_millis(400));
    let (a2, b2) = truth();
    let b2 = b2.expect("B still on screen");
    assert_eq!(a2, None, "A should be off screen now");
    println!("scroll 2: B {b1:?} -> {b2:?}; draws {:?}", seen.iter().map(|d| (d.at, d.lines.clone())).collect::<Vec<_>>());
    let first = seen.iter().find(|d| d.lines.iter().any(|&l| near(l, b2))).unwrap_or_else(|| panic!("B's line never moved to {b2:?} within 400 ms"));
    assert!(first.at <= Duration::from_millis(100), "B's line moved only after {:?}", first.at);
    for d in &seen {
        for l in &d.lines {
            assert!(common::inside(&control, &Rect { left: l.0, top: l.1 - 2, width: l.2, height: 2 }), "a line {l:?} outside the field {control:?} at {:?}", d.at);
        }
    }
    let last = seen.last().unwrap();
    assert!(last.lines.len() == 1 && near(last.lines[0], b2), "not exact within 400 ms: {:?} (B {b2:?})", last.lines);
}
