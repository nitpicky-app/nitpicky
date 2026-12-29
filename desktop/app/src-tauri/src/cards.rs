//! The suggestion cards on the desktop: a thread that, while underlines show, looks at the pointer and the
//! keys every 50 ms (`nitpicky_win::run::Keys`, no hooks: the keys still reach the app), feeds hover.rs's `Tracker`, and shows or
//! hides the card window (windows.rs `Card`) as it says. Only in the underline apps (Notepad, Word): that is where the overlay
//! draws underlines.
//!
//! The same loop also runs the selection row's poll, in every readable app, not only the underline apps: every
//! 200 ms it asks the checks for the focused field's selection (`Checks::peek_selection`: a TextPattern read, never a copy), feeds
//! selwatch.rs's `Watch` and shows or hides the `selbar` window (windows.rs `SelBar`); it also tells the pill and the panel whether
//! a selection exists (`selection-state`), which is what puts the pill into selection mode.
//!
//! The card's Accept and Dismiss are the panel's own commands (commands.rs `accept`, `dismiss`); its Next is `card_next`; the page
//! then asks for `card_close`. The page reports its height (`card_layout`) and, after its shrink, `card_hidden`.

use crate::follow::ChecksNow;
use crate::commands::Panel;
use crate::windows::{Card, Overlay, SelBar, WordCard};
use crate::words::{self, Detect, WordCmd};
use nitpicky_win::field::Rect;
use nitpicky_win::hover::{fix_at_caret, inside, CardCmd, FixId, How, Input, Tracker};
use nitpicky_win::run::{Keys, Look};
use nitpicky_win::selwatch::{Sel, SelCmd, Watch};
use nitpicky_win::session::Item;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetSystemMetrics, SM_CXDOUBLECLK};

/// Whether the Word lookup setting is on, asked every look (the writer can turn it on or off at any time).
pub type Flag = Box<dyn Fn() -> bool + Send>;

/// How often the pointer and keys are looked at while underlines show.
const EVERY: Duration = Duration::from_millis(50);

/// How often the focused field's selection is looked at.
const SELECTION_EVERY: Duration = Duration::from_millis(200);

/// What the pill and the panel are told about the focused field's selection (`selection-state`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// No field, or nothing selected.
    None,
    /// A readable, non-empty selection: a pill click opens the selection view.
    Selected,
    /// A field that can't say what is selected without a copy: the panel offers "Use selected text".
    Unreadable,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::None => "none",
            Mode::Selected => "selected",
            Mode::Unreadable => "unreadable",
        }
    }
}

/// The mode for one poll's answer.
pub fn mode_of(sel: &Option<Sel>) -> Mode {
    match sel {
        Some(s) if !s.readable => Mode::Unreadable,
        Some(s) if !s.text.trim().is_empty() => Mode::Selected,
        _ => Mode::None,
    }
}

/// What the card page shows (`card-open`): one fix, its place among the fixes in text order, and how the card was opened.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct CardFix {
    pub id: u64,
    pub original: String,
    pub replacement: String,
    pub reason: String,
    pub kind: Option<String>,
    /// The rules.json id of the layer that made it: the card's Tip line and Report read it.
    pub rule: Option<String>,
    /// The sentence the fix is in, for Report (the card page builds the issue text from it).
    pub sentence: String,
    /// 1-based among all the fixes by position, and how many there are.
    pub index: usize,
    pub total: usize,
    pub how: &'static str,
}

/// Fix `id`'s card, or None if it is gone.
pub fn view(items: &[Item], id: u64, how: How) -> Option<CardFix> {
    let mut order: Vec<&Item> = items.iter().collect();
    order.sort_by_key(|i| i.start);
    let index = order.iter().position(|i| i.id == id)?;
    let i = order[index];
    Some(CardFix { id, original: i.original.clone(), replacement: i.replacement.clone(), reason: i.reason.clone(), kind: i.kind.clone(), rule: i.rule.clone(), sentence: i.sentence.clone(), index: index + 1, total: order.len(), how: if how == How::Hover { "Hover" } else { "Click" } })
}

/// The fix after `id` in text order that has an underline on screen, wrapping round; None when there is no other one.
pub fn next_id(items: &[Item], id: u64) -> Option<u64> {
    let mut order: Vec<&Item> = items.iter().filter(|i| !i.rects.is_empty() || i.id == id).collect();
    order.sort_by_key(|i| i.start);
    let at = order.iter().position(|i| i.id == id)?;
    order.iter().cycle().skip(at + 1).take(order.len() - 1).find(|i| !i.rects.is_empty()).map(|i| i.id)
}

/// Whether the window under the screen point belongs to this app (the panel, the pill, a card). The click-through overlay is never hit.
fn over_ours((x, y): (i32, i32)) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, WindowFromPoint};
    let mut pid = 0;
    unsafe {
        let under = WindowFromPoint(POINT { x, y });
        !under.is_invalid() && GetWindowThreadProcessId(under, Some(&mut pid)) != 0 && pid == GetCurrentProcessId()
    }
}

/// Every underline on screen: a wrapped fix has a rect per line, all under its id.
pub fn rects(items: &[Item]) -> Vec<(FixId, Rect)> {
    items.iter().flat_map(|i| i.rects.iter().map(|r| (i.id, *r))).collect()
}

/// The underline a card for `id` sits by: the line under the pointer (a wrapped fix opens at the hovered line), else its first
/// line; and that line's number. None when it has none on screen.
pub fn anchor_for(items: &[Item], id: u64, cursor: (i32, i32)) -> Option<(Rect, usize)> {
    let lines = &items.iter().find(|i| i.id == id)?.rects;
    let line = lines.iter().position(|r| inside(cursor, r)).unwrap_or(0);
    lines.get(line).map(|r| (*r, line))
}

/// Whether any fix's lines changed place since `before` (a scroll, a window move): the same fix, other rects. Fixes that came or
/// went (a recheck) don't count.
pub fn moved(before: &[(FixId, Rect)], now: &[(FixId, Rect)]) -> bool {
    let lines = |all: &[(FixId, Rect)], id: FixId| all.iter().filter(|(i, _)| *i == id).map(|(_, r)| *r).collect::<Vec<_>>();
    now.iter().any(|(id, _)| before.iter().any(|(b, _)| b == id) && lines(before, *id) != lines(now, *id))
}

pub struct Cards {
    card: Arc<Card>,
    overlay: Arc<Overlay>,
    selbar: Arc<SelBar>,
    panel: Arc<Panel>,
    words: Arc<WordCard>,
    /// The last poll saw a readable selection (the pill's click opens the selection view).
    selecting: AtomicBool,
    /// Called when a readable selection starts or ends: the pill is placed again (it takes the wide size for the selection's count).
    on_selection: Box<dyn Fn() + Send + Sync>,
    s: Mutex<Inner>,
}

struct Inner {
    tracker: Tracker,
    watch: Watch,
    mode: Mode,
    /// The open card's fix and the line of it the card sits by.
    open: Option<(FixId, usize)>,
}

impl Cards {
    /// Starts the poll thread, for the app's lifetime. `checks`: the running checks, asked where the caret is after a click.
    pub fn start(card: Arc<Card>, overlay: Arc<Overlay>, selbar: Arc<SelBar>, panel: Arc<Panel>, words: Arc<WordCard>, lookup_on: Flag, checks: ChecksNow, on_selection: Box<dyn Fn() + Send + Sync>) -> Arc<Cards> {
        let s = Inner { tracker: Tracker::new(), watch: Watch::default(), mode: Mode::None, open: None };
        let cards = Arc::new(Cards { card, overlay, selbar, panel, words, selecting: AtomicBool::new(false), on_selection, s: Mutex::new(s) });
        let me = cards.clone();
        std::thread::spawn(move || me.run(checks, lookup_on));
        cards
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The card shrinks away and hover starts over (its Accept, Dismiss, or the page's own close).
    pub fn close(&self) {
        let mut s = self.lock();
        s.tracker.reset();
        s.open = None;
        self.card.close();
    }

    /// The card's Next: a card for the next fix, which stays like a click card.
    pub fn next(&self, id: FixId) {
        let Some((_, items)) = self.overlay.fixes() else { return };
        let Some(next) = next_id(&items, id) else { return };
        self.show(next);
    }

    /// The open card's fix, if one is open.
    pub fn open_id(&self) -> Option<FixId> {
        self.lock().open.map(|(id, _)| id)
    }

    /// A card for fix `next` (Alt+J with none open, and Next), which stays like a click card; nothing if it has no underline on screen.
    pub fn show(&self, next: FixId) {
        let Some((_, items)) = self.overlay.fixes() else { return };
        let (Some((anchor, line)), Some(v)) = (anchor_for(&items, next, (i32::MIN, i32::MIN)), view(&items, next, How::Click)) else { return };
        let mut s = self.lock();
        s.tracker.force_open(next);
        s.open = Some((next, line));
        self.card.open(next, anchor, &v);
    }

    /// A readable selection exists (as of the last poll): a pill click opens the panel's selection view.
    pub fn selecting(&self) -> bool {
        self.selecting.load(SeqCst)
    }

    /// One look at the focused field's selection: the pill's mode, and the selection row (hidden while the panel is open).
    // ponytail: runs on this thread, so a busy app (the read waits up to 300 ms) delays the next hover look by that much; a thread
    // of its own if hover timing proves to suffer.
    fn look_at_selection(&self, checks: &ChecksNow) {
        let sel = checks().and_then(|c| c.peek_selection());
        let mode = mode_of(&sel);
        let (cmd, toggled) = {
            let mut s = self.lock();
            let toggled = (mode == Mode::Selected) != (s.mode == Mode::Selected);
            if mode != s.mode {
                s.mode = mode;
                self.selecting.store(mode == Mode::Selected, SeqCst);
                self.selbar.mode(mode.name());
            }
            (s.watch.step(if self.panel.is_open() { None } else { sel }), toggled)
        };
        if toggled {
            (self.on_selection)();
        }
        match cmd {
            Some(SelCmd::Show(sel)) => self.selbar.show(sel.rect),
            Some(SelCmd::Hide) => self.selbar.hide(),
            None => {}
        }
    }

    /// One look for the word card (words.rs): a double-click on a word opens it, typing, Escape or a click elsewhere closes it. Only while
    /// Word lookup is on; the selection is read (TextPattern, never a copy) only once a double-click is due and while a card is open.
    fn word_step(&self, detect: &mut Detect, look: &Look, checks: &ChecksNow) {
        let on_card = self.words.rect_now().is_some_and(|r| inside(look.cursor, &r));
        // A click shorter than a look (down and up between two) is fed as both.
        let presses: &[bool] = if look.tapped { &[true, false] } else { &[look.down] };
        for (n, &down) in presses.iter().enumerate() {
            let first = n == 0;
            let input = words::Input { cursor: look.cursor, down, typed: first && look.typed, escape: first && look.escape, on_card };
            match detect.step(Instant::now(), &input, &mut || checks().and_then(|c| c.peek_selection())) {
                Some(WordCmd::Open { word, rect }) => {
                    // The double-click's first click may have opened a suggestion on an underlined word: that isn't what was asked for.
                    self.close();
                    self.words.open(rect, &word);
                }
                Some(WordCmd::Close) => self.words.close(),
                None => {}
            }
        }
    }

    fn run(&self, checks: ChecksNow, lookup_on: Flag) {
        let mut keys = Keys::default();
        // ponytail: the system's double-click distance is a rectangle around the first click; this treats its width as a radius.
        let mut detect = Detect::new(Duration::from_millis(unsafe { GetDoubleClickTime() } as u64), unsafe { GetSystemMetrics(SM_CXDOUBLECLK) }.max(4));
        let mut before: Vec<(FixId, Rect)> = vec![];
        let mut selection_at = Instant::now();
        loop {
            std::thread::sleep(EVERY);
            if selection_at.elapsed() >= SELECTION_EVERY {
                selection_at = Instant::now();
                self.look_at_selection(&checks);
            }
            let fixes = self.overlay.fixes();
            let words_on = lookup_on();
            // One look of the pointer and keys per round (a second would find nothing new), for whichever of the two needs it.
            let mut look = (fixes.is_some() || words_on).then(|| keys.look());
            if words_on {
                if let Some(l) = &look {
                    self.word_step(&mut detect, l, &checks);
                }
            } else if detect.is_open() {
                detect.reset();
                self.words.close();
            }
            // Only while underlines show; otherwise nothing is looked at.
            let Some((hwnd, items)) = fixes else {
                before.clear();
                let mut s = self.lock();
                if s.open.is_some() {
                    s.tracker.reset();
                    s.open = None;
                    self.card.close();
                }
                continue;
            };
            let Some(look) = look.take() else { continue };
            let now = rects(&items);
            let scrolled = moved(&before, &now);
            before = now.clone();
            let front = unsafe { GetForegroundWindow() }.0 as isize;
            let blurred = hwnd != 0 && front != 0 && front != hwnd;
            // A click shorter than a look (down and up between two) is fed as both.
            let presses: &[bool] = if look.tapped { &[true, false] } else { &[look.down] };
            for (n, &down) in presses.iter().enumerate() {
                let first = n == 0;
                let input = Input { cursor: look.cursor, rects: now.clone(), mouse_down: down, typing: first && look.typed, escape: first && look.escape, scrolled: first && scrolled, blurred, ..Input::default() };
                self.step(input, &items, &checks);
            }
        }
    }

    fn step(&self, mut input: Input, items: &[Item], checks: &ChecksNow) {
        input.card_rect = self.card.rect_now();
        let on_card = input.card_rect.is_some_and(|r| inside(input.cursor, &r));
        // A click on a window of ours (the panel's Accept: its Apply moves the caret into the fix's words) isn't one into the writer's text.
        input.ours = over_ours(input.cursor);
        // The caret is read (one UI Automation call) only once the button has come up, and not on the card itself or another window of ours.
        if self.lock().tracker.mouse_up_seen(input.mouse_down) && !on_card && !input.ours {
            let spans: Vec<_> = items.iter().map(|i| (i.id, i.start, i.end)).collect();
            input.caret_in = checks().and_then(|c| c.caret()).and_then(|c| fix_at_caret(&spans, c));
        }
        let mut s = self.lock();
        match s.tracker.step(Instant::now(), &input) {
            Some(CardCmd::Open { fix, how }) => match (anchor_for(items, fix, input.cursor), view(items, fix, how)) {
                (Some((anchor, line)), Some(v)) => {
                    s.open = Some((fix, line));
                    self.card.open(fix, anchor, &v);
                }
                _ => s.tracker.reset(),
            },
            Some(CardCmd::Close) => {
                s.open = None;
                self.card.close();
            }
            // The open card goes with its underline (a scroll or a window move), by the same line of it.
            None => {
                if let Some(anchor) = s.open.and_then(|(fix, line)| items.iter().find(|i| i.id == fix)?.rects.get(line).copied()) {
                    self.card.reanchor(anchor);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32) -> Rect {
        Rect { left, top, width: 40, height: 16 }
    }

    fn item(id: u64, start: usize, rects: Vec<Rect>) -> Item {
        Item { id, start, end: start + 3, original: format!("o{id}"), replacement: format!("r{id}"), reason: format!("why{id}"), careful: false, kind: Some("grammar".into()), rule: None, rects, key: String::new(), context: String::new(), sentence: String::new() }
    }

    /// Ids out of text order (a careful fix came last), one scrolled out of the field (no rects), one wrapped over two lines.
    fn items() -> Vec<Item> {
        vec![item(5, 40, vec![r(10, 300)]), item(2, 10, vec![r(10, 100)]), item(9, 20, vec![]), item(3, 30, vec![r(400, 130), r(10, 150)])]
    }

    #[test]
    fn the_pill_is_in_selection_mode_only_for_a_readable_non_empty_selection() {
        let sel = |text: &str, readable| Some(Sel { text: text.into(), rect: r(0, 0), readable });
        assert_eq!(mode_of(&sel("one", true)), Mode::Selected, "the pill takes any selection; the row needs the minimum words");
        assert_eq!(mode_of(&sel("  
", true)), Mode::None);
        assert_eq!(mode_of(&sel("", true)), Mode::None);
        assert_eq!(mode_of(&None), Mode::None);
        assert_eq!(mode_of(&sel("", false)), Mode::Unreadable, "no selection pattern: the panel offers Use selected text");
        assert_eq!(Mode::Unreadable.name(), "unreadable");
    }

    #[test]
    fn the_card_says_where_the_fix_is_among_all_of_them_in_text_order() {
        let v = view(&items(), 3, How::Hover).unwrap();
        assert_eq!((v.id, v.index, v.total, v.how), (3, 3, 4, "Hover"));
        assert_eq!((v.original.as_str(), v.replacement.as_str(), v.reason.as_str(), v.kind.as_deref()), ("o3", "r3", "why3", Some("grammar")));
        assert_eq!(view(&items(), 2, How::Click).unwrap().index, 1);
        assert_eq!(view(&items(), 2, How::Click).unwrap().how, "Click");
        assert_eq!(view(&items(), 99, How::Click), None);
    }

    #[test]
    fn next_goes_round_the_fixes_that_have_an_underline() {
        // Text order 2, 9 (off screen), 3, 5.
        assert_eq!(next_id(&items(), 2), Some(3), "skips the one with no underline");
        assert_eq!(next_id(&items(), 3), Some(5));
        assert_eq!(next_id(&items(), 5), Some(2), "wraps");
        assert_eq!(next_id(&[item(1, 0, vec![r(0, 0)])], 1), None, "no other one");
        assert_eq!(next_id(&items(), 99), None);
    }

    #[test]
    fn underlines_are_one_rect_per_line() {
        let all = rects(&items());
        assert_eq!(all.iter().map(|(id, _)| *id).collect::<Vec<_>>(), vec![5, 2, 3, 3]);
        assert_eq!(all[3].1, r(10, 150));
    }

    #[test]
    fn a_wrapped_fix_opens_its_card_at_the_hovered_line() {
        let items = items();
        assert_eq!(anchor_for(&items, 3, (420, 138)), Some((r(400, 130), 0)));
        assert_eq!(anchor_for(&items, 3, (20, 158)), Some((r(10, 150), 1)), "the second line");
        assert_eq!(anchor_for(&items, 3, (900, 900)), Some((r(400, 130), 0)), "the pointer elsewhere (a click by keys): the first line");
        assert_eq!(anchor_for(&items, 9, (0, 0)), None, "off screen");
    }

    #[test]
    fn a_scroll_is_the_same_fix_in_another_place_not_new_fixes() {
        let a = vec![(1, r(10, 100)), (2, r(10, 130)), (2, r(10, 150))];
        assert!(!moved(&a, &a));
        assert!(moved(&a, &[(1, r(10, 80)), (2, r(10, 110)), (2, r(10, 130))]), "scrolled up 20");
        assert!(moved(&a, &[(1, r(10, 100)), (2, r(10, 130))]), "one line scrolled out");
        // A recheck: new ids, or fixes gone or added, is no scroll.
        assert!(!moved(&a, &[(7, r(10, 100)), (8, r(10, 300))]));
        assert!(!moved(&a, &[(1, r(10, 100)), (2, r(10, 130)), (2, r(10, 150)), (3, r(10, 400))]));
        assert!(!moved(&[], &a));
    }
}
