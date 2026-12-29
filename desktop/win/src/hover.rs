//! When a suggestion card opens and closes on the desktop: a pure state machine, polled about every 50 ms
//! while underlines show. No Win32 here (the pointer and keys are read in run.rs's `Keys`, the card window is the app's), so the
//! timings are tested with made-up clocks. The extension's rules (its content.js has the same constants):
//!   - hover: the pointer rests 400 ms on one underline: a card opens; it closes 300 ms after the pointer has left both the
//!     underline and the card;
//!   - click: a mouse click that puts the caret inside an underlined word opens a card that stays until a click elsewhere
//!     (arrow keys never open one);
//!   - typing or Escape closes any card;
//!   - a press inside a hover card makes it a click card (the extension's card click);
//!   - hover also gives up on a scroll, a press elsewhere and the writer's window losing the front (a click card stays through a scroll and
//!     a lost front), and none of those (nor typing
//!     or Escape) lets the same resting pointer open one again until the pointer moves, as with the extension's mouse events;
//!   - nothing at all for touch.

use crate::field::Rect;
use std::time::{Duration, Instant};

/// A suggestion, by the session's item id.
pub type FixId = u64;

/// The pointer must rest this long on one underline before its card opens.
pub const HOVER_OPEN: Duration = Duration::from_millis(400);
/// A hover-opened card closes this long after the pointer left both the underline and the card.
pub const HOVER_CLOSE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Hover,
    Click,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardCmd {
    /// Show the card for `fix` (or change the open card to it, or to how it was opened).
    Open { fix: FixId, how: How },
    Close,
}

/// One look at the world.
#[derive(Clone, Debug, Default)]
pub struct Input {
    /// The pointer, in screen pixels.
    pub cursor: (i32, i32),
    /// Where each fix's underline is now on screen (a wrapped fix has a rect per line, all with its id).
    pub rects: Vec<(FixId, Rect)>,
    /// The card window's rect while it is shown.
    pub card_rect: Option<Rect>,
    /// The left button is down.
    pub mouse_down: bool,
    /// Asked for only when `Tracker::mouse_up_seen` says so: the fix whose words hold the caret (nothing selected).
    pub caret_in: Option<FixId>,
    /// A key that changes text went down since the last look.
    pub typing: bool,
    pub escape: bool,
    /// The text moved on screen (a scroll or a window move) since the last look.
    pub scrolled: bool,
    /// The writer's window is not in front.
    pub blurred: bool,
    /// The pointer is a finger or a pen: no hover.
    pub touch: bool,
    /// The pointer is over a window of this app (the panel, the pill, a card): a click there is not a click into the writer's text.
    pub ours: bool,
}

#[derive(Default)]
pub struct Tracker {
    /// The pointer rests on this fix since then.
    dwell: Option<(FixId, Instant)>,
    /// The card shown, and how it was opened.
    open: Option<(FixId, How)>,
    /// A hover card: since when the pointer has been off both the underline and the card.
    away: Option<Instant>,
    /// The last pointer position, and whether it has moved since typing, a scroll and so on (only then does hover start).
    last: Option<(i32, i32)>,
    armed: bool,
    was_down: bool,
    /// The press now down began on a window of ours (`Input::ours`).
    down_ours: bool,
}

/// Whether the screen point is inside `r`.
pub fn inside((x, y): (i32, i32), r: &Rect) -> bool {
    x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height
}

/// The fix whose words hold a caret at character `caret` (the extension's rule: start <= caret <= end), from each fix's
/// (id, start, end) in the characters of the read.
pub fn fix_at_caret(spans: &[(FixId, usize, usize)], caret: usize) -> Option<FixId> {
    spans.iter().find(|(_, s, e)| s <= &caret && &caret <= e).map(|(id, _, _)| *id)
}

fn fix_at(rects: &[(FixId, Rect)], at: (i32, i32)) -> Option<FixId> {
    rects.iter().find(|(_, r)| inside(at, r)).map(|(id, _)| *id)
}

impl Tracker {
    pub fn new() -> Tracker {
        Tracker::default()
    }

    /// Whether the next `Input` needs `caret_in` (the left button has just come up): the caret read is a UI Automation call, so
    /// it is made only then.
    pub fn mouse_up_seen(&self, mouse_down: bool) -> bool {
        self.was_down && !mouse_down
    }

    /// The card was closed from outside (its Accept, Dismiss or Next, or the underlines going): start over. Hover waits for the
    /// pointer to move.
    pub fn reset(&mut self) {
        *self = Tracker { last: self.last, was_down: self.was_down, down_ours: self.down_ours, ..Tracker::default() };
    }

    /// A card the app opened itself (Next): a click card for `fix`, which stays until a click elsewhere, typing or Escape.
    pub fn force_open(&mut self, fix: FixId) {
        self.dwell = None;
        self.away = None;
        self.open = Some((fix, How::Click));
    }

    /// What the card does after this look, at `now`.
    pub fn step(&mut self, now: Instant, i: &Input) -> Option<CardCmd> {
        if i.touch {
            return None;
        }
        let (down, up) = (i.mouse_down && !self.was_down, self.was_down && !i.mouse_down);
        self.was_down = i.mouse_down;
        if down {
            self.down_ours = i.ours;
        }
        // A click on our own window (the panel's Accept: its Apply puts the caret in the fix's words) is not a click into the writer's text.
        let ours = i.ours || (up && self.down_ours);
        // The first look only notes where the pointer is: a pointer resting under fresh underlines opens nothing.
        if self.last.is_some_and(|l| l != i.cursor) {
            self.armed = true;
        }
        self.last = Some(i.cursor);
        let on_card = i.card_rect.as_ref().is_some_and(|r| inside(i.cursor, r));
        let on_fix = fix_at(&i.rects, i.cursor);
        // A press inside a hover card uses it (the extension's card click): it stays like a click-opened card.
        if let (true, true, Some((fix, How::Hover))) = (down, on_card, self.open) {
            self.open = Some((fix, How::Click));
            self.away = None;
        }
        let hovering = matches!(self.open, Some((_, How::Hover)));

        // A press elsewhere (not on an underline: that may be a click into a word, decided at its mouse-up, and not on the card).
        let press_elsewhere = down && !on_card && on_fix.is_none();
        if i.typing || i.escape || i.blurred || i.scrolled || press_elsewhere {
            self.armed = false;
            self.dwell = None;
        }
        // A click card stays through a scroll and the window losing the front, as the extension's does (until its words leave the field,
        // below); typing, Escape and a press elsewhere end any card.
        if i.typing || i.escape || press_elsewhere || ((i.scrolled || i.blurred) && hovering) {
            return self.close();
        }
        // Its words are gone (a recheck gave every fix a new id) or scrolled out of the field.
        if self.open.is_some_and(|(fix, _)| !i.rects.iter().any(|(id, _)| *id == fix)) {
            return self.close();
        }
        if up && !on_card && !ours {
            let caret = i.caret_in.filter(|f| i.rects.iter().any(|(id, _)| id == f));
            match (caret, self.open) {
                (Some(f), Some((o, How::Click))) if f == o => {}
                (Some(fix), _) => {
                    self.dwell = None;
                    self.away = None;
                    self.open = Some((fix, How::Click));
                    return Some(CardCmd::Open { fix, how: How::Click });
                }
                // A click that left the caret in no fix (or none that can be told): a card stays only if it was on its own words.
                (None, Some((o, _))) if on_fix != Some(o) => return self.close(),
                _ => {}
            }
        }
        // While the button is down nothing is decided: the press is on a word, the card, or a drag.
        if i.mouse_down {
            self.dwell = None;
            self.away = None;
            return None;
        }
        match self.open {
            Some((fix, How::Hover)) => {
                if on_card || on_fix == Some(fix) {
                    self.away = None;
                } else if now.saturating_duration_since(*self.away.get_or_insert(now)) >= HOVER_CLOSE {
                    return self.close();
                }
            }
            Some((_, How::Click)) => {
                self.dwell = None;
                return None;
            }
            None => {}
        }
        // Another underline than the open card's: its own 400 ms, counted from arriving there.
        match on_fix.filter(|f| self.armed && self.open.map(|o| o.0) != Some(*f)) {
            Some(fix) => {
                let since = match self.dwell {
                    Some((f, t)) if f == fix => t,
                    _ => {
                        self.dwell = Some((fix, now));
                        now
                    }
                };
                if now.saturating_duration_since(since) >= HOVER_OPEN {
                    self.dwell = None;
                    self.away = None;
                    self.open = Some((fix, How::Hover));
                    return Some(CardCmd::Open { fix, how: How::Hover });
                }
            }
            None => self.dwell = None,
        }
        None
    }

    fn close(&mut self) -> Option<CardCmd> {
        self.away = None;
        self.open.take().map(|_| CardCmd::Close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;
    const A: FixId = 1;
    const B: FixId = 2;
    const C: FixId = 3;

    fn rect(left: i32, top: i32) -> Rect {
        Rect { left, top, width: 50, height: 16 }
    }

    /// Three underlines side by side on one line, and the card below the first.
    fn world(cursor: (i32, i32)) -> Input {
        Input { cursor, rects: vec![(A, rect(100, 100)), (B, rect(200, 100)), (C, rect(300, 100))], ..Input::default() }
    }

    const ON_A: (i32, i32) = (110, 108);
    const ON_B: (i32, i32) = (210, 108);
    const ON_C: (i32, i32) = (310, 108);
    const AWAY: (i32, i32) = (600, 600);
    const ON_CARD: (i32, i32) = (120, 140);

    fn card() -> Option<Rect> {
        Some(Rect { left: 100, top: 130, width: 300, height: 150 })
    }

    /// A tracker whose pointer has been seen moving (hover is armed), at time `t0` with the pointer away.
    fn armed(t0: Instant) -> Tracker {
        let mut t = Tracker::new();
        assert_eq!(t.step(t0, &world((0, 0))), None);
        assert_eq!(t.step(t0, &world(AWAY)), None);
        t
    }

    /// A hover card for A, open at `t0 + 400`.
    fn hovering(t0: Instant) -> Tracker {
        let mut t = armed(t0);
        t.step(t0 + MS(10), &world(ON_A));
        assert_eq!(t.step(t0 + MS(410), &world(ON_A)), Some(CardCmd::Open { fix: A, how: How::Hover }));
        t
    }

    fn with_card(mut i: Input) -> Input {
        i.card_rect = card();
        i
    }

    /// The Accept button is in our own panel. Its click's Apply selects and replaces the words, so
    /// the caret is in the accepted fix's words (its item stays until the recheck) when the button comes up, with the pointer on the
    /// panel: no card opens, whatever the caret says, and the press that began there doesn't either when the pointer slid off.
    #[test]
    fn a_click_on_our_own_window_opens_no_card_even_if_an_apply_put_the_caret_in_a_fix() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        t.step(t0, &Input { mouse_down: true, ours: true, ..world(AWAY) });
        assert!(t.mouse_up_seen(false), "the caret is still asked for: the app decides whether to read it");
        assert_eq!(t.step(t0 + MS(50), &Input { caret_in: Some(A), ours: true, ..world(AWAY) }), None);
        assert_eq!(t.step(t0 + MS(900), &world(AWAY)), None);
        // The pointer slid off the panel before the button came up: the press began on our window, so it is still not a click into a word.
        t.step(t0 + MS(1000), &Input { mouse_down: true, ours: true, ..world(AWAY) });
        assert_eq!(t.step(t0 + MS(1050), &Input { caret_in: Some(A), ..world(ON_A) }), None);
        // A click into the writer's text still opens one.
        assert_eq!(click_a(&mut t, t0 + MS(2000)), Some(CardCmd::Open { fix: A, how: How::Click }));
    }

    /// A click on A: down, then up with the caret in A's words.
    fn click_a(t: &mut Tracker, at: Instant) -> Option<CardCmd> {
        t.step(at, &Input { mouse_down: true, ..world(ON_A) });
        assert!(t.mouse_up_seen(false));
        t.step(at + MS(50), &Input { caret_in: Some(A), ..world(ON_A) })
    }

    #[test]
    fn a_pointer_resting_400_ms_on_an_underline_opens_a_hover_card() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        assert_eq!(t.step(t0 + MS(100), &world(ON_A)), None);
        assert_eq!(t.step(t0 + MS(450), &world(ON_A)), None);
        assert_eq!(t.step(t0 + MS(500), &world(ON_A)), Some(CardCmd::Open { fix: A, how: How::Hover }));
        assert_eq!(t.step(t0 + MS(550), &world(ON_A)), None, "once");
    }

    #[test]
    fn at_399_ms_it_is_not_open_yet() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        t.step(t0, &world(ON_A));
        assert_eq!(t.step(t0 + MS(399), &world(ON_A)), None);
        assert_eq!(t.step(t0 + MS(400), &world(ON_A)), Some(CardCmd::Open { fix: A, how: How::Hover }));
    }

    #[test]
    fn a_fast_pass_over_three_underlines_opens_nothing() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        for (ms, at) in [(0, ON_A), (100, ON_B), (200, ON_C), (300, AWAY), (500, AWAY), (900, AWAY)] {
            assert_eq!(t.step(t0 + MS(ms), &world(at)), None, "at {ms} ms");
        }
    }

    #[test]
    fn resting_on_the_second_underline_counts_from_arriving_there() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        t.step(t0, &world(ON_A));
        t.step(t0 + MS(350), &world(ON_B));
        assert_eq!(t.step(t0 + MS(450), &world(ON_B)), None, "100 ms on B, 450 ms in all");
        assert_eq!(t.step(t0 + MS(750), &world(ON_B)), Some(CardCmd::Open { fix: B, how: How::Hover }));
    }

    #[test]
    fn a_pointer_that_never_moved_opens_nothing() {
        // The underlines appear under a resting pointer (a check finished): the extension has no mouse event then either.
        let t0 = Instant::now();
        let mut t = Tracker::new();
        for ms in [0, 200, 400, 800, 1600] {
            assert_eq!(t.step(t0 + MS(ms), &world(ON_A)), None, "at {ms} ms");
        }
    }

    #[test]
    fn a_hover_card_closes_300_ms_after_the_pointer_left_both() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        let t1 = t0 + MS(1000);
        assert_eq!(t.step(t1, &with_card(world(AWAY))), None);
        assert_eq!(t.step(t1 + MS(299), &with_card(world(AWAY))), None);
        assert_eq!(t.step(t1 + MS(300), &with_card(world(AWAY))), Some(CardCmd::Close));
    }

    #[test]
    fn coming_back_at_299_ms_keeps_it_and_the_next_leaving_counts_afresh() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        let t1 = t0 + MS(1000);
        t.step(t1, &with_card(world(AWAY)));
        assert_eq!(t.step(t1 + MS(299), &with_card(world(ON_A))), None, "back on the underline");
        assert_eq!(t.step(t1 + MS(350), &with_card(world(AWAY))), None);
        assert_eq!(t.step(t1 + MS(600), &with_card(world(AWAY))), None, "250 ms into the second leaving");
        assert_eq!(t.step(t1 + MS(650), &with_card(world(AWAY))), Some(CardCmd::Close));
    }

    #[test]
    fn the_pointer_on_the_card_keeps_a_hover_card_open() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        let t1 = t0 + MS(1000);
        for ms in [0, 100, 300, 1000, 5000] {
            assert_eq!(t.step(t1 + MS(ms), &with_card(world(ON_CARD))), None, "at {ms} ms");
        }
        // Leaving the card starts the 300 ms.
        t.step(t1 + MS(6000), &with_card(world(AWAY)));
        assert_eq!(t.step(t1 + MS(6300), &with_card(world(AWAY))), Some(CardCmd::Close));
    }

    #[test]
    fn a_hover_card_changes_to_another_underline_after_its_own_400_ms() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        let t1 = t0 + MS(1000);
        assert_eq!(t.step(t1, &with_card(world(ON_B))), None);
        assert_eq!(t.step(t1 + MS(300), &with_card(world(ON_B))), Some(CardCmd::Close), "A's card went 300 ms after the pointer left");
        assert_eq!(t.step(t1 + MS(400), &with_card(world(ON_B))), Some(CardCmd::Open { fix: B, how: How::Hover }));
    }

    #[test]
    fn a_mouse_up_with_the_caret_in_an_underlined_word_opens_a_click_card() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        assert!(!t.mouse_up_seen(false), "no press yet");
        assert_eq!(t.step(t0, &Input { mouse_down: true, ..world(ON_A) }), None, "a press alone opens nothing");
        assert!(!t.mouse_up_seen(true), "still down");
        assert!(t.mouse_up_seen(false), "the button came up: ask for the caret");
        assert_eq!(t.step(t0 + MS(80), &Input { caret_in: Some(A), ..world(ON_A) }), Some(CardCmd::Open { fix: A, how: How::Click }));
        assert!(!t.mouse_up_seen(false), "asked once per click");
    }

    #[test]
    fn a_click_that_leaves_the_caret_outside_every_fix_opens_nothing() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        t.step(t0, &Input { mouse_down: true, ..world(AWAY) });
        assert_eq!(t.step(t0 + MS(80), &Input { caret_in: None, ..world(AWAY) }), None);
    }

    #[test]
    fn arrow_keys_open_nothing() {
        // The caret moves into a fix by keys: caret_in is never asked for without a mouse-up, and if it were given, it is ignored.
        let t0 = Instant::now();
        let mut t = armed(t0);
        for ms in [0, 50, 100, 500, 1000] {
            assert_eq!(t.step(t0 + MS(ms), &Input { caret_in: Some(A), ..world(AWAY) }), None, "at {ms} ms");
        }
        assert!(!t.mouse_up_seen(false));
    }

    #[test]
    fn a_click_card_ignores_the_pointer_leaving() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        assert_eq!(click_a(&mut t, t0), Some(CardCmd::Open { fix: A, how: How::Click }));
        let t1 = t0 + MS(500);
        for ms in [0, 100, 300, 301, 5000, 60000] {
            assert_eq!(t.step(t1 + MS(ms), &with_card(world(AWAY))), None, "at {ms} ms");
        }
    }

    #[test]
    fn a_press_outside_closes_a_click_card_but_one_on_the_card_does_not() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        let t1 = t0 + MS(500);
        assert_eq!(t.step(t1, &Input { mouse_down: true, ..with_card(world(ON_CARD)) }), None, "a press on the card");
        t.step(t1 + MS(50), &with_card(world(ON_CARD)));
        assert_eq!(t.step(t1 + MS(100), &Input { mouse_down: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close));
    }

    #[test]
    fn a_click_on_another_underline_moves_a_click_card_there_with_no_close_between() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        let t1 = t0 + MS(500);
        assert_eq!(t.step(t1, &Input { mouse_down: true, ..with_card(world(ON_B)) }), None);
        assert_eq!(t.step(t1 + MS(80), &Input { caret_in: Some(B), ..with_card(world(ON_B)) }), Some(CardCmd::Open { fix: B, how: How::Click }));
    }

    #[test]
    fn a_click_on_another_underline_that_leaves_no_caret_in_a_fix_closes_the_card() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        let t1 = t0 + MS(500);
        t.step(t1, &Input { mouse_down: true, ..with_card(world(ON_B)) });
        assert_eq!(t.step(t1 + MS(80), &Input { caret_in: None, ..with_card(world(ON_B)) }), Some(CardCmd::Close));
    }

    #[test]
    fn clicking_a_hover_card_s_word_makes_it_stay() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        let t1 = t0 + MS(1000);
        assert_eq!(click_a(&mut t, t1), Some(CardCmd::Open { fix: A, how: How::Click }));
        assert_eq!(t.step(t1 + MS(2000), &with_card(world(AWAY))), None, "it stays now");
    }

    #[test]
    fn a_second_click_in_the_same_word_changes_nothing() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        assert_eq!(click_a(&mut t, t0 + MS(1000)), None);
    }

    #[test]
    fn typing_closes_a_hover_card_and_a_click_card() {
        let t0 = Instant::now();
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { typing: true, ..with_card(world(ON_A)) }), Some(CardCmd::Close));
        let mut c = Tracker::new();
        click_a(&mut c, t0);
        assert_eq!(c.step(t0 + MS(500), &Input { typing: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close));
        // Nothing open, nothing to close.
        assert_eq!(c.step(t0 + MS(600), &Input { typing: true, ..world(AWAY) }), None);
    }

    #[test]
    fn escape_closes_a_hover_card_and_a_click_card() {
        let t0 = Instant::now();
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { escape: true, ..with_card(world(ON_A)) }), Some(CardCmd::Close));
        let mut c = Tracker::new();
        click_a(&mut c, t0);
        assert_eq!(c.step(t0 + MS(500), &Input { escape: true, ..with_card(world(ON_CARD)) }), Some(CardCmd::Close));
    }

    #[test]
    fn after_typing_the_same_resting_pointer_opens_nothing_until_it_moves() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        t.step(t0 + MS(1000), &Input { typing: true, ..with_card(world(ON_A)) });
        for ms in [1050, 1500, 3000] {
            assert_eq!(t.step(t0 + MS(ms), &world(ON_A)), None, "at {ms} ms");
        }
        // It moves (onto B), rests 400 ms: opens.
        t.step(t0 + MS(3100), &world(ON_B));
        assert_eq!(t.step(t0 + MS(3500), &world(ON_B)), Some(CardCmd::Open { fix: B, how: How::Hover }));
    }

    #[test]
    fn hover_cancels_on_scroll_a_pending_dwell_and_an_open_card() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        t.step(t0, &world(ON_A));
        assert_eq!(t.step(t0 + MS(300), &Input { scrolled: true, ..world(ON_A) }), None);
        assert_eq!(t.step(t0 + MS(800), &world(ON_A)), None, "the dwell was cancelled and the pointer hasn't moved");
        // An open hover card goes at once.
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { scrolled: true, ..with_card(world(ON_A)) }), Some(CardCmd::Close));
    }

    #[test]
    fn a_click_card_closes_when_its_fix_scrolls_away_or_is_gone() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        // A recheck gave every fix a new id (or the underline scrolled out of the field): A has no rect.
        let gone = Input { rects: vec![(B, rect(200, 100))], ..with_card(world(AWAY)) };
        assert_eq!(t.step(t0 + MS(500), &gone), Some(CardCmd::Close));
    }

    #[test]
    fn hover_cancels_on_a_press_elsewhere_and_on_blur() {
        let t0 = Instant::now();
        // A pending dwell, then a press elsewhere: no card at 400 ms even though the pointer came back.
        let mut t = armed(t0);
        t.step(t0, &world(ON_A));
        t.step(t0 + MS(200), &Input { mouse_down: true, ..world(AWAY) });
        t.step(t0 + MS(250), &world(AWAY));
        assert_eq!(t.step(t0 + MS(300), &world(ON_A)), None);
        assert_eq!(t.step(t0 + MS(800), &world(ON_A)), Some(CardCmd::Open { fix: A, how: How::Hover }), "the pointer moved again, so it counts afresh");
        // An open hover card closes on a press elsewhere.
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { mouse_down: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close));
        // ... and on the writer's window losing the front.
        let mut b = hovering(t0);
        assert_eq!(b.step(t0 + MS(1000), &Input { blurred: true, ..with_card(world(ON_A)) }), Some(CardCmd::Close));
        // A pending dwell is dropped by blur too.
        let mut p = armed(t0);
        p.step(t0, &world(ON_A));
        p.step(t0 + MS(100), &Input { blurred: true, ..world(ON_A) });
        assert_eq!(p.step(t0 + MS(900), &world(ON_A)), None);
    }

    #[test]
    fn a_press_on_the_underline_or_the_card_does_not_close_a_hover_card() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        assert_eq!(t.step(t0 + MS(1000), &Input { mouse_down: true, ..with_card(world(ON_A)) }), None, "on the word");
        let mut c = hovering(t0);
        assert_eq!(c.step(t0 + MS(1000), &Input { mouse_down: true, ..with_card(world(ON_CARD)) }), None, "on the card");
    }

    /// The extension's fixCard click handler: a click anywhere in a hover card uses it, and it stays like a click-opened card.
    #[test]
    fn a_press_on_a_hover_card_makes_it_a_click_card() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        assert_eq!(t.step(t0 + MS(1000), &Input { mouse_down: true, ..with_card(world(ON_CARD)) }), None);
        t.step(t0 + MS(1050), &with_card(world(ON_CARD)));
        for ms in [1100, 1500, 1501, 5000, 60000] {
            assert_eq!(t.step(t0 + MS(ms), &with_card(world(AWAY))), None, "the pointer left the card, and it stays at {ms} ms");
        }
        // like a click card, a press elsewhere still closes it
        assert_eq!(t.step(t0 + MS(61000), &Input { mouse_down: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close));
        // a hover card nobody pressed still goes 300 ms after the pointer left
        let mut h = hovering(t0);
        h.step(t0 + MS(1000), &with_card(world(AWAY)));
        assert_eq!(h.step(t0 + MS(1300), &with_card(world(AWAY))), Some(CardCmd::Close));
    }

    /// The extension's window blur gives up on a hover card only (hoverGiveUp); a click card stays.
    #[test]
    fn the_window_losing_the_front_closes_a_hover_card_but_not_a_click_card() {
        let t0 = Instant::now();
        let mut t = Tracker::new();
        click_a(&mut t, t0);
        assert_eq!(t.step(t0 + MS(500), &Input { blurred: true, ..with_card(world(AWAY)) }), None, "a click card stays");
        assert_eq!(t.step(t0 + MS(900), &with_card(world(AWAY))), None, "and it is still open when the window is back");
        assert_eq!(t.step(t0 + MS(1000), &Input { typing: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close), "typing still closes it");
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { blurred: true, ..with_card(world(ON_A)) }), Some(CardCmd::Close), "a hover card goes");
    }

    #[test]
    fn touch_does_nothing() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        for ms in [0, 400, 800, 2000] {
            assert_eq!(t.step(t0 + MS(ms), &Input { touch: true, ..world(ON_A) }), None, "at {ms} ms");
        }
        assert_eq!(click_touch(&mut t, t0 + MS(3000)), None);
        // And an open card is left alone too (a finger's tap on the card is a press on it).
        let mut h = hovering(t0);
        assert_eq!(h.step(t0 + MS(1000), &Input { touch: true, ..with_card(world(AWAY)) }), None);
        assert_eq!(h.step(t0 + MS(2000), &Input { touch: true, ..with_card(world(AWAY)) }), None);
    }

    fn click_touch(t: &mut Tracker, at: Instant) -> Option<CardCmd> {
        t.step(at, &Input { mouse_down: true, touch: true, ..world(ON_A) });
        t.step(at + MS(50), &Input { caret_in: Some(A), touch: true, ..world(ON_A) })
    }

    #[test]
    fn a_card_opened_by_next_stays_like_a_click_card_until_typing_or_escape() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        t.force_open(B);
        let t1 = t0 + MS(1000);
        for ms in [0, 300, 5000] {
            assert_eq!(t.step(t1 + MS(ms), &with_card(world(AWAY))), None, "at {ms} ms");
        }
        assert_eq!(t.step(t1 + MS(6000), &Input { escape: true, ..with_card(world(AWAY)) }), Some(CardCmd::Close));
        // Its fix gone: closed.
        t.force_open(C);
        assert_eq!(t.step(t1 + MS(7000), &Input { rects: vec![(A, rect(100, 100))], ..with_card(world(AWAY)) }), Some(CardCmd::Close));
    }

    #[test]
    fn a_reset_starts_over_and_hover_waits_for_the_pointer_to_move() {
        let t0 = Instant::now();
        let mut t = hovering(t0);
        t.reset();
        for ms in [1000, 1500, 2500] {
            assert_eq!(t.step(t0 + MS(ms), &world(ON_A)), None, "at {ms} ms");
        }
        t.step(t0 + MS(2600), &world(ON_B));
        assert_eq!(t.step(t0 + MS(3000), &world(ON_B)), Some(CardCmd::Open { fix: B, how: How::Hover }));
    }

    #[test]
    fn the_caret_is_in_a_fix_from_its_first_character_to_just_after_its_last() {
        let spans = [(A, 4, 9), (B, 12, 12), (C, 20, 25)];
        assert_eq!(fix_at_caret(&spans, 3), None);
        assert_eq!(fix_at_caret(&spans, 4), Some(A));
        assert_eq!(fix_at_caret(&spans, 7), Some(A));
        assert_eq!(fix_at_caret(&spans, 9), Some(A), "right after the word");
        assert_eq!(fix_at_caret(&spans, 10), None);
        assert_eq!(fix_at_caret(&spans, 12), Some(B), "an insertion's point");
        assert_eq!(fix_at_caret(&spans, 25), Some(C));
        assert_eq!(fix_at_caret(&[], 0), None);
    }

    #[test]
    fn a_wrapped_fix_holds_its_card_across_its_lines() {
        let t0 = Instant::now();
        let mut t = armed(t0);
        let wrapped = |at| Input { cursor: at, rects: vec![(A, rect(500, 100)), (A, rect(10, 120))], ..Input::default() };
        t.step(t0, &wrapped((510, 108)));
        assert_eq!(t.step(t0 + MS(200), &wrapped((20, 128))), None, "to its second line: still A");
        assert_eq!(t.step(t0 + MS(400), &wrapped((20, 128))), Some(CardCmd::Open { fix: A, how: How::Hover }));
    }
}
