#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod cards;
#[cfg(test)]
mod command_audit;
mod commands;
mod dictate;
mod feedback;
mod follow;
mod gpu_check;
mod gpu_run;
mod link;
mod machine;
mod model_downloads;
mod models;
mod hub;
mod own_model;
mod place;
mod popup;
mod quit;
mod serve;
mod settings;
mod speech_models;
mod setup;
mod shortcut;
mod startup;
mod state;
mod theme;
mod timing;
mod tray;
mod troubleshoot;
mod voice;
mod words;
mod windows;

use commands::Panel;
use serve::{Desk, DeskStatus};
use settings::GrammarModel;
use state::App;
use std::sync::Arc;
use std::io::Write;
use std::path::PathBuf;
use tauri::webview::PageLoadEvent;
use tauri::{Emitter, Listener, Manager, PhysicalPosition, PhysicalSize, RunEvent};

static PILL_ERROR: std::sync::Once = std::sync::Once::new();

/// The extension's view of the running app: its status, and its model choice saved as the popup saves one, so the popup and the
/// tray follow.
struct DeskLink {
    app: tauri::AppHandle,
    file: PathBuf,
}

impl Desk for DeskLink {
    fn status(&self) -> DeskStatus {
        DeskStatus { machine: machine::saved_json(self.file.parent().unwrap_or(std::path::Path::new("."))), ..self.app.state::<App>().desk_status() }
    }

    fn choose(&self, model: GrammarModel) -> Result<DeskStatus, (u16, String)> {
        let status = self.app.state::<App>().choose(&self.file, model, |s| shortcut::reregister(&self.app, s));
        tray::refresh(&self.app);
        status.map(|s| DeskStatus { machine: machine::saved_json(self.file.parent().unwrap_or(std::path::Path::new("."))), ..s })
    }

    fn transcribe(&self, pcm: &[f32]) -> Result<String, (u16, String)> {
        // The first request after start loads the model (up to a minute of the extension's wait: it asks again on a 503).
        let rt = self.app.state::<Arc<dictate::Runtime>>();
        rt.inner().load_in_background(&self.app);
        rt.wait_for_speech(std::time::Duration::from_secs(60)).map_err(|why| (503, why))?;
        rt.transcribe(pcm)
    }

    fn tidy(&self, level: settings::CleanLevel, fixes: settings::Fixes, heard: &str) -> String {
        dictate::clean_text(&self.app, level, fixes, heard)
    }
}

/// One line on stdout (the tests read it), flushed.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// --test-pill: shows the pill at a fixed spot and prints `ready <pill hwnd>`.
fn show_test_pill(app: &tauri::AppHandle) {
    let Some(pill) = app.get_webview_window("pill") else { return };
    match windows::place(&pill, PhysicalPosition::new(1020, 150)).and_then(|_| pill.hwnd()) {
        Ok(hwnd) => say(&format!("ready {}", hwnd.0 as isize)),
        Err(e) => say(&format!("error: {e}")),
    }
}

fn main() {
    timing::start();
    // --speed-bench <threads>: the speed test alone, in this process (machine.rs runs it in a child: the models own the app's ONNX Runtime environment).
    let mut raw = std::env::args().skip(1);
    if raw.next().as_deref() == Some(machine::CHILD_FLAG) {
        std::process::exit(machine::child(raw.next().and_then(|t| t.parse().ok()).unwrap_or(1)));
    }
    // --test-pill: only the pill, at a fixed spot; prints `ready <pill hwnd>` once its page has loaded and
    // `pill-clicked` for each click its page reports (tests/focus.rs).
    // A nitpicky: link start is a plain launch (setup::without_link): no flag comes through a link.
    let args = setup::without_link(std::env::args().collect());
    let test_pill = args.iter().any(|a| a == "--test-pill");
    // --test-report-layout: the panel prints its buttons' centres on stdout (tests/panel.rs clicks them).
    let report_layout = args.iter().any(|a| a == "--test-report-layout");
    // --settings <path>: a settings file other than %APPDATA%\nitpicky\settings.json (tests, a trial run).
    let settings_file = match args.iter().position(|a| a == "--settings") {
        Some(i) => PathBuf::from(args.get(i + 1).expect("--settings needs a path")),
        None => settings::default_path(),
    };
    // --port <n>: the gate's port instead of the first free of state::PORTS (0: any free one; the UI tests).
    let port = args.iter().position(|a| a == "--port").map_or_else(state::choose_port, |i| args.get(i + 1).and_then(|p| p.parse().ok()).expect("--port needs a number"));
    // --underline-apps <a.exe,b.exe>: underlines for these apps instead of Notepad and Word (tests/overlay.rs: the fixture);
    // each line drawn is printed as `underline <x> <y> <width>`.
    let underline_test = args.iter().position(|a| a == "--underline-apps").map(|i| args.get(i + 1).expect("--underline-apps needs a list"));
    let underline_apps: Vec<String> = match underline_test {
        Some(list) => list.split(',').map(str::to_lowercase).collect(),
        None => windows::UNDERLINE_APPS.map(String::from).to_vec(),
    };
    let report_underlines = underline_test.is_some();
    // --open-popup: the tray popup at startup, at the tray's corner (a trial run; with --test-pill, tests/popup.rs: it prints
    // `popup <hwnd>` once the window shows).
    // So does the writer's own start of the app: it shows what is still loading.
    let open_popup = args.iter().any(|a| a == "--open-popup") || setup::popup_at_start(&std::env::args().collect::<Vec<_>>(), setup::opens_at_start(&args, settings_file.exists()));
    let measure_speed = !test_pill && !args.iter().any(|a| a == "--test-run");
    // The setup window (tray::show_welcome) on first run (no settings file yet) including after installation:
    // setup::opens_at_start.
    let first_run = setup::opens_at_start(&args, settings_file.exists());
    let welcome_file = settings_file.clone();
    let mut builder = tauri::Builder::default();
    // Not in --test-pill runs: the test app must start even while the real one runs.
    if !test_pill {
        // A second launch shows the first one's popup (nothing after an update or for a nitpicky: link), then exits. Not in a UI
        // test's run (--test-run, tests/ui/mod.rs): it starts beside the writer's own app.
        if !args.iter().any(|a| a == "--test-run") {
            builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| match setup::second_launch(&args) {
                setup::Launch::Popup => tray::show_popup(app),
                setup::Launch::Quiet => {}
            }));
        }
        builder = builder.plugin(shortcut::plugin(settings_file.clone()));
    }
    builder
        .setup(move |app| {
            if test_pill {
                // On stdout for tests/focus.rs.
                app.listen("pill-clicked", |_| say("pill-clicked"));
                let scale = app.primary_monitor()?.map_or(1.0, |m| m.scale_factor());
                windows::make_floating(app.handle(), "pill", "pill.html", place::Size::Compact.px(scale))?;
                // Shown by its page load (below), once the page is up.
                if open_popup {
                    popup::make(app.handle())?;
                }
                if first_run {
                    tray::show_welcome(app.handle());
                }
                return Ok(());
            }
            // Shown, moved and hidden on each update; sized for its monitor then. The overlay first: the later windows start above it.
            let overlay = windows::make_floating(app.handle(), "overlay", "overlay.html", PhysicalSize::new(100, 100))?;
            let win = windows::make_floating(app.handle(), "panel", "panel.html", PhysicalSize::new(place::panel_width(1.0) as u32, 120))?;
            let pill = windows::make_floating(app.handle(), "pill", "pill.html", place::Size::Compact.px(1.0))?;
            let located = underline_apps.clone();
            // The selection row (cards.rs says when it shows): above the pill and the panel's page windows, under the card.
            let selbar = windows::make_floating(app.handle(), "selbar", "selbar.html", PhysicalSize::new(300, 40))?;
            let wordcard = windows::make_floating(app.handle(), "wordcard", "wordcard.html", PhysicalSize::new(place::word_width(1.0) as u32, 200))?;
            // The dictation bar (dictate.rs): shown while listening, above the pill and the panel's windows, under the card.
            windows::make_floating(app.handle(), "dictation", "dictation.html", PhysicalSize::new(236, 52))?;
            app.manage(Arc::new(dictate::Runtime::new()));
            // The suggestion card, above the others: created last (hover.rs and cards.rs say when it opens).
            let card = windows::make_floating(app.handle(), "card", "card.html", PhysicalSize::new(place::card_width(1.0) as u32, 200))?;
            let overlay = Arc::new(windows::Overlay::new(overlay, [pill.hwnd()?.0 as isize, win.hwnd()?.0 as isize], underline_apps, report_underlines)?);
            app.manage(overlay.clone());
            let themer = Arc::new(theme::Themer::new());
            app.manage(themer.clone());
            let card = Arc::new(windows::Card::new(card)?);
            app.manage(card.clone());
            let wordcard = Arc::new(windows::WordCard::new(wordcard)?);
            app.manage(wordcard.clone());
            let selbar = Arc::new(windows::SelBar::new(selbar));
            app.manage(selbar.clone());
            app.manage(Arc::new(voice::Voice::new(Arc::new(voice::AppSink(app.handle().clone())))));
            // Read aloud on: the voice loads a moment after start, so the first click has nothing left to wait for.
            voice::warm_after_start(app.handle().clone());
            let panel = Arc::new(Panel::new(win, pill.hwnd()?.0 as isize, report_layout)?);
            let handle = app.handle().clone();
            let for_cards: follow::ChecksNow = Box::new(move || handle.try_state::<App>().and_then(|a| a.checks()));
            // Word lookup: the detector runs only while the setting is on.
            let handle = app.handle().clone();
            let lookup_on: cards::Flag = Box::new(move || handle.try_state::<App>().is_some_and(|a| a.settings().word_lookup));
            // A selection starting or ending places the pill again, with the update it was last placed for (set below, once the pill exists).
            let replace: Arc<std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>> = Arc::default();
            let again = replace.clone();
            let on_selection: Box<dyn Fn() + Send + Sync> = Box::new(move || {
                // On a thread of its own: the covers check waits on the app (up to 300 ms), and this is the poll's thread.
                let again = again.clone();
                std::thread::spawn(move || again.get().map_or((), |f| f()));
            });
            let cards = cards::Cards::start(card, overlay.clone(), selbar, panel.clone(), wordcard, lookup_on, for_cards, on_selection);
            app.manage(cards.clone());
            // Wide (the word count after the numbers) with the setting on, and for a selection: its count shows then, as the extension's pill does.
            let handle = app.handle().clone();
            let wide = move || place::wide_pill(handle.try_state::<App>().is_some_and(|a| a.settings().always_word_count), handle.try_state::<Arc<cards::Cards>>().is_some_and(|c| c.selecting()));
            // The mic beside the count (Dictation on): while the pill is hovered or focused, and while dictating. The pill is placed again when that changes.
            let handle = app.handle().clone();
            let mic = move || handle.try_state::<App>().is_some_and(|a| handle.try_state::<Arc<dictate::Runtime>>().is_some_and(|rt| rt.wants_mic(a.settings().dictation.on)));
            let pill = Arc::new(windows::Pill::new(pill, Box::new(wide), Box::new(mic))?);
            app.manage(dictate::PillAgain(replace.clone()));
            app.manage(panel.clone());
            // The pill, the lines and the panel follow the writer's window at once, and the lines its text's scrolling; once it
            // stops, the exact place (a move's: printed under --underline-apps).
            let handle = app.handle().clone();
            let checks: follow::ChecksNow = Box::new(move || handle.try_state::<App>().and_then(|a| a.checks()));
            let follow = Arc::new(follow::Follow::start(pill.clone(), overlay.clone(), panel.clone(), located.clone(), checks, report_underlines));
            // The pill's placement for an adopted update, and the panel's anchor with it; the last update is kept (and the placement made under
            // its lock) so a selection can place the pill again.
            let last: Arc<std::sync::Mutex<Option<nitpicky_win::session::Update>>> = Arc::default();
            // The first check can finish before the webview subscribes. Replay under the same lock as
            // live updates, off the event thread (a placement can be waiting for that thread).
            let (snapshot, target) = (last.clone(), app.handle().clone());
            app.listen("pill-ready", move |_| {
                let (snapshot, target) = (snapshot.clone(), target.clone());
                std::thread::spawn(move || {
                    let kept = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(u) = kept.as_ref() {
                        let _ = target.emit_to("pill", "update", u);
                    }
                });
            });
            let put_pill: Arc<dyn Fn(&nitpicky_win::session::Update, &dyn Fn(nitpicky_win::field::Rect) -> Option<bool>) + Send + Sync> = {
                let (follow, panel) = (follow.clone(), panel.clone());
                Arc::new(move |u, covers| {
                    let spot = pill.spot(u, covers);
                    follow.draw(u, |now| {
                        let placed = pill.put(u, spot, now).unwrap_or_else(|e| {
                            // Once: it would repeat on every update.
                            PILL_ERROR.call_once(|| eprintln!("the pill couldn't be shown or moved: {e}"));
                            None
                        });
                        // Under the same lock: the panel follows the window from this place.
                        panel.on_update(u, placed, u.window.map(|w| nitpicky_win::field::Window { hwnd: w.hwnd, rect: now }));
                    });
                })
            };
            let (again, put, handle) = (last.clone(), put_pill.clone(), app.handle().clone());
            let _ = replace.set(Box::new(move || {
                let kept = again.lock().unwrap_or_else(|e| e.into_inner());
                let (Some(u), Some(checks)) = (kept.as_ref(), handle.try_state::<App>().and_then(|a| a.checks())) else { return };
                put(u, &*checks.coverage());
            }));
            let toggle = panel.clone();
            let handle = app.handle().clone();
            // Printed too, for tests/pill.rs. With a selection (the pill's selection mode) a click opens the panel's selection view,
            // as the check shortcut does; an open panel closes as before.
            app.listen("pill-clicked", move |_| {
                say("pill-clicked");
                if !toggle.is_open() && cards.selecting() {
                    shortcut::check_with(&handle, None, false);
                } else {
                    toggle.toggle();
                }
            });
            // Hidden until the tray icon is clicked (or --open-popup, once its page has loaded).
            popup::make(app.handle())?;
            tray::build(app.handle())?;
            timing::note("tray ready");
            app.manage(commands::SettingsFile(settings_file.clone()));
            // The speed test (machine.rs), once, a while after start and in a quiet moment so it doesn't compete with the models loading; not in a test's run.
            if measure_speed {
                let dir = settings_file.parent().map(PathBuf::from).unwrap_or_default();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    // Not at login's busiest moment, not on battery saver, and not kept if the machine got busy meanwhile (machine::startup_test).
                    machine::startup_speed_test(&dir);
                });
            }
            // Never in the way of the checks: they start below meanwhile.
            if first_run {
                tray::show_welcome(app.handle());
            }
            // Starting the server and loading the grammar take a few seconds: the tray is up meanwhile.
            let handle = app.handle().clone();
            let reports = Arc::new(feedback::Pending::default());
            app.manage(reports.clone());
            std::thread::spawn(move || {
                let (mut settings, notice) = settings::load(&settings_file);
                settings::apply_locale_default(&mut settings, &settings::user_locale()); // The dialect, from the system language, shown once
                let dir = settings_file.parent().map(PathBuf::from).unwrap_or_default();
                let (rewriter, dictation) = (settings.rewrite_enabled, settings.dictation.on);
                let steps = [(settings.check_writing, startup::GRAMMAR), (true, startup::SERVER), (rewriter, startup::REWRITER), (dictation, startup::DICTATION)];
                startup::begin(dir.clone(), steps.into_iter().filter(|(on, _)| *on).map(|(_, name)| name));
                // Here, off the main thread: the plugin registers there and waits for it.
                let refused = shortcut::register(&handle, &settings);
                themer.set(&handle, settings.theme);
                let emitter = handle.clone();
                let lines = overlay.clone();
                let underline_apps = located.clone();
                let state = App::start(settings, located, port, move |u, covers| {
                    let u = &follow.adopt(u);
                    // The look first: a new field's pill is drawn in it.
                    themer.on_update(&emitter, u);
                    // Opt-in sharing: the accepts whose fix is in now, to the overlay page alone (the sentence isn't masked yet).
                    for e in reports.settle(&u.items.iter().map(|i| i.id).collect::<Vec<_>>(), u.notice.as_deref()) {
                        let _ = emitter.emit_to("overlay", "feedback", e);
                    }
                    commands::seen(u);
                    // Alt+Enter and Alt+J are ours only while a checked field has focus (the pill shows for it) and has a suggestion; in any other app they are left alone.
                    let underlined = u.field.as_ref().is_some_and(|f| underline_apps.iter().any(|a| a.eq_ignore_ascii_case(&f.app)));
                    shortcut::focus(&emitter, shortcut::Want::of(place::pill_shows(u), underlined, u.items.len()));
                    if report_underlines {
                        say("update");
                    }
                    // Placed under the follow lock with the window's place then; the covers search outside it.
                    follow.draw(u, |now| lines.on_update(u, now));
                    let mut kept = last.lock().unwrap_or_else(|e| e.into_inner());
                    *kept = Some(u.clone());
                    let _ = emitter.emit("update", u);
                    put_pill(u, covers);
                });
                if let Some(n) = notice {
                    state.add_notice(n);
                }
                // On stdout too, for tests/shortcut.rs.
                for n in &refused {
                    say(&format!("notice: {n}"));
                }
                state.set_shortcut_notices(refused);
                // Managed before anything loads, so the popup and the settings work from the first moment.
                handle.manage(state);
                // Not in a test's run: a test must not write the writer's timings, or touch the sign-in entry.
                if measure_speed {
                    handle.state::<App>().record_check_times(dir);
                    if let Ok(exe) = std::env::current_exe() {
                        autostart::refresh(autostart::RUN_KEY, autostart::VALUE_NAME, &exe);
                    }
                }
                handle.state::<App>().set_desk(Arc::new(DeskLink { app: handle.clone(), file: settings_file.clone() }));
                handle.state::<App>().load();
                // With Dictation on, the speech model loads now, so the first dictation doesn't wait for it.
                let rt = handle.state::<Arc<dictate::Runtime>>().inner().clone();
                if dictation {
                    rt.load_in_background(&handle);
                }
                tray::refresh(&handle);
                // The model server loads the rewriter by itself, and the speech model has its own thread: their steps are settled as they end.
                let app = handle.clone();
                std::thread::spawn(move || {
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(300);
                    let ask = |name, ready: &dyn Fn() -> Option<bool>| {
                        if startup::loading(name) {
                            if let Some(ok) = ready().or((std::time::Instant::now() > until).then_some(false)) {
                                startup::settle(name, ok);
                            }
                        }
                    };
                    while !startup::steps().is_empty() {
                        ask(startup::DICTATION, &|| rt.loaded());
                        ask(startup::REWRITER, &|| app.state::<App>().model_loaded(state::REWRITER_ID));
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                });
                // While lines are up, a relocate now and then (it sends an update only when one moved): text that moved with no scroll
                // event (window moves and scrolls: follow.rs).
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    // The grammar models failed on the graphics card: back to the processor (state.rs `card_failed`). Not while a card check is running.
                    if !gpu_check::checking() {
                        if let (Some(why), Some(app)) = (nitpicky_engine::take_gpu_error(), handle.try_state::<App>()) {
                            app.card_failed(&why);
                        }
                    }
                    if overlay.following() {
                        if let Some(c) = handle.try_state::<App>().and_then(|a| a.checks()) {
                            c.relocate();
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::accept,
            commands::dismiss,
            commands::show_unsure,
            commands::add_word,
            commands::never_box,
            commands::close_panel,
            commands::field_text_now,
            commands::card_layout,
            commands::card_close,
            commands::card_next,
            commands::card_hidden,
            commands::selbar_action,
            commands::selbar_layout,
            commands::use_selected_text,
            commands::word_layout,
            commands::word_close,
            commands::swap_word,
            commands::read_aloud,
            commands::stop_reading,
            commands::voice_ready,
            commands::voice_state,
            commands::layout,
            commands::replace_selection,
            commands::copy_text,
            commands::open_link,
            commands::report_facts,
            troubleshoot::troubleshoot,
            troubleshoot::troubleshoot_check,
            troubleshoot::troubleshoot_retry,
            troubleshoot::open_microphone_settings,
            commands::selection_field_text,
            commands::add_citation,
            commands::rewrite_selection,
            commands::rewrite_more_selection,
            commands::stop_rewrite,
            commands::close_selection,
            dictate::dictate_toggle,
            dictate::pill_hover,
            dictate::dictate_stop,
            dictate::dictate_cancel,
            dictate::dictate_undo,
            dictate::dictation_devices,
            dictate::dictation_models,
            dictate::dictation_model_get,
            dictate::dictation_model_cancel,
            dictate::dictation_model_remove,
            commands::get_settings,
            commands::save_settings,
            commands::feedback_sent,
            commands::feedback_sent_add,
            commands::feedback_sent_clear,
            commands::status,
            commands::recent_app,
            commands::now,
            commands::popup_close,
            commands::open_setup,
            autostart::get_autostart,
            autostart::set_autostart,
            commands::quit_app,
            gpu_run::gpu_cards,
            gpu_run::gpu_check,
            machine::machine_info,
            machine::speed_test,
            theme::get_theme,
            model_downloads::model_get,
            model_downloads::model_cancel,
            hub::hub_search,
            hub::hub_files,
            hub::hub_get,
            own_model::own_choose,
            own_model::own_use,
            own_model::own_remove,
            setup::pick_folder,
            setup::open_notepad
        ])
        .on_page_load(move |webview, payload| {
            let label = webview.label();
            if label == "popup" && open_popup && payload.event() == PageLoadEvent::Finished {
                popup::open(webview.app_handle(), None);
                if test_pill {
                    // tests/popup.rs: the pill shows only now, with the popup in front.
                    match webview.window().hwnd() {
                        Ok(hwnd) => say(&format!("popup {}", hwnd.0 as isize)),
                        Err(e) => say(&format!("error: {e}")),
                    }
                    show_test_pill(webview.app_handle());
                }
                return;
            }
            if label == "welcome" && payload.event() == PageLoadEvent::Finished {
                let Some(w) = webview.app_handle().get_webview_window(label) else { return };
                let _ = w.show();
                let _ = w.set_focus();
                if test_pill {
                    match w.hwnd() {
                        Ok(hwnd) => say(&format!("welcome {}", hwnd.0 as isize)),
                        Err(e) => say(&format!("error: {e}")),
                    }
                }
                return;
            }
            if test_pill && !open_popup && label == "pill" && payload.event() == PageLoadEvent::Finished {
                show_test_pill(webview.app_handle());
            }
        })
        // The first-run window closing (Done, Close, Alt+F4) saves the settings, so it shows once (the defaults when the app
        // hasn't started yet: nothing could be changed then). Off the main thread: a save in progress may be restarting the checks.
        .on_window_event(move |window, event| {
            // The popup closes when it loses focus (a click elsewhere), and is hidden, not destroyed, when closed any other way.
            if window.label() == popup::LABEL {
                match event {
                    tauri::WindowEvent::Focused(false) => popup::blurred(window.app_handle()),
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        popup::close(window.app_handle());
                    }
                    _ => {}
                }
            }
            if window.label() == "welcome" && matches!(event, tauri::WindowEvent::Destroyed) {
                let (app, path) = (window.app_handle().clone(), welcome_file.clone());
                // Count even the interval before this worker runs towards Quit's flush.
                let writing = settings::writing();
                std::thread::spawn(move || {
                    quit::save_welcome(&app, &path);
                    drop(writing);
                    if test_pill {
                        say(&format!("welcome closed, saved: {}", path.exists()));
                    }
                });
            }
        })
        .build(tauri::generate_context!())
        .expect("the app failed to start")
        .run(|app, event| match event {
            // The last window closing: the app lives on in the tray. (app.exit has a code and goes through.)
            RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            // The popup's Quit never gets here (quit::begin ends the process itself); Windows shutting down does: the same stop, within quit::LIMIT.
            RunEvent::Exit => quit::on_exit(app),
            _ => {}
        });
}
