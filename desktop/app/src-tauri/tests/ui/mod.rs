//! The app's UI-test helpers, on top of plan 3's (`common`, path-included by each test file before this one).
#![allow(dead_code)]

use super::common;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, POINT};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MOUSE_EVENT_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowThreadProcessId, SetCursorPos, GUITHREADINFO, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

/// True (with the SKIPPED line) when the foreground window belongs to LockApp.exe.
pub fn screen_locked() -> bool {
    let pid = common::pid_of(unsafe { GetForegroundWindow() });
    let mut buf = [0u16; 512];
    let mut n = buf.len() as u32;
    let name = unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return false;
        }
        String::from_utf16_lossy(&buf[..n as usize])
    };
    let locked = name.to_lowercase().ends_with("\\lockapp.exe");
    if locked {
        println!("SKIPPED: the screen is locked");
    }
    locked
}

/// One app at a time in a test binary: two would fight over the shortcuts and the fixture's pill. Take a `Fixture` first (the
/// screen lock), then this.
static ONE_APP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The app process, killed on drop, and its stdout lines. `--test-run`: beside the writer's own app (no single-instance hand-off).
pub struct App {
    pub child: Child,
    pub lines: mpsc::Receiver<String>,
    _one: std::sync::MutexGuard<'static, ()>,
}

impl App {
    pub fn start(args: &[&str]) -> App {
        let one = ONE_APP.lock().unwrap_or_else(|e| e.into_inner());
        let mut child = Command::new(env!("CARGO_BIN_EXE_nitpicky-app")).args(args).args(["--port", "0", "--test-run"]).stdout(Stdio::piped()).spawn().expect("start the app");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        App { child, lines, _one: one }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A left click at (x, y), physical pixels: move, down and up in one SendInput batch (a mouse moved by
/// hand can't land between them); the cursor goes back where it was.
pub fn click(x: i32, y: i32) {
    click_held(x, y, Duration::ZERO);
}

/// `click` with the button held for `hold` (a press by hand takes some 60-100 ms); zero: one batch.
pub fn click_held(x: i32, y: i32, hold: Duration) {
    let mut was = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut was);
        let metric = |m| GetSystemMetrics(m);
        let (vx, vy, vw, vh) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN), metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN));
        let (dx, dy) = ((x - vx) * 65535 / (vw - 1), (y - vy) * 65535 / (vh - 1));
        let at = |flags: MOUSE_EVENT_FLAGS| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, ..Default::default() } },
        };
        let inputs = [at(MOUSE_EVENT_FLAGS(0)), at(MOUSEEVENTF_LEFTDOWN), at(MOUSEEVENTF_LEFTUP)];
        let size = size_of::<INPUT>() as i32;
        if hold.is_zero() {
            assert_eq!(SendInput(&inputs, size), 3);
        } else {
            assert_eq!(SendInput(&inputs[..2], size), 2);
            std::thread::sleep(hold);
            assert_eq!(SendInput(&inputs[2..], size), 1);
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    let _ = unsafe { SetCursorPos(was.x, was.y) };
}

/// The foreground window, named for a failure message.
pub fn front() -> String {
    let w = unsafe { GetForegroundWindow() };
    format!("{w:?} {:?} (pid {})", common::title_of(w), common::pid_of(w))
}

pub fn focused_control(hwnd: HWND) -> HWND {
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut gui);
    }
    gui.hwndFocus
}

/// The app's window titled `title` (nitpicky-pill, nitpicky-panel) in process `pid`, once one exists.
pub fn window_of(pid: u32, title: PCWSTR) -> Option<HWND> {
    let mut after = None;
    while let Ok(w) = unsafe { FindWindowExW(None, after, None, title) } {
        if common::pid_of(w) == pid {
            return Some(w);
        }
        after = Some(w);
    }
    None
}

/// A settings file for one test (this grammar folder, no model folder so no server), deleted on drop (a failed test included).
pub struct TestSettings(std::path::PathBuf);

impl TestSettings {
    pub fn new(name: &str, grammar: &std::path::Path) -> TestSettings {
        let path = std::env::temp_dir().join(format!("nitpicky-app-{name}-{}.json", std::process::id()));
        let no_models = std::env::temp_dir().join("nitpicky-no-such-models");
        std::fs::write(&path, serde_json::json!({ "grammar_dir": grammar, "model_dir": no_models }).to_string()).unwrap();
        TestSettings(path)
    }

    pub fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TestSettings {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
