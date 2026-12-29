//! The look of the app's windows: the Theme setting (Match the app, Light, Dark) turned into what each window shows.
//!
//! Match the app reads the background around the field being followed (`nitpicky_win::theme`) when the field or its app changes, not
//! continuously, and falls back on the Windows app theme when nothing could be read. The floating windows (pill, card, panel, selection
//! row, word card) take that; the settings and setup windows are not over any app, so in Match mode they follow the Windows app theme
//! (`page: None`: the page's own `prefers-color-scheme`).
//! The pages ask for the current look when they load (`get_theme`) and follow the `theme` event after.

use crate::settings::Theme;
use nitpicky_win::field::Rect;
use nitpicky_win::session::Update;
use nitpicky_win::theme as screen;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

/// What the pages show: "light" or "dark" for the floating windows, and for the settings and setup windows the same, or None to follow the system.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    pub floating: &'static str,
    pub page: Option<&'static str>,
}

fn name(dark: bool) -> &'static str {
    if dark { "dark" } else { "light" }
}

/// The decision, a pure function of the setting, the reading of the background behind the field (None: none could be read, or no
/// field yet) and the Windows app theme.
pub fn look(setting: Theme, sampled_dark: Option<bool>, system_dark: bool) -> Look {
    match setting {
        Theme::Light => Look { floating: "light", page: Some("light") },
        Theme::Dark => Look { floating: "dark", page: Some("dark") },
        Theme::Match => Look { floating: name(sampled_dark.unwrap_or(system_dark)), page: None },
    }
}

/// What identifies "the field or app changed": the app and its window, and the box when it has an identity. Moving or typing in the same box keeps it.
type Key = (String, Option<nitpicky_win::policy::BoxId>, Option<isize>);

fn key(u: &Update) -> Option<Key> {
    u.field.as_ref().map(|f| (f.app.clone(), f.box_id.clone(), u.window.map(|w| w.hwnd)))
}

struct State {
    setting: Theme,
    key: Option<Key>,
    /// Where the field was at the last reading (kept to read again when the setting becomes Match).
    seen: Option<(Rect, Vec<Rect>)>,
    sampled: Option<bool>,
    look: Look,
}

pub struct Themer {
    state: Mutex<State>,
}

impl Themer {
    pub fn new() -> Themer {
        Themer { state: Mutex::new(State { setting: Theme::Match, key: None, seen: None, sampled: None, look: look(Theme::Match, None, screen::system_dark()) }) }
    }

    pub fn current(&self) -> Look {
        self.lock().look
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An update from the checks: a new field or app is read once; the pill's own moves and the text changing are not.
    pub fn on_update(&self, app: &AppHandle, u: &Update) {
        let Some(k) = key(u) else { return };
        // Not for a field the app doesn't check (no pill, nothing to colour).
        if matches!(u.status, nitpicky_win::session::Status::Skipped(_) | nitpicky_win::session::Status::Paused) {
            return;
        }
        let mut s = self.lock();
        let rect = u.field.as_ref().map(|f| f.rect).unwrap_or_default();
        s.seen = Some((rect, u.lines.clone()));
        if s.key.as_ref() == Some(&k) {
            return;
        }
        s.key = Some(k);
        if s.setting == Theme::Match {
            s.sampled = screen::sample_dark(rect, &u.lines);
        }
        self.settle(app, s);
    }

    /// The writer's choice (at startup, and when Settings saves one).
    pub fn set(&self, app: &AppHandle, setting: Theme) {
        let mut s = self.lock();
        if s.setting == setting {
            return;
        }
        s.setting = setting;
        if setting == Theme::Match {
            s.sampled = s.seen.as_ref().and_then(|(rect, lines)| screen::sample_dark(*rect, lines));
        }
        self.settle(app, s);
    }

    fn settle(&self, app: &AppHandle, mut s: std::sync::MutexGuard<'_, State>) {
        let now = look(s.setting, s.sampled, screen::system_dark());
        if now != s.look {
            s.look = now;
            let _ = app.emit("theme", now);
        }
    }
}

#[tauri::command]
pub fn get_theme(themer: tauri::State<'_, std::sync::Arc<Themer>>) -> Look {
    themer.current()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_ignore_what_is_behind_the_field() {
        for (sampled, system) in [(None, false), (Some(true), false), (Some(false), true), (None, true)] {
            assert_eq!(look(Theme::Light, sampled, system), Look { floating: "light", page: Some("light") });
            assert_eq!(look(Theme::Dark, sampled, system), Look { floating: "dark", page: Some("dark") });
        }
    }

    #[test]
    fn match_the_app_follows_the_background_then_the_windows_theme() {
        // A dark app on a light Windows theme, and the other way round: the app wins for the windows beside it.
        assert_eq!(look(Theme::Match, Some(true), false).floating, "dark");
        assert_eq!(look(Theme::Match, Some(false), true).floating, "light");
        // Nothing read (or no field yet): the Windows app theme.
        assert_eq!(look(Theme::Match, None, true).floating, "dark");
        assert_eq!(look(Theme::Match, None, false).floating, "light");
        // The settings and setup windows are not over an app: they follow the system.
        assert_eq!(look(Theme::Match, Some(true), false).page, None);
    }
}
