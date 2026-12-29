//! The floating windows (pill, panel, overlay, card): small, always on top, and never taking focus from the app being typed in.

use crate::place::{self, Placed, Size};
use nitpicky_win::field::{Rect, Window};
use nitpicky_win::session::{Item, Status, Update};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use crate::state::App;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindowVisible, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, GWL_EXSTYLE, GW_HWNDNEXT, SPI_GETCLIENTAREAANIMATION,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

/// A hidden floating window titled `nitpicky-<label>`, showing `url` (a page in dist/), `size` physical pixels. `place` shows it.
pub fn make_floating(app: &AppHandle, label: &str, url: &str, size: PhysicalSize<u32>) -> tauri::Result<WebviewWindow> {
    let win = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title(format!("nitpicky-{label}"))
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        // Tauri's own not-focusable flag (WS_EX_NOACTIVATE) is what keeps a click from taking the foreground
        // (tests/focus.rs). `place` and `hide` show and hide it (never tao's show: it activates).
        .focusable(false)
        .focused(false)
        .build()?;
    win.set_size(size)?;
    Ok(win)
}

/// Moves `win` to `at` (physical pixels, top-left) and shows it without activating it.
pub fn place(win: &WebviewWindow, at: PhysicalPosition<i32>) -> tauri::Result<()> {
    win.set_position(at)?;
    show_window(win, SW_SHOWNOACTIVATE)
}

/// Hides a floating window (`place` shows it again).
pub fn hide(win: &WebviewWindow) -> tauri::Result<()> {
    show_window(win, SW_HIDE)
}

/// The floating windows are shown and hidden here, never through tao's `show` / `hide`: tao shows with SW_SHOW (it keeps
/// focused(false) only for a window shown as it is made, and SW_SHOW activates even a window already visible), which takes
/// the foreground whenever our process has it, the settings window in front (tests/settings.rs). tao's visible flag stays
/// off; nothing changes its other flags after `make_floating` (a change would re-hide the window). Queued to the main thread,
/// the window's own (after the moves and sizes queued before it), and the handle is read there too: callers hold the panel's
/// or the overlay's lock, which main-thread commands take, so nothing here may wait on the main thread (`hwnd()` off it
/// does).
fn show_window(win: &WebviewWindow, how: SHOW_WINDOW_CMD) -> tauri::Result<()> {
    // Quitting: the windows are hidden (quit.rs) and stay so, whatever the checks or the pill's glide still send.
    if how != SW_HIDE && crate::quit::quitting() {
        return Ok(());
    }
    let w = win.clone();
    win.run_on_main_thread(move || {
        if let Ok(h) = w.hwnd() {
            let _ = unsafe { ShowWindow(HWND(h.0), how) };
        }
    })
}

/// The extension's glide: 200 ms, cubic-bezier(.2, .9, .3, 1).
const GLIDE: Duration = Duration::from_millis(200);

/// The pill's window, and where it is now so a move can glide there.
///
/// The glide moves the window itself, a step every ~10 ms from a helper thread. Not a bigger transparent window with the pill
/// animating inside: a WebView2 window takes clicks on its transparent parts too, so it would sit over the writer's text and
/// the app's buttons, the very things the placement keeps clear.
pub struct Pill {
    win: WebviewWindow,
    s: Arc<Mutex<Glide>>,
    /// The pill window's handle, for the covers check's click-through.
    hwnd: isize,
    /// Whether the Always show word and character count setting is on, asked at every placement: the pill then gets the wide size.
    wide: Box<dyn Fn() -> bool + Send + Sync>,
    /// Whether the pill takes the sizes with the mic (dictate.rs `Runtime::wants_mic`), asked at every placement.
    mic: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Where the pill is placed. Its spot is computed in the frame of the window rect `frame` (the update's window when it was
/// adopted, follow.rs); the window is at `window` now, so the pill sits at the spot moved by `window - frame`. Following a
/// move only sets `window`: the same move seen twice, or late, can't move it twice. A glide runs from `from` to `to` (both in
/// that frame), so a move during it moves its target and every step left. `hwnd`: the window it was placed for; another
/// window's moves (the focus went there, its update not placed yet) don't move it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    from: PhysicalPosition<i32>,
    to: PhysicalPosition<i32>,
    start: Instant,
    scale: f64,
    hwnd: isize,
    frame: Rect,
    window: Rect,
}

impl Shown {
    fn progress(&self, now: Instant) -> f64 {
        (now.saturating_duration_since(self.start).as_secs_f64() / GLIDE.as_secs_f64()).min(1.0)
    }

    /// Where the pill is at `now`, in screen pixels.
    fn at(&self, now: Instant) -> PhysicalPosition<i32> {
        let k = ease(self.progress(now));
        let step = |a: i32, b: i32| a + ((b - a) as f64 * k).round() as i32;
        let (dx, dy) = (self.window.left - self.frame.left, self.window.top - self.frame.top);
        PhysicalPosition::new(step(self.from.x, self.to.x) + dx, step(self.from.y, self.to.y) + dy)
    }
}

#[derive(Default)]
struct Glide {
    /// Bumped by every placement and hide: an older glide stops.
    generation: u64,
    /// None while hidden by an update.
    shown: Option<Shown>,
    /// Hidden while its window is minimized (`shown` kept for the restore).
    parked: bool,
    /// The count the page shows: kept while a recheck sends 0 items (as Pill.svelte keeps it), so the size doesn't flicker.
    count: usize,
    /// The last spot found, for its field's rect, lines and count: an update that changes none of them (a scroll's or a
    /// relocate's: only the fixes' rects moved, up to once a frame) gets it again without asking about the app's controls.
    spot: Option<(SpotKey, Spot, Instant)>,
}

/// What a pill spot is found from: the field's rect, its visible lines and the count shown.
type SpotKey = (Option<isize>, Rect, Vec<Rect>, usize, bool, bool, Rect, f64);

/// How a placement shows the pill.
#[derive(Debug, PartialEq)]
enum How {
    Glide,
    Move,
    Appear,
}

impl Glide {
    /// A new spot `to` (in the frame of `frame`) at `scale`, with the window at `window` now: where the pill is now and how it
    /// goes there. Up on a monitor at the same scale, it glides from where it is (`animate`: Windows' animation effects) or
    /// moves; otherwise (first shown, parked, another scale) it appears there.
    fn put(&mut self, to: PhysicalPosition<i32>, scale: f64, frame: Window, window: Rect, now: Instant, animate: bool) -> (PhysicalPosition<i32>, How) {
        let (hwnd, frame) = (frame.hwnd, frame.rect);
        self.generation += 1;
        let up = self.shown.filter(|s| s.hwnd == hwnd && s.scale == scale && !self.parked);
        self.parked = false;
        let (dx, dy) = (window.left - frame.left, window.top - frame.top);
        let from = up.map(|s| s.at(now)).map(|p| PhysicalPosition::new(p.x - dx, p.y - dy));
        let how = match from {
            Some(f) if f != to && animate => How::Glide,
            Some(_) => How::Move,
            None => How::Appear,
        };
        let from = from.filter(|_| how == How::Glide).unwrap_or(to);
        let s = Shown { from, to, start: now, scale, hwnd, frame, window };
        self.shown = Some(s);
        (s.at(now), how)
    }

    fn hide(&mut self) {
        self.generation += 1;
        self.shown = None;
        self.spot = None;
        self.parked = false;
    }

    /// The window is at `window` now: where the pill goes and whether it must be shown again (it was parked); None when it
    /// stays where it is. A glide in progress goes on, toward its moved target.
    fn follow(&mut self, window: Window, now: Instant) -> Option<(PhysicalPosition<i32>, bool)> {
        let s = self.shown.as_mut().filter(|s| s.hwnd == window.hwnd)?;
        let show = std::mem::take(&mut self.parked);
        if s.window == window.rect && !show {
            return None;
        }
        s.window = window.rect;
        Some((s.at(now), show))
    }

    /// Window `hwnd` was minimized: true if the pill was up for it (it hides, its glide finished, and comes back on the next
    /// `follow`).
    fn park(&mut self, hwnd: isize) -> bool {
        let Some(s) = self.shown.as_mut().filter(|s| !self.parked && s.hwnd == hwnd) else { return false };
        s.from = s.to;
        self.parked = true;
        self.generation += 1;
        true
    }
}

/// The spot `Pill::spot` found for an update: where (in the update's frame), its size, and its monitor's work area and scale.
#[derive(Clone, Copy)]
pub struct Spot {
    at: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    /// The size has the mic (the pill's page shows it then).
    mic: bool,
    work: Rect,
    scale: f64,
}

impl Pill {
    pub fn new(win: WebviewWindow, wide: Box<dyn Fn() -> bool + Send + Sync>, mic: Box<dyn Fn() -> bool + Send + Sync>) -> tauri::Result<Pill> {
        let hwnd = win.hwnd()?.0 as isize;
        Ok(Pill { win, s: Arc::default(), hwnd, wide, mic })
    }

    /// Where the pill window is now, if shown.
    fn rect_now(&self) -> Option<Rect> {
        let hwnd = HWND(self.hwnd as *mut _);
        let mut r = RECT::default();
        let shown = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
        shown.then(|| Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }

    fn lock(&self) -> MutexGuard<'_, Glide> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The pill's spot for `u` (`place::pill_spot`, `covers` asking about the app's controls), in `u`'s frame; None when it
    /// hides (no field, a skipped one, a pause, or a monitor Windows can't describe). Takes no lock while `covers` waits on
    /// the watcher: `put` places it.
    pub fn spot(&self, u: &Update, covers: impl Fn(Rect) -> Option<bool>) -> Option<Spot> {
        let count = {
            let mut g = self.lock();
            g.count = shown_count(g.count, u);
            g.count
        };
        let (field, (work, scale)) = u.field.as_ref().filter(|_| place::pill_shows(u)).and_then(|f| Some((f.rect, place::work_area_for(f.rect)?)))?;
        let (wide, mic) = ((self.wide)(), (self.mic)());
        // A different app can occupy exactly the same pixels. Even in one field a button can appear.
        let key = (u.window.map(|w| w.hwnd), field, u.lines.clone(), count, wide, mic, work, scale);
        if let Some((_, spot, _)) = self.lock().spot.as_ref().filter(|(k, _, at)| *k == key && at.elapsed() < crate::follow::QUIET) {
            return Some(*spot);
        }
        let mut cursor = POINT::default();
        let _ = unsafe { GetCursorPos(&mut cursor) };
        let _through = SeeThrough::new(&see_through_now(self.hwnd, self.rect_now(), (cursor.x, cursor.y)));
        let (at, size) = place::pill_spot(field, &u.lines, work, scale, if mic { Size::choices_with_mic(count, wide) } else { Size::choices(count, wide) }, covers);
        let spot = Spot { at, size: size.px(scale), mic: size.has_mic(), work, scale };
        self.lock().spot = Some((key, spot, Instant::now()));
        Some(spot)
    }

    /// Shows the pill at `spot` (made for `u`'s frame), moved to where the window is `now` (follow.rs), saying where it went;
    /// or hides it. On the same monitor, a pill already up glides to its new spot (unless Windows' animation effects are off).
    pub fn put(&self, u: &Update, spot: Option<Spot>, now: Rect) -> tauri::Result<Option<Placed>> {
        let mut g = self.lock();
        let Some(spot) = spot else {
            g.hide();
            return hide(&self.win).map(|_| None);
        };
        let frame = u.window.unwrap_or(Window { hwnd: 0, rect: now });
        let (at, how) = g.put(spot.at, spot.scale, frame, now, Instant::now(), animations_on());
        match how {
            How::Glide => {
                self.win.set_size(spot.size)?;
                self.glide(g.generation);
            }
            How::Move => {
                self.win.set_size(spot.size)?;
                self.win.set_position(at)?;
            }
            // Shown for the first time here, or onto a monitor at another scale: tao rescales (and maybe moves) the window
            // there, so size it after the move, then move again.
            How::Appear => {
                self.win.set_position(at)?;
                self.win.set_size(spot.size)?;
                place(&self.win, at)?;
            }
        }
        // The page shows its mic only in a window made for it.
        let _ = self.win.emit_to("pill", "pill-mic", spot.mic);
        let rect = Rect { left: at.x, top: at.y, width: spot.size.width as i32, height: spot.size.height as i32 };
        Ok(Some(Placed { pill: rect, work: spot.work, scale: spot.scale }))
    }

    /// The writer's window is at `window` now (follow.rs): the pill goes with it at once, or comes back after a minimize;
    /// nothing if the pill was placed for another window.
    pub fn follow(&self, window: Window) {
        let mut g = self.lock();
        match g.follow(window, Instant::now()) {
            Some((to, true)) => drop(place(&self.win, self.kept_inside(to))),
            Some((to, false)) => drop(self.win.set_position(self.kept_inside(to))),
            None => {}
        }
    }

    /// `to`, moved if need be so the pill is inside its monitor's work area (the writer's window may be partly off the screen).
    fn kept_inside(&self, to: PhysicalPosition<i32>) -> PhysicalPosition<i32> {
        self.win.outer_size().map_or(to, |s| place::keep_inside(to, (s.width as i32, s.height as i32)))
    }

    /// The writer's window `hwnd` was minimized (follow.rs): hidden until it is restored or the next update.
    pub fn park(&self, hwnd: isize) {
        if self.lock().park(hwnd) {
            let _ = hide(&self.win);
        }
    }

    /// Steps the window along its glide every ~10 ms (where the window is then: a move meanwhile carries the glide with it),
    /// until it ends or a newer placement (`generation`) takes over.
    fn glide(&self, generation: u64) {
        let (win, s) = (self.win.clone(), self.s.clone());
        std::thread::spawn(move || loop {
            {
                // Under the lock: a newer placement or a move can't land between the check and the step.
                let g = s.lock().unwrap_or_else(|e| e.into_inner());
                let Some(shown) = g.shown.filter(|_| g.generation == generation) else { return };
                let now = Instant::now();
                let _ = win.set_position(win.outer_size().map_or(shown.at(now), |s| place::keep_inside(shown.at(now), (s.width as i32, s.height as i32))));
                if shown.progress(now) >= 1.0 {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        });
    }
}

/// The count the pill shows after `u` (as Pill.svelte counts).
fn shown_count(before: usize, u: &Update) -> usize {
    match u.status {
        // Another field (the session's focus update) starts again at 0.
        Status::Idle => 0,
        // A recheck sends 0 items until it answers: keep the count meanwhile.
        Status::Checking => before,
        _ => u.items.len(),
    }
}

/// The windows to make click-through for the covers check: only the pill (`pill_rect` where it is now, None while hidden).
/// Never the panel: the writer clicks Accept there while rechecks come in, and a click must never pass to the app under it
/// (points under the panel read "not a control" anyway). Not even the pill while the pointer is on it: its spot then reads
/// clear, so it doesn't move out from under the pointer, and no click can pass through.
fn see_through_now(pill: isize, pill_rect: Option<Rect>, (x, y): (i32, i32)) -> Vec<isize> {
    let under = pill_rect.is_some_and(|r| x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height);
    if under { vec![] } else { vec![pill] }
}

/// The given windows let the pointer through while this lives (WS_EX_TRANSPARENT | WS_EX_LAYERED, what tao's
/// set_ignore_cursor_events sets), so WindowFromPoint and ElementFromPoint see what is under them during the covers check.
/// Set directly, not through tao: its setter is queued to the main thread and could land after the check.
struct SeeThrough(Vec<isize>);

impl SeeThrough {
    fn new(windows: &[isize]) -> SeeThrough {
        for &w in windows {
            see_through(w, true);
        }
        SeeThrough(windows.to_vec())
    }
}

impl Drop for SeeThrough {
    fn drop(&mut self) {
        for &w in &self.0 {
            see_through(w, false);
        }
    }
}

fn see_through(w: isize, on: bool) {
    let (hwnd, bits) = (HWND(w as *mut _), (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0) as isize);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, if on { ex | bits } else { ex & !bits });
    }
}

/// The suggestion card (hover.rs and cards.rs decide when): a window like the pill's (topmost, never taking focus), showing
/// Card.svelte. Opening it asks the page to render the fix and report its height (`card_layout`); only then is it sized, placed
/// next to the underline (`place::card_spot`: below it, or above near the bottom of the monitor) and shown.
pub struct Card {
    win: WebviewWindow,
    hwnd: isize,
    s: Mutex<CardState>,
}

#[derive(Default)]
struct CardState {
    /// The fix whose card is open (asked for, shown or showing), the underline it sits by, and the window's height once the
    /// page reported it (physical pixels).
    fix: Option<u64>,
    anchor: Rect,
    height: Option<i32>,
}

/// Where the card goes by `anchor`, and the point on it the card grows out of, in CSS pixels from the window's top-left.
fn card_place(anchor: Rect, height: i32, work: Rect, scale: f64) -> (PhysicalPosition<i32>, (f64, f64)) {
    let (at, below) = place::card_spot(anchor, height, work, scale);
    let x = (anchor.left + anchor.width / 2 - at.x) as f64 / scale;
    let y = (if below { anchor.top + anchor.height } else { anchor.top } - at.y) as f64 / scale;
    (at, (x, y))
}

#[derive(Serialize, Clone)]
struct Grow {
    x: f64,
    y: f64,
}

impl Card {
    pub fn new(win: WebviewWindow) -> tauri::Result<Card> {
        let hwnd = win.hwnd()?.0 as isize;
        Ok(Card { win, hwnd, s: Mutex::default() })
    }

    fn lock(&self) -> MutexGuard<'_, CardState> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the card window is now, if shown (hover.rs: the pointer on it keeps a hover card open).
    pub fn rect_now(&self) -> Option<Rect> {
        let (hwnd, mut r) = (HWND(self.hwnd as *mut _), RECT::default());
        let shown = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
        shown.then(|| Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }

    /// The card for fix `fix` (`view`: what the page shows) by `anchor`. An open card changes to it in place.
    pub fn open(&self, fix: u64, anchor: Rect, view: &impl Serialize) {
        *self.lock() = CardState { fix: Some(fix), anchor, height: None };
        let _ = self.win.emit_to("card", "card-open", view);
    }

    /// The page's height in CSS pixels for fix `id` (it reports every change): sizes, places and shows the window, and tells the
    /// page where to grow from. Nothing if that card is no longer the one open.
    pub fn laid_out(&self, id: u64, css_height: f64) {
        let mut s = self.lock();
        let Some((work, scale)) = place::work_area_for(s.anchor).filter(|_| s.fix == Some(id)) else { return };
        let height = place::panel_height(css_height, scale, work);
        s.height = Some(height);
        let (at, grow) = card_place(s.anchor, height, work, scale);
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        let _ = self.win.set_position(at);
        let _ = self.win.set_size(PhysicalSize::new(place::card_width(scale) as u32, height as u32));
        let _ = place(&self.win, at);
        let _ = self.win.emit_to("card", "card-shown", Grow { x: grow.0, y: grow.1 });
    }

    /// The open card's underline moved (a scroll, a window move): the card goes with it.
    pub fn reanchor(&self, anchor: Rect) {
        let mut s = self.lock();
        let (Some(height), true) = (s.height, s.fix.is_some()) else { return };
        if s.anchor == anchor {
            return;
        }
        s.anchor = anchor;
        if let Some((work, scale)) = place::work_area_for(anchor) {
            let _ = self.win.set_position(card_place(anchor, height, work, scale).0);
        }
    }

    /// The card shrinks away (the page tells Rust once it has: `hidden`).
    pub fn close(&self) {
        if self.lock().fix.take().is_some() {
            let _ = self.win.emit_to("card", "card-close", ());
        }
    }

    /// After the page's shrink: hides the window, unless a card opened again meanwhile.
    pub fn hidden(&self) {
        let s = self.lock();
        if s.fix.is_none() {
            let _ = hide(&self.win);
        }
    }
}

/// The word card (cards.rs decides when, words.rs's detector): a window like the suggestion card's (topmost, never
/// taking focus, so double-clicking a word to retype it still works), showing WordCard.svelte by the word. Opening it tells the page the
/// word (`word-open`); the page looks the word up and reports its height (`word_layout`), and only then is the window sized, placed
/// (`place::word_spot`: below the word, or above when there is no room, as the extension's card) and shown.
pub struct WordCard {
    win: WebviewWindow,
    hwnd: isize,
    /// The word's box the card is for; None while closed.
    anchor: Mutex<Option<Rect>>,
}

#[derive(Serialize, Clone)]
struct WordOpen<'a> {
    word: &'a str,
}

impl WordCard {
    pub fn new(win: WebviewWindow) -> tauri::Result<WordCard> {
        let hwnd = win.hwnd()?.0 as isize;
        Ok(WordCard { win, hwnd, anchor: Mutex::new(None) })
    }

    fn lock(&self) -> MutexGuard<'_, Option<Rect>> {
        self.anchor.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the card window is now, if shown (a click on it is not "elsewhere").
    pub fn rect_now(&self) -> Option<Rect> {
        let (hwnd, mut r) = (HWND(self.hwnd as *mut _), RECT::default());
        let shown = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
        shown.then(|| Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }

    pub fn open(&self, anchor: Rect, word: &str) {
        *self.lock() = Some(anchor);
        let _ = self.win.emit_to("wordcard", "word-open", WordOpen { word });
    }

    /// The page's height in CSS pixels (it reports every change): sizes, places and shows the window. Nothing if the card was closed.
    pub fn laid_out(&self, css_height: f64) {
        let Some(anchor) = *self.lock() else { return };
        let Some((work, scale)) = place::work_area_for(anchor) else { return };
        let height = place::panel_height(css_height, scale, work);
        let at = place::word_spot(anchor, height, work, scale).0;
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        let _ = self.win.set_position(at);
        let _ = self.win.set_size(PhysicalSize::new(place::word_width(scale) as u32, height as u32));
        let _ = place(&self.win, at);
    }

    pub fn close(&self) {
        if self.lock().take().is_some() {
            let _ = hide(&self.win);
            let _ = self.win.emit_to("wordcard", "word-close", ());
        }
    }
}

/// The selection row (cards.rs decides when): a window like the pill's (topmost, never taking focus, so the
/// writer's selection stays), showing SelBar.svelte, by the selection. Showing it asks the page to lay out its buttons and report
/// their size (`selbar_layout`); only then is it sized, placed (`place::bar_spot`: above the selection, or below near the top of
/// the monitor, as the extension's row) and shown.
pub struct SelBar {
    win: WebviewWindow,
    /// The selection's box the row is for; None while hidden.
    s: Mutex<Option<Rect>>,
}

#[derive(Serialize, Clone)]
struct BarOpen {
    rewrite_enabled: bool,
    extras: Vec<&'static str>,
}

impl SelBar {
    pub fn new(win: WebviewWindow) -> SelBar {
        SelBar { win, s: Mutex::new(None) }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Rect>> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The row for the selection `sel`, with the extra buttons that are on (Settings: off by default).
    pub fn show(&self, sel: Rect) {
        let Some(app) = self.win.app_handle().try_state::<App>() else { return };
        let settings = app.settings();
        let extras = settings.selection_extras();
        if !settings.rewrite_enabled && extras.is_empty() {
            self.hide();
            return;
        }
        *self.lock() = Some(sel);
        let _ = self.win.emit_to("selbar", "selbar-open", BarOpen { extras, rewrite_enabled: settings.rewrite_enabled });
    }

    /// The page's size in CSS pixels: sizes, places and shows the window. Nothing if the row was hidden meanwhile.
    pub fn laid_out(&self, width: f64, height: f64) {
        let s = self.lock();
        let Some(sel) = *s else { return };
        let Some((work, scale)) = place::work_area_for(sel) else { return };
        let size = ((width * scale).ceil() as i32, (height * scale).ceil() as i32);
        let at = place::bar_spot(sel, size, work, scale);
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        let _ = self.win.set_position(at);
        let _ = self.win.set_size(PhysicalSize::new(size.0 as u32, size.1 as u32));
        let _ = place(&self.win, at);
    }

    pub fn hide(&self) {
        if self.lock().take().is_some() {
            let _ = hide(&self.win);
        }
    }

    /// What the focused field's selection is, for the pill (it shows it) and the panel ("Use selected text"): "none", "selected" or
    /// "unreadable" (cards.rs `Mode`).
    pub fn mode(&self, mode: &'static str) {
        let _ = self.win.emit_to("pill", "selection-state", mode);
        let _ = self.win.emit_to("panel", "selection-state", mode);
    }
}

/// The apps that get underlines (the spec: where word positions are reliable).
pub const UNDERLINE_APPS: [&str; 2] = ["notepad.exe", "winword.exe"];

/// A rect for the overlay's page: CSS pixels from the overlay's top-left.
#[derive(Serialize, Clone, Debug, PartialEq)]
struct Seg {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// A fix's rects; the page keys its line by `original` and `replacement` (ids change on every recheck) and draws a `kind`
/// "clarity" or "maybe" one amber dashed, any other red wavy (the extension's markClass).
#[derive(Serialize, Clone)]
struct Mark {
    original: String,
    replacement: String,
    kind: Option<String>,
    segs: Vec<Seg>,
}

/// The `underlines` event: every fix's rects, and the words an Accept put in to settle (green, 1.5 s).
#[derive(Serialize, Clone)]
struct Underlines {
    marks: Vec<Mark>,
    settle: Option<Vec<Seg>>,
}

/// The underline overlay: a transparent window over the field's monitor work area, permanently click-through
/// (`set_ignore_cursor_events`: WS_EX_TRANSPARENT | WS_EX_LAYERED, so clicks, WindowFromPoint and ElementFromPoint all go to
/// what is under it) and not focusable. Shown only for `apps` (notepad.exe, winword.exe), under the pill and the panel.
pub struct Overlay {
    win: WebviewWindow,
    hwnd: isize,
    /// The pill's and the panel's windows: the overlay stays under both.
    above: [isize; 2],
    apps: Vec<String>,
    /// --underline-apps (a test): print each line drawn.
    report: bool,
    s: Mutex<Drawn>,
    /// Lines are up: the app relocates them every 250 ms (main.rs).
    following: AtomicBool,
}

#[derive(Default)]
struct Drawn {
    /// The work area covered and its scale; None while hidden.
    at: Option<(Rect, f64)>,
    /// The field's rect, where the overlay goes when no fix has a rect.
    field: Rect,
    /// The newest update's items and notice: an Accept settles its item's rects.
    items: Vec<Item>,
    /// The window `items` and `field` were placed for and its rect then (their update's frame, follow.rs), and where it is
    /// now: they are drawn moved by the difference.
    hwnd: isize,
    frame: Rect,
    window: Rect,
    notice: Option<String>,
    /// An accepted item waiting for its words to flash, with the notice when it was accepted (a new one means the apply
    /// failed) and when.
    accepted: Option<(u64, Option<String>, Instant)>,
}

impl Overlay {
    pub fn new(win: WebviewWindow, above: [isize; 2], apps: Vec<String>, report: bool) -> tauri::Result<Overlay> {
        win.set_ignore_cursor_events(true)?;
        let hwnd = win.hwnd()?.0 as isize;
        Ok(Overlay { win, hwnd, above, apps, report, s: Mutex::default(), following: AtomicBool::new(false) })
    }

    fn lock(&self) -> MutexGuard<'_, Drawn> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn following(&self) -> bool {
        self.following.load(Relaxed)
    }

    /// From the update callback: lines for `u`'s items, or hidden; `now`: where the window is now (follow.rs).
    pub fn on_update(&self, u: &Update, now: Rect) {
        let mut s = self.lock();
        let frame = u.window.map_or(now, |w| w.rect);
        let d = (now.left - frame.left, now.top - frame.top);
        let area = u.field.as_ref().filter(|_| underlines_for(&self.apps, u)).and_then(|f| place::work_area_for(anchor(&u.items, f.rect).shifted(d)));
        let Some((work, scale)) = area else {
            self.following.store(false, Relaxed);
            if s.at.is_some() {
                let _ = hide(&self.win);
            }
            // The next field starts over: its lines are all new.
            if s.at.is_some() || !s.items.is_empty() {
                let _ = self.win.emit_to("overlay", "underlines", Underlines { marks: vec![], settle: None });
            }
            *s = Drawn::default();
            return;
        };
        // A recheck sends 0 items until it answers: the lines stay meanwhile (as the panel keeps its list).
        if u.status == Status::Checking && s.hwnd == u.window.map_or(0, |w| w.hwnd) {
            self.following.store(!s.items.is_empty(), Relaxed);
            return;
        }
        let settle = settled(&mut s.accepted, u, Instant::now()).map(|r| r.into_iter().map(|r| r.shifted(d)).collect::<Vec<_>>());
        let settle = settle.map(|r| flash_segments(&r, work, scale));
        (s.items, s.notice) = (u.items.clone(), u.notice.clone());
        s.field = u.field.as_ref().map_or(s.field, |f| f.rect);
        (s.hwnd, s.frame, s.window) = (u.window.map_or(0, |w| w.hwnd), frame, now);
        // Items off screen keep the relocating going: they get their lines back when scrolled in.
        self.following.store(!u.items.is_empty(), Relaxed);
        self.draw(&mut s, work, scale, settle);
    }

    /// The writer's window is at `window` now (follow.rs): every line goes with it at once (the page keeps them: nothing draws
    /// in again), onto the monitor the lines are on now; after a minimize the overlay comes back.
    pub fn follow(&self, window: Window) {
        let mut s = self.lock();
        if s.hwnd != window.hwnd {
            return;
        }
        let parked = s.at.is_none();
        if !s.follow(window) && !(parked && !s.items.is_empty()) {
            return;
        }
        if let Some((work, scale)) = place::work_area_for(anchor(&s.on_screen(), s.field.shifted(s.offset()))) {
            self.following.store(true, Relaxed);
            self.draw(&mut s, work, scale, None);
        }
    }

    /// The writer's window was minimized (follow.rs): hidden, the lines kept for `follow` or the next update; no relocates
    /// meanwhile (`follow` starts them again).
    pub fn park(&self, hwnd: isize) {
        let mut s = self.lock();
        if s.hwnd != hwnd {
            return;
        }
        self.following.store(false, Relaxed);
        if s.at.take().is_some() {
            let _ = hide(&self.win);
        }
    }

    /// Sends `s.items`' lines to the page where the window is now, covering `work` first.
    fn draw(&self, s: &mut Drawn, work: Rect, scale: f64, settle: Option<Vec<Seg>>) {
        let items = s.on_screen();
        if self.report {
            for r in items.iter().flat_map(|i| &i.rects) {
                crate::say(&format!("underline {} {} {}", r.left, r.top + r.height, r.width));
            }
            // The end of one draw's lines (tests/overlay.rs groups them).
            crate::say("drawn");
        }
        // The fixes off screen too, without rects: the page keeps their keys, so they don't draw in again when they come back.
        let marks = marks(&items, work, scale);
        // Up (empty, transparent, click-through) for the whole field, not only while it has lines: a freshly shown overlay draws
        // its first frame about 12 px off (seen by eye), so shown together with its first lines they would jump. Moved before
        // the marks go out in its new coordinates, so no frame draws them on the old monitor.
        if s.at != Some((work, scale)) {
            match self.show_over(work) {
                Ok(()) => s.at = Some((work, scale)),
                Err(e) => eprintln!("the underline overlay couldn't be shown: {e}"),
            }
        }
        let _ = self.win.emit_to("overlay", "underlines", Underlines { marks, settle });
    }

    /// The fixes on screen now for the cards (cards.rs): where each is (the field's window moved too), and the writer's window.
    /// None while the overlay is hidden or has no fixes.
    pub fn fixes(&self) -> Option<(isize, Vec<Item>)> {
        let s = self.lock();
        (s.at.is_some() && !s.items.is_empty()).then(|| (s.hwnd, s.on_screen()))
    }

    /// An Accept in the panel: its item's rects settle once the item goes.
    pub fn accepted(&self, id: u64) {
        let mut s = self.lock();
        if s.items.iter().any(|i| i.id == id) {
            s.accepted = Some((id, s.notice.clone(), Instant::now()));
        }
    }

    /// Covers `work` and shows; then, queued on the main thread behind the show, goes under the pill and the panel.
    fn show_over(&self, work: Rect) -> tauri::Result<()> {
        let at = PhysicalPosition::new(work.left, work.top);
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        self.win.set_position(at)?;
        self.win.set_size(PhysicalSize::new(work.width as u32, work.height as u32))?;
        place(&self.win, at)?;
        let (me, above) = (self.hwnd, self.above);
        self.win.run_on_main_thread(move || keep_under(me, above))
    }
}

impl Drawn {
    fn offset(&self) -> (i32, i32) {
        (self.window.left - self.frame.left, self.window.top - self.frame.top)
    }

    /// The fixes where they are on screen now, cut to the field: a line scrolled out of it isn't drawn (its rect is kept, so it
    /// is drawn again when scrolled back in).
    fn on_screen(&self) -> Vec<Item> {
        let f = self.field.shifted(self.offset());
        let mut items = self.items.clone();
        for i in &mut items {
            i.shift(self.offset());
            if f.width > 0 && f.height > 0 {
                i.rects = i.rects.iter().filter_map(|r| clip(*r, f)).collect();
            }
        }
        items
    }

    /// The window is at `window` now; false when there is nothing to draw again (or the lines are another window's).
    fn follow(&mut self, window: Window) -> bool {
        if self.items.is_empty() || self.hwnd != window.hwnd || self.window == window.rect {
            return false;
        }
        self.window = window.rect;
        true
    }
}

/// Moves window `me` just under the lower of `above` in the z-order (the topmost band: all three are always on top).
fn keep_under(me: isize, [a, b]: [isize; 2]) {
    let h = |w: isize| HWND(w as *mut _);
    let mut lower = a;
    let mut w = h(a);
    while let Ok(next) = unsafe { GetWindow(w, GW_HWNDNEXT) } {
        if next == h(b) {
            lower = b;
            break;
        }
        w = next;
    }
    let _ = unsafe { SetWindowPos(h(me), Some(h(lower)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// Where the lines are (the first located item's first rect: they follow the window to another monitor), else the field.
fn anchor(items: &[Item], field: Rect) -> Rect {
    items.iter().find_map(|i| i.rects.first()).copied().unwrap_or(field)
}

/// Whether `u` gets underlines: its field's app is one of `apps` and it is checked (not skipped, not paused).
fn underlines_for(apps: &[String], u: &Update) -> bool {
    place::pill_shows(u) && u.field.as_ref().is_some_and(|f| apps.iter().any(|a| a.eq_ignore_ascii_case(&f.app)))
}

fn marks(items: &[Item], work: Rect, scale: f64) -> Vec<Mark> {
    items.iter().map(|i| Mark { original: i.original.clone(), replacement: i.replacement.clone(), kind: i.kind.clone(), segs: segments(&i.rects, work, scale) }).collect()
}

/// `rects` (physical screen pixels) as CSS pixels from the overlay's top-left (`work`'s, at `scale`).
fn segments(rects: &[Rect], work: Rect, scale: f64) -> Vec<Seg> {
    let css = |v: i32| v as f64 / scale;
    rects.iter().map(|r| Seg { x: css(r.left - work.left), y: css(r.top - work.top), w: css(r.width), h: css(r.height) }).collect()
}

/// The settle's `rects` as CSS pixels, each inset to the middle 80 % of its height: a provider's line box (Notepad, Word) runs
/// taller than the letters, and the extension's flash covers only the text's own box.
fn flash_segments(rects: &[Rect], work: Rect, scale: f64) -> Vec<Seg> {
    let mut segs = segments(rects, work, scale);
    for s in &mut segs {
        let h = (s.h * 0.8).round().min(s.h);
        (s.y, s.h) = (s.y + (s.h - h) / 2.0, h);
    }
    segs
}

/// How soon after its Accept the new words must be on screen to flash (later, they came in a recheck).
const SETTLE_WITHIN: Duration = Duration::from_secs(3);

/// The rects to settle after `u` (at `now`): the words the Accept of the pending item put in (`Update::flash` with its id,
/// located in the read after the apply), within SETTLE_WITHIN of the Accept, unless a fix `u` still shows overlaps them (the
/// extension's rule). The item still there with a notice new since the Accept: the apply failed, nothing settles. Clears
/// `pending` once decided.
fn settled(pending: &mut Option<(u64, Option<String>, Instant)>, u: &Update, now: Instant) -> Option<Vec<Rect>> {
    let (id, notice, at) = pending.as_ref()?;
    if now.duration_since(*at) >= SETTLE_WITHIN || (u.notice != *notice && u.items.iter().any(|i| i.id == *id)) {
        *pending = None;
        return None;
    }
    // Still there, or gone with its words not located yet (the read and check after the apply), or an earlier Accept's: wait.
    let (_, rects) = u.flash.as_ref().filter(|f| f.0 == *id)?;
    *pending = None;
    let covered = |r: &Rect| u.items.iter().flat_map(|i| &i.rects).any(|o| overlap(r, o));
    (!rects.iter().any(covered)).then(|| rects.clone())
}

/// `r` cut to the field `f` across; None when its bottom (where its line goes) is outside the field or nothing of it is across.
fn clip(r: Rect, f: Rect) -> Option<Rect> {
    let bottom = r.top + r.height;
    let (left, right) = (r.left.max(f.left), (r.left + r.width).min(f.left + f.width));
    (bottom >= f.top && bottom <= f.top + f.height && right > left).then_some(Rect { left, width: right - left, ..r })
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.left < b.left + b.width && b.left < a.left + a.width && a.top < b.top + b.height && b.top < a.top + a.height
}

/// Windows' "Animation effects" (what WebView2's prefers-reduced-motion follows); on if Windows can't say.
fn animations_on() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut BOOL as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    on.as_bool()
}

/// cubic-bezier(.2, .9, .3, 1) (the extension's glide): the eased progress at time `t` in 0..=1.
fn ease(t: f64) -> f64 {
    let curve = |a: f64, b: f64, s: f64| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    // x(s) rises with s: bisect for the s where x(s) = t, then y(s).
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..32 {
        let mid = (lo + hi) / 2.0;
        if curve(0.2, 0.3, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    curve(0.9, 1.0, (lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_grows_out_of_the_underline_it_sits_by() {
        let work = Rect { left: 1920, top: 40, width: 2560, height: 1400 };
        // Below, on a second monitor at 150 %: the grow point is the underline's bottom middle, in CSS pixels from the window.
        let underline = Rect { left: 3000, top: 600, width: 90, height: 27 };
        let (at, (x, y)) = card_place(underline, 300, work, 1.5);
        assert_eq!((at.x, at.y), (3000 - 12, 600 + 27 + 12 - 6));
        assert_eq!((x, y), ((3045 - at.x) as f64 / 1.5, (627 - at.y) as f64 / 1.5));
        // Just above the window's top (the card's 4 px frame): the page clamps it to the edge, as the panel's.
        assert!(y == -4.0 && x > 0.0);
        // Above, near the bottom: the point is the underline's top middle, below the card's body.
        let low = Rect { left: 3000, top: 1400, width: 90, height: 27 };
        let (at, (_, y)) = card_place(low, 300, work, 1.5);
        assert_eq!(y, (1400 - at.y) as f64 / 1.5);
        assert!(at.y + 300 <= 1400 + 20, "above the underline");
    }

    #[test]
    fn the_count_is_kept_through_a_recheck_and_reset_for_another_field() {
        use nitpicky_win::session::Item;
        let item = Item { id: 1, start: 0, end: 1, original: "a".into(), replacement: "b".into(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() };
        let u = |items: Vec<Item>, status| Update { field: None, items, status, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() };
        assert_eq!(shown_count(3, &u(vec![], Status::Checking)), 3, "a recheck sends 0 items until it answers");
        assert_eq!(shown_count(3, &u(vec![item.clone()], Status::Done { partial: false })), 1);
        assert_eq!(shown_count(3, &u(vec![item], Status::Idle)), 0, "another field starts at 0");
    }

    #[test]
    fn only_the_pill_is_seen_through_and_never_under_the_pointer() {
        let rect = Some(Rect { left: 100, top: 100, width: 44, height: 28 });
        assert_eq!(see_through_now(7, rect, (10, 10)), vec![7], "the pointer elsewhere");
        assert_eq!(see_through_now(7, None, (120, 110)), vec![7], "the pill hidden");
        assert!(see_through_now(7, rect, (120, 110)).is_empty(), "the pointer on the pill");
        assert!(see_through_now(7, rect, (100, 100)).is_empty(), "on its top-left pixel");
        assert_eq!(see_through_now(7, rect, (144, 128)), vec![7], "just past its bottom-right");
    }

    fn item(id: u64, rects: Vec<Rect>) -> nitpicky_win::session::Item {
        nitpicky_win::session::Item { id, start: 0, end: 2, original: "go".into(), replacement: "goes".into(), reason: String::new(), careful: false, kind: None, rule: None, rects, key: String::new(), context: String::new(), sentence: String::new() }
    }

    fn update(app: &str, items: Vec<nitpicky_win::session::Item>, status: Status, notice: Option<&str>) -> Update {
        let field = Some(nitpicky_win::field::FieldInfo { app: app.into(), rect: Rect { left: 0, top: 0, width: 100, height: 50 }, box_id: None });
        Update { field, items, status, notice: notice.map(Into::into), lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() }
    }

    #[test]
    fn underlines_only_for_the_listed_apps_while_checked() {
        let apps = ["notepad.exe".to_string(), "winword.exe".to_string()];
        let done = Status::Done { partial: false };
        assert!(underlines_for(&apps, &update("notepad.exe", vec![], done.clone(), None)));
        assert!(underlines_for(&apps, &update("WINWORD.EXE", vec![], done.clone(), None)));
        assert!(!underlines_for(&apps, &update("slack.exe", vec![], done.clone(), None)));
        assert!(!underlines_for(&apps, &update("notepad.exe", vec![], Status::Paused, None)), "paused");
        assert!(!underlines_for(&apps, &update("notepad.exe", vec![], Status::Skipped("no".into()), None)));
        assert!(!underlines_for(&apps, &Update { field: None, ..update("notepad.exe", vec![], done, None) }));
    }

    #[test]
    fn segments_are_css_pixels_from_the_overlays_corner() {
        let work = Rect { left: 1920, top: 40, width: 2560, height: 1400 };
        let r = Rect { left: 2070, top: 340, width: 60, height: 30 };
        let s = &segments(&[r], work, 1.5)[0];
        assert_eq!((s.x, s.y, s.w, s.h), (100.0, 200.0, 40.0, 20.0));
    }

    #[test]
    fn the_page_gets_each_fixs_kind_and_the_settle_on_the_new_words_letters() {
        let work = Rect { left: 0, top: 0, width: 1920, height: 1040 };
        let r = Rect { left: 150, top: 300, width: 45, height: 30 };
        let clarity = nitpicky_win::session::Item { kind: Some("clarity".into()), ..item(2, vec![r]) };
        let m = marks(&[item(1, vec![r]), clarity], work, 1.5);
        let json = serde_json::to_value(Underlines { marks: m, settle: Some(flash_segments(&[r], work, 1.5)) }).unwrap();
        assert_eq!(json["marks"][0]["kind"], serde_json::Value::Null);
        assert_eq!(json["marks"][1]["kind"], "clarity");
        // The rect is 30 x 20 CSS px: the flash keeps its width and the middle 16 px of its height.
        assert_eq!(json["settle"][0], serde_json::json!({ "x": 100.0, "y": 202.0, "w": 30.0, "h": 16.0 }));
    }

    #[test]
    fn an_accepted_fix_flashes_the_new_words_once_they_are_located() {
        let old = Rect { left: 10, top: 10, width: 20, height: 16 };
        // "go" -> "goes": the new words' rect (from the read after the apply), wider than the old one.
        let new = Rect { width: 40, ..old };
        let done = Status::Done { partial: false };
        let flashed = |items, flash: Vec<Rect>| Update { flash: Some((4, flash)), ..update("notepad.exe", items, done.clone(), None) };
        let t = Instant::now();
        let soon = t + Duration::from_millis(300);
        // Still there (an update before the apply's), then gone but the new words not located yet: keep waiting.
        let mut pending = Some((4, None, t));
        assert_eq!(settled(&mut pending, &update("notepad.exe", vec![item(4, vec![old])], done.clone(), None), soon), None);
        assert_eq!(settled(&mut pending, &update("notepad.exe", vec![], done.clone(), None), soon), None);
        // An earlier Accept's words still in the update are not this one's.
        let earlier = Update { flash: Some((3, vec![old])), ..update("notepad.exe", vec![], done.clone(), None) };
        assert_eq!(settled(&mut pending, &earlier, soon), None);
        assert!(pending.is_some());
        // The new words located: they settle (not the old words' rect), once.
        assert_eq!(settled(&mut pending, &flashed(vec![], vec![new]), soon), Some(vec![new]));
        assert_eq!(pending, None);
        assert_eq!(settled(&mut pending, &flashed(vec![], vec![new]), soon), None);
        // Still there with a new notice: the apply failed, nothing settles.
        let mut pending = Some((4, None, t));
        assert_eq!(settled(&mut pending, &update("notepad.exe", vec![item(4, vec![old])], done.clone(), Some("Your text changed")), soon), None);
        assert_eq!(pending, None);
        // A notice that was already there doesn't count.
        let mut pending = Some((4, Some("old".to_string()), t));
        settled(&mut pending, &update("notepad.exe", vec![item(4, vec![old])], done.clone(), Some("old")), soon);
        assert!(pending.is_some());
        // Located only long after the Accept: nothing settles.
        let mut pending = Some((4, None, t));
        assert_eq!(settled(&mut pending, &flashed(vec![], vec![new]), t + SETTLE_WITHIN), None);
        assert_eq!(pending, None);
        // A fix still shown over the spot (the extension's rule): nothing settles.
        let mut pending = Some((4, None, t));
        let over = item(9, vec![Rect { left: 25, top: 12, width: 30, height: 16 }]);
        assert_eq!(settled(&mut pending, &flashed(vec![over], vec![new]), soon), None);
        assert_eq!(pending, None);
    }

    #[test]
    fn the_overlay_goes_where_the_lines_are() {
        let field = Rect { left: 0, top: 0, width: 100, height: 50 };
        let done = Status::Done { partial: false };
        assert_eq!(anchor(&update("notepad.exe", vec![], done.clone(), None).items, field), field);
        assert_eq!(anchor(&update("notepad.exe", vec![item(1, vec![])], done.clone(), None).items, field), field);
        let moved = Rect { left: 3000, top: 200, width: 20, height: 16 };
        assert_eq!(anchor(&update("notepad.exe", vec![item(1, vec![]), item(2, vec![moved])], done, None).items, field), moved);
    }

    #[test]
    fn changing_windows_does_not_glide_across_the_screen() {
        let mut g = Glide::default();
        let t = Instant::now();
        for hwnd in [7, 9] {
            let w = Window { hwnd, rect: Rect::default() };
            assert_eq!(g.put(PhysicalPosition::new(hwnd as i32, 0), 1.0, w, w.rect, t, true).1, How::Appear);
        }
    }

    #[test]
    fn the_overlay_moves_only_with_its_own_window() {
        let mut lines = Drawn { hwnd: 7, items: vec![item(1, vec![Rect::default()])], ..Drawn::default() };
        let moved = Window { hwnd: 7, rect: Rect { left: 120, ..Rect::default() } };
        assert!(!lines.follow(Window { hwnd: 8, ..moved }));
        assert!(lines.follow(moved));
        assert_eq!(lines.on_screen()[0].rects[0].left, 120);
        assert!(!lines.follow(moved));
    }

    #[test]
    fn following_is_by_the_windows_place_so_a_move_seen_twice_moves_once() {
        use nitpicky_win::field::Window;
        let at = |x, y| PhysicalPosition::new(x, y);
        let win = |left, top| Window { hwnd: 7, rect: Rect { left, top, width: 800, height: 600 } };
        let other = |left, top| Window { hwnd: 9, ..win(left, top) };
        let t = Instant::now();
        let mut g = Glide::default();
        // Placed in frame A = (0, 0), drawn after the window moved on to B = (30, -10): at B's offset.
        assert_eq!(g.put(at(100, 200), 1.5, win(0, 0), win(30, -10).rect, t, true), (at(130, 190), How::Appear));
        assert_eq!(g.follow(win(30, -10), t), None, "the same place twice: no second move");
        assert_eq!(g.follow(win(40, 0), t), Some((at(140, 200), false)));
        assert_eq!(g.follow(win(40, 0), t), None);
        // Another window's moves (the focus went to it, its update not placed yet) change nothing.
        assert_eq!(g.follow(other(500, 300), t), None);
        assert!(!g.park(9), "another window minimized");
        assert_eq!(g.shown.unwrap().at(t), at(140, 200));
        // A new spot (frame C = (40, 0)) glides from where the pill is; a move during the glide moves its target and the
        // steps left, not only the current one.
        assert_eq!(g.put(at(100, 260), 1.5, win(40, 0), win(40, 0).rect, t, true), (at(140, 200), How::Glide));
        let end = t + GLIDE;
        assert_eq!(g.shown.unwrap().at(end), at(100, 260));
        assert_eq!(g.follow(win(60, 5), t + GLIDE / 2).map(|p| p.1), Some(false));
        assert_eq!(g.shown.unwrap().at(end), at(120, 265), "the glide ends at the moved spot");
        // Animations off: it moves without a glide; onto another scale it appears.
        assert_eq!(g.put(at(10, 10), 1.5, win(60, 5), win(60, 5).rect, end, false).1, How::Move);
        assert_eq!(g.put(at(10, 10), 2.0, win(60, 5), win(60, 5).rect, end, true).1, How::Appear, "another scale");
        // Minimized: parked; restored, it shows where the window is now.
        assert!(g.park(7));
        assert!(!g.park(7));
        assert_eq!(g.follow(other(70, 5), end), None, "another window doesn't bring it back");
        assert_eq!(g.follow(win(70, 5), end), Some((at(20, 10), true)));
        assert_eq!(g.follow(win(70, 5), end), None);
        // Hidden by an update: nothing follows.
        g.hide();
        assert_eq!(g.follow(win(80, 5), end), None);
        assert!(!g.park(7));

        let r = |left, top| Rect { left, top, width: 20, height: 16 };
        let items = vec![item(1, vec![r(10, 10), r(10, 30)]), item(2, vec![]), item(3, vec![r(50, 70)])];
        let mut d = Drawn { items, hwnd: 7, frame: win(0, 0).rect, window: win(0, 0).rect, ..Drawn::default() };
        assert!(d.follow(win(30, -10)));
        assert!(!d.follow(win(30, -10)), "the same place twice");
        assert!(!d.follow(other(500, 300)), "another window's move");
        let rects: Vec<Vec<Rect>> = d.on_screen().iter().map(|i| i.rects.clone()).collect();
        assert_eq!(rects, [vec![r(40, 0), r(40, 20)], vec![], vec![r(80, 60)]]);
        assert_eq!(d.items[0].rects, [r(10, 10), r(10, 30)], "kept in their frame: nothing adds up");
        assert!(!Drawn::default().follow(win(5, 5)), "no fixes: nothing to draw");
    }

    #[test]
    fn lines_scrolled_out_of_the_field_are_not_drawn() {
        use nitpicky_win::field::Window;
        let win = |left, top| Window { hwnd: 7, rect: Rect { left, top, width: 800, height: 600 } };
        let r = |left, top, width| Rect { left, top, width, height: 16 };
        // The field 100..400 down, 50..450 across: a line under the top edge, one in the middle running past the right edge,
        // one below the bottom, one whose text is half above the top (its bottom, where the line goes, is inside).
        let items = vec![item(1, vec![r(60, 70, 20)]), item(2, vec![r(400, 200, 100), r(60, 216, 30)]), item(3, vec![r(60, 400, 20)]), item(4, vec![r(60, 90, 20)])];
        let field = Rect { left: 50, top: 100, width: 400, height: 300 };
        let mut d = Drawn { items, field, hwnd: 7, frame: win(0, 0).rect, window: win(0, 0).rect, ..Drawn::default() };
        let rects = |d: &Drawn| d.on_screen().iter().map(|i| i.rects.clone()).collect::<Vec<_>>();
        assert_eq!(rects(&d), [vec![], vec![r(400, 200, 50), r(60, 216, 30)], vec![], vec![r(60, 90, 20)]]);
        // The window moved: the field goes with it, so the same lines are drawn.
        assert!(d.follow(win(30, 30)));
        assert_eq!(rects(&d), [vec![], vec![r(430, 230, 50), r(90, 246, 30)], vec![], vec![r(90, 120, 20)]]);
        assert_eq!(d.items[2].rects, [r(60, 400, 20)], "kept: scrolled back in, it is drawn again");
    }

    #[test]
    fn the_glide_eases_out_like_the_extensions() {
        assert!(ease(0.0).abs() < 1e-6 && (ease(1.0) - 1.0).abs() < 1e-6);
        let steps: Vec<f64> = (0..=20).map(|i| ease(i as f64 / 20.0)).collect();
        assert!(steps.windows(2).all(|w| w[1] >= w[0]), "not rising: {steps:?}");
        // Most of the way there early, then settling.
        assert!(ease(0.25) > 0.7 && ease(0.5) > 0.9, "{} {}", ease(0.25), ease(0.5));
    }
}
