//! The global shortcuts: check the selection (`Settings::check_shortcut`) and pause / resume (`Settings::pause_shortcut`).
//!
//! The check shortcut reads the foreground app's selection, runs the quick check on it and opens the panel in selection mode
//! (commands.rs): the fixed text as a preview, with Replace, Copy and Rewrite.

use crate::commands::Panel;
use crate::settings::Settings;
use crate::state::App;
use nitpicky_win::session::Item;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_global_shortcut::{Builder, Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

/// Why a shortcut couldn't be set up.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// Not a key combination the plugin can read.
    Unreadable,
    /// Windows refused it: another program has it.
    Taken,
}

/// The plugin, with one handler for both shortcuts: it compares the keys with the settings at the moment they're pressed.
/// Pause saves the new state to `settings_file`, as the tray's Pause does.
pub fn plugin(settings_file: PathBuf) -> TauriPlugin<Wry> {
    Builder::new()
        .with_handler(move |app, shortcut, event| {
            // Nothing to do until the app has started.
            let Some(state) = app.try_state::<App>() else { return };
            let s = state.settings();
            // Dictation reads press and release (hold to talk); Escape is ours only while it listens (dictate.rs registers it then).
            if s.dictation.on && same(shortcut, &s.dictation.shortcut) {
                let key = if event.state == ShortcutState::Pressed { crate::dictate::KeyEvent::Pressed } else { crate::dictate::KeyEvent::Released };
                crate::dictate::key(app, key);
                return;
            }
            if event.state != ShortcutState::Pressed {
                return;
            }
            if same(shortcut, crate::dictate::UNDO_KEY) {
                let app = app.clone();
                std::thread::spawn(move || crate::dictate::undo_now(&app)); // it types keys: never on the shortcut's thread
                return;
            }
            if same(shortcut, crate::dictate::ESCAPE) {
                crate::dictate::key(app, crate::dictate::KeyEvent::Escape);
                return;
            }
            if same(shortcut, &s.check_shortcut) {
                check(app);
            } else if same(shortcut, &s.pause_shortcut) {
                crate::tray::toggle_pause(app, &settings_file);
            } else if same(shortcut, &s.accept_shortcut) {
                by_key(app, false);
            } else if same(shortcut, NEXT_KEY) {
                by_key(app, true);
            }
        })
        .build()
}

fn same(shortcut: &Shortcut, keys: &str) -> bool {
    keys.parse::<Shortcut>().is_ok_and(|k| k == *shortcut)
}

/// Registers both shortcuts; a notice for each one that couldn't be (the app runs on without it). Never on the main thread:
/// the plugin registers there and waits for it.
pub fn register(app: &AppHandle, s: &Settings) -> Vec<String> {
    let shortcuts = app.global_shortcut();
    register_each(s, |keys| {
        let shortcut: Shortcut = keys.parse().map_err(|_| Refused::Unreadable)?;
        shortcuts.register(shortcut).map_err(|_| Refused::Taken)
    })
}

/// After the settings window changed them: drops ours, then registers both again (notices as `register`). Never on the main
/// thread.
pub fn reregister(app: &AppHandle, s: &Settings) -> Vec<String> {
    let _ = app.global_shortcut().unregister_all();
    let notices = register(app, s);
    // The keys that go with the focus were dropped too: back on, with the new accept key, if the writer is still in a checked field.
    let again = ARMED.lock().unwrap_or_else(|e| e.into_inner()).forget();
    apply(app, s, again);
    notices
}

/// Alt+J: the next card. A fixed key (not a setting), like the extension's.
pub const NEXT_KEY: &str = "Alt+J";

/// The two keys that are on only while the writer is in a checked field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Want {
    /// Accept: only where underlines show (the writer can see what Alt+Enter would accept) and there is a suggestion to accept, so an app
    /// keeps its own Alt+Enter (Word's Repeat, Excel's line break) everywhere else.
    pub accept: bool,
    /// Next card: only where underlines (and so cards) show, and there is a card to open, or the key would be taken for nothing.
    pub next: bool,
}

impl Want {
    /// What a focus change asks for: `checked` a field the app checks has focus (an update with a field), `underlined` that field's app draws
    /// underlines, `fixes` how many suggestions it has now. Alt+Enter and Alt+J go to Windows only in an app with underlines and with at least one
    /// suggestion: elsewhere, or with none, the app's own use stays.
    pub fn of(checked: bool, underlined: bool, fixes: usize) -> Want {
        let on = checked && underlined && fixes > 0;
        Want { accept: on, next: on }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Accept,
    Next,
}

/// Which of the two keys are registered with Windows, kept so each is registered once when wanted and dropped once when not: unregistered the
/// moment focus moves to an app or box that isn't checked, so the keys are never taken from other apps.
#[derive(Default, Debug)]
pub struct Armed {
    want: Want,
    on: Want,
}

impl Armed {
    /// Focus moved: the registrations to make (`true`) or drop (`false`), nothing for a key already as wanted.
    pub fn focus(&mut self, want: Want) -> Vec<(Key, bool)> {
        self.want = want;
        self.sync()
    }

    /// Every registration was dropped from outside (`unregister_all` after a settings change): the wanted ones again.
    pub fn forget(&mut self) -> Vec<(Key, bool)> {
        self.on = Want::default();
        self.sync()
    }

    fn sync(&mut self) -> Vec<(Key, bool)> {
        let mut changes = vec![];
        for (key, want, on) in [(Key::Accept, self.want.accept, &mut self.on.accept), (Key::Next, self.want.next, &mut self.on.next)] {
            if want != *on {
                *on = want;
                changes.push((key, want));
            }
        }
        changes
    }
}

/// The fix the accept key applies: the open card's, else the one holding the caret, else the next one after it (none after it, or no caret: None).
pub fn pick(items: &[Item], caret: Option<usize>, open: Option<u64>) -> Option<u64> {
    if let Some(id) = open.filter(|id| items.iter().any(|i| i.id == *id)) {
        return Some(id);
    }
    let caret = caret?;
    let holding = items.iter().filter(|i| i.start <= caret && caret <= i.end).max_by_key(|i| i.start);
    holding.or_else(|| items.iter().filter(|i| i.start > caret).min_by_key(|i| i.start)).map(|i| i.id)
}

/// The registered state, shared by the update thread (focus changes) and the settings changes.
static ARMED: Mutex<Armed> = Mutex::new(Armed { want: Want { accept: false, next: false }, on: Want { accept: false, next: false } });

/// Registers or drops Alt+Enter (the setting) and Alt+J to match `want`. Called with each update (the focus), off the main thread (the plugin
/// registers there and waits for it). A key that can't be registered (another program holds it) is left off: the other keys still work.
pub fn focus(app: &AppHandle, want: Want) {
    let mut armed = ARMED.lock().unwrap_or_else(|e| e.into_inner());
    let changes = armed.focus(want);
    // The settings are read (a clone) only when there is something to do, not on every update.
    if let (false, Some(state)) = (changes.is_empty(), app.try_state::<App>()) {
        apply(app, &state.settings(), changes);
    }
}

fn apply(app: &AppHandle, s: &Settings, changes: Vec<(Key, bool)>) {
    let shortcuts = app.global_shortcut();
    for (key, on) in changes {
        let keys = match key {
            Key::Accept => s.accept_shortcut.as_str(),
            Key::Next => NEXT_KEY,
        };
        let Ok(shortcut) = keys.parse::<Shortcut>() else { continue };
        let _ = if on { shortcuts.register(shortcut) } else { shortcuts.unregister(shortcut) };
    }
}

/// Keys that Ctrl or Alt alone already does something with in most apps: select all, bold, copy, find (Alt: the File menu),
/// italic, new, open, print, save, underline, paste, close, cut, redo, undo; Alt+F4 closes the window.
// ponytail: a fixed list; apps' own shortcuts beyond it (Ctrl+K, Ctrl+L…) are the writer's to avoid.
const EDITING: [Code; 16] = [
    Code::KeyA, Code::KeyB, Code::KeyC, Code::KeyF, Code::KeyI, Code::KeyN, Code::KeyO, Code::KeyP, Code::KeyS, Code::KeyU, Code::KeyV,
    Code::KeyW, Code::KeyX, Code::KeyY, Code::KeyZ, Code::F4,
];

/// Why the settings window can't use `s`'s shortcuts, if it can't: each must be readable and hold Ctrl, Alt or the Windows key
/// (Shift and a key alone would take that key from the writer's typing), Ctrl or Alt alone not with a key apps already use
/// (EDITING), and the two must differ.
pub fn refused(s: &Settings) -> Option<String> {
    let mut parsed = vec![];
    let mut all = vec![&s.check_shortcut, &s.pause_shortcut, &s.accept_shortcut];
    if s.dictation.on {
        all.push(&s.dictation.shortcut); // only while it is on: the key is the microphone's, and is not taken before
    }
    for keys in all {
        let Ok(k) = keys.parse::<Shortcut>() else {
            return Some(format!("\"{keys}\" isn't a key combination Nitpicky can read. Try one like Ctrl+Shift+N."));
        };
        if !k.mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER) {
            return Some(format!("{keys} needs Ctrl, Alt or the Windows key in it, or it would take that key from your typing."));
        }
        if (k.mods == Modifiers::CONTROL || k.mods == Modifiers::ALT) && EDITING.contains(&k.key) {
            return Some(format!("{keys} is a shortcut apps already use (copy, paste, save, a menu…). Add Shift or another key to it."));
        }
        parsed.push(k);
    }
    if parsed.iter().any(|k| NEXT_KEY.parse::<Shortcut>().is_ok_and(|n| n == *k)) {
        return Some(format!("{NEXT_KEY} already opens the next suggestion's card. Pick a different shortcut."));
    }
    let twice = (0..parsed.len()).any(|i| parsed[i + 1..].contains(&parsed[i]));
    twice.then(|| "Two of the shortcuts are the same. Pick a different one for each.".into())
}

/// Each shortcut through `register`, and a notice naming each one it refused.
fn register_each(s: &Settings, mut register: impl FnMut(&str) -> Result<(), Refused>) -> Vec<String> {
    let mut wanted = vec![("check the selection", &s.check_shortcut), ("pause and resume", &s.pause_shortcut)];
    if s.dictation.on {
        wanted.push(("dictate", &s.dictation.shortcut));
    }
    wanted
        .into_iter()
        .filter_map(|(what, keys)| {
            let why = match register(keys).err()? {
                Refused::Unreadable => "isn't a key combination Nitpicky can read",
                Refused::Taken => "is taken by another program",
            };
            Some(format!("The shortcut to {what} ({keys}) {why}, so it does nothing. Pick another one in Settings."))
        })
        .collect()
}

/// The accept key (`next` false) or Alt+J: on a thread of its own (the handler runs on the main thread and reading the caret takes a moment).
/// Accept applies the open card's fix, else the one at the caret, else the next after it; the card, if any, goes. Alt+J opens the next card, or
/// the one for the fix at the caret when none is open.
fn by_key(app: &AppHandle, next: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let (Some(state), Some(cards)) = (app.try_state::<App>(), app.try_state::<Arc<crate::cards::Cards>>()) else { return };
        let open = cards.open_id();
        if next {
            match open {
                Some(id) => cards.next(id),
                None => {
                    let caret = state.checks().and_then(|c| c.caret());
                    if let Some(id) = pick(&state.shown(), caret, None) {
                        cards.show(id);
                    }
                }
            }
            return;
        }
        let caret = if open.is_some() { None } else { state.checks().and_then(|c| c.caret()) };
        if let Some(id) = pick(&state.shown(), caret, open) {
            crate::commands::accept_fix(&app, id);
        }
    });
}

/// A check of the selection is running: a second press meanwhile does nothing.
static CHECKING: AtomicBool = AtomicBool::new(false);

/// Reads the selection and checks it on a helper thread (the handler runs on the main thread; reading can take seconds), then
/// opens the panel in selection mode: the fixes, or why there are none.
fn check(app: &AppHandle) {
    check_with(app, None, false);
}

/// `check`, with `start`: an action the panel starts at once (the selection row's button), and `copy`: read through Ctrl+C
/// (only from the panel's "Use selected text", for a field with no selection pattern).
pub fn check_with(app: &AppHandle, start: Option<String>, copy: bool) {
    if CHECKING.swap(true, SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let _done = Done; // even if this panics: the shortcut keeps working
        if let (Some(state), Some(panel)) = (app.try_state::<App>(), app.try_state::<Arc<Panel>>()) {
            let found = match state.checks() {
                None => Err("The checks are starting. Try again in a moment.".to_string()),
                Some(c) => (if copy { c.selection_by_copy() } else { c.selection() }).and_then(|sel| c.check_text(&sel.text).map(|fixes| (sel, fixes))),
            };
            panel.inner().open_selection(found, start);
        }
    });
}

/// Clears CHECKING when dropped.
struct Done;

impl Drop for Done {
    fn drop(&mut self) {
        CHECKING.store(false, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_taken_shortcut_gives_a_notice_and_the_app_runs() {
        let s = Settings::default();
        // Stands in for Windows' hotkey table: a second registration of the same keys fails.
        let mut taken = HashSet::new();
        let mut os = |keys: &str| if taken.insert(keys.to_string()) { Ok(()) } else { Err(Refused::Taken) };
        os(&s.check_shortcut).unwrap(); // another program holds it
        let notices = register_each(&s, &mut os);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains("Ctrl+Shift+N") && notices[0].contains("another program"), "{}", notices[0]);
        assert!(taken.contains("Ctrl+Shift+Alt+N"), "the pause shortcut wasn't registered");
        // One that can't be read says so.
        let odd = Settings { pause_shortcut: "Ctrl+Shift+".into(), ..s };
        let notices = register_each(&odd, |k| if k.ends_with('+') { Err(Refused::Unreadable) } else { Ok(()) });
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("Ctrl+Shift+") && notices[0].contains("pause"), "{}", notices[0]);
    }

    #[test]
    fn the_shortcut_is_registered_only_while_dictation_is_on() {
        let off = Settings::default();
        let mut got = vec![];
        let notices = register_each(&off, |k| { got.push(k.to_string()); Ok(()) });
        assert!(notices.is_empty() && !got.contains(&"Ctrl+Shift+Space".to_string()), "off: the microphone's key is never taken: {got:?}");
        let on = Settings { dictation: crate::settings::Dictation { on: true, ..Default::default() }, ..off };
        let mut got = vec![];
        register_each(&on, |k| { got.push(k.to_string()); Ok(()) });
        assert!(got.contains(&"Ctrl+Shift+Space".to_string()), "on: {got:?}");
        // taken by another program: a notice that names it, the app runs on
        let notices = register_each(&on, |k| if k == "Ctrl+Shift+Space" { Err(Refused::Taken) } else { Ok(()) });
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("dictate") && notices[0].contains("Ctrl+Shift+Space") && notices[0].contains("another program"), "{}", notices[0]);
        // the key is checked like the others, and must differ from them
        assert_eq!(refused(&on), None);
        let same = Settings { dictation: crate::settings::Dictation { shortcut: "Ctrl+Shift+N".into(), ..on.dictation.clone() }, ..on.clone() };
        assert!(refused(&same).unwrap().contains("same"));
        let plain = Settings { dictation: crate::settings::Dictation { shortcut: "Space".into(), ..on.dictation.clone() }, ..on.clone() };
        assert!(refused(&plain).unwrap().contains("Ctrl, Alt"), "a plain key would take typing");
        let off_plain = Settings { dictation: crate::settings::Dictation { shortcut: "Space".into(), on: false, ..Default::default() }, ..Settings::default() };
        assert_eq!(refused(&off_plain), None, "while dictation is off its key is not checked");
    }

    fn item(id: u64, start: usize, end: usize) -> Item {
        Item { id, start, end, original: String::new(), replacement: String::new(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() }
    }

    #[test]
    fn the_keys_are_registered_only_while_a_checked_field_has_focus() {
        let mut keys = Armed::default();
        // Notepad's text box (underlines), with a suggestion: both on.
        assert_eq!(keys.focus(Want::of(true, true, 1)), vec![(Key::Accept, true), (Key::Next, true)]);
        // Typing there sends more updates for the same field: nothing to do.
        assert_eq!(keys.focus(Want::of(true, true, 2)), vec![]);
        // Focus moves to an app or box that isn't checked (an update with no field): both dropped at once, so Alt+Enter and Alt+J reach that app.
        assert_eq!(keys.focus(Want::of(false, false, 0)), vec![(Key::Accept, false), (Key::Next, false)]);
        assert_eq!(keys.focus(Want::of(false, false, 0)), vec![], "already off");
        // Back in a checked field of an app with no underlines: neither key (the writer sees no underline and no card, and the app keeps Alt+Enter).
        assert_eq!(keys.focus(Want::of(true, false, 1)), vec![]);
        assert_eq!(keys.focus(Want::of(true, true, 1)), vec![(Key::Accept, true), (Key::Next, true)]);
        assert_eq!(keys.focus(Want::of(false, true, 1)), vec![(Key::Accept, false), (Key::Next, false)], "underlines without a checked field are nothing");
    }

    #[test]
    fn alt_enter_is_registered_only_while_the_checked_field_has_a_suggestion() {
        let mut keys = Armed::default();
        // In a checked field with nothing to accept: Alt+Enter stays the app's own (Alt+J too: no card to open).
        assert_eq!(keys.focus(Want::of(true, true, 0)), vec![], "focus in a checked field, 0 suggestions: nothing registered");
        assert_eq!(Want::of(true, true, 0), Want { accept: false, next: false });
        // A suggestion arrives: both on.
        assert_eq!(keys.focus(Want::of(true, true, 1)), vec![(Key::Accept, true), (Key::Next, true)]);
        assert_eq!(Want::of(true, false, 3), Want { accept: false, next: false }, "no underlines: nothing");
        // The last one accepted or dismissed: both off again, in the same field.
        assert_eq!(keys.focus(Want::of(true, true, 0)), vec![(Key::Accept, false), (Key::Next, false)]);
        // A recheck brings one back.
        assert_eq!(keys.focus(Want::of(true, true, 1)), vec![(Key::Accept, true), (Key::Next, true)]);
        // A settings change drops every registration: it comes back only with a suggestion.
        assert_eq!(keys.forget(), vec![(Key::Accept, true), (Key::Next, true)]);
        keys.focus(Want::of(true, true, 0));
        assert_eq!(keys.forget(), vec![], "no suggestion: nothing comes back");
    }

    #[test]
    fn nothing_is_registered_before_any_focus() {
        let mut keys = Armed::default();
        assert_eq!(keys.forget(), vec![]);
        assert_eq!(Want::of(false, true, 1), Want::default());
    }

    #[test]
    fn a_settings_change_that_dropped_every_registration_gets_the_wanted_ones_back() {
        let mut keys = Armed::default();
        keys.focus(Want::of(true, true, 1));
        assert_eq!(keys.forget(), vec![(Key::Accept, true), (Key::Next, true)], "still in the checked field");
        let mut keys = Armed::default();
        keys.focus(Want::of(true, true, 1));
        keys.focus(Want::of(false, false, 0));
        assert_eq!(keys.forget(), vec![], "focus is elsewhere: nothing comes back");
    }

    #[test]
    fn accept_takes_the_open_card_then_the_caret_then_the_next_fix() {
        let items = [item(7, 30, 35), item(2, 5, 8), item(4, 12, 15)];
        assert_eq!(pick(&items, Some(20), Some(7)), Some(7), "the open card's fix, wherever the caret is");
        assert_eq!(pick(&items, Some(6), None), Some(2), "inside");
        assert_eq!(pick(&items, Some(8), None), Some(2), "at its end, just typed");
        assert_eq!(pick(&items, Some(9), None), Some(4), "between: the next one after the caret, in text order");
        assert_eq!(pick(&items, Some(0), None), Some(2));
        assert_eq!(pick(&items, Some(36), None), None, "nothing after the caret: nothing happens");
        assert_eq!(pick(&items, None, None), None, "no caret");
        assert_eq!(pick(&items, Some(6), Some(99)), Some(2), "an open card whose fix has gone (a recheck) is ignored");
        assert_eq!(pick(&[], Some(1), None), None);
    }

    #[test]
    fn the_accept_key_is_checked_like_the_others() {
        let s = Settings::default();
        assert_eq!(s.accept_shortcut, "Alt+Enter", "the extension's default");
        assert_eq!(refused(&s), None);
        let plain = Settings { accept_shortcut: "Enter".into(), ..s.clone() };
        assert!(refused(&plain).unwrap().contains("Enter"), "a plain key would take typing");
        let same = Settings { accept_shortcut: s.check_shortcut.clone(), ..s.clone() };
        assert!(refused(&same).unwrap().contains("same"));
        let next = Settings { accept_shortcut: "Alt+J".into(), ..s.clone() };
        assert!(refused(&next).unwrap().contains("Alt+J"), "Alt+J is the next-card key");
        assert_eq!(refused(&Settings { accept_shortcut: "Ctrl+Shift+Enter".into(), ..s }), None);
    }
}
