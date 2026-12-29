//! The panel beside the pill, and the commands its page calls: Accept, Dismiss, closing, its layout, and the selection's
//! Replace, Copy and Rewrite.
//!
//! The page shows the newest update (keeping its list, buttons off, while the text is rechecked). Rust decides when the panel
//! opens (a pill click) and closes: another pill click, a press outside it or Escape (`watch_dismiss`), the pill hidden, another field (the session's Idle focus update), or an
//! Accept whose recheck finished with nothing left. It emits `panel-open` / `panel-close`; the page plays the grow or shrink,
//! and after the shrink calls `close_panel`, which hides the window.
//!
//! The check shortcut opens it in selection mode (`open_selection`): the selection's fixes as a preview of the fixed text, beside
//! the pill (or the pointer when there is none) and staying there. It closes on a pill click, a press outside it, Escape, its Close button, a Replace, or
//! the writer's window leaving the front; closing stops a rewrite in progress.

use crate::place::{self, Placed};
use crate::models;
use crate::settings::{GrammarModel, Settings};
use crate::state::{App, Checks};
use crate::cards::Cards;
use crate::windows::{Card, Overlay};
use nitpicky_engine::decode::Mode as RewriteMode;
use nitpicky_engine::edits::{span_edits, Suggestion};
use nitpicky_engine::rewrite::{Hook, Options, PartAt, Rewritten};
use nitpicky_win::field::{Rect, Window};
use nitpicky_win::apply::ApplyError;
use nitpicky_win::select::Selected;
use nitpicky_win::session::{Status, Update};
use nitpicky_server::{Mode, Status as ServerStatus};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewWindow};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, GetWindowRect, IsWindowVisible};

/// How often an open panel looks for a press outside it or Escape: shorter than any press held by hand (the bit that remembers a
/// shorter one can be taken by another program: `pressed`).
const DISMISS_EVERY: std::time::Duration = std::time::Duration::from_millis(10);

/// How often an open selection panel looks at the foreground window.
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_millis(200);

pub struct Panel {
    win: WebviewWindow,
    /// The panel's and the pill's windows, kept here (`hwnd()` waits on the main thread).
    hwnd: isize,
    pill_hwnd: isize,
    /// A dismiss watch is running (`watch_dismiss`): one at a time. Cleared under `s`.
    watching: AtomicBool,
    /// --test-report-layout: print each button's centre on stdout once the panel is up.
    report: bool,
    s: Mutex<Shown>,
    /// The selection the open selection panel shows (None when it isn't one): Replace and Rewrite use it.
    selected: Mutex<Option<Selected>>,
    /// The checks a rewrite in progress runs on: a settings restart puts new checks in place meanwhile, and closing the panel
    /// must stop the rewrite on the old ones.
    /// With the run's number: one that was stopped, and only now ends, doesn't clear the next one's.
    rewriting: Mutex<Option<(u64, Arc<dyn Checks>)>>,
    runs: AtomicU64,
}

#[derive(Clone)]
struct Shown {
    open: bool,
    /// The last thing done in the panel was an Accept of a current item: it closes once that leaves 0 items.
    accepted: bool,
    /// Where the pill is now (None while hidden): the panel opens beside it.
    pill: Option<Placed>,
    /// Selection mode.
    selection: Option<Sel>,
    /// Selection panels opened so far: each one's id.
    opened: u64,
    /// The newest update's item ids (none while rechecking).
    ids: Vec<u64>,
    /// The page's height in CSS pixels (it reports every change), and where the panel is now (with its monitor's scale).
    height: f64,
    at: PhysicalPosition<i32>,
    scale: f64,
    /// The side of the pill the open panel is on: kept while its content still fits there (place::panel_spot).
    side: Option<place::Side>,
    /// The writer's window and where it was when `pill` and `at` were last placed or moved (follow.rs): a move shifts them by
    /// the difference.
    window: Option<Window>,
}

/// An open selection panel: where it was opened (it stays there as the pill moves), the writer's window it belongs to (it closes
/// once another is in front), and its id (so a late close or Replace can't close a newer one).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sel {
    at: Placed,
    hwnd: isize,
    id: u64,
    /// Hidden while its rewrite runs on (`watch`).
    away: Away,
}

/// A selection panel hidden mid-rewrite: the rewrite goes on, and the panel comes back to it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Away {
    No,
    /// Dismissed by a press outside, the writer's window still in front: back once the rewrite ends.
    Waiting,
    /// The writer's window lost the front: back once it is in front again.
    Left,
}

/// The foreground watch's verdict (`watch`).
#[derive(Debug, PartialEq)]
enum Watch {
    Keep,
    Close,
    /// Hide it, the rewrite going on.
    Away,
    /// Show it again.
    Back,
    /// It isn't the selection panel any more: the watch ends.
    Stop,
}

impl Shown {
    /// An Accept of an id the session no longer has (gone in a recheck) does nothing, so it doesn't count.
    fn accept(&mut self, id: u64) {
        self.accepted = self.ids.contains(&id);
    }
}

/// `panel-open`'s payload: where the pill is, relative to the panel's top-left, in CSS pixels (the panel grows out of that
/// point), and in selection mode what to show.
#[derive(Serialize, Clone)]
struct Origin {
    x: f64,
    y: f64,
    /// Which side of the pill the panel opened on ("above", "below", "left", "right"): the page slides in from it.
    side: &'static str,
    selection: Option<View>,
}

/// The selection panel's content: the selected text, the fixed text (a preview, in parts so the page can mark each fix), and
/// the number of fixes; or only `notice` (why there is nothing to check).
#[derive(Serialize, Clone, Debug)]
struct View {
    original: String,
    fixed: String,
    parts: Vec<Part>,
    fixes: usize,
    notice: Option<String>,
    /// The opt-in extra buttons that are on (`Settings::selection_extras`), and the action to start at once (a click on the selection
    /// row's button, or the pill's Rewrite): set by `open_selection`.
    extras: Vec<&'static str>,
    rewrite_enabled: bool,
    start: Option<String>,
}

/// A run of the fixed text: `was` is what a fix replaced (None for text left as it was).
#[derive(Serialize, Clone, Debug)]
struct Part {
    text: String,
    was: Option<String>,
}

/// The view of a selection's text and its fixes (in order, positions in characters), or of why there is none. A fix that
/// overlaps the one before, runs backwards or past the end is skipped (it runs under the panel's lock: never a panic).
fn view(found: Result<(String, Vec<Suggestion>), String>) -> View {
    let (original, fixes) = match found {
        Ok(f) => f,
        Err(notice) => return View { original: String::new(), fixed: String::new(), parts: vec![], fixes: 0, notice: Some(notice), extras: vec![], rewrite_enabled: true, start: None },
    };
    let chars: Vec<char> = original.chars().collect();
    let mut end = 0;
    let fixes: Vec<_> = fixes
        .into_iter()
        .filter(|f| {
            let ok = f.start >= end && f.start <= f.end && f.end <= chars.len();
            if ok {
                end = f.end;
            }
            ok
        })
        .collect();
    let (mut parts, mut at) = (vec![], 0);
    for f in &fixes {
        if f.start > at {
            parts.push(Part { text: chars[at..f.start].iter().collect(), was: None });
        }
        parts.push(Part { text: f.replacement.clone(), was: Some(chars[f.start..f.end].iter().collect()) });
        at = f.end;
    }
    if at < chars.len() {
        parts.push(Part { text: chars[at..].iter().collect(), was: None });
    }
    let fixed = parts.iter().map(|p| p.text.as_str()).collect();
    View { original, fixed, parts, fixes: fixes.len(), notice: None, extras: vec![], rewrite_enabled: true, start: None }
}

/// The action the selection panel starts at once: Rewrite, or an extra that is turned on; anything else is dropped (a stale or
/// made-up name from a page, or an extra that was switched off since the row showed it).
fn valid_start(start: Option<String>, extras: &[&str]) -> Option<String> {
    start.filter(|a| a == "rewrite" || extras.contains(&a.as_str()))
}

/// A button's centre in CSS pixels, from the page's layout report.
#[derive(Deserialize)]
pub struct Button {
    name: String,
    /// The suggestion it belongs to; none (null) for the panel's own buttons (Accept all, Never check this box...).
    id: Option<u64>,
    x: f64,
    y: f64,
}

impl Panel {
    /// `pill_hwnd`: the pill's window (a press on it is its own toggle, not a dismissal).
    pub fn new(win: WebviewWindow, pill_hwnd: isize, report: bool) -> tauri::Result<Panel> {
        let s = Shown { open: false, accepted: false, pill: None, selection: None, opened: 0, ids: vec![], height: 120.0, at: PhysicalPosition::new(0, 0), scale: 1.0, side: None, window: None };
        let hwnd = win.hwnd()?.0 as isize;
        Ok(Panel { win, hwnd, pill_hwnd, watching: AtomicBool::new(false), report, s: Mutex::new(s), selected: Mutex::new(None), rewriting: Mutex::new(None), runs: AtomicU64::new(0) })
    }

    fn selected(&self) -> MutexGuard<'_, Option<Selected>> {
        self.selected.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// From the update callback (under follow.rs's lock), with where the pill now is (None: hidden) and the writer's window
    /// then.
    pub fn on_update(&self, u: &Update, pill: Option<Placed>, window: Option<Window>) {
        let close = {
            let mut s = self.lock();
            let close = closes(&s, &pill, u);
            if let Some(at) = adopt(&mut s, pill, window) {
                let _ = self.win.set_position(self.kept_inside(at));
            }
            s.ids = u.items.iter().map(|i| i.id).collect();
            close && self.closing(&mut s)
        };
        if close {
            self.tell("panel-close", ());
        }
    }

    /// To the panel's page (it grows or shrinks) and the pill's (it stays solid while the panel is open, as the extension's).
    fn tell<S: Serialize + Clone>(&self, event: &str, payload: S) {
        let _ = self.win.emit_to("panel", event, payload.clone());
        let _ = self.win.emit_to("pill", event, payload);
    }

    /// The writer's window is at `window` now (follow.rs, under its lock): an open panel goes with it at once.
    pub fn follow(&self, window: Window) {
        let mut s = self.lock();
        if let Some(at) = follow(&mut s, window) {
            let _ = self.win.set_position(self.kept_inside(at));
        }
    }

    /// `at`, moved if need be so the panel is inside its monitor's work area (the writer's window may be dragged partly off the screen).
    /// `Shown::at` keeps the unclamped place, so the panel returns when the window does.
    fn kept_inside(&self, at: PhysicalPosition<i32>) -> PhysicalPosition<i32> {
        self.win.outer_size().map_or(at, |s| place::keep_inside(at, (s.width as i32, s.height as i32)))
    }

    /// The writer's window `hwnd` was minimized (follow.rs): an open panel beside its pill closes.
    pub fn park(&self, hwnd: isize) {
        let mut s = self.lock();
        let here = s.window.is_some_and(|w| w.hwnd == hwnd) && s.selection.is_none_or(|x| x.hwnd == hwnd);
        if here && self.closing(&mut s) {
            drop(s);
            self.tell("panel-close", ());
        }
    }

    /// While the panel is open (either mode), closes it on Escape or on a new mouse press outside it and the pill, like any
    /// popup. Polled, never hooked: nothing is taken from the app the press or the key goes to. Called after `open` is set and
    /// the lock let go; the watch ends (under the lock, so a panel opened right then starts another) once none is open.
    fn watch_dismiss(self: &Arc<Self>) {
        if self.watching.swap(true, SeqCst) {
            return;
        }
        let panel = self.clone();
        std::thread::spawn(move || {
            let mut was = [false; 4];
            // (a button was pressed, Escape was pressed) since the last look; all four are asked every time.
            let mut look = || {
                let keys = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_ESCAPE];
                let new: [bool; 4] = std::array::from_fn(|i| pressed(&mut was[i], unsafe { GetAsyncKeyState(keys[i].0.into()) }));
                (new[0] || new[1] || new[2], new[3])
            };
            look(); // whatever opened the panel doesn't count
            loop {
                std::thread::sleep(DISMISS_EVERY);
                let (press, escape) = look();
                let mut s = panel.lock();
                if !s.open {
                    panel.watching.store(false, SeqCst);
                    return;
                }
                let gone = escape || (press && dismisses(cursor(), rect_of(panel.hwnd), rect_of(panel.pill_hwnd)));
                // A press elsewhere mid-rewrite hides the selection panel; Escape still ends it.
                let keep = !escape && panel.is_rewriting();
                if let (true, Some(x)) = (gone && keep, &mut s.selection) {
                    x.away = Away::Waiting;
                    if panel.hide(&mut s) {
                        drop(s);
                        panel.tell("panel-close", ());
                    }
                } else if gone && panel.closing(&mut s) {
                    drop(s);
                    panel.tell("panel-close", ());
                }
            }
        });
    }

    /// Whether the panel is open (either mode): the selection row stays hidden meanwhile (cards.rs).
    pub fn is_open(&self) -> bool {
        self.lock().open
    }

    /// A pill click: opens the panel beside the pill, or closes it if open.
    pub fn toggle(self: &Arc<Self>) {
        let mut s = self.lock();
        if brings_back(&s, unsafe { GetForegroundWindow() }.0 as isize) {
            return self.back(s);
        }
        // A hidden selection panel of another window ends (its rewrite too): the click is for this window's field.
        if !s.open && s.selection.is_some() {
            self.closing(&mut s);
        }
        if s.open {
            self.closing(&mut s);
            drop(s);
            self.tell("panel-close", ());
            return;
        }
        s.open = true;
        (s.accepted, s.side) = (false, None);
        match self.place(&mut s, None) {
            Some(origin) => {
                drop(s);
                self.tell("panel-open", origin);
                self.watch_dismiss();
            }
            None => s.open = false,
        }
    }

    /// The check shortcut's answer: the selection and its fixes, or why there are none. Opens the panel in selection mode beside
    /// the pill, or the pointer if the pill is hidden (a field read through the clipboard); an open panel shows it instead. It
    /// belongs to the window in front now: a helper thread closes it once another window is.
    pub fn open_selection(self: &Arc<Self>, found: Result<(Selected, Vec<Suggestion>), String>, start: Option<String>) {
        let hwnd = found.as_ref().map_or_else(|_| unsafe { GetForegroundWindow() }.0 as isize, |(sel, _)| sel.hwnd());
        let (selected, found) = match found {
            Ok((sel, fixes)) => (Some(sel.clone()), Ok((sel.text, fixes))),
            Err(e) => (None, Err(e)),
        };
        let mut s = self.lock();
        let anchor = s.pill.or_else(|| {
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            let pointer = Rect { left: p.x, top: p.y, width: 1, height: 1 };
            place::work_area_for(pointer).map(|(work, scale)| Placed { pill: pointer, work, scale })
        });
        let Some(anchor) = anchor else { return };
        if s.selection.is_some() {
            self.cancel_rewrite(); // the old selection's
        }
        *self.selected() = selected;
        s.opened += 1;
        let id = s.opened;
        (s.open, s.accepted, s.selection, s.side) = (true, false, Some(Sel { at: anchor, hwnd, id, away: Away::No }), None);
        let mut shown = view(found);
        if let Some(app) = self.win.app_handle().try_state::<App>() {
            let settings = app.settings();
            shown.extras = settings.selection_extras();
            shown.rewrite_enabled = settings.rewrite_enabled;
        }
        shown.start = valid_start(start, &shown.extras).filter(|name| name != "rewrite" || shown.rewrite_enabled);
        match self.place(&mut s, Some(shown)) {
            Some(origin) => {
                drop(s);
                self.tell("panel-open", origin);
                self.watch_dismiss();
                let panel = self.clone();
                std::thread::spawn(move || panel.watch_foreground(id));
            }
            None => (s.open, s.selection) = (false, None),
        }
    }

    /// Selection panel `id`'s foreground watch: closes it once another window is in front (hides it while its rewrite runs, and
    /// shows it again once the writer's window is back in front); ends when it closes.
    fn watch_foreground(self: &Arc<Self>, id: u64) {
        loop {
            std::thread::sleep(WATCH_EVERY);
            let fg = unsafe { GetForegroundWindow() }.0 as isize;
            let mut s = self.lock();
            match watch(&mut s.selection, id, fg, self.is_rewriting()) {
                Watch::Keep => {}
                Watch::Close => {
                    drop(s);
                    self.close_selection(id);
                    return;
                }
                Watch::Away => {
                    if self.hide(&mut s) {
                        drop(s);
                        self.tell("panel-close", ());
                    }
                }
                Watch::Back => self.back(s),
                Watch::Stop => return,
            }
        }
    }

    fn rewriting(&self) -> MutexGuard<'_, Option<(u64, Arc<dyn Checks>)>> {
        self.rewriting.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_rewriting(&self) -> bool {
        self.rewriting().is_some()
    }

    /// Marks the panel closed without ending the selection (or its rewrite). True if it was open.
    fn hide(&self, s: &mut Shown) -> bool {
        let was = s.open;
        (s.open, s.accepted) = (false, false);
        was
    }

    /// Shows the hidden selection panel again where it was, as its page left it (the rewrite's result, or still rewriting).
    fn back(self: &Arc<Self>, mut s: MutexGuard<'_, Shown>) {
        if let Some(x) = &mut s.selection {
            x.away = Away::No;
        }
        s.open = true;
        match self.place(&mut s, None) {
            Some(origin) => {
                drop(s);
                self.tell("panel-back", origin);
                self.watch_dismiss();
            }
            None => s.open = false,
        }
    }

    /// Closes selection panel `id` if it is still the open one (a Replace done, its Close button, the writer gone elsewhere).
    fn close_selection(&self, id: u64) {
        let mut s = self.lock();
        if s.selection.is_some_and(|x| x.id == id) && self.closing(&mut s) {
            drop(s);
            self.tell("panel-close", ());
        }
    }

    /// Stops the selection's rewrite, if one runs: on the checks it started on.
    fn cancel_rewrite(&self) {
        let started = self.rewriting().take();
        if let Some(c) = started.map(|(_, c)| c).or_else(|| self.win.app_handle().try_state::<App>().and_then(|a| a.checks())) {
            c.cancel_rewrite();
        }
        self.tell("rewrite-progress", None::<Progress>); // at once: the request under way may take a while to end
    }

    /// Marks the panel closed (its page then shrinks it and calls `close_panel`). True if it was open.
    fn closing(&self, s: &mut Shown) -> bool {
        let was = s.open;
        s.open = false;
        s.accepted = false;
        if s.selection.take().is_some() {
            self.cancel_rewrite();
        }
        was
    }

    /// Sizes and moves the panel beside the pill (in selection mode, where it was opened) and shows it; None while the pill is
    /// hidden. `selection`: what the selection panel shows, for the page.
    fn place(&self, s: &mut Shown, selection: Option<View>) -> Option<Origin> {
        let Placed { pill, work, scale } = s.selection.map(|x| x.at).or(s.pill)?;
        // A move can precede the next field update (or there may be no field in selection mode).
        let (work, scale) = place::work_area_for(pill).unwrap_or((work, scale));
        let spot = place::panel_spot(pill, (s.height * scale).ceil() as i32, work, scale, s.side);
        let (at, height) = (spot.at, spot.height);
        let size = PhysicalSize::new(place::panel_width(scale).min(work.width) as u32, height as u32);
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        let shown = self.win.set_position(at).and_then(|_| self.win.set_size(size)).and_then(|_| crate::windows::place(&self.win, at));
        if let Err(e) = shown {
            eprintln!("the panel couldn't be shown: {e}");
            return None;
        }
        (s.at, s.scale, s.side) = (at, scale, Some(spot.side));
        let centre = |p: i32, size: i32, a: i32| (p + size / 2 - a) as f64 / scale;
        Some(Origin { x: centre(pill.left, pill.width, at.x), y: centre(pill.top, pill.height, at.y), side: spot.side.name(), selection })
    }
}

/// The writer's window is at `window` now: the pill's anchor (and a selection panel's, if it is this window's) moves by the
/// difference from where it was, and so does the open panel, whose new place this returns. By place, not by step: the same
/// move seen twice moves nothing twice; another window's moves change nothing.
fn follow(s: &mut Shown, window: Window) -> Option<PhysicalPosition<i32>> {
    let was = s.window.filter(|w| w.hwnd == window.hwnd && w.rect != window.rect)?;
    let d = was.offset(window.rect);
    s.window = Some(window);
    if let Some(p) = &mut s.pill {
        p.pill = p.pill.shifted(d);
    }
    let selection = s.selection.as_mut();
    let moves = match selection {
        Some(x) if x.hwnd == window.hwnd => {
            x.at.pill = x.at.pill.shifted(d);
            true
        }
        Some(_) => false,
        None => true,
    };
    if !s.open || !moves {
        return None;
    }
    s.at = PhysicalPosition::new(s.at.x + d.0, s.at.y + d.1);
    Some(s.at)
}

/// An update's pill placement and the window's place then: an open panel first follows a move the hook hasn't shown yet (a
/// step of a drag: it must not be dropped), returning its new place; then both are taken as they are.
fn adopt(s: &mut Shown, pill: Option<Placed>, window: Option<Window>) -> Option<PhysicalPosition<i32>> {
    let at = window.and_then(|w| follow(s, w));
    // A selection has its own anchor, but follows its owner's monitor across a snap.
    if let (Some(sel), Some(p), Some(w)) = (&mut s.selection, pill, window) {
        if sel.hwnd == w.hwnd {
            (sel.at.work, sel.at.scale) = (p.work, p.scale);
        }
    }
    (s.pill, s.window) = (pill, window);
    at
}

/// Whether `u` closes the open panel, `pill` being where the pill now is (None: hidden for no field, a skipped one or a
/// pause). Another field shows as the session's Idle focus update (it compares the element, not its rect, so a moved window
/// or a growing box keeps the panel). An Accept closes it once its recheck finished with nothing left (while rechecking, the
/// session sends 0 items with Checking).
///
/// Updates never close a selection panel: before a field's first read every update says Idle (and the shortcut can come then),
/// and its text may be in a field with no pill (one read through the clipboard). The foreground watch (`left`) closes it.
fn closes(s: &Shown, pill: &Option<Placed>, u: &Update) -> bool {
    if s.selection.is_some() {
        return false;
    }
    s.open && (pill.is_none() || u.status == Status::Idle || (s.accepted && u.items.is_empty() && matches!(u.status, Status::Done { .. })))
}

/// Whether a key or button with `GetAsyncKeyState` value `v` was newly pressed, `was` being whether it was down at the last
/// look: down now and not then, or pressed since the last call (a tap shorter than a poll; any program's call
/// clears that bit, seen in practice, so it is only a help).
fn pressed(was: &mut bool, v: i16) -> bool {
    let down = v < 0;
    let new = !*was && (down || v & 1 != 0);
    *was = down;
    new
}

/// Whether a press at `at` is outside the panel and the pill (None: hidden).
fn dismisses((x, y): (i32, i32), panel: Option<Rect>, pill: Option<Rect>) -> bool {
    let inside = |r: Option<Rect>| r.is_some_and(|r| x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height);
    !inside(panel) && !inside(pill)
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Where window `w` is, if visible.
fn rect_of(w: isize) -> Option<Rect> {
    let (hwnd, mut r) = (HWND(w as *mut _), RECT::default());
    let shown = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
    shown.then(|| Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
}

/// Whether a pill click with `fg` in front brings back the hidden selection panel (its writer's window is in front).
fn brings_back(s: &Shown, fg: isize) -> bool {
    !s.open && s.selection.is_some_and(|x| x.hwnd == fg)
}

/// For selection panel `id`'s foreground watch, with `fg` in front and a rewrite running or not: what to do with it (and its
/// `away`, updated). Another window in front closes it, or hides it mid-rewrite; a hidden one comes back once the writer's window
/// is in front again, or (dismissed by a press, the writer still there) once the rewrite ends. No window in front (0, for a
/// moment while one is activated) changes nothing.
// ponytail: another field in the writer's window keeps it open; Replace's guards refuse there anyway.
fn watch(open: &mut Option<Sel>, id: u64, fg: isize, rewriting: bool) -> Watch {
    let Some(x) = open.as_mut().filter(|x| x.id == id) else { return Watch::Stop };
    let front = fg == x.hwnd;
    let (away, verdict) = match x.away {
        _ if fg == 0 => (x.away, Watch::Keep),
        Away::No if front => (Away::No, Watch::Keep),
        Away::No if rewriting => (Away::Left, Watch::Away),
        Away::No => (Away::No, Watch::Close),
        _ if !front => (Away::Left, Watch::Keep),
        Away::Waiting if rewriting => (Away::Waiting, Watch::Keep),
        _ => (Away::No, Watch::Back),
    };
    x.away = away;
    verdict
}

/// Opt-in sharing: with it on, a dismissed suggestion goes to the overlay page (the one page that sends) as a `feedback` event (feedback.rs); nothing
/// otherwise. Read before the suggestion goes (the item is gone from the session after).
fn share_dismissed(app: &AppHandle, id: u64) {
    let Some(state) = app.try_state::<App>() else { return };
    if let Some(e) = crate::feedback::event(&state.settings(), state.shown_item(id), "rejected") {
        let _ = app.emit_to("overlay", "feedback", e);
    }
}

/// An accepted suggestion is reported once, when its fix has gone in (main.rs's update callback settles it); an accept whose apply fails reports nothing.
fn share_accepted(app: &AppHandle, id: u64) {
    let (Some(state), Some(pending)) = (app.try_state::<App>(), app.try_state::<Arc<crate::feedback::Pending>>()) else { return };
    if let Some(e) = crate::feedback::event(&state.settings(), state.shown_item(id), "accepted") {
        pending.accepted(id, e);
    }
}

/// The list "See what's been sent", newest first.
#[tauri::command(async)]
pub fn feedback_sent(file: State<'_, SettingsFile>) -> Vec<serde_json::Value> {
    crate::feedback::load_sent(&crate::feedback::sent_path(&file.0))
}

/// A report the overlay page sent: added to the front of the list, stamped here.
#[tauri::command(async)]
pub fn feedback_sent_add(report: serde_json::Value, file: State<'_, SettingsFile>) -> Result<(), String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    crate::feedback::add_sent(&crate::feedback::sent_path(&file.0), report, now)
}

/// "Clear list".
#[tauri::command(async)]
pub fn feedback_sent_clear(file: State<'_, SettingsFile>) -> Result<(), String> {
    crate::feedback::clear_sent(&crate::feedback::sent_path(&file.0))
}

#[tauri::command]
pub fn accept(id: u64, app: AppHandle, panel: State<'_, Arc<Panel>>, overlay: State<'_, Arc<Overlay>>) {
    share_accepted(&app, id);
    panel.lock().accept(id);
    overlay.accepted(id);
    if let Some(state) = app.try_state::<App>() {
        state.accept(id);
    }
}

/// The accept shortcut: what the card's Accept does, then the card goes.
pub fn accept_fix(app: &AppHandle, id: u64) {
    if let (Some(panel), Some(overlay), Some(cards)) = (app.try_state::<Arc<Panel>>(), app.try_state::<Arc<Overlay>>(), app.try_state::<Arc<Cards>>()) {
        accept(id, app.clone(), panel, overlay);
        cards.close();
    }
}

/// The panel's "Show unsure fixes": the ones the engine isn't sure of join the list, or leave it.
#[tauri::command]
pub fn show_unsure(on: bool, app: State<'_, App>) {
    app.unsure(on);
}

/// Dismiss, from the panel or the card: the suggestion goes at once and is kept (settings: `ignored`) under its key, hidden across restarts until
/// the words around it change. Off the main thread: it saves the settings file.
#[tauri::command(async)]
pub fn dismiss(id: u64, quiet: Option<bool>, app: AppHandle, panel: State<'_, Arc<Panel>>, file: State<'_, SettingsFile>) {
    // quiet: the card's Done after "Report as wrong", which has already sent its report.
    if quiet != Some(true) {
        share_dismissed(&app, id);
    }
    panel.lock().accepted = false;
    if let Some(state) = app.try_state::<App>() {
        if let Err(why) = state.dismiss_for_good(&file.0, id) {
            state.add_notice(why);
        }
    }
}

/// Add to dictionary, from a spelling suggestion's panel row or card: its word is kept in the settings and never flagged or changed again.
#[tauri::command(async)]
pub fn add_word(id: u64, app: AppHandle, panel: State<'_, Arc<Panel>>, file: State<'_, SettingsFile>) -> Result<(), String> {
    panel.lock().accepted = false;
    app.try_state::<App>().ok_or(STARTING)?.add_word(&file.0, id)
}

/// "Never check this box", from the card or the panel: the field in front is kept in the settings by its identity and checking stops there at once.
/// Refused with why when the box has no identity to tell it from the others in its app.
#[tauri::command(async)]
pub fn never_box(app: AppHandle, file: State<'_, SettingsFile>) -> Result<(), String> {
    app.try_state::<App>().ok_or(STARTING)?.never_box(&file.0)
}

/// The card page (Card.svelte) reports its height for fix `id`, on every change: the window is sized, placed by the underline
/// and shown (windows.rs `Card::laid_out`).
#[tauri::command]
pub fn card_layout(id: u64, height: f64, card: State<'_, Arc<Card>>) {
    card.laid_out(id, height);
}

/// The card's Accept or Dismiss was clicked (their own commands ran first), or the page closes it: the card shrinks away.
#[tauri::command]
pub fn card_close(cards: State<'_, Arc<Cards>>) {
    cards.close();
}

/// The card's Next: a card for the next suggestion.
#[tauri::command]
pub fn card_next(id: u64, cards: State<'_, Arc<Cards>>) {
    cards.next(id);
}

/// After the card page's shrink: hides the window, unless a card opened again meanwhile.
#[tauri::command]
pub fn card_hidden(card: State<'_, Arc<Card>>) {
    card.hidden();
}

/// After the page's shrink: hides the window, unless a pill click opened the panel again meanwhile.
#[tauri::command]
pub fn close_panel(panel: State<'_, Arc<Panel>>) {
    if !panel.lock().open {
        let _ = crate::windows::hide(&panel.win);
    }
}

/// The page's natural height (CSS pixels) and its buttons' centres (in list order), on every change. While open the panel is
/// resized to fit (at most the work area; the page scrolls), and under --test-report-layout it prints `layout`, then each
/// button as `button <name> <id> <x> <y>` in physical screen pixels, then `dimmed <id> ...`: the items shown dimmed (their words
/// changed since their check).
#[tauri::command]
pub fn layout(height: f64, buttons: Vec<Button>, dimmed: Option<Vec<u64>>, panel: State<'_, Arc<Panel>>) {
    let mut s = panel.lock();
    s.height = height.max(40.0);
    if !s.open || panel.place(&mut s, None).is_none() {
        return;
    }
    if panel.report {
        crate::say("layout");
        for b in buttons {
            crate::say(&format!("button {} {} {} {}", b.name, b.id.map_or("-".to_string(), |i| i.to_string()), s.at.x + (b.x * s.scale).round() as i32, s.at.y + (b.y * s.scale).round() as i32));
        }
        let ids: Vec<String> = dimmed.unwrap_or_default().iter().map(u64::to_string).collect();
        crate::say(&format!("dimmed {}", ids.join(" ")));
    }
}

/// The checks, to call outside the state lock.
fn checks(app: &AppHandle) -> Result<Arc<dyn Checks>, String> {
    app.try_state::<App>().and_then(|s| s.checks()).ok_or_else(|| "The checks aren't running.".to_string())
}

const GONE: &str = "The selection is gone. Select the text and press the shortcut again.";

/// The selection panel's Replace: `text` (the fixed or rewritten text) over the selection, if it is still there. Closes the panel
/// once it went in. Off the main thread (async): it waits for the writer's app.
#[tauri::command(async)]
pub fn replace_selection(text: String, app: AppHandle, panel: State<'_, Arc<Panel>>) -> Result<(), String> {
    // Under one lock (the order open_selection takes them in): the id and the selection are the same panel's.
    let (id, sel) = {
        let s = panel.lock();
        (s.selection.map(|x| x.id), panel.selected().clone())
    };
    let (Some(id), Some(sel)) = (id, sel) else { return Err(GONE.into()) };
    checks(&app)?.replace_selection(&sel, &text).map_err(|e| e.message())?;
    // Only this one: the shortcut may have opened another meanwhile.
    panel.close_selection(id);
    Ok(())
}

/// The selection row's button (SelBar.svelte): the row goes and the panel opens in selection mode with `action` started (Rewrite, or
/// an extra that is turned on; anything else only opens the panel). The same read and check as the shortcut's.
#[tauri::command]
pub fn selbar_action(action: String, app: AppHandle, bar: State<'_, Arc<crate::windows::SelBar>>) {
    bar.hide();
    crate::shortcut::check_with(&app, Some(action), false);
}

/// The selection row's page reports its size (CSS pixels): Rust sizes, places and shows the window.
#[tauri::command]
pub fn selbar_layout(width: f64, height: f64, bar: State<'_, Arc<crate::windows::SelBar>>) {
    bar.laid_out(width, height);
}

/// The panel's "Use selected text", for a field that can't say what is selected (no selection pattern): the writer's click is the
/// ask for the copy (Ctrl+C to the app in front, then the same check and panel as the shortcut's).
#[tauri::command]
pub fn use_selected_text(app: AppHandle) {
    crate::shortcut::check_with(&app, None, true);
}

/// Read aloud (voice.rs): the text goes to the hidden voice window with the voice setting; its progress comes back as `voice-state`.
/// Async: the first ask makes the window.
#[tauri::command(async)]
pub fn read_aloud(text: String, app: AppHandle, voice: State<'_, Arc<crate::voice::Voice>>) -> Result<(), String> {
    let settings = app.try_state::<App>().map(|a| a.settings()).ok_or(STARTING)?;
    voice.say(crate::voice::request(&settings, &text)?)
}

/// Both commands take the same lock as say(), which can be waiting for webview creation.
#[tauri::command(async)]
pub fn stop_reading(voice: State<'_, Arc<crate::voice::Voice>>) {
    voice.stop();
}

/// The voice window's page is listening (the first ask waits for this).
#[tauri::command(async)]
pub fn voice_ready(voice: State<'_, Arc<crate::voice::Voice>>) {
    voice.ready();
}

/// The voice window's progress, passed on to every page (the panel's button, the word card's play button).
#[tauri::command]
pub fn voice_state(state: String, app: AppHandle) {
    if let Some(state) = crate::voice::known_state(&state) {
        let _ = app.emit("voice-state", state);
    }
}

/// The word card's page reports its height in CSS pixels (every change): Rust sizes, places and shows the window.
#[tauri::command]
pub fn word_layout(height: f64, card: State<'_, Arc<crate::windows::WordCard>>) {
    card.laid_out(height);
}

/// The word card's own Close button.
#[tauri::command]
pub fn word_close(card: State<'_, Arc<crate::windows::WordCard>>) {
    card.close();
}

/// A synonym chip on the word card: `replacement` (the page has matched the capitals, as the extension does) over `word`, the double-clicked
/// word, if it is still exactly the field's selection. The same replace as the panel's, with its guards. The card closes once it went in
/// (the extension closes it at the click); a refusal leaves it open, saying why.
#[tauri::command(async)]
pub fn swap_word(word: String, replacement: String, app: AppHandle, card: State<'_, Arc<crate::windows::WordCard>>) -> Result<(), String> {
    let checks = checks(&app)?;
    let sel = checks.selection()?;
    let text = (sel.via == nitpicky_win::select::Via::Field).then(|| crate::words::swap_text(&sel.text, &word, &replacement)).flatten();
    let Some(text) = text else { return Err("The word isn't where it was, so it wasn't replaced.".into()) };
    checks.replace_selection(&sel, &text).map_err(|e| e.message())?;
    card.close();
    Ok(())
}

/// The selection panel's Close button.
#[tauri::command]
pub fn close_selection(panel: State<'_, Arc<Panel>>) {
    let id = panel.lock().selection.map(|x| x.id);
    if let Some(id) = id {
        panel.close_selection(id);
    }
}

/// The selection panel's Keep finished parts: the rewrite stops (the page already has the parts that are done), the panel stays.
#[tauri::command(async)]
pub fn stop_rewrite(panel: State<'_, Arc<Panel>>) {
    panel.cancel_rewrite();
}

/// The selection panel's Copy, through nitpicky_win's clipboard: a normal entry, like any app's Copy.
#[tauri::command(async)]
pub fn copy_text(text: String) -> Result<(), String> {
    nitpicky_win::clip::set_text(&text).map_err(|e| e.message())
}

/// What the card's "Report as wrong" names besides the suggestion: the grammar model and the version. No model when it isn't ours (own model,
/// DeBERTa-large): its suggestions aren't ours to collect, and the card then has no Report.
#[derive(serde::Serialize)]
pub struct ReportFacts {
    model: Option<&'static str>,
    version: &'static str,
}

#[tauri::command(async)]
pub fn report_facts(app: AppHandle) -> Result<ReportFacts, String> {
    let model = app.try_state::<App>().map(|a| a.settings().grammar_model).ok_or(STARTING)?;
    Ok(ReportFacts { model: model.made_here().then(|| model.id()), version: env!("CARGO_PKG_VERSION") })
}

/// The Sources card's "Open" (a DOI link) and the word card's Wiktionary credit, in the default browser, only on the writer's click (link.rs refuses anything but
/// those kinds of link).
#[tauri::command(async)]
pub fn open_link(url: String) -> Result<(), String> {
    crate::link::open_in_browser(&url)
}

/// What the panel's Stats tab and the pill's word count count: the field's text as last read for a check, and the selection in it when the
/// field can say what is selected (never a copy). Local only: it goes to the page that asked and nowhere else.
#[derive(Serialize)]
pub struct FieldText {
    text: Option<String>,
    selection: Option<String>,
    /// How many of the field's suggestions overlap the selection (the pill says it after the count, as the extension's does).
    inside: usize,
}

/// The extension's `overlaps` (content.js): the suggestions sharing at least one character with `span` (characters of the read's text, as the items' places
/// are); 0 when the selection's place isn't known.
fn suggestions_inside(items: &[nitpicky_win::session::Item], span: Option<(usize, usize)>) -> usize {
    span.map_or(0, |(start, end)| items.iter().filter(|s| s.start < end && s.end > start).count())
}

#[tauri::command(async)]
pub fn field_text_now(app: AppHandle) -> Result<FieldText, String> {
    let checks = checks(&app)?;
    let selection = checks.peek_selection().filter(|s| s.readable && !s.text.trim().is_empty()).map(|s| s.text);
    let inside = match &selection {
        Some(_) => suggestions_inside(&app.try_state::<App>().map(|a| a.shown()).unwrap_or_default(), checks.selection_span()),
        None => 0,
    };
    Ok(FieldText { text: checks.text(), selection, inside })
}

/// The text of the field the selection panel's selection is in (Add citation reads it, to see whether a source is listed already).
/// Local only: it goes to the panel's page and nowhere else.
#[tauri::command(async)]
pub fn selection_field_text(app: AppHandle, panel: State<'_, Arc<Panel>>) -> Result<String, String> {
    let sel = panel.selected().clone().ok_or(GONE)?;
    checks(&app)?.field_text(&sel)
}

/// Add citation: `text` (the selection with its in-text citation) over the selection, then, when `reference` isn't empty, the reference
/// list entry at the end of the field (the extension's addCitation does both). Closes the panel once everything went in, unless `close` is
/// false (the page has something more to say, as when the reference can't be added to this field).
#[tauri::command(async)]
pub fn add_citation(text: String, reference: String, close: bool, app: AppHandle, panel: State<'_, Arc<Panel>>) -> Result<(), String> {
    let (id, sel) = {
        let s = panel.lock();
        (s.selection.map(|x| x.id), panel.selected().clone())
    };
    let (Some(id), Some(sel)) = (id, sel) else { return Err(GONE.into()) };
    let checks = checks(&app)?;
    cite(!reference.is_empty(), || checks.replace_selection(&sel, &text), || checks.append_to_field(&sel, &reference))?;
    if close {
        panel.close_selection(id);
    }
    Ok(())
}

/// The order of Add citation: the citation first (it is earlier in the text, and the selection is where it is read), then the reference at
/// the end. A reference that fails after the citation went in says so, and that Copy still gives the full reference.
fn cite(with_reference: bool, put_citation: impl FnOnce() -> Result<(), ApplyError>, put_reference: impl FnOnce() -> Result<(), ApplyError>) -> Result<(), String> {
    put_citation().map_err(|e| e.message())?;
    if with_reference {
        put_reference().map_err(|e| format!("The citation went in, but the reference list wasn't added: {} Use Copy to paste the reference where it belongs.", e.message()))?;
    }
    Ok(())
}

/// A rewrite for the panel: its text, why it failed the checks (if it did), its words in `parts` (`was` set where they differ from
/// the selection, so the page marks them), and what "Rewrite more" needs: whether this rewriter can (`can_more`) and each passage's
/// text (`chunks`, sent back to keep the passages it finds nothing different for). `forced`: passages "Rewrite more" changed.
#[derive(Serialize, Clone, Debug)]
pub struct RewriteView {
    text: String,
    problems: Vec<Vec<String>>,
    parts: Vec<Part>,
    can_more: bool,
    chunks: Vec<String>,
    forced: usize,
}

fn rewrite_view(original: &str, done: Rewritten) -> RewriteView {
    let parts = view(Ok((original.to_string(), span_edits(original, &done.text)))).parts;
    RewriteView { text: done.text, problems: done.problems, parts, can_more: done.can_force, chunks: done.chunks, forced: done.forced }
}

/// The selection panel's Rewrite: the selection through the rewriter, best of 4 unless Fast is chosen (the 4B, Best, is always best of 4).
#[tauri::command(async)]
pub fn rewrite_selection(app: AppHandle, panel: State<'_, Arc<Panel>>) -> Result<RewriteView, String> {
    let fast = app.try_state::<App>().is_some_and(|a| { let s = a.settings(); s.fast_rewrites && s.rewriter != "4b" });
    rewrite_panel(&app, &panel, Options { mode: if fast { RewriteMode::Retry } else { RewriteMode::Best4 }, ..Default::default() })
}

/// The panel's Rewrite more: the same selection, freer (Change: high, up to six tries), keeping `chunks` (the rewrite shown) where
/// nothing different is found. Only ever on a click.
#[tauri::command(async)]
pub fn rewrite_more_selection(chunks: Vec<String>, app: AppHandle, panel: State<'_, Arc<Panel>>) -> Result<RewriteView, String> {
    rewrite_panel(&app, &panel, Options { mode: RewriteMode::Force, fallback: chunks, ..Default::default() })
}

/// `rewrite-progress`'s payload, to the panel and the pill: the part a rewrite starts on. (`rewrite-share` then says how far it is, as the
/// words come.)
#[derive(Serialize, Clone)]
struct Progress {
    #[serde(flatten)]
    at: PartAt,
    live: Option<Live>,
}

/// A rewrite of several parts as it stands when one starts: the words done so far, marked (`done`), the writer's own words of the part now
/// in work (`doing`) and of those still to do (`rest`), and all of it as a finished rewrite (`view`), for Keep finished parts.
#[derive(Serialize, Clone)]
struct Live {
    done: Vec<Part>,
    doing: String,
    rest: String,
    view: RewriteView,
}

/// `rest` starts with the `len` bytes of the part in work.
fn live(original: &str, so_far: &Rewritten, rest: &str, len: usize) -> Live {
    let (was, now) = (original.strip_suffix(rest).unwrap_or(original), so_far.text.strip_suffix(rest).unwrap_or(&so_far.text));
    let done = view(Ok((was.to_string(), span_edits(was, now)))).parts;
    let (doing, rest) = rest.split_at_checked(len).unwrap_or((rest, ""));
    Live { done, doing: doing.into(), rest: rest.into(), view: rewrite_view(original, so_far.clone()) }
}

fn rewrite_panel(app: &AppHandle, panel: &Arc<Panel>, mut opts: Options) -> Result<RewriteView, String> {
    let text = panel.selected().as_ref().map(|s| s.text.clone()).ok_or(GONE)?;
    let c = checks(app)?;
    let run = panel.runs.fetch_add(1, SeqCst);
    *panel.rewriting() = Some((run, c.clone()));
    let first = !matches!(opts.mode, RewriteMode::Force);
    let (to, of) = (panel.clone(), text.clone());
    // A rewrite that was stopped, or that a newer one replaced, says nothing.
    let newest = move |p: &Panel| p.rewriting().as_ref().is_some_and(|r| r.0 == run);
    opts.on_part = Hook(Some(Arc::new(move |at, so_far, rest| {
        if newest(&to) {
            let live = (first && at.parts > 1).then(|| live(&of, so_far, rest, at.len));
            to.tell("rewrite-progress", Some(Progress { at, live }));
        }
    })));
    let to = panel.clone();
    opts.on_share = Hook(Some(Arc::new(move |share| {
        if newest(&to) {
            to.tell("rewrite-share", share);
        }
    })));
    let done = c.rewrite_as(&text, opts).map(|d| rewrite_view(&text, d));
    if panel.rewriting().take_if(|r| r.0 == run).is_some() {
        panel.tell("rewrite-progress", None::<Progress>);
    }
    done
}

/// The settings file in use (--settings, or %APPDATA%\nitpicky\settings.json).
pub struct SettingsFile(pub PathBuf);

const STARTING: &str = "Nitpicky is still starting. Try again in a moment.";

/// The exe of the last text box checked: the popup offers to add it to the apps list (by the time the writer opens it, the popup is in
/// front).
static RECENT: Mutex<Option<String>> = Mutex::new(None);

/// What the popup's Home says: the app of the last text box, whether it is checked, and how many suggestions it has.
#[derive(Serialize, Clone, Default, PartialEq, Debug)]
pub struct Now {
    pub app: Option<String>,
    pub checked: bool,
    pub suggestions: usize,
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);

/// From the update callback.
pub fn seen(u: &Update) {
    if let Some(f) = &u.field {
        *RECENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(f.app.clone());
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(now_of(f.app.as_str(), crate::place::pill_shows(u), u.items.len()));
    }
}

/// A field with no pill (an app that isn't checked, a pause) has no suggestions to count.
fn now_of(app: &str, checked: bool, items: usize) -> Now {
    Now { app: Some(app.to_string()), checked, suggestions: if checked { items } else { 0 } }
}

/// The last text box checked and its count, for Home. Cheap: it never waits on the server.
#[tauri::command]
pub fn now() -> Now {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// The popup's Escape.
#[tauri::command]
pub fn popup_close(app: AppHandle) {
    crate::popup::close(&app);
}

/// Get models and Change model folder: the setup window, which has the model steps.
#[tauri::command]
pub fn open_setup(app: AppHandle) {
    crate::popup::close(&app);
    crate::tray::show_models(&app);
}

/// Quit can wait for the update lock or a window. Keep the event loop free to service those requests.
#[tauri::command(async)]
pub fn quit_app(app: AppHandle) {
    crate::quit::begin(&app);
}

#[tauri::command]
pub fn recent_app() -> Option<String> {
    RECENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// The settings lock is shared with reconfiguration. A large dictionary also takes time to copy.
#[tauri::command(async)]
pub fn get_settings(app: AppHandle) -> Result<Settings, String> {
    app.try_state::<App>().map(|a| a.settings()).ok_or_else(|| STARTING.into())
}

/// The popup's change (only the fields it changed, so a stale copy can't undo the tray's Pause): refused with why, or
/// saved and applied, with the notices then. Off the main thread (async): a change of folder or model restarts the checks or
/// the server and waits for them, and the restart takes the update lock the forwarding thread holds while it sends messages to
/// the main thread.
#[tauri::command(async)]
pub fn save_settings(change: serde_json::Map<String, serde_json::Value>, app: AppHandle, file: State<'_, SettingsFile>) -> Result<Vec<String>, String> {
    let state = app.try_state::<App>().ok_or(STARTING)?;
    let was_on = state.settings().read_aloud;
    let notices = state.save_change(&file.0, change, |s| crate::shortcut::reregister(&app, s))?;
    // Read aloud turned on: the voice loads in the background now; turned off: its window (and the model's memory) goes.
    match crate::voice::on_change(was_on, state.settings().read_aloud) {
        Some(crate::voice::Change::Warm) => crate::voice::warm_if_on(&app),
        Some(crate::voice::Change::Release) => {
            if let Some(voice) = app.try_state::<Arc<crate::voice::Voice>>() {
                voice.release();
            }
        }
        None => {}
    }
    if let Some(themer) = app.try_state::<Arc<crate::theme::Themer>>() {
        themer.set(&app, state.settings().theme);
    }
    crate::tray::refresh(&app);
    Ok(notices)
}

/// What the popup shows of the running app, in plain words.
#[derive(Serialize)]
pub struct StatusView {
    checking: String,
    server: String,
    /// (model, how it is): ready, loading, not loaded, failed.
    models: Vec<(String, String)>,
    notices: Vec<String>,
    /// The grammar models that can't be used (their files are missing), and why.
    missing: Vec<(GrammarModel, String)>,
    /// DeBERTa-large is one of the choices here (`Settings::grammar_models`).
    deberta: bool,
    /// What still loads after the app's start (startup.rs); none once it is all there.
    starting: Vec<crate::startup::Step>,
    /// What didn't start and why (troubleshoot.rs): Home's rows, each with its page.
    failures: Vec<crate::troubleshoot::Failure>,
}

/// Off the main thread: asking the server takes up to 5 s.
#[tauri::command(async)]
pub fn status(app: AppHandle) -> StatusView {
    let Some(state) = app.try_state::<App>() else {
        return StatusView { checking: "Starting".into(), server: "Starting".into(), models: vec![], notices: vec![], missing: vec![], deberta: false, starting: crate::startup::steps(), failures: vec![] };
    };
    let status = state.server_status();
    let failures = crate::troubleshoot::failures(&app, status.as_ref().and_then(|s| s.models.as_deref()));
    let (server, models) = match status {
        None if crate::startup::loading(crate::startup::SERVER) => ("Starting", vec![]),
        None => ("Not running", vec![]),
        Some(ServerStatus { models: None, .. }) => ("Not answering (busy, or stopped)", vec![]),
        Some(ServerStatus { mode, models: Some(m) }) => (if mode == Mode::External { "Running (one that was already on port 8080)" } else { "Running" }, m),
    };
    let word = |s: String| match s.as_str() {
        "loaded" => "ready".into(),
        "unloaded" => "not loaded".into(),
        _ => s,
    };
    let loaded = models.into_iter().map(|(id, s)| (id, word(s))).collect();
    StatusView { checking: state.checking().into(), server: server.into(), models: loaded, notices: state.notices(), missing: models::missing(&state.settings()), deberta: state.settings().grammar_models().any(|m| m == GrammarModel::DebertaLarge), starting: crate::startup::steps(), failures }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nitpicky_win::session::Item;

    /// The redesigned panel reports buttons that belong to no suggestion (Accept all, Never check this box,
    /// Use selected text); the page sends their id as null. One such button must not make the whole layout report (the panel's
    /// height) fail to arrive.
    #[test]
    fn a_layout_report_with_a_button_of_no_suggestion_is_read() {
        let buttons: Vec<Button> = serde_json::from_str(r#"[{"name":"accept","id":3,"x":1.0,"y":2.0},{"name":"accept-all","id":null,"x":5.0,"y":6.0}]"#)
            .expect("a null id is a button of no suggestion");
        assert_eq!(buttons[0].id, Some(3));
        assert_eq!(buttons[1].id, None);
    }

    #[test]
    fn home_counts_suggestions_only_for_a_checked_app() {
        assert_eq!(now_of("notepad.exe", true, 3), Now { app: Some("notepad.exe".into()), checked: true, suggestions: 3 });
        // An app that isn't checked (or a pause) shows no count, whatever the items were.
        assert_eq!(now_of("code.exe", false, 3), Now { app: Some("code.exe".into()), checked: false, suggestions: 0 });
        assert_eq!(Now::default().app, None);
    }

    #[test]
    fn add_citation_puts_the_citation_in_first_then_the_reference_at_the_end() {
        let log = std::cell::RefCell::new(vec![]);
        let said = |s: &'static str| {
            log.borrow_mut().push(s);
            Ok(())
        };
        assert_eq!(cite(true, || said("cite"), || said("reference")), Ok(()));
        assert_eq!(*log.borrow(), ["cite", "reference"]);
    }

    #[test]
    fn a_source_already_listed_adds_only_the_citation() {
        let log = std::cell::RefCell::new(vec![]);
        let said = |s: &'static str| {
            log.borrow_mut().push(s);
            Ok(())
        };
        assert_eq!(cite(false, || said("cite"), || said("reference")), Ok(()));
        assert_eq!(*log.borrow(), ["cite"]);
    }

    #[test]
    fn no_reference_goes_in_when_the_citation_did_not() {
        let log = std::cell::RefCell::new(vec![]);
        let result = cite(true, || Err(ApplyError::TextChanged), || {
            log.borrow_mut().push("reference");
            Ok(())
        });
        assert_eq!(result, Err(ApplyError::TextChanged.message()));
        assert!(log.borrow().is_empty());
    }

    #[test]
    fn a_reference_that_fails_after_the_citation_says_the_citation_went_in() {
        let result = cite(true, || Ok(()), || Err(ApplyError::NotFocused));
        let why = result.unwrap_err();
        assert!(why.starts_with("The citation went in, but the reference list wasn't added"), "{why}");
        assert!(why.contains("Copy"), "{why}");
        assert!(why.contains(&ApplyError::NotFocused.message()), "{why}");
    }

    fn at(start: usize, end: usize) -> Item {
        Item { id: 1, start, end, original: String::new(), replacement: String::new(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() }
    }

    /// The extension's `overlaps` (content.js): a suggestion counts when it shares at least one character with the selection; touching doesn't.
    #[test]
    fn the_pill_counts_the_suggestions_that_overlap_the_selection() {
        let items = [at(0, 3), at(5, 9), at(12, 14)];
        assert_eq!(suggestions_inside(&items, Some((4, 10))), 1);
        assert_eq!(suggestions_inside(&items, Some((2, 6))), 2, "partly inside counts");
        assert_eq!(suggestions_inside(&items, Some((3, 5))), 0, "touching is not overlapping");
        assert_eq!(suggestions_inside(&items, Some((0, 20))), 3);
        assert_eq!(suggestions_inside(&items, None), 0, "no known place, none said");
    }

    fn r(left: i32, top: i32) -> Rect {
        Rect { left, top, width: 44, height: 28 }
    }

    fn shown(pill: Rect) -> Shown {
        let placed = Placed { pill, work: Rect { left: 0, top: 0, width: 1920, height: 1040 }, scale: 1.0 };
        Shown { open: true, accepted: true, pill: Some(placed), selection: None, opened: 0, ids: vec![9], height: 100.0, at: PhysicalPosition::new(0, 0), scale: 1.0, side: None, window: None }
    }

    fn u(items: Vec<Item>, status: Status) -> Update {
        Update { field: None, items, status, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() }
    }

    #[test]
    fn an_accept_closes_the_panel_only_once_its_recheck_finds_nothing() {
        let item = Item { id: 9, start: 0, end: 1, original: "a".into(), replacement: "b".into(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() };
        let s = shown(r(500, 500));
        let pill = s.pill;
        // The text changed: the session clears its items while it rechecks.
        assert!(!closes(&s, &pill, &u(vec![], Status::Checking)));
        assert!(!closes(&s, &pill, &u(vec![], Status::Careful)));
        assert!(!closes(&s, &pill, &u(vec![item.clone()], Status::Done { partial: false })));
        assert!(closes(&s, &pill, &u(vec![], Status::Done { partial: false })));
        // Not after a Dismiss; never when closed.
        assert!(!closes(&Shown { accepted: false, ..s.clone() }, &pill, &u(vec![], Status::Done { partial: false })));
        assert!(!closes(&Shown { open: false, ..s.clone() }, &None, &u(vec![], Status::Idle)));
    }

    #[test]
    fn the_panel_closes_when_the_field_changes_not_when_it_moves() {
        let s = Shown { accepted: false, ..shown(r(500, 500)) };
        let done = || u(vec![], Status::Done { partial: false });
        // A moved window or a box that grew: the pill moves, the field is the same.
        assert!(!closes(&s, &shown(r(800, 620)).pill, &done()));
        // Another field (the session's focus update is Idle), or the pill hidden (no field, skipped, paused).
        assert!(closes(&s, &s.pill, &u(vec![], Status::Idle)));
        assert!(closes(&s, &None, &done()));
    }

    #[test]
    fn the_panel_starts_only_rewrite_or_an_extra_that_is_on() {
        assert_eq!(valid_start(Some("rewrite".into()), &[]), Some("rewrite".into()));
        assert_eq!(valid_start(Some("sources".into()), &["sources"]), Some("sources".into()));
        assert_eq!(valid_start(Some("sources".into()), &[]), None, "switched off since the row showed it");
        assert_eq!(valid_start(Some("delete".into()), &["sources"]), None);
        assert_eq!(valid_start(None, &["read"]), None);
    }

    #[test]
    fn a_rewrite_marks_the_words_that_differ_from_the_selection() {
        let text = "On Monday we tried the new engine, and it worked well.";
        let done = Rewritten { text: text.into(), problems: vec![vec![]], tries: 2, chunks: vec![text.into()], forced: 0, can_force: true };
        let v = rewrite_view("We tested the new engine on Monday and it worked well.", done);
        assert_eq!(v.parts.iter().map(|p| p.text.as_str()).collect::<String>(), text, "the parts are the rewrite");
        assert!(v.parts.iter().any(|p| p.was.is_some()) && v.parts.iter().any(|p| p.was.is_none()), "{:?}", v.parts);
        assert_eq!((v.can_more, v.chunks.as_slice(), v.forced), (true, [text.to_string()].as_slice(), 0));
        // A copy marks nothing; a rewriter without a Change line can't "Rewrite more".
        let same = Rewritten { text: text.into(), problems: vec![vec![]], tries: 1, chunks: vec![text.into()], forced: 0, can_force: false };
        let v = rewrite_view(text, same);
        assert!(v.parts.iter().all(|p| p.was.is_none()) && !v.can_more);
    }

    #[test]
    fn a_rewrite_under_way_shows_what_is_done_and_what_is_still_the_writers() {
        let so_far = Rewritten { text: "He walked home. It rain. I stay.".into(), problems: vec![vec![]; 3], tries: 1, chunks: vec!["He walked home.".into(), "It rain.".into(), "I stay.".into()], forced: 0, can_force: true };
        let l = live("He walk home. It rain. I stay.", &so_far, "It rain. I stay.", 8);
        assert_eq!((l.done.iter().map(|p| p.text.as_str()).collect::<String>().as_str(), l.doing.as_str(), l.rest.as_str()), ("He walked home. ", "It rain.", " I stay."));
        assert!(l.done.iter().any(|p| p.was.is_some()));
        assert_eq!((l.view.text.as_str(), l.view.chunks.len(), l.view.can_more), ("He walked home. It rain. I stay.", 3, true), "Keep finished parts uses it as a finished rewrite");
    }

    #[test]
    fn the_selection_preview_marks_each_fix_in_the_fixed_text() {
        let fix = |start, end, replacement: &str| Suggestion { start, end, replacement: replacement.into(), reason: String::new(), kind: None, rule: None };
        let v = view(Ok(("She go home, , every day.".into(), vec![fix(4, 6, "goes"), fix(11, 13, "")])));
        assert_eq!(v.fixed, "She goes home, every day.");
        assert_eq!((v.original.as_str(), v.fixes, v.notice), ("She go home, , every day.", 2, None));
        let parts: Vec<_> = v.parts.iter().map(|p| (p.text.as_str(), p.was.as_deref())).collect();
        assert_eq!(parts, [("She ", None), ("goes", Some("go")), (" home", None), ("", Some(", ")), (", every day.", None)]);
        // Overlapping, backwards or past-the-end spans (never expected from the checker) are skipped, not a panic under the
        // panel's lock.
        let v = view(Ok(("She go home.".into(), vec![fix(4, 6, "goes"), fix(5, 7, "x"), fix(9, 8, "y"), fix(10, 40, "z")])));
        assert_eq!((v.fixed.as_str(), v.fixes), ("She goes home.", 1));
        // Not a selection: only the reason.
        let v = view(Err("Select some text first.".into()));
        assert_eq!((v.notice.as_deref(), v.parts.len()), (Some("Select some text first."), 0));
    }

    #[test]
    fn a_selection_panel_closes_when_the_writers_window_leaves_the_front_not_on_updates() {
        use nitpicky_win::field::FieldInfo;
        let sel = Sel { at: Placed { pill: r(10, 10), work: r(0, 0), scale: 1.0 }, hwnd: 42, id: 3, away: Away::No };
        let s = Shown { accepted: false, selection: Some(sel), ..shown(r(500, 500)) };
        let field = |app: &str| Some(FieldInfo { app: app.into(), rect: r(0, 0), box_id: None });
        let up = |field, status| Update { field, items: vec![], status, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() };
        // Updates never close it: before a field's first read every update says Idle, its text may be in a field with no pill
        // (read through the clipboard), and the foreground below covers another app.
        for u in [up(field("fixture.exe"), Status::Idle), up(None, Status::Skipped("no text".into())), up(field("notepad.exe"), Status::Idle)] {
            assert!(!closes(&s, &None, &u), "{:?}", u.status);
        }
        // The foreground watch: the writer's window still in front keeps it; another window closes it; another selection panel
        // (or none) ends the watch.
        let mut open = s.selection;
        assert_eq!(watch(&mut open, 3, 42, false), Watch::Keep);
        assert_eq!(watch(&mut open, 3, 7, false), Watch::Close);
        // No window in front for a moment (one is being activated): keep watching.
        assert_eq!(watch(&mut open, 3, 0, false), Watch::Keep);
        assert_eq!(watch(&mut open, 2, 7, false), Watch::Stop);
        assert_eq!(watch(&mut None, 3, 7, false), Watch::Stop);
        assert_eq!(open, s.selection);
    }

    /// A rewrite outlives the panel going
    /// away, and the panel comes back to it.
    #[test]
    fn a_rewrite_outlives_the_writer_leaving_and_the_panel_comes_back() {
        let sel = Sel { at: Placed { pill: r(10, 10), work: r(0, 0), scale: 1.0 }, hwnd: 42, id: 3, away: Away::No };
        // Another window in front mid-rewrite: the panel goes away, it doesn't close.
        let mut open = Some(sel);
        assert_eq!(watch(&mut open, 3, 7, true), Watch::Away);
        assert_eq!(open.unwrap().away, Away::Left);
        // Elsewhere still, rewriting or done: it waits; a moment with no window changes nothing.
        assert_eq!(watch(&mut open, 3, 7, true), Watch::Keep);
        assert_eq!(watch(&mut open, 3, 7, false), Watch::Keep);
        assert_eq!(watch(&mut open, 3, 0, false), Watch::Keep);
        // The writer's window in front again: it comes back (with the result, or still rewriting).
        assert_eq!(watch(&mut open, 3, 42, true), Watch::Back);
        assert_eq!(open.unwrap().away, Away::No);
        // A newer selection panel ends the old one's watch, away or not.
        let mut away = Some(Sel { away: Away::Left, ..sel });
        assert_eq!(watch(&mut away, 2, 42, true), Watch::Stop);

        // Dismissed by a press outside mid-rewrite, the writer's window still in front: it comes back once the rewrite ends...
        let mut open = Some(Sel { away: Away::Waiting, ..sel });
        assert_eq!(watch(&mut open, 3, 42, true), Watch::Keep);
        assert_eq!(watch(&mut open, 3, 42, false), Watch::Back);
        // ...or once the writer leaves and comes back, rewriting still.
        let mut open = Some(Sel { away: Away::Waiting, ..sel });
        assert_eq!(watch(&mut open, 3, 7, true), Watch::Keep);
        assert_eq!(open.unwrap().away, Away::Left);
        assert_eq!(watch(&mut open, 3, 42, true), Watch::Back);

        // A pill click brings a hidden one back in the writer's window only; in another app's it is that app's field panel.
        let hidden = Shown { open: false, selection: Some(Sel { away: Away::Left, ..sel }), ..shown(r(500, 500)) };
        assert!(brings_back(&hidden, 42));
        assert!(!brings_back(&hidden, 7));
        assert!(!brings_back(&Shown { open: true, ..hidden.clone() }, 42), "an open panel's click closes it");
        assert!(!brings_back(&Shown { selection: None, ..hidden }, 42));
    }

    #[test]
    fn the_open_panel_follows_its_windows_moves_by_place() {
        let win = |hwnd, left, top| Window { hwnd, rect: Rect { left, top, width: 800, height: 600 } };
        let mut s = Shown { accepted: false, window: Some(win(7, 0, 0)), at: PhysicalPosition::new(560, 520), ..shown(r(500, 500)) };
        // Moved by (30, -10): the panel and its anchor go with it; the same place again moves nothing.
        assert_eq!(follow(&mut s, win(7, 30, -10)), Some(PhysicalPosition::new(590, 510)));
        assert_eq!(s.pill.unwrap().pill, r(530, 490));
        assert_eq!(follow(&mut s, win(7, 30, -10)), None);
        // Another window's moves change nothing.
        assert_eq!(follow(&mut s, win(9, 300, 300)), None);
        assert_eq!(s.at, PhysicalPosition::new(590, 510));
        // Closed: the anchor still follows (the next open is beside the pill), the window isn't moved.
        let mut closed = Shown { open: false, ..s.clone() };
        assert_eq!(follow(&mut closed, win(7, 40, 0)), None);
        assert_eq!(closed.pill.unwrap().pill, r(540, 500));
        // A selection panel of the same window goes with it; one of another window stays.
        let sel = |hwnd| Some(Sel { at: Placed { pill: r(100, 100), work: r(0, 0), scale: 1.0 }, hwnd, id: 1, away: Away::No });
        let mut here = Shown { selection: sel(7), ..s.clone() };
        assert_eq!(follow(&mut here, win(7, 40, 0)), Some(PhysicalPosition::new(600, 520)));
        assert_eq!(here.selection.unwrap().at.pill, r(110, 110));
        // The next placement after a keyboard snap knows the destination monitor.
        let moved = Placed { pill: r(2100, 100), work: r(1920, 0), scale: 1.5 };
        adopt(&mut here, Some(moved), Some(win(7, 2030, 0)));
        let anchor = here.selection.unwrap().at;
        assert_eq!((anchor.work, anchor.scale), (moved.work, moved.scale));
        let mut other = Shown { selection: sel(9), ..s.clone() };
        assert_eq!(follow(&mut other, win(7, 40, 0)), None);
        assert_eq!(other.selection.unwrap().at.pill, r(100, 100));
    }

    #[test]
    fn a_new_press_is_seen_once_even_one_shorter_than_a_poll() {
        // GetAsyncKeyState: the top bit is down now, the low bit pressed since the last call.
        const DOWN: i16 = i16::MIN;
        let mut was = false;
        assert!(pressed(&mut was, DOWN | 1), "goes down");
        assert!(!pressed(&mut was, DOWN), "held: not again");
        assert!(!pressed(&mut was, 0), "let go");
        assert!(pressed(&mut was, DOWN), "down again, its low bit taken by another program");
        assert!(!pressed(&mut was, 0));
        assert!(pressed(&mut was, 1), "a tap that came and went between two polls");
        assert!(!pressed(&mut was, 0));
        // Down when the panel opened (the click on the pill): taken once at the start, it never counts.
        let mut was = false;
        pressed(&mut was, DOWN | 1);
        assert!(!pressed(&mut was, DOWN) && !pressed(&mut was, 0));
    }

    #[test]
    fn only_a_press_outside_the_panel_and_the_pill_dismisses() {
        let panel = Some(Rect { left: 600, top: 300, width: 360, height: 200 });
        let pill = Some(r(550, 480));
        assert!(dismisses((100, 100), panel, pill), "in the writer's text");
        assert!(!dismisses((700, 400), panel, pill), "in the panel");
        assert!(!dismisses((960 - 1, 300), panel, pill), "its last column");
        assert!(dismisses((960, 300), panel, pill), "just past it");
        assert!(!dismisses((560, 490), panel, pill), "on the pill: its own click toggles");
        assert!(dismisses((560, 490), panel, None), "where the pill was, hidden");
        assert!(dismisses((700, 400), None, None), "the panel hidden");
    }

    #[test]
    fn an_update_during_a_drag_moves_the_open_panel_before_taking_its_place() {
        let win = |left, top| Window { hwnd: 7, rect: Rect { left, top, width: 800, height: 600 } };
        let mut s = Shown { accepted: false, window: Some(win(0, 0)), at: PhysicalPosition::new(560, 520), ..shown(r(500, 500)) };
        // The update's pill was placed with the window at (30, -10), before the hook's event for that step came: the panel
        // still goes there (the hook will then see no change), and the new pill and window are kept.
        let new = Placed { pill: r(530, 490), ..s.pill.unwrap() };
        assert_eq!(adopt(&mut s, Some(new), Some(win(30, -10))), Some(PhysicalPosition::new(590, 510)));
        assert_eq!((s.pill, s.window), (Some(new), Some(win(30, -10))));
        assert_eq!(follow(&mut s, win(30, -10)), None);
        // No move: nothing to do.
        assert_eq!(adopt(&mut s, Some(new), Some(win(30, -10))), None);
    }

    #[test]
    fn an_accept_counts_only_for_an_item_the_session_still_has() {
        let mut s = Shown { accepted: false, ..shown(r(500, 500)) };
        s.accept(7); // gone in a recheck: a no-op
        assert!(!s.accepted);
        s.accept(9);
        assert!(s.accepted);
    }
}
