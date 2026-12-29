//! Match the app: the background read around Notepad's text box is the Windows app theme's light or dark (UI test: NITPICKY_TEST_UI=1).
//! It opens its own Notepad window (empty, so no text is under the sample points), and closes only that window (WM_CLOSE to its handle:
//! a Notepad already open, and its tabs, are never touched).

mod common;

use nitpicky_win::field::{focused, Focus, Ui};
use nitpicky_win::policy::Policy;
use nitpicky_win::theme::{sample_dark, system_dark};
use std::process::Command;
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, IsWindowVisible, PostMessageW, WM_CLOSE};

/// Every visible top-level Notepad window.
fn notepads() -> Vec<isize> {
    unsafe extern "system" fn each(h: HWND, all: LPARAM) -> BOOL {
        let mut class = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut class) } as usize;
        if String::from_utf16_lossy(&class[..n]) == "Notepad" && unsafe { IsWindowVisible(h).as_bool() } {
            unsafe { &mut *(all.0 as *mut Vec<isize>) }.push(h.0 as isize);
        }
        true.into()
    }
    let mut found = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut Vec<isize> as isize)) };
    found
}

#[test]
fn the_background_around_notepads_box_is_the_windows_app_theme() {
    if !common::ui_tests_on() {
        return;
    }
    let before = notepads();
    Command::new("notepad.exe").spawn().expect("notepad.exe didn't start");
    let mut ours = None;
    common::wait_until(Duration::from_secs(20), || {
        ours = notepads().into_iter().find(|h| !before.contains(h));
        ours.is_some()
    })
    .expect("no new Notepad window within 20 s");
    let hwnd = HWND(ours.unwrap() as *mut _);
    let ui = Ui::new().unwrap();
    let policy = Policy { never: vec![], builtin: true, ..Policy::default() };
    let mut sampled = None;
    let found = common::wait_until(Duration::from_secs(20), || {
        common::bring_to_front(hwnd);
        if let Focus::Field(f) = focused(&ui, &policy) {
            if f.info.app == "notepad.exe" && common::pid_of(hwnd) != 0 && f.info.rect.width > 100 && inside_window(hwnd, f.info.rect) {
                sampled = sample_dark(f.info.rect, &[]);
                return sampled.is_some();
            }
        }
        false
    });
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).ok() };
    found.expect("our Notepad's box wasn't read within 20 s");
    println!("system app theme dark: {}, sampled dark: {:?}", system_dark(), sampled);
    assert_eq!(sampled, Some(system_dark()), "Notepad's background should read as the Windows app theme");
}

/// The box is inside our window (not the writer's own Notepad's).
fn inside_window(hwnd: HWND, r: nitpicky_win::field::Rect) -> bool {
    let w = common::window_rect(hwnd);
    r.left >= w.left - 16 && r.top >= w.top - 16 && r.left + r.width <= w.left + w.width + 16 && r.top + r.height <= w.top + w.height + 16
}
