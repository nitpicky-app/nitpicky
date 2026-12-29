//! Read aloud on the desktop: the extension's voice engine, run in a hidden webview window (label "voice",
//! voice.html) so it is the same engine and the same voices. The page has the engine in it and downloads the model the first time.
//!
//! This file is the seam: what may be asked (`request`) and the window's life (`Voice`, over a `Sink` the app implements with the real
//! window), all testable without a window. The page's side is ui/voiceEngine.ts.

use crate::settings::Settings;
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard};

/// More than this is not a thing to read aloud in one go.
const MAX_CHARS: usize = 100_000;

/// The real window and events.
pub struct AppSink(pub tauri::AppHandle);

impl Sink for AppSink {
    fn create_window(&self) -> Result<(), String> {
        // Hidden, never placed or shown, no taskbar entry (make_floating).
        crate::windows::make_floating(&self.0, "voice", "voice.html", tauri::PhysicalSize::new(1, 1)).map(drop).map_err(|e| format!("The voice couldn't start: {e}"))
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        use tauri::Emitter;
        let _ = self.0.emit_to("voice", event, payload);
    }

    fn close_window(&self) {
        use tauri::Manager;
        if let Some(win) = self.0.get_webview_window("voice") {
            let _ = win.destroy();
        }
    }
}

/// What a change of the Read aloud setting does to the voice window.
#[derive(Debug, PartialEq)]
pub enum Change {
    Warm,
    Release,
}

pub fn on_change(was_on: bool, now_on: bool) -> Option<Change> {
    match (was_on, now_on) {
        (false, true) => Some(Change::Warm),
        (true, false) => Some(Change::Release),
        _ => None,
    }
}

/// Loads the voice in the background if Read aloud is on.
pub fn warm_if_on(app: &tauri::AppHandle) {
    use tauri::Manager;
    let (Some(state), Some(voice)) = (app.try_state::<crate::state::App>(), app.try_state::<Arc<Voice>>()) else { return };
    let s = state.settings();
    if s.read_aloud {
        let _ = voice.warm(&s.voice);
    }
}

/// At start: a moment after launch (never in its way), once the app's state is there.
pub fn warm_after_start(app: tauri::AppHandle) {
    use tauri::Manager;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        for _ in 0..60 {
            if app.try_state::<crate::state::App>().is_some() {
                warm_if_on(&app);
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

/// What the voice window is asked to read.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Say {
    pub text: String,
    pub voice: String,
    /// The reading speed (the extension's `voiceSpeed`).
    pub speed: f64,
}

/// The ask for `text` under `s`: refused when Read aloud is off (nothing is started) or there is nothing to read.
pub fn request(s: &Settings, text: &str) -> Result<Say, String> {
    if !s.read_aloud {
        return Err("Read aloud is off. Turn it on in Settings.".into());
    }
    if text.trim().is_empty() {
        return Err("There is nothing to read.".into());
    }
    Ok(Say { text: text.chars().take(MAX_CHARS).collect(), voice: s.voice.clone(), speed: s.voice_speed.clamp(crate::settings::SPEEDS.0, crate::settings::SPEEDS.1) })
}

/// The states the voice window reports (the extension's `nitpicky-voice-state`); anything else is dropped.
pub fn known_state(state: &str) -> Option<&'static str> {
    ["loading", "speaking", "idle", "failed"].into_iter().find(|s| *s == state)
}

/// Where the window and its events are: the app's, or a test's.
pub trait Sink: Send + Sync {
    /// Makes the hidden window (once); its page calls `ready` when it listens.
    fn create_window(&self) -> Result<(), String>;
    fn emit(&self, event: &str, payload: serde_json::Value);
    /// Closes the window (Read aloud turned off): its page and the voice model in it go.
    fn close_window(&self);
}

#[derive(Default)]
struct St {
    created: bool,
    ready: bool,
    /// The newest ask made before the page was listening.
    pending: Option<Say>,
    /// A warm-up asked for before the page was listening: the voice to load.
    warm: Option<String>,
}

/// The window's life: made on the first ask (nothing is made until the writer uses Read aloud), the first ask held until its page says
/// it is listening, a newer ask replacing a held one.
pub struct Voice {
    sink: Arc<dyn Sink>,
    s: Mutex<St>,
}

impl Voice {
    pub fn new(sink: Arc<dyn Sink>) -> Voice {
        Voice { sink, s: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, St> {
        self.s.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn say(&self, say: Say) -> Result<(), String> {
        let mut s = self.lock();
        if !s.created {
            self.sink.create_window()?;
            s.created = true;
        }
        if s.ready {
            self.sink.emit("voice-say", serde_json::to_value(&say).map_err(|e| e.to_string())?);
        } else {
            s.pending = Some(say);
        }
        Ok(())
    }

    /// Read aloud is on and the app is idle: the window is made and the engine loads in it now, so the first click has nothing left to wait for.
    /// An ask held for the page does the loading itself, so a warm-up held with it is dropped.
    pub fn warm(&self, voice: &str) -> Result<(), String> {
        let mut s = self.lock();
        if !s.created {
            self.sink.create_window()?;
            s.created = true;
        }
        if s.ready {
            self.sink.emit("voice-warm", serde_json::json!({ "voice": voice }));
        } else {
            s.warm = Some(voice.into());
        }
        Ok(())
    }

    /// Read aloud turned off: the window goes, and with it the model's memory. The next ask makes a new one.
    pub fn release(&self) {
        let mut s = self.lock();
        if s.created {
            self.sink.close_window();
        }
        *s = St::default();
    }

    /// The page is listening: a held ask goes now.
    pub fn ready(&self) {
        let mut s = self.lock();
        s.ready = true;
        let warm = s.warm.take();
        if let Some(say) = s.pending.take() {
            self.sink.emit("voice-say", serde_json::to_value(&say).unwrap_or_default());
        } else if let Some(voice) = warm {
            self.sink.emit("voice-warm", serde_json::json!({ "voice": voice }));
        }
    }

    pub fn stop(&self) {
        let mut s = self.lock();
        s.pending = None;
        if s.ready {
            self.sink.emit("voice-stop", serde_json::Value::Null);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log {
        made: Mutex<usize>,
        closed: Mutex<usize>,
        events: Mutex<Vec<(String, serde_json::Value)>>,
        fail: bool,
    }

    impl Sink for Log {
        fn create_window(&self) -> Result<(), String> {
            if self.fail {
                return Err("no window".into());
            }
            *self.made.lock().unwrap() += 1;
            Ok(())
        }
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.into(), payload));
        }
        fn close_window(&self) {
            *self.closed.lock().unwrap() += 1;
        }
    }

    fn say(text: &str) -> Say {
        Say { text: text.into(), voice: "alba".into(), speed: 1.0 }
    }

    fn texts(log: &Log) -> Vec<String> {
        log.events.lock().unwrap().iter().map(|(e, p)| format!("{e}:{}", p["text"].as_str().unwrap_or(""))).collect()
    }

    #[test]
    fn nothing_is_asked_with_read_aloud_off_or_with_nothing_to_read() {
        let off = Settings::default();
        assert!(!off.read_aloud);
        assert!(request(&off, "Hello there.").unwrap_err().contains("off"));
        let on = Settings { read_aloud: true, voice: "george".into(), voice_speed: 1.3, ..off };
        assert_eq!(request(&on, "Hello there.").unwrap(), Say { text: "Hello there.".into(), voice: "george".into(), speed: 1.3 }, "the voice and speed settings go with the ask");
        assert_eq!(request(&Settings { voice_speed: 9.0, ..on.clone() }, "Hi.").unwrap().speed, 1.5, "never faster than the slider's end");
        assert!(request(&on, "  \n ").is_err());
        assert_eq!(request(&on, &"a".repeat(MAX_CHARS + 5)).unwrap().text.len(), MAX_CHARS);
    }

    #[test]
    fn the_window_is_made_on_the_first_ask_and_that_ask_waits_for_the_page() {
        let log = Arc::new(Log::default());
        let voice = Voice::new(log.clone());
        assert_eq!(*log.made.lock().unwrap(), 0, "nothing is made until Read aloud is used");
        voice.say(say("one")).unwrap();
        voice.say(say("two")).unwrap(); // the page isn't listening yet: the newer ask replaces the held one
        assert_eq!((*log.made.lock().unwrap(), texts(&log)), (1, Vec::<String>::new()));
        voice.ready();
        assert_eq!(texts(&log), ["voice-say:two"]);
        voice.say(say("three")).unwrap();
        assert_eq!((*log.made.lock().unwrap(), texts(&log)), (1, vec!["voice-say:two".to_string(), "voice-say:three".to_string()]), "one window for all");
        voice.stop();
        assert_eq!(texts(&log).last().unwrap(), "voice-stop:");
    }

    #[test]
    fn a_stop_before_the_page_listens_drops_the_held_ask_and_a_window_that_cannot_be_made_is_an_error() {
        let log = Arc::new(Log::default());
        let voice = Voice::new(log.clone());
        voice.say(say("one")).unwrap();
        voice.stop();
        voice.ready();
        assert!(texts(&log).is_empty(), "the stopped ask never plays");
        let broken = Voice::new(Arc::new(Log { fail: true, ..Log::default() }));
        assert_eq!(broken.say(say("x")).unwrap_err(), "no window");
    }

    #[test]
    fn warming_makes_the_window_and_loads_the_engine_once_the_page_listens_and_a_held_ask_replaces_the_warm_up() {
        let log = Arc::new(Log::default());
        let voice = Voice::new(log.clone());
        voice.warm("george").unwrap();
        assert_eq!((*log.made.lock().unwrap(), log.events.lock().unwrap().len()), (1, 0), "the window, but the page isn't listening yet");
        voice.ready();
        assert_eq!(*log.events.lock().unwrap(), [("voice-warm".to_string(), serde_json::json!({ "voice": "george" }))]);
        voice.warm("alba").unwrap();
        assert_eq!(log.events.lock().unwrap().len(), 2, "a page that listens is told at once");
        assert_eq!(*log.made.lock().unwrap(), 1, "one window");
        // An ask made before the page listened loads the engine itself: the warm-up isn't sent as well.
        let log = Arc::new(Log::default());
        let voice = Voice::new(log.clone());
        voice.warm("alba").unwrap();
        voice.say(say("now")).unwrap();
        voice.ready();
        assert_eq!(texts(&log), ["voice-say:now"]);
    }

    #[test]
    fn turning_read_aloud_on_warms_the_voice_and_turning_it_off_lets_it_go() {
        assert_eq!(on_change(false, true), Some(Change::Warm));
        assert_eq!(on_change(true, false), Some(Change::Release));
        assert_eq!((on_change(true, true), on_change(false, false)), (None, None), "no change of the switch, nothing to do");
    }

    #[test]
    fn releasing_closes_the_window_and_the_next_ask_makes_a_new_one() {
        let log = Arc::new(Log::default());
        let voice = Voice::new(log.clone());
        voice.release();
        assert_eq!(*log.closed.lock().unwrap(), 0, "nothing to close");
        voice.say(say("one")).unwrap();
        voice.ready();
        voice.release();
        assert_eq!(*log.closed.lock().unwrap(), 1);
        voice.say(say("two")).unwrap();
        assert_eq!((*log.made.lock().unwrap(), texts(&log)), (2, vec!["voice-say:one".to_string()]), "a fresh window, whose page isn't listening yet");
        voice.ready();
        assert_eq!(texts(&log).last().unwrap(), "voice-say:two");
    }

    #[test]
    fn the_pages_states_are_the_extensions_and_nothing_else() {
        for s in ["loading", "speaking", "idle", "failed"] {
            assert_eq!(known_state(s), Some(s));
        }
        assert_eq!(known_state("<b>"), None);
    }
}
