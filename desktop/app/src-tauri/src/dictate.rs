//! Speak, and the words are typed where the writer is.
//!
//! Everything that decides something is a plain function or a struct over small traits (`Target`: the writer's window, a speech closure), so the tests
//! need no window, no microphone and no model:
//!   - `on_key` / `tick`: the recording state machine (hold, press to start and stop, Escape, the 2-minute limit);
//!   - `Take`: one dictation. The live words (`nitpicky_engine::speech::Live`), the typing of settled words in "Type them into the app", and the
//!     finish: silence types nothing, a window that changed or an app turned off gets the clipboard, the cleaned text replaces the typed span only if
//!     the field still holds it;
//!   - `Resampler` and `Meter`: the microphone's samples to 16 kHz mono and the level the bar's wave follows;
//!   - `Recorder`: the microphone, through cpal (WASAPI), on a thread of its own. It is the only part that needs a real device.
//! Audio lives in memory only and is dropped after the transcription.

use crate::settings::{CleanLevel, Dictation, LiveWords, Trigger};
use nitpicky_engine::speech::{pieces, transcribe_long, Live, RATE};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Recording stops by itself after this long.
pub const MAX_MS: u64 = 120_000;
/// A live pass slower than this ends the live words for this dictation.
pub const SLOW_PASS_MS: u64 = 3_000;

pub const MSG_COPIED: &str = "Copied. Paste it where you want it.";
pub const MSG_NOTHING: &str = "Didn't hear anything.";
pub const MSG_KEPT: &str = "Kept as typed.";
pub const MSG_KEPT_COPIED: &str = "Kept as typed. The cleaned text is on the clipboard.";
pub const MSG_UNDONE: &str = "Undone";
pub const MSG_NOTHING_TO_UNDO: &str = "Nothing to undo";
pub const MSG_UNDO_FAILED: &str = "Couldn't undo: the text has changed.";
const MSG_CANT_CHANGE: &str = "Couldn't change that text.";
/// The global shortcut that undoes a command while its note shows (the page's own redo at any other time), and how long the note (and the shortcut) lasts.
pub const UNDO_KEY: &str = "Ctrl+Shift+Z";
pub const UNDO_MS: u64 = 5_000;

// ---------------------------------------------------------------------------------------------------------------------------------- the keys

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Idle,
    /// `since` is the clock (ms) when it started.
    Listening { since: u64 },
    Writing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyEvent {
    Pressed,
    Released,
    Escape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    None,
    /// Start the microphone and show the bar.
    Start,
    /// Stop the microphone and write the words.
    Finish,
    /// Stop and drop the audio; nothing is typed.
    Cancel,
}

/// One key event. Hold: pressed starts, released finishes. Toggle: a press starts, the next one finishes; the release does nothing. Escape cancels while
/// listening or writing. A press while writing is ignored (the bar is busy). `now` is the clock in ms.
pub fn on_key(phase: Phase, event: KeyEvent, trigger: Trigger, now: u64) -> (Phase, Action) {
    use {Action as A, KeyEvent as K, Phase as P};
    match (phase, event, trigger) {
        (P::Idle, K::Pressed, _) => (P::Listening { since: now }, A::Start),
        (P::Listening { .. }, K::Released, Trigger::Hold) => (P::Writing, A::Finish),
        (P::Listening { .. }, K::Pressed, Trigger::Toggle) => (P::Writing, A::Finish),
        (P::Listening { .. } | P::Writing, K::Escape, _) => (P::Idle, A::Cancel),
        (p, _, _) => (p, A::None),
    }
}

/// The clock moves on: after two minutes the recording finishes by itself.
pub fn tick(phase: Phase, now: u64) -> (Phase, Action) {
    match phase {
        Phase::Listening { since } if now.saturating_sub(since) >= MAX_MS => (Phase::Writing, Action::Finish),
        p => (p, Action::None),
    }
}

/// How the shortcut works for these settings. "Type them into the app" types while the writer speaks, and the shortcut's modifiers (Ctrl, Shift) would turn
/// every typed letter into a shortcut if they were held, so that mode is always press to start and press to stop.
pub fn trigger(d: &Dictation) -> Trigger {
    if d.live == LiveWords::Type { Trigger::Toggle } else { d.mode }
}

// --------------------------------------------------------------------------------------------------------------------------------- the event

/// What the bar and the pill's mic page hear, as the event `dictation`.
#[derive(Serialize, Clone, Debug, PartialEq, Default)]
pub struct Event {
    /// "listening", "writing", "done", "copied", "nothing" or "error".
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The live words: the settled ones, and the ones still being guessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guessing: Option<String>,
    /// A voice command's note that can be undone: the bar shows Undo with it for `UNDO_MS`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub undo: bool,
}

impl Event {
    fn of(state: &'static str, message: Option<&str>) -> Event {
        Event { state, message: message.map(String::from), ..Event::default() }
    }
    pub fn listening(level: f32, seconds: f32, words: Option<(String, String)>) -> Event {
        let (settled, guessing) = words.unzip();
        Event { state: "listening", level: Some(level), seconds: Some(seconds), settled, guessing, ..Event::default() }
    }
    pub fn writing() -> Event {
        Event::of("writing", None)
    }
    pub fn done(message: Option<&str>) -> Event {
        Event::of("done", message)
    }
    /// A voice command's (or layout's) note, with Undo when the text can be put back.
    pub fn note(message: &str, undo: bool) -> Event {
        Event { state: "done", message: Some(message.into()), undo, ..Event::default() }
    }
    pub fn copied() -> Event {
        Event::of("copied", Some(MSG_COPIED))
    }
    pub fn nothing() -> Event {
        Event::of("nothing", Some(MSG_NOTHING))
    }
    pub fn error(why: &str) -> Event {
        Event::of("error", Some(why))
    }
}

// -------------------------------------------------------------------------------------------------------------------- voice commands: what is remembered

/// What one command or layout change did, to put back: the text it left right before the caret (`after`), what was there before it (`before`), and what the last
/// dictation is once it is undone.
#[derive(Clone, Debug, PartialEq)]
pub struct UndoRec {
    pub after: String,
    pub before: String,
    pub last: Option<String>,
}

/// What the writer's window was left with by the dictations before: the last one's text, if a command may still edit it (it is checked in the field again at
/// each use), and the undo of the last command. Voice commands act on dictated text only, never on what was typed by hand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub window: Option<isize>,
    pub last: Option<String>,
    pub undo: Option<UndoRec>,
}

/// The field's text as the writer counts it: a line break is one character.
fn read_before(target: &dyn Target, chars: usize) -> Option<String> {
    target.before_caret(chars).map(|b| b.replace("\r\n", "\n"))
}

fn window_is_here(target: &dyn Target, window: Option<isize>) -> bool {
    window.is_some_and(|w| target.foreground() == Some(w) && target.app_on(w))
}

/// Types `text` once the keys are up, only while `window` still has focus.
fn type_ready(target: &mut dyn Target, window: Option<isize>, text: &str) -> bool {
    for _ in 0..KEY_TRIES {
        if !window_is_here(target, window) {
            return false;
        }
        match target.type_text(text) {
            Ok(()) => return true,
            Err(TypeError::KeysDown) => target.wait(75),
            Err(TypeError::Failed(_)) => return false,
        }
    }
    false
}

/// After a Backspace batch: true once the field before the caret is no longer `was` (read just before the batch), so the next keys are not taken
/// while the app is still working through it. Windows 11 Notepad handles a batch late: a Ctrl+V sent at once came out as "v".
/// A field that can't be read is not waited for. Gives up after about a second.
fn seen_gone(target: &dyn Target, was: &Option<String>, n: usize) -> bool {
    let Some(was) = was else { return true };
    for _ in 0..40 {
        if read_before(target, n + 64).as_ref() != Some(was) {
            return true;
        }
        target.wait(25);
    }
    false
}

/// Backspaces `n` characters, once the keys are up, only while `window` still has focus; true once the field shows them gone.
fn delete_ready(target: &mut dyn Target, window: Option<isize>, n: usize) -> bool {
    for _ in 0..KEY_TRIES {
        if !window_is_here(target, window) {
            return false;
        }
        let was = read_before(target, n + 64);
        match target.delete_back(n) {
            Ok(()) => return seen_gone(target, &was, n),
            Err(TypeError::KeysDown) => target.wait(75),
            Err(TypeError::Failed(_)) => return false,
        }
    }
    false
}

/// Undo of the last command or layout change (the bar's button, Ctrl+Shift+Z, or "undo" said): only if the field still ends with what the command left, right
/// before the caret, in the same window; the same check as every replacement. Returns the bar's note.
pub fn undo_with(target: &mut dyn Target, mem: &mut Memory) -> &'static str {
    let Some(u) = mem.undo.take() else { return MSG_NOTHING_TO_UNDO };
    let n = u.after.chars().count();
    if !window_is_here(target, mem.window) || !read_before(target, n).is_some_and(|b| b.ends_with(u.after.as_str())) {
        return MSG_UNDO_FAILED;
    }
    if !delete_ready(target, mem.window, n) || !type_ready(target, mem.window, &u.before) {
        return MSG_UNDO_FAILED;
    }
    mem.last = u.last;
    MSG_UNDONE
}

/// The last dictation after a change: its own text if it put any (a bare line break is not one), else what is left of the one before.
fn last_of(prev: &str, text: &str) -> Option<String> {
    if !text.trim().is_empty() {
        Some(text.to_string())
    } else if text.is_empty() && !prev.is_empty() {
        Some(prev.to_string())
    } else {
        None
    }
}

/// The previous dictation (changed by a command) and the new words after it, spaced as when typed: no space before a line break or punctuation.
fn compose(prev: &str, text: &str, before_prev: Option<char>) -> String {
    if text.is_empty() {
        return prev.to_string();
    }
    let last = prev.chars().last().or(before_prev).map(String::from);
    format!("{prev}{}{text}", lead_for(last.as_deref(), text))
}

// ----------------------------------------------------------------------------------------------------------------------------------- the take

#[derive(Debug, PartialEq)]
pub enum TypeError {
    /// Shift, Ctrl, Alt or Windows is down: the letters would become shortcuts. Try again in a moment.
    KeysDown,
    Failed(String),
}

/// The window the writer is in: where words are typed and read back. The real one is `WinTarget`; tests have a stand-in.
pub trait Target {
    /// The foreground window's handle.
    fn foreground(&self) -> Option<isize>;
    /// The app of this window is checked (not turned off by the writer).
    fn app_on(&self, window: isize) -> bool;
    fn type_text(&mut self, text: &str) -> Result<(), TypeError>;
    /// At least the `chars` characters right before the caret, read NOW (never the checks' last read, which may be older than the typing): None when the field
    /// can't be read or something is selected.
    fn before_caret(&self, chars: usize) -> Option<String>;
    /// Presses Backspace `chars` times.
    fn delete_back(&mut self, chars: usize) -> Result<(), TypeError>;
    fn copy(&mut self, text: &str) -> Result<(), String>;
    /// Waits `ms` (the keys coming up).
    fn wait(&self, _ms: u64) {}
}

/// The speech model, as far as a take needs it: the words in some audio (at most about 30 s).
pub trait Speech {
    fn transcribe(&self, pcm: &[f32]) -> Result<String, String>;
}

impl<F: Fn(&[f32]) -> Result<String, String>> Speech for F {
    fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
        self(pcm)
    }
}

const KEY_TRIES: usize = 20;

/// One dictation, from the start of the microphone to the text in place.
pub struct Take {
    level: CleanLevel,
    live: LiveWords,
    /// The window that had focus at the start: the only one typed into.
    window: Option<isize>,
    words: Live,
    live_off: bool,
    /// What this dictation has typed into the app so far ("Type them into the app").
    typed: String,
    /// Live typing has stopped (focus moved, or typing failed): the rest goes to the clipboard.
    stopped: bool,
    /// The space put before the dictated text when text comes straight before it, decided once from what is before the caret.
    lead: Option<String>,
    /// Escape (set by the key handler): checked before anything is written.
    cancelled: Option<Arc<AtomicBool>>,
    /// The window's last dictation and undo (voice commands), and whether this one is laid out as an email.
    mem: Memory,
    layout: bool,
}

impl Take {
    pub fn new(level: CleanLevel, live: LiveWords, window: Option<isize>) -> Take {
        Take { level, live, window, words: Live::new(), live_off: false, typed: String::new(), stopped: false, lead: None, cancelled: None, mem: Memory { window, ..Memory::default() }, layout: false }
    }

    /// What the earlier dictations left (only used when it is this take's window), and whether to lay emails out.
    pub fn with_memory(mut self, mem: Memory, layout: bool) -> Take {
        if mem.window == self.window {
            self.mem = mem;
        }
        self.layout = layout;
        self
    }

    /// What this take leaves for the next one.
    pub fn memory(&self) -> &Memory {
        &self.mem
    }

    /// Escape while the words are being written: `flag` is set by the key handler, and `finish` then types nothing.
    pub fn with_cancel(mut self, flag: Arc<AtomicBool>) -> Take {
        self.cancelled = Some(flag);
        self
    }

    /// The settled and the guessing words to show, or None once the live words have ended for this dictation.
    pub fn words(&self, pass: &(String, String)) -> Option<(String, String)> {
        (!self.live_off).then(|| pass.clone())
    }

    pub fn live_ended(&self) -> bool {
        self.live_off
    }

    /// One live pass over the current piece gave `text` and took `took_ms`. Returns what the bar shows. A pass over 3 s ends the live words: the bar
    /// says "Listening…" and the text is written on release.
    pub fn pass(&mut self, target: &mut dyn Target, text: &str, took_ms: u64) -> Option<(String, String)> {
        if self.live_off {
            return None;
        }
        if took_ms > SLOW_PASS_MS {
            self.live_off = true;
            return None;
        }
        let shown = self.words.update(text);
        self.type_settled(target, &shown.0);
        Some(shown)
    }

    /// A pause cut ended the piece; `last` is the model's last read of it, final, and `took_ms` how long that pass took (over 3 s ends the live words too).
    pub fn cut(&mut self, target: &mut dyn Target, last: &str, took_ms: u64) -> Option<(String, String)> {
        if self.live_off {
            return None;
        }
        if took_ms > SLOW_PASS_MS {
            self.live_off = true;
            return None;
        }
        let shown = self.words.cut(last);
        self.type_settled(target, &shown.0);
        Some(shown)
    }

    /// What is typed for the settled words: fillers and repeats dropped (`live_tidy`), or the raw words at clean-up level A.
    fn wanted(&self, settled: &str) -> String {
        if self.level == CleanLevel::A { settled.to_string() } else { nitpicky_engine::dictation::live_tidy(settled) }
    }

    /// Types the newly settled words, in "Type them into the app", while the window that had focus at the start still has it.
    fn type_settled(&mut self, target: &mut dyn Target, settled: &str) {
        if self.live != LiveWords::Type || self.stopped {
            return;
        }
        if !self.window_ok(target) {
            self.stopped = true; // focus moved, or the app is turned off: the rest goes to the clipboard on release
            return;
        }
        let words = self.wanted(settled);
        if words.is_empty() {
            return;
        }
        let wanted = format!("{}{words}", self.lead(target, &words));
        let Some(delta) = wanted.strip_prefix(self.typed.as_str()).filter(|d| !d.is_empty()) else { return };
        match target.type_text(delta) {
            Ok(()) => self.typed.push_str(delta),
            Err(TypeError::KeysDown) => {} // the next pass tries again
            Err(TypeError::Failed(_)) => self.stopped = true,
        }
    }

    /// The space before the dictated text: decided once, from the character before the caret as it is now.
    fn lead(&mut self, target: &dyn Target, first: &str) -> String {
        if !self.window_ok(target) {
            return String::new(); // not the writer's window, or an app turned off: its text is not read
        }
        self.lead.get_or_insert_with(|| lead_for(target.before_caret(1).as_deref(), first).to_string()).clone()
    }

    /// The field still holds what this dictation typed, right before an empty selection at the caret: read now, in the same window and app.
    fn span_is_here(&self, target: &dyn Target) -> bool {
        self.window_ok(target) && target.before_caret(self.typed.chars().count()).is_some_and(|b| b.ends_with(self.typed.as_str()))
    }

    fn window_ok(&self, target: &dyn Target) -> bool {
        window_is_here(target, self.window)
    }

    /// Types `text` once the keys are up, only while the start window still has focus.
    fn type_when_ready(&self, target: &mut dyn Target, text: &str) -> bool {
        type_ready(target, self.window, text)
    }

    /// Removes what this dictation typed, through the same check as the replacement: the field must still end with it at the caret and the window must
    /// be the same. True when it is gone (or nothing was typed).
    fn remove_typed(&mut self, target: &mut dyn Target) -> bool {
        if self.typed.is_empty() {
            return true;
        }
        let n = self.typed.chars().count();
        let was = read_before(target, n + 64);
        if self.span_is_here(target) && target.delete_back(n).is_ok() && seen_gone(target, &was, n) {
            self.typed.clear();
            return true;
        }
        false
    }

    /// Escape: nothing is typed. In "Type them into the app" what was typed is removed if the field still holds it, else it stays.
    pub fn cancel(&mut self, target: &mut dyn Target) -> Event {
        if self.remove_typed(target) { Event::done(None) } else { Event::done(Some(MSG_KEPT)) }
    }

    /// The key came up. `pcm` is the whole recording; `clean` makes the dictated text the writer's level asks for (clean-up B, then the rewriter at C).
    /// Emits "writing" first; the last event comes back.
    pub fn finish(&mut self, speech: &dyn Speech, target: &mut dyn Target, emit: &mut dyn FnMut(Event), pcm: &[f32], clean: &dyn Fn(&str) -> String) -> Event {
        emit(Event::writing());
        let raw = match transcribe_long(pcm, |p| speech.transcribe(p)) {
            Ok(t) => t.trim().to_string(),
            Err(why) => return Event::error(&format!("Dictation failed: {why}")),
        };
        if raw.is_empty() {
            self.remove_typed(target);
            return Event::nothing();
        }
        let text = if self.level == CleanLevel::A { raw } else { clean(&raw) };
        if !text.chars().any(char::is_alphanumeric) {
            // "Hmm." cleans to "."; a lone mark is not something the writer said
            self.remove_typed(target);
            return Event::nothing();
        }
        if self.cancelled.as_ref().is_some_and(|c| c.load(Relaxed)) {
            return self.cancel(target); // Escape came while the words were being made
        }
        if self.level != CleanLevel::A && !self.stopped && self.window_ok(target) {
            return self.land(target, &text);
        }
        let ev = self.put(target, &text);
        self.remember(&ev, &text);
        ev
    }

    /// The text as it is (no commands): after the words typed live, or by itself.
    fn put(&mut self, target: &mut dyn Target, text: &str) -> Event {
        let full = format!("{}{text}", self.lead(target, text));
        if self.typed.is_empty() && !self.stopped {
            return self.deliver(target, text, &full);
        }
        self.settle_typed(target, text, &full)
    }

    /// A dictation that went in whole is the last one a command may edit; nothing of the window's earlier undo is left to undo.
    fn remember(&mut self, ev: &Event, text: &str) {
        if ev.state == "done" && ev.message.is_none() {
            self.mem.last = Some(text.to_string());
            self.mem.undo = None;
        }
    }

    /// Voice commands and email layout (the clean-up's second phase) on the cleaned text, then one checked replacement: the last dictation's span too when a
    /// command changed it. `prev` is the last dictation only while it is still exactly before the caret (and only spaces or tabs lie between it and the caret):
    /// text the writer typed by hand is never a command's.
    fn land(&mut self, target: &mut dyn Target, text: &str) -> Event {
        use nitpicky_engine::dictation::{finish, Level};
        let typed_chars = self.typed.chars().count();
        if !self.typed.is_empty() && !self.span_is_here(target) {
            return self.put(target, text); // the field changed under the typed words: settle_typed keeps them
        }
        let last_chars = self.mem.last.as_ref().map_or(0, |l| l.chars().count());
        let head: Option<String> = read_before(target, typed_chars + last_chars + 64).map(|b| b.strip_suffix(self.typed.as_str()).unwrap_or(&b).to_string());
        let (prev, gap, before_prev) = match (&self.mem.last, &head) {
            (Some(l), Some(h)) => {
                let trimmed = h.trim_end_matches([' ', '\t']);
                match trimmed.strip_suffix(l.as_str()) {
                    Some(rest) => (l.clone(), h.chars().count() - trimmed.chars().count(), rest.chars().last()),
                    None => (String::new(), 0, None),
                }
            }
            _ => (String::new(), 0, None),
        };
        // An unreadable field is taken as not empty: no greeting is guessed.
        let o = finish(text, Level::B, &prev, head.as_deref().unwrap_or("x"), self.layout);
        if o.undo {
            if !self.remove_typed(target) {
                return Event::done(Some(MSG_KEPT));
            }
            let note = undo_with(target, &mut self.mem);
            return Event::note(note, false);
        }
        let changed = o.prev != prev;
        let (ev, after, before_text);
        if changed {
            if !self.remove_typed(target) {
                return Event::done(Some(MSG_KEPT));
            }
            let whole = compose(&o.prev, &o.text, before_prev);
            if !delete_ready(target, self.window, gap + prev.chars().count()) {
                return Event::done(Some(MSG_CANT_CHANGE));
            }
            if !self.type_when_ready(target, &whole) {
                return copy(target, &whole);
            }
            ev = Event::done(None);
            before_text = o.undone.as_ref().map(|u| compose(&u.prev, &u.text, before_prev));
            after = whole;
        } else {
            let full = if o.text.is_empty() { String::new() } else { format!("{}{}", self.lead(target, &o.text), o.text) };
            ev = if self.typed.is_empty() { self.deliver(target, &o.text, &full) } else { self.settle_typed(target, &o.text, &full) };
            let lead = full.strip_suffix(o.text.as_str()).unwrap_or("").to_string();
            before_text = o.undone.as_ref().map(|u| format!("{lead}{}", u.text));
            after = full;
        }
        if ev.state != "done" || ev.message.is_some() {
            return ev; // the words went to the clipboard, or stayed as typed: nothing to undo
        }
        let rec = match (&o.undone, before_text) {
            (Some(u), Some(before)) if !after.is_empty() || changed => Some(UndoRec { after, before, last: last_of(if changed { &u.prev } else { "" }, &u.text).or_else(|| if changed { None } else { self.mem.last.clone() }) }),
            _ => None,
        };
        if changed || !o.text.is_empty() {
            self.mem.last = last_of(&o.prev, &o.text);
        }
        self.mem.undo = rec;
        let note = o.notes.join(". ");
        if note.is_empty() { ev } else { Event::note(&note, self.mem.undo.is_some()) }
    }

    /// Bar mode, or "Type them into the app" with nothing typed yet: the whole text (`full`: spaced from what is before it) goes in where the writer is, or `text`
    /// to the clipboard.
    fn deliver(&self, target: &mut dyn Target, text: &str, full: &str) -> Event {
        if self.type_when_ready(target, full) {
            return Event::done(None);
        }
        copy(target, text)
    }

    /// "Type them into the app": words are already in the field. The cleaned text goes after them, or replaces them if the field still holds them.
    fn settle_typed(&mut self, target: &mut dyn Target, text: &str, full: &str) -> Event {
        let rest_to_clipboard = |typed: &str, target: &mut dyn Target| copy(target, full.strip_prefix(typed).map(str::trim).filter(|r| !r.is_empty()).unwrap_or(text));
        // The field changed: what was typed stays, and the cleaned text (which holds the words not typed yet) goes to the clipboard so none are lost.
        let kept = |target: &mut dyn Target| match target.copy(text) {
            Ok(()) => Event::done(Some(MSG_KEPT_COPIED)),
            Err(_) => Event::done(Some(MSG_KEPT)),
        };
        if self.stopped || !self.window_ok(target) {
            return rest_to_clipboard(&self.typed, target);
        }
        if full == self.typed {
            return Event::done(None);
        }
        if let Some(more) = full.strip_prefix(self.typed.as_str()) {
            if !self.span_is_here(target) {
                return kept(target); // the caret moved: the rest would land in the wrong place
            }
            return if self.type_when_ready(target, more) { Event::done(None) } else { rest_to_clipboard(&self.typed, target) };
        }
        // The cleaned text differs from what was typed: replace it, only if the field still holds it right before the caret.
        if self.remove_typed(target) {
            return self.deliver(target, text, full);
        }
        kept(target)
    }
}

/// The space before dictated text, as the extension's `spaced`: none at the start of a field, after whitespace or an opening bracket or quote, or before text that
/// starts with punctuation; a field that can't be read gets none. `before`: the character before the caret.
pub fn lead_for(before: Option<&str>, text: &str) -> &'static str {
    let Some(last) = before.and_then(|b| b.chars().last()) else { return "" };
    if last.is_whitespace() || "([{\"'\u{201c}\u{2018}".contains(last) || text.starts_with([',', '.', ';', ':', '!', '?', ')', ']', '}']) || text.starts_with(char::is_whitespace) { "" } else { " " }
}

fn copy(target: &mut dyn Target, text: &str) -> Event {
    match target.copy(text) {
        Ok(()) => Event::copied(),
        Err(why) => Event::error(&format!("Couldn't copy the text: {why}")),
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ the microphone

/// The microphone's samples (any rate, mono) to 16 kHz, streaming: the chunks may be cut anywhere. Linear interpolation: speech models need nothing finer.
pub struct Resampler {
    step: f64,
    pos: f64,
    prev: f32,
}

impl Resampler {
    pub fn new(from_rate: u32) -> Resampler {
        Resampler { step: from_rate as f64 / RATE as f64, pos: 0.0, prev: 0.0 }
    }

    pub fn push(&mut self, mono: &[f32], out: &mut Vec<f32>) {
        let n = mono.len() as i64;
        let at = |i: i64| if i < 0 { self.prev } else { mono[i as usize] };
        let mut x = self.pos;
        while (x.floor() as i64) + 1 <= n - 1 {
            let i = x.floor() as i64;
            let f = (x - i as f64) as f32;
            out.push(at(i) * (1.0 - f) + at(i + 1) * f);
            x += self.step;
        }
        if n > 0 {
            self.pos = x - n as f64;
            self.prev = mono[n as usize - 1];
        }
    }
}

/// The mic level the wave follows, 0 to 1, from the newest 50 ms: decibels from -50 (nothing) to -10 (loud).
pub fn level_of(recent: &[f32]) -> f32 {
    if recent.is_empty() {
        return 0.0;
    }
    let rms = (recent.iter().map(|x| x * x).sum::<f32>() / recent.len() as f32).sqrt();
    ((20.0 * rms.max(1e-6).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// Input devices' names, for the Settings dropdown ("Default" is the dropdown's own first row).
pub fn input_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.description().ok().map(|d| d.name().to_string())).collect()).unwrap_or_default()
}

struct Shared {
    pcm: Mutex<Vec<f32>>,
    level: AtomicU32,
    stop: AtomicBool,
    failed: Mutex<Option<String>>,
}

/// The microphone, recording 16 kHz mono into memory. The stream lives on a thread of its own (a cpal stream is not `Send` everywhere).
pub struct Recorder {
    shared: Arc<Shared>,
}

impl Recorder {
    /// `mic`: "default" or an input device's name. Fails with a sentence the bar can show.
    pub fn start(mic: &str) -> Result<Recorder, String> {
        let mic = mic.to_string();
        Recorder::spawn(move |shared| open(&mic, shared), std::time::Duration::from_secs(5))
    }

    /// Opens the stream with `open` on a thread of its own and keeps it until `stop` is set (by `stop`, by dropping the Recorder, or here when `open` takes longer
    /// than `wait`: a stream that comes up late is let go, never left running).
    fn spawn<S: 'static>(open: impl FnOnce(&Arc<Shared>) -> Result<S, String> + Send + 'static, wait: std::time::Duration) -> Result<Recorder, String> {
        let shared = Arc::new(Shared { pcm: Mutex::new(Vec::new()), level: AtomicU32::new(0), stop: AtomicBool::new(false), failed: Mutex::new(None) });
        let (ready, answer) = std::sync::mpsc::channel();
        let on = shared.clone();
        std::thread::spawn(move || match open(&on) {
            Ok(stream) => {
                let _ = ready.send(Ok(()));
                while !on.stop.load(Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                drop(stream);
            }
            Err(why) => {
                let _ = ready.send(Err(why));
            }
        });
        let started = answer.recv_timeout(wait).map_err(|_| "The microphone didn't answer.".to_string()).and_then(|r| r);
        let rec = Recorder { shared };
        started.map(|()| rec) // on an error `rec` is dropped here, which sets `stop`: a stream that opens late is dropped by its thread
    }

    /// 0 to 1, for the bar's wave.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Relaxed))
    }

    /// A copy of the samples from `from` on (the live words read the current piece).
    pub fn since(&self, from: usize) -> Vec<f32> {
        let pcm = self.shared.pcm.lock().unwrap_or_else(|e| e.into_inner());
        pcm[from.min(pcm.len())..].to_vec()
    }

    /// The device failed after it had started (unplugged), if it did.
    pub fn failure(&self) -> Option<String> {
        self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Stops the microphone and gives the whole recording.
    pub fn stop(self) -> Vec<f32> {
        self.shared.stop.store(true, Relaxed);
        std::mem::take(&mut *self.shared.pcm.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// However a Recorder ends (stopped, dropped by a return or a panic), the microphone is let go.
impl Drop for Recorder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}

/// What a microphone stream error means for the take: an overrun or underrun (a busy processor; a few ms lost, the stream goes on) is
/// nothing, anything else stops it with this reason.
fn stream_failure(e: &cpal::Error) -> Option<String> {
    (e.kind() != cpal::ErrorKind::Xrun).then(|| e.to_string())
}

fn open(mic: &str, shared: &Arc<Shared>) -> Result<cpal::Stream, String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = if mic == "default" {
        host.default_input_device()
    } else {
        host.input_devices().ok().and_then(|mut d| d.find(|d| d.description().is_ok_and(|n| n.name() == mic))).or_else(|| host.default_input_device())
    }
    .ok_or("No microphone was found.")?;
    let config = device.default_input_config().map_err(|e| format!("The microphone can't be used: {e}"))?;
    let (channels, rate) = (config.channels() as usize, config.sample_rate());
    let cap = (MAX_MS as usize + 5_000) * RATE / 1000;
    let mut resampler = Resampler::new(rate);
    let (on, fail) = (shared.clone(), shared.clone());
    let mut take = move |frames: &mut dyn Iterator<Item = f32>| {
        let mono: Vec<f32> = {
            let all: Vec<f32> = frames.collect();
            all.chunks(channels.max(1)).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
        };
        let mut out = vec![];
        resampler.push(&mono, &mut out);
        let mut pcm = on.pcm.lock().unwrap_or_else(|e| e.into_inner());
        if pcm.len() < cap {
            pcm.extend_from_slice(&out);
        }
        let from = pcm.len().saturating_sub(RATE / 20);
        on.level.store(level_of(&pcm[from..]).to_bits(), Relaxed);
    };
    let errors = move |e: cpal::Error| {
        if let Some(why) = stream_failure(&e) {
            *fail.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
        }
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(config.config(), move |d: &[f32], _: &_| take(&mut d.iter().copied()), errors, None),
        cpal::SampleFormat::I16 => device.build_input_stream(config.config(), move |d: &[i16], _: &_| take(&mut d.iter().map(|s| *s as f32 / 32768.0)), errors, None),
        cpal::SampleFormat::I32 => device.build_input_stream(config.config(), move |d: &[i32], _: &_| take(&mut d.iter().map(|s| *s as f32 / 2_147_483_648.0)), errors, None),
        other => return Err(format!("The microphone's sample format ({other}) isn't supported.")),
    }
    .map_err(|e| format!("The microphone can't be opened: {e}"))?;
    stream.play().map_err(|e| format!("The microphone can't be started: {e}"))?;
    Ok(stream)
}

// -------------------------------------------------------------------------------------------------------------------------------- the runtime
// What follows runs with a real window, microphone and model; it is thin on purpose (the decisions above are tested); it is checked
// by hand.

/// The key that cancels while listening: registered with Windows only then, so the writer's own Escape is never taken.
pub const ESCAPE: &str = "Escape";

/// The bar goes up first, then the microphone opens: a microphone that fails is then seen on the bar (the error comes as its event).
fn open_mic<T>(show: impl FnOnce(), start: impl FnOnce() -> Result<T, String>) -> Result<T, Event> {
    show();
    start().map_err(|why| Event::error(&why))
}

/// Why a dictation can't start at all: the speech model isn't on this computer (and isn't loaded). A plain sentence, no path.
pub fn start_refusal(dir: &std::path::Path, loaded: bool) -> Option<&'static str> {
    (!loaded && !nitpicky_engine::speech::Speech::present(dir)).then_some("The speech model isn't on this computer yet. Download it in Settings > Dictation.")
}

/// The speech model as the runtime holds it: shared with the live-pass threads.
pub type SharedSpeech = Arc<dyn Speech + Send + Sync>;

impl Speech for nitpicky_engine::speech::Speech {
    fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
        nitpicky_engine::speech::Speech::transcribe(self, pcm)
    }
}

/// The bake-off's provisional pick (Cohere Transcribe 2 Nano, Apache 2.0) until the catalog names the balanced desktop model.
pub(crate) const DEFAULT_SPEECH: &str = "cohere-nano";
const SPEECH_SLOW: &str = "The speech model didn't load. Try again, or choose another in Settings > Dictation.";
/// The longest a finished recording waits for a model that is still loading.
const LOAD_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// The model's folder: `<models>/speech/<id>`; when that isn't there and the checkout's data root is known (NITPICKY_DATA_ROOT), its data/onnx/speech/<id>.
pub fn speech_dir(models: &std::path::Path, id: &str, data_root: Option<&std::path::Path>) -> std::path::PathBuf {
    let id = if id.is_empty() { DEFAULT_SPEECH } else { id };
    let own = models.join("speech").join(id);
    match data_root.map(|r| r.join("data/onnx/speech").join(id)) {
        Some(checkout) if !own.is_dir() && checkout.is_dir() => checkout,
        _ => own,
    }
}

#[derive(Default)]
struct Control {
    finish: AtomicBool,
    cancel: Arc<AtomicBool>,
}

struct Rt {
    phase: Phase,
    control: Option<Arc<Control>>,
    /// Counts the dictations started: a worker that ends later (Escape while it wrote, then a new press) must not end the newer one.
    generation: u64,
}

/// Whether the pill shows the mic and grows for it: Dictation is on and the pill is hovered or focused, or a dictation is under way.
/// The quiet dot at rest stays a dot.
pub fn mic_wanted(dictation_on: bool, hovered: bool, phase: Phase) -> bool {
    dictation_on && (hovered || phase != Phase::Idle)
}

/// Places the pill again with its last update (main.rs sets it once the pill exists), on a thread of its own: the covers check waits on the app.
pub struct PillAgain(pub Arc<std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>>);

impl PillAgain {
    fn run(&self) {
        let again = self.0.clone();
        std::thread::spawn(move || again.get().map_or((), |f| f()));
    }
}

fn pill_again(app: &tauri::AppHandle) {
    use tauri::Manager;
    if let Some(a) = app.try_state::<PillAgain>() {
        a.run();
    }
}

/// The pill's page: the pointer or focus came onto it or left it. Off the main thread: placing the pill again waits on the app (up to 300 ms),
/// and that was the whole window's freeze on every hover.
#[tauri::command(async)]
pub fn pill_hover(app: tauri::AppHandle, hovered: bool) {
    use tauri::Manager;
    let Some(rt) = app.try_state::<Arc<Runtime>>() else { return };
    let on = app.try_state::<crate::state::App>().is_some_and(|a| a.settings().dictation.on);
    let before = rt.wants_mic(on);
    rt.set_hover(hovered);
    if rt.wants_mic(on) != before {
        pill_again(&app);
    }
}

/// The dictation in progress (at most one), the speech model once it is loaded, and the clock. Managed by Tauri as `Arc<Runtime>`.
pub struct Runtime {
    rt: Mutex<Rt>,
    speech: Mutex<Option<SharedSpeech>>,
    clock: std::time::Instant,
    /// Bumped by each start: a pending "hide the bar" of an earlier dictation sees it changed and leaves the bar alone.
    shown: std::sync::atomic::AtomicU64,
    hover: std::sync::atomic::AtomicBool,
    /// A load of the speech model is running (one at a time), and why the last one failed.
    loading: std::sync::atomic::AtomicBool,
    load_error: Mutex<Option<String>>,
    /// The same, kept until a load is tried again (`load_error` goes to the dictation that waited): Home and the troubleshooting page.
    last_error: Mutex<Option<String>>,
    /// Bumped each time the model on disk changes (`reset_speech`): a load that began before sees it changed and hands over nothing.
    epoch: std::sync::atomic::AtomicU64,
    /// What the last dictations left in their window (voice commands), and a counter for the Undo shortcut's registration.
    memory: Mutex<Memory>,
    undo_gen: std::sync::atomic::AtomicU64,
}

impl Runtime {
    pub fn new() -> Runtime {
        Runtime { rt: Mutex::new(Rt { phase: Phase::Idle, control: None, generation: 0 }), speech: Mutex::new(None), clock: std::time::Instant::now(), shown: Default::default(), hover: Default::default(), loading: Default::default(), load_error: Default::default(), last_error: Default::default(), epoch: Default::default(), memory: Default::default(), undo_gen: Default::default() }
    }

    fn memory(&self) -> Memory {
        self.memory.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_memory(&self, mem: Memory) {
        *self.memory.lock().unwrap_or_else(|e| e.into_inner()) = mem;
    }

    /// The pointer or the keyboard focus is on the pill (its page says so); false when the mic's pill is wanted for no other reason.
    pub fn set_hover(&self, hovered: bool) {
        self.hover.store(hovered, Relaxed);
    }

    /// Whether the pill takes a size with the mic (place.rs `Size::choices_with_mic`), given the Dictation setting.
    pub fn wants_mic(&self, dictation_on: bool) -> bool {
        mic_wanted(dictation_on, self.hover.load(Relaxed), self.phase())
    }

    /// The picked speech model, once it is loaded (`Speech::load` calls this when the bake-off's models are in).
    pub fn set_speech(&self, speech: Option<SharedSpeech>) {
        *self.speech.lock().unwrap_or_else(|e| e.into_inner()) = speech;
    }

    pub fn set_load_error(&self, why: String) {
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.clone());
        *self.load_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
    }

    fn forget_error(&self) {
        *self.load_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Why the last load failed, until another is tried.
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// A load may start: nothing is loaded or loading. Claims the load, and forgets the reason the last one failed (a new try has its own).
    fn begin_load(&self) -> bool {
        if self.speech().is_some() || self.loading.swap(true, Relaxed) {
            return false;
        }
        self.forget_error();
        true
    }

    /// The model is not the one on disk any more (a download finished, or it was removed): unloaded, and its last failure forgotten.
    pub fn reset_speech(&self) {
        self.epoch.fetch_add(1, Relaxed);
        self.set_speech(None);
        self.forget_error();
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Relaxed)
    }

    /// A load's end: the model (or why not) is kept unless the model on disk changed since the load began (`epoch`, a Remove or a Download in between).
    fn finish_load(&self, epoch: u64, loaded: Result<SharedSpeech, String>) {
        if self.epoch() == epoch {
            match loaded {
                Ok(m) => self.set_speech(Some(m)),
                Err(why) => self.set_load_error(why),
            }
        }
        self.loading.store(false, Relaxed);
    }

    /// Loads the chosen speech model on a thread of its own, unless it is loaded or loading (a few seconds; the recording goes on meanwhile).
    pub fn load_in_background(self: &Arc<Self>, app: &tauri::AppHandle) {
        use tauri::Manager;
        if !self.begin_load() {
            return;
        }
        let (rt, app, epoch) = (self.clone(), app.clone(), self.epoch());
        std::thread::spawn(move || {
            let settings = app.try_state::<crate::state::App>().map(|a| a.settings());
            let loaded = match settings {
                None => Err("The app is still starting.".to_string()),
                Some(s) => {
                    let root = std::env::var_os("NITPICKY_DATA_ROOT").map(std::path::PathBuf::from);
                    let dir = speech_dir(&s.model_dir, &s.dictation.model, root.as_deref());
                    // The card the Dictation switch names, once its check passed; one that fails to load falls back to the processor.
                    let device = if s.dictation_gpu.on { crate::models::dictation_device(&s, &crate::machine::cards(), &crate::gpu_check::GpuChecks::load(&crate::state::settings_dir())) } else { None };
                    nitpicky_engine::speech::Speech::load_on(&dir, 4, device).or_else(|why| match device {
                        Some(_) => nitpicky_engine::speech::Speech::load(&dir, 4),
                        None => Err(why),
                    })
                }
            };
            rt.finish_load(epoch, loaded.map(|m| Arc::new(m) as SharedSpeech));
        });
    }

    /// Whether the speech model is there, once no load is in progress.
    pub fn loaded(&self) -> Option<bool> {
        (!self.loading.load(Relaxed)).then(|| self.speech().is_some())
    }

    /// The model once it is loaded: waits up to `limit` for a load in progress; the load's reason when it failed, a plain sentence when it never came.
    pub fn wait_for_speech(&self, limit: std::time::Duration) -> Result<SharedSpeech, String> {
        let end = std::time::Instant::now() + limit;
        loop {
            if let Some(s) = self.speech() {
                return Ok(s);
            }
            if let Some(why) = self.load_error.lock().unwrap_or_else(|e| e.into_inner()).take() {
                return Err(why);
            }
            if !self.loading.load(Relaxed) || std::time::Instant::now() > end {
                return Err(SPEECH_SLOW.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    /// The words in audio of any length up to two minutes, for the extension's dictation (`/nitpicky/dictate`): 503 until a model is loaded.
    pub fn transcribe(&self, pcm: &[f32]) -> Result<String, (u16, String)> {
        let speech = self.speech().ok_or((503, "no speech model is loaded in the desktop app".to_string()))?;
        transcribe_long(pcm, |p| speech.transcribe(p)).map_err(|e| (500, e))
    }

    fn speech(&self) -> Option<SharedSpeech> {
        self.speech.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Rt> {
        self.rt.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn phase(&self) -> Phase {
        self.lock().phase
    }

    /// A key event under `trigger`: the state machine decides and Finish and Cancel tell the worker; a Start gives back the new worker's control and its number.
    fn apply(&self, event: KeyEvent, trigger: Trigger) -> Option<(Arc<Control>, u64)> {
        let mut g = self.lock();
        let (phase, action) = on_key(g.phase, event, trigger, self.now());
        g.phase = phase;
        match action {
            Action::Start => {
                let ctl = Arc::new(Control::default());
                g.control = Some(ctl.clone());
                g.generation += 1;
                return Some((ctl, g.generation));
            }
            Action::Finish => {
                if let Some(c) = &g.control {
                    c.finish.store(true, Relaxed);
                }
            }
            Action::Cancel => {
                if let Some(c) = &g.control {
                    c.cancel.store(true, Relaxed);
                }
            }
            Action::None => {}
        }
        None
    }

    /// A key event: Start spawns the worker.
    fn key(self: &Arc<Self>, app: &tauri::AppHandle, event: KeyEvent, trigger: Trigger) {
        if let Some((ctl, gen)) = self.apply(event, trigger) {
            let (rt, app) = (self.clone(), app.clone());
            std::thread::spawn(move || listen(&app, &rt, &ctl, gen));
        }
        pill_again(app);
    }

    /// The worker of dictation number `gen` is done. A worker whose dictation was ended by Escape and replaced by a newer one changes nothing.
    fn idle(&self, gen: u64) {
        let mut g = self.lock();
        if g.generation == gen {
            g.phase = Phase::Idle;
            g.control = None;
        }
    }

    /// Whether dictation number `gen` is still the current one.
    fn current(&self, gen: u64) -> bool {
        self.lock().generation == gen
    }
}

/// Puts the phase back to idle when the worker ends, however it ends (a panic included).
struct IdleGuard<'a> {
    rt: &'a Arc<Runtime>,
    gen: u64,
}

impl<'a> IdleGuard<'a> {
    fn new(rt: &'a Arc<Runtime>, gen: u64) -> IdleGuard<'a> {
        IdleGuard { rt, gen }
    }
}

impl Drop for IdleGuard<'_> {
    fn drop(&mut self) {
        self.rt.idle(self.gen);
    }
}

/// The shortcut's press, release or Escape (shortcut.rs).
pub fn key(app: &tauri::AppHandle, event: KeyEvent) {
    use tauri::Manager;
    let (Some(rt), Some(state)) = (app.try_state::<Arc<Runtime>>(), app.try_state::<crate::state::App>()) else { return };
    let trig = trigger(&state.settings().dictation);
    rt.inner().key(app, event, trig);
}

fn emit(app: &tauri::AppHandle, event: &Event) {
    use tauri::Emitter;
    let _ = app.emit("dictation", event);
}

struct WinTarget {
    app: tauri::AppHandle,
}

impl Target for WinTarget {
    fn foreground(&self) -> Option<isize> {
        nitpicky_win::dictate::foreground().map(|f| f.0)
    }

    fn app_on(&self, window: isize) -> bool {
        use tauri::Manager;
        let Some((hwnd, app)) = nitpicky_win::dictate::foreground() else { return false };
        let Some(state) = self.app.try_state::<crate::state::App>() else { return false };
        let s = state.settings();
        let policy = nitpicky_win::policy::Policy { never: s.never.clone(), builtin: true, skip_new: !s.check_new_apps, allow: s.apps_on.clone(), boxes: vec![] };
        hwnd == window && nitpicky_win::policy::allowed(&app, std::process::id(), &policy).is_ok()
    }

    fn type_text(&mut self, text: &str) -> Result<(), TypeError> {
        use nitpicky_win::apply::ApplyError;
        nitpicky_win::dictate::type_text(text).map_err(|e| if e == ApplyError::KeysDown { TypeError::KeysDown } else { TypeError::Failed(e.message()) })
    }

    // A fresh TextPattern read of the focused field (as the pill's selection read), never the checks' last one, which may not have caught up with the typing.
    fn before_caret(&self, chars: usize) -> Option<String> {
        nitpicky_win::dictate::before_caret(chars + 4)
    }

    fn delete_back(&mut self, chars: usize) -> Result<(), TypeError> {
        use nitpicky_win::apply::ApplyError;
        nitpicky_win::dictate::backspaces(chars).map_err(|e| if e == ApplyError::KeysDown { TypeError::KeysDown } else { TypeError::Failed(e.message()) })
    }

    fn copy(&mut self, text: &str) -> Result<(), String> {
        nitpicky_win::clip::set_text(text).map_err(|e| e.message())
    }

    fn wait(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// The text the writer's level asks for: clean-up B with the loaded grammar model's spelling, punctuation, capital, agreement and verb-form fixes
/// (dictation.rs's GRAMMAR_KINDS; none with "Show them as suggestions").
pub fn clean_text(app: &tauri::AppHandle, level: CleanLevel, fixes: crate::settings::Fixes, raw: &str) -> String {
    use nitpicky_engine::dictation::{clean_with, Level};
    use tauri::Manager;
    let checks = app.try_state::<crate::state::App>().and_then(|a| a.checks());
    let grammar = |t: &str| checks.as_ref().and_then(|c| c.check_text(t).ok()).unwrap_or_default();
    let dialect = app.try_state::<crate::state::App>().map(|a| a.settings().dialect).unwrap_or_else(|| "us".into());
    clean_with(raw, Level::B, if level.fixes_grammar(fixes) { Some(&grammar) } else { None }, &dialect)
}

enum Pass {
    Words { text: String, ms: u64 },
    Cut { text: String, ms: u64, advance: usize },
}

/// One live pass over the current piece, on a thread of its own so the wave keeps moving. A pause after speech ends the piece: its last read is final.
fn pass(speech: SharedSpeech, pcm: Vec<f32>, tx: std::sync::mpsc::Sender<Result<Pass, String>>) {
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let result = match nitpicky_engine::speech::live_cut(&pcm) {
            Some(r) => speech.transcribe(&pcm[r.clone()]).map(|text| Pass::Cut { text, ms: started.elapsed().as_millis() as u64, advance: r.end }),
            None => speech.transcribe(&pcm).map(|text| Pass::Words { text, ms: started.elapsed().as_millis() as u64 }),
        };
        let _ = tx.send(result);
    });
}

/// Drops Escape's registration when the dictation ends, however it ends.
struct EscapeKey(tauri::AppHandle);

impl EscapeKey {
    fn on(app: &tauri::AppHandle) -> EscapeKey {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let _ = app.global_shortcut().register(ESCAPE); // another program holding it only costs the Escape shortcut; the stop button still works
        EscapeKey(app.clone())
    }
}

impl Drop for EscapeKey {
    fn drop(&mut self) {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let _ = self.0.global_shortcut().unregister(ESCAPE);
    }
}

/// The worker for one dictation: the microphone, the live loop, then the finish. Always ends with the bar's last event and the state back to idle.
fn listen(app: &tauri::AppHandle, rt: &Arc<Runtime>, ctl: &Arc<Control>, gen: u64) {
    use tauri::Manager;
    let _idle = IdleGuard::new(rt, gen); // however this ends, a panic too, the phase goes back to idle (and the microphone, held by `run`'s Recorder, is let go)
    let Some(state) = app.try_state::<crate::state::App>() else { return };
    let d = state.settings().dictation;
    let last = run(app, rt, ctl, &d);
    if !rt.current(gen) {
        return; // Escape ended this dictation and a newer one began: the bar is the newer one's
    }
    if last.undo {
        bar::widen(app); // room for the note and its Undo
        offer_undo(app, rt);
    }
    emit(app, &last);
    rt.idle(gen);
    pill_again(app);
    bar::hide_later(app, rt, &last);
}

/// Ctrl+Shift+Z undoes the last command while its note shows (a global shortcut only for those `UNDO_MS`: at any other time it is the writer's own redo).
fn offer_undo(app: &tauri::AppHandle, rt: &Arc<Runtime>) {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let _ = app.global_shortcut().register(UNDO_KEY); // another program holding it only costs the keyboard way; the bar's button still works
    let mine = rt.undo_gen.fetch_add(1, Relaxed) + 1;
    let (app, rt) = (app.clone(), rt.clone());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(UNDO_MS));
        if rt.undo_gen.load(Relaxed) == mine {
            let _ = app.global_shortcut().unregister(UNDO_KEY);
        }
    });
}

/// The bar's Undo and Ctrl+Shift+Z: puts back what the last command changed, if the field still holds it, and says so in the bar.
pub fn undo_now(app: &tauri::AppHandle) {
    use tauri::Manager;
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let Some(rt) = app.try_state::<Arc<Runtime>>() else { return };
    let rt = rt.inner().clone();
    rt.undo_gen.fetch_add(1, Relaxed);
    let _ = app.global_shortcut().unregister(UNDO_KEY);
    let mut mem = rt.memory();
    let note = undo_with(&mut WinTarget { app: app.clone() }, &mut mem);
    rt.set_memory(mem);
    let ev = Event::note(note, false);
    rt.shown.fetch_add(1, Relaxed);
    emit(app, &ev);
    bar::hide_later(app, &rt, &ev);
}

/// `start_refusal` for the chosen model's folder.
fn model_refusal(app: &tauri::AppHandle, d: &Dictation, loaded: bool) -> Option<&'static str> {
    use tauri::Manager;
    let s = app.try_state::<crate::state::App>()?.settings();
    let root = std::env::var_os("NITPICKY_DATA_ROOT").map(std::path::PathBuf::from);
    start_refusal(&speech_dir(&s.model_dir, &d.model, root.as_deref()), loaded)
}

fn run(app: &tauri::AppHandle, rt: &Arc<Runtime>, ctl: &Arc<Control>, d: &Dictation) -> Event {
    let mut speech = rt.speech();
    // A model that isn't on this computer is said at once, not after the writer has spoken.
    if let Some(why) = model_refusal(app, d, speech.is_some()) {
        rt.shown.fetch_add(1, Relaxed);
        bar::show(app, d);
        return Event::error(why);
    }
    // Not loaded yet (the first dictation since the app started): it loads while the writer speaks, and the words wait for it.
    if speech.is_none() {
        rt.load_in_background(app);
    }
    let mut target = WinTarget { app: app.clone() };
    // The window the words go to: the one in front now, unless its app is turned off (then nothing is typed while speaking, and the text goes to the clipboard).
    let window = target.foreground().filter(|w| target.app_on(*w));
    let layout = match d.layout {
        crate::settings::EmailLayout::Always => true,
        crate::settings::EmailLayout::Off => false,
        crate::settings::EmailLayout::Auto => nitpicky_win::dictate::foreground().is_some_and(|(_, a)| nitpicky_win::dictate::is_mail_app(&a.exe)),
    };
    let mut take = Take::new(d.level, d.live, window).with_cancel(ctl.cancel.clone()).with_memory(rt.memory(), layout);
    let rec = match open_mic(|| { rt.shown.fetch_add(1, Relaxed); bar::show(app, d) }, || Recorder::start(&d.mic)) {
        Ok(r) => r,
        Err(event) => return event,
    };
    let escape = EscapeKey::on(app);
    let (tx, rx) = std::sync::mpsc::channel();
    let (mut busy, mut piece_start, mut words) = (false, 0usize, take.words(&Default::default()));
    let begun = rt.now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (p, a) = tick(rt.phase(), rt.now());
        if a == Action::Finish {
            rt.lock().phase = p;
            break;
        }
        if ctl.cancel.load(Relaxed) {
            drop(escape);
            rec.stop();
            return take.cancel(&mut target);
        }
        if ctl.finish.load(Relaxed) {
            break;
        }
        if let Some(why) = rec.failure() {
            rec.stop();
            return Event::error(&format!("The microphone stopped: {why}"));
        }
        while let Ok(got) = rx.try_recv() {
            busy = false;
            match got {
                Ok(Pass::Words { text, ms }) => words = take.pass(&mut target, &text, ms),
                Ok(Pass::Cut { text, ms, advance }) => {
                    words = take.cut(&mut target, &text, ms);
                    piece_start += advance;
                }
                Err(_) => {} // a failed pass only skips this update; the finish tells the writer if the model is broken
            }
        }
        speech = speech.or_else(|| rt.speech());
        if let (Some(model), false, false) = (&speech, busy, take.live_ended()) {
            let piece = rec.since(piece_start);
            if piece.len() >= RATE / 2 && has_speech(&piece) {
                busy = true;
                pass(model.clone(), piece, tx.clone());
            }
        }
        emit(app, &Event::listening(rec.level(), (rt.now() - begun) as f32 / 1000.0, words.clone()));
    }
    drop(escape);
    let audio = rec.stop();
    if busy {
        let _ = rx.recv_timeout(std::time::Duration::from_millis(SLOW_PASS_MS + 1000)); // the pass in flight finishes first: the model is used by one thing at a time
    }
    let speech = match speech.or_else(|| rt.speech()) {
        Some(s) => s,
        None => {
            emit(app, &Event::writing());
            match rt.wait_for_speech(LOAD_WAIT) {
                Ok(s) => s,
                Err(why) => return Event::error(&why),
            }
        }
    };
    let last = take.finish(&*speech, &mut target, &mut |e| emit(app, &e), &audio, &|raw| clean_text(app, d.level, d.fixes, raw));
    rt.set_memory(take.memory().clone());
    last
}

/// The floating bar: its window (dictation.html, made at start like the pill's), where it goes, and when it goes away.
mod bar {
    use super::*;
    use nitpicky_win::field::Rect;
    use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize};

    /// CSS size at 100 % scale: wide for the live words in the bar, compact otherwise.
    pub fn css(d: &Dictation) -> (f64, f64) {
        if d.live == LiveWords::Bar { (420.0, 92.0) } else { (236.0, 52.0) }
    }

    /// Above the pill when it is up, else at the bottom centre of the writer's screen; never on top of the pill.
    pub fn spot(pill: Option<Rect>, window: Rect, size: (i32, i32), scale_gap: i32, work: Rect) -> PhysicalPosition<i32> {
        let at = match pill {
            Some(p) => {
                let x = p.left + p.width / 2 - size.0 / 2;
                let above = p.top - size.1 - scale_gap;
                PhysicalPosition::new(x, if above >= work.top { above } else { p.top + p.height + scale_gap })
            }
            None => {
                let _ = window;
                PhysicalPosition::new(work.left + (work.width - size.0) / 2, work.top + work.height - size.1 - scale_gap * 3)
            }
        };
        crate::place::clamp_to(at, size, work)
    }

    pub fn show(app: &tauri::AppHandle, d: &Dictation) {
        let Some(win) = app.get_webview_window("dictation") else { return };
        let _ = app.emit("dictation-open", serde_json::json!({ "live": if d.live == LiveWords::Bar { "bar" } else { "type" } }));
        let pill = app.get_webview_window("pill").filter(|p| p.is_visible().unwrap_or(false) || visible(p));
        let pill_rect = pill.and_then(|p| Some(Rect { left: p.outer_position().ok()?.x, top: p.outer_position().ok()?.y, width: p.outer_size().ok()?.width as i32, height: p.outer_size().ok()?.height as i32 }));
        let window = nitpicky_win::dictate::foreground().and_then(|(h, _)| window_rect(h)).unwrap_or(Rect { left: 0, top: 0, width: 1280, height: 720 });
        let Some((work, scale)) = crate::place::work_area_for(pill_rect.unwrap_or(window)) else { return };
        let (w, h) = css(d);
        let size = ((w * scale).round() as i32, (h * scale).round() as i32);
        let at = spot(pill_rect, window, size, (10.0 * scale).round() as i32, work);
        // As the pill: onto a monitor at another scale tao rescales the window, so size it after the move, then move again.
        let _ = win.set_position(at);
        let _ = win.set_size(PhysicalSize::new(size.0 as u32, size.1 as u32));
        let _ = crate::windows::place(&win, at);
    }

    /// A command's note and its Undo need about 340 px: a bar narrower than that grows to it around its middle.
    pub fn widen(app: &tauri::AppHandle) {
        let Some(win) = app.get_webview_window("dictation") else { return };
        let (Ok(at), Ok(size), Ok(scale)) = (win.outer_position(), win.outer_size(), win.scale_factor()) else { return };
        let want = (340.0 * scale).round() as u32;
        if size.width >= want {
            return;
        }
        let _ = win.set_size(PhysicalSize::new(want, size.height));
        let _ = win.set_position(PhysicalPosition::new(at.x - ((want - size.width) / 2) as i32, at.y));
    }

    /// The floating windows are shown through ShowWindow, never tao's visible flag (windows.rs), so ask Windows.
    fn visible(win: &tauri::WebviewWindow) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        win.hwnd().is_ok_and(|h| unsafe { IsWindowVisible(HWND(h.0)) }.as_bool())
    }

    fn window_rect(hwnd: isize) -> Option<Rect> {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
        let mut r = RECT::default();
        unsafe { GetWindowRect(HWND(hwnd as _), &mut r) }.ok()?;
        Some(Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
    }

    /// The bar goes after its page has shown the last state: at once (after the fade) for "done", after the sentence has been read for the others.
    pub fn hide_later(app: &tauri::AppHandle, rt: &Arc<Runtime>, last: &Event) {
        let wait = if last.state == "done" && last.message.is_none() { 500 } else if last.undo { UNDO_MS + 300 } else { 3000 };
        let (app, rt, mark) = (app.clone(), rt.clone(), rt.shown.load(Relaxed));
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(wait));
            if rt.shown.load(Relaxed) == mark {
                if let Some(win) = app.get_webview_window("dictation") {
                    let _ = crate::windows::hide(&win);
                }
            }
        });
    }
}

/// The pill's mic and Settings' "Try it": start, or stop (finish) the dictation in progress, whatever the shortcut's mode is. Off the main thread
/// (as the next two): each places the pill again, which waits on the app.
#[tauri::command(async)]
pub fn dictate_toggle(app: tauri::AppHandle) {
    use tauri::Manager;
    if let Some(rt) = app.try_state::<Arc<Runtime>>() {
        rt.inner().key(&app, KeyEvent::Pressed, Trigger::Toggle);
    }
}

/// The bar's stop button: the same as the second press. The writing begins.
#[tauri::command(async)]
pub fn dictate_stop(app: tauri::AppHandle) {
    use tauri::Manager;
    if let Some(rt) = app.try_state::<Arc<Runtime>>() {
        if matches!(rt.phase(), Phase::Listening { .. }) {
            rt.inner().key(&app, KeyEvent::Pressed, Trigger::Toggle);
        }
    }
}

/// The bar's Undo button (and Ctrl+Shift+Z): the last voice command's change is put back.
#[tauri::command(async)]
pub fn dictate_undo(app: tauri::AppHandle) {
    undo_now(&app);
}

/// The bar's cancel (and Escape): nothing is typed.
#[tauri::command(async)]
pub fn dictate_cancel(app: tauri::AppHandle) {
    key(&app, KeyEvent::Escape);
}

/// The models folder the speech models live under (`<models>/speech/<id>`): the writer's chosen one, or the default before the app is ready.
fn models_dir(app: &tauri::AppHandle) -> std::path::PathBuf {
    use tauri::Manager;
    app.try_state::<crate::state::App>().map(|a| a.settings().model_dir).unwrap_or_else(|| crate::settings::Settings::default().model_dir)
}

/// The speech models Settings lists (id, name, role, downloadMb, werClean in percent, secondsPer10s, installed ...): the catalog the extension shares.
#[tauri::command(async)]
pub fn dictation_models(app: tauri::AppHandle) -> Vec<serde_json::Value> {
    crate::speech_models::listing(&models_dir(&app))
}

/// Download a catalog model into the models folder (checked against the catalog's checksums). The page hears `dictation-download` with
/// `{ id, percent }` while it runs.
#[tauri::command(async)]
pub fn dictation_model_get(id: String, app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let entry = crate::speech_models::find(&id).ok_or("That isn't one of the speech models.")?;
    let total = (entry.download_mb * 1_000_000.0).max(1.0);
    // Bytes of the files done, the file being fetched and its bytes so far, and when the page was last told.
    let (mut finished, mut current, mut seen, mut last) = (0u64, String::new(), 0u64, std::time::Instant::now() - std::time::Duration::from_secs(1));
    let tell = |percent: u32| {
        use tauri::Emitter;
        let _ = app.emit("dictation-download", serde_json::json!({ "id": id, "percent": percent }));
    };
    tell(0);
    let result = crate::speech_models::download(&models_dir(&app), &entry, &mut |file, bytes| {
        if current != file {
            finished += seen;
            current = file.to_string();
        }
        seen = bytes;
        if last.elapsed() >= std::time::Duration::from_millis(250) {
            last = std::time::Instant::now();
            tell(((finished + bytes) as f64 / total * 100.0).min(99.0) as u32);
        }
    });
    tell(100);
    if result.is_ok() {
        // The model on disk is new: unload what was loaded, and load this one if it is the writer's choice and Dictation is on.
        if let Some(rt) = app.try_state::<Arc<Runtime>>() {
            rt.reset_speech();
            let wanted = app.try_state::<crate::state::App>().is_some_and(|a| { let s = a.settings(); s.dictation.on && (s.dictation.model == id || (s.dictation.model.is_empty() && id == DEFAULT_SPEECH)) });
            if wanted {
                rt.inner().load_in_background(&app);
            }
        }
    }
    result
}

/// Cancel the model download in progress (Settings > Dictation).
#[tauri::command]
pub fn dictation_model_cancel() {
    crate::speech_models::CANCEL.store(true, Relaxed);
}

/// Remove a downloaded model from the models folder.
#[tauri::command(async)]
pub fn dictation_model_remove(id: String, app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    // Unload first: a model that is in memory holds its files open, and one that is gone must not stay loaded.
    if let Some(rt) = app.try_state::<Arc<Runtime>>() {
        rt.reset_speech();
    }
    crate::speech_models::remove(&models_dir(&app), &id)
}

/// The microphones for Settings' dropdown, "Default" not among them.
#[tauri::command(async)]
pub fn dictation_devices() -> Vec<String> {
    input_devices()
}

/// Whether the audio holds speech at all (the same energy test that cuts the pieces).
pub fn has_speech(pcm: &[f32]) -> bool {
    !pieces(pcm).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::time::Duration;

    const A: Trigger = Trigger::Hold;
    const T: Trigger = Trigger::Toggle;

    /// An overrun or underrun is a glitch the stream goes on through (a few ms lost; a busy processor causes it): it must not end the take.
    /// A microphone that is unplugged or fails is a failure.
    #[test]
    fn a_buffer_overrun_does_not_stop_the_microphone() {
        assert_eq!(stream_failure(&cpal::ErrorKind::Xrun.into()), None);
        assert!(stream_failure(&cpal::ErrorKind::DeviceNotAvailable.into()).is_some());
        assert!(stream_failure(&cpal::ErrorKind::BackendError.into()).is_some());
    }

    /// The speech model's folder: the chosen id (the bake-off's provisional pick while none is chosen) under the models folder; in a checkout (NITPICKY_DATA_ROOT),
    /// data/onnx/speech/<id> when the models folder has none.
    #[test]
    fn the_speech_model_is_found_in_the_models_folder_or_the_checkouts_data() {
        let dir = std::env::temp_dir().join(format!("nitpicky-speech-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (models, data) = (dir.join("models"), dir.join("data"));
        assert_eq!(speech_dir(&models, "", None), models.join("speech").join("cohere-nano"), "no choice: the provisional pick");
        assert_eq!(speech_dir(&models, "parakeet-tdt-v3", None), models.join("speech").join("parakeet-tdt-v3"));
        std::fs::create_dir_all(data.join("data/onnx/speech/cohere-nano")).unwrap();
        assert_eq!(speech_dir(&models, "", Some(&data)), data.join("data/onnx/speech/cohere-nano"), "not installed: the checkout's");
        std::fs::create_dir_all(models.join("speech/cohere-nano")).unwrap();
        assert_eq!(speech_dir(&models, "", Some(&data)), models.join("speech/cohere-nano"), "installed: it wins");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dictation that starts before the model has loaded records meanwhile and waits for it at the end: it gets the model when it arrives, the load's
    /// reason when it failed, and says so when it never comes.
    #[test]
    fn a_take_waits_for_the_model_that_is_loading() {
        let rt = Arc::new(Runtime::new());
        assert_eq!(rt.wait_for_speech(Duration::from_millis(30)).err().as_deref(), Some(SPEECH_SLOW), "nothing loading");
        let (loader, said) = (rt.clone(), std::sync::mpsc::channel::<()>());
        let late = std::thread::spawn(move || {
            said.1.recv().unwrap();
            loader.set_speech(Some(Arc::new(|_: &[f32]| Ok("hello".to_string()))));
        });
        let sender = said.0;
        rt.loading.store(true, Relaxed);
        let waiter = { let rt = rt.clone(); std::thread::spawn(move || rt.wait_for_speech(Duration::from_secs(5)).map(|s| s.transcribe(&[0.0]))) };
        sender.send(()).unwrap();
        assert_eq!(waiter.join().unwrap().unwrap().unwrap(), "hello");
        late.join().unwrap();
        // a failed load: its reason, at once
        let failed = Runtime::new();
        failed.set_load_error("encoder.int8.onnx: not found".into());
        assert_eq!(failed.wait_for_speech(Duration::from_secs(5)).err().as_deref(), Some("encoder.int8.onnx: not found"));
        // and the stand-in is what `Runtime::transcribe` (the extension's route) uses too
        assert_eq!(rt.transcribe(&tone(2.0)), Ok("hello".to_string()));
    }

    /// The pill's mic: only with Dictation on; then while the pill is hovered or focused, and for the whole dictation (listening and writing).
    #[test]
    fn the_pill_shows_the_mic_while_hovered_or_dictating_and_only_with_dictation_on() {
        let listening = Phase::Listening { since: 0 };
        for (on, hovered, phase, want) in [
            (true, false, Phase::Idle, false), // the quiet dot stays a dot
            (true, true, Phase::Idle, true),
            (true, false, listening, true),
            (true, false, Phase::Writing, true),
            (false, true, Phase::Idle, false),
            (false, false, listening, false),
        ] {
            assert_eq!(mic_wanted(on, hovered, phase), want, "on {on}, hovered {hovered}, {phase:?}");
        }
        let rt = Runtime::new();
        assert!(!rt.wants_mic(true));
        rt.set_hover(true);
        assert!(rt.wants_mic(true) && !rt.wants_mic(false));
        rt.set_hover(false);
        assert!(!rt.wants_mic(true));
    }

    #[test]
    fn hold_mode_starts_on_press_and_finishes_on_release() {
        let (p, a) = on_key(Phase::Idle, KeyEvent::Pressed, A, 10);
        assert_eq!((p, a), (Phase::Listening { since: 10 }, Action::Start));
        assert_eq!(on_key(p, KeyEvent::Pressed, A, 20), (p, Action::None), "key repeat does nothing");
        assert_eq!(on_key(p, KeyEvent::Released, A, 900), (Phase::Writing, Action::Finish));
        assert_eq!(on_key(Phase::Idle, KeyEvent::Released, A, 0), (Phase::Idle, Action::None), "a release alone does nothing");
        assert_eq!(on_key(Phase::Writing, KeyEvent::Pressed, A, 0), (Phase::Writing, Action::None), "busy writing");
    }

    #[test]
    fn toggle_mode_starts_and_finishes_on_presses() {
        let (p, a) = on_key(Phase::Idle, KeyEvent::Pressed, T, 5);
        assert_eq!((p, a), (Phase::Listening { since: 5 }, Action::Start));
        assert_eq!(on_key(p, KeyEvent::Released, T, 6), (p, Action::None), "the release does nothing");
        assert_eq!(on_key(p, KeyEvent::Pressed, T, 3000), (Phase::Writing, Action::Finish));
    }

    #[test]
    fn escape_cancels_and_types_nothing() {
        let (p, _) = on_key(Phase::Idle, KeyEvent::Pressed, A, 0);
        assert_eq!(on_key(p, KeyEvent::Escape, A, 1), (Phase::Idle, Action::Cancel));
        assert_eq!(on_key(Phase::Writing, KeyEvent::Escape, A, 1), (Phase::Idle, Action::Cancel));
        assert_eq!(on_key(Phase::Idle, KeyEvent::Escape, A, 1), (Phase::Idle, Action::None), "Escape is the writer's own when nothing is going on");
        // cancelling a take (bar mode) touches neither the field nor the clipboard
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        assert_eq!(take.cancel(&mut w), Event::done(None));
        assert!(w.log.is_empty() && w.copied.is_empty());
    }

    #[test]
    fn two_minutes_stops_by_itself() {
        let p = Phase::Listening { since: 1_000 };
        assert_eq!(tick(p, 1_000 + MAX_MS - 1), (p, Action::None));
        assert_eq!(tick(p, 1_000 + MAX_MS), (Phase::Writing, Action::Finish));
        assert_eq!(tick(Phase::Idle, 10 * MAX_MS), (Phase::Idle, Action::None));
        assert_eq!(tick(Phase::Writing, 10 * MAX_MS), (Phase::Writing, Action::None));
    }

    #[test]
    fn type_mode_uses_press_to_start_and_stop() {
        let mut d = Dictation::default();
        assert_eq!(trigger(&d), Trigger::Hold);
        d.mode = Trigger::Toggle;
        assert_eq!(trigger(&d), Trigger::Toggle);
        d.mode = Trigger::Hold;
        d.live = LiveWords::Type;
        assert_eq!(trigger(&d), Trigger::Toggle, "typed letters with Ctrl and Shift held would be shortcuts");
    }

    // ------------------------------------------------------------------------------------------------------------------------ stand-ins

    /// The writer's window: a field with a caret at its end.
    struct Fake {
        window: Option<isize>,
        off: bool,
        field: String,
        /// Where the caret is in `field` (characters); None: at the end. `selected`: text is selected there. `unreadable`: the field can't be read.
        caret: Option<usize>,
        selected: bool,
        unreadable: bool,
        keys_down: usize,
        fail_typing: bool,
        log: Vec<String>,
        copied: Vec<String>,
        waits: RefCell<usize>,
        /// Windows 11 Notepad handles a batch of keys late: this many reads after a Backspace batch still see the field as it was.
        late: RefCell<usize>,
        stale: Option<String>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake { window: Some(1), off: false, field: String::new(), caret: None, selected: false, unreadable: false, keys_down: 0, fail_typing: false, log: vec![], copied: vec![], waits: RefCell::new(0), late: RefCell::new(0), stale: None }
        }
    }

    impl Target for Fake {
        fn foreground(&self) -> Option<isize> {
            self.window
        }
        fn app_on(&self, _: isize) -> bool {
            !self.off
        }
        fn type_text(&mut self, text: &str) -> Result<(), TypeError> {
            if self.keys_down > 0 {
                self.keys_down -= 1;
                return Err(TypeError::KeysDown);
            }
            if self.fail_typing {
                return Err(TypeError::Failed("blocked".into()));
            }
            self.log.push(format!("type {text:?}"));
            self.field.push_str(text);
            Ok(())
        }
        fn before_caret(&self, chars: usize) -> Option<String> {
            if self.selected || self.unreadable {
                return None;
            }
            let field = match (&self.stale, *self.late.borrow()) {
                (Some(old), n) if n > 0 => old.clone(),
                _ => self.field.clone(),
            };
            if self.stale.is_some() && *self.late.borrow() > 0 {
                *self.late.borrow_mut() -= 1;
            }
            let all: Vec<char> = field.chars().collect();
            let caret = self.caret.unwrap_or(all.len()).min(all.len());
            Some(all[caret.saturating_sub(chars)..caret].iter().collect())
        }
        fn delete_back(&mut self, chars: usize) -> Result<(), TypeError> {
            self.log.push(format!("back {chars}"));
            self.stale = Some(self.field.clone());
            let mut all: Vec<char> = self.field.chars().collect();
            let caret = self.caret.unwrap_or(all.len()).min(all.len());
            all.drain(caret.saturating_sub(chars)..caret);
            self.field = all.into_iter().collect();
            Ok(())
        }
        fn copy(&mut self, text: &str) -> Result<(), String> {
            self.copied.push(text.into());
            Ok(())
        }
        fn wait(&self, _: u64) {
            *self.waits.borrow_mut() += 1;
        }
    }

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| 0.3 * (i as f32 * 0.09).sin()).collect()
    }

    fn say(text: &'static str) -> impl Fn(&[f32]) -> Result<String, String> {
        move |_| Ok(text.to_string())
    }

    fn run(take: &mut Take, speech: &dyn Speech, w: &mut Fake, clean: &dyn Fn(&str) -> String) -> (Event, Vec<Event>) {
        let mut seen = vec![];
        let last = take.finish(speech, w, &mut |e| seen.push(e), &tone(2.0), clean);
        (last, seen)
    }

    fn b(raw: &str) -> String {
        nitpicky_engine::dictation::clean(raw, nitpicky_engine::dictation::Level::B, None)
    }

    // ---------------------------------------------------------------------------------------------------------------------- finishing

    #[test]
    fn bar_mode_types_the_cleaned_text_on_release() {
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        let (last, seen) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!((last, seen), (Event::done(None), vec![Event::writing()]));
        assert_eq!(w.field, "Meet at six");
        assert!(w.copied.is_empty(), "the clipboard is not touched");
    }

    #[test]
    fn level_a_types_exactly_what_was_said() {
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::A, LiveWords::Bar, Some(1));
        run(&mut take, &say("um so I I think"), &mut w, &b);
        assert_eq!(w.field, "um so I I think");
    }

    #[test]
    fn silence_types_nothing() {
        for speech in [&say("") as &dyn Speech, &say("   ")] {
            let mut w = Fake::new();
            let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
            let (last, _) = run(&mut take, speech, &mut w, &b);
            assert_eq!(last, Event::nothing());
            assert!(w.log.is_empty() && w.copied.is_empty(), "nothing typed, nothing copied, no empty string sent");
        }
        // quiet audio never reaches the model at all
        let called = RefCell::new(0);
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        let last = take.finish(&|_: &[f32]| { *called.borrow_mut() += 1; Ok("hi".to_string()) }, &mut w, &mut |_| {}, &vec![0.0; 32_000], &b);
        assert_eq!((last, *called.borrow()), (Event::nothing(), 0));
        assert!(!has_speech(&vec![0.0; 16_000]) && has_speech(&tone(1.0)));
    }

    #[test]
    fn focus_changed_during_transcription_goes_to_the_clipboard() {
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        let moved = |_: &[f32]| Ok("hello there".to_string());
        w.window = Some(2); // the writer switched windows while the text was being made
        let (last, _) = run(&mut take, &moved, &mut w, &b);
        assert_eq!(last, Event::copied());
        assert_eq!(w.copied, ["hello there"]);
        assert!(w.log.is_empty(), "never typed into the new window");
        // no window known at the start: also the clipboard
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, None);
        assert_eq!(run(&mut take, &moved, &mut Fake::new(), &b).0, Event::copied());
    }

    #[test]
    fn a_turned_off_app_gets_the_clipboard() {
        let mut w = Fake::new();
        w.off = true;
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        assert_eq!(run(&mut take, &say("hello there"), &mut w, &b).0, Event::copied());
        assert_eq!((w.copied.as_slice(), w.log.len()), (&["hello there".to_string()][..], 0));
    }

    #[test]
    fn typing_waits_for_the_keys_to_come_up_and_a_blocked_one_copies() {
        let mut w = Fake::new();
        w.keys_down = 3; // Ctrl and Shift of the shortcut are still down
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        assert_eq!(run(&mut take, &say("hello there"), &mut w, &b).0, Event::done(None));
        assert_eq!((w.field.as_str(), *w.waits.borrow()), ("hello there", 3));
        let mut w = Fake::new();
        w.fail_typing = true;
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        assert_eq!(run(&mut take, &say("hello there"), &mut w, &b).0, Event::copied());
        let mut w = Fake::new();
        w.keys_down = 1000; // never up
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        assert_eq!(run(&mut take, &say("hello there"), &mut w, &b).0, Event::copied());
    }

    #[test]
    fn a_model_that_fails_says_so_and_types_nothing() {
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1));
        let last = take.finish(&|_: &[f32]| Err("out of memory".to_string()), &mut w, &mut |_| {}, &tone(2.0), &b);
        assert_eq!(last, Event::error("Dictation failed: out of memory"));
        assert!(w.log.is_empty() && w.copied.is_empty());
    }

    // ---------------------------------------------------------------------------------------------------------------------- live words

    fn typing_take() -> Take {
        Take::new(CleanLevel::B, LiveWords::Type, Some(1))
    }

    #[test]
    fn live_type_mode_types_only_settled_words() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        // one pass: nothing is settled yet
        assert_eq!(take.pass(&mut w, "um so I think", 400), Some((String::new(), "um so I think".into())));
        assert!(w.log.is_empty());
        // a second pass agrees on the first words: they are typed, minus the filler; the guess is not
        take.pass(&mut w, "um so I think we should", 400);
        assert_eq!(w.field, "so I think");
        take.pass(&mut w, "um so I think we should go", 400);
        assert_eq!(w.field, "so I think we should");
        // the settled text only ever grows: a wobbling pass types nothing and takes nothing back
        take.pass(&mut w, "so I thing", 400);
        assert_eq!(w.field, "so I think we should");
        // bar mode types nothing while speaking
        let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::B, LiveWords::Bar, Some(1)));
        take.pass(&mut w, "hello there", 400);
        take.pass(&mut w, "hello there you", 400);
        assert!(w.log.is_empty());
    }

    #[test]
    fn live_type_mode_replaces_the_span_on_release() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.field = "Dear Sam, ".into();
        take.pass(&mut w, "um meet at five I", 400);
        take.pass(&mut w, "um meet at five I mean six", 400);
        assert_eq!(w.field, "Dear Sam, meet at five I");
        let (last, _) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!(last, Event::done(None));
        assert_eq!(w.field, "Dear Sam, Meet at six", "the typed span was replaced by the cleaned text, the writer's own words before it stay");
        assert_eq!(w.log.last().unwrap(), "type \"Meet at six\"");
    }

    /// On stop the live words were deleted and a "v" came instead of the clean text. The paste's Ctrl+V went out while
    /// Notepad was still working through the Backspaces, so it saw the V after Ctrl was up. The text now goes in only once the field shows them gone.
    #[test]
    fn the_clean_text_waits_until_the_typed_words_are_seen_gone() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.field = "Dear Sam, ".into();
        take.pass(&mut w, "um meet at five I", 400);
        take.pass(&mut w, "um meet at five I mean six", 400);
        *w.late.borrow_mut() = 3;
        let (last, _) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!((last, w.field.as_str()), (Event::done(None), "Dear Sam, Meet at six"));
        assert_eq!(*w.late.borrow(), 0, "it read the field until the Backspaces showed");

        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "um meet at five I", 400);
        take.pass(&mut w, "um meet at five I mean six", 400);
        *w.late.borrow_mut() = 10_000; // the field never shows them gone
        let (last, _) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!(last, Event::done(Some(MSG_KEPT_COPIED)));
        assert!(!w.log.last().unwrap().starts_with("type"), "nothing typed after the Backspaces: {:?}", w.log);
        assert_eq!(w.copied, ["Meet at six"], "the clean text is on the clipboard");
    }

    #[test]
    fn live_type_mode_adds_only_the_missing_words_when_the_typed_ones_are_right() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "so I think", 400);
        take.pass(&mut w, "so I think we", 400);
        assert_eq!(w.field, "so I think");
        let (last, _) = run(&mut take, &say("so I think we should go"), &mut w, &|raw: &str| raw.to_string());
        assert_eq!((last, w.field.as_str()), (Event::done(None), "so I think we should go"));
        assert!(w.log.iter().all(|l| !l.starts_with("back")), "nothing was deleted");
    }

    #[test]
    fn live_type_mode_keeps_text_when_the_field_changed() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "um meet at five I", 400);
        take.pass(&mut w, "um meet at five I mean six", 400);
        w.field = "something else the writer typed".into(); // the dictated text is no longer at the caret
        let before = w.log.len();
        let (last, _) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!(last, Event::done(Some(MSG_KEPT_COPIED)));
        assert_eq!((w.field.as_str(), w.log.len()), ("something else the writer typed", before), "nothing deleted, nothing typed");
        assert_eq!(w.copied, ["Meet at six"], "the cleaned text is on the clipboard: the words not yet typed are not lost");
    }

    /// Live typing goes only where `window_ok` says: a turned-off app gets nothing typed while speaking, and the text goes to the clipboard.
    #[test]
    fn live_typing_never_goes_into_a_turned_off_app() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.off = true;
        take.pass(&mut w, "hello there my", 400);
        take.pass(&mut w, "hello there my friend", 400);
        assert!(w.log.is_empty(), "nothing typed into an app the writer turned off: {:?}", w.log);
        let (last, _) = run(&mut take, &say("hello there my friend"), &mut w, &b);
        assert_eq!((last, w.copied.as_slice()), (Event::copied(), &["hello there my friend".to_string()][..]));
        assert!(w.log.is_empty());
    }

    /// Text with no letter or digit after the clean-up ("Hmm." gives ".") is nothing, not a typed full stop.
    #[test]
    fn text_without_letters_or_digits_counts_as_nothing() {
        for said in ["Hmm.", "um.", "uh, um,", "..."] {
            let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::B, LiveWords::Bar, Some(1)));
            let (last, _) = run(&mut take, &say(said), &mut w, &b);
            assert_eq!(last, Event::nothing(), "{said:?}");
            assert!(w.log.is_empty() && w.copied.is_empty(), "{said:?}: {:?}", w.log);
        }
        let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::B, LiveWords::Bar, Some(1)));
        assert_eq!(run(&mut take, &say("42."), &mut w, &b).0, Event::done(None), "a number is text");
    }

    #[test]
    fn live_type_mode_stops_when_focus_moves() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "meet at five", 400);
        take.pass(&mut w, "meet at five today we", 400);
        assert_eq!(w.field, "meet at five");
        w.window = Some(9); // the writer clicked into another window
        take.pass(&mut w, "meet at five today we go", 400);
        take.pass(&mut w, "meet at five today we go home", 400);
        assert_eq!(w.field, "meet at five", "no live typing into the new window");
        let (last, _) = run(&mut take, &say("meet at five today we go home"), &mut w, &|raw: &str| raw.to_string());
        assert_eq!(last, Event::copied());
        assert_eq!(w.copied, ["today we go home"], "the rest goes to the clipboard");
        assert_eq!(w.field, "meet at five");
    }

    #[test]
    fn slow_pass_ends_live_words() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        assert!(take.pass(&mut w, "hello there", 400).is_some());
        assert_eq!(take.pass(&mut w, "hello there you", SLOW_PASS_MS + 1), None, "over 3 s: the live words end");
        assert!(take.live_ended());
        assert_eq!(take.pass(&mut w, "hello there you all", 100), None, "and stay ended for this dictation");
        assert!(w.log.is_empty(), "type mode then types nothing until release");
        let (last, _) = run(&mut take, &say("hello there you all"), &mut w, &b);
        assert_eq!((last, w.field.as_str()), (Event::done(None), "hello there you all"));
        // exactly 3 s is not slow
        let mut take = typing_take();
        assert!(take.pass(&mut Fake::new(), "hi", SLOW_PASS_MS).is_some());
    }

    #[test]
    fn escape_in_type_mode_removes_what_it_typed() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.field = "Hi. ".into();
        take.pass(&mut w, "hello there my", 400);
        take.pass(&mut w, "hello there my friend", 400);
        assert_eq!(w.field, "Hi. hello there my");
        assert_eq!(take.cancel(&mut w), Event::done(None));
        assert_eq!(w.field, "Hi. ", "gone through the same checked path");
        // the field changed meanwhile: it stays, and the bar says so
        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "hello there my", 400);
        take.pass(&mut w, "hello there my friend", 400);
        w.field.push_str(" and more");
        assert_eq!(take.cancel(&mut w), Event::done(Some(MSG_KEPT)));
        assert_eq!(w.field, "hello there my and more");
    }

    #[test]
    fn level_a_live_typing_types_the_raw_words_and_replaces_nothing() {
        let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::A, LiveWords::Type, Some(1)));
        take.pass(&mut w, "um so I I", 400);
        take.pass(&mut w, "um so I I think", 400);
        assert_eq!(w.field, "um so I I");
        let (last, _) = run(&mut take, &say("um so I I think"), &mut w, &b);
        assert_eq!((last, w.field.as_str()), (Event::done(None), "um so I I think"));
    }

    #[test]
    fn a_pause_cut_settles_the_piece_and_types_its_words() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        take.pass(&mut w, "good morning every", 300);
        take.cut(&mut w, "good morning everyone", 300);
        assert_eq!(w.field, "good morning everyone");
        take.pass(&mut w, "today", 300);
        take.pass(&mut w, "today we", 300);
        assert_eq!(w.field, "good morning everyone today");
    }

    #[test]
    fn typing_blocked_by_held_keys_is_tried_again_by_the_next_pass() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.keys_down = 1;
        take.pass(&mut w, "hello there", 300);
        take.pass(&mut w, "hello there you", 300); // settled "hello": blocked
        assert_eq!(w.field, "");
        take.pass(&mut w, "hello there you all", 300);
        assert_eq!(w.field, "hello there you");
    }


    /// The checked removal and the append read the field fresh: a caret that moved, a selection, or a field that can't be read fails the check,
    /// and nothing is typed or deleted.
    #[test]
    fn the_checks_read_the_caret_and_the_selection_fresh() {
        type Tweak = fn(&mut Fake);
        let tweaks: [(&str, Tweak); 3] = [("caret moved into the span", |w| w.caret = Some(5)), ("a selection", |w| w.selected = true), ("unreadable", |w| w.unreadable = true)];
        // a replacement ("Hello there, my friend" is not what was typed) and an append ("hello there my dear friend" continues it)
        for (name, tweak) in tweaks {
            for said in ["Hello there, my friend", "hello there my dear friend"] {
                let (mut w, mut take) = (Fake::new(), typing_take());
                take.pass(&mut w, "hello there my", 400);
                take.pass(&mut w, "hello there my friend", 400);
                assert_eq!(w.field, "hello there my");
                tweak(&mut w);
                let before = w.log.len();
                let (last, _) = run(&mut take, &say(said), &mut w, &|r: &str| r.to_string());
                assert_eq!(last, Event::done(Some(MSG_KEPT_COPIED)), "{name}, {said}");
                assert_eq!((w.log.len(), w.copied.as_slice()), (before, &[said.to_string()][..]), "{name}, {said}: nothing typed or deleted");
            }
            // Escape: the same check
            let (mut w, mut take) = (Fake::new(), typing_take());
            take.pass(&mut w, "hello there my", 400);
            take.pass(&mut w, "hello there my friend", 400);
            tweak(&mut w);
            let before = w.log.len();
            assert_eq!(take.cancel(&mut w), Event::done(Some(MSG_KEPT)), "{name}");
            assert_eq!(w.log.len(), before);
        }
    }

    /// The dictated text is spaced from what is already there, as the extension's `spaced` does.
    #[test]
    fn dictated_text_is_spaced_from_the_text_before_it() {
        for (field, said, want) in [("Dear Sam,", "hello", "Dear Sam, hello"), ("Dear Sam, ", "hello", "Dear Sam, hello"), ("", "hello", "hello"), ("(", "hello", "(hello"),
                                    ("Hi", ", there", "Hi, there"), ("line one\n", "hello", "line one\nhello"), ("He said \u{201c}", "hello", "He said \u{201c}hello")] {
            let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::B, LiveWords::Bar, Some(1)));
            w.field = field.into();
            run(&mut take, &say(said), &mut w, &|r: &str| r.to_string());
            assert_eq!(w.field, want, "{field:?} + {said:?}");
        }
        // "Type them into the app": the space goes in with the first words, and the replacement on release keeps it
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.field = "Dear Sam,".into();
        take.pass(&mut w, "um meet at five I", 400);
        take.pass(&mut w, "um meet at five I mean six", 400);
        assert_eq!(w.field, "Dear Sam, meet at five I");
        let (last, _) = run(&mut take, &say("um meet at five, I mean six"), &mut w, &b);
        assert_eq!((last, w.field.as_str()), (Event::done(None), "Dear Sam, Meet at six"));
    }

    /// Escape while the words are being written types nothing.
    #[test]
    fn escape_while_writing_types_nothing() {
        let flag = Arc::new(AtomicBool::new(false));
        let (mut w, mut take) = (Fake::new(), Take::new(CleanLevel::B, LiveWords::Bar, Some(1)).with_cancel(flag.clone()));
        let speech = { let f = flag.clone(); move |_: &[f32]| { f.store(true, Relaxed); Ok("hello there".to_string()) } }; // Escape comes while the model works
        let (last, _) = run(&mut take, &speech, &mut w, &b);
        assert_eq!(last, Event::done(None));
        assert!(w.log.is_empty() && w.copied.is_empty(), "{:?}", w.log);
    }

    /// A slow pass at a pause cut ends the live words, like any other slow pass.
    #[test]
    fn a_slow_pass_at_a_pause_cut_ends_the_live_words_too() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        assert_eq!(take.cut(&mut w, "good morning", SLOW_PASS_MS + 1), None);
        assert!(take.live_ended() && w.log.is_empty());
        let mut take = typing_take();
        assert!(take.cut(&mut Fake::new(), "good morning", SLOW_PASS_MS).is_some(), "exactly 3 s is not slow");
    }

    // ---------------------------------------------------------------------------------------------------------------------- the microphone

    /// The bar goes up before the microphone opens, so a microphone that fails is seen.
    #[test]
    fn the_bar_goes_up_before_the_microphone_opens_so_a_failure_is_seen() {
        let order = RefCell::new(vec![]);
        let got: Result<(), Event> = open_mic(|| order.borrow_mut().push("bar"), || { order.borrow_mut().push("mic"); Err("No microphone was found.".into()) });
        assert_eq!(got, Err(Event::error("No microphone was found.")));
        assert_eq!(*order.borrow(), ["bar", "mic"]);
    }

    /// A stand-in microphone stream: dropping it is the microphone being let go.
    struct Stream(Arc<AtomicBool>);
    impl Drop for Stream {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    fn released_soon(flag: &AtomicBool) -> bool {
        (0..200).any(|_| { std::thread::sleep(Duration::from_millis(10)); flag.load(Relaxed) })
    }

    /// A microphone that answers after the 5 s are over is let go, not left on.
    #[test]
    fn a_microphone_that_answers_late_is_let_go() {
        let released = Arc::new(AtomicBool::new(false));
        let late = released.clone();
        let got = Recorder::spawn(move |_| { std::thread::sleep(Duration::from_millis(150)); Ok(Stream(late)) }, Duration::from_millis(20));
        assert_eq!(got.err().as_deref(), Some("The microphone didn't answer."));
        assert!(released_soon(&released), "the stream that came up late was dropped");
    }

    /// A Recorder that is dropped (a panic, an early return) lets the microphone go.
    #[test]
    fn dropping_the_recorder_lets_the_microphone_go() {
        let released = Arc::new(AtomicBool::new(false));
        let on = released.clone();
        let rec = Recorder::spawn(move |_| Ok(Stream(on)), Duration::from_secs(5)).unwrap();
        assert!(!released.load(Relaxed));
        drop(rec);
        assert!(released_soon(&released));
    }

    /// The phase goes back to idle when the worker unwinds, and an old worker's idle never ends a newer dictation.
    #[test]
    fn a_worker_that_panics_returns_the_phase_to_idle() {
        let rt = Arc::new(Runtime::new());
        let (_ctl, gen) = rt.apply(KeyEvent::Pressed, T).unwrap();
        let again = rt.clone();
        assert!(std::thread::spawn(move || { let _guard = IdleGuard::new(&again, gen); panic!("the worker failed"); }).join().is_err());
        assert_eq!(rt.phase(), Phase::Idle);
    }

    #[test]
    fn an_old_worker_going_idle_does_not_end_a_newer_dictation() {
        let rt = Runtime::new();
        let (first, one) = rt.apply(KeyEvent::Pressed, T).unwrap();
        assert!(rt.apply(KeyEvent::Pressed, T).is_none(), "the second press finishes: the worker is writing");
        assert_eq!(rt.phase(), Phase::Writing);
        assert!(rt.apply(KeyEvent::Escape, T).is_none());
        assert!(first.cancel.load(Relaxed), "Escape reached the worker that is writing");
        assert_eq!(rt.phase(), Phase::Idle);
        let (_second, two) = rt.apply(KeyEvent::Pressed, T).unwrap();
        assert_ne!(one, two);
        rt.idle(one); // the first worker is done at last
        assert!(matches!(rt.phase(), Phase::Listening { .. }), "the new dictation goes on");
        rt.idle(two);
        assert_eq!(rt.phase(), Phase::Idle);
    }

    /// A model that isn't on this computer is refused at the start, in plain words (no path); one that is loaded or whose files are there is not.
    #[test]
    fn a_missing_model_is_refused_at_the_start_without_a_path() {
        let dir = std::env::temp_dir().join(format!("nitpicky-start-refusal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let why = start_refusal(&dir, false).expect("nothing there");
        assert!(why.contains("Settings") && !why.contains(&*dir.to_string_lossy()) && !why.contains(".onnx"), "{why}");
        assert_eq!(start_refusal(&dir, true), None, "already loaded");
        for f in ["encoder.int8.onnx", "decoder.int8.onnx"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        assert!(start_refusal(&dir, false).is_some(), "half a model is none");
        std::fs::write(dir.join("vocab.txt"), "x").unwrap();
        assert_eq!(start_refusal(&dir, false), None, "Nano's files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new load forgets the last failure, a model that is loaded or loading starts no second load, and a reset unloads it.
    #[test]
    fn a_new_load_forgets_the_last_failure_and_a_reset_unloads_the_model() {
        let rt = Runtime::new();
        rt.set_load_error("encoder.int8.onnx: not found".into());
        assert!(rt.begin_load());
        assert_eq!(rt.load_error.lock().unwrap().clone(), None, "the old reason is gone as the new load begins");
        assert!(!rt.begin_load(), "one load at a time");
        rt.loading.store(false, Relaxed);
        rt.set_speech(Some(Arc::new(say("hi"))));
        assert!(!rt.begin_load(), "loaded");
        rt.reset_speech(); // Download or Remove finished
        assert!(rt.speech().is_none());
        assert!(rt.begin_load(), "and a new load can start");
    }

    /// The troubleshooting page and Home show why the model didn't load until it does: a dictation that asked in between takes nothing away.
    #[test]
    fn the_last_error_stays_until_a_load_works() {
        let rt = Runtime::new();
        assert_eq!(rt.last_error(), None);
        assert!(rt.begin_load());
        rt.finish_load(rt.epoch(), Err("encoder.int8.onnx: not found".into()));
        assert!(rt.wait_for_speech(std::time::Duration::from_millis(30)).is_err());
        assert_eq!(rt.last_error().as_deref(), Some("encoder.int8.onnx: not found"));
        assert!(rt.begin_load());
        assert_eq!(rt.last_error(), None, "not while it is tried again");
        rt.finish_load(rt.epoch(), Ok(Arc::new(say("hi"))));
        assert_eq!(rt.last_error(), None);
        rt.set_load_error("x".into());
        rt.reset_speech();
        assert_eq!(rt.last_error(), None, "a new model's files: the old reason is gone");
    }

    /// Dictation minor 11: a load already running when Remove (or Download) is pressed hands over nothing, whether it ended well or not; a load nobody
    /// reset hands over as before.
    #[test]
    fn a_load_that_a_remove_overtook_hands_over_nothing() {
        let rt = Runtime::new();
        assert!(rt.begin_load());
        let epoch = rt.epoch();
        rt.reset_speech(); // Remove, while the load runs
        rt.finish_load(epoch, Ok(Arc::new(say("hi"))));
        assert!(rt.speech().is_none(), "the removed model is not delivered");
        assert!(!rt.loading.load(Relaxed), "the load is over all the same");
        assert!(rt.begin_load());
        let stale = rt.epoch();
        rt.reset_speech();
        rt.finish_load(stale, Err("encoder.int8.onnx: not found".into()));
        assert_eq!(rt.load_error.lock().unwrap().clone(), None, "nor does it leave a reason about a model that is gone");
        assert!(rt.begin_load());
        let now = rt.epoch();
        rt.finish_load(now, Ok(Arc::new(say("hi"))));
        assert!(rt.speech().is_some(), "an ordinary load still delivers");
    }

    fn sine(rate: u32, seconds: f32, hz: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5).collect()
    }

    #[test]
    fn the_resampler_gives_16k_and_the_same_audio_however_it_is_cut() {
        for rate in [48_000, 44_100, 16_000, 8_000] {
            let input = sine(rate, 1.0, 440.0);
            let mut whole = vec![];
            Resampler::new(rate).push(&input, &mut whole);
            assert!((whole.len() as i64 - 16_000).abs() <= 2, "{rate}: {}", whole.len());
            let (mut chunked, mut r) = (vec![], Resampler::new(rate));
            for c in input.chunks(333) {
                r.push(c, &mut chunked);
            }
            assert_eq!(whole.len(), chunked.len(), "{rate}");
            assert!(whole.iter().zip(&chunked).all(|(a, b)| (a - b).abs() < 1e-4), "{rate}: the cut places change nothing");
            // 440 Hz stays 440 Hz: about 440 upward zero crossings in a second
            let up = whole.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((up as i64 - 440).abs() <= 2, "{rate}: {up}");
        }
    }

    #[test]
    fn the_level_goes_from_nothing_to_one() {
        assert_eq!(level_of(&[]), 0.0);
        assert_eq!(level_of(&vec![0.0; 800]), 0.0);
        assert!(level_of(&vec![0.001; 800]) < 0.2, "room noise is low");
        assert!(level_of(&sine(16_000, 0.05, 300.0)) > 0.85, "speech level is high");
        assert_eq!(level_of(&vec![1.0; 800]), 1.0);
    }

    #[test]
    fn events_serialize_with_the_names_the_pages_read() {
        let e = serde_json::to_value(Event::listening(0.5, 1.5, Some(("so I".into(), "think".into())))).unwrap();
        assert_eq!(e, serde_json::json!({"state": "listening", "level": 0.5, "seconds": 1.5, "settled": "so I", "guessing": "think"}));
        assert_eq!(serde_json::to_value(Event::copied()).unwrap(), serde_json::json!({"state": "copied", "message": MSG_COPIED}));
        assert_eq!(serde_json::to_value(Event::done(None)).unwrap(), serde_json::json!({"state": "done"}));
    }

    // ------------------------------------------------------------------------------------------------------ voice commands and email layout

    /// One dictation in window 1 after `earlier` (what the last one left): its words, then the take's memory for the next one.
    fn said(w: &mut Fake, mem: &Memory, layout: bool, words: &'static str) -> (Event, Memory) {
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(1)).with_memory(mem.clone(), layout);
        let (last, _) = run(&mut take, &say(words), w, &b);
        (last, take.memory().clone())
    }

    #[test]
    fn a_command_edits_the_last_dictation_at_once_and_undo_puts_it_back() {
        let mut w = Fake::new();
        let (first, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        assert_eq!((first, w.field.as_str(), mem.last.as_deref()), (Event::done(None), "I love you all.", Some("I love you all.")));
        let (second, mut mem) = said(&mut w, &mem, false, "delete everything after love");
        assert_eq!(second, Event::note("Deleted 'you all'", true), "the note names what went, and offers Undo");
        assert_eq!((w.field.as_str(), mem.last.as_deref()), ("I love.", Some("I love.")));
        assert_eq!(undo_with(&mut w, &mut mem), MSG_UNDONE);
        assert_eq!((w.field.as_str(), mem.last.as_deref(), mem.undo.is_none()), ("I love you all.", Some("I love you all."), true));
        assert_eq!(undo_with(&mut w, &mut mem), MSG_NOTHING_TO_UNDO, "a second Undo has nothing to undo");
    }

    #[test]
    fn replace_and_delete_that_work_on_the_last_dictation_and_new_line_types_a_break() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        let (ev, mem) = said(&mut w, &mem, false, "replace love with like");
        assert_eq!((ev, w.field.as_str()), (Event::note("Replaced 'love' with 'like'", true), "I like you all."));
        let (ev, mem) = said(&mut w, &mem, false, "new line");
        assert_eq!((ev, w.field.as_str(), mem.last.as_deref()), (Event::note("New line", true), "I like you all.\n", None), "a bare line break is not a dictation a command may edit");
        let (ev, _) = said(&mut w, &mem, false, "delete that");
        assert_eq!((ev, w.field.as_str()), (Event::note("Nothing to delete", false), "I like you all.\n"));
        let (_, mem) = said(&mut w, &Memory::default(), false, "And see you soon.");
        let (ev, _) = said(&mut w, &mem, false, "delete that");
        assert_eq!((ev, w.field.as_str()), (Event::note("Deleted 'And see you soon'", true), "I like you all.\n"), "said alone it removes the last dictation, and its space");
    }

    #[test]
    fn a_word_that_is_not_there_says_so_and_changes_nothing() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        let (ev, mem) = said(&mut w, &mem, false, "delete everything after banana");
        assert_eq!((ev, w.field.as_str(), mem.undo.is_none()), (Event::note("Couldn't find 'banana'", false), "I love you all.", true), "nothing to undo");
    }

    #[test]
    fn text_typed_by_hand_after_a_dictation_is_never_changed_by_a_command() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "Hello there.");
        w.field.push_str(" Okay"); // the writer typed this
        let (ev, mem) = said(&mut w, &mem, false, "delete that");
        assert_eq!((ev, w.field.as_str()), (Event::note("Nothing to delete", false), "Hello there. Okay"));
        let (ev, _) = said(&mut w, &mem, false, "replace hello with goodbye");
        assert_eq!((ev, w.field.as_str()), (Event::done(None), "Hello there. Okay replace hello with goodbye"), "no such text before the caret: the words stay as said");
    }

    #[test]
    fn a_dictation_in_another_window_is_not_edited() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        let mut take = Take::new(CleanLevel::B, LiveWords::Bar, Some(2)).with_memory(mem, false); // window 2 is not where the last one was
        w.window = Some(2);
        run(&mut take, &say("replace love with like"), &mut w, &b);
        assert_eq!(w.field, "I love you all. replace love with like", "window 1's text is not window 2's");
    }

    #[test]
    fn saying_undo_reverts_the_last_command_and_with_nothing_to_undo_says_so() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        let (_, mem) = said(&mut w, &mem, false, "delete everything after love");
        let (ev, mem) = said(&mut w, &mem, false, "undo");
        assert_eq!((ev, w.field.as_str()), (Event::note(MSG_UNDONE, false), "I love you all."));
        let (ev, _) = said(&mut w, &mem, false, "undo");
        assert_eq!((ev, w.field.as_str()), (Event::note(MSG_NOTHING_TO_UNDO, false), "I love you all."));
    }

    #[test]
    fn undo_is_refused_when_the_field_changed_since() {
        let mut w = Fake::new();
        let (_, mem) = said(&mut w, &Memory::default(), false, "I love you all.");
        let (_, mut mem) = said(&mut w, &mem, false, "delete everything after love");
        w.field.push_str(" and more");
        assert_eq!(undo_with(&mut w, &mut mem), MSG_UNDO_FAILED);
        assert_eq!(w.field, "I love. and more", "nothing was touched");
    }

    #[test]
    fn email_layout_puts_the_greeting_and_the_sign_off_in_place_and_undo_takes_it_back() {
        let mut w = Fake::new();
        let (ev, mut mem) = said(&mut w, &Memory::default(), true, "Hi John how are you");
        assert_eq!((ev, w.field.as_str()), (Event::note("Laid out as an email", true), "Hi John,\n\nHow are you"));
        assert_eq!(undo_with(&mut w, &mut mem), MSG_UNDONE);
        assert_eq!(w.field, "Hi John how are you");
        let mut w = Fake::new();
        let (ev, _) = said(&mut w, &Memory::default(), false, "Hi John how are you");
        assert_eq!((ev, w.field.as_str()), (Event::done(None), "Hi John how are you"), "with layout off nothing is laid out");
        let mut w = Fake::new();
        w.field = "Hi John,\n\nSee you then.\n".into();
        let (ev, _) = said(&mut w, &Memory::default(), true, "best regards Sam");
        assert_eq!((ev.message.as_deref(), w.field.as_str()), (Some("Laid out as an email"), "Hi John,\n\nSee you then.\n\nBest regards,\nSam"));
    }

    #[test]
    fn level_a_has_no_commands_and_no_layout() {
        let mut w = Fake::new();
        let mut take = Take::new(CleanLevel::A, LiveWords::Bar, Some(1)).with_memory(Memory { window: Some(1), last: Some("x".into()), undo: None }, true);
        run(&mut take, &say("delete that"), &mut w, &b);
        assert_eq!(w.field, "delete that");
    }

    #[test]
    fn typed_command_words_are_replaced_by_the_commands_effect_in_type_mode() {
        let (mut w, mut take) = (Fake::new(), typing_take());
        w.field = "I love you all.".into();
        take = take.with_memory(Memory { window: Some(1), last: Some("I love you all.".into()), undo: None }, false);
        take.pass(&mut w, "delete everything after love", 400);
        take.pass(&mut w, "delete everything after love now", 400);
        assert!(w.field.starts_with("I love you all. delete"), "{}", w.field);
        let (last, _) = run(&mut take, &say("delete everything after love"), &mut w, &b);
        assert_eq!((last, w.field.as_str()), (Event::note("Deleted 'you all'", true), "I love."));
    }

    #[test]
    fn the_undo_flag_is_sent_only_when_there_is_something_to_undo() {
        assert_eq!(serde_json::to_value(Event::note("New line", true)).unwrap(), serde_json::json!({"state": "done", "message": "New line", "undo": true}));
        assert_eq!(serde_json::to_value(Event::note("Nothing to delete", false)).unwrap(), serde_json::json!({"state": "done", "message": "Nothing to delete"}));
    }
}
