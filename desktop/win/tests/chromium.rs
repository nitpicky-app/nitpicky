//! Chromium's own UI Automation provider, with Chrome standing in for the Electron and WebView2
//! chat apps (Discord, Slack, Teams, WhatsApp, Obsidian, the new Outlook). Chrome is a built-in
//! exclusion in normal use, so these tests read it with `builtin: false`.

mod common;

use common::{inside, splice, sugg};
use nitpicky_engine::edits::Suggestion;
use nitpicky_win::apply::method_for;
use nitpicky_win::field::{focused, Field, Focus, Read, Rect, Ui};
use nitpicky_win::policy::{Policy, Skip};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, SetForegroundWindow,
};

/// The path extension/tests/run-page-tests.mjs uses.
const CHROME: &str = "C:/Program Files/Google/Chrome/Application/chrome.exe";

/// A Chrome of our own: a brand-new profile (so a separate browser process, never the user's
/// windows) showing one editor. Dropping it kills only the process tree we started.
struct Chrome {
    child: Child,
    dir: PathBuf,
    hwnd: HWND,
    _screen: MutexGuard<'static, ()>,
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl Chrome {
    /// None (with a printed line) when Chrome isn't installed. `kind` is `textarea`,
    /// `contenteditable` (each line of `text` a `<p>`) or `page` (one `<p>`, no text box). Returns
    /// once our window is foreground and the editor (the page's document) holds UI Automation's focus (20 s limit).
    fn start(kind: &str, text: &str) -> Option<Chrome> {
        if !Path::new(CHROME).exists() {
            println!("SKIPPED: no Chrome at {CHROME}");
            return None;
        }
        let screen = common::SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let dir = std::env::temp_dir().join(format!("nitpicky-chromium-{}-{kind}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("profile")).unwrap();
        // The title changes to `ready` only once the editor has the page's focus.
        let title = format!("nitpicky-chromium-{}-{kind}", std::process::id());
        let editor = match kind {
            "textarea" => format!("<textarea id=\"e\">{}</textarea>", html_escape(text)),
            "contenteditable" => {
                let ps: String = text.lines().map(|l| format!("<p>{}</p>", html_escape(l))).collect();
                format!("<div id=\"e\" contenteditable=\"true\">{ps}</div>")
            }
            // No text box: the page itself has the focus (the writer clicked into a message history).
            "page" => format!("<p>{}</p>", html_escape(text)),
            _ => panic!("kind must be textarea, contenteditable or page"),
        };
        let page = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title>\
             <style>#e{{width:60%;height:200px;font:16px sans-serif;margin:40px}}</style></head>\
             <body>{editor}<script>document.getElementById('e')?.focus();document.title='{title}-ready';</script></body></html>"
        );
        std::fs::write(dir.join("page.html"), page).unwrap();
        let url = format!("file:///{}", dir.join("page.html").display().to_string().replace('\\', "/").replace(' ', "%20"));
        let child = Command::new(CHROME)
            .arg(format!("--user-data-dir={}", dir.join("profile").display()))
            .args(["--force-renderer-accessibility", "--no-first-run", "--no-default-browser-check"])
            .arg(format!("--app={url}"))
            .spawn()
            .expect("spawn Chrome");
        let mut c = Chrome { child, dir, hwnd: HWND::default(), _screen: screen };
        let ready = format!("{title}-ready");
        let ui = Ui::new().unwrap();
        let t = Instant::now();
        loop {
            assert!(t.elapsed() < Duration::from_secs(20), "our Chrome window never became the focused foreground window");
            std::thread::sleep(Duration::from_millis(100));
            // Only our own window: the pid we started and the page's unique title.
            let fg = unsafe { GetForegroundWindow() };
            if pid_of(fg) != c.child.id() || title_of(fg) != ready {
                // Windows' foreground lock can keep a new window behind: a process may take the
                // foreground right after an input event it made. An unassigned key (0x97) is that
                // event and does nothing wherever it lands (an Alt could open Chrome's app menu).
                let ours = unsafe { FindWindowW(PCWSTR::null(), &HSTRING::from(ready.as_str())) };
                if let Some(w) = ours.ok().filter(|&w| pid_of(w) == c.child.id()) {
                    unsafe {
                        keybd_event(0x97, 0, KEYBD_EVENT_FLAGS(0), 0);
                        keybd_event(0x97, 0, KEYEVENTF_KEYUP, 0);
                        let _ = SetForegroundWindow(w);
                    }
                }
                continue;
            }
            c.hwnd = fg;
            if kind == "page" {
                // UI Automation's focus on the page's document (its name is the page's title).
                let doc = uiautomation::UIAutomation::new().and_then(|a| a.get_focused_element()).is_ok_and(|e| {
                    e.get_control_type() == Ok(uiautomation::types::ControlType::Document) && e.get_name().is_ok_and(|n| n == ready)
                });
                if doc {
                    return Some(c);
                }
                continue;
            }
            // The editor, not the page: its rectangle sits inside the window and is narrower.
            if let Focus::Field(f) = focused(&ui, &any_app()) {
                let w = c.window_rect();
                if inside(&w, &f.info.rect) && f.info.rect.width < w.width && f.read(&ui).is_ok_and(|r| r.text.contains("go home")) {
                    return Some(c);
                }
            }
        }
    }

    fn window_rect(&self) -> Rect {
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &mut r).unwrap() };
        Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top }
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &self.child.id().to_string()]).output();
        let _ = self.child.wait();
        // The profile's files can stay locked for a moment after the kill.
        let t = Instant::now();
        while std::fs::remove_dir_all(&self.dir).is_err() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

fn any_app() -> Policy {
    Policy { never: vec![], builtin: false, ..Policy::default() }
}

/// The focused field, which must be in our own Chrome window: `focused` only returns a field
/// when the foreground window was the same before and after it, so checking both pins it.
fn read_focused(ui: &Ui, chrome: &Chrome) -> (Field, Read) {
    assert_eq!(unsafe { GetForegroundWindow() }, chrome.hwnd, "our Chrome window isn't in front");
    let Focus::Field(f) = focused(ui, &any_app()) else { panic!("no field") };
    assert_eq!(unsafe { GetForegroundWindow() }, chrome.hwnd, "our Chrome window isn't in front");
    let r = f.read(ui).unwrap();
    (f, r)
}

/// Line breaks as "\n", trailing ones dropped: the provider's text against the page's.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim_end_matches('\n').to_string()
}

/// `make` builds the suggestion from the provider's text.
fn chromium_case(kind: &str, text: &str, make: impl Fn(&str) -> Suggestion) {
    if !common::ui_tests_on() { return; }
    let Some(chrome) = Chrome::start(kind, text) else { return };
    let ui = Ui::new().unwrap();
    let (field, read) = read_focused(&ui, &chrome);
    println!("{kind}: the provider's text {:?}", read.text);
    assert_eq!(field.info.app, "chrome.exe");
    assert_eq!(plain(&read.text), text, "{kind}: the editor's text");
    assert!(!read.truncated);

    let s = make(&read.text);
    if s.start == s.end {
        let point = field.range(&read, s.start, s.end, true).expect("the insertion point");
        assert!(!field.selection_is(&point, ""), "{kind}: the caret must start away from the insertion point");
    } else {
        let rects = field.rects(&read, s.start, s.end);
        println!("{kind}: rects {rects:?} in {:?}", chrome.window_rect());
        assert!(!rects.is_empty(), "{kind}: no rectangles");
        for r in &rects {
            assert!(r.width > 0 && r.height > 0 && inside(&chrome.window_rect(), r), "{kind}: {r:?} not in {:?}", chrome.window_rect());
        }
    }

    field.apply(&ui, &read, &s, method_for("chrome.exe", &s.replacement)).unwrap_or_else(|e| panic!("{kind}: apply failed: {e:?}"));
    std::thread::sleep(Duration::from_millis(300));
    let (_, after) = read_focused(&ui, &chrome);
    assert_eq!(after.text, splice(&read.text, s.start, s.end, &s.replacement), "{kind}: the fix and nothing else");
}

/// An insertion after "go", away from the page's caret (`chromium_case` checks that).
fn insert_es(text: &str) -> Suggestion {
    let mut s = sugg(text, "go", "es");
    s.start = s.end;
    s
}

#[test]
fn reads_locates_and_fixes_a_textarea() {
    chromium_case("textarea", "Hi 😀 there.\nShe go home.", |t| sugg(t, "go", "goes"));
}

#[test]
fn reads_locates_and_fixes_a_contenteditable() {
    chromium_case("contenteditable", "Hi 😀 there.\nShe go home.", |t| sugg(t, "go", "goes"));
}

/// Chromium's selection reads back stale for a moment: the old caret, also "", must not pass
/// for the insertion point.
#[test]
fn inserts_away_from_the_caret_in_a_textarea() {
    chromium_case("textarea", "Hi 😀 there.\nShe go home.", insert_es);
}

#[test]
fn inserts_away_from_the_caret_in_a_contenteditable() {
    chromium_case("contenteditable", "Hi 😀 there.\nShe go home.", insert_es);
}

/// Read-only page text with the focus (the writer clicked into a chat's message history) is not a field.
#[test]
fn a_page_without_a_focused_text_box_is_not_a_field() {
    if !common::ui_tests_on() { return; }
    let Some(chrome) = Chrome::start("page", "She go home.") else { return };
    let ui = Ui::new().unwrap();
    assert_eq!(unsafe { GetForegroundWindow() }, chrome.hwnd, "our Chrome window isn't in front");
    let focus = focused(&ui, &any_app());
    assert!(matches!(focus, Focus::Skipped(Skip::ReadOnly)), "{focus:?}");
}
