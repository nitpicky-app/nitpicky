//! The tray popup (popup.html): Home, Tools and Settings in one small window above the tray icon. It replaces the tray's native menu and the
//! separate settings window. A click on the icon (either button) opens it or closes it; Escape, a click outside and losing focus close it.
//!
//! Unlike the floating windows it takes focus when it opens (it has things to click and type in), so its closing is its own business:
//! `blurred` (the window lost focus) hides it, unless the window that took the focus is one of ours (a folder picker or a file chooser opened
//! from the popup).

use crate::place;
use nitpicky_win::field::Rect;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "popup";

/// A click on the tray icon that comes this soon after the popup closed is the click that closed it (pressing the icon takes the focus
/// from the popup first): it must not open it again.
const SAME_CLICK: Duration = Duration::from_millis(400);
/// A focus loss this soon after the popup opened is Windows settling the foreground, not the writer going elsewhere.
const SETTLING: Duration = Duration::from_millis(250);

/// What a tray click does.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Click {
    Open,
    Close,
    /// The popup just closed because of this very click: it stays closed.
    Stay,
}

/// Whether the popup is up, and when it last opened or closed. Pure: the tests drive it with their own clock.
#[derive(Default)]
pub struct Toggle {
    visible: bool,
    opened_at: Option<Instant>,
    closed_at: Option<Instant>,
}

impl Toggle {
    pub fn click(&self, now: Instant) -> Click {
        if self.visible {
            Click::Close
        } else if self.closed_at.is_some_and(|t| now.saturating_duration_since(t) < SAME_CLICK) {
            Click::Stay
        } else {
            Click::Open
        }
    }

    pub fn opened(&mut self, now: Instant) {
        self.visible = true;
        self.opened_at = Some(now);
    }

    pub fn closed(&mut self, now: Instant) {
        self.visible = false;
        self.closed_at = Some(now);
    }

    /// Whether the popup, having lost focus, closes: only while it is up, not when the focus went to a window of ours (a dialog it opened), and
    /// not in the first moments.
    pub fn should_close_on_blur(&self, now: Instant, to_ours: bool) -> bool {
        self.visible && !to_ours && self.opened_at.is_none_or(|t| now.saturating_duration_since(t) >= SETTLING)
    }

    /// A blur that came inside the settling window is not acted on, but not dropped either: how long until the window is over, to look at the
    /// focus again then. None when there is nothing to look at later (closed, a dialog of ours has the focus, or the window is over).
    pub fn blur_recheck(&self, now: Instant, to_ours: bool) -> Option<Duration> {
        let since = now.saturating_duration_since(self.opened_at?);
        (self.visible && !to_ours && since < SETTLING).then(|| SETTLING - since)
    }

    pub fn is_open(&self) -> bool {
        self.visible
    }
}

/// The popup's state, managed by the app.
#[derive(Default)]
pub struct Popup {
    toggle: Mutex<Toggle>,
}

impl Popup {
    fn toggle(&self) -> std::sync::MutexGuard<'_, Toggle> {
        self.toggle.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The hidden popup window, made at startup so it opens at once. 392 x 500 here; `open` sizes it for its monitor.
pub fn make(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    app.manage(Popup::default());
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("popup.html".into()))
        .title("Nitpicky")
        .inner_size(392.0, 500.0)
        .decorations(false)
        // The page draws its own rounded body and shadow inside the frame (place.rs POPUP_FRAME).
        .transparent(true)
        .shadow(false)
        .resizable(false)
        // Not always on top: with the pill (topmost) shown while the popup is in front, Windows takes the foreground from a topmost window
        // that is active (tests/settings.rs). It is on top of the other windows while it is active, which is when it matters.
        .skip_taskbar(true)
        .visible(false)
        .build()
}

/// A tauri Rect (the tray icon's) in the screen's physical pixels.
fn physical(r: tauri::Rect) -> Rect {
    let p = r.position.to_physical::<i32>(1.0);
    let s = r.size.to_physical::<u32>(1.0);
    Rect { left: p.x, top: p.y, width: s.width as i32, height: s.height as i32 }
}

/// Where the tray icon is: the icon's own rect when Windows gave one, else the corner where the tray usually is (the primary monitor's
/// bottom-right, just below its work area).
fn icon_rect(app: &AppHandle, given: Option<tauri::Rect>) -> Rect {
    if let Some(r) = given.or_else(|| app.tray_by_id("main").and_then(|t| t.rect().ok().flatten())) {
        return physical(r);
    }
    let corner = Rect { left: 0, top: 0, width: 1, height: 1 };
    match place::work_area_for(corner) {
        Some((work, _)) => Rect { left: work.left + work.width - 24, top: work.top + work.height, width: 24, height: 24 },
        None => corner,
    }
}

/// A click on the tray icon: opens the popup above it, or closes it.
pub fn tray_click(app: &AppHandle, icon: tauri::Rect) {
    let Some(popup) = app.try_state::<Popup>() else { return };
    let action = popup.toggle().click(Instant::now());
    match action {
        Click::Open => open(app, Some(icon)),
        Click::Close => close(app),
        Click::Stay => {}
    }
}

/// Shows the popup above the tray icon (`icon`, or where it is) inside the monitor's work area, and gives it focus.
pub fn open(app: &AppHandle, icon: Option<tauri::Rect>) {
    let began = Instant::now();
    if crate::quit::quitting() {
        return;
    }
    let (Some(win), Some(popup)) = (app.get_webview_window(LABEL), app.try_state::<Popup>()) else { return };
    let icon = icon_rect(app, icon);
    let (work, scale) = place::work_area_for(icon).unwrap_or((Rect { left: 0, top: 0, width: 1280, height: 720 }, 1.0));
    let size = place::popup_size(scale, work);
    let at: PhysicalPosition<i32> = place::popup_spot(icon, size, work);
    // As the panel (commands.rs `Panel::place`): onto a monitor at another scale tao rescales the window, so move, then size, then move again.
    let _ = win.set_position(at);
    let _ = win.set_size(PhysicalSize::new(size.0 as u32, size.1 as u32));
    let _ = win.set_position(at);
    popup.toggle().opened(Instant::now());
    let _ = win.show();
    let _ = win.set_focus();
    let _ = app.emit_to(LABEL, "popup-shown", ());
    crate::timing::took("popup shown", began);
}

/// How long the page fades its content out before the window hides (the page's --t-close in motion.css is 150 ms).
const FADE_OUT: Duration = Duration::from_millis(150);

/// Hides the popup (Escape, a second click on the icon, the page's Quit and Get models). The popup counts as closed at once (a tray click right
/// after opens it again), the page fades its content out, and the window hides a moment later unless it was opened again meanwhile.
pub fn close(app: &AppHandle) {
    let Some(popup) = app.try_state::<Popup>() else { return };
    let was_open = {
        let mut t = popup.toggle();
        let was = t.is_open();
        t.closed(Instant::now());
        was
    };
    if !was_open {
        if let Some(win) = app.get_webview_window(LABEL) {
            let _ = win.hide();
        }
        return;
    }
    let _ = app.emit_to(LABEL, "popup-closing", ());
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FADE_OUT);
        let Some(popup) = app.try_state::<Popup>() else { return };
        if popup.toggle().is_open() {
            return;
        }
        if let Some(win) = app.get_webview_window(LABEL) {
            let _ = win.hide();
        }
        let _ = app.emit_to(LABEL, "popup-hidden", ());
    });
}

/// Whether the window in front belongs to this app: a folder picker or file chooser the popup opened has the focus, and the popup stays.
fn foreground_is_ours() -> bool {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0;
    unsafe {
        let front = GetForegroundWindow();
        !front.is_invalid() && GetWindowThreadProcessId(front, Some(&mut pid)) != 0 && pid == GetCurrentProcessId()
    }
}

/// The popup lost focus (a click elsewhere, another window in front).
pub fn blurred(app: &AppHandle) {
    let Some(popup) = app.try_state::<Popup>() else { return };
    let ours = foreground_is_ours();
    let (closes, later) = {
        let t = popup.toggle();
        let now = Instant::now();
        (t.should_close_on_blur(now, ours), t.blur_recheck(now, ours))
    };
    if closes {
        close(app);
    } else if let Some(wait) = later {
        // A blur inside the settling window is not dropped: once the window is over, a popup that still has no focus (and no dialog of ours has it)
        // closes. A popup closed or opened again meanwhile is left alone (`should_close_on_blur` is false in the new opening's window).
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(wait + Duration::from_millis(10));
            let Some(win) = app.get_webview_window(LABEL) else { return };
            if win.is_focused().unwrap_or(true) {
                return;
            }
            let ours = foreground_is_ours();
            let closes = app.try_state::<Popup>().is_some_and(|p| p.toggle().should_close_on_blur(Instant::now(), ours));
            if closes {
                close(&app);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(t: Instant, ms: u64) -> Instant {
        t + Duration::from_millis(ms)
    }

    #[test]
    fn a_tray_click_opens_the_popup_and_the_next_one_closes_it() {
        let t0 = Instant::now();
        let mut t = Toggle::default();
        assert_eq!(t.click(t0), Click::Open);
        t.opened(t0);
        assert_eq!(t.click(later(t0, 5000)), Click::Close);
        t.closed(later(t0, 5000));
        assert_eq!(t.click(later(t0, 9000)), Click::Open);
    }

    #[test]
    fn the_click_that_took_the_focus_away_does_not_open_it_again() {
        // Pressing the tray icon blurs the popup (it closes), then the click arrives: the popup stays closed, as the icon is a toggle.
        let t0 = Instant::now();
        let mut t = Toggle::default();
        t.opened(t0);
        t.closed(later(t0, 3000));
        assert_eq!(t.click(later(t0, 3050)), Click::Stay);
        // A click well after is a new one.
        assert_eq!(t.click(later(t0, 3000 + 401)), Click::Open);
    }

    #[test]
    fn a_blur_in_the_settling_window_is_checked_again_when_it_ends() {
        let t0 = Instant::now();
        let mut t = Toggle::default();
        // Not open: nothing to check later.
        assert_eq!(t.blur_recheck(t0, false), None);
        t.opened(t0);
        // Lost in the first 100 ms: look again when the 250 ms are over.
        assert_eq!(t.blur_recheck(later(t0, 100), false), Some(Duration::from_millis(150)));
        // A dialog of ours has the focus: nothing to look at.
        assert_eq!(t.blur_recheck(later(t0, 100), true), None);
        // Past the window the blur is closed at once, not rechecked.
        assert_eq!(t.blur_recheck(later(t0, 300), false), None);
        // The look comes after the window: the popup still unfocused then closes, and a popup opened again meanwhile does not.
        assert!(t.should_close_on_blur(later(t0, 250), false));
        t.closed(later(t0, 200));
        t.opened(later(t0, 240));
        assert!(!t.should_close_on_blur(later(t0, 250), false));
    }

    #[test]
    fn losing_focus_closes_it_unless_the_focus_went_to_a_dialog_of_ours_or_it_only_just_opened() {
        let t0 = Instant::now();
        let mut t = Toggle::default();
        // Not open: nothing to close.
        assert!(!t.should_close_on_blur(t0, false));
        t.opened(t0);
        // Windows settling the foreground as it opens.
        assert!(!t.should_close_on_blur(later(t0, 100), false));
        // The writer clicking elsewhere.
        assert!(t.should_close_on_blur(later(t0, 2000), false));
        // The focus went to a folder picker or file chooser the popup opened.
        assert!(!t.should_close_on_blur(later(t0, 2000), true));
        t.closed(later(t0, 2500));
        assert!(!t.should_close_on_blur(later(t0, 3000), false));
    }
}
