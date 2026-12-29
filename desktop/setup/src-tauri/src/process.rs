//! Finding and closing the running app (installer.nsi's CheckIfAppIsRunning), by the exe's full path, so another copy of the same
//! program name elsewhere (a build under test) is never touched.

use std::path::Path;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowW, GetWindowThreadProcessId, PostMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_CLOSE};

fn same_file(a: &str, b: &Path) -> bool {
    let b = b.to_string_lossy();
    a.eq_ignore_ascii_case(&b)
}

/// The ids of the processes running exactly `exe`.
pub fn running(exe: &Path) -> Vec<u32> {
    let Some(file) = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return vec![] };
    let mut found = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase() == file {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() && same_file(&String::from_utf16_lossy(&buf[..len as usize]), exe) {
                        found.push(entry.th32ProcessID);
                    }
                    let _ = CloseHandle(h);
                }
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

unsafe extern "system" fn close_window(hwnd: HWND, pid: LPARAM) -> BOOL {
    let mut owner = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut owner));
    if owner as isize == pid.0 {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default());
    }
    BOOL(1)
}

fn wait_exit(h: HANDLE, how_long: Duration) -> bool {
    unsafe { WaitForSingleObject(h, how_long.as_millis() as u32) == WAIT_OBJECT_0 }
}

/// Closes every process running `exe`: its windows are asked to close first (a minute for the app to quit by itself: `grace`), and
/// what is still there after that is ended. True when none is left.
pub fn close(exe: &Path, grace: Duration) -> bool {
    let pids = running(exe);
    for pid in &pids {
        unsafe {
            let _ = EnumWindows(Some(close_window), LPARAM(*pid as isize));
        }
    }
    let until = Instant::now() + grace;
    for pid in pids {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) else { continue };
            if !wait_exit(h, until.saturating_duration_since(Instant::now())) {
                let _ = TerminateProcess(h, 0);
                wait_exit(h, Duration::from_secs(5));
            }
            let _ = CloseHandle(h);
        }
    }
    running(exe).is_empty()
}

/// Holds the setup's named mutex; the name is gone when this is dropped (or the process ends).
pub struct OnlyOne(HANDLE);
impl Drop for OnlyOne {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Takes the mutex `Local\nitpicky-setup-<product key>` (so two setup windows never share `.setup-old` names or journals); None when
/// another process holds it. Per product key, so a test product has its own.
pub fn only_one(product_key: &str) -> Option<OnlyOne> {
    let name = format!(r"Local\nitpicky-setup-{}", product_key.replace('\\', "-"));
    unsafe {
        let h = CreateMutexW(None, false, &HSTRING::from(name)).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(OnlyOne(h))
    }
}

/// Brings the first setup window forward (found by its title).
pub fn focus_setup_window() {
    unsafe {
        if let Ok(w) = FindWindowW(None, w!("Nitpicky Setup")) {
            if !w.is_invalid() {
                let _ = ShowWindow(w, SW_RESTORE);
                let _ = SetForegroundWindow(w);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn a_second_setup_of_the_same_product_is_refused_until_the_first_ends() {
        let key = format!(r"Software\NitpickyTest\only-one-{}", std::process::id());
        let first = only_one(&key).expect("the first one runs");
        assert!(only_one(&key).is_none(), "the second doesn't");
        assert!(only_one(&format!("{key}2")).is_some(), "another product's setup is independent");
        drop(first);
        assert!(only_one(&key).is_some(), "free again");
    }

    #[test]
    fn a_running_copy_is_found_by_its_path_and_closed_and_another_copy_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("nitpicky-setup-proc-{}", std::process::id()));
        let (a, b) = (dir.join("a").join("nitpicky-test-app.exe"), dir.join("b").join("nitpicky-test-app.exe"));
        for p in [&a, &b] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::copy(r"C:\Windows\System32\ping.exe", p).unwrap();
        }
        let spawn = |p: &Path| Command::new(p).args(["-t", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        let (mut ra, mut rb) = (spawn(&a), spawn(&b));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(running(&a), vec![ra.id()]);
        assert_eq!(running(&b), vec![rb.id()]);
        assert!(running(&dir.join("c").join("nitpicky-test-app.exe")).is_empty());

        assert!(close(&a, Duration::from_millis(500)));
        assert!(ra.try_wait().unwrap().is_some(), "a was ended");
        assert!(rb.try_wait().unwrap().is_none(), "b, the other copy, still runs");
        assert!(close(&a, Duration::from_millis(100)), "nothing to close is fine");
        rb.kill().unwrap();
        let _ = rb.wait();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
