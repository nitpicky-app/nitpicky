//! The current field's suggestions across the two check stages. Pure state: no UI Automation, no threads.

use crate::field::{FieldInfo, Rect, Window};
use nitpicky_engine::edits::Suggestion;
use nitpicky_engine::Checked;
use serde::Serialize;
use std::collections::HashSet;

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    pub start: usize,
    pub end: usize,
    pub original: String,
    pub replacement: String,
    pub reason: String,
    pub careful: bool,
    /// The suggestion's type ("grammar", "spelling", "punctuation", "clarity"; None when unset): clarity ones are drawn amber.
    pub kind: Option<String>,
    /// The rules.json id of the layer that made the suggestion: the card's Tip line and the Report name it.
    pub rule: Option<String>,
    pub rects: Vec<Rect>,
    /// The suggestion's lasting dismissal key (memory::ignore_key: its words, its replacement and 3 words either side), and the words
    /// around it for the settings list. Set when the item is made from the read's text; not sent to the pages.
    #[serde(skip)]
    pub key: String,
    #[serde(skip)]
    pub context: String,
    /// The sentence it is in, for the card's Report (memory::sentence). Not in the update the pages get; with sharing on, the app
    /// sends it, unmasked, in the `feedback` event to the overlay page alone, which masks it before it goes anywhere (feedback.rs).
    #[serde(skip)]
    pub sentence: String,
}

impl Item {
    pub fn shift(&mut self, d: (i32, i32)) {
        for r in &mut self.rects {
            *r = r.shifted(d);
        }
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Idle,
    Paused,
    Skipped(String),
    Checking,
    Careful,
    Done { partial: bool },
    Error(String),
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Update {
    pub field: Option<FieldInfo>,
    pub items: Vec<Item>,
    pub status: Status,
    pub notice: Option<String>,
    /// The field's visible lines of text on screen (geometry only, never their text), so the pill can stay off them.
    pub lines: Vec<Rect>,
    /// The writer is typing (keyboard input within the last `run::FADE_MS`, the extension's PILL_FADE_MS): the pill fades back.
    pub typing: bool,
    /// The field's top-level window where it was at the last exact place: every rect above is where it is with the window
    /// there (`moved_to` moves them with it).
    pub window: Option<Window>,
    /// The words the last Accept put in, with the accepted item's id, on screen (one rect per line): only in the read right
    /// after the Accept, once located (the underline apps only), until another Accept or read; None otherwise. The app
    /// flashes them green.
    pub flash: Option<(u64, Vec<Rect>)>,
    /// The text changed since the shown fixes were checked (the writer is editing; an Accept would be refused): the panel
    /// turns their buttons off until the recheck's answer replaces them.
    pub edited: bool,
    /// The fixes (shown, or kept by the panel through `Checking`) whose words the edit changed: the panel dims them.
    pub stale: Vec<u64>,
    /// How many fixes the engine isn't sure of (kind "maybe"), and whether the writer has asked for them: only then are they in `items`.
    pub unsure: usize,
    pub unsure_shown: bool,
}

impl Update {
    /// This update with its window at `now`: the field, its lines and the fixes' rects moved by the same offset.
    pub fn moved_to(&self, now: Rect) -> Update {
        let mut u = self.clone();
        let Some(w) = &mut u.window else { return u };
        let d = w.offset(now);
        w.rect = now;
        if let Some(f) = &mut u.field {
            f.rect = f.rect.shifted(d);
        }
        for l in &mut u.lines {
            *l = l.shifted(d);
        }
        for i in &mut u.items {
            i.shift(d);
        }
        for r in u.flash.iter_mut().flat_map(|f| &mut f.1) {
            *r = r.shifted(d);
        }
        u
    }
}

/// The span id of the accepted words in a Locate (items count up from 1).
pub const FLASH: u64 = u64::MAX;

/// The words an Accept of item `id` put in, in the read after it: their characters and, once located, their rects.
struct Flash {
    id: u64,
    start: usize,
    end: usize,
    rects: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Quick,
    Careful,
}

pub struct Session {
    careful: bool,
    field: Option<FieldInfo>,
    items: Vec<Item>,
    /// The fixes the engine isn't sure of, until the writer asks for them (`unsure`): from then on, in this field, they are among `items`.
    hidden: Vec<Item>,
    unsure: bool,
    status: Status,
    notice: Option<String>,
    /// The current read and its text; `None` until a field's text arrives.
    read: Option<(u64, String)>,
    /// Text of the last read that needs no recheck (cleared by a quick error, a focus change, a pause).
    checked_text: Option<String>,
    next_id: u64,
    dismissed: HashSet<String>,
    lines: Vec<Rect>,
    typing: bool,
    /// `Update::window`: rects taken with the window elsewhere are moved into its frame.
    window: Option<Window>,
    /// An applied fix's id, start and replacement, until the next read; then, if that read has the replacement there, `flash`.
    applied: Option<(u64, usize, String)>,
    flash: Option<Flash>,
    /// `Update::edited` and `Update::stale`, and the text they were marked for (`edited`'s, until the next read).
    edited: bool,
    stale: Vec<u64>,
    peeked: Option<String>,
}

fn is_maybe(i: &Item) -> bool {
    i.kind.as_deref() == Some("maybe")
}

/// The extension's `keyOf`.
fn key_of(original: &str, replacement: &str) -> String {
    format!("{original}\0{replacement}")
}

impl Session {
    pub fn new(careful: bool) -> Session {
        Session {
            careful,
            field: None,
            items: Vec::new(),
            hidden: Vec::new(),
            unsure: false,
            status: Status::Idle,
            notice: None,
            read: None,
            checked_text: None,
            next_id: 1,
            dismissed: HashSet::new(),
            lines: Vec::new(),
            typing: false,
            window: None,
            applied: None,
            flash: None,
            edited: false,
            stale: Vec::new(),
            peeked: None,
        }
    }

    /// How far rects taken with the window at `at` are from where they'd be in the session's frame.
    fn to_frame(&self, at: Option<Rect>) -> (i32, i32) {
        match (self.window, at) {
            (Some(w), Some(at)) => (w.rect.left - at.left, w.rect.top - at.top),
            _ => (0, 0),
        }
    }

    pub fn focus(&mut self, field: Option<FieldInfo>, skipped: Option<String>, window: Option<Window>) {
        self.field = field;
        self.window = window;
        self.items.clear();
        self.hidden.clear();
        self.unsure = false;
        self.notice = None;
        self.read = None;
        self.checked_text = None;
        self.status = skipped.map_or(Status::Idle, Status::Skipped);
        self.lines.clear();
        self.typing = false;
        self.applied = None;
        self.flash = None;
        self.clear_edit();
    }

    /// The field's visible lines, taken with its window at `at`.
    pub fn lines(&mut self, lines: Vec<Rect>, at: Option<Rect>) {
        let d = self.to_frame(at);
        self.lines = lines.into_iter().map(|l| l.shifted(d)).collect();
    }

    /// The field's exact place after its window moved (`rect`: None when it can't be asked, then it moves with the window), its
    /// lines, and the window now: the new frame. The fixes move with the window until they are located again.
    pub fn placed(&mut self, rect: Option<Rect>, lines: Vec<Rect>, window: Option<Window>) {
        let d = match (self.window, window) {
            (Some(old), Some(now)) => old.offset(now.rect),
            _ => (0, 0),
        };
        if let Some(f) = &mut self.field {
            f.rect = rect.unwrap_or(f.rect.shifted(d));
        }
        for i in &mut self.items {
            i.shift(d);
        }
        if let Some(f) = &mut self.flash {
            f.rects.iter_mut().for_each(|r| *r = r.shifted(d));
        }
        self.lines = lines;
        self.window = window;
    }

    /// The field's text scrolled by `d` (`scroll::Anchors`): the fixes' rects and the flash move with it (the field and its
    /// lines stay: the exact place comes once the scroll settles). None: it can't be measured, so no rect is kept until the
    /// next Locate. False when nothing changed.
    pub fn scrolled(&mut self, d: Option<(i32, i32)>) -> bool {
        let rects = self.items.iter_mut().map(|i| &mut i.rects).chain(self.flash.as_mut().map(|f| &mut f.rects));
        let mut changed = false;
        for r in rects.filter(|r| !r.is_empty()) {
            match d {
                Some((0, 0)) => {}
                Some(d) => r.iter_mut().for_each(|r| *r = r.shifted(d)),
                None => r.clear(),
            }
            changed |= d != Some((0, 0));
        }
        changed
    }

    pub fn typing(&mut self, on: bool) {
        self.typing = on;
    }

    /// A new read of the field. False when the text is the one already checked: nothing to do, nothing changes.
    pub fn text(&mut self, read_id: u64, text: String) -> bool {
        // Only the read right after an Accept flashes its words, and only if they are there.
        let applied = self.applied.take();
        // This read is newer than the last peek.
        self.peeked = None;
        if self.checked_text.as_deref() == Some(text.as_str()) {
            // A flash already located has gone out: done with. One still being located keeps its Locate's answer.
            if self.flash.as_ref().is_some_and(|f| !f.rects.is_empty()) {
                self.flash = None;
            }
            return false;
        }
        self.mark_edit(&text);
        // A deletion puts no words in: nothing to flash.
        self.flash = applied.filter(|a| !a.2.is_empty()).and_then(|(id, start, new)| {
            let end = start + new.chars().count();
            text.chars().skip(start).take(end - start).eq(new.chars()).then_some(Flash { id, start, end, rects: vec![] })
        });
        self.items.clear();
        self.hidden.clear();
        self.notice = None;
        self.status = Status::Checking;
        self.checked_text = Some(text.clone());
        self.read = Some((read_id, text));
        true
    }

    /// The field's text now, read as the writer starts editing (before the pause's read, which checks it): the fixes whose
    /// words changed are stale, the text edited. False when nothing changes.
    pub fn edited(&mut self, text: &str) -> bool {
        let before = (self.edited, self.stale.clone());
        self.peeked = Some(text.to_string());
        self.mark_edit(text);
        before != (self.edited, self.stale.clone())
    }

    /// The edit's marks go (the text is the checked one again, or new fixes replace these). True if there were any.
    pub fn clear_edit(&mut self) -> bool {
        let had = self.edited || !self.stale.is_empty();
        (self.edited, self.stale, self.peeked) = (false, vec![], None);
        had
    }

    /// `edited` and `stale` for `text` against the read the items belong to. The edit is the run between the two texts'
    /// common start and common end; a fix touching it (its words, or right beside them) is stale.
    fn mark_edit(&mut self, text: &str) {
        let Some((_, old)) = &self.read else { return };
        let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), text.chars().collect());
        let pre = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - pre;
        let suf = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
        let end = old.len() - suf;
        self.edited = old != new;
        self.stale = if self.edited { self.items.iter().filter(|i| i.start <= end && i.end >= pre).map(|i| i.id).collect() } else { vec![] };
    }

    /// A stage's answer. False when it belongs to an older read and was ignored.
    pub fn checked(&mut self, read_id: u64, stage: Stage, result: Result<Checked, String>) -> bool {
        let Some((current, text)) = &self.read else { return false };
        // An answer after Pause is dropped (resuming reads again), and the careful answer of a session with no careful stage is no answer.
        if *current != read_id || self.status == Status::Paused || (stage == Stage::Careful && !self.careful) {
            return false;
        }
        match (stage, result) {
            (Stage::Quick, Ok(c)) => {
                let all = self.make_items(text.clone(), c.suggestions.into_iter().chain(c.maybe).collect(), false);
                self.set_items(all);
                self.status = if self.careful || c.more { Status::Careful } else { Status::Done { partial: c.partial } };
            }
            (Stage::Careful, Ok(c)) => {
                let all = self.make_items(text.clone(), c.suggestions.into_iter().chain(c.maybe).collect(), true);
                self.set_items(all);
                self.status = if c.more { Status::Careful } else { Status::Done { partial: c.partial } };
            }
            (Stage::Quick, Err(e)) => {
                self.items.clear();
                self.hidden.clear();
                self.checked_text = None; // so the same text is tried again
                self.status = Status::Error(e);
            }
            (Stage::Careful, Err(e)) => {
                self.notice = Some(format!("The careful check failed: {e}"));
                self.status = Status::Done { partial: true };
            }
        }
        // An answer for the read: the marks go, unless the writer has edited since (a careful answer coming after a peek):
        // then they are marked again on these items.
        match self.peeked.clone() {
            Some(t) => self.mark_edit(&t),
            None => (self.edited, self.stale) = (false, vec![]),
        }
        true
    }

    fn make_items(&mut self, text: String, suggestions: Vec<Suggestion>, careful: bool) -> Vec<Item> {
        let mut items = Vec::new();
        let length = text.chars().count();
        for s in suggestions {
            if s.start > s.end || s.end > length {
                continue; // the engine never sends one outside the text; shown, it would have no words to point at
            }
            let original: String = text.chars().skip(s.start).take(s.end.saturating_sub(s.start)).collect();
            if self.dismissed.contains(&key_of(&original, &s.replacement)) || stray_quote_at_end(&text, &s) {
                continue;
            }
            let replacement = s.replacement;
            // A fix the last answer had too (a long text's answers come slice by slice) keeps its id, so a click on it still counts, and its place.
            if let Some(same) = self.items.iter().chain(&self.hidden).find(|i| i.careful == careful && (i.start, i.end) == (s.start, s.end) && i.replacement == replacement) {
                items.push(same.clone());
                continue;
            }
            items.push(Item {
                id: self.next_id,
                start: s.start,
                end: s.end,
                original,
                replacement: replacement.clone(),
                reason: s.reason,
                careful,
                kind: s.kind,
                rule: s.rule,
                rects: Vec::new(),
                key: nitpicky_engine::memory::ignore_key(&text, s.start, s.end, &replacement),
                context: nitpicky_engine::memory::context(&text, s.start, s.end),
                sentence: nitpicky_engine::memory::sentence(&text, s.start, s.end),
            });
            self.next_id += 1;
        }
        items
    }

    /// `all` in reading order: shown, except those the engine isn't sure of while the writer hasn't asked for them.
    fn set_items(&mut self, mut all: Vec<Item>) {
        all.sort_by_key(|i| i.start);
        let shown = self.unsure;
        (self.items, self.hidden) = all.into_iter().partition(|i| shown || !is_maybe(i));
    }

    /// The writer asked for the fixes the engine isn't sure of, or hid them again.
    pub fn unsure(&mut self, on: bool) {
        self.unsure = on;
        let mut all = std::mem::take(&mut self.items);
        all.append(&mut self.hidden);
        self.set_items(all);
    }

    /// The items' rects for `read_id`, taken with the window at `at`. False when it is an older read's or no rect changed.
    pub fn located(&mut self, read_id: u64, rects: Vec<(u64, Vec<Rect>)>, at: Option<Rect>) -> bool {
        if self.read_id() != Some(read_id) {
            return false;
        }
        let d = self.to_frame(at);
        let mut changed = false;
        for (id, r) in rects {
            let r: Vec<Rect> = r.into_iter().map(|r| r.shifted(d)).collect();
            if id == FLASH {
                if let Some(f) = self.flash.as_mut().filter(|f| f.rects != r) {
                    f.rects = r;
                    changed = true;
                }
                continue;
            }
            if let Some(item) = self.items.iter_mut().find(|i| i.id == id && i.rects != r) {
                item.rects = r;
                changed = true;
            }
        }
        changed
    }

    /// The current read, if a field's text has arrived.
    pub fn read_id(&self) -> Option<u64> {
        self.read.as_ref().map(|r| r.0)
    }

    pub fn dismiss(&mut self, id: u64) {
        if let Some(pos) = self.items.iter().position(|i| i.id == id) {
            let item = self.items.remove(pos);
            self.dismissed.insert(key_of(&item.original, &item.replacement));
        }
    }

    /// A fix that went in: the item goes (a second accept finds nothing), not remembered as dismissed.
    pub fn applied(&mut self, id: u64) {
        if let Some(i) = self.items.iter().find(|i| i.id == id) {
            self.applied = Some((i.id, i.start, i.replacement.clone()));
            // An earlier Accept's words are not this one's.
            self.flash = None;
        }
        self.items.retain(|i| i.id != id);
    }

    /// What a Locate asks for: each item's span, and the accepted words' until they are located.
    pub fn spans(&self) -> Vec<(u64, usize, usize)> {
        let flash = self.flash.as_ref().filter(|f| f.rects.is_empty()).map(|f| (FLASH, f.start, f.end));
        self.items.iter().map(|i| (i.id, i.start, i.end)).chain(flash).collect()
    }

    /// An item's apply failed: `msg` becomes the notice, but only while the item is still shown (a
    /// second accept of an applied item, or one from before a focus change, says nothing).
    pub fn failed(&mut self, id: u64, msg: String) -> bool {
        let shown = self.items.iter().any(|i| i.id == id);
        if shown {
            self.notice = Some(msg);
        }
        shown
    }

    /// The read an item belongs to and the engine suggestion, for an accept.
    pub fn take(&self, id: u64) -> Option<(u64, Suggestion)> {
        let item = self.items.iter().find(|i| i.id == id)?;
        let read_id = self.read.as_ref()?.0;
        Some((
            read_id,
            Suggestion { start: item.start, end: item.end, replacement: item.replacement.clone(), reason: item.reason.clone(), kind: item.kind.clone(), rule: item.rule.clone() },
        ))
    }

    pub fn notice(&mut self, msg: String) {
        self.notice = Some(msg);
    }

    /// The rules or the writer's memory changed: the same text is checked again at its next read.
    pub fn rules_changed(&mut self) {
        self.checked_text = None;
    }

    /// The writer took a dismissal back (the settings list): what this session hid by its page-only key is shown again at the next read.
    pub fn forget_dismissed(&mut self) {
        self.dismissed.clear();
        self.checked_text = None;
    }

    pub fn pause(&mut self, on: bool) {
        if on {
            self.status = Status::Paused;
            // Nothing shown or pending from before the pause comes back at Resume: the first read after it is a new one.
            (self.items, self.hidden, self.flash, self.applied, self.edited, self.stale, self.peeked) = (vec![], vec![], None, None, false, vec![], None);
        } else if self.status == Status::Paused {
            self.status = Status::Idle;
            self.checked_text = None; // the next read is checked again
        }
    }

    pub fn update(&self) -> Update {
        Update {
            field: self.field.clone(),
            items: self.items.clone(),
            status: self.status.clone(),
            notice: self.notice.clone(),
            lines: self.lines.clone(),
            typing: self.typing,
            window: self.window,
            flash: self.flash.as_ref().filter(|f| !f.rects.is_empty()).map(|f| (f.id, f.rects.clone())),
            edited: self.edited,
            stale: self.stale.clone(),
            unsure: self.items.iter().chain(&self.hidden).filter(|i| is_maybe(i)).count(),
            unsure_shown: self.unsure,
        }
    }
}

/// A suggestion that only removes a lone quote after a sentence's end (`She said. "` -> `She said.`) while the
/// text ends right there. The writer may be about to type the quoted words, so it is not offered. The extension hides it by the caret; reading
/// the caret needs UI Automation, so the end of the text stands in: a lone quote left at a text's end for good is a missed fix, never a false one.
fn stray_quote_at_end(text: &str, s: &Suggestion) -> bool {
    const QUOTES: [char; 6] = ['"', '\'', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}'];
    let chars: Vec<char> = text.chars().collect();
    if s.end != chars.len() || s.start > s.end {
        return false;
    }
    let quotes_from = chars.iter().rposition(|c| !QUOTES.contains(c)).map_or(0, |i| i + 1);
    let gap_from = chars[..quotes_from].iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
    if quotes_from == chars.len() || gap_from == quotes_from || !gap_from.checked_sub(1).is_some_and(|i| ".!?".contains(chars[i])) {
        return false;
    }
    let old: String = chars[s.start..s.end].iter().collect();
    old.strip_prefix(s.replacement.as_str()).is_some_and(|rest| {
        let rest = rest.trim_start();
        !rest.is_empty() && rest.chars().all(|c| QUOTES.contains(&c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sug(start: usize, end: usize, replacement: &str) -> Suggestion {
        Suggestion { start, end, replacement: replacement.into(), reason: "grammar".into(), kind: None, rule: None }
    }

    fn ok(suggestions: Vec<Suggestion>) -> Result<Checked, String> {
        Ok(Checked { suggestions, ..Checked::default() })
    }

    #[test]
    fn a_new_read_drops_the_old_positions() {
        let mut s = Session::new(false);
        assert!(s.text(1, "She go.".into()));
        assert!(s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")])));
        assert_eq!(s.update().items.len(), 1);
        assert!(s.text(2, "She go now.".into()));
        let u = s.update();
        assert_eq!(u.items.len(), 0);
        assert_eq!(u.status, Status::Checking);
    }

    /// While the text ends right after a lone quote (`She said. "`) the writer is probably about to type the
    /// quoted words, so the removal of that quote is not offered (the extension hides it by the caret; here the end of the text stands in for it).
    /// Any other suggestion, and the same removal with more text after the quote, is shown.
    #[test]
    fn a_stray_quote_at_the_end_of_the_text_is_not_offered_while_the_writer_may_be_typing_it() {
        let shown = |text: &str, start, end, replacement: &str| {
            let mut s = Session::new(false);
            s.text(1, text.into());
            assert!(s.checked(1, Stage::Quick, ok(vec![sug(start, end, replacement)])));
            s.update().items.len() == 1
        };
        assert!(!shown("She said. \"", 9, 11, ""), "the quote and its gap");
        assert!(!shown("She said. \"", 10, 11, ""), "the quote alone");
        assert!(!shown("She said. \"", 8, 11, "."), "a span that keeps the stop");
        assert!(!shown("She said. \u{201d}", 9, 11, ""), "a curly quote");
        assert!(!shown("Caf\u{e9} \u{1f600} na\u{ef}ve. \"", 13, 15, ""), "counted in characters");
        assert!(shown("She said. \"Go", 9, 11, ""), "more text after the quote: not at the end");
        assert!(shown("She sed. \"", 4, 7, "said"), "another suggestion");
        assert!(shown("She said.\"", 9, 10, ""), "a quote against the stop is no stray one");
        assert!(shown("She said, \"", 9, 11, ""), "no stop before the gap");
    }

    #[test]
    fn an_items_kind_is_its_suggestions_and_goes_back_on_accept() {
        let mut s = Session::new(false);
        s.text(1, "She go home and then she went out and she came back.".into());
        let clarity = Suggestion { kind: Some("clarity".into()), ..sug(13, 16, "home. And") };
        assert!(s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), clarity])));
        let u = s.update();
        let kinds: Vec<_> = u.items.iter().map(|i| i.kind.as_deref()).collect();
        assert_eq!(kinds, [None, Some("clarity")]);
        assert_eq!(s.take(u.items[1].id).unwrap().1.kind.as_deref(), Some("clarity"));
    }

    #[test]
    fn the_words_an_accept_put_in_are_located_and_flashed_in_the_next_read_only() {
        let r = |left, width| Rect { left, top: 10, width, height: 20 };
        let mut s = Session::new(false);
        s.text(1, "She go home.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        assert_eq!(s.spans(), [(id, 4, 6)]);
        s.applied(id);
        assert!(s.update().flash.is_none() && s.spans().is_empty(), "nothing to flash before the read");
        // The read after the Accept: "goes" at 4..8 is located with the fixes, then flashed (wider than "go" was).
        assert!(s.text(2, "She goes home.".into()));
        assert_eq!(s.spans(), [(FLASH, 4, 8)]);
        s.checked(2, Stage::Quick, ok(vec![]));
        assert!(s.located(2, vec![(FLASH, vec![r(40, 44)])], None));
        assert_eq!(s.update().flash, Some((id, vec![r(40, 44)])));
        assert!(s.spans().is_empty(), "located once: relocates don't ask again");
        // The next read: gone.
        s.text(3, "She goes home!".into());
        assert!(s.update().flash.is_none() && s.spans().is_empty());
        // The read doesn't have the words there (the writer typed over them): nothing flashes.
        s.checked(3, Stage::Quick, ok(vec![sug(4, 8, "went")]));
        s.applied(s.update().items[0].id);
        s.text(4, "She came home!".into());
        assert!(s.spans().is_empty());
    }

    #[test]
    fn a_flash_is_the_last_accepts_only_and_a_deletion_has_none() {
        let (ra, rb) = (Rect { left: 40, top: 10, width: 44, height: 20 }, Rect { left: 200, top: 10, width: 44, height: 20 });
        let mut s = Session::new(false);
        s.text(1, "She go home. He go out.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let a = s.update().items[0].id;
        s.applied(a);
        s.text(2, "She goes home. He go out.".into());
        s.checked(2, Stage::Quick, ok(vec![sug(18, 20, "goes")]));
        assert!(s.located(2, vec![(FLASH, vec![ra])], None));
        assert_eq!(s.update().flash, Some((a, vec![ra])));
        // A read of the same text (nothing changed): A's words are flashed and done with.
        assert!(!s.text(3, "She goes home. He go out.".into()));
        assert!(s.update().flash.is_none(), "an unchanged read keeps a shown flash");
        // A second Accept: until its own words are located, nothing of A's is left to flash for it.
        s.text(3, "She goes home. He go out!".into());
        s.checked(3, Stage::Quick, ok(vec![sug(18, 20, "goes")]));
        let b = s.update().items[0].id;
        s.applied(b);
        assert!(s.update().flash.is_none() && s.spans().is_empty());
        s.text(4, "She goes home. He goes out!".into());
        assert_eq!(s.spans(), [(FLASH, 18, 22)]);
        s.checked(4, Stage::Quick, ok(vec![]));
        assert!(s.located(4, vec![(FLASH, vec![rb])], None));
        assert_eq!(s.update().flash, Some((b, vec![rb])));
        // A deletion puts no words in: nothing to locate, then or ever.
        s.text(5, "She goes home. He goes out now.".into());
        s.checked(5, Stage::Quick, ok(vec![sug(26, 30, "")]));
        s.applied(s.update().items[0].id);
        s.text(6, "She goes home. He goes out.".into());
        assert!(s.spans().is_empty() && s.update().flash.is_none());
    }

    #[test]
    fn a_flash_not_located_yet_survives_an_unchanged_read() {
        let mut s = Session::new(false);
        s.text(1, "She go home.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        s.applied(s.update().items[0].id);
        s.text(2, "She goes home.".into());
        // The same text read again while the Locate is out: its answer still lands.
        assert!(!s.text(3, "She goes home.".into()));
        assert_eq!(s.spans(), [(FLASH, 4, 8)]);
    }

    #[test]
    fn a_careful_answer_during_an_edit_keeps_it_marked() {
        let mut s = Session::new(true);
        s.text(1, "She go to school. He go home.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        // The writer deleted " He go home." before the 12B answered: its fix is stale, and stays so with the careful items.
        assert!(s.edited("She go to school."));
        s.checked(1, Stage::Careful, ok(vec![sug(4, 6, "goes"), sug(21, 23, "goes")]));
        let u = s.update();
        assert_eq!(u.items.len(), 2);
        assert_eq!((u.edited, u.stale), (true, vec![u.items[1].id]));
        // The pause's read rechecks; its answer clears the marks for good.
        s.text(2, "She go to school.".into());
        s.checked(2, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        s.checked(2, Stage::Careful, ok(vec![sug(4, 6, "goes")]));
        assert_eq!((s.update().edited, s.update().stale), (false, vec![]));
    }

    #[test]
    fn an_edit_dims_only_the_fixes_whose_words_changed_until_the_recheck() {
        let mut s = Session::new(false);
        let first = "She go to school. He go home.";
        s.text(1, first.into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), sug(21, 23, "goes")]));
        let ids: Vec<u64> = s.update().items.iter().map(|i| i.id).collect();
        assert!(!s.update().edited && s.update().stale.is_empty());
        // Typed at the end: no fix's words changed, but the text did (Accept would be refused): edited, nothing stale.
        assert!(s.edited("She go to school. He go home. And"));
        assert_eq!((s.update().edited, s.update().stale), (true, vec![]));
        assert_eq!(s.update().items.len(), 2, "the items stay until the recheck");
        // " He go home." selected and deleted: only its fix is stale.
        assert!(s.edited("She go to school."));
        assert_eq!(s.update().stale, [ids[1]]);
        assert!(!s.edited("She go to school."), "the same edit again changes nothing");
        // Typed right after a fix's words ("go" -> "gone"): its words changed too.
        assert!(s.edited("She gone to school. He go home."));
        assert_eq!(s.update().stale, [ids[0]]);
        // Undone before the pause: nothing dims, and the pause's read (the checked text) needs no check but clears it.
        assert!(s.edited(first));
        assert_eq!((s.update().edited, s.update().stale), (false, vec![]));
        s.edited("She go to school.");
        assert!(!s.text(2, first.into()));
        assert!(s.clear_edit());
        assert_eq!((s.update().edited, s.update().stale), (false, vec![]));
        // The pause's read of a new text: the items go for the recheck, the stale ones still said; the answer clears them.
        s.edited("She go to school.");
        assert!(s.text(3, "She go to school.".into()));
        let u = s.update();
        assert_eq!((u.status, u.edited, u.stale), (Status::Checking, true, vec![ids[1]]));
        s.checked(3, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert_eq!((s.update().edited, s.update().stale), (false, vec![]));
    }

    #[test]
    fn a_stale_result_is_ignored() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.text(2, "He go.".into());
        assert!(!s.checked(1, Stage::Quick, ok(vec![sug(3, 5, "goes")])));
        let u = s.update();
        assert!(u.items.is_empty());
        assert_eq!(u.status, Status::Checking);
    }

    /// A check's answer that comes after Pause leaves the pill paused (the brain drops it too; the session no longer relies on that).
    #[test]
    fn an_answer_after_pause_leaves_the_status_paused() {
        let mut s = Session::new(true);
        s.text(1, "She go.".into());
        s.pause(true);
        assert!(!s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")])));
        assert!(!s.checked(1, Stage::Careful, ok(vec![])));
        let u = s.update();
        assert_eq!((u.status, u.items.len()), (Status::Paused, 0));
        s.pause(false);
        assert!(s.text(2, "She go.".into()), "resuming checks the same text again");
        assert!(s.checked(2, Stage::Quick, ok(vec![sug(4, 6, "goes")])));
        assert_eq!(s.update().items.len(), 1);
    }

    /// A long text's answers come slice by slice: the status says it isn't done until the last, and a fix already shown keeps its id and place,
    /// so an Accept clicked while the rest is read still finds it.
    #[test]
    fn a_long_text_is_not_done_until_its_last_slice() {
        let mut s = Session::new(false);
        s.text(1, "He go home. She go too.".into());
        let slice = |suggestions, more| Ok(Checked { suggestions, more, ..Checked::default() });
        assert!(s.checked(1, Stage::Quick, slice(vec![sug(3, 5, "goes")], true)));
        let first = s.update();
        assert_eq!(first.status, Status::Careful);
        s.located(1, vec![(first.items[0].id, vec![Rect { left: 1, top: 2, width: 3, height: 4 }])], None);
        let placed = s.update().items[0].clone();
        assert!(s.checked(1, Stage::Quick, slice(vec![sug(3, 5, "goes"), sug(16, 18, "goes")], false)));
        let last = s.update();
        assert_eq!((last.status, last.items.len()), (Status::Done { partial: false }, 2));
        assert_eq!(last.items[0], placed);
        assert_ne!(last.items[1].id, placed.id);
    }

    /// A careful answer when the careful check is off is not shown; a suggestion outside the text never becomes an item with an empty original.
    #[test]
    fn answers_the_engine_never_sends_are_not_shown() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        assert!(!s.checked(1, Stage::Careful, ok(vec![sug(4, 6, "goes")])), "careful is off");
        assert_eq!(s.update().status, Status::Checking);
        assert!(s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), sug(50, 60, "gone"), sug(5, 3, "x"), sug(4, 8, "y")])));
        let u = s.update();
        assert_eq!(u.items.iter().map(|i| (i.start, i.end, i.original.as_str())).collect::<Vec<_>>(), vec![(4, 6, "go")]);
    }

    /// What was shown before a Pause (fixes at their old places, an accepted fix's flash, an edit's dims) is not what comes back at Resume.
    #[test]
    fn nothing_from_before_a_pause_is_shown_after_resume() {
        let mut s = Session::new(false);
        s.text(1, "She go. He go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), sug(11, 13, "goes")]));
        let id = s.update().items[0].id;
        s.applied(id);
        s.edited("She goes. He go.");
        s.pause(true);
        s.pause(false);
        let u = s.update();
        assert_eq!((u.status, u.items.len(), u.edited, u.stale.len(), u.flash), (Status::Idle, 0, false, 0, None));
        // The first read after Resume is checked again, and does not flash the fix accepted before the pause.
        assert!(s.text(2, "She goes. He go.".into()));
        assert_eq!(s.update().flash, None);
        assert!(s.spans().iter().all(|sp| sp.0 != crate::session::FLASH), "no flash to locate");
    }

    /// A second Accept of an item whose fix is going in is harmless: once the fix is in the item is gone (a second take finds
    /// nothing), and a refusal of the second apply, arriving after that, says nothing.
    #[test]
    fn a_double_accept_says_nothing_once_the_fix_is_in() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        assert!(s.take(id).is_some() && s.take(id).is_some(), "both clicks reach the watcher");
        s.applied(id); // the first apply's answer
        assert!(s.take(id).is_none());
        assert!(!s.failed(id, "the text changed".into()), "the second apply's refusal is not shown");
        assert_eq!(s.update().notice, None);
    }

    #[test]
    fn the_careful_answer_replaces_the_quick_one() {
        let mut s = Session::new(true);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let u = s.update();
        assert_eq!(u.status, Status::Careful);
        assert_eq!(u.items.len(), 1);
        assert!(!u.items[0].careful);
        assert_eq!(u.items[0].replacement, "goes");
        s.checked(1, Stage::Careful, ok(vec![sug(0, 7, "She goes.")]));
        let u = s.update();
        assert_eq!(u.status, Status::Done { partial: false });
        assert_eq!(u.items.len(), 1);
        assert!(u.items[0].careful);
        assert_eq!(u.items[0].replacement, "She goes.");
    }

    #[test]
    fn what_the_engine_is_not_sure_of_is_shown_only_when_asked_for() {
        let mut s = Session::new(false);
        s.text(1, "She go to teh shop.".into());
        let maybe = Suggestion { kind: Some("maybe".into()), ..sug(4, 6, "goes") };
        s.checked(1, Stage::Quick, Ok(Checked { suggestions: vec![sug(10, 13, "the")], maybe: vec![maybe.clone()], ..Checked::default() }));
        let words = |s: &Session| s.update().items.iter().map(|i| i.original.clone()).collect::<Vec<_>>();
        assert_eq!((words(&s), s.update().unsure, s.update().unsure_shown), (vec!["teh".into()], 1, false));
        assert_eq!(s.spans().len(), 1);

        s.unsure(true);
        assert_eq!((words(&s), s.update().unsure, s.update().unsure_shown), (vec!["go".into(), "teh".into()], 1, true));
        let id = s.update().items[0].id;
        assert_eq!(s.take(id).unwrap().1.replacement, "goes");

        // Asked for once, they stay shown in this field's later reads; one the writer dismissed is gone.
        s.text(2, "She go to teh shops.".into());
        s.checked(2, Stage::Quick, Ok(Checked { maybe: vec![maybe.clone()], ..Checked::default() }));
        assert_eq!(words(&s), ["go"]);
        s.dismiss(s.update().items[0].id);
        assert_eq!((words(&s).len(), s.update().unsure), (0, 0));

        // Hidden again, and never carried to another field.
        s.text(3, "They go to teh shops.".into());
        s.checked(3, Stage::Quick, Ok(Checked { maybe: vec![Suggestion { start: 5, end: 7, replacement: "went".into(), ..maybe.clone() }], ..Checked::default() }));
        s.unsure(false);
        assert_eq!((words(&s).len(), s.update().unsure), (0, 1));
        s.unsure(true);
        s.focus(None, None, None);
        assert_eq!((s.update().unsure, s.update().unsure_shown), (0, false));
    }

    #[test]
    fn a_careful_failure_keeps_the_quick_items_and_says_so() {
        let mut s = Session::new(true);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert!(s.checked(1, Stage::Careful, Err("down".into())));
        let u = s.update();
        assert_eq!(u.items.len(), 1);
        assert_eq!(u.status, Status::Done { partial: true });
        assert!(u.notice.unwrap().contains("careful"));
    }

    #[test]
    fn a_dismissed_fix_stays_dismissed_after_a_recheck() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        s.dismiss(id);
        assert!(s.update().items.is_empty());
        // The same words, elsewhere in a new text.
        assert!(s.text(2, "Hello. She go.".into()));
        s.checked(2, Stage::Quick, ok(vec![sug(11, 13, "goes")]));
        assert!(s.update().items.is_empty());
    }

    /// A change of rules or memory has the same text checked again; taking a dismissal back also clears what the session hid.
    #[test]
    fn a_change_of_memory_checks_the_same_text_again_and_a_taken_back_dismissal_shows() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        s.dismiss(id);
        s.rules_changed();
        assert!(s.text(2, "She go.".into()), "the same text is read again");
        s.checked(2, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert!(s.update().items.is_empty(), "still hidden by the session's own key");
        s.forget_dismissed();
        assert!(s.text(3, "She go.".into()));
        s.checked(3, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert_eq!(s.update().items.len(), 1, "taken back: shown");
    }

    /// An item carries the lasting key of its words and their neighbours (not sent to the pages).
    #[test]
    fn an_item_has_its_lasting_key_and_context() {
        let mut s = Session::new(false);
        s.text(1, "I saw teh cat on the mat today.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(6, 9, "the")]));
        let item = s.update().items[0].clone();
        assert_eq!(item.key, nitpicky_engine::memory::ignore_key("I saw teh cat on the mat today.", 6, 9, "the"));
        assert_eq!(item.context, "I saw teh cat on the");
        assert!(!serde_json::to_string(&item).unwrap().contains(&item.key), "only the engine and the settings see it");
    }

    #[test]
    fn the_same_text_again_needs_no_check() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert!(!s.text(2, "She go.".into()));
        let u = s.update();
        assert_eq!(u.items.len(), 1);
        assert_eq!(u.status, Status::Done { partial: false });
    }

    #[test]
    fn ids_never_repeat() {
        let mut s = Session::new(false);
        s.text(1, "She go. He go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), sug(11, 13, "goes")]));
        let mut ids: Vec<u64> = s.update().items.iter().map(|i| i.id).collect();
        s.text(2, "He go.".into());
        s.checked(2, Stage::Quick, ok(vec![sug(3, 5, "goes")]));
        ids.extend(s.update().items.iter().map(|i| i.id));
        assert_eq!(ids.len(), 3);
        let unique: HashSet<u64> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 3);
    }

    #[test]
    fn take_gives_the_engine_suggestion_and_its_read() {
        let mut s = Session::new(false);
        s.text(7, "She go.".into());
        s.checked(7, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        assert_eq!(s.take(id), Some((7, sug(4, 6, "goes"))));
        assert_eq!(s.take(id + 100), None);
    }

    #[test]
    fn an_applied_fix_is_gone_but_not_dismissed() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        s.applied(id);
        assert!(s.update().items.is_empty());
        assert_eq!(s.take(id), None, "a second accept finds nothing");
        // The same words in a later text are offered again.
        s.text(2, "He go.".into());
        s.checked(2, Stage::Quick, ok(vec![sug(3, 5, "goes")]));
        assert_eq!(s.update().items.len(), 1);
    }

    #[test]
    fn a_failure_for_an_item_no_longer_shown_says_nothing() {
        let mut s = Session::new(false);
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        assert!(s.failed(id, "Your text changed".into()), "a shown item's failure is a notice");
        assert_eq!(s.update().notice.as_deref(), Some("Your text changed"));
        s.applied(id); // a second accept of an applied item
        s.notice = None;
        assert!(!s.failed(id, "Your text changed".into()));
        assert_eq!(s.update().notice, None);
        s.text(2, "He go.".into());
        s.checked(2, Stage::Quick, ok(vec![sug(3, 5, "goes")]));
        let id = s.update().items[0].id;
        s.focus(None, None, None); // the field changed while the accept was on its way
        assert!(!s.failed(id, "Your text changed".into()));
        assert_eq!(s.update().notice, None);
    }

    #[test]
    fn located_says_whether_any_rect_moved() {
        let mut s = Session::new(false);
        assert_eq!(s.read_id(), None, "no read: nothing to relocate");
        s.text(3, "She go.".into());
        s.checked(3, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        assert_eq!(s.read_id(), Some(3));
        let id = s.update().items[0].id;
        let at = |left| vec![(id, vec![Rect { left, top: 10, width: 20, height: 16 }])];
        assert!(s.located(3, at(40), None));
        assert!(!s.located(3, at(40), None), "the same rects again");
        assert!(s.located(3, at(60), None), "scrolled");
        assert!(!s.located(2, at(80), None), "an older read's");
        assert_eq!(s.update().items[0].rects, at(60)[0].1);
    }

    #[test]
    fn geometry_stays_in_the_frame_of_the_windows_last_exact_place() {
        let w = |left, top| Some(Window { hwnd: 5, rect: Rect { left, top, width: 800, height: 600 } });
        let at = |w: Option<Window>| w.map(|w| w.rect);
        let r = |left, top| Rect { left, top, width: 20, height: 16 };
        let mut s = Session::new(false);
        s.focus(Some(FieldInfo { app: "notepad.exe".into(), rect: r(10, 50), box_id: None }), None, w(0, 0));
        s.text(1, "She go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes")]));
        let id = s.update().items[0].id;
        assert!(s.located(1, vec![(id, vec![r(40, 60)])], at(w(0, 0))));
        // Rects and lines taken while the window is 100, 40 further (a relocate during a drag) are kept in that frame: the same
        // place in the window is no change, so a drag sends no updates of its own.
        assert!(!s.located(1, vec![(id, vec![r(140, 100)])], at(w(100, 40))), "the same place in the window");
        s.lines(vec![r(110, 90)], at(w(100, 40)));
        assert_eq!(s.update().lines, [r(10, 50)]);
        // The exact place after the move: everything in the new frame, the fixes moved with the window until located again.
        s.placed(Some(r(111, 92)), vec![r(110, 90)], w(100, 40));
        let u = s.update();
        assert_eq!((u.items[0].rects.clone(), u.field.unwrap().rect, u.lines, u.window), (vec![r(140, 100)], r(111, 92), vec![r(110, 90)], w(100, 40)));
        // A field whose place can't be asked again (PowerPoint's box) moves with the window.
        s.placed(None, vec![], w(130, 40));
        assert_eq!(s.update().field.unwrap().rect, r(141, 92));
        // The app moves an update to where the window is now: every rect by the same offset.
        let m = s.update().moved_to(Rect { left: 150, top: 50, width: 800, height: 600 });
        assert_eq!((m.items[0].rects.clone(), m.field.unwrap().rect, m.window), (vec![r(190, 110)], r(161, 102), w(150, 50)));
        // Another field starts its own frame.
        s.focus(None, None, None);
        assert_eq!(s.update().window, None);
    }

    #[test]
    fn a_scroll_moves_the_fixes_and_the_flash_but_not_the_field_or_its_lines() {
        let r = |left, top| Rect { left, top, width: 20, height: 16 };
        let mut s = Session::new(false);
        s.focus(Some(FieldInfo { app: "notepad.exe".into(), rect: r(10, 50), box_id: None }), None, None);
        s.lines(vec![r(10, 60)], None);
        s.text(1, "She go. He go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(4, 6, "goes"), sug(11, 13, "goes")]));
        let ids: Vec<u64> = s.update().items.iter().map(|i| i.id).collect();
        assert!(s.located(1, vec![(ids[0], vec![r(40, 60)]), (ids[1], vec![])], None));
        assert!(s.scrolled(Some((0, -30))));
        let u = s.update();
        assert_eq!((u.items[0].rects.clone(), u.items[1].rects.clone()), (vec![r(40, 30)], vec![]), "an off-screen fix stays without rects");
        assert_eq!((u.field.unwrap().rect, u.lines), (r(10, 50), vec![r(10, 60)]));
        assert!(!s.scrolled(Some((0, 0))), "no move");
        // Nothing left to measure by: no fix keeps a rect (its line would be in the wrong place) until the exact relocate.
        assert!(s.scrolled(None));
        assert!(s.update().items.iter().all(|i| i.rects.is_empty()));
        assert!(!s.scrolled(None), "already hidden");
    }

    #[test]
    fn originals_count_characters() {
        let mut s = Session::new(false);
        s.text(1, "Café 😀 go.".into());
        s.checked(1, Stage::Quick, ok(vec![sug(7, 9, "goes")]));
        assert_eq!(s.update().items[0].original, "go");
    }

    // The session keeps the field's box identity for "Never check this box", and drops it with the field.
    #[test]
    fn the_update_carries_the_fields_box_identity_until_the_focus_goes() {
        let mut s = Session::new(false);
        let id = crate::policy::box_id("notepad.exe", "15", "", "");
        s.focus(Some(FieldInfo { app: "notepad.exe".into(), rect: Rect { left: 10, top: 50, width: 20, height: 16 }, box_id: id.clone() }), None, None);
        assert_eq!(s.update().field.and_then(|f| f.box_id), id);
        s.focus(None, Some("Not checked: you turned this box off".into()), None);
        assert!(s.update().field.is_none());
    }
}
