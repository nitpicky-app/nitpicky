//! The focused text box and reading it through UI Automation.
//! Only the focused element is ever read: no other elements' text. (The one exception, the spec's: for the pill,
//! `locate::covers_control` asks the *control type* of the element under a few points in the writer's window (which window is
//! there comes from WindowFromPoint, not UI Automation), and walks raw parent chains (the field's ancestors, and from that
//! element up) comparing elements for identity; never a name, value, text or window handle.)

use crate::policy::{allowed, App, Policy, Skip};
use crate::units::room;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use uiautomation::patterns::{UITextPattern, UITextRange};
use uiautomation::types::{TextAttribute, TextPatternRangeEndpoint::{End, Start}, TextUnit};
use uiautomation::variants::Value;
use uiautomation::{UIAutomation, UIElement};
use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationTextRange};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, GWL_STYLE, WS_CAPTION};

/// Longest text read at once, in characters.
pub const MAX_READ: usize = 20_000;

/// Physical screen pixels.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Moved by `d` (dx, dy).
    pub fn shifted(self, (dx, dy): (i32, i32)) -> Rect {
        Rect { left: self.left + dx, top: self.top + dy, ..self }
    }
}

/// The writer's top-level window, and where it was (GetWindowRect) when the field's rects were taken.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub hwnd: isize,
    pub rect: Rect,
}

impl Window {
    /// Where `hwnd` is now; None while it is minimized or gone. A window position only, no UI Automation.
    pub fn of(hwnd: isize) -> Option<Window> {
        let (h, mut r) = (HWND(hwnd as *mut _), RECT::default());
        let shown = unsafe { !IsIconic(h).as_bool() && GetWindowRect(h, &mut r).is_ok() };
        shown.then(|| Window { hwnd, rect: Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top } })
    }

    /// How far it moved from `self` to `now` (its top-left corner).
    pub fn offset(&self, now: Rect) -> (i32, i32) {
        (now.left - self.rect.left, now.top - self.rect.top)
    }
}

/// UI Automation on this thread (not `Send`: its COM objects stay on one thread).
pub struct Ui {
    pub(crate) auto: UIAutomation,
}

impl Ui {
    /// Connection timeout 1 s, transaction timeout 3 s: a hung app can't freeze us.
    pub fn new() -> Result<Ui, String> {
        // CUIAutomation8 (not the crate's CUIAutomation) implements IUIAutomation2's timeouts.
        unsafe {
            crate::com::init_thread().map_err(|e| e.message())?;
            let a2: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?;
            a2.SetConnectionTimeout(1_000).map_err(|e| e.message())?;
            a2.SetTransactionTimeout(3_000).map_err(|e| e.message())?;
            let auto: IUIAutomation = a2.cast().map_err(|e| e.message())?;
            Ok(Ui { auto: auto.into() })
        }
    }
}

/// What the front end may know about a field.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FieldInfo {
    pub app: String,
    pub rect: Rect,
    /// What "Never check this box" would keep; None when the box has no identity to trust (or isn't looked up yet).
    pub box_id: Option<crate::policy::BoxId>,
}

#[derive(Debug)]
pub(crate) enum Inner {
    Uia { element: UIElement, hwnd: HWND },
    PowerPoint(crate::powerpoint::TextBox),
}

#[derive(Debug)]
pub struct Field {
    pub info: FieldInfo,
    pub(crate) inner: Inner,
}

#[derive(Debug)]
pub enum Focus {
    None,
    Skipped(Skip),
    Field(Field),
}

/// Where `Read.text` starts.
pub(crate) enum Base {
    Document,
    /// A degenerate range at the start of the paragraph that opens the window.
    Paragraph(UITextRange),
    /// PowerPoint: this many characters into the box's text.
    Chars(usize),
}

pub struct Read {
    pub id: u64,
    pub text: String,
    pub truncated: bool,
    pub(crate) base: Base,
}

pub(crate) static NEXT_READ: AtomicU64 = AtomicU64::new(1);

/// Some failures (UIA_E_TIMEOUT) carry no message, so the HRESULT always goes along.
pub(crate) fn uia(e: uiautomation::Error) -> String {
    format!("{} (0x{:08X})", e.message().trim(), e.code() as u32).trim_start().to_string()
}

/// The process runs elevated (as administrator). A token that can't be queried (an elevated
/// process denies a normal one) counts as elevated.
pub(crate) fn elevated(process: HANDLE) -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0u32;
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let r = GetTokenInformation(token, TokenElevation, Some(&mut e as *mut _ as *mut _), size, &mut n);
        let _ = CloseHandle(token);
        r.is_err() || e.TokenIsElevated != 0
    }
}

/// We run elevated ourselves (then an elevated app can be read like any other).
fn self_elevated() -> bool {
    static SELF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SELF.get_or_init(|| elevated(unsafe { GetCurrentProcess() }))
}

/// The foreground window's process: exe name, pid, full-screen-without-caption, elevated.
/// The file name of the program a process runs (lowercase), or None when Windows won't say (a system process).
pub fn process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let path = image_path(h);
        let _ = CloseHandle(h);
        Some(path.ok()?.rsplit('\\').next().unwrap_or_default().to_lowercase())
    }
}

/// # Safety
/// `h` is an open process handle with PROCESS_QUERY_LIMITED_INFORMATION.
unsafe fn image_path(h: windows::Win32::Foundation::HANDLE) -> windows::core::Result<String> {
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n) }?;
    Ok(String::from_utf16_lossy(&buf[..n as usize]))
}

pub(crate) fn foreground_app(hwnd: HWND) -> Result<App, String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return Err("no process for the foreground window".into());
    }
    let (exe, elevated) = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| e.message())?;
        let r = image_path(h);
        // UI Automation can't read an elevated app from a normal process, and SendInput into it is dropped.
        let elevated = r.is_ok() && !self_elevated() && elevated(h);
        let _ = CloseHandle(h);
        (r.map_err(|e| e.message())?, elevated)
    };
    let exe = exe.rsplit('\\').next().unwrap_or_default().to_lowercase();
    let fullscreen = unsafe {
        let mut r = RECT::default();
        let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let no_caption = (GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0) != WS_CAPTION.0;
        no_caption
            && GetWindowRect(hwnd, &mut r).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
            && r == mi.rcMonitor
    };
    Ok(App { exe, pid, fullscreen, elevated })
}

/// The foreground window's exe name (lowercase), if it can be found.
pub(crate) fn foreground_exe() -> Option<String> {
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_invalid()).then(|| foreground_app(hwnd).ok()).flatten().map(|a| a.exe)
}

/// The field to check right now, if any.
pub fn focused(ui: &Ui, policy: &Policy) -> Focus {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Focus::None;
    }
    let app = match foreground_app(hwnd) {
        Ok(app) => app,
        Err(why) => return Focus::Skipped(Skip::Unreadable(why)),
    };
    if let Err(skip) = allowed(&app, std::process::id(), policy) {
        return Focus::Skipped(skip);
    }
    let element = match ui.auto.get_focused_element() {
        Ok(e) => e,
        Err(e) => return Focus::Skipped(Skip::Unreadable(uia(e))),
    };
    // Checked before any text call; a field that can't answer counts as a password field.
    if element.is_password().unwrap_or(true) {
        return Focus::Skipped(Skip::Password);
    }
    if app.exe == crate::powerpoint::EXE {
        return crate::powerpoint::focused(hwnd, element, app.exe);
    }
    let tp = match element.get_pattern::<UITextPattern>() {
        Ok(tp) => tp,
        // A null pattern (code 0) means "not supported"; an HRESULT failure is an error.
        Err(e) => return Focus::Skipped(if e.code() >= 0 { Skip::NoText } else { Skip::Unreadable(uia(e)) }),
    };
    // Read-only text (a web page or chat history, a reading pane, a read-only box) is not a text
    // box to check. Only a plain "not read-only" counts: mixed or unanswerable is read-only.
    let editable = tp
        .get_document_range()
        .and_then(|d| d.get_attribute_value(TextAttribute::IsReadOnly))
        .is_ok_and(|v| matches!(v.get_value(), Ok(Value::BOOL(false))));
    if !editable {
        return Focus::Skipped(Skip::ReadOnly);
    }
    let rect = match element.get_bounding_rectangle() {
        Ok(r) => Rect { left: r.get_left(), top: r.get_top(), width: r.get_width(), height: r.get_height() },
        Err(e) => return Focus::Skipped(Skip::Unreadable(uia(e))),
    };
    // The UI Automation calls above can take a while: if the user switched windows meanwhile,
    // the element may belong to another app than the one the policy approved.
    if unsafe { GetForegroundWindow() } != hwnd {
        return Focus::None;
    }
    Focus::Field(Field { info: FieldInfo { app: app.exe, rect, box_id: None }, inner: Inner::Uia { element, hwnd } })
}

pub(crate) fn clone_range(r: &UITextRange) -> Result<UITextRange, String> {
    let raw: &IUIAutomationTextRange = r.as_ref();
    unsafe { raw.Clone() }.map(UITextRange::from).map_err(|e| e.message())
}

/// Collapse `r` onto its start.
pub(crate) fn collapse(r: &UITextRange) -> Result<(), String> {
    r.move_endpoint_by_range(End, r, Start).map_err(uia)
}

impl Field {
    /// UI Automation's focus: the text box (for PowerPoint, the slide pane holding it).
    pub(crate) fn element(&self) -> &UIElement {
        match &self.inner {
            Inner::Uia { element, .. } => element,
            Inner::PowerPoint(b) => b.element(),
        }
    }

    /// The box's identity for "Never check this box" (policy::box_id): its AutomationId, else its class and name. PowerPoint's shapes have none.
    pub(crate) fn box_id(&self) -> Option<crate::policy::BoxId> {
        let Inner::Uia { element, .. } = &self.inner else { return None };
        crate::policy::box_id(&self.info.app, &element.get_automation_id().unwrap_or_default(), &element.get_classname().unwrap_or_default(), &element.get_name().unwrap_or_default())
    }

    /// The writer's top-level window: the foreground window when the field was found.
    pub(crate) fn window(&self) -> HWND {
        match &self.inner {
            Inner::Uia { hwnd, .. } => *hwnd,
            Inner::PowerPoint(b) => b.window(),
        }
    }

    /// The field's place on screen now (after its window moved); None for PowerPoint (its box moves with the window).
    pub(crate) fn bounds(&self) -> Option<Rect> {
        let Inner::Uia { element, .. } = &self.inner else { return None };
        let r = element.get_bounding_rectangle().ok()?;
        Some(Rect { left: r.get_left(), top: r.get_top(), width: r.get_width(), height: r.get_height() })
    }

    /// Same element (runtime ids) in the same foreground window; for PowerPoint, the same
    /// presentation, slide (SlideID) and shape (Id) in the same window.
    pub fn same_as(&self, other: &Field) -> bool {
        match (&self.inner, &other.inner) {
            (Inner::Uia { element: a, hwnd: ha }, Inner::Uia { element: b, hwnd: hb }) => {
                ha == hb && matches!((a.get_runtime_id(), b.get_runtime_id()), (Ok(x), Ok(y)) if x == y)
            }
            (Inner::PowerPoint(a), Inner::PowerPoint(b)) => a.same_as(b),
            _ => false,
        }
    }

    /// The whole text if it has at most `MAX_READ` characters; otherwise a window of whole
    /// paragraphs around the caret: from a paragraph start, at most `MAX_READ` characters,
    /// ending at the last paragraph break inside them (see `whole_paragraphs`).
    ///
    /// Line endings are whatever the provider's `GetText` returns: RichEdit's ends paragraphs
    /// with a bare `\r` where `WM_GETTEXT` gives `\r\n`; EDIT's matches `WM_GETTEXT`.
    /// Engine positions always count on `Read.text`.
    pub fn read(&self, _ui: &Ui) -> Result<Read, String> {
        let element = match &self.inner {
            Inner::Uia { element, .. } => element,
            Inner::PowerPoint(b) => return b.read(),
        };
        let tp = element.get_pattern::<UITextPattern>().map_err(uia)?;
        let doc = tp.get_document_range().map_err(uia)?;
        // Room for more than MAX_READ characters.
        let all = doc.get_text(room(MAX_READ)).map_err(uia)?;
        let id = NEXT_READ.fetch_add(1, Ordering::Relaxed);
        if all.chars().count() <= MAX_READ {
            return Ok(Read { id, text: all, truncated: false, base: Base::Document });
        }
        // The caret: TextPattern2's caret range, else the selection's start, else the document start.
        let r = tp
            .get_caret_range()
            .map(|(_, r)| r)
            .ok()
            .or_else(|| tp.get_selection().ok()?.into_iter().next())
            .unwrap_or(doc);
        collapse(&r)?;
        // UI Automation "characters" may be UTF-16 units; the window only needs to be roughly centred.
        r.move_endpoint_by_unit(Start, TextUnit::Character, -(MAX_READ as i32 / 2)).map_err(uia)?;
        collapse(&r)?;
        r.expand_to_enclosing_unit(TextUnit::Paragraph).map_err(uia)?;
        collapse(&r)?;
        let base = clone_range(&r)?;
        r.move_endpoint_by_range(End, &tp.get_document_range().map_err(uia)?, End).map_err(uia)?;
        let text = whole_paragraphs(&r.get_text(room(MAX_READ)).map_err(uia)?, MAX_READ);
        Ok(Read { id, text, truncated: true, base: Base::Paragraph(base) })
    }
}

/// `text` (which starts at a paragraph start) cut to at most `max` characters, ending at
/// the last paragraph break inside the cut; a cut that holds a single paragraph stays as is.
pub(crate) fn whole_paragraphs(text: &str, max: usize) -> String {
    let cut: String = text.chars().take(max).collect();
    if cut.len() == text.len() {
        return cut; // reached the document end uncut
    }
    let brk = ['\r', '\n', '\u{2029}'];
    // A cut that ends where a paragraph does (a break follows it) holds that paragraph whole.
    let whole = cut.trim_end_matches(brk);
    if !whole.is_empty() && text[cut.len()..].starts_with(brk) {
        return whole.to_string();
    }
    match cut.rfind(brk).map(|i| cut[..i].trim_end_matches(brk)) {
        Some(kept) if !kept.is_empty() => kept.to_string(),
        _ => cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_process_answers_the_elevation_query() {
        // Through a limited-information handle, as `foreground_app` opens the foreground app.
        let me = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()) }.unwrap();
        assert_eq!(elevated(me), self_elevated(), "a process we may query is judged by its token, not by a failure");
        unsafe { CloseHandle(me) }.unwrap();
    }

    #[test]
    fn a_cut_window_ends_at_the_last_paragraph_break() {
        assert_eq!(whole_paragraphs("one two\r\nthree four\r\nfive six", 15), "one two");
        assert_eq!(whole_paragraphs("aa\rbb\rcc", 6), "aa\rbb");
        assert_eq!(whole_paragraphs("aa\rbb\rcc", 8), "aa\rbb\rcc", "uncut text keeps its last paragraph");
        assert_eq!(whole_paragraphs("one long paragraph", 8), "one long", "a single paragraph keeps the cut");
        // A cut that ends exactly where a paragraph does keeps that paragraph (it was dropped with the break after it)
        assert_eq!(whole_paragraphs("aa\rbb\rcc", 5), "aa\rbb");
        assert_eq!(whole_paragraphs("aa\r\nbb\r\ncc", 6), "aa\r\nbb");
        assert_eq!(whole_paragraphs("aa\rbb\rcc", 4), "aa", "one letter short of the paragraph's end: it goes");
    }
}
