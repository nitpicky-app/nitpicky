//! Test helpers: the fixture window (examples/fixture.rs) and the UI-test switch.
#![allow(dead_code)]

use nitpicky_engine::edits::Suggestion;
use nitpicky_win::field::{focused, Field, Focus, Read, Rect, Ui};
use nitpicky_win::policy::Policy;
use nitpicky_win::session::Update;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{mpsc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetGUIThreadInfo, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE, GetWindowRect, GetWindowThreadProcessId, SendMessageW, GUITHREADINFO, WM_GETTEXT,
    WM_GETTEXTLENGTH, WM_SETTEXT,
};

/// True when NITPICKY_TEST_UI=1; otherwise prints the SKIPPED line.
pub fn ui_tests_on() -> bool {
    let on = std::env::var("NITPICKY_TEST_UI").is_ok_and(|v| v == "1");
    if !on {
        println!("SKIPPED (set NITPICKY_TEST_UI=1)");
    }
    on
}

pub fn no_policy() -> Policy {
    Policy { never: vec![], builtin: true, ..Policy::default() }
}

/// One fixture on screen at a time: the tests fight over the foreground otherwise.
pub static SCREEN: Mutex<()> = Mutex::new(());

fn fixture_exe() -> &'static PathBuf {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let out = Command::new(env!("CARGO"))
            .args(["build", "--release", "-p", "nitpicky-win", "--example", "fixture", "--message-format=json"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stderr(Stdio::inherit())
            .output()
            .expect("cargo build --example fixture");
        assert!(out.status.success(), "building the fixture failed");
        // The compiler-artifact message for the example names the exe.
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find(|m| m["target"]["name"] == "fixture" && m["executable"].is_string())
            .map(|m| PathBuf::from(m["executable"].as_str().unwrap()))
            .expect("cargo did not report the fixture exe")
    })
}

pub struct Fixture {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    pub hwnd: HWND,
    pub control: HWND,
    _screen: Option<MutexGuard<'static, ()>>,
}

impl Fixture {
    /// Opens the fixture (`edit`, `rich` or `password`) holding `text`; returns once it is
    /// the foreground window (10 s limit).
    pub fn start(kind: &str, text: &str) -> Fixture {
        let screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        Fixture::open(kind, text, Some(screen))
    }

    /// A second fixture in front of one this test already holds (`start` would deadlock on the screen lock).
    pub fn start_another(kind: &str, text: &str) -> Fixture {
        Fixture::open(kind, text, None)
    }

    fn open(kind: &str, text: &str, screen: Option<MutexGuard<'static, ()>>) -> Fixture {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let file = std::env::temp_dir().join(format!("nitpicky-fixture-{}-{kind}.txt", std::process::id()));
        std::fs::write(&file, text).unwrap();
        let mut child = Command::new(fixture_exe())
            .arg(kind)
            .arg(&file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn the fixture");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let start = Instant::now();
        let limit = Duration::from_secs(10);
        let line = rx.recv_timeout(limit).expect("fixture never printed ready");
        let _ = std::fs::remove_file(&file);
        let parts: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(parts.first(), Some(&"ready"), "fixture said {line:?}");
        let hwnd = HWND(parts[1].parse::<isize>().unwrap() as *mut _);
        let control = HWND(parts[2].parse::<isize>().unwrap() as *mut _);
        let f = Fixture { child, stdin, lines: rx, hwnd, control, _screen: screen };
        // Foreground, and keyboard focus already inside the control (activation is asynchronous:
        // the window can be foreground a moment before WM_SETFOCUS hands focus to the control).
        let focused_control = || unsafe {
            let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut gui).is_ok() && gui.hwndFocus == control
        };
        while unsafe { GetForegroundWindow() } != hwnd || !focused_control() {
            assert!(start.elapsed() < limit, "the fixture never became the focused foreground window");
            std::thread::sleep(Duration::from_millis(50));
        }
        f
    }

    /// The control's text through WM_GETTEXT: the ground truth, independent of UI Automation.
    pub fn text(&self) -> String {
        unsafe {
            let n = SendMessageW(self.control, WM_GETTEXTLENGTH, None, None).0 as usize;
            let mut buf = vec![0u16; n + 1];
            let got = SendMessageW(self.control, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
            String::from_utf16_lossy(&buf[..got])
        }
    }

    /// Presses Delete in the fixture if it is the foreground window.
    pub fn press_delete(&self) {
        self.press(windows::Win32::UI::Input::KeyboardAndMouse::VK_DELETE);
    }

    /// Presses `vk` in the fixture if it is the foreground window.
    pub fn press(&self, vk: VIRTUAL_KEY) {
        self.press_held(vk, Duration::ZERO);
    }

    /// `press`, held down for `hold` (zero: one batch).
    pub fn press_held(&self, vk: VIRTUAL_KEY, hold: Duration) {
        let ext = if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_DELETE {
            windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_EXTENDEDKEY
        } else {
            Default::default()
        };
        let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        let inputs = [key(ext), key(ext | KEYEVENTF_KEYUP)];
        assert_eq!(unsafe { GetForegroundWindow() }, self.hwnd, "the fixture isn't in front: pressing nothing");
        let size = size_of::<INPUT>() as i32;
        if hold.is_zero() {
            assert_eq!(unsafe { SendInput(&inputs, size) }, 2);
        } else {
            assert_eq!(unsafe { SendInput(&inputs[..1], size) }, 1);
            std::thread::sleep(hold);
            assert_eq!(unsafe { SendInput(&inputs[1..], size) }, 1);
        }
    }

    /// Types `text` into the fixture (one SendInput batch) if it is the foreground window.
    pub fn type_text(&self, text: &str) {
        let none = VIRTUAL_KEY(0);
        let key = |u: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: none, wScan: u, dwFlags: if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE }, time: 0, dwExtraInfo: 0 } },
        };
        let inputs: Vec<INPUT> = text.encode_utf16().flat_map(|u| [key(u, false), key(u, true)]).collect();
        assert_eq!(unsafe { GetForegroundWindow() }, self.hwnd, "the fixture isn't in front: typing nothing");
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize;
        assert_eq!(sent, inputs.len());
    }

    /// The control's selection (EM_GETSEL's packed return value: texts under 65,536 characters).
    pub fn selection(&self) -> (usize, usize) {
        let r = unsafe { SendMessageW(self.control, 0x00B0, None, None) }.0 as usize; // EM_GETSEL
        (r & 0xFFFF, (r >> 16) & 0xFFFF)
    }

    /// Replaces the control's text behind UI Automation's back (WM_SETTEXT).
    pub fn set_text(&self, text: &str) {
        let h = HSTRING::from(text);
        unsafe { SendMessageW(self.control, WM_SETTEXT, None, Some(LPARAM(h.as_ptr() as isize))) };
    }

    /// The fixture window's rectangle (GetWindowRect), physical pixels.
    pub fn window_rect(&self) -> Rect {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r).unwrap() };
        Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top }
    }

    /// Sends one command and waits (10 s limit) for the fixture's `ok`.
    pub fn send(&self, line: &str) {
        let mut stdin = &self.stdin;
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        let reply = self.lines.recv_timeout(Duration::from_secs(10)).expect("fixture never answered");
        assert_eq!(reply, "ok", "fixture answered {reply:?} to {line:?}");
    }
}

/// The fixture's field and a fresh read of it.
pub fn focused_read(_f: &Fixture) -> (Ui, Field, Read) {
    let ui = Ui::new().unwrap();
    let focus = focused(&ui, &no_policy());
    let Focus::Field(field) = focus else { panic!("no field: {focus:?}") };
    let read = field.read(&ui).unwrap();
    (ui, field, read)
}

/// A grammar folder for `run::start`, linked from data/onnx/browser2-heads (the int8 model:
/// a quick load), as `engine/tests/server.rs`'s `checker()` does. None (with a SKIPPED line) when it isn't there.
pub fn grammar_folder(name: &str) -> Option<PathBuf> {
    // The repo's data/ is two folders up from desktop/win and three from desktop/app/src-tauri (which path-includes this file).
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).ancestors().find(|a| a.join("data/onnx").is_dir()).map_or_else(|| PathBuf::from("data"), |a| a.join("data"));
    let dir = root.join("onnx/browser2-heads");
    if !dir.join("model.int8-heads.onnx").exists() {
        println!("SKIP: {} missing", dir.display());
        return None;
    }
    remove_old_grammar_folders();
    let tmp = std::env::temp_dir().join(format!("nitpicky-run-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"), ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
        std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
    }
    Some(tmp)
}

/// The grammar folders older test runs left in Temp (`nitpicky-run-<name>-<pid>`, each a copy or hard links of the model):
/// removed, except this run's and those of a test still running (its pid alive).
fn remove_old_grammar_folders() {
    let Ok(out) = Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output() else { return };
    let alive: std::collections::HashSet<u32> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.split(',').nth(1)?.trim_matches('"').parse().ok()).collect();
    if alive.is_empty() {
        return; // tasklist said nothing usable: keep everything
    }
    for old in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("nitpicky-run-").and_then(|n| n.rsplit('-').next()?.parse::<u32>().ok()) else { continue };
        if pid != std::process::id() && !alive.contains(&pid) {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
}

/// The first update `pred` accepts within `limit`; the ones before it are dropped.
pub fn wait_for(updates: &mpsc::Receiver<Update>, limit: Duration, pred: impl Fn(&Update) -> bool) -> Option<Update> {
    let end = Instant::now() + limit;
    loop {
        let u = updates.recv_timeout(end.checked_duration_since(Instant::now())?).ok()?;
        if pred(&u) {
            return Some(u);
        }
    }
}

/// Some(()) once `done` holds (polled every 50 ms), None after `limit`.
pub fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> Option<()> {
    let t = Instant::now();
    while !done() {
        if t.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Some(())
}

/// `text` with characters `start..end` replaced.
pub fn splice(text: &str, start: usize, end: usize, replacement: &str) -> String {
    let before: String = text.chars().take(start).collect();
    let after: String = text.chars().skip(end).collect();
    format!("{before}{replacement}{after}")
}

/// A suggestion replacing the first occurrence of `original` in `text`.
pub fn sugg(text: &str, original: &str, replacement: &str) -> Suggestion {
    let b = text.find(original).expect("the original words are in the text");
    let start = text[..b].chars().count();
    Suggestion { start, end: start + original.chars().count(), replacement: replacement.into(), reason: String::new(), kind: None, rule: None }
}

/// `text` (a `Read.text`) with `s` applied, line breaks as `Fixture::text` (WM_GETTEXT) gives
/// them: "\r\n" for both controls, where RichEdit's UI Automation text has a bare "\r".
pub fn f_expected(text: &str, s: &Suggestion) -> String {
    let before: String = text.chars().take(s.start).collect();
    let after: String = text.chars().skip(s.end).collect();
    format!("{before}{}{after}", s.replacement).replace("\r\n", "\r").replace('\r', "\r\n")
}

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
pub const EXCLUSIONS: [&str; 3] = ["ExcludeClipboardContentFromMonitorProcessing", "CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"];

fn format_id(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

/// Opens the clipboard (2 s of retries) for a message-only owner window and closes it after
/// `f`. (With no owner, SetClipboardData fails after EmptyClipboard.)
/// Call it while holding a `Fixture`: the screen lock also keeps the tests off each other's clipboard.
fn with_clipboard<T>(f: impl FnOnce() -> T) -> T {
    let owner = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
    let t = Instant::now();
    while unsafe { OpenClipboard(Some(owner)) }.is_err() {
        assert!(t.elapsed() < Duration::from_secs(2), "the clipboard stayed busy");
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = f();
    unsafe {
        CloseClipboard().unwrap();
        DestroyWindow(owner).unwrap();
    }
    out
}

/// Writes `formats` as the clipboard's whole contents (the clipboard must be open).
unsafe fn put_all(formats: &[(u32, Vec<u8>)]) {
    unsafe {
        EmptyClipboard().unwrap();
        for (f, bytes) in formats {
            let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            let p = GlobalLock(g) as *mut u8;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(g);
            let _ = SetClipboardData(*f, Some(HANDLE(g.0)));
        }
    }
}

/// Memory-backed formats (standard < 0x80 and registered) not in `skip`, sorted by format.
/// BITMAP, METAFILEPICT, PALETTE and ENHMETAFILE hold GDI handles, not bytes: always skipped;
/// so is a format that can't be read or has no bytes.
fn read_formats(skip: &[u32]) -> Vec<(u32, Vec<u8>)> {
    let mut out = with_clipboard(|| {
        let mut out = vec![];
        let mut f = 0;
        loop {
            f = unsafe { EnumClipboardFormats(f) };
            if f == 0 {
                break;
            }
            if skip.contains(&f) || [2, 3, 9, 14].contains(&f) || (0x80..0xC000).contains(&f) {
                continue;
            }
            unsafe {
                let Ok(h) = GetClipboardData(f) else { continue };
                let g = HGLOBAL(h.0);
                let n = GlobalSize(g);
                let p = GlobalLock(g) as *const u8;
                if n > 0 && !p.is_null() {
                    out.push((f, std::slice::from_raw_parts(p, n).to_vec()));
                    let _ = GlobalUnlock(g);
                }
            }
        }
        out
    });
    out.sort();
    out
}

/// The user's clipboard as it was before a test; written back on drop.
pub struct OwnerClipboard(Vec<(u32, Vec<u8>)>);

impl Drop for OwnerClipboard {
    fn drop(&mut self) {
        with_clipboard(|| unsafe { put_all(&self.0) });
    }
}

/// Saves the user's clipboard, then puts "writer's text" (UNICODETEXT), an "HTML Format", a
/// private registered format and a file list (HDROP) on it. Returns what
/// `read_clipboard_ignoring_exclusions` sees, and the guard that puts the user's back.
pub fn set_test_clipboard() -> (Vec<(u32, Vec<u8>)>, OwnerClipboard) {
    let owner = OwnerClipboard(read_formats(&[]));
    let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let html = b"Version:0.9\r\nStartHTML:-1\r\nEndHTML:-1\r\nStartFragment:0\r\nEndFragment:0\r\n<b>writer's</b> text\0".to_vec();
    // DROPFILES { pFiles: 20, pt: (0, 0), fNC: 0, fWide: 1 }, then one path, double-NUL ended.
    let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    drop.extend(wide("C:\\nitpicky-test.txt\0\0"));
    // A 2x2 24-bit image: BITMAPINFOHEADER (40 bytes), then two rows of 6 bytes padded to 8.
    let mut dib: Vec<u8> = [40u32, 2, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
    dib.extend([1u16, 24].iter().flat_map(|v| v.to_le_bytes()));
    dib.extend([0u32, 16, 0, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
    dib.extend((0..16u8).map(|i| i * 13));
    let formats = [
        (CF_UNICODETEXT, wide("writer's text\0")),
        (CF_DIB, dib),
        (format_id("HTML Format"), html),
        (format_id("nitpicky-test"), vec![1, 2, 3, 0, 255, 7]),
        (CF_HDROP, drop),
    ];
    with_clipboard(|| unsafe { put_all(&formats) });
    (read_clipboard_ignoring_exclusions(), owner)
}

/// Empties the clipboard (the user's is put back by the returned guard).
pub fn clear_test_clipboard() -> OwnerClipboard {
    let owner = OwnerClipboard(read_formats(&[]));
    with_clipboard(|| unsafe { EmptyClipboard().unwrap() });
    owner
}

/// How many formats the clipboard holds now (0: empty).
pub fn clipboard_format_count() -> i32 {
    unsafe { windows::Win32::System::DataExchange::CountClipboardFormats() }
}

/// Every memory-backed format's bytes, sorted by format, minus the three exclusion formats.
pub fn read_clipboard_ignoring_exclusions() -> Vec<(u32, Vec<u8>)> {
    read_formats(&EXCLUSIONS.map(format_id))
}

pub fn clipboard_has(name: &str) -> bool {
    unsafe { IsClipboardFormatAvailable(format_id(name)) }.is_ok()
}

pub fn inside(outer: &Rect, inner: &Rect) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.left + inner.width <= outer.left + outer.width
        && inner.top + inner.height <= outer.top + outer.height
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "quit");
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(2) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Office tests (word.rs, powerpoint.rs).

/// True when NITPICKY_TEST_OFFICE=1; otherwise prints the SKIPPED line.
pub fn office_on() -> bool {
    let on = std::env::var("NITPICKY_TEST_OFFICE").is_ok_and(|v| v == "1");
    if !on {
        println!("SKIPPED (set NITPICKY_TEST_OFFICE=1)");
    }
    on
}

/// The pids of every running `image` (e.g. "winword.exe"); empty if tasklist fails (never panics: Drop uses it).
pub fn pids(image: &str) -> Vec<u32> {
    let Ok(out) = Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {image}"), "/FO", "CSV", "/NH"]).output() else { return vec![] };
    // "WINWORD.EXE","1234",...; with none running, an INFO line without quotes.
    let head = format!("\"{image}\"");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.to_lowercase().starts_with(&head))
        .filter_map(|l| l.split(',').nth(1)?.trim_matches('"').parse().ok())
        .collect()
}

/// After a Quit: waits up to 15 s for `ours` to exit, then kills those still running.
pub fn wait_or_kill(image: &str, ours: &[u32]) {
    let t = Instant::now();
    while ours.iter().any(|p| pids(image).contains(p)) && t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(250));
    }
    for p in pids(image).into_iter().filter(|p| ours.contains(p)) {
        println!("{image} {p} still running after Quit: killing it");
        let _ = Command::new("taskkill").args(["/F", "/PID", &p.to_string()]).output();
    }
}

pub fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

pub fn obj(v: Result<nitpicky_win::com::Value, String>) -> nitpicky_win::com::Object {
    v.and_then(nitpicky_win::com::Value::obj).unwrap()
}

/// Asks for `hwnd` in front; as chromium.rs, an unassigned key (0x97) first lifts the foreground lock.
pub fn bring_to_front(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS};
    unsafe {
        keybd_event(0x97, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(0x97, 0, KEYEVENTF_KEYUP, 0);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
    }
}

pub fn window_rect(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).unwrap() };
    Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top }
}
