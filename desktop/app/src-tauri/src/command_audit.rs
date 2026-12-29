//! A guard on which Tauri commands may run on the main thread. A plain `#[tauri::command] fn` runs there, and anything slow in it freezes every
//! window until it returns; `#[tauri::command(async)]` runs on a worker thread instead. Every plain one is listed here with why it is quick (it
//! reads or sets a value in memory, or moves or sizes a window, which has to be on the main thread anyway). A new plain command fails this test
//! until it is either made async or listed with its reason.

const FILES: &[(&str, &str)] = &[
    ("autostart.rs", include_str!("autostart.rs")),
    ("commands.rs", include_str!("commands.rs")),
    ("dictate.rs", include_str!("dictate.rs")),
    ("gpu_run.rs", include_str!("gpu_run.rs")),
    ("machine.rs", include_str!("machine.rs")),
    ("model_downloads.rs", include_str!("model_downloads.rs")),
    ("hub.rs", include_str!("hub.rs")),
    ("own_model.rs", include_str!("own_model.rs")),
    ("setup.rs", include_str!("setup.rs")),
    ("theme.rs", include_str!("theme.rs")),
    ("troubleshoot.rs", include_str!("troubleshoot.rs")),
];

/// The commands that stay on the main thread, and why.
const QUICK: &[(&str, &str)] = &[
    ("accept", "a few in-memory locks and a channel send; its order against the next click matters (listed in the audit: the Accept path is the revamp's)"),
    ("show_unsure", "one in-memory lock and a channel send"),
    ("card_layout", "sizes and places the card window"),
    ("card_close", "hides the card window"),
    ("card_next", "moves the card to the next fix"),
    ("card_hidden", "a flag"),
    ("close_panel", "hides the panel window"),
    ("layout", "sizes and places the panel window"),
    ("selbar_action", "hides the row and starts the check on a thread of its own (shortcut::check_with)"),
    ("selbar_layout", "sizes and places the selection row"),
    ("use_selected_text", "starts the check on a thread of its own (shortcut::check_with)"),
    ("voice_state", "one event"),
    ("word_layout", "sizes and places the word card"),
    ("word_close", "hides the word card"),
    ("close_selection", "closes the selection view, a lock and one event"),
    ("now", "a copy of the last count, in memory"),
    ("popup_close", "starts the fade; the window hides on a thread of its own"),
    ("open_setup", "starts the setup window on a thread of its own (tray::show)"),
    ("recent_app", "a copy of a name, in memory"),
    ("dictation_model_cancel", "a flag"),
    ("model_cancel", "a flag"),
    ("get_theme", "a copy of the look, in memory"),
];

/// Every plain `#[tauri::command]` function in `src`.
fn plain_commands(src: &str) -> Vec<String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut found = vec![];
    for (i, line) in lines.iter().enumerate() {
        if line.trim() == "#[tauri::command]" {
            let name = lines[i + 1..].iter().find_map(|l| l.trim().strip_prefix("pub fn ").or_else(|| l.trim().strip_prefix("fn "))).and_then(|rest| rest.split('(').next());
            found.extend(name.map(str::to_string));
        }
    }
    found
}

#[test]
fn every_command_that_runs_on_the_main_thread_is_listed_with_its_reason_and_the_slow_ones_are_async() {
    let mut plain: Vec<String> = FILES.iter().flat_map(|(_, src)| plain_commands(src)).collect();
    plain.sort();
    let mut listed: Vec<&str> = QUICK.iter().map(|(n, _)| *n).collect();
    listed.sort();
    assert_eq!(plain, listed, "a plain #[tauri::command] must be listed in QUICK with a reason, or made #[tauri::command(async)]");
}
