//! `accept-harness <notepad|word> [N=20] [--scrolled] [--gap MS] [--steal]`: opens a scratch document of our own in Notepad (a
//! file in NITPICKY_HARNESS_DIR) or Word (a new blank document, never saved), then runs N accepts through the real
//! `Field::apply` and prints one line per accept: ms to the read-back, the first visible line (its character offset, its top in
//! pixels and the vertical scroll percent) before and after, the foreground window before and after, ok or the error.
//!
//! The accepted words are always on screen (what the writer sees underlined), and rotate between the bottom, the top and the
//! middle of the visible lines. --scrolled first scrolls the view up two pages from where the caret is. --steal makes a window
//! of this process (a no-activate stand-in for the panel, then a plain one) the last one clicked before each accept.
//! Only windows this run opened are closed; nothing is saved.

use nitpicky_engine::edits::Suggestion;
use nitpicky_win::apply::method_for;
use nitpicky_win::com::{self, Arg, Object, Value};
use nitpicky_win::field::{focused, Field, Focus, Ui};
use nitpicky_win::policy::Policy;
use std::process::Command;
use std::time::{Duration, Instant};
use uiautomation::patterns::{UIScrollPattern, UITextPattern};
use uiautomation::types::ScrollAmount;
use uiautomation::types::TextPatternRangeEndpoint::{End, Start};
use uiautomation::{UIAutomation, UIElement};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::core::PCWSTR;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, SendInput, INPUT, INPUT_0, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MOUSE_EVENT_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SetCursorPos, SetForegroundWindow, GUITHREADINFO, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_CLOSE,
};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtSuspendProcess(h: windows::Win32::Foundation::HANDLE) -> i32;
    fn NtResumeProcess(h: windows::Win32::Foundation::HANDLE) -> i32;
}

/// Our own Notepad frozen (or let go): what a busy app looks like to UI Automation.
fn freeze(pid: u32, on: bool) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) {
            if on { NtSuspendProcess(h) } else { NtResumeProcess(h) };
            let _ = windows::Win32::Foundation::CloseHandle(h);
        }
    }
}

fn title(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}

fn pid_of(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}

fn fg() -> String {
    let h = unsafe { GetForegroundWindow() };
    format!("{:x}:{}", h.0 as usize, class(h))
}

fn bring_to_front(h: HWND) {
    unsafe {
        keybd_event(0x97, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(0x97, 0, KEYEVENTF_KEYUP, 0);
        let _ = SetForegroundWindow(h);
    }
}

fn win_rect(h: HWND) -> (i32, i32, i32, i32) {
    let mut r = Default::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}

/// Visible top-level windows whose title contains `needle`.
fn windows_titled(needle: &str) -> Vec<HWND> {
    struct S<'a>(&'a str, Vec<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let s = unsafe { &mut *(l.0 as *mut S) };
        if unsafe { IsWindowVisible(h).as_bool() } && title(h).contains(s.0) {
            s.1.push(h);
        }
        true.into()
    }
    let mut s = S(needle, vec![]);
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut s as *mut S as isize)) };
    s.1
}

fn pids(image: &str) -> Vec<u32> {
    let Ok(out) = Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {image}"), "/FO", "CSV", "/NH"]).output() else { return vec![] };
    let head = format!("\"{image}\"");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_lowercase().starts_with(&head))
        .filter_map(|l| l.split(',').nth(1)?.trim_matches('"').parse().ok())
        .collect()
}

fn no_policy() -> Policy {
    Policy { never: vec![], builtin: true, ..Policy::default() }
}

/// The scratch text: a line per number, each with one misspelling of kind (number % 3). Every line wraps to 1-2 lines.
fn scratch(sep: &str) -> String {
    (1..=140)
        .map(|k| format!("Line {k:03}: We will teh the notes from meeting {k}, then recieve the minutes alot sooner, and send them on, thanks."))
        .collect::<Vec<_>>()
        .join(sep)
}

/// The scratch text for the --app mode: wrong verb agreement the checks flag, one sentence a line.
fn app_scratch(sep: &str) -> String {
    let t = [("She", "go", "to school every day"), ("He", "have", "two brothers and a sister"), ("It", "are", "very cold today"), ("The dog", "bark", "every single morning"),
        ("My friend", "live", "in a small town"), ("The kids", "plays", "outside after lunch"), ("We", "was", "late for the meeting"), ("They", "is", "happy with the result")];
    (0..64).map(|k| { let (a, b, c) = t[k % 8]; format!("{a} {b} {c}, note {k}.") }).collect::<Vec<_>>().join(sep)
}

const KINDS: [(&str, &str); 3] = [("teh", "the"), ("recieve", "receive"), ("alot", "a lot")];

/// What the writer's view shows: the characters before the first visible line, those before the last visible line's end, the
/// top of the first visible line on screen, and the vertical scroll percent (None: no ScrollPattern on the field or above).
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    first: usize,
    last: usize,
    top: Option<i32>,
    pct: Option<f64>,
}

fn scroll_pattern(auto: &UIAutomation, el: &UIElement) -> Option<UIScrollPattern> {
    if let Ok(p) = el.get_pattern::<UIScrollPattern>() {
        return Some(p);
    }
    let walker = auto.get_raw_view_walker().ok()?;
    let mut at = el.clone();
    for _ in 0..4 {
        at = walker.get_parent(&at).ok()?;
        if let Ok(p) = at.get_pattern::<UIScrollPattern>() {
            return Some(p);
        }
    }
    None
}

fn view(auto: &UIAutomation, field: &Field, el: &UIElement) -> Option<View> {
    let tp = el.get_pattern::<UITextPattern>().ok()?;
    let vis = tp.get_visible_ranges().ok()?;
    let doc = tp.get_document_range().ok()?;
    let before = |r: &uiautomation::patterns::UITextRange, e| -> Option<usize> {
        let pre = doc.clone();
        pre.move_endpoint_by_range(End, r, e).ok()?;
        Some(pre.get_text(-1).ok()?.chars().count())
    };
    let first = before(vis.first()?, Start)?;
    let last = before(vis.last()?, End)?;
    let top = field.lines().first().map(|r| r.top);
    let pct = scroll_pattern(auto, el).and_then(|p| p.get_vertical_scroll_percent().ok());
    Some(View { first, last, top, pct })
}

enum Target {
    Notepad { file: std::path::PathBuf, hwnd: HWND, pid: u32 },
    Word { app: Object, doc: Object, hwnd: HWND, pids: Vec<u32> },
}

impl Target {
    fn hwnd(&self) -> HWND {
        match self {
            Target::Notepad { hwnd, .. } | Target::Word { hwnd, .. } => *hwnd,
        }
    }
}

fn open_notepad() -> Result<Target, String> {
    if std::env::args().any(|a| a == "--app") {
        std::env::set_var("NITPICKY_HARNESS_APP", "1");
    }
    if !pids("Notepad.exe").is_empty() {
        return Err("Notepad is already running: close it first (this harness never touches another Notepad)".into());
    }
    let dir = std::path::PathBuf::from(std::env::var("NITPICKY_HARNESS_DIR").map_err(|_| "set NITPICKY_HARNESS_DIR to the scratch folder")?);
    let file = dir.join("accept-harness-notepad.txt");
    let text = if std::env::var("NITPICKY_HARNESS_APP").is_ok() { app_scratch("\r\n") } else { scratch("\r\n") };
    std::fs::write(&file, text).map_err(|e| e.to_string())?;
    Command::new("notepad.exe").arg(&file).spawn().map_err(|e| e.to_string())?;
    let t = Instant::now();
    loop {
        if let Some(&h) = windows_titled("accept-harness-notepad.txt").first() {
            return Ok(Target::Notepad { file, hwnd: h, pid: pid_of(h) });
        }
        if t.elapsed() > Duration::from_secs(20) {
            return Err("Notepad's window never showed".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn open_word() -> Result<Target, String> {
    if !pids("WINWORD.EXE").is_empty() {
        return Err("Word is already running: close it first".into());
    }
    let app = com::create("Word.Application")?;
    let ours = pids("WINWORD.EXE");
    app.put("Visible", Arg::Bool(true))?;
    let doc = app.get("Documents", &[]).and_then(Value::obj)?.call("Add", &[]).and_then(Value::obj)?;
    doc.get("Content", &[]).and_then(Value::obj)?.put("Text", Arg::Str(scratch("\r")))?;
    app.get("Selection", &[]).and_then(Value::obj)?.call("EndKey", &[Arg::I32(6)])?; // wdStory
    // The page at normal size (the window may be wide enough to zoom a page to a handful of lines).
    let _ = app.get("ActiveWindow", &[]).and_then(Value::obj).and_then(|w| w.get("View", &[])).and_then(Value::obj).and_then(|v| v.get("Zoom", &[])).and_then(Value::obj).and_then(|z| z.put("Percentage", Arg::I32(100)));
    let Value::I32(h) = app.get("ActiveWindow", &[]).and_then(Value::obj)?.get("Hwnd", &[])? else { return Err("no Hwnd".into()) };
    Ok(Target::Word { app, doc, hwnd: HWND(h as isize as *mut _), pids: ours })
}

fn close(t: Target, started: std::time::SystemTime) {
    match t {
        Target::Notepad { file, hwnd, pid } => {
            // WM_CLOSE; a "save?" prompt (the edits are unsaved) would hold it open: then only our own pid is killed.
            unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            std::thread::sleep(Duration::from_secs(2));
            if pids("Notepad.exe").contains(&pid) {
                println!("notepad {pid} still open after WM_CLOSE (a prompt?): killing our pid");
                let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
            }
            // Notepad keeps the session of a closed window (this scratch's edited text) to restore next time: the files it
            // wrote since this run began are ours (Notepad was not running before), and are removed.
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                let state = std::path::PathBuf::from(local).join("Packages/Microsoft.WindowsNotepad_8wekyb3d8bbwe/LocalState");
                for sub in ["TabState", "WindowState"] {
                    for e in std::fs::read_dir(state.join(sub)).into_iter().flatten().flatten() {
                        if e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m >= started) {
                            let _ = std::fs::remove_file(e.path());
                        }
                    }
                }
            }
            let _ = file;
        }
        Target::Word { app, doc, pids: ours, .. } => {
            let _ = doc.put("Saved", Arg::Bool(true));
            let _ = doc.call("Close", &[Arg::I32(0)]);
            let _ = app.call("Quit", &[Arg::I32(0)]);
            let t = Instant::now();
            while ours.iter().any(|p| pids("WINWORD.EXE").contains(p)) && t.elapsed() < Duration::from_secs(15) {
                std::thread::sleep(Duration::from_millis(250));
            }
            for p in pids("WINWORD.EXE").into_iter().filter(|p| ours.contains(p)) {
                let _ = Command::new("taskkill").args(["/F", "/PID", &p.to_string()]).output();
            }
        }
    }
}

/// Where the next accepted words are: candidates (start, end, kind) of the misspellings on the visible lines.
fn visible_targets(text: &str, v: View) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for (kind, (bad, _)) in KINDS.iter().enumerate() {
        for (b, _) in text.match_indices(bad) {
            let start = text[..b].chars().count();
            let end = start + bad.chars().count();
            let boundary = |i: usize, left: bool| {
                let c = if left { text[..i].chars().next_back() } else { text[i..].chars().next() };
                c.is_none_or(|c| !c.is_alphanumeric())
            };
            if start >= v.first && end <= v.last && boundary(b, true) && boundary(b + bad.len(), false) {
                out.push((start, end, kind));
            }
        }
    }
    out.sort();
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let which = args.next().unwrap_or_default();
    let (mut n, mut scrolled, mut gap, mut steal, mut app) = (20usize, false, 400u64, false, false);
    let mut edge = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--scrolled" => scrolled = true,
            "--steal" => steal = true,
            "--app" => app = true,
            "--edge" => edge = true,
            "--gap" => gap = args.next().and_then(|v| v.parse().ok()).unwrap_or(gap),
            v => n = v.parse().unwrap_or(n),
        }
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let started = std::time::SystemTime::now();
    let target = match which.as_str() {
        "notepad" => open_notepad(),
        "word" => open_word(),
        _ => Err("usage: accept-harness <notepad|word> [N] [--scrolled] [--gap MS] [--steal]".into()),
    };
    let target = match target {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&target, &which, n, scrolled, gap, steal, app, edge)));
    close(target, started);
    if outcome.is_err() {
        std::process::exit(1);
    }
}

// ponytail: a dev harness; the flags are the run's switches, a struct if it grows.
#[allow(clippy::too_many_arguments)]
fn run(target: &Target, which: &str, n: usize, scrolled: bool, gap: u64, steal: bool, app: bool, edge: bool) {
    let hwnd = target.hwnd();
    let ui = Ui::new().unwrap();
    let auto = UIAutomation::new().unwrap();
    // The document in front, with UI Automation's focus (60 s limit).
    let t = Instant::now();
    let field = loop {
        assert!(t.elapsed() < Duration::from_secs(60), "the window never became the focused foreground window; in front: {}", fg());
        if unsafe { GetForegroundWindow() } != hwnd {
            bring_to_front(hwnd);
        } else if let Focus::Field(f) = focused(&ui, &no_policy()) {
            if f.read(&ui).is_ok_and(|r| r.text.contains("Line 001") || r.text.contains("note 0.")) {
                break f;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let el = auto.get_focused_element().unwrap();
    if std::env::var("NITPICKY_HARNESS_PROBE").is_ok() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
        let id0 = el.get_runtime_id().ok();
        println!("probe: runtime id {id0:?}; fg {}", fg());
        for round in 0..3 {
            let other = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("harness-other"), WS_OVERLAPPEDWINDOW, 200, 200, 400, 300, None, None, None, None) }.unwrap();
            unsafe { let _ = ShowWindow(other, SW_SHOW); }
            bring_to_front(other);
            std::thread::sleep(Duration::from_millis(800));
            println!("round {round}: other in front: fg {}; uia {}", fg(), focus_desc(&auto));
            bring_to_front(hwnd);
            std::thread::sleep(Duration::from_millis(800));
            let now = auto.get_focused_element().ok();
            let same = matches!((&id0, now.as_ref().and_then(|e| e.get_runtime_id().ok())), (Some(a), Some(b)) if *a == b);
            println!("round {round}: back: fg {}; uia {}; runtime id same {same}; focused() = {}", fg(), focus_desc(&auto), match focused(&ui, &no_policy()) { Focus::Field(f) => format!("field, same_as {}", f.same_as(&field)), o => format!("{o:?}") });
            unsafe { let _ = DestroyWindow(other); }
        }
        return;
    }
    if app {
        return app_run(target, &ui, &auto, &field, &el, n);
    }
    println!("app {} field {:?} in {} ({:?})", field.info.app, field.info.rect, fg(), win_rect(hwnd));

    // The caret at the end of the document (what typing leaves), the view there; then, with --scrolled, two pages up.
    let tp = el.get_pattern::<UITextPattern>().unwrap();
    let end = tp.get_document_range().unwrap();
    end.move_endpoint_by_range(Start, &end, End).unwrap();
    end.select().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    if scrolled {
        if let Some(p) = scroll_pattern(&auto, &el) {
            for _ in 0..2 {
                let _ = p.scroll(ScrollAmount::NoAmount, ScrollAmount::LargeDecrement);
            }
        } else if let Target::Word { app, .. } = target {
            // Word: ActiveWindow.SmallScroll(Down, Up) is in lines/pages by arguments: Up = 2 pages.
            let w = app.get("ActiveWindow", &[]).and_then(Value::obj).unwrap();
            let _ = w.call("LargeScroll", &[Arg::I32(0), Arg::I32(2)]);
        }
    }
    // Until the view has stood still for 1.5 s (a scroll command is animated, and can take seconds).
    {
        let (mut last, mut since) = (view(&auto, &field, &el).map(|v| v.first), Instant::now());
        let t = Instant::now();
        while since.elapsed() < Duration::from_millis(1500) && t.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(100));
            let now = view(&auto, &field, &el).map(|v| v.first);
            if now != last {
                last = now;
                since = Instant::now();
            }
        }
    }

    {
        let l = field.lines();
        println!("visible lines {}: first {:?} last {:?}; view {:?}", l.len(), l.first(), l.last(), view(&auto, &field, &el));
    }
    let (mut ok, mut jumps, mut fgchanged, mut ms_all) = (0usize, 0usize, 0usize, vec![]);
    let mut accepted = [0usize; 3];
    let initial_text = field.read(&ui).map(|r| r.text).unwrap_or_default();
    let initial: Vec<usize> = KINDS.iter().map(|k| initial_text.matches(k.1).count()).collect();
    let pos = ["bottom", "top", "middle"];
    println!(" # {:<6} {:<8} {:>5} {:<4} {:>17} {:>13} {:>15}  foreground / error", "kind", "pos", "ms", "ok", "first-off b>a", "top-px b>a", "scroll% b>a");
    for i in 0..n {
        std::thread::sleep(Duration::from_millis(gap));
        if steal {
            // Left to `--steal` runs: the panel stand-in is made in `stand_in` (see the task report); nothing here yet.
        }
        let v0 = view(&auto, &field, &el);
        let fg0 = fg();
        let rect0 = win_rect(hwnd);
        let read = match field.read(&ui) {
            Ok(r) => r,
            Err(e) => {
                println!("{i:>2} read failed: {e}");
                continue;
            }
        };
        let Some(v0v) = v0 else { println!("{i:>2} no view"); continue };
        // The kind rotates every accept and the place every third one: 9 combinations in 9 accepts.
        let cands: Vec<_> = visible_targets(&read.text, v0v).into_iter().filter(|c| c.2 == i % 3).collect();
        let Some(&(start, end, kind)) = (match if edge { 0 } else { (i / 3) % 3 } {
            0 => cands.last(),
            1 => cands.first(),
            _ => cands.get(cands.len() / 2),
        }) else {
            println!("{i:>2} no visible target (view {v0v:?})");
            continue;
        };
        let s = Suggestion { start, end, replacement: KINDS[kind].1.into(), reason: String::new(), kind: None, rule: None };
        let t = Instant::now();
        let r = field.apply(&ui, &read, &s, method_for(&field.info.app, &s.replacement));
        let ms = t.elapsed().as_millis();
        let v1 = view(&auto, &field, &el);
        let fg1 = fg();
        let jumped = match (v0, v1) {
            (Some(a), Some(b)) => a.first != b.first || a.top != b.top || a.pct != b.pct,
            _ => false,
        };
        let moved = win_rect(hwnd) != rect0;
        if r.is_ok() {
            ok += 1;
            accepted[kind] += 1;
        }
        jumps += jumped as usize;
        fgchanged += (fg0 != fg1) as usize;
        ms_all.push(ms);
        let f = |v: Option<View>| v.map(|v| (v.first, v.top, v.pct));
        let (a, b) = (f(v0).unwrap_or_default(), f(v1).unwrap_or_default());
        println!(
            "{i:>2} {:<6} {:<8} {ms:>5} {:<4} {:>8}>{:<8} {:>6}>{:<6} {:>7.1}>{:<7.1}  {}{}{} {}",
            KINDS[kind].0,
            if edge { "edge" } else { pos[(i / 3) % 3] },
            if r.is_ok() { "ok" } else { "FAIL" },
            a.0,
            b.0,
            a.1.map_or("-".into(), |x| x.to_string()),
            b.1.map_or("-".into(), |x| x.to_string()),
            a.2.unwrap_or(f64::NAN),
            b.2.unwrap_or(f64::NAN),
            if jumped { "JUMP " } else { "" },
            if moved { "WINDOW-MOVED " } else { "" },
            if fg0 != fg1 { format!("FG {fg0} -> {fg1} ") } else { String::new() },
            r.err().map(|e| format!("{e:?}").chars().take(60).collect::<String>()).unwrap_or_default(),
        );
    }
    // The text itself: each fixed word is there as many times as it was accepted, and no letter is repeated 4 times (what a
    // typed batch gone wrong looks like: "reeeeee").
    let text = field.read(&ui).map(|r| r.text).unwrap_or_default();
    let cs: Vec<char> = text.chars().collect();
    let repeated = cs.windows(4).filter(|w| w.iter().all(|c| *c == w[0] && c.is_alphabetic())).count();
    let wrong = (0..3).filter(|&k| text.matches(KINDS[k].1).count() != initial[k] + accepted[k]).count();
    println!("counts (initial, accepted, final) per kind: {:?}", (0..3).map(|k| (initial[k], accepted[k], text.matches(KINDS[k].1).count())).collect::<Vec<_>>());
    println!("TEXT CHECK: {} accepted fixes counted in the text, {repeated} repeated-letter runs, {wrong} kinds with a wrong count", accepted.iter().sum::<usize>());
    ms_all.sort();
    let med = ms_all.get(ms_all.len() / 2).copied().unwrap_or(0);
    let p95 = ms_all.get((ms_all.len() * 95 / 100).min(ms_all.len().saturating_sub(1))).copied().unwrap_or(0);
    println!("SUMMARY {which}{}: {ok}/{n} ok, {jumps} jumps, {fgchanged} foreground changes, ms median {med} p95 {p95} max {}", if scrolled { " (scrolled)" } else { "" }, ms_all.last().copied().unwrap_or(0));
}


// ---- --app: the real app (its pill and panel) in front of the document -------------------------------------------------

/// UI Automation's focused element, described: pid, class, control type, name.
fn focus_desc(auto: &UIAutomation) -> String {
    match auto.get_focused_element() {
        Ok(e) => format!(
            "pid {} class {:?} type {:?} name {:?}",
            e.get_process_id().unwrap_or(0),
            e.get_classname().unwrap_or_default(),
            e.get_control_type().ok(),
            e.get_name().unwrap_or_default().chars().take(24).collect::<String>()
        ),
        Err(e) => format!("error {e}"),
    }
}

/// The hwnd with keyboard focus in the foreground window's thread (GetGUIThreadInfo).
fn win32_focus() -> String {
    let fgw = unsafe { GetForegroundWindow() };
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetGUIThreadInfo(GetWindowThreadProcessId(fgw, None), &mut gui);
    }
    format!("focus {:x}:{} active {:x}", gui.hwndFocus.0 as usize, class(gui.hwndFocus), gui.hwndActive.0 as usize)
}

fn click(x: i32, y: i32) {
    let mut was = Default::default();
    unsafe {
        let _ = GetCursorPos(&mut was);
        let (vx, vy, vw, vh) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let (dx, dy) = ((x - vx) * 65535 / (vw - 1), (y - vy) * 65535 / (vh - 1));
        let at = |f: MOUSE_EVENT_FLAGS| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: f | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, ..Default::default() } },
        };
        let inputs = [at(MOUSE_EVENT_FLAGS(0)), at(MOUSEEVENTF_LEFTDOWN), at(MOUSEEVENTF_LEFTUP)];
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
    std::thread::sleep(Duration::from_millis(100));
    let _ = unsafe { SetCursorPos(was.x, was.y) };
}

fn window_of(pid: u32, title: &str) -> Option<HWND> {
    let t: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut after = None;
    while let Ok(w) = unsafe { FindWindowExW(None, after, PCWSTR::null(), PCWSTR(t.as_ptr())) } {
        if pid_of(w) == pid {
            return Some(w);
        }
        after = Some(w);
    }
    None
}

fn visible(w: HWND) -> bool {
    unsafe { IsWindowVisible(w).as_bool() }
}

fn centre(w: HWND) -> (i32, i32) {
    let (l, t, w, h) = win_rect(w);
    (l + w / 2, t + h / 2)
}

/// The text of the document, "" on an error.
fn text_of(ui: &Ui, field: &Field) -> String {
    field.read(ui).map(|r| r.text).unwrap_or_default()
}

/// Accepts through the real app: click the pill, then the panel's first Accept. Prints the same columns, plus the foreground and
/// UI Automation focus around the click, and, when the text didn't change within 3 s, which guard would refuse and why.
fn app_run(target: &Target, ui: &Ui, auto: &UIAutomation, field: &Field, el: &UIElement, n: usize) {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let hwnd = target.hwnd();
    let exe = std::env::var("NITPICKY_APP_EXE").expect("set NITPICKY_APP_EXE to a copy of nitpicky-app.exe");
    // The model folder as the UI tests make it (hard links to data/onnx/browser2-heads).
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().find(|a| a.join("data/onnx").is_dir()).expect("data/onnx").to_path_buf();
    let src = root.join("data/onnx/browser2-heads");
    let base = std::path::PathBuf::from(std::env::var("NITPICKY_HARNESS_DIR").unwrap());
    let standard = std::env::var("NITPICKY_HARNESS_GRAMMAR").is_ok_and(|v| v == "standard");
    let dir = base.join(if standard { "app-grammar-std" } else { "app-grammar" });
    let model_dir = if standard { dir.join("standard") } else { dir.clone() };
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&model_dir).unwrap();
    let files: Vec<(&str, &str)> = if standard {
        ["model.onnx", "easy.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt", "spelling.json", "head-possessive.json", "head-punct.json", "head-soundalike.json"].iter().map(|f| (*f, *f)).collect()
    } else {
        vec![("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"), ("verb-form-vocab.txt", "verb-form-vocab.txt")]
    };
    for (to, from) in files {
        std::fs::hard_link(src.join(from), model_dir.join(to)).or_else(|_| std::fs::copy(src.join(from), model_dir.join(to)).map(|_| ())).unwrap();
    }
    let settings = dir.join("settings.json");
    let mut st = serde_json::json!({ "grammar_dir": dir, "model_dir": dir.join("no-such-models") });
    if standard {
        st["grammar_model"] = "standard".into();
    }
    std::fs::write(&settings, st.to_string()).unwrap();
    let mut child = std::process::Command::new(&exe)
        .args(["--settings", settings.to_str().unwrap(), "--test-report-layout", "--port", "0", "--test-run"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    // Every change of the foreground window or of UI Automation's focus, with the time (an owned UIA instance on its own thread).
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let t_start = Instant::now();
    let logger = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let auto = UIAutomation::new().ok();
            let mut last = (String::new(), String::new());
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let h = unsafe { GetForegroundWindow() };
                let now = (format!("{:x}:{} pid {} {:?}", h.0 as usize, class(h), pid_of(h), title(h).chars().take(20).collect::<String>()), auto.as_ref().map(focus_desc).unwrap_or_default());
                if now != last {
                    println!("    [{:>6} ms] fg {} | uia {}", t_start.elapsed().as_millis(), now.0, now.1);
                    last = now;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        })
    };
    let wait_win = |title: &str, secs: u64| -> Option<HWND> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if let Some(w) = window_of(pid, title).filter(|&w| visible(w)) {
                return Some(w);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(pill) = wait_win("nitpicky-pill", 90) else { println!("the pill never showed (in front: {})", fg()); return };
        std::thread::sleep(Duration::from_secs(1));
        if let (Ok(secs), Target::Notepad { pid: npid, .. }) = (std::env::var("NITPICKY_HARNESS_HICCUP"), target) {
            use windows::core::w;
            use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, ShowWindow, SW_SHOW, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW};
            let secs: u64 = secs.parse().unwrap_or(2);
            let shown = |label: &str| println!("  [{label}] pill visible: {}, panel visible: {}, fg {}", window_of(pid, "nitpicky-pill").is_some_and(visible), window_of(pid, "nitpicky-panel").is_some_and(visible), fg());
            shown("start");
            // Another window in front, then Notepad is frozen and brought back to the front, and let go after `secs` s.
            let other = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("harness-other"), WS_OVERLAPPEDWINDOW, 200, 200, 400, 300, None, None, None, None) }.unwrap();
            unsafe { let _ = ShowWindow(other, SW_SHOW); }
            bring_to_front(other);
            std::thread::sleep(Duration::from_millis(1200));
            shown("other in front");
            freeze(*npid, true);
            bring_to_front(hwnd);
            std::thread::sleep(Duration::from_secs(secs));
            freeze(*npid, false);
            println!("  Notepad is back after {secs} s");
            for wait in [1, 3, 6] {
                std::thread::sleep(Duration::from_secs(wait));
                shown(&format!("+{wait} s"));
            }
            // The alt-tab.
            bring_to_front(other);
            std::thread::sleep(Duration::from_millis(1200));
            bring_to_front(hwnd);
            for wait in [2, 6] {
                std::thread::sleep(Duration::from_secs(wait));
                shown(&format!("after alt-tab +{wait} s"));
            }
            unsafe { let _ = DestroyWindow(other); }
            return;
        }
        println!("pill {:?}; foreground {}; {}; uia focus: {}", win_rect(pill), fg(), win32_focus(), focus_desc(auto));
        let mut ok = 0;
        let mut ms_all = vec![];
        let mut acc: Option<(i32, i32)> = None;
        for i in 0..n {
            std::thread::sleep(Duration::from_millis(600));
            // What a writer does between accepts: click into the text, type a letter and take it back, or nothing.
            // NITPICKY_HARNESS_CLICK=title|status|tab|scroll: a click in the writer's window outside the text before each accept.
            if let Ok(w) = std::env::var("NITPICKY_HARNESS_CLICK") {
                let (l, t, ww, wh) = win_rect(hwnd);
                let f = field.info.rect;
                let (x, y) = match w.as_str() {
                    "title" => (l + ww / 2, t + 12),
                    "tab" => (l + 300, t + 45),
                    "status" => (l + ww / 3, t + wh - 25),
                    "scroll" => (f.left + f.width - 6, f.top + f.height / 2),
                    _ => (l + ww / 2, t + 12),
                };
                println!("     (click {w} at {x},{y}: uia before [{}])", focus_desc(auto));
                click(x, y);
                std::thread::sleep(Duration::from_millis(1200));
                println!("     (uia after [{}]; fg {})", focus_desc(auto), fg());
            }
            // NITPICKY_HARNESS_STALE: the writer adds a space at the end of the text (a new check starts after the pause) and
            // clicks Accept in the panel as it is, while that check runs.
            if std::env::var("NITPICKY_HARNESS_STALE").is_ok() && i == 1 {
                let k = |v: u16, f| windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
                    r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                    Anonymous: INPUT_0 { ki: windows::Win32::UI::Input::KeyboardAndMouse::KEYBDINPUT { wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(v), dwFlags: f, ..Default::default() } },
                };
                let d = KEYBD_EVENT_FLAGS(0);
                unsafe {
                    SendInput(&[k(0x11, d), k(0x23, d), k(0x23, KEYEVENTF_KEYUP), k(0x11, KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
                    SendInput(&[k(0x20, d), k(0x20, KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
                }
                println!("     (typed a space at the end at {} ms; clicking Accept {} ms later)", t_start.elapsed().as_millis(), 1500);
                std::thread::sleep(Duration::from_millis(1500));
            }
            // NITPICKY_HARNESS_TABS: a new tab and back (Ctrl+T, Ctrl+W) before every second accept.
            if std::env::var("NITPICKY_HARNESS_TABS").is_ok() && i % 2 == 1 {
                let chord = |vk: u16| {
                    let k = |v: u16, f| windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
                        r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                        Anonymous: INPUT_0 { ki: windows::Win32::UI::Input::KeyboardAndMouse::KEYBDINPUT { wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(v), dwFlags: f, ..Default::default() } },
                    };
                    let d = KEYBD_EVENT_FLAGS(0);
                    unsafe { SendInput(&[k(0x11, d), k(vk, d), k(vk, KEYEVENTF_KEYUP), k(0x11, KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
                };
                chord(0x54);
                std::thread::sleep(Duration::from_millis(1500));
                println!("     (new tab: uia [{}])", focus_desc(auto));
                chord(0x57);
                std::thread::sleep(Duration::from_millis(1500));
                println!("     (back: uia [{}], focused() same as ours: {})", focus_desc(auto), match focused(ui, &Policy { never: vec![], builtin: false, ..Policy::default() }) { Focus::Field(f) => f.same_as(field).to_string(), o => format!("{o:?}") });
            }
            let busy = std::env::var("NITPICKY_HARNESS_BUSY").is_ok();
            if busy && i % 4 == 0 {
                let r = field.info.rect;
                click(r.left + r.width / 2, r.top + 150);
                std::thread::sleep(Duration::from_millis(1500));
            } else if busy && i % 4 == 1 {
                for vk in [0x58u16, 0x08] {
                    let k = |f| windows::Win32::UI::Input::KeyboardAndMouse::INPUT {
                        r#type: windows::Win32::UI::Input::KeyboardAndMouse::INPUT_KEYBOARD,
                        Anonymous: INPUT_0 { ki: windows::Win32::UI::Input::KeyboardAndMouse::KEYBDINPUT { wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk), dwFlags: f, ..Default::default() } },
                    };
                    unsafe { SendInput(&[k(KEYBD_EVENT_FLAGS(0)), k(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) };
                    std::thread::sleep(Duration::from_millis(80));
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
            // A pill click opens the panel; it is open already after the first accept while items remain.
            let before = text_of(ui, field);
            let v0 = view(auto, field, el);
            let (fg0, f32_0, uia0) = (fg(), win32_focus(), focus_desc(auto));
            let panel = window_of(pid, "nitpicky-panel").filter(|&w| visible(w));
            if panel.is_none() {
                acc = None;
                let Some(pill) = wait_win("nitpicky-pill", 60) else { println!("{i:>2} no pill"); break };
                let (x, y) = centre(pill);
                click(x, y);
            }
            let Some(panel) = wait_win("nitpicky-panel", 5) else { println!("{i:>2} the panel never opened"); continue };
            // The newest layout's first Accept (the panel resizes while the check's items arrive): the layout lines are read as
            // they come (never dropped), until one has an Accept and nothing new has come for 800 ms.
            let t = Instant::now();
            let mut quiet = Instant::now();
            while t.elapsed() < Duration::from_secs(25) && (acc.is_none() || quiet.elapsed() < Duration::from_millis(800)) {
                let Ok(l) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
                quiet = Instant::now();
                match l.split(' ').collect::<Vec<_>>()[..] {
                    ["layout"] => acc = None,
                    ["button", "accept", _, x, y] if acc.is_none() => acc = Some((x.parse().unwrap_or(0), y.parse().unwrap_or(0))),
                    _ => {}
                }
            }
            let Some((x, y)) = acc else { println!("{i:>2} the panel showed no Accept (panel {:?})", win_rect(panel)); continue };
            let (fg_pre, f32_pre, uia_pre) = (fg(), win32_focus(), focus_desc(auto));
            acc = None; // the next layout brings the next Accept
            let t0 = Instant::now();
            let clicker = std::thread::spawn(move || click(x, y));
            let mut changed = false;
            while t0.elapsed() < Duration::from_secs(3) {
                if text_of(ui, field) != before {
                    changed = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let ms = t0.elapsed().as_millis();
            let _ = clicker.join();
            let v1 = view(auto, field, el);
            let (fg1, f32_1, uia1) = (fg(), win32_focus(), focus_desc(auto));
            if changed {
                ok += 1;
                ms_all.push(ms);
            }
            let jumped = matches!((v0, v1), (Some(a), Some(b)) if a.first != b.first || a.top != b.top || a.pct != b.pct);
            println!(
                "{i:>2} {} {ms:>5} ms {}  view {:?}>{:?}\n     before click on pill/panel: fg {fg0}, {f32_0}, uia [{uia0}]\n     just before Accept click:   fg {fg_pre}, {f32_pre}, uia [{uia_pre}]\n     after:                      fg {fg1}, {f32_1}, uia [{uia1}]",
                if changed { "ok  " } else { "FAIL" },
                if jumped { "JUMP" } else { "" },
                v0.map(|v| (v.first, v.top)),
                v1.map(|v| (v.first, v.top)),
            );
            if !changed {
                // What the guards see now, as `Field::apply` would.
                let any = Policy { never: vec![], builtin: false, ..Policy::default() };
                match focused(ui, &any) {
                    Focus::Field(f) => println!("     focused() = a field; same_as(ours) = {}", f.same_as(field)),
                    other => println!("     focused() = {other:?}"),
                }
                println!("     foreground is the document's window: {}", unsafe { GetForegroundWindow() } == hwnd);
                // The alt-tab: another window in front and back.
                if let Some(&other) = windows_titled("Settings").first() {
                    let _ = other;
                }
                break;
            }
        }
        ms_all.sort();
        println!("SUMMARY app: {ok}/{n} ok, ms median {} max {}", ms_all.get(ms_all.len() / 2).copied().unwrap_or(0), ms_all.last().copied().unwrap_or(0));
    }));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = logger.join();
    let _ = child.kill();
    let _ = child.wait();
    let _ = result;
}
