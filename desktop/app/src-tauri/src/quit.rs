//! Quit: the app looks gone at once (every window hidden, the tray icon removed), and the process ends within `LIMIT` whatever is
//! running (a check, a hung app's UI Automation call, a model session on a graphics card).
//!
//! What took the time before: Tauri hid the windows and removed the tray icon only after `RunEvent::Exit`, which waited up to 5 s for the
//! checks to stop (one long check, or a UIA call into a hung app); then the process exit ran the ONNX Runtime / DirectML teardown
//! (0.2 to 1.3 s measured, one session's drop took 4.5 s). Now the windows go first, the children are killed, the checks get a short
//! grace, and the process is ended (`TerminateProcess`: nothing left to flush, nothing worth the models' own teardown).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::time::Duration;

/// The longest the process lives after the click.
pub const LIMIT: Duration = Duration::from_secs(2);
/// How long a settings write that has begun is waited for before the process ends (a write is a few ms; this is for a disk that stalls).
pub const FLUSH: Duration = Duration::from_millis(1000);

static QUITTING: AtomicBool = AtomicBool::new(false);

/// Whether the app is quitting: nothing is shown from now on (windows.rs `show_window`, popup.rs `open`, tray.rs `show`).
pub fn quitting() -> bool {
    QUITTING.load(SeqCst)
}

/// The speed test's child process while it runs, else 0: it is the app's own exe, outside the Job Object, so quitting kills it.
static SPEED_CHILD: AtomicU32 = AtomicU32::new(0);

/// `pid` is the speed test's child until this is dropped.
pub struct Tracked;

pub fn track(pid: u32) -> Tracked {
    SPEED_CHILD.store(pid, SeqCst);
    Tracked
}

impl Drop for Tracked {
    fn drop(&mut self) {
        SPEED_CHILD.store(0, SeqCst);
    }
}

/// Runs `stop` on a thread of its own and calls `exit` when it has returned, or after `limit` if it hasn't (a stuck call can't hold the quit).
pub fn finish(limit: Duration, stop: impl FnOnce() + Send + 'static, exit: impl FnOnce()) {
    let (done, stopped) = channel();
    std::thread::spawn(move || {
        stop();
        let _ = done.send(());
    });
    let _ = stopped.recv_timeout(limit);
    exit();
}

/// Closing setup and quitting with it still open both complete first run. Never overwrite a saved file.
pub fn save_welcome(app: &tauri::AppHandle, path: &std::path::Path) {
    use tauri::Manager;
    if path.exists() { return; }
    let saved = match app.try_state::<crate::state::App>() {
        Some(state) => state.save_if_missing(path),
        None => crate::settings::save(path, &crate::settings::Settings::default()),
    };
    if let Err(e) = saved { eprintln!("{e}"); }
}

/// The quit itself, off the main thread: the writer's settings written, the speed test's child killed, then the app's own stop (the
/// model server and its children, the checks).
fn stop_all(app: &tauri::AppHandle, welcome: bool) {
    use tauri::Manager;
    if welcome {
        if let Some(file) = app.try_state::<crate::commands::SettingsFile>() {
            save_welcome(app, &file.0);
        }
    }
    crate::settings::flush(FLUSH);
    kill_speed_child();
    if let Some(state) = app.try_state::<crate::state::App>() {
        state.quit();
    }
}

/// Ends this process now: no destructors, no library teardown. The Job Object takes whatever is left of llama-server.
fn terminate() {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0); // not reached
}

fn kill_speed_child() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let pid = SPEED_CHILD.swap(0, SeqCst);
    if pid != 0 {
        if let Ok(h) = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) } {
            unsafe {
                let _ = TerminateProcess(h, 0);
                let _ = CloseHandle(h);
            }
        }
    }
}

/// The Quit command (on a worker): the windows and the tray icon go now, the rest follows on a thread and ends the process within `LIMIT`.
pub fn begin(app: &tauri::AppHandle) {
    if QUITTING.swap(true, SeqCst) {
        return;
    }
    // Late updates from the checks draw nothing more, and nothing can show a window again (`quitting`).
    if let Some(state) = tauri::Manager::try_state::<crate::state::App>(app) {
        state.hush();
    }
    // The floating windows are shown through ShowWindow, never tao's visible flag (windows.rs), so tao's own hide (in cleanup_before_exit)
    // would find nothing to change: ask their owning UI thread to hide them without waiting.
    for (_, win) in tauri::Manager::webview_windows(app) {
        if let Ok(h) = win.hwnd() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::ShowWindowAsync(windows::Win32::Foundation::HWND(h.0), windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
        }
    }
    let welcome = tauri::Manager::get_webview_window(app, "welcome").is_some();
    app.cleanup_before_exit(); // removes the tray icon (and hides the windows tao knows are shown)
    let app = app.clone();
    std::thread::spawn(move || finish(LIMIT, move || stop_all(&app, welcome), terminate));
}

/// Tauri is exiting by itself (Windows shutting down): the same stop, waited for here, then the process ends.
pub fn on_exit(app: &tauri::AppHandle) {
    QUITTING.store(true, SeqCst);
    let welcome = tauri::Manager::get_webview_window(app, "welcome").is_some();
    let app = app.clone();
    finish(LIMIT, move || stop_all(&app, welcome), terminate);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::Instant;

    #[test]
    fn quit_accounts_for_an_open_welcome_before_the_final_flush() {
        let src = include_str!("quit.rs").split("#[cfg(test)]").next().unwrap();
        let stop = src.split("fn stop_all").nth(1).unwrap().split("fn terminate").next().unwrap();
        assert!(stop.split("settings::flush").next().unwrap().contains("save_welcome"));
        let main = include_str!("main.rs");
        let closed = main.split("tauri::WindowEvent::Destroyed").nth(1).unwrap();
        assert!(closed.split("std::thread::spawn").next().unwrap().contains("settings::writing()"));
    }

    /// A stop that never returns (a UIA call into a hung app, a check that never ends) must not hold the exit past the limit.
    #[test]
    fn exit_is_called_within_the_limit_when_the_stop_blocks_forever() {
        let exited = Arc::new(AtomicBool::new(false));
        let seen = exited.clone();
        let t = Instant::now();
        finish(Duration::from_millis(300), || std::thread::sleep(Duration::from_secs(3600)), move || seen.store(true, SeqCst));
        assert!(exited.load(SeqCst), "exit wasn't called");
        assert!(t.elapsed() >= Duration::from_millis(300) && t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    }

    /// And a stop that returns lets it go at once, not at the limit.
    #[test]
    fn exit_is_called_at_once_when_the_stop_returns() {
        let t = Instant::now();
        finish(Duration::from_secs(30), || {}, || {});
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
        let t = Instant::now();
        finish(Duration::from_secs(30), || panic!("the stop failed"), || {});
        assert!(t.elapsed() < Duration::from_secs(1), "a stop that panics holds the exit for {:?}", t.elapsed());
    }

    /// The speed test's child is killed by quit while it runs; one that has ended (its pid may be anyone's now) is left alone.
    #[test]
    fn quit_kills_the_speed_test_child_while_it_runs_and_only_then() {
        let mut child = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let tracked = track(child.id());
        kill_speed_child();
        let t = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(t.elapsed() < Duration::from_secs(3), "the child is still running");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(tracked);
        let mut other = std::process::Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        drop(track(other.id())); // ended: not tracked any more
        kill_speed_child();
        std::thread::sleep(Duration::from_millis(200));
        assert!(other.try_wait().unwrap().is_none(), "a process that isn't the speed test's child was killed");
        let _ = other.kill();
    }
}
