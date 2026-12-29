//! Word lookup on the desktop: a double-click on a word in a readable field opens a word card (windows.rs
//! `WordCard`) with its meaning, synonyms and pronunciation, only when the Word lookup setting is on. This is the detector, pure so a test
//! can run it: it is fed from cards.rs's one poll loop (the left button by `GetAsyncKeyState` timing, like hover.rs; the word by the field's
//! selection through UI Automation, which is what a double-click selects: `Checks::peek_selection`, a TextPattern read, never a copy).
//!
//! The extension's rules (content.js "Word lookup"): the card opens `WORD_OPEN_MS` (260) after the double-click, only if the same word is
//! still selected (a third click or a drag makes a longer selection, and nothing opens); Windows selects the space after a double-clicked
//! word, which is trimmed; only one dictionary word qualifies (`isLookupWord`); typing, a click elsewhere, Escape, a changed selection or a
//! scroll closes it. The card never takes focus, so double-clicking a word to retype it still works.

use nitpicky_win::field::Rect;
use nitpicky_win::selwatch::Sel;
use std::time::{Duration, Instant};

/// content.js's WORD_OPEN_MS: a longer selection (a third click, a drag) cancels it.
pub const OPEN_AFTER: Duration = Duration::from_millis(260);
/// How often the open card checks that its word is still selected where it was.
pub const RECHECK: Duration = Duration::from_millis(200);

/// What the detector says to do.
#[derive(Clone, Debug, PartialEq)]
pub enum WordCmd {
    Open { word: String, rect: Rect },
    Close,
}

/// One look at the pointer and keys (cards.rs feeds a press and a release for a quick click).
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub cursor: (i32, i32),
    pub down: bool,
    /// Typing (hover.rs's `typed`) or Escape since the last look.
    pub typed: bool,
    pub escape: bool,
    /// The pointer is on the card (a click there is not "elsewhere").
    pub on_card: bool,
}

/// The extension's `isLookupWord` (writing-tools.js LOOKUP_WORD): a letter, then letters, apostrophes and hyphens, up to 40 characters.
/// The page checks it again with the extension's own function before anything leaves.
pub fn lookup_word(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(char::is_alphabetic) && text.chars().count() <= 40 && chars.all(|c| c.is_alphabetic() || matches!(c, '\'' | '\u{2019}' | '-'))
}

/// What replaces the selection when a synonym chip is clicked (content.js: the word is swapped only if it is still exactly where it
/// was): `replacement`, followed by whatever whitespace the selection ended with (Windows selects the space after a double-clicked
/// word). None when the selection isn't `word` alone, or the replacement is empty or not a word or phrase (no control characters).
pub fn swap_text(selected: &str, word: &str, replacement: &str) -> Option<String> {
    let kept = selected.trim_end();
    if word.is_empty() || kept != word || replacement.trim().is_empty() || replacement.chars().any(char::is_control) {
        return None;
    }
    Some(format!("{replacement}{}", &selected[kept.len()..]))
}

struct Open {
    /// The selection as it was read when the card opened: it closes when the selection is anything else, or has moved.
    sel: Sel,
    checked: Instant,
}

pub struct Detect {
    /// The system's double-click time and distance (`GetDoubleClickTime`, `SM_CXDOUBLECLK`).
    max_gap: Duration,
    max_dist: i32,
    was_down: bool,
    last_press: Option<(Instant, (i32, i32))>,
    /// When the card is to open (a double-click was seen).
    due: Option<Instant>,
    open: Option<Open>,
}

impl Detect {
    pub fn new(max_gap: Duration, max_dist: i32) -> Detect {
        Detect { max_gap, max_dist, was_down: false, last_press: None, due: None, open: None }
    }

    /// Whether a card is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Back to nothing seen (the setting went off, or the card was closed from outside).
    pub fn reset(&mut self) {
        (self.open, self.due, self.last_press) = (None, None, None);
    }

    /// One look. `peek` reads the focused field's selection; it is only called when the card is due and while one is open, at most every
    /// `RECHECK`.
    pub fn step(&mut self, now: Instant, input: &Input, peek: &mut dyn FnMut() -> Option<Sel>) -> Option<WordCmd> {
        let press = input.down && !self.was_down;
        self.was_down = input.down;
        let waiting = self.open.is_some() || self.due.is_some();
        // Typing and Escape close it (and stop one that was about to open); so does a click that isn't on the card.
        let close = waiting && (input.typed || input.escape || (press && !input.on_card));
        if close {
            self.due = None;
        }
        let closed = close && self.open.take().is_some();
        if press {
            // A third click (or a drag) before the card is due makes a longer selection: nothing opens.
            self.due = None;
            let near = |(t, (x, y)): (Instant, (i32, i32))| now.saturating_duration_since(t) <= self.max_gap && (input.cursor.0 - x).abs() <= self.max_dist && (input.cursor.1 - y).abs() <= self.max_dist;
            if self.last_press.is_some_and(near) {
                self.due = Some(now + OPEN_AFTER);
                self.last_press = None;
            } else {
                self.last_press = Some((now, input.cursor));
            }
        }
        if closed {
            return Some(WordCmd::Close);
        }
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            let sel = peek()?;
            let word = sel.text.trim_end();
            if !sel.readable || !lookup_word(word) {
                return None;
            }
            let (word, rect) = (word.to_string(), sel.rect);
            self.open = Some(Open { sel, checked: now });
            return Some(WordCmd::Open { word, rect });
        }
        // Open: still the same word in the same place (a scroll, a window move, a new selection all close it).
        let open = self.open.as_mut().filter(|o| now.saturating_duration_since(o.checked) >= RECHECK)?;
        open.checked = now;
        if peek().as_ref() == Some(&open.sel) {
            return None;
        }
        self.open = None;
        Some(WordCmd::Close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: Duration = Duration::from_millis(500);
    fn r(left: i32, top: i32, width: i32) -> Rect {
        Rect { left, top, width, height: 16 }
    }
    fn sel(text: &str, rect: Rect) -> Sel {
        Sel { text: text.into(), rect, readable: true }
    }
    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }

    /// A rig: the detector, a clock, and the field's selection (what `peek` answers) with a count of the reads.
    struct Rig {
        d: Detect,
        t0: Instant,
        field: Option<Sel>,
        reads: usize,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { d: Detect::new(GAP, 4), t0: Instant::now(), field: None, reads: 0 }
        }
        fn look(&mut self, at: u64, i: Input) -> Option<WordCmd> {
            let (d, field, reads) = (&mut self.d, &self.field, &mut self.reads);
            d.step(ms(self.t0, at), &i, &mut || {
                *reads += 1;
                field.clone()
            })
        }
        fn press(&mut self, at: u64, cursor: (i32, i32)) -> Option<WordCmd> {
            self.look(at, Input { cursor, down: true, ..Input::default() })
        }
        fn release(&mut self, at: u64, cursor: (i32, i32)) -> Option<WordCmd> {
            self.look(at, Input { cursor, down: false, ..Input::default() })
        }
        fn idle(&mut self, at: u64) -> Option<WordCmd> {
            self.release(at, (0, 0))
        }
        /// A double-click at `cursor`, the second press at `at`.
        fn double_click(&mut self, at: u64, cursor: (i32, i32)) {
            assert_eq!(self.press(at - 120, cursor), None);
            assert_eq!(self.release(at - 100, cursor), None);
            assert_eq!(self.press(at, cursor), None);
            assert_eq!(self.release(at + 40, cursor), None);
        }
    }

    const WORD: (i32, i32) = (100, 100);

    #[test]
    fn a_double_click_opens_the_card_after_260_ms_with_the_word_and_where_it_is() {
        let mut g = Rig::new();
        g.field = Some(sel("budget ", r(90, 90, 52)));
        g.double_click(1000, WORD);
        assert_eq!(g.idle(1150), None, "not yet: a longer selection may still be coming");
        assert_eq!(g.reads, 0, "nothing is read before it is due");
        // 260 ms after the second press.
        assert_eq!(g.idle(1259), None);
        assert_eq!(g.idle(1261), Some(WordCmd::Open { word: "budget".into(), rect: r(90, 90, 52) }), "the space Windows selects after the word is trimmed");
        assert_eq!(g.reads, 1);
        assert!(g.d.is_open());
    }

    #[test]
    fn a_single_click_or_two_clicks_too_far_apart_in_time_or_place_open_nothing() {
        let mut g = Rig::new();
        g.field = Some(sel("budget", r(90, 90, 52)));
        g.press(1000, WORD);
        g.release(1040, WORD);
        for at in (1100..2000).step_by(50) {
            assert_eq!(g.idle(at), None);
        }
        // Too slow (over the system's double-click time).
        g.press(3000, WORD);
        g.release(3040, WORD);
        g.press(3700, WORD);
        g.release(3740, WORD);
        for at in (3800..4200).step_by(50) {
            assert_eq!(g.idle(at), None);
        }
        // Too far apart.
        g.press(6000, WORD);
        g.release(6040, WORD);
        g.press(6100, (WORD.0 + 30, WORD.1));
        g.release(6140, (WORD.0 + 30, WORD.1));
        for at in (6200..6600).step_by(50) {
            assert_eq!(g.idle(at), None);
        }
        assert_eq!(g.reads, 0);
    }

    #[test]
    fn a_longer_selection_a_number_or_nothing_selected_opens_nothing() {
        for text in ["two words", "budget for", "2025", "a.b", "", "  ", "x\u{0}", "budget1", "-dash", &"a".repeat(41)] {
            let mut g = Rig::new();
            g.field = Some(sel(text, r(90, 90, 52)));
            g.double_click(1000, WORD);
            assert_eq!(g.idle(1300), None, "{text:?}");
            assert!(!g.d.is_open());
        }
        // A field that can't say (no TextPattern), or no field at all.
        let mut g = Rig::new();
        g.field = Some(Sel { readable: false, ..sel("budget", r(90, 90, 52)) });
        g.double_click(1000, WORD);
        assert_eq!(g.idle(1300), None);
        let mut g = Rig::new();
        g.double_click(1000, WORD);
        assert_eq!(g.idle(1300), None);
    }

    #[test]
    fn the_extensions_word_rule_is_the_rules_here() {
        for ok in ["budget", "don't", "don\u{2019}t", "well-known", "caf\u{e9}", "A", &"a".repeat(40)] {
            assert!(lookup_word(ok), "{ok}");
        }
        for no in ["", "1st", "two words", "a_b", "https://x", "-a", "'a", &"a".repeat(41)] {
            assert!(!lookup_word(no), "{no}");
        }
    }

    #[test]
    fn typing_escape_or_a_click_elsewhere_closes_it_but_a_click_on_the_card_does_not() {
        let open = |g: &mut Rig| {
            g.field = Some(sel("budget", r(90, 90, 52)));
            g.double_click(1000, WORD);
            assert!(matches!(g.idle(1300), Some(WordCmd::Open { .. })));
        };
        let mut g = Rig::new();
        open(&mut g);
        assert_eq!(g.look(1400, Input { typed: true, ..Input::default() }), Some(WordCmd::Close));
        assert!(!g.d.is_open());
        let mut g = Rig::new();
        open(&mut g);
        assert_eq!(g.look(1400, Input { escape: true, ..Input::default() }), Some(WordCmd::Close));
        let mut g = Rig::new();
        open(&mut g);
        assert_eq!(g.look(1400, Input { cursor: (600, 600), down: true, ..Input::default() }), Some(WordCmd::Close));
        let mut g = Rig::new();
        open(&mut g);
        assert_eq!(g.look(1400, Input { cursor: (600, 600), down: true, on_card: true, ..Input::default() }), None, "the card's own button");
        assert!(g.d.is_open());
    }

    #[test]
    fn a_changed_or_moved_selection_closes_it_and_an_unchanged_one_keeps_it_with_few_reads() {
        let mut g = Rig::new();
        g.field = Some(sel("budget ", r(90, 90, 52)));
        g.double_click(1000, WORD);
        assert!(matches!(g.idle(1300), Some(WordCmd::Open { .. })));
        let reads = g.reads;
        // Within 200 ms of the last read: no read.
        assert_eq!(g.idle(1350), None);
        assert_eq!(g.reads, reads);
        assert_eq!(g.idle(1500), None, "still the same word in the same place");
        assert_eq!(g.reads, reads + 1);
        // Scrolled: the same word, somewhere else.
        g.field = Some(sel("budget ", r(90, 60, 52)));
        assert_eq!(g.idle(1700), Some(WordCmd::Close));
        // A different selection.
        let mut g = Rig::new();
        g.field = Some(sel("budget ", r(90, 90, 52)));
        g.double_click(1000, WORD);
        g.idle(1300);
        g.field = Some(sel("budget for the", r(90, 90, 150)));
        assert_eq!(g.idle(1500), Some(WordCmd::Close));
        // Nothing selected any more.
        let mut g = Rig::new();
        g.field = Some(sel("budget ", r(90, 90, 52)));
        g.double_click(1000, WORD);
        g.idle(1300);
        g.field = None;
        assert_eq!(g.idle(1500), Some(WordCmd::Close));
    }

    #[test]
    fn a_third_click_before_it_opens_makes_it_a_longer_selection_and_nothing_opens() {
        let mut g = Rig::new();
        g.field = Some(sel("budget ", r(90, 90, 52)));
        g.double_click(1000, WORD);
        // The third click lands within the window, then the field has the whole line selected.
        g.press(1120, WORD);
        g.release(1160, WORD);
        g.field = Some(sel("the budget for next year", r(10, 90, 300)));
        assert_eq!(g.idle(1450), None);
        assert!(!g.d.is_open());
    }

    /// A synonym chip swaps the word in the writer's text (content.js: only if the word is still exactly where it
    /// was). Windows selects the space after a double-clicked word, and that stays.
    #[test]
    fn a_swap_replaces_the_word_and_keeps_the_space_windows_selected_after_it() {
        assert_eq!(swap_text("budget", "budget", "plan"), Some("plan".into()));
        assert_eq!(swap_text("budget ", "budget", "plan"), Some("plan ".into()));
        assert_eq!(swap_text("budget \r\n", "budget", "plan"), Some("plan \r\n".into()));
        assert_eq!(swap_text("Budget", "Budget", "Plan"), Some("Plan".into()));
    }

    #[test]
    fn a_swap_is_refused_unless_the_same_word_is_still_the_whole_selection() {
        for (selected, word) in [("the budget", "budget"), ("budgets", "budget"), ("plan", "budget"), ("", "budget"), (" budget", "budget"), ("budget", "")] {
            assert_eq!(swap_text(selected, word, "plan"), None, "{selected:?} for {word:?}");
        }
        // Nothing to put in, or something that isn't a word or phrase: no line breaks or control characters.
        for bad in ["", "  ", "pl\nan", "pl\u{7}an"] {
            assert_eq!(swap_text("budget", "budget", bad), None, "{bad:?}");
        }
        assert_eq!(swap_text("budget", "budget", "a lot"), Some("a lot".into()), "a phrase is fine, as in the extension");
    }

    #[test]
    fn reset_forgets_everything_seen() {
        let mut g = Rig::new();
        g.field = Some(sel("budget", r(90, 90, 52)));
        g.double_click(1000, WORD);
        g.d.reset();
        assert_eq!(g.idle(1300), None);
        assert!(!g.d.is_open());
    }
}
