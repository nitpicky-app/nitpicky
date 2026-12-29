//! The pill, the underlines and the open panel follow the writer's window at once. A WinEvent hook (out of context, on a thread of its own
//! with a message loop) on the field's top-level window puts both where the window is now (each placement remembers the
//! window rect it was made for); once no move has come for QUIET, the checks take the field's exact place again
//! (`window_moved`), and that update places the pill by its usual spot logic.
//! The hook's thread reads window positions only (GetWindowRect, IsIconic) and asks UI Automation nothing itself.
//!
//! The field's text scrolling (the lines stayed put until the scroll stopped) is no window move: its scroll
//! bar's events are, across the app's process (Windows 11 Notepad runs each tab's text box on a thread of its own), for the
//! underline apps only. A standard scroll bar's value (Notepad, RichEdit, Edit) or Word's scrolling start and end (its own
//! scroll bar raises those per wheel notch; its UI Automation scroll events come late, about half a second after the scroll).
//! While lines are up, each one has the checks measure the scroll (`Checks::scrolled`: one UI Automation call on their
//! watcher, at most one per FRAME and one waiting), and QUIET after the last the fixes are located again
//! (`Checks::scroll_settled`, which skips it while the writer's typing scrolled the text).
//!
//! Why here and not in nitpicky-win's watcher: the watcher thread has no message loop, and its moves would reach the pill only
//! through the brain and the update thread, which waits on the covers check (up to 300 ms a spot) for every update. Here the
//! hook's thread moves the pill and the lines itself; nitpicky-win gives each update its window (`Update::window`) and keeps
//! every rect in that window's frame.

use crate::commands::Panel;
use crate::state::Checks;
use crate::windows::{Overlay, Pill};
use nitpicky_win::field::{Rect, Window};
use nitpicky_win::session::Update;
use std::cell::Cell;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetAncestor, GA_ROOT, GetWindowThreadProcessId, MsgWaitForMultipleObjects, PeekMessageW, PostThreadMessageW, CHILDID_SELF, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_VALUECHANGE, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_SCROLLINGEND, EVENT_SYSTEM_SCROLLINGSTART, MSG, OBJID_HSCROLL,
    OBJID_VSCROLL, OBJID_WINDOW, PM_NOREMOVE, PM_REMOVE, QS_ALLINPUT, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
};

/// How long the window must stay still (and the text unscrolled) before the exact place is taken.
pub const QUIET: Duration = Duration::from_millis(150);
/// At most one scroll measure per screen frame.
const FRAME: Duration = Duration::from_millis(16);

/// To the hook's thread: follow this window (wParam; 0 for none), and its app's scrolls (lParam 1: an underline app).
const TARGET: u32 = WM_APP + 1;

/// The window followed, shared by the update thread (`adopt`, `draw`) and the hook's thread. Everything that places the pill or
/// the lines does it under this lock, with the window's place read under it (no UI Automation under it, only window rects).
/// Lock order: this, then the pill's or the overlay's.
type Base = Arc<Mutex<Option<isize>>>;

/// The hook's thread, for the app's lifetime.
pub struct Follow {
    base: Base,
    thread: u32,
    /// Underline apps (exe names, lowercase): only their scrolls are followed.
    apps: Vec<String>,
}

/// The running checks (none while they start or restart).
pub type ChecksNow = Box<dyn Fn() -> Option<Arc<dyn Checks>> + Send>;

impl Follow {
    /// Starts the hook's thread: it tells `checks` once a move has ended (QUIET without another: `window_moved`; `report`: it
    /// prints `settled`), each frame of a scroll in one of `apps` while lines are up, and once that scroll has ended.
    pub fn start(pill: Arc<Pill>, overlay: Arc<Overlay>, panel: Arc<Panel>, apps: Vec<String>, checks: ChecksNow, report: bool) -> Follow {
        let base = Base::default();
        let (ready, thread) = mpsc::channel();
        let b = base.clone();
        std::thread::spawn(move || run(b, pill, overlay, panel, checks, report, ready));
        Follow { base, thread: thread.recv().unwrap_or(0), apps }
    }

    /// `u` moved to where its window is now (rects taken a moment ago, the window maybe moved since): its frame, for the
    /// pill's spot search; and that window followed from here. A minimized window's update shows nothing (no field).
    pub fn adopt(&self, u: &Update) -> Update {
        let window = u.window.filter(|_| u.field.is_some());
        let now = window.and_then(|w| Window::of(w.hwnd));
        let mut base = self.base.lock().unwrap_or_else(|e| e.into_inner());
        let (target, out) = match (window, now) {
            (Some(_), Some(now)) => (Some(now.hwnd), u.moved_to(now.rect)),
            // Minimized: keep following it (its restore shows the pill again).
            (Some(w), None) => (base.filter(|&h| h == w.hwnd), Update { field: None, ..u.clone() }),
            _ => (None, u.clone()),
        };
        if *base != target {
            let scrolls = u.field.as_ref().is_some_and(|f| self.apps.iter().any(|a| a.eq_ignore_ascii_case(&f.app)));
            let _ = unsafe { PostThreadMessageW(self.thread, TARGET, WPARAM(target.unwrap_or(0) as usize), LPARAM(scrolls as isize)) };
        }
        *base = target;
        out
    }

    /// Runs `draw` (the pill's or the lines' placement for adopted update `u`) with where `u`'s window is now, under the lock
    /// the hook moves them under: a move since `adopt` is in that place, and no move lands between the read and the draw.
    pub fn draw<T>(&self, u: &Update, draw: impl FnOnce(Rect) -> T) -> T {
        let base = self.base.lock().unwrap_or_else(|e| e.into_inner());
        let frame = u.window.map(|w| w.rect).unwrap_or_default();
        let now = base.filter(|&h| u.window.is_some_and(|w| w.hwnd == h)).and_then(Window::of).map_or(frame, |w| w.rect);
        draw(now)
    }
}

thread_local! {
    /// The hook's thread: the window followed, and whether it moved (or something in its app scrolled) since the last look.
    static FOLLOWED: Cell<isize> = const { Cell::new(0) };
    static MOVED: Cell<bool> = const { Cell::new(false) };
    static SCROLLED: Cell<bool> = const { Cell::new(false) };
}

/// Out of context: called on the hook's thread while it takes its messages.
unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    match event {
        EVENT_OBJECT_VALUECHANGE if object != OBJID_VSCROLL.0 && object != OBJID_HSCROLL.0 => {}
        EVENT_OBJECT_VALUECHANGE | EVENT_SYSTEM_SCROLLINGSTART | EVENT_SYSTEM_SCROLLINGEND => {
            // Scroll hooks cover the process, including other documents. Accept only this window or a child.
            let target = FOLLOWED.get();
            if target != 0 && (hwnd.0 as isize == target || unsafe { GetAncestor(hwnd, GA_ROOT) }.0 as isize == target) {
                SCROLLED.set(true);
            }
        }
        _ if object == OBJID_WINDOW.0 && child == CHILDID_SELF as i32 && hwnd.0 as isize == FOLLOWED.get() => MOVED.set(true),
        _ => {}
    }
}

static HOOK_FAILED: std::sync::Once = std::sync::Once::new();
static SCROLL_HOOK_FAILED: std::sync::Once = std::sync::Once::new();

/// Location changes and minimize start/end, for `hwnd`'s thread only (the field's window: not every window on screen); with
/// `scrolls`, scroll bar values and scrolling start/end for its whole process (the text box may run on another thread). A hook
/// that can't be set is tried once more; then that window isn't followed (the next update still places everything).
fn hook(hwnd: isize, scrolls: bool) -> Vec<HWINEVENTHOOK> {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    if hwnd == 0 || tid == 0 {
        return vec![];
    }
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    let set = |(a, b, tid): (u32, u32, u32)| (0..2).map(|_| unsafe { SetWinEventHook(a, b, None, Some(on_event), pid, tid, flags) }).find(|h| !h.is_invalid());
    let moves: Vec<_> = [(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, tid), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, tid)].into_iter().map(set).collect();
    if moves.iter().any(Option::is_none) {
        HOOK_FAILED.call_once(|| eprintln!("the pill can't follow window moves: SetWinEventHook failed"));
    }
    let scroll_ranges = [(EVENT_OBJECT_VALUECHANGE, EVENT_OBJECT_VALUECHANGE, 0), (EVENT_SYSTEM_SCROLLINGSTART, EVENT_SYSTEM_SCROLLINGEND, 0)];
    let scrolls: Vec<_> = scroll_ranges.into_iter().filter(|_| scrolls).map(set).collect();
    if scrolls.iter().any(Option::is_none) {
        SCROLL_HOOK_FAILED.call_once(|| eprintln!("the underlines can't follow scrolling: SetWinEventHook failed"));
    }
    moves.into_iter().chain(scrolls).flatten().collect()
}

fn run(base: Base, pill: Arc<Pill>, overlay: Arc<Overlay>, panel: Arc<Panel>, checks: ChecksNow, report: bool, ready: mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    unsafe {
        // The thread's message queue, before anyone posts to it.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());
    }
    let mut hooks = vec![];
    // A move's and a scroll's: each ends with its own exact place.
    let (mut settle, mut scroll_settle) = (Settle::default(), Settle::default());
    let mut frames = Frames::default();
    loop {
        unsafe {
            let now = Instant::now();
            MsgWaitForMultipleObjects(None, false, settle.wait(now).min(scroll_settle.wait(now)).min(frames.wait(now)), QS_ALLINPUT);
            // The hook's callbacks run in here.
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    TARGET => {
                        for h in hooks.drain(..) {
                            let _ = UnhookWinEvent(h);
                        }
                        FOLLOWED.set(msg.wParam.0 as isize);
                        MOVED.set(false);
                        SCROLLED.set(false);
                        (settle, scroll_settle) = (Settle::default(), Settle::default());
                        frames = Frames::default();
                        hooks = hook(msg.wParam.0 as isize, msg.lParam.0 != 0);
                    }
                    _ => {
                        DispatchMessageW(&msg);
                    }
                }
            }
        }
        // No exact place for a minimized window: it would place the pill with no window under it.
        if MOVED.take() && moved(&base, &pill, &overlay, &panel) {
            settle.moved(Instant::now());
        }
        // Only while lines are up (elsewhere nothing would move, and the exact place costs UI Automation in every app).
        let scroll = SCROLLED.take() && overlay.following();
        if frames.tick(Instant::now(), scroll) {
            if let Some(c) = checks() {
                c.scrolled();
            }
            scroll_settle.moved(Instant::now());
        }
        if settle.due(Instant::now()) {
            if let Some(c) = checks() {
                c.window_moved();
            }
            if report {
                crate::say("settled");
            }
        }
        if scroll_settle.due(Instant::now()) {
            if let Some(c) = checks() {
                c.scroll_settled();
            }
        }
    }
}

/// The followed window moved (or was minimized or restored): the pill, the lines and the open panel go where it is now (by its
/// place, not by a step: a move seen twice moves nothing twice); minimized, the pill and lines hide and the panel closes. True
/// if the window is up.
fn moved(base: &Base, pill: &Pill, overlay: &Overlay, panel: &Panel) -> bool {
    let base = base.lock().unwrap_or_else(|e| e.into_inner());
    let Some(hwnd) = *base else { return false };
    match Window::of(hwnd) {
        Some(now) => {
            pill.follow(now);
            overlay.follow(now);
            panel.follow(now);
            true
        }
        None => {
            pill.park(hwnd);
            overlay.park(hwnd);
            panel.park(hwnd);
            false
        }
    }
}

/// When the exact place is due: QUIET after the last move.
#[derive(Default)]
struct Settle(Option<Instant>);

impl Settle {
    fn moved(&mut self, now: Instant) {
        self.0 = Some(now + QUIET);
    }

    /// Milliseconds to wait for the next message (INFINITE when nothing is due).
    fn wait(&self, now: Instant) -> u32 {
        self.0.map_or(u32::MAX, |t| t.saturating_duration_since(now).as_millis() as u32)
    }

    /// True once, when it is due.
    fn due(&mut self, now: Instant) -> bool {
        let due = self.0.is_some_and(|t| now >= t);
        if due {
            self.0 = None;
        }
        due
    }
}

/// A scroll's frames: its signals measured at most once per FRAME, and the last one never dropped.
#[derive(Default)]
struct Frames {
    last: Option<Instant>,
    pending: bool,
}

impl Frames {
    /// At `now`, with a scroll `signal` or not: true if a measure goes now.
    fn tick(&mut self, now: Instant, signal: bool) -> bool {
        self.pending |= signal;
        let go = self.pending && self.last.is_none_or(|t| now >= t + FRAME);
        if go {
            (self.pending, self.last) = (false, Some(now));
        }
        go
    }

    /// Milliseconds until a pending measure may go (INFINITE when none is pending).
    fn wait(&self, now: Instant) -> u32 {
        match (self.pending, self.last) {
            (true, Some(t)) => (t + FRAME).saturating_duration_since(now).as_millis() as u32,
            (true, None) => 0,
            _ => u32::MAX,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_without_a_target_is_ignored() {
        FOLLOWED.set(0);
        for event in [EVENT_SYSTEM_SCROLLINGSTART, EVENT_SYSTEM_SCROLLINGEND, EVENT_OBJECT_VALUECHANGE] {
            unsafe { on_event(HWINEVENTHOOK::default(), event, HWND::default(), OBJID_VSCROLL.0, 0, 0, 0) };
            assert!(!SCROLLED.take(), "unrelated scroll {event}");
        }
    }

    #[test]
    fn a_scroll_is_measured_at_most_once_a_frame_and_its_last_signal_is_kept() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut f = Frames::default();
        assert!(!f.tick(t, false), "no scroll");
        assert_eq!(f.wait(t), u32::MAX);
        assert!(f.tick(ms(0), true), "the first signal at once");
        assert!(!f.tick(ms(5), true), "another within the frame waits");
        assert!(!f.tick(ms(9), true));
        assert_eq!(f.wait(ms(10)), 6);
        assert!(f.tick(ms(16), false), "and goes at the frame's end, signalled or not");
        assert!(!f.tick(ms(40), false), "once");
        assert_eq!(f.wait(ms(40)), u32::MAX);
        assert!(f.tick(ms(40), true), "a frame later: at once again");
    }

    #[test]
    fn the_exact_place_is_taken_once_the_window_is_still_for_150_ms() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut s = Settle::default();
        assert!(!s.due(t));
        assert_eq!(s.wait(t), u32::MAX, "nothing due: wait for messages only");
        // A drag: a move every 16 ms puts it off.
        for n in [0, 16, 32, 48] {
            s.moved(ms(n));
            assert!(!s.due(ms(n + 10)));
        }
        assert_eq!(s.wait(ms(100)), 98);
        assert!(!s.due(ms(197)));
        assert!(s.due(ms(198)), "150 ms after the last move");
        assert!(!s.due(ms(300)), "once");
        assert_eq!(s.wait(ms(300)), u32::MAX);
    }
}
