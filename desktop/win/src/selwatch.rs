//! The selection row's state machine: fed what the 200 ms poll read of the focused field's selection, it
//! says when the row (the app's `selbar` window) shows and hides. Pure: the read is `select::peek` (a TextPattern read, never the
//! Ctrl+C path), the window is the app's.

use crate::field::Rect;

/// The extension's `MIN_REWRITE_WORDS` (content.js): a selection shorter than this gets no row. A test pins the two together.
pub const MIN_WORDS: usize = 3;

/// What one poll saw of the focused field's selection.
#[derive(Clone, Debug, PartialEq)]
pub struct Sel {
    pub text: String,
    /// The selection's box on screen (all its lines).
    pub rect: Rect,
    /// False when the field can't say what is selected without a copy (no selection pattern): never a reason to copy.
    pub readable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SelCmd {
    Show(Sel),
    Hide,
}

/// The box around `rects` (a selection over several lines); None for none.
pub fn union(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut l, mut t, mut r, mut b) = (first.left, first.top, first.left + first.width, first.top + first.height);
    for x in &rects[1..] {
        (l, t, r, b) = (l.min(x.left), t.min(x.top), r.max(x.left + x.width), b.max(x.top + x.height));
    }
    Some(Rect { left: l, top: t, width: r - l, height: b - t })
}

/// Polls (200 ms each) after which the selection's rects are read again even if nothing seems to have changed: a scroll moves the
/// selection without changing its text or the window.
pub const RECTS_EVERY: u32 = 5;

/// The last poll's selection, so that the rects (a cross-process UI Automation call each) are read only when something changed.
// ponytail: the text and the window stand in for the selection's place: the same words selected elsewhere in the same window show a
// stale box for up to RECTS_EVERY polls. A cheap caret read would close that gap.
#[derive(Default)]
pub struct Memo {
    last: Option<(Sel, Option<Rect>)>,
    since: u32,
}

impl Memo {
    /// The last selection again when `text` and the field's window are the same as when its rects were read and fewer than
    /// `RECTS_EVERY` polls have passed; None: read the rects. Counts the poll.
    pub fn same(&mut self, text: &str, window: Option<Rect>) -> Option<Sel> {
        self.since += 1;
        match &self.last {
            Some((sel, at)) if sel.text == text && *at == window && self.since < RECTS_EVERY => Some(sel.clone()),
            _ => None,
        }
    }

    /// Rects were read for `sel` in `window`.
    pub fn remember(&mut self, sel: &Sel, window: Option<Rect>) {
        self.last = Some((sel.clone(), window));
        self.since = 0;
    }

    /// Nothing is followed: the next selection is read afresh.
    pub fn forget(&mut self) {
        *self = Memo::default();
    }
}

#[derive(Default)]
pub struct Watch {
    shown: Option<Sel>,
    /// A changed selection, hidden for one poll: it comes back once it stays the same (not while the writer is still dragging).
    waiting: Option<Sel>,
}

impl Watch {
    /// One poll's answer (None: no field, or nothing readable). A readable selection of at least `MIN_WORDS` words shows the row;
    /// anything else hides it; a selection that changed (or moved: a scroll, a window move) hides it, and it shows again when
    /// the same one is seen on the next poll.
    pub fn step(&mut self, sel: Option<Sel>) -> Option<SelCmd> {
        let Some(s) = sel.filter(|s| s.readable && s.text.split_whitespace().count() >= MIN_WORDS) else {
            self.waiting = None;
            return self.shown.take().map(|_| SelCmd::Hide);
        };
        if self.shown.as_ref() == Some(&s) {
            return None;
        }
        // Something else is up, or a change is still settling: wait for the same one twice.
        if self.shown.take().is_some() {
            self.waiting = Some(s);
            return Some(SelCmd::Hide);
        }
        if self.waiting.as_ref().is_some_and(|w| *w != s) {
            self.waiting = Some(s);
            return None;
        }
        self.waiting = None;
        self.shown = Some(s.clone());
        Some(SelCmd::Show(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rect = Rect { left: 100, top: 200, width: 80, height: 16 };

    fn sel(text: &str) -> Sel {
        Sel { text: text.into(), rect: R, readable: true }
    }

    #[test]
    fn the_minimum_is_the_extensions() {
        let js = include_str!("../../../extension/public/content.js");
        let line = js.lines().find(|l| l.contains("const MIN_REWRITE_WORDS =")).expect("content.js has MIN_REWRITE_WORDS");
        let n: usize = line.split('=').nth(1).unwrap().trim().trim_end_matches(';').parse().unwrap();
        assert_eq!(MIN_WORDS, n);
    }

    /// The poll's read (`select::peek`) is a TextPattern read: nothing in it can reach the clipboard or send Ctrl+C. A source check,
    /// because UI Automation can't be faked here; the copy-based read is `selection_by_copy`, from a click only.
    #[test]
    fn the_poll_read_has_no_clipboard_path() {
        let src = include_str!("select.rs");
        let from = src.find("pub fn peek(").expect("peek");
        let body = &src[from..from + src[from..].find("\n}").unwrap()];
        for word in ["clip", "copy_selection", "selection_with", "send_text", "paste"] {
            assert!(!body.contains(word), "peek mentions {word}");
        }
        assert!(body.contains("get_selection"), "peek reads the TextPattern's selection");
    }

    #[test]
    fn rects_are_read_again_only_when_the_text_or_the_window_changed_or_after_a_while() {
        let mut m = Memo::default();
        let (w, s) = (Some(R), sel("one two three"));
        assert_eq!(m.same(&s.text, w), None, "the first poll reads the rects");
        m.remember(&s, w);
        for _ in 0..RECTS_EVERY - 1 {
            assert_eq!(m.same(&s.text, w), Some(s.clone()), "the same text in the same window: no rects");
        }
        assert_eq!(m.same(&s.text, w), None, "a scroll changes neither: read again after RECTS_EVERY polls");
        m.remember(&s, w);
        assert_eq!(m.same("one two three four", w), None, "another text");
        assert_eq!(m.same(&s.text, Some(Rect { left: 5, ..R })), None, "the window moved");
        assert_eq!(m.same(&s.text, None), None, "the window is gone");
        m.remember(&s, w);
        m.forget();
        assert_eq!(m.same(&s.text, w), None, "nothing followed in between");
    }

    #[test]
    fn a_readable_selection_of_enough_words_shows() {
        let mut w = Watch::default();
        let s = sel("one two three");
        assert_eq!(w.step(Some(s.clone())), Some(SelCmd::Show(s.clone())));
        assert_eq!(w.step(Some(s)), None, "the same selection again changes nothing");
    }

    #[test]
    fn fewer_words_show_nothing() {
        let mut w = Watch::default();
        assert_eq!(w.step(Some(sel("one two"))), None);
        assert_eq!(w.step(Some(sel("  one   two  "))), None, "spaces are not words");
        assert_eq!(w.step(Some(sel(""))), None);
    }

    #[test]
    fn an_unreadable_field_shows_nothing_and_never_asks_for_a_copy() {
        // The machine has no way to ask for one: it only answers Show or Hide, and Show needs a readable selection.
        let mut w = Watch::default();
        assert_eq!(w.step(Some(Sel { readable: false, ..sel("one two three four") })), None);
        let s = sel("one two three");
        w.step(Some(s));
        assert_eq!(w.step(Some(Sel { readable: false, ..sel("one two three four") })), Some(SelCmd::Hide), "a shown row goes");
    }

    #[test]
    fn a_changed_selection_hides_then_shows_again_once_it_holds_still() {
        let mut w = Watch::default();
        w.step(Some(sel("one two three")));
        let b = sel("one two three four");
        assert_eq!(w.step(Some(b.clone())), Some(SelCmd::Hide));
        assert_eq!(w.step(Some(b.clone())), Some(SelCmd::Show(b)));
        // Still being dragged: it changes again before it settles, so nothing shows.
        w.step(Some(sel("a b c")));
        assert_eq!(w.step(Some(sel("a b c d"))), None);
        assert_eq!(w.step(Some(sel("a b c d e"))), None);
        let e = sel("a b c d e");
        assert_eq!(w.step(Some(e.clone())), Some(SelCmd::Show(e)));
    }

    #[test]
    fn a_moved_selection_follows_the_same_way() {
        let mut w = Watch::default();
        w.step(Some(sel("one two three")));
        let moved = Sel { rect: Rect { top: 150, ..R }, ..sel("one two three") };
        assert_eq!(w.step(Some(moved.clone())), Some(SelCmd::Hide));
        assert_eq!(w.step(Some(moved.clone())), Some(SelCmd::Show(moved)));
    }

    #[test]
    fn an_empty_selection_or_no_field_hides() {
        let mut w = Watch::default();
        w.step(Some(sel("one two three")));
        assert_eq!(w.step(Some(sel(""))), Some(SelCmd::Hide));
        assert_eq!(w.step(Some(sel(""))), None, "already hidden");
        w.step(Some(sel("one two three")));
        assert_eq!(w.step(None), Some(SelCmd::Hide));
        assert_eq!(w.step(None), None);
    }

    #[test]
    fn a_selection_that_went_and_came_back_shows_at_once() {
        let mut w = Watch::default();
        let s = sel("one two three");
        w.step(Some(s.clone()));
        w.step(None);
        assert_eq!(w.step(Some(s.clone())), Some(SelCmd::Show(s)));
    }

    #[test]
    fn the_box_around_a_selection_over_several_lines() {
        let a = Rect { left: 300, top: 100, width: 100, height: 16 };
        let b = Rect { left: 10, top: 116, width: 50, height: 16 };
        assert_eq!(union(&[a, b]), Some(Rect { left: 10, top: 100, width: 390, height: 32 }));
        assert_eq!(union(&[a]), Some(a));
        assert_eq!(union(&[]), None);
    }
}
