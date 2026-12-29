//! Word's document scrolling: the underline moves with the text at once and is exact once the scroll settles (UI test:
//! NITPICKY_TEST_UI=1 and NITPICKY_TEST_OFFICE=1). Never while the user's Word is running: it starts its own Word with one new
//! blank document, closes it without saving and quits (killing only its own process if Word won't go) when no other document
//! is open.

#[path = "../../../win/tests/common/mod.rs"]
mod common;

mod ui;

use common::{bring_to_front, no_policy, obj, office_on, pids, wait_or_kill};
use nitpicky_win::com::{self, Arg, Object, Value};
use nitpicky_win::field::{focused, Focus, Rect, Ui};
use std::time::{Duration, Instant};
use ui::{screen_locked, App, TestSettings};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const WORD: &str = "winword.exe";

/// Our Word and its document; dropping it closes the document unsaved and quits Word unless another document is open.
struct Word {
    app: Object,
    doc: Option<Object>,
    pids: Vec<u32>,
    hwnd: HWND,
}

impl Drop for Word {
    fn drop(&mut self) {
        if let Some(doc) = self.doc.take() {
            let _ = doc.put("Saved", Arg::Bool(true));
            let _ = doc.call("Close", &[Arg::I32(0)]);
        }
        match self.app.get("Documents", &[]).and_then(Value::obj).and_then(|d| d.get("Count", &[])) {
            Ok(Value::I32(0)) => {
                let _ = self.app.call("Quit", &[Arg::I32(0)]);
                wait_or_kill(WORD, &self.pids);
            }
            n => println!("another document is open in Word (Documents.Count: {n:?}): leaving Word running"),
        }
    }
}

/// `underline <x> <y> <width>`.
fn underline(line: &str) -> Option<(i32, i32, i32)> {
    match line.split(' ').collect::<Vec<_>>()[..] {
        ["underline", x, y, w] => Some((x.parse().ok()?, y.parse().ok()?, w.parse().ok()?)),
        _ => None,
    }
}

fn near(a: (i32, i32, i32), b: (i32, i32, i32)) -> bool {
    (a.0 - b.0).abs() <= 2 && (a.1 - b.1).abs() <= 2 && (a.2 - b.2).abs() <= 2
}

#[test]
fn the_line_moves_with_a_word_document_as_it_scrolls() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
    if !common::ui_tests_on() || !office_on() || screen_locked() {
        return;
    }
    if !pids(WORD).is_empty() {
        println!("SKIPPED: close Word first");
        return;
    }
    let Some(grammar) = common::grammar_folder("app-word-scroll") else { return };
    let settings = TestSettings::new("word-scroll", &grammar);
    let _screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    // Physical pixels, as the app's.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let app = com::create("Word.Application").unwrap();
    let mut word = Word { app, doc: None, pids: pids(WORD), hwnd: HWND::default() };
    assert!(!word.pids.is_empty(), "no winword.exe after creating Word.Application");
    word.app.put("Visible", Arg::Bool(true)).unwrap();
    let doc = obj(obj(word.app.get("Documents", &[])).call("Add", &[]));
    word.doc = Some(doc.clone());
    let mut text: Vec<String> = (0..120).map(|k| format!("Line {k} is here.")).collect();
    text[112] = "She go to school every day.".into();
    obj(doc.get("Content", &[])).put("Text", Arg::Str(text.join("\r"))).unwrap();
    obj(word.app.get("Selection", &[])).call("EndKey", &[Arg::I32(6)]).unwrap(); // wdStory
    let window = obj(word.app.get("ActiveWindow", &[]));
    let Value::I32(h) = window.get("Hwnd", &[]).unwrap() else { panic!("no Hwnd") };
    word.hwnd = HWND(h as isize as *mut _);
    let t = Instant::now();
    while unsafe { GetForegroundWindow() } != word.hwnd {
        assert!(t.elapsed() < Duration::from_secs(30), "our Word never came to the front: {}", common::title_of(unsafe { GetForegroundWindow() }));
        bring_to_front(word.hwnd);
        std::thread::sleep(Duration::from_millis(200));
    }
    // Where "go" is on screen now, by our own UI Automation read.
    let truth = || {
        assert_eq!(unsafe { GetForegroundWindow() }, word.hwnd, "our Word isn't in front");
        let ui = Ui::new().unwrap();
        let Focus::Field(f) = focused(&ui, &no_policy()) else { panic!("no field") };
        let read = f.read(&ui).unwrap();
        let i = read.text.find("She go to").expect("the sentence");
        let s = read.text[..i].chars().count() + 4;
        f.rects(&read, s, s + 2).first().map(|r: &Rect| (r.left, r.top + r.height, r.width))
    };
    let a0 = truth().expect("the fix on screen");
    let app = App::start(&["--settings", settings.path(), "--underline-apps", WORD]);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let left = deadline.checked_duration_since(Instant::now()).unwrap_or_else(|| panic!("no line under {a0:?} within 30 s"));
        if app.lines.recv_timeout(left).ok().as_deref().and_then(underline).is_some_and(|u| near(u, a0)) {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(1500));
    while app.lines.try_recv().is_ok() {}

    // Up 3 lines, with the input a wheel turn is (a key nothing uses, to our Word in front).
    assert_eq!(unsafe { GetForegroundWindow() }, word.hwnd, "our Word isn't in front: pressing nothing");
    unsafe {
        keybd_event(0x97, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(0x97, 0, KEYEVENTF_KEYUP, 0);
    }
    window.call("SmallScroll", &[Arg::I32(0), Arg::I32(3)]).unwrap();
    let start = Instant::now();
    let mut draws = vec![];
    let mut lines = vec![];
    while start.elapsed() < Duration::from_millis(400) {
        let Ok(l) = app.lines.recv_timeout(Duration::from_millis(2)) else { continue };
        if l == "drawn" {
            draws.push((start.elapsed(), std::mem::take(&mut lines)));
        } else if let Some(u) = underline(&l) {
            lines.push(u);
        }
    }
    let a1 = truth().expect("the fix still on screen");
    println!("scroll: {a0:?} -> {a1:?}; draws {draws:?}");
    assert!(a1.1 > a0.1, "the document didn't scroll");
    let first = draws.iter().find(|(_, l)| l.iter().any(|&u| near(u, a1))).unwrap_or_else(|| panic!("the line never moved to {a1:?} within 400 ms"));
    assert!(first.0 <= Duration::from_millis(100), "the line moved only after {:?}", first.0);
    let last = &draws.last().unwrap().1;
    assert!(last.len() == 1 && near(last[0], a1), "not exact within 400 ms: {last:?} ({a1:?})");
}
