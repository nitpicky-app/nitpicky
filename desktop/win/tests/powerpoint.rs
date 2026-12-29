//! A PowerPoint text box, read and located through PowerPoint's object model (it hides its
//! text from UI Automation). Runs only with NITPICKY_TEST_UI=1 and NITPICKY_TEST_OFFICE=1,
//! and never while the user's PowerPoint is running: it starts its own PowerPoint, opens
//! nothing but a new blank presentation, closes that presentation without saving, and quits
//! (killing only its own process if PowerPoint won't go) only when no other presentation is open.

mod common;

use common::{bring_to_front, inside, no_policy, obj, office_on, pid_of, pids, sugg, title_of, wait_or_kill, window_rect};
use nitpicky_win::apply::{method_for, ApplyError};
use nitpicky_win::com::{self, Arg, Object, Value};
use nitpicky_win::field::{focused, Focus, Ui};
use nitpicky_win::policy::Skip;
use nitpicky_win::run::{start, Config};
use nitpicky_win::select::{replace_selection, selection, Via};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use nitpicky_win::session::Update;
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const POWERPNT: &str = "powerpnt.exe";

/// A PowerPoint of our own. Dropping it closes our presentation without saving, then quits
/// PowerPoint and kills the process(es) we started if it is still running, unless another
/// presentation is open.
struct PowerPoint {
    app: Object,
    pres: Option<Object>,
    shape: Option<Object>,
    pids: Vec<u32>,
    hwnd: HWND,
    _screen: MutexGuard<'static, ()>,
}

impl PowerPoint {
    /// A new PowerPoint showing a new presentation whose one slide (title and text layout) has
    /// `text` in its body text box, caret at the box's start; returns once its window is in front (30 s limit).
    /// None (with the SKIPPED line) when PowerPoint is already running: the user's is never touched.
    fn start(text: &str) -> Option<PowerPoint> {
        // Checked under the screen lock, so another test's PowerPoint can't be mistaken for the user's.
        let screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if !pids(POWERPNT).is_empty() {
            println!("SKIPPED: close PowerPoint first");
            return None;
        }
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let app = com::create("PowerPoint.Application").unwrap();
        // PowerPoint runs one process: had the user's started since the check above, `create`
        // would have attached to it, and it would hold their presentations. Then: let go of it
        // (no Quit, no kill) and fail.
        let open = obj(app.get("Presentations", &[])).get("Count", &[]);
        if open != Ok(Value::I32(0)) {
            drop(app);
            panic!("PowerPoint.Application attached to a PowerPoint that was already running (Presentations.Count {open:?}): left alone, not ours");
        }
        // None ran before, so every powerpnt.exe now is ours.
        let mut p = PowerPoint { app, pres: None, shape: None, pids: pids(POWERPNT), hwnd: HWND::default(), _screen: screen };
        assert!(!p.pids.is_empty(), "no powerpnt.exe after creating PowerPoint.Application");
        p.app.put("Visible", Arg::Bool(true)).unwrap();
        let pres = obj(obj(p.app.get("Presentations", &[])).call("Add", &[]));
        p.pres = Some(pres.clone());
        let slide = obj(obj(pres.get("Slides", &[])).call("Add", &[Arg::I32(1), Arg::I32(2)])); // ppLayoutText
        let shape = obj(obj(slide.get("Shapes", &[])).call("Item", &[Arg::I32(2)]));
        p.shape = Some(shape);
        p.range().put("Text", Arg::Str(text.into())).unwrap();
        p.hwnd = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(windows::core::w!("PPTFrameClass"), None) }.expect("PowerPoint's window");
        assert!(p.pids.contains(&pid_of(p.hwnd)), "PowerPoint's window isn't in a process we started");
        let t = Instant::now();
        while unsafe { GetForegroundWindow() } != p.hwnd {
            // A dialog in front (first run, sign-in, licence, privacy) shows up here by its title: never clicked.
            assert!(t.elapsed() < Duration::from_secs(30), "our PowerPoint window never came to the front; in front: {:?}", title_of(unsafe { GetForegroundWindow() }));
            bring_to_front(p.hwnd);
            std::thread::sleep(Duration::from_millis(200));
        }
        obj(p.range().call("Characters", &[Arg::I32(1), Arg::I32(0)])).call("Select", &[]).unwrap();
        Some(p)
    }

    /// The slide's title box.
    fn title(&self) -> Object {
        let slide = obj(obj(self.pres.as_ref().unwrap().get("Slides", &[])).call("Item", &[Arg::I32(1)]));
        obj(obj(slide.get("Shapes", &[])).call("Item", &[Arg::I32(1)]))
    }

    /// The body text box's whole TextRange.
    fn range(&self) -> Object {
        text_range(self.shape.as_ref().unwrap())
    }

    /// The text box's text through COM: the ground truth.
    fn text(&self) -> String {
        match self.range().get("Text", &[]).unwrap() {
            Value::Str(s) => s,
            v => panic!("TextRange.Text is {v:?}"),
        }
    }
}

fn text_range(shape: &Object) -> Object {
    obj(obj(shape.get("TextFrame", &[])).get("TextRange", &[]))
}

impl Drop for PowerPoint {
    /// Never panics: a panic inside Drop during a failed test would abort the whole run.
    fn drop(&mut self) {
        self.shape = None;
        if let Some(pres) = self.pres.take() {
            let _ = pres.put("Saved", Arg::Bool(true)); // never a save prompt left open
            let _ = pres.call("Close", &[]);
        }
        // A presentation the user opened meanwhile would land in our PowerPoint: leave it running then.
        match self.app.get("Presentations", &[]).and_then(Value::obj).and_then(|p| p.get("Count", &[])) {
            Ok(Value::I32(0)) => {
                let _ = self.app.call("Quit", &[]);
                wait_or_kill(POWERPNT, &self.pids);
            }
            n => println!("another presentation is open in PowerPoint (Presentations.Count: {n:?}): leaving PowerPoint running"),
        }
    }
}

/// `focused()` until `want` accepts it (5 s limit); the last answer either way.
fn focus_until(ui: &Ui, want: impl Fn(&Focus) -> bool) -> Focus {
    let t = Instant::now();
    loop {
        let f = focused(ui, &no_policy());
        if want(&f) || t.elapsed() > Duration::from_secs(5) {
            return f;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn reads_locates_and_fixes_a_powerpoint_text_box() {
    if !common::ui_tests_on() || !office_on() {
        return;
    }
    let text = "Hi 😀 there.\rShe go home.";
    let Some(ppt) = PowerPoint::start(text) else { return };
    let ui = Ui::new().unwrap();
    let focus = focus_until(&ui, |f| matches!(f, Focus::Field(_)));
    let Focus::Field(field) = focus else { panic!("no field: {focus:?}") };
    assert_eq!(unsafe { GetForegroundWindow() }, ppt.hwnd, "our PowerPoint window isn't in front");
    assert_eq!(field.info.app, POWERPNT);
    let read = field.read(&ui).unwrap();
    assert_eq!(read.text, text);
    assert!(!read.truncated);

    let s = sugg(&read.text, "go", "goes");
    let rects = field.rects(&read, s.start, s.end);
    let win = window_rect(ppt.hwnd);
    println!("rects {rects:?} in the box {:?} in {win:?}", field.info.rect);
    assert!(!rects.is_empty(), "no rectangles");
    for r in &rects {
        assert!(r.width > 0 && r.height > 0 && inside(&win, r) && inside(&field.info.rect, r), "{r:?} not in the box or the window");
    }

    field.apply(&ui, &read, &s, method_for(POWERPNT, &s.replacement)).unwrap_or_else(|e| panic!("apply failed: {e:?}"));
    assert_eq!(ppt.text(), "Hi 😀 there.\rShe goes home.", "the fix and nothing else (COM)");
    // The old read no longer matches the box: refused, nothing typed.
    assert_eq!(field.apply(&ui, &read, &s, method_for(POWERPNT, &s.replacement)), Err(ApplyError::TextChanged));
    assert_eq!(ppt.text(), "Hi 😀 there.\rShe goes home.");

    // The title box on the same slide is another field.
    let title = ppt.title();
    text_range(&title).put("Text", Arg::Str("Title".into())).unwrap();
    obj(text_range(&title).call("Characters", &[Arg::I32(1), Arg::I32(0)])).call("Select", &[]).unwrap();
    let focus = focus_until(&ui, |f| matches!(f, Focus::Field(t) if t.read(&ui).is_ok_and(|r| r.text == "Title")));
    let Focus::Field(t) = focus else { panic!("no title field: {focus:?}") };
    assert!(!t.same_as(&field), "the title box is not the body box");
    assert!(field.same_as(&field));

    // The slide with no text box selected: nothing to read.
    obj(obj(ppt.app.get("ActiveWindow", &[])).get("Selection", &[])).call("Unselect", &[]).unwrap();
    let focus = focus_until(&ui, |f| matches!(f, Focus::Skipped(Skip::NoText)));
    assert!(matches!(focus, Focus::Skipped(Skip::NoText)), "{focus:?}");
}

/// The shortcut path in PowerPoint reads and checks the selection through COM: nothing goes
/// through the clipboard (a Ctrl+C would put the writer's words into Win+V history).
#[test]
fn the_shortcut_reads_and_replaces_a_powerpoint_selection_without_the_clipboard() {
    if !common::ui_tests_on() || !office_on() {
        return;
    }
    let Some(ppt) = PowerPoint::start("She go home.") else { return };
    let ui = Ui::new().unwrap();
    let Focus::Field(_) = focus_until(&ui, |f| matches!(f, Focus::Field(_))) else { panic!("no body field") };
    let select = |from: i32, len: i32| obj(ppt.range().call("Characters", &[Arg::I32(from), Arg::I32(len)])).call("Select", &[]).unwrap();
    select(5, 2);
    let seq = unsafe { GetClipboardSequenceNumber() };
    let sel = selection(&ui, &no_policy()).unwrap();
    assert_eq!(sel.text, "go");
    assert_ne!(sel.via, Via::Clipboard);
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, seq, "nothing went through the clipboard");
    // A moved selection is refused, nothing typed.
    select(1, 3);
    assert_eq!(unsafe { GetForegroundWindow() }, ppt.hwnd, "our PowerPoint window isn't in front");
    assert_eq!(replace_selection(&ui, &sel, "goes"), Err(ApplyError::TextChanged));
    assert_eq!(ppt.text(), "She go home.");
    select(5, 2);
    replace_selection(&ui, &sel, "goes").unwrap();
    assert_eq!(ppt.text(), "She goes home.");
    assert_eq!(unsafe { GetClipboardSequenceNumber() }, seq, "nothing went through the clipboard");
}

/// PowerPoint raises no UI Automation focus event when the writer moves to another box with the
/// keyboard (a click into a box, or a COM Select, does raise one): the watcher must still follow
/// it at the next typing pause.
#[test]
fn the_watcher_follows_the_caret_to_another_box() {
    const WRONG: &str = "She go to school every day."; // as tests/run.rs: the quick check flags it
    if !common::ui_tests_on() || !office_on() {
        return;
    }
    let Some(grammar) = common::grammar_folder("powerpoint") else { return };
    let Some(ppt) = PowerPoint::start("Hi there.") else { return };
    let ui = Ui::new().unwrap();
    let Focus::Field(body) = focus_until(&ui, |f| matches!(f, Focus::Field(_))) else { panic!("no body field") };
    let (handle, updates) = start(Config { grammar, threads: 1, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] }).unwrap();
    common::wait_for(&updates, Duration::from_secs(10), |u| u.field.as_ref() == Some(&body.info)).expect("the body box watched");

    let title = ppt.title();
    text_range(&title).put("Text", Arg::Str(WRONG.into())).unwrap();
    // Esc (the box itself selected), Tab (the next shape: the title), F2 (edit its text).
    for vk in [0x1Bu8, 0x09, 0x71] {
        assert_eq!(unsafe { GetForegroundWindow() }, ppt.hwnd, "our PowerPoint window isn't in front: no keys");
        unsafe {
            keybd_event(vk, 0, KEYBD_EVENT_FLAGS(0), 0);
            keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let Focus::Field(t) = focus_until(&ui, |f| matches!(f, Focus::Field(t) if !t.same_as(&body))) else { panic!("no title field") };
    // The title's own text checked: an item whose words are in it.
    let checked = |u: &Update| u.field.as_ref() == Some(&t.info) && !u.items.is_empty() && u.items.iter().all(|i| WRONG.contains(&i.original));
    let u = common::wait_for(&updates, Duration::from_secs(15), checked)
        .expect("the title box watched and checked");
    println!("title field {:?}, items {:?}", u.field, u.items.iter().map(|i| &i.original).collect::<Vec<_>>());
    handle.stop();
    assert_eq!(text_range(&title).get("Text", &[]), Ok(Value::Str(WRONG.into())), "nothing typed");
}
