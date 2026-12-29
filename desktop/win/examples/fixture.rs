//! Test fixture for the UI tests (tests/common/mod.rs):
//! `fixture <edit|rich|notepad|password> <text-file>` opens a window titled `nitpicky-fixture <pid>`
//! with one text control holding the file's text, caret at the end, and prints
//! `ready <hwnd> <control-hwnd>` (`notepad`: Windows 11 Notepad's RichEditD2DPT, from a copy of
//! its packaged riched20.dll). Commands on stdin, one per line, each answered `ok`: `langopts <n>`
//! (RichEdit: OR into EM_SETLANGOPTIONS),
//! `hang <ms>`, `hold-clipboard <ms>` (answers `error: ...` if it can't open the clipboard),
//! `hold-clipboard-on-change <ms>` (the next text change, such as a paste, grabs the clipboard for
//! that long: EDIT only, RichEdit sends no EN_CHANGE by default), `caret <n>`, `select <a> <b>`, `readonly <0|1>`, `button` (a Send button in a 40 px strip under the text
//! control, which shrinks to make room), `quit`.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::time::Duration;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, SetFocus, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::*;

const EM_SETSEL: u32 = 0x00B1;
const EM_SETREADONLY: u32 = 0x00CF; // EDIT; RichEdit has the same message
const EM_LIMITTEXT: u32 = 0x00C5; // EDIT: wParam 0 = no limit
const EM_EXLIMITTEXT: u32 = 0x0435; // RichEdit: the default limit is 32,767 characters
const CMD_HANG: u32 = WM_APP + 1;
const CMD_BUTTON: u32 = WM_APP + 2;

static CONTROL: AtomicIsize = AtomicIsize::new(0);
/// `hold-clipboard-on-change`'s milliseconds (0: off).
static HOLD_ON_CHANGE: AtomicUsize = AtomicUsize::new(0);

/// Opens the clipboard on another thread (2 s of retries: clipboard history may have it a moment)
/// and keeps it `ms`; true once it is held.
fn hold_clipboard(ms: u64) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let t = std::time::Instant::now();
        let mut held = OpenClipboard(None).is_ok();
        while !held && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
            held = OpenClipboard(None).is_ok();
        }
        let _ = tx.send(held);
        if held {
            std::thread::sleep(Duration::from_millis(ms));
            let _ = CloseClipboard();
        }
    });
    rx.recv().unwrap_or(false)
}

/// A temporary copy of Notepad's packaged riched20.dll (and msptls.dll next to it): WindowsApps
/// can't be listed (Appx says where it is) and its files can be read but not loaded from there.
fn notepad_richedit() -> Option<String> {
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "(Get-AppxPackage Microsoft.WindowsNotepad).InstallLocation"])
        .output()
        .ok()?;
    let dir = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()).join("Notepad");
    // A loaded DLL can't be deleted: earlier fixtures' copies go now (a running one's stays).
    for old in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if old.file_name().to_string_lossy().starts_with("nitpicky-notepad-richedit-") {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let to = std::env::temp_dir().join(format!("nitpicky-notepad-richedit-{}", std::process::id()));
    std::fs::create_dir_all(&to).ok()?;
    for dll in ["riched20.dll", "msptls.dll"] {
        std::fs::copy(dir.join(dll), to.join(dll)).ok()?;
    }
    Some(to.join("riched20.dll").to_string_lossy().into_owned())
}

fn control() -> HWND {
    HWND(CONTROL.load(Ordering::Relaxed) as *mut _)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SETFOCUS => {
                let _ = SetFocus(Some(control()));
                LRESULT(0)
            }
            // Our own Alt press (the foreground trick) can arrive after we are foreground and
            // would open the system menu, moving UI Automation's focus to a MenuBar.
            WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_KEYMENU as usize => LRESULT(0),
            // EN_CHANGE comes while the EDIT may still have the clipboard open: the holder isn't
            // waited for, it takes the clipboard as soon as the paste lets go of it.
            WM_COMMAND if (wp.0 >> 16) as u32 == EN_CHANGE => {
                let ms = HOLD_ON_CHANGE.swap(0, Ordering::Relaxed);
                if ms > 0 {
                    std::thread::spawn(move || hold_clipboard(ms as u64));
                }
                LRESULT(0)
            }
            CMD_HANG => {
                std::thread::sleep(Duration::from_millis(wp.0 as u64));
                LRESULT(0)
            }
            // On the window's own thread: a button made on the stdin thread would have no message loop.
            CMD_BUTTON => {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let _ = MoveWindow(control(), 0, 0, rc.right, rc.bottom - 40, true);
                let inst = GetModuleHandleW(None).ok().map(Into::into);
                let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32);
                let _ = CreateWindowExW(WINDOW_EX_STYLE(0), w!("BUTTON"), w!("Send"), style, rc.right - 110, rc.bottom - 35, 100, 30, Some(hwnd), None, inst, None);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let kind = args.get(1).expect("usage: fixture <edit|rich|password> <text-file>").as_str();
    let text = std::fs::read_to_string(args.get(2).expect("text file")).expect("read the text file");
    unsafe {
        let inst = GetModuleHandleW(None).unwrap();
        let class = w!("nitpicky-fixture");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let title = HSTRING::from(format!("nitpicky-fixture {}", std::process::id()));
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), class, &title, WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 900, 700, None, None, Some(inst.into()), None).unwrap();
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc).unwrap();
        let multi = ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL;
        let (ctl_class, style) = match kind {
            "edit" => (w!("EDIT"), multi),
            "rich" => {
                LoadLibraryW(w!("Msftedit.dll")).unwrap();
                (w!("RICHEDIT50W"), multi)
            }
            // Windows 11 Notepad's own control: its packaged riched20.dll, class RichEditD2DPT.
            "notepad" => {
                LoadLibraryW(&HSTRING::from(notepad_richedit().expect("Windows 11 Notepad isn't installed"))).unwrap();
                (w!("RichEditD2DPT"), multi)
            }
            // A multi-line EDIT ignores ES_PASSWORD, so the password box is single-line.
            "password" => (w!("EDIT"), ES_PASSWORD | ES_AUTOHSCROLL),
            _ => panic!("kind must be edit, rich or password"),
        };
        let ctl = CreateWindowExW(WS_EX_CLIENTEDGE, ctl_class, PCWSTR::null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL | WINDOW_STYLE(style as u32), 0, 0, rc.right, rc.bottom, Some(hwnd), None, Some(inst.into()), None).unwrap();
        CONTROL.store(ctl.0 as isize, Ordering::Relaxed);
        if kind == "rich" || kind == "notepad" {
            SendMessageW(ctl, EM_EXLIMITTEXT, Some(WPARAM(0)), Some(LPARAM(0x7FFF_FFFE)));
        } else {
            SendMessageW(ctl, EM_LIMITTEXT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
        SetWindowTextW(ctl, &HSTRING::from(text)).unwrap();
        let end = GetWindowTextLengthW(ctl) as usize; // past the end is clamped
        SendMessageW(ctl, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
        // Windows lets a process take the foreground right after a key press it made.
        keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(ctl));
        println!("ready {} {}", hwnd.0 as isize, ctl.0 as isize);
        std::io::stdout().flush().unwrap();
        let h = hwnd.0 as isize;
        std::thread::spawn(move || commands(h));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn ok() {
    println!("ok");
    let _ = std::io::stdout().flush();
}

/// Reads stdin; stdin closing counts as `quit`.
fn commands(h: isize) {
    let hwnd = HWND(h as *mut _);
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let mut words = line.split_whitespace();
        let cmd = words.next().unwrap_or_default();
        let n: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        let m: usize = words.next().and_then(|w| w.parse().ok()).unwrap_or(0);
        unsafe {
            match cmd {
                "hang" => {
                    let _ = PostMessageW(Some(hwnd), CMD_HANG, WPARAM(n), LPARAM(0));
                }
                // Sent (not posted): the caret has moved when `ok` goes out.
                "caret" => {
                    SendMessageW(control(), EM_SETSEL, Some(WPARAM(n)), Some(LPARAM(n as isize)));
                }
                // Pastes and typing are then ignored (the text can't change).
                // Sent: the button is there when `ok` goes out.
                "button" => {
                    SendMessageW(hwnd, CMD_BUTTON, None, None);
                }
                // RichEdit: OR `n` into EM_SETLANGOPTIONS (0x800 spell checking, 0x1000 prediction).
                "langopts" => {
                    let now = SendMessageW(control(), WM_USER + 121, None, None).0;
                    SendMessageW(control(), WM_USER + 120, None, Some(LPARAM(now | n as isize)));
                }
                "readonly" => {
                    SendMessageW(control(), EM_SETREADONLY, Some(WPARAM(n)), Some(LPARAM(0)));
                }
                "select" => {
                    SendMessageW(control(), EM_SETSEL, Some(WPARAM(n)), Some(LPARAM(m as isize)));
                }
                "hold-clipboard" => {
                    if !hold_clipboard(n as u64) {
                        println!("error: couldn't open the clipboard");
                        let _ = std::io::stdout().flush();
                        continue;
                    }
                }
                "hold-clipboard-on-change" => HOLD_ON_CHANGE.store(n, Ordering::Relaxed),
                // Restored (after a minimize) and back in front, by the same Alt-press trick as at the start.
                "front" => {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    keybd_event(VK_MENU.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
                    keybd_event(VK_MENU.0 as u8, 0, KEYEVENTF_KEYUP, 0);
                    let _ = SetForegroundWindow(hwnd);
                }
                "quit" => break,
                _ => {}
            }
        }
        ok();
    }
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}
