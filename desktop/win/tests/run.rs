mod common;

use common::Fixture;
use nitpicky_win::field::Rect;
use nitpicky_win::run::{start, Config};
use nitpicky_win::session::{Status, Update};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

#[test]
fn checks_on_a_pause_and_applies_an_accepted_fix() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("run") else { return };
    let f = Fixture::start("rich", "");
    let (handle, updates) = start(Config { grammar, threads: 2, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec!["fixture.exe".into()] }).unwrap();
    f.type_text("She go to school every day."); // SendInput into the fixture, then idle
    let u = common::wait_for(&updates, Duration::from_secs(15), |u| !u.items.is_empty() && !u.items[0].rects.is_empty()).expect("an item");
    let item = u.items[0].clone();
    let before = f.text();
    handle.accept(item.id);
    let want = common::splice(&before, item.start, item.end, &item.replacement);
    common::wait_until(Duration::from_secs(5), || f.text() == want).expect("fix applied");
    let after = common::wait_for(&updates, Duration::from_secs(10), |u| u.status != Status::Checking).unwrap();
    assert!(!after.items.iter().any(|i| i.original == item.original && i.start == item.start));
    handle.stop();
}

#[test]
fn a_skipped_app_says_why() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("skip") else { return };
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec!["fixture.exe".into()], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    let _f = Fixture::start("rich", "She go home.");
    // The never list's skip, not the terminal's (excluded, and in front when start() runs).
    let never = |u: &Update| matches!(&u.status, Status::Skipped(m) if m.contains("fixture.exe") && m.contains("never-check list"));
    let u = common::wait_for(&updates, Duration::from_secs(5), never).expect("the never-list skip");
    assert!(u.items.is_empty());
    handle.stop();
}

#[test]
fn a_new_never_list_applies_to_the_field_in_front() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("never") else { return };
    let _f = Fixture::start("rich", "She go home.");
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    common::wait_for(&updates, Duration::from_secs(10), |u| u.field.is_some()).expect("the fixture watched");
    handle.set_never(vec!["Fixture.exe".into()]);
    let never = |u: &Update| u.field.is_none() && matches!(&u.status, Status::Skipped(m) if m.contains("never-check list"));
    common::wait_for(&updates, Duration::from_secs(5), never).expect("skipped once on the list");
    handle.set_never(vec![]);
    common::wait_for(&updates, Duration::from_secs(5), |u| u.field.is_some()).expect("watched again once off the list");
    handle.stop();
}

/// An unassigned key (0x97) into the fixture: input for the typing pause, nothing typed.
fn tap(f: &Fixture) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
    assert_eq!(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }, f.hwnd, "the fixture isn't in front: no keys");
    unsafe {
        keybd_event(0x97, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(0x97, 0, KEYEVENTF_KEYUP, 0);
    }
}

/// Outside PowerPoint a typing pause doesn't look for the focus again: a field whose read failed
/// stays skipped until the focus moves (no Focus/Skipped flicker, no failing read every pause).
#[test]
fn a_field_whose_read_failed_stays_skipped_until_the_focus_moves() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("stuck") else { return };
    let f = Fixture::start("rich", "She go home.");
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    common::wait_for(&updates, Duration::from_secs(10), |u| u.field.is_some() && matches!(u.status, Status::Done { .. })).expect("the fixture watched");
    f.send("hang 4000"); // under the 5 s after which Windows ghosts the window
    let hung = std::time::Instant::now();
    tap(&f);
    let skipped = |u: &Update| u.field.is_none() && matches!(u.status, Status::Skipped(_));
    common::wait_for(&updates, Duration::from_secs(10), skipped).expect("the failed read skipped");
    std::thread::sleep(Duration::from_millis(4500).saturating_sub(hung.elapsed()));
    // The fixture answers again; pauses alone must not bring the field back.
    for _ in 0..3 {
        tap(&f);
        std::thread::sleep(Duration::from_millis(800));
    }
    let back = common::wait_for(&updates, Duration::from_secs(1), |u| u.field.is_some());
    handle.stop();
    assert!(back.is_none(), "the field came back on a pause: {back:?}");
}

#[test]
fn dropping_the_handle_stops_every_thread() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("drop") else { return };
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    drop(handle);
    // The brain holds the only sender: the channel disconnects once it has ended.
    let ended = common::wait_until(Duration::from_secs(5), || matches!(updates.try_recv(), Err(TryRecvError::Disconnected)));
    assert!(ended.is_some(), "the threads are still running");
}

/// For the pill's placement: an update holds the field's visible lines (geometry only) and whether the writer is typing, and
/// `covers_control` finds the app's own buttons but not the field or empty space.
#[test]
fn updates_carry_the_lines_and_typing_and_covers_control_finds_a_button() {
    use nitpicky_win::field::Rect;
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("lines") else { return };
    let f = Fixture::start("rich", "First line.\r\nSecond line, longer than the first.\r\nThird.");
    f.send("button");
    let button = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowExW(Some(f.hwnd), None, windows::core::w!("Button"), None) }.expect("the fixture's button");
    let (b, control) = (common::window_rect(button), common::window_rect(f.control));
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    let u = common::wait_for(&updates, Duration::from_secs(10), |u| u.field.is_some() && !u.lines.is_empty()).expect("the field's lines");
    assert_eq!(u.lines.len(), 3, "{:?}", u.lines);
    assert!(u.lines.iter().all(|l| common::inside(&control, l)), "lines {:?} outside the field {control:?}", u.lines);
    assert!(u.lines[0].top < u.lines[1].top && u.lines[1].top < u.lines[2].top && u.lines[1].width > u.lines[0].width, "{:?}", u.lines);
    assert!(!u.typing);

    let spot = |left, top| Rect { left, top, width: 44, height: 28 };
    assert_eq!(handle.covers_control(b), Some(true), "the button {b:?}");
    assert_eq!(handle.covers_control(spot(b.left - 20, b.top)), Some(true), "half over the button");
    assert_eq!(handle.covers_control(spot(control.left + 300, control.top + 100)), Some(false), "the field itself");
    assert_eq!(handle.covers_control(spot(control.left + 10, b.top)), Some(false), "empty space beside the button");

    f.type_text(" More.");
    common::wait_for(&updates, Duration::from_secs(2), |u| u.typing).expect("typing");
    common::wait_for(&updates, Duration::from_secs(3), |u| !u.typing).expect("typing ends at the pause");
    handle.stop();
}

/// A window move: `relocate` meanwhile sees the words at the same place in the window (no update: the app follows the move
/// itself), and `window_moved` sends the field, its lines and the fixes where they are now, in the moved window's frame.
#[test]
fn relocate_follows_a_moved_window() {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("relocate") else { return };
    let f = Fixture::start("rich", "She go to school every day.");
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec!["fixture.exe".into()] }).unwrap();
    // An update's items always carry their rects: none without them while they are on screen.
    let u = common::wait_for(&updates, Duration::from_secs(15), |u| !u.items.is_empty()).expect("an item");
    let before = u.items[0].rects.clone();
    assert!(!before.is_empty(), "the item's update came without its rects");
    let (w, field) = (u.window.expect("the field's window"), u.field.unwrap().rect);
    assert_eq!(w.hwnd, f.hwnd.0 as isize);
    assert_eq!(w.rect, f.window_rect());
    unsafe { SetWindowPos(f.hwnd, None, w.rect.left + 40, w.rect.top + 30, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
    handle.relocate();
    assert!(updates.recv_timeout(Duration::from_millis(500)).is_err(), "a relocate's update for the same place in the window");
    handle.window_moved();
    let u = common::wait_for(&updates, Duration::from_secs(3), |u| u.window.is_some_and(|m| m.rect != w.rect)).expect("window_moved sent the new place");
    assert_eq!(u.window.unwrap().rect, f.window_rect());
    let near = |a: Rect, b: Rect| (b.left - a.left - 40).abs() <= 2 && (b.top - a.top - 30).abs() <= 2;
    let (a, b) = (before[0], u.items[0].rects[0]);
    assert!(near(a, b), "{a:?} -> {b:?}");
    let moved = u.field.unwrap().rect;
    assert!(near(field, moved), "the field {field:?} -> {moved:?}");
    // Nothing moved since: no update.
    handle.relocate();
    assert!(updates.recv_timeout(Duration::from_millis(500)).is_err(), "an update though nothing moved");
    handle.stop();
}

/// Outside `Config::underline_apps` (Outlook, Slack, Teams) nothing is located: no rects, and a relocate asks nothing.
#[test]
fn fixes_outside_the_underline_apps_are_never_located() {
    if !common::ui_tests_on() { return; }
    let Some(grammar) = common::grammar_folder("no-locate") else { return };
    let _f = Fixture::start("rich", "She go to school every day.");
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec!["notepad.exe".into()] }).unwrap();
    let u = common::wait_for(&updates, Duration::from_secs(15), |u| !u.items.is_empty()).expect("an item");
    assert!(u.items.iter().all(|i| i.rects.is_empty()), "{:?}", u.items);
    handle.relocate();
    assert!(updates.recv_timeout(Duration::from_millis(500)).is_err(), "a relocate's update in an app without underlines");
    handle.stop();
}

#[test]
fn a_missing_grammar_folder_fails_before_starting() {
    assert!(start(Config { grammar: "no/such/dir".into(), threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).is_err());
}

/// `Config::thorough`: the quick checker's, so the selection's check too. The large model's change inside quotes is offered; without
/// a large model the start fails before any thread.
#[test]
fn thorough_checks_with_the_large_model() {
    let Some(grammar) = common::grammar_folder("thorough") else { return };
    let config = |thorough| Config { grammar: grammar.clone(), threads: 2, thorough, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] };
    let err = start(config(true)).err().expect("thorough started without a large model");
    assert!(err.contains("large"), "{err}");
    let large = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/onnx/large-g22/model.int8-heads.onnx");
    if !large.exists() {
        println!("SKIPPED: no {}", large.display());
        return;
    }
    std::fs::create_dir_all(grammar.join("large")).unwrap();
    let to = grammar.join("large/model.int8-heads.onnx");
    std::fs::hard_link(&large, &to).or_else(|_| std::fs::copy(&large, &to).map(|_| ())).unwrap();
    for thorough in [true, false] {
        let (handle, _updates) = start(config(thorough)).unwrap();
        let found = handle.check_text("She said \"he go to school every day\" and left.").unwrap();
        assert_eq!(found.iter().any(|s| s.reason == nitpicky_engine::edits::HELD_REASON), thorough, "{found:?}");
        handle.stop();
    }
}

/// The selection shortcut's quick check: a text that isn't a field, answered on the brain thread, positions in that text.
#[test]
fn check_text_gives_the_quick_fixes_in_the_texts_own_positions() {
    let Some(grammar) = common::grammar_folder("check-text") else { return };
    let (handle, _updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    // (The int8 model leaves the shorter "She go home." alone.)
    let fixes = handle.check_text("She go home every day.").unwrap();
    assert_eq!(nitpicky_engine::edits::apply_suggestions("She go home every day.", &fixes), "She goes home every day.", "{fixes:?}");
    assert!(handle.check_text("She goes home every day.").unwrap().is_empty());
    handle.stop();
}

const TEXT: &str = "We tested the new engine on Monday and it worked well.";
const GOOD: &str = "On Monday we tried the new engine, and it worked well.";
/// GOOD with a grammar mistake the quick checker finds.
const MISTAKE: &str = "On Monday we tried the new engine, and it work well.";

/// A fake llama-server on a free port (never 8080): /models lists the rewriter; each /completion gets the next of `answers`,
/// `delay` after it came. Returns its URL and how many /completion requests it got.
fn fake_rewriter(answers: &[&str], delay: Duration) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut answers: Vec<String> = answers.iter().rev().map(|a| a.to_string()).collect();
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let mut status = "200 OK";
            let body = if first.starts_with("GET /models ") {
                serde_json::json!({"data": [{"id": "nitpicky-rewriter-1.7b.Q8_0.gguf"}]})
            } else if first.starts_with("POST /tokenize ") {
                status = "404 Not Found"; // an old gate: the rewriter decodes plainly
                serde_json::json!({})
            } else {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::sleep(delay);
                serde_json::json!({"content": answers.pop().expect("more requests than answers")})
            };
            let body = body.to_string();
            // The client may have given up meanwhile.
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        }
    });
    (url, asked)
}

/// The rewriter through the gate, its grammar check counting errors with the brain's quick checker: a rewrite that adds a
/// mistake is retried, and the retry kept.
#[test]
fn rewrite_asks_the_rewriter_and_counts_errors_with_the_quick_checker() {
    let Some(grammar) = common::grammar_folder("rewrite") else { return };
    let (url, _) = fake_rewriter(&[MISTAKE, GOOD], Duration::ZERO);
    let (handle, _updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: Some(url), never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    let got = handle.rewrite(TEXT).unwrap();
    assert_eq!((got.text.as_str(), got.tries), (GOOD, 2), "{:?}", got.problems);
    handle.stop();
}

#[test]
fn rewrite_without_a_rewriter_says_so() {
    let Some(grammar) = common::grammar_folder("no-rewriter") else { return };
    let (handle, _updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    assert!(handle.rewrite(TEXT).unwrap_err().contains("rewriter"));
    handle.stop();
}

/// A rewrite runs on its own thread: while one waits on a slow rewriter, the quick check and Pause are answered at once. A
/// cancel (the selection panel closing) stops it before its next request.
#[test]
fn a_slow_rewrite_blocks_nothing_and_a_cancel_stops_it() {
    use nitpicky_win::session::Status;
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::Instant;
    let Some(grammar) = common::grammar_folder("slow-rewrite") else { return };
    let (url, asked) = fake_rewriter(&[MISTAKE, GOOD], Duration::from_secs(2)); // MISTAKE would be retried
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: Some(url), never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    std::thread::scope(|s| {
        let rewrite = s.spawn(|| handle.rewrite(TEXT));
        common::wait_until(Duration::from_secs(10), || asked.load(SeqCst) == 1).expect("the first rewrite request");
        let t = Instant::now();
        assert!(!handle.check_text("She go home every day.").unwrap().is_empty());
        handle.pause(true);
        common::wait_for(&updates, Duration::from_secs(1), |u| u.status == Status::Paused).expect("Pause answered during the rewrite");
        assert!(t.elapsed() < Duration::from_secs(1), "the check and Pause took {:?} during a rewrite", t.elapsed());
        handle.cancel_rewrite();
        let err = rewrite.join().unwrap().unwrap_err();
        assert!(err.contains("stopped"), "{err}");
    });
    assert_eq!(asked.load(SeqCst), 1, "the retry went out after the cancel");
    handle.stop();
}
