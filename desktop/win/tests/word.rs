//! Word's document through UI Automation. COM only sets Word up and reads the ground truth.
//! Runs only with NITPICKY_TEST_UI=1 and NITPICKY_TEST_OFFICE=1, and never while your own
//! Word is running: it starts its own Word, opens nothing but a new blank document, closes that
//! document without saving, and quits (killing only its own process if Word won't go) only
//! when no other document is open.

mod common;

use common::{bring_to_front, inside, no_policy, obj, office_on, pid_of, pids, splice, sugg, title_of, wait_or_kill, window_rect};
use nitpicky_win::apply::method_for;
use nitpicky_win::com::{self, Arg, Object, Value};
use nitpicky_win::field::{focused, Field, Focus, Read, Ui};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const WORD: &str = "winword.exe";

/// A Word of our own. Dropping it closes our document without saving, then quits Word and
/// kills the process(es) we started if Word is still running, unless another document is open.
struct Word {
    app: Object,
    doc: Option<Object>,
    pids: Vec<u32>,
    hwnd: HWND,
    _screen: MutexGuard<'static, ()>,
}

impl Word {
    /// A new Word showing a new blank document holding `text`, caret at the end; returns once
    /// Word is the foreground window and its document holds UI Automation's focus (30 s limit).
    fn start(text: &str) -> Word {
        let screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let app = com::create("Word.Application").unwrap();
        // None ran before (the caller checked), so every winword.exe now is ours.
        let mut w = Word { app, doc: None, pids: pids(WORD), hwnd: HWND::default(), _screen: screen };
        assert!(!w.pids.is_empty(), "no winword.exe after creating Word.Application");
        w.app.put("Visible", Arg::Bool(true)).unwrap();
        let doc = obj(obj(w.app.get("Documents", &[])).call("Add", &[]));
        w.doc = Some(doc.clone());
        obj(doc.get("Content", &[])).put("Text", Arg::Str(text.into())).unwrap();
        obj(w.app.get("Selection", &[])).call("EndKey", &[Arg::I32(6)]).unwrap(); // wdStory
        let Value::I32(h) = obj(w.app.get("ActiveWindow", &[])).get("Hwnd", &[]).unwrap() else { panic!("no Hwnd") };
        w.hwnd = HWND(h as isize as *mut _);
        assert!(w.pids.contains(&pid_of(w.hwnd)), "Word's window isn't in a process we started");
        let ui = Ui::new().unwrap();
        let t = Instant::now();
        loop {
            // A dialog in front (first run, sign-in, licence) shows up here by its title: never clicked.
            assert!(t.elapsed() < Duration::from_secs(30), "our Word window never became the focused foreground window; in front: {:?}", title_of(unsafe { GetForegroundWindow() }));
            if unsafe { GetForegroundWindow() } != w.hwnd {
                bring_to_front(w.hwnd);
            } else if let Focus::Field(f) = focused(&ui, &no_policy()) {
                if f.read(&ui).is_ok_and(|r| r.text.contains("She go home.")) {
                    return w;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Our document's text through COM: the ground truth, independent of UI Automation.
    fn text(&self) -> String {
        match obj(self.doc.as_ref().unwrap().get("Content", &[])).get("Text", &[]).unwrap() {
            Value::Str(s) => s,
            v => panic!("Content.Text is {v:?}"),
        }
    }
}

impl Drop for Word {
    /// Never panics: a panic inside Drop during a failed test would abort the whole run.
    fn drop(&mut self) {
        if let Some(doc) = self.doc.take() {
            let _ = doc.put("Saved", Arg::Bool(true)); // never a save prompt left open
            let _ = doc.call("Close", &[Arg::I32(0)]); // wdDoNotSaveChanges
        }
        // A document the user opened meanwhile would land in our Word: leave it running then.
        match self.app.get("Documents", &[]).and_then(Value::obj).and_then(|d| d.get("Count", &[])) {
            Ok(Value::I32(0)) => {
                let _ = self.app.call("Quit", &[Arg::I32(0)]);
                wait_or_kill(WORD, &self.pids);
            }
            n => println!("another document is open in Word (Documents.Count: {n:?}): leaving Word running"),
        }
    }
}

fn read_focused(ui: &Ui, word: &Word) -> (Field, Read) {
    assert_eq!(unsafe { GetForegroundWindow() }, word.hwnd, "our Word window isn't in front");
    let Focus::Field(f) = focused(ui, &no_policy()) else { panic!("no field") };
    assert_eq!(unsafe { GetForegroundWindow() }, word.hwnd, "our Word window isn't in front");
    let r = f.read(ui).unwrap();
    (f, r)
}

#[test]
fn reads_locates_and_fixes_a_word_document() {
    if !common::ui_tests_on() || !office_on() {
        return;
    }
    if !pids(WORD).is_empty() {
        println!("SKIPPED: close Word first");
        return;
    }
    let word = Word::start("Hi 😀 there.\rShe go home.");
    // com::active: ours is the only Word, so the running instance must be ours.
    let active = com::active("Word.Application").expect("the running Word");
    assert_eq!(obj(active.get("ActiveWindow", &[])).get("Hwnd", &[]), Ok(Value::I32(word.hwnd.0 as isize as i32)));
    drop(active);
    let ui = Ui::new().unwrap();
    let (field, read) = read_focused(&ui, &word);
    println!("the provider's text {:?}", read.text);
    assert_eq!(field.info.app, WORD);
    assert!(read.text.contains("She go home."), "{:?}", read.text);
    assert!(!read.truncated);

    let s = sugg(&read.text, "go", "goes");
    let rects = field.rects(&read, s.start, s.end);
    let win = window_rect(word.hwnd);
    println!("rects {rects:?} in {win:?}");
    assert!(!rects.is_empty(), "no rectangles");
    for r in &rects {
        assert!(r.width > 0 && r.height > 0 && inside(&win, r), "{r:?} not in {win:?}");
    }

    field.apply(&ui, &read, &s, method_for(WORD, &s.replacement)).unwrap_or_else(|e| panic!("apply failed: {e:?}"));
    assert_eq!(word.text(), "Hi 😀 there.\rShe goes home.\r", "the fix and nothing else (COM)");
    let (_, after) = read_focused(&ui, &word);
    assert_eq!(after.text, splice(&read.text, s.start, s.end, &s.replacement), "the fix and nothing else (UI Automation)");
}
