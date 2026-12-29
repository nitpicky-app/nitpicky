//! The tray icon: a click (either button) opens the popup (popup.rs); its tooltip says what the app is doing.

use crate::popup;
use crate::settings;
use crate::state::App;
use std::path::Path;
use tauri::tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

const ID: &str = "main";

/// Builds the tray icon. Its menu is the popup's page (Home, Tools, Settings), not a native menu: that can't be styled.
pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let icon = app.default_window_icon().cloned().ok_or_else(|| tauri::Error::AssetNotFound("the app icon".into()))?;
    TrayIconBuilder::with_id(ID)
        .icon(icon)
        .tooltip("Nitpicky: starting")
        // Windows sends a press and a release, and a double-click's second release is a click too: the release opens or closes it.
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { rect, button_state: MouseButtonState::Up, .. } = event {
                popup::tray_click(tray.app_handle(), rect);
            }
        })
        .build(app)?;
    Ok(())
}

/// Pause / Resume (the pause shortcut): saved to `settings_file`. Nothing to pause until the app has started.
pub fn toggle_pause(app: &AppHandle, settings_file: &Path) {
    let Some(state) = app.try_state::<App>() else { return };
    state.pause(!state.settings().paused);
    if let Err(e) = settings::save(settings_file, &state.settings()) {
        state.add_notice(e);
    }
    refresh(app);
}

/// Brings the tooltip up to date with the app's state, and tells the popup and the setup window (they read the settings and the
/// status again).
pub fn refresh(app: &AppHandle) {
    let _ = app.emit_to(popup::LABEL, "settings-changed", ());
    let _ = app.emit_to("welcome", "settings-changed", ());
    let Some(state) = app.try_state::<App>() else { return };
    let paused = state.settings().paused;
    if let Some(tray) = app.tray_by_id(ID) {
        let _ = tray.set_tooltip(Some(tooltip(paused, &state.notices())));
    }
}

/// Paused, else the first notice, else checking. Windows keeps 127 UTF-16 units of a tooltip (tray-icon copies 128, no NUL).
fn tooltip(paused: bool, notices: &[String]) -> String {
    let text = match notices.first() {
        _ if paused => "Nitpicky: paused".to_string(),
        Some(n) => format!("Nitpicky: {n}"),
        None => "Nitpicky: checking".to_string(),
    };
    if text.encode_utf16().count() <= 127 {
        return text;
    }
    let mut units = 0;
    text.chars().take_while(|c| {
        units += c.len_utf16();
        units <= 126
    }).chain(['…']).collect()
}

/// The popup, by the tray icon (a second launch: the writer started the app again).
pub fn show_popup(app: &AppHandle) {
    popup::open(app, None);
}

/// The setup window (Welcome.svelte; the installer's window look, 520 wide): on first run (no settings file yet), and from
/// the popup's Settings, Models (Get models, Change model folder). Closing it saves the settings if there is no file yet (main.rs), so the first run shows it once.
pub fn show_welcome(app: &AppHandle) {
    show(app, "welcome", "Set up Nitpicky", (520.0, 560.0), "");
}

/// The same window, opened explicitly from Settings for model management, not first run.
pub fn show_models(app: &AppHandle) {
    show(app, "welcome", "Nitpicky settings", (520.0, 560.0), "#models");
}

/// Shows and focuses one of the normal windows, `<label>.html`. Made each time it is opened (closing it destroys it, and the
/// app runs on in the tray); main.rs shows it once its page has loaded, so it never flashes blank. On a helper thread: its
/// callers are main-thread handlers (the single-instance callback, the popup's commands), and building a webview window inside one can
/// deadlock (wry#583).
fn show(app: &AppHandle, label: &'static str, title: &'static str, (width, height): (f64, f64), route: &'static str) {
    if crate::quit::quitting() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            return;
        }
        let built = WebviewWindowBuilder::new(&app, label, WebviewUrl::App(format!("{label}.html{route}").into()))
            .title(title)
            .inner_size(width, height)
            .min_inner_size(400.0, 360.0)
            // Its own title bar (TitleBar.svelte); Windows keeps the shadow, the rounded corners, snap and the keyboard.
            .decorations(false)
            // Shrunk to the work area first (a 768 px screen at 125 % has about 566 px), so the title bar and Done stay on screen;
            // the pages scroll.
            .prevent_overflow()
            .center()
            .visible(false)
            .build();
        if let Err(e) = built {
            eprintln!("the {label} window couldn't be opened: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_long_tooltip_fits_windows_127_utf16_units() {
        let tip = super::tooltip(false, &["😀".repeat(100)]);
        assert!(tip.encode_utf16().count() <= 127 && tip.ends_with('…'), "{} units", tip.encode_utf16().count());
        assert_eq!(super::tooltip(true, &["x".into()]), "Nitpicky: paused");
    }
}
