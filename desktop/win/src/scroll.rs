//! Following a scroll inside the field (the lines stayed put while Notepad scrolled): the fixes' rects move
//! by how far one of their words moved on screen. That word (an anchor) is measured again with one UI Automation call per
//! scroll frame; the exact relocate comes once the scroll settles.

use crate::field::Rect;

/// What one measure found.
#[derive(Debug, PartialEq)]
pub enum Scrolled {
    /// The text moved by (dx, dy): every fix's rects move with it.
    By((i32, i32)),
    /// No word is left on screen to measure by: the lines hide until the exact relocate.
    Lost,
    /// Nothing moved (or there was nothing to measure by).
    Still,
}

/// Words tried in one measure at most: the one measured first may have scrolled out (a page's jump).
const TRIES: usize = 3;

/// The words a Locate found on screen (`R`: their range), each with its rects, all relative to the window's top-left (a window
/// move is not a scroll), and the field's rect likewise. Each measure is by the word nearest the field's middle by then.
pub struct Anchors<R> {
    list: Vec<(R, Vec<Rect>)>,
    field: Rect,
}

impl<R> Default for Anchors<R> {
    fn default() -> Self {
        Anchors { list: vec![], field: Rect::default() }
    }
}

fn rel(r: Rect, window: Rect) -> Rect {
    r.shifted((-window.left, -window.top))
}

impl<R> Anchors<R> {
    /// `found`: words and their rects on screen with the window at `window`; `field`: the field's rect then.
    pub fn new(found: Vec<(R, Vec<Rect>)>, field: Rect, window: Rect) -> Anchors<R> {
        let list = found.into_iter().filter(|(_, r)| !r.is_empty()).map(|(a, r)| (a, r.into_iter().map(|r| rel(r, window)).collect())).collect();
        Anchors { list, field: rel(field, window) }
    }

    /// The word nearest the field's middle that is inside the field.
    fn middle(&self) -> Option<usize> {
        let f = self.field;
        let mid = f.top + f.height / 2;
        let inside = |r: &Rect| r.top >= f.top && r.top + r.height <= f.top + f.height;
        self.list.iter().enumerate().filter(|(_, (_, r))| r.iter().all(inside)).min_by_key(|(_, (_, r))| (r[0].top + r[0].height / 2 - mid).abs()).map(|(i, _)| i)
    }

    /// The window is at `window` now; `rects_of` asks where a word is on screen (one UI Automation call; more only when the
    /// word asked scrolled out, up to TRIES; None: UI Automation failed, so a busy app isn't asked again).
    pub fn measure(&mut self, window: Rect, mut rects_of: impl FnMut(&R) -> Option<Vec<Rect>>) -> Scrolled {
        if self.list.is_empty() {
            return Scrolled::Still;
        }
        for _ in 0..TRIES {
            let Some(i) = self.middle() else { break };
            let (anchor, was) = &self.list[i];
            let Some(now) = rects_of(anchor) else { break };
            let now: Vec<Rect> = now.into_iter().map(|r| rel(r, window)).collect();
            // The same lines, moved: a scroll keeps a word's shape.
            let moved = (now.len() == was.len()).then(|| now.first().zip(was.first())).flatten().map(|(n, w)| (n.left - w.left, n.top - w.top));
            match moved {
                Some((0, 0)) => return Scrolled::Still,
                Some(d) => {
                    for (_, r) in &mut self.list {
                        r.iter_mut().for_each(|r| *r = r.shifted(d));
                    }
                    return Scrolled::By(d);
                }
                // Off screen now (or only partly): never measured by again.
                None => drop(self.list.remove(i)),
            }
        }
        // No word left on screen to measure by (or none found in TRIES, or UI Automation failed): the lines hide until the exact
        // relocate.
        self.list.clear();
        Scrolled::Lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32) -> Rect {
        Rect { left, top, width: 20, height: 16 }
    }

    /// Each answer in turn, checking which word is asked (None: UI Automation failed).
    fn answers_or_errors(list: Vec<(&'static str, Option<Vec<Rect>>)>) -> impl FnMut(&&str) -> Option<Vec<Rect>> {
        let mut list = list.into_iter();
        move |w: &&str| {
            let (name, rects) = list.next().expect("asked once too often");
            assert_eq!(*w, name);
            rects
        }
    }

    fn answers(list: Vec<(&'static str, Vec<Rect>)>) -> impl FnMut(&&str) -> Option<Vec<Rect>> {
        answers_or_errors(list.into_iter().map(|(n, r)| (n, Some(r))).collect())
    }

    #[test]
    fn a_failed_measure_asks_no_more_and_hides_the_lines() {
        let window = Rect { left: 0, top: 0, width: 800, height: 600 };
        let field = Rect { left: 0, top: 100, width: 800, height: 400 };
        let mut s = Anchors::new(vec![("a", vec![r(10, 200)]), ("b", vec![r(10, 300)])], field, window);
        // A busy app's timeout on "b": "a" isn't asked (another timeout), and nothing is measured by again.
        assert_eq!(s.measure(window, answers_or_errors(vec![("b", None)])), Scrolled::Lost);
        assert_eq!(s.measure(window, answers(vec![])), Scrolled::Still, "nothing left to ask");
    }

    #[test]
    fn a_scroll_moves_every_fix_by_how_far_the_anchor_moved_until_none_is_left_on_screen() {
        let window = Rect { left: 100, top: 50, width: 800, height: 600 };
        let field = Rect { left: 110, top: 100, width: 700, height: 400 };
        // Three words: "a" near the top, "b" in the middle (the anchor), "c" off screen (no rect: not an anchor).
        let found = vec![("a", vec![r(150, 120)]), ("b", vec![r(150, 300)]), ("c", vec![])];
        let mut s = Anchors::new(found, field, window);
        assert_eq!(s.measure(window, answers(vec![("b", vec![r(150, 300)])])), Scrolled::Still, "nothing moved");
        assert_eq!(s.measure(window, answers(vec![("b", vec![r(150, 260)])])), Scrolled::By((0, -40)), "scrolled down 40 px");
        // The window moved 30 px right and the text 10 px up: only the text's move counts.
        let moved = Rect { left: 130, ..window };
        assert_eq!(s.measure(moved, answers(vec![("b", vec![r(180, 250)])])), Scrolled::By((0, -10)));
        // "b" scrolls out at the top, and "a" is above the field by now (moved 50 px up with the text): nothing is left to
        // measure by.
        assert_eq!(s.measure(moved, answers(vec![("b", vec![])])), Scrolled::Lost);
        assert_eq!(s.measure(moved, answers(vec![])), Scrolled::Still, "nothing left to ask");
    }

    #[test]
    fn each_measure_is_by_the_word_nearest_the_middle_and_one_scrolled_out_gives_way_at_once() {
        let window = Rect { left: 0, top: 0, width: 800, height: 600 };
        let field = Rect { left: 0, top: 100, width: 800, height: 400 };
        let mut s = Anchors::new(vec![("a", vec![r(10, 200)]), ("b", vec![r(10, 300)])], field, window);
        // "b" is nearest the middle (300): it moves down 150, so "a" (now 350) is.
        assert_eq!(s.measure(window, answers(vec![("b", vec![r(10, 450)])])), Scrolled::By((0, 150)));
        assert_eq!(s.measure(window, answers(vec![("a", vec![r(10, 380)])])), Scrolled::By((0, 30)));
        // A page's jump: "a" is gone, "b" (estimated at 480) is asked in the same measure.
        assert_eq!(s.measure(window, answers(vec![("a", vec![]), ("b", vec![r(10, 200)])])), Scrolled::By((0, -280)));
        // A word that changes its number of lines (half out) can't be measured by: dropped, and nothing else is left.
        assert_eq!(s.measure(window, answers(vec![("b", vec![r(10, 480), r(10, 496)])])), Scrolled::Lost);
        assert_eq!(s.measure(window, answers(vec![])), Scrolled::Still, "nothing left to ask");
    }
}
