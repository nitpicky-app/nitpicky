//! The running app: the model server (`Supervisor`) and the checks inside other apps (`run::Handle`), kept in Tauri's state.

use crate::troubleshoot::{Failure, Part};
use crate::startup;
use crate::gpu_check::{GpuVerdict, Runner, Section};
use crate::models;
use crate::serve::{Careful, Correct, Desk, DeskStatus, DictationStatus, ModelState, Routes};
use crate::settings::{self, local_dir, GrammarModel, Settings};
use nitpicky_engine::edits::Suggestion;
use nitpicky_engine::memory::clean_word;
use nitpicky_engine::{Ignored, RuleSet};
use nitpicky_engine::rewrite::{Options, Rewritten};
use nitpicky_server::{bare_gate, Gate, Local, Mode, ServerConfig, Status, Supervisor};
use nitpicky_win::apply::ApplyError;
use nitpicky_win::field::Rect;
use nitpicky_win::run::{self, Config, Handle};
use nitpicky_win::policy::BoxId;
use nitpicky_win::select::Selected;
use nitpicky_win::selwatch::Sel;
use nitpicky_win::session::{Item, Update};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::spawn;
use std::time::Duration;

/// The careful stage's server: the gate on the public port.
pub fn server_url() -> String {
    format!("http://127.0.0.1:{}", PORT.load(std::sync::atomic::Ordering::Relaxed))
}
static PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(PORTS[0]);
/// The gate's ports, in order; the extension looks on the same ones (background.js). 8080 is llama-server's default, so the writer's own is found there.
pub const PORTS: [u16; 3] = [8080, 18080, 28080];
/// The port for this run: the first free one, or 8080 if the writer's own llama-server is what holds it (it is used, Mode::External). None free: 8080, and
/// the notice says it is taken.
pub fn choose_port() -> u16 {
    let own = |port: u16| nitpicky_engine::server::Server::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(1)).models().is_ok();
    let port = first_port(|p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok(), own);
    PORT.store(port, std::sync::atomic::Ordering::Relaxed);
    port
}
fn first_port(free: impl Fn(u16) -> bool, own: impl Fn(u16) -> bool) -> u16 {
    PORTS.into_iter().find(|&p| free(p) || (p == PORTS[0] && own(p))).unwrap_or(PORTS[0])
}
/// How long quitting waits for the checks to stop (`App::quit`): an accept in flight finishes in that time, a long check doesn't hold it.
const QUIT_GRACE: Duration = Duration::from_millis(250);

/// What the app asks of the running checks: `run::Handle`, or a test's stand-in. Shared (`App::checks`) so the slow calls
/// (the selection's) run outside the state lock.
pub trait Checks: Send + Sync {
    fn accept(&self, id: u64);
    fn dismiss(&self, id: u64);
    /// `Handle::unsure`: the fixes the engine isn't sure of, shown or hidden.
    fn unsure(&self, on: bool);
    fn pause(&self, on: bool);
    fn set_never(&self, never: Vec<String>);
    /// `Handle::set_apps_on`: "Check new apps by default" (false = `skip_new`) and the apps turned on.
    fn set_apps_on(&self, skip_new: bool, allow: Vec<String>);
    /// `Handle::set_boxes`: the single boxes turned off ("Never check this box").
    fn set_boxes(&self, boxes: Vec<BoxId>);
    /// `Handle::set_rules`: the rules the next checks run under.
    fn set_rules(&self, rules: RuleSet);
    /// `Handle::forget_dismissed`: a dismissal was taken back, so what the session hid by its own key shows again.
    fn forget_dismissed(&self);
    /// `Handle::relocate`: the items' rects again, for the underlines.
    fn relocate(&self);
    /// `Handle::window_moved`: the field's exact place after its window moved (follow.rs).
    fn window_moved(&self);
    /// `Handle::scrolled`: the field's text may have scrolled (follow.rs); the lines move with it.
    fn scrolled(&self);
    /// `Handle::scroll_settled`: the field's text has stopped scrolling (follow.rs).
    fn scroll_settled(&self);
    /// `Handle::covers_control`, for the thread that places the pill.
    fn coverage(&self) -> Covers;
    /// `Handle::caret`: where the caret is in the newest read's text (cards.rs, after a click).
    fn caret(&self) -> Option<usize> {
        None
    }
    /// `Handle::selection_span`: where the selection is in the newest read's text (characters), for the pill's count of the suggestions in it.
    fn selection_span(&self) -> Option<(usize, usize)> {
        None
    }
    /// `Handle::text`: the newest read's text, for the panel's Stats tab.
    fn text(&self) -> Option<String> {
        None
    }
    /// `Handle::peek_selection`: what the focused field's selection is and where (cards.rs, every 200 ms): a TextPattern read, never a
    /// copy. None here: nothing to see.
    fn peek_selection(&self) -> Option<Sel> {
        None
    }
    /// `Handle::selection_by_copy`: the selection read through Ctrl+C, only from the writer's click on "Use selected text".
    fn selection_by_copy(&self) -> Result<Selected, String> {
        Err("no copy here".into())
    }
    /// The selection shortcut's: `Handle::selection`, `check_text`, `rewrite_as`, `replace_selection`. Each blocks.
    fn selection(&self) -> Result<Selected, String>;
    fn check_text(&self, text: &str) -> Result<Vec<Suggestion>, String>;
    fn rewrite_as(&self, text: &str, opts: Options) -> Result<Rewritten, String>;
    fn cancel_rewrite(&self);
    fn replace_selection(&self, sel: &Selected, text: &str) -> Result<(), ApplyError>;
    /// `Handle::field_text` and `append_to_field`: Add citation's reads and writes at the end of the selection's field.
    fn field_text(&self, _: &Selected) -> Result<String, String> {
        Err("no field text here".into())
    }
    fn append_to_field(&self, _: &Selected, _: &str) -> Result<(), ApplyError> {
        Err(ApplyError::NotFocused)
    }
}

/// Whether the pill at a spot would cover one of the app's controls; None when the checks can't say.
pub type Covers = Box<dyn Fn(Rect) -> Option<bool> + Send>;

impl Checks for Handle {
    fn peek_selection(&self) -> Option<Sel> {
        Handle::peek_selection(self)
    }
    fn selection_by_copy(&self) -> Result<Selected, String> {
        Handle::selection_by_copy(self)
    }
    fn caret(&self) -> Option<usize> {
        Handle::caret(self)
    }
    fn text(&self) -> Option<String> {
        Handle::text(self)
    }
    fn selection_span(&self) -> Option<(usize, usize)> {
        Handle::selection_span(self)
    }
    fn accept(&self, id: u64) {
        Handle::accept(self, id)
    }
    fn dismiss(&self, id: u64) {
        Handle::dismiss(self, id)
    }
    fn unsure(&self, on: bool) {
        Handle::unsure(self, on)
    }
    fn pause(&self, on: bool) {
        Handle::pause(self, on)
    }
    fn set_never(&self, never: Vec<String>) {
        Handle::set_never(self, never)
    }
    fn set_apps_on(&self, skip_new: bool, allow: Vec<String>) {
        Handle::set_apps_on(self, skip_new, allow)
    }
    fn set_boxes(&self, boxes: Vec<BoxId>) {
        Handle::set_boxes(self, boxes)
    }
    fn set_rules(&self, rules: RuleSet) {
        Handle::set_rules(self, rules)
    }
    fn forget_dismissed(&self) {
        Handle::forget_dismissed(self)
    }
    fn relocate(&self) {
        Handle::relocate(self)
    }
    fn window_moved(&self) {
        Handle::window_moved(self)
    }
    fn scrolled(&self) {
        Handle::scrolled(self)
    }
    fn scroll_settled(&self) {
        Handle::scroll_settled(self)
    }
    fn coverage(&self) -> Covers {
        let c = Handle::coverage(self);
        Box::new(move |spot| c.covers_control(spot))
    }
    fn selection(&self) -> Result<Selected, String> {
        Handle::selection(self)
    }
    fn check_text(&self, text: &str) -> Result<Vec<Suggestion>, String> {
        Handle::check_text(self, text)
    }
    fn rewrite_as(&self, text: &str, opts: Options) -> Result<Rewritten, String> {
        Handle::rewrite_as(self, text, opts)
    }
    fn cancel_rewrite(&self) {
        Handle::cancel_rewrite(self)
    }
    fn replace_selection(&self, sel: &Selected, text: &str) -> Result<(), ApplyError> {
        Handle::replace_selection(self, sel, text)
    }
    fn field_text(&self, sel: &Selected) -> Result<String, String> {
        Handle::field_text(self, sel)
    }
    fn append_to_field(&self, sel: &Selected, text: &str) -> Result<(), ApplyError> {
        Handle::append_to_field(self, sel, text)
    }
}

type StartChecks = Box<dyn Fn(&Settings) -> Result<(Box<dyn Checks>, Receiver<Update>), String> + Send + Sync>;
/// The emit callback and the generation of the checks allowed to use it: a restart bumps it, so a late update from the old
/// checks can't overwrite the new ones'.
type Emit = Arc<Mutex<(u64, Box<dyn Fn(&Update, &dyn Fn(Rect) -> Option<bool>) + Send>)>>;

pub struct App {
    /// In an Arc so quitting can take it on a helper thread. Never held through anything slow (starting or stopping the
    /// server or the checks, an HTTP call): the tray and the commands take it on Tauri's main thread.
    inner: Arc<Mutex<Inner>>,
    /// One restart at a time.
    restart: Mutex<()>,
    /// One settings save at a time.
    saving: Mutex<()>,
    emit: Emit,
    /// The items of the newest update that had any (a recheck sends none while the panel keeps showing the last): what Dismiss and Add to
    /// dictionary read the item's words and key from.
    shown: Arc<Mutex<Vec<Item>>>,
    /// The box identity of the field the newest update was about (None: no field, or no identity to trust): what "Never check this box" keeps.
    shown_box: Arc<Mutex<Option<BoxId>>>,
    start_checks: StartChecks,
    /// The gate's port: 8080, or a test's.
    port: u16,
    /// The extension's sentence check, behind the model server's gate.
    correct: Arc<Correct>,
    /// The extension's careful check (the 12B), behind the same gate: on while the server has the 12B.
    careful: Arc<Careful>,
    /// The extension's status and model choice, behind the same gate (main.rs sets it once the app is managed).
    desk: Arc<OnceLock<Arc<dyn Desk>>>,
}

struct Inner {
    settings: Settings,
    /// In an Arc so the selection's calls can run outside the lock; stopped when the last clone goes.
    checks: Option<Arc<dyn Checks>>,
    /// In an Arc so `server_status` can call it outside the lock.
    server: Option<Arc<Supervisor>>,
    /// The gate for the extension's check alone, while there is no llama-server to put one in front of.
    gate: Option<Gate>,
    /// The model the checks started with: Standard after a fallback, None when none started.
    running: Option<GrammarModel>,
    /// Why the checks aren't running.
    checks_notice: Option<String>,
    /// Why the model server isn't running, or what it can't do.
    server_notice: Option<String>,
    /// The shortcuts that couldn't be registered.
    shortcuts: Vec<String>,
    /// Anything else (the settings file's notice).
    other: Vec<String>,
    /// A graphics card check is running (`gpu_check`): the status says so.
    gpu_checking: bool,
}

impl App {
    /// The app with nothing running yet: its settings can be read and changed at once, and `load` starts the rest. `emit` gets each
    /// update with the running checks' `covers_control`.
    /// `underline_apps`: the apps whose fixes are located on screen (their underlines); elsewhere the checks never ask.
    /// `port`: where the model server's gate listens (0: any free port, for tests; the checks' own requests still go to `server_url`).
    pub fn start(settings: Settings, underline_apps: Vec<String>, port: u16, emit: impl Fn(&Update, &dyn Fn(Rect) -> Option<bool>) + Send + 'static) -> App {
        App::new(settings, port, emit, Box::new(move |s: &Settings| start_handle(s, &underline_apps)))
    }

    #[cfg(test)]
    fn with(settings: Settings, port: u16, emit: impl Fn(&Update, &dyn Fn(Rect) -> Option<bool>) + Send + 'static, start_checks: StartChecks) -> App {
        let app = App::new(settings, port, emit, start_checks);
        app.load();
        app
    }

    fn new(settings: Settings, port: u16, emit: impl Fn(&Update, &dyn Fn(Rect) -> Option<bool>) + Send + 'static, start_checks: StartChecks) -> App {
        let correct = Arc::new(Correct::new(&models::quick(&settings), grammar_threads()));
        let careful = Arc::new(Careful::with_spelling(&server_url(), correct.clone()));
        let desk: Arc<OnceLock<Arc<dyn Desk>>> = Arc::default();
        careful.set_available(false); // until `load` has the server
        let inner = Inner { settings, checks: None, server: None, gate: None, running: None, checks_notice: None, server_notice: None, shortcuts: vec![], other: vec![], gpu_checking: false };
        let emit: Emit = Arc::new(Mutex::new((0, Box::new(emit))));
        App { inner: Arc::new(Mutex::new(inner)), restart: Mutex::new(()), saving: Mutex::new(()), emit, shown: Arc::default(), shown_box: Arc::default(), start_checks, port, correct, careful, desk }
    }

    /// Starts the model server (when the model folder exists) and the checks, side by side: each takes seconds, and the checks work without the
    /// server. Either failing is a notice, not an error. A change of the settings meanwhile waits for this, as for a restart.
    pub fn load(&self) {
        let _one = self.restart.lock().unwrap_or_else(|e| e.into_inner());
        let settings = self.settings();
        std::thread::scope(|s| {
            s.spawn(|| {
                self.start_server_now(&settings);
                startup::settle(startup::SERVER, self.lock().server.is_some());
            });
            let (checks, notice, running) = self.new_checks(&settings);
            let ok = checks.is_some();
            self.install_checks(checks, notice, running);
            startup::settle(startup::GRAMMAR, ok);
        });
    }

    /// Returns once nothing is starting or restarting.
    pub fn settled(&self) {
        drop(self.restart.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// A model on the model server (`REWRITER_ID`, `GRAMMAR_ID`): Some(true) once it is loaded, Some(false) when it can't be, None while it isn't yet.
    pub fn model_loaded(&self, model: &str) -> Option<bool> {
        if !self.has_server() {
            return Some(false);
        }
        match self.server_status()?.models?.iter().find(|(id, _)| id.contains(model)).map(|(_, state)| state.as_str()) {
            Some("loaded") => Some(true),
            Some("failed") | None => Some(false),
            _ => None,
        }
    }

    /// Loads a model that waits for its first sentence (the 12B).
    pub fn load_model(&self, model: &str) {
        let Some(server) = self.lock().server.clone() else { return };
        if let Some((id, _)) = server.status().models.into_iter().flatten().find(|(id, at)| id.contains(model) && at == "unloaded") {
            server.load(&id);
        }
    }

    /// What didn't start, with its reason in the notices' words, until it works (Home's rows and the troubleshooting pages). `models`: the model
    /// server's own list (`Status::models`). Never a part that is switched off, nor the rewriter while its server is down.
    pub fn failures(&self, models: Option<&[(String, String)]>) -> Vec<Failure> {
        let (managed, exited) = self.lock().server.clone().map_or((false, None), |s| (s.mode() == Mode::Managed, s.exited()));
        let inner = self.lock();
        let s = &inner.settings;
        if inner.gpu_checking {
            return vec![]; // the check stops the parts itself, and starts them again
        }
        let said = |n: &String| if inner.checks.is_none() { n.replace(QUICK_STILL_WORK, "") } else { n.clone() };
        let mut all = vec![];
        if let Some(why) = inner.checks_notice.as_ref().filter(|_| s.check_writing && inner.running != Some(s.grammar_model)) {
            all.push(Failure { part: Part::Grammar, why: said(why) });
        }
        match &inner.server_notice {
            Some(why) if inner.server.is_none() && (s.rewrite_enabled || s.careful()) => all.push(Failure { part: Part::Server, why: said(why) }),
            _ => {
                let more = server_failures(s, managed, exited, models).into_iter().filter(|f| !all.iter().any(|a: &Failure| a.part == f.part)).collect::<Vec<_>>();
                all.extend(more);
            }
        }
        all
    }

    /// The troubleshooting page's "Try to start again" for the model server. Its reason when it doesn't start.
    pub fn retry_server(&self) -> Result<(), String> {
        self.start_again(Restart { checks: false, server: true });
        let inner = self.lock();
        if inner.server.is_some() { Ok(()) } else { Err(inner.server_notice.clone().unwrap_or_else(|| "The model server isn't running.".into())) }
    }

    /// The same for the grammar model, with the model server when it runs there. Standard standing in for the chosen model isn't it.
    pub fn retry_checks(&self) -> Result<(), String> {
        if self.settings().careful() {
            self.retry_server()?;
        }
        self.start_again(Restart { checks: true, server: false });
        let inner = self.lock();
        if inner.running == Some(inner.settings.grammar_model) { Ok(()) } else { Err(inner.checks_notice.clone().unwrap_or_else(|| "Writing checks are turned off.".into())) }
    }

    fn start_again(&self, what: Restart) {
        let _one = self.saving.lock().unwrap_or_else(|e| e.into_inner()); // a change being saved lands first
        self.apply(self.settings(), what, false);
    }

    /// Whether the model server runs: one that stopped on its own doesn't.
    pub(crate) fn has_server(&self) -> bool {
        self.lock().server.clone().is_some_and(|s| s.exited().is_none())
    }

    /// The check the extension's route answers with.
    pub(crate) fn correct(&self) -> Arc<Correct> {
        self.correct.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts checks for `s` (no lock held) and forwards their updates while they are the newest checks. A grammar model that
    /// can't start (its files are missing or broken) falls back to Standard, with a notice. Also: the model that started.
    fn new_checks(&self, s: &Settings) -> (Option<Arc<dyn Checks>>, Option<String>, Option<GrammarModel>) {
        let generation = {
            let mut emit = self.emit.lock().unwrap_or_else(|e| e.into_inner());
            emit.0 += 1; // from here the older checks' updates are dropped
            emit.0
        };
        let mut started = (self.start_checks)(s);
        let (mut notice, mut model) = (None, s.grammar_model);
        if let (Err(why), true) = (&started, s.grammar_model != GrammarModel::Standard) {
            notice = Some(format!("{} can't be used ({why}), so Standard is used instead.", s.grammar_model.name()));
            model = GrammarModel::Standard;
            started = (self.start_checks)(&Settings { grammar_model: model, ..s.clone() });
        }
        // The grammar models went back to the processor because the card failed (models::start_on_card): the writer is told.
        if let Some(card) = models::take_fallback_note() {
            notice = Some(notice.map_or(card.clone(), |n| format!("{n} {card}")));
        }
        match started {
            Ok((checks, updates)) => {
                let (emit, covers, shown, shown_box) = (self.emit.clone(), checks.coverage(), self.shown.clone(), self.shown_box.clone());
                // Ends when the handle's threads do (the channel disconnects).
                spawn(move || {
                    for u in updates {
                        let emit = emit.lock().unwrap_or_else(|e| e.into_inner());
                        if emit.0 == generation {
                            if u.status != nitpicky_win::session::Status::Checking {
                                *shown.lock().unwrap_or_else(|e| e.into_inner()) = u.items.clone();
                            }
                            *shown_box.lock().unwrap_or_else(|e| e.into_inner()) = u.field.as_ref().and_then(|f| f.box_id.clone());
                            (emit.1)(&u, &*covers);
                        }
                    }
                });
                (Some(Arc::from(checks)), notice, s.check_writing.then_some(model))
            }
            Err(e) => (None, Some(format!("The checks aren't running: {e}")), None),
        }
    }

    /// Puts new checks in place, paused if the app is paused now (it may have been paused while they started). The extension's
    /// check follows the model they run.
    fn install_checks(&self, checks: Option<Arc<dyn Checks>>, notice: Option<String>, running: Option<GrammarModel>) {
        let mut inner = self.lock();
        self.correct.set_model(&models::quick(&inner.settings), running.is_some_and(GrammarModel::on_large));
        self.correct.set_model_id(running.map_or("", GrammarModel::quick_id));
        inner.running = running;
        if let Some(c) = checks.as_ref().filter(|_| inner.settings.paused) {
            c.pause(true);
        }
        // New checks hold the defaults until told: the writer's rules go in before the first check.
        if let Some(c) = checks.as_ref().filter(|_| inner.settings.rule_set() != RuleSet::default()) {
            c.set_rules(inner.settings.rule_set());
        }
        inner.checks = checks;
        inner.checks_notice = notice;
    }

    pub fn accept(&self, id: u64) {
        if let Some(c) = &self.lock().checks {
            c.accept(id);
        }
    }

    pub fn dismiss(&self, id: u64) {
        if let Some(c) = &self.lock().checks {
            c.dismiss(id);
        }
    }

    pub fn unsure(&self, on: bool) {
        if let Some(c) = &self.lock().checks {
            c.unsure(on);
        }
    }

    /// Dismiss, for good: the item goes at once, and the suggestion is kept in the settings under its key (its words, its replacement and the 3 words
    /// either side), hidden until the words around it change. Without an item with a key (the update has moved on) it is the plain dismiss.
    pub fn dismiss_for_good(&self, path: &Path, id: u64) -> Result<(), String> {
        let item = self.shown_item(id);
        self.dismiss(id);
        let Some(i) = item.filter(|i| !i.key.is_empty()) else { return Ok(()) };
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.remember(path, move |s| s.ignored.push(Ignored { key: i.key, original: i.original, replacement: i.replacement, context: i.context, at }))
    }

    /// Add to dictionary, from a spelling card or the panel: the item's word is kept in the settings and never flagged or changed again, and the item goes.
    pub fn add_word(&self, path: &Path, id: u64) -> Result<(), String> {
        let item = self.shown_item(id).ok_or("That suggestion has gone.")?;
        let word = clean_word(&item.original).ok_or("Only a single word can go in the dictionary.")?;
        self.remember(path, move |s| s.dictionary.push(word))?;
        self.dismiss(id);
        Ok(())
    }

    /// "Never check this box", from the card or the panel: the box in front goes on the list in the settings (once), saved and told to the running
    /// checks with no restart. A box with no identity can't be told from the others in its app, so it is refused with why.
    pub fn never_box(&self, path: &Path) -> Result<(), String> {
        let id = self.shown_box().ok_or("Nitpicky can't tell this box from the other boxes in this app, so it can't turn off just this one. Turn the app off in Settings instead.")?;
        self.remember(path, move |s| {
            if !s.boxes.contains(&id) {
                s.boxes.push(id);
            }
        })
    }

    pub fn shown_box(&self) -> Option<BoxId> {
        self.shown_box.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The fixes of the last answer (for the accept shortcut's pick).
    pub fn shown(&self) -> Vec<Item> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn shown_item(&self, id: u64) -> Option<Item> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|i| i.id == id).cloned()
    }

    pub fn pause(&self, on: bool) {
        let mut inner = self.lock();
        inner.settings.paused = on;
        if let Some(c) = &inner.checks {
            c.pause(on);
        }
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// The running checks, to call outside the lock (None while starting or restarting).
    pub fn checks(&self) -> Option<Arc<dyn Checks>> {
        self.lock().checks.clone()
    }

    /// Restarts only what changed: the never list and pause go to the running checks; a new grammar folder or model
    /// restarts the checks. Explicitly choosing the same model or folder can retry a fallback. A model
    /// server setting (folder, llama-server, rewriter, the 12B on or off) restarts the server, after the
    /// checks (they come back in a moment; the server takes longer). The restart runs outside the lock; meanwhile accept and
    /// dismiss find no checks (and do nothing).
    #[cfg(test)]
    pub fn apply_settings(&self, new: Settings) {
        self.apply(new, Restart::default(), true)
    }

    /// `apply_settings`, with the checks and/or the model server started again even if no setting that decides them changed (a graphics card
    /// check passed for a switch that was already saved on, so the models now load on the card).
    fn apply(&self, new: Settings, force: Restart, retry: bool) {
        let _one = self.restart.lock().unwrap_or_else(|e| e.into_inner());
        let (server, old_server, old_gate, checks, old_checks) = {
            let mut inner = self.lock();
            let old = std::mem::replace(&mut inner.settings, new);
            let s = &inner.settings;
            let server = force.server || server_differs(&old, s);
            // The checks' own settings (start_handle's Config); rewrites go to the gate whatever the rewriter is.
            let checks = force.checks || old.check_writing != s.check_writing || old.rewrite_enabled != s.rewrite_enabled || old.grammar_dir != s.grammar_dir || old.grammar_model != s.grammar_model || old.own_grammar_on() != s.own_grammar_on() || old.grammar_gpu != s.grammar_gpu || (retry && inner.checks_notice.is_some());
            if !checks {
                if let Some(c) = &inner.checks {
                    if old.never != s.never {
                        c.set_never(s.never.clone());
                    }
                    if old.check_new_apps != s.check_new_apps || old.apps_on != s.apps_on {
                        c.set_apps_on(!s.check_new_apps, s.apps_on.clone());
                    }
                    if old.boxes != s.boxes {
                        c.set_boxes(s.boxes.clone());
                    }
                    if old.paused != s.paused {
                        c.pause(s.paused);
                    }
                    if old.rule_set() != s.rule_set() {
                        c.set_rules(s.rule_set());
                        // a dismissal taken back (the settings list): what the session hid by its own key shows again too
                        if old.ignored.iter().any(|i| !s.ignored.iter().any(|n| n.key == i.key)) {
                            c.forget_dismissed();
                        }
                    }
                }
            }
            if !server && !checks {
                return;
            }
            let (old_server, old_gate) = if server { (inner.server.take(), inner.gate.take()) } else { (None, None) };
            (server, old_server, old_gate, checks, if checks { inner.checks.take() } else { None })
        };
        let settings = self.settings();
        if checks {
            if let Some(old) = old_checks {
                // Paused first, so it reads and types nothing more while it stops; stopping can be slow (a hung app): on a
                // helper thread.
                old.pause(true);
                spawn(move || drop(old));
            }
            self.clear();
            let (checks, notice, running) = self.new_checks(&settings);
            self.install_checks(checks, notice, running);
        }
        if server {
            self.careful.set_available(false); // while it restarts: 503, not the stopping server's 502
            if let Some(old) = old_server {
                stop_server(old); // it holds the port
            }
            drop(old_gate); // and so does this one
            self.start_server_now(&settings);
        }
    }

    /// Starts the model server (or the extension's gate alone) for `settings`, as a restart does.
    fn start_server_now(&self, settings: &Settings) {
        let routes = Routes { correct: self.correct.clone(), careful: self.careful.clone(), desk: self.desk.clone() };
        let (server, gate, notice) = start_server(settings, self.port, Arc::new(routes));
        self.careful.set_available(server.as_ref().is_some_and(|s| s.has_12b()));
        let mut inner = self.lock();
        inner.server = server;
        inner.gate = gate;
        inner.server_notice = notice;
    }

    /// For a graphics card check: stops the model server and its gate (the check runs its own on the same port, then `restore_server`). The checks
    /// ask nothing meanwhile (they are paused). Returns whether the writer's own llama-server holds the port (nothing was stopped then).
    pub(crate) fn stop_server_for_check(&self) {
        self.careful.set_available(false);
        let (server, gate) = {
            let mut inner = self.lock();
            (inner.server.take(), inner.gate.take())
        };
        if let Some(server) = server {
            stop_server(server);
        }
        drop(gate);
    }

    /// The app's own checks paused and the extension's route held ("loading") until it is dropped: while a model is tried (own_model.rs).
    pub(crate) fn hold_checks(&self) -> HeldChecks<'_> {
        let checks = self.checks();
        if let Some(c) = &checks {
            c.pause(true);
        }
        self.correct.hold(true);
        HeldChecks { app: self, checks }
    }

    /// Whether the model server is the writer's own llama-server (External mode): the graphics card switches don't decide where its models run.
    pub fn server_is_external(&self) -> bool {
        self.lock().server.as_ref().is_some_and(|s| s.mode() == Mode::External)
    }

    /// The model server as the settings say, if it isn't running (a check stopped it, and a saved switch hasn't started it again).
    pub(crate) fn restore_server(&self) {
        let missing = {
            let inner = self.lock();
            inner.server.is_none() && inner.gate.is_none()
        };
        if missing {
            self.start_server_now(&self.settings());
        }
    }

    /// The port the model server's gate is on (a test's 0: any free one).
    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// The check before a graphics card is used (gpu_check.rs): turning a "Use graphics card" switch on, or picking another card, comes here. The
    /// checks pause while it runs, the card is tried against the processor, and the switch is saved on only when they agree: any other verdict
    /// leaves it off (also in the file). A pass is remembered per card, model, app version and driver, and not run again until one changes.
    /// Blocks (a minute for the 12B): never on the main thread.
    pub fn gpu_check(&self, path: &Path, section: Section, card: &settings::CardId, env: &GpuEnv, runner: &dyn Runner) -> GpuVerdict {
        let settings = self.settings();
        let Some(found) = env.cards.iter().find(|c| c.name == card.name && c.memory_mb == card.memory_mb) else {
            return self.finish_check(path, section, None, GpuVerdict::Failed { why: "That graphics card isn't in this computer any more.".into() }, false, runner);
        };
        let model = check_model(&settings, section);
        let mut saved = crate::gpu_check::GpuChecks::load(env.state_dir);
        // Whether the models run on the card now: a pass for a switch that was not in use (an out-of-date pass, a card that couldn't load) must start them on it.
        let in_use = matches!(crate::gpu_check::section_state(crate::gpu_check::choice(&settings, section), section, &model, env.cards, &saved, VERSION, crate::gpu_check::note(section)), crate::gpu_check::GpuState::InUse { .. });
        crate::gpu_check::set_note(section, None); // checking again is the writer's try again
        if let Some(pass) = saved.passed(section, &model, found, VERSION).cloned() {
            return self.finish_check(path, section, Some(card), pass, in_use, runner);
        }
        let Some(_busy) = crate::gpu_check::Busy::start() else {
            // Not this check's to decide: the switch keeps the value it had.
            runner.done();
            return GpuVerdict::Failed { why: "Another graphics card check is still running.".into() };
        };
        // Paused while it runs (it reads and types nothing), then given back as the writer had them: by the guard, also when the runner panics.
        let back = CheckHold::start(self, runner);
        let (onnx_bytes, llama_bytes, llama_ctx) = job_sizes(&settings, section);
        let vulkan = nitpicky_server::match_card(&found.name, env.vulkan);
        let job = crate::gpu_check::Job { section, grammar: settings.grammar_model, card: found, vulkan, external: env.external, onnx_bytes, llama_bytes, llama_ctx, shared_gb: shared_gb(&settings, section, found, env.cards) };
        let verdict = crate::gpu_check::run_check(&job, &crate::gpu_check::data(), runner);
        drop(back);
        saved.remember(section, &model, found, VERSION, &verdict);
        saved.save(env.state_dir);
        self.finish_check(path, section, Some(card), verdict, in_use, runner)
    }

    /// Saves the switch as the verdict says (on with the card for a pass, off with no card otherwise), then lets the runner put its things back.
    fn finish_check(&self, path: &Path, section: Section, card: Option<&settings::CardId>, verdict: GpuVerdict, in_use: bool, runner: &dyn Runner) -> GpuVerdict {
        let key = match section {
            Section::Grammar => "grammarGpu",
            Section::Rewriter => "rewriterGpu",
            Section::Dictation => "dictationGpu",
        };
        let choice = match (&verdict, card) {
            (GpuVerdict::Passed { .. }, Some(card)) => settings::GpuChoice { on: true, card: Some(card.clone()) },
            _ => settings::GpuChoice::default(),
        };
        let now = self.settings();
        let current = crate::gpu_check::choice(&now, section);
        if *current != choice {
            let change = serde_json::json!({ key: choice }).as_object().cloned().unwrap_or_default();
            if let Err(why) = self.save_change(path, change, |_| self.lock().shortcuts.clone()) {
                runner.done();
                return GpuVerdict::Failed { why };
            }
        } else if matches!(verdict, GpuVerdict::Passed { .. }) && !in_use {
            // The saved switch was already on (an out-of-date pass, a card that couldn't load) and nothing in the settings changed: the models are
            // started again so they load on the card now.
            let server = section == Section::Rewriter || (section == Section::Grammar && now.grammar_model.on_server());
            self.apply(now.clone(), Restart { checks: section == Section::Grammar, server }, false);
        }
        runner.done();
        verdict
    }

    /// The grammar models failed while running on the graphics card (a removed device, a driver reset: the engine noted it, `take_gpu_error`): the
    /// grammar section says so, and the checks start again on the processor (the card is not tried again until the writer checks it again). Nothing
    /// is done for a switch that is off.
    pub fn card_failed(&self, why: &str) {
        let now = self.settings();
        if !now.grammar_gpu.on {
            return;
        }
        crate::gpu_check::set_note(Section::Grammar, Some(format!("The graphics card stopped working ({}), so Nitpicky is using the processor.", why.trim_start_matches("onnx runtime: ").trim().trim_end_matches('.'))));
        self.apply(now.clone(), Restart { checks: true, server: now.grammar_model.on_server() }, false);
    }

    /// A blank update (no field) in place of what the old checks showed: the pill, the underlines and the panel go. Their later
    /// updates are dropped from here.
    fn clear(&self) {
        let mut emit = self.emit.lock().unwrap_or_else(|e| e.into_inner());
        emit.0 += 1;
        let blank = Update { field: None, items: vec![], status: nitpicky_win::session::Status::Idle, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() };
        (emit.1)(&blank, &|_| None);
    }

    /// The writer's memory changes by one entry (a dismissal, a word added from a card), saved and applied like any settings save
    /// (the running checks get it at once, through `set_rules`, with no restart). `change` edits the settings now, under the save lock, so two quick
    /// ones can't lose each other. The shortcuts are left as they were.
    pub fn remember(&self, path: &Path, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let same = self.lock().shortcuts.clone();
        self.save_with(path, false, |_| same, |mut now| {
            change(&mut now);
            Ok(now)
        })
        .map(|_| ())
    }

    /// A whole new `Settings` through `save_with` (the tests'; the settings window sends changes, `save_change`).
    #[cfg(test)]
    pub fn save_settings(&self, path: &Path, new: Settings, register: impl FnOnce(&Settings) -> Vec<String>) -> Result<Vec<String>, String> {
        self.save_with(path, true, register, |_| Ok(new))
    }

    /// The settings window's save, with `make` building the new settings from the ones now. Settings it can't use are refused
    /// with why (nothing saved or changed); others are saved to `path`, applied (`apply_settings`: blocks through a restart, so
    /// never on the main thread) and the shortcuts registered again through `register`, whose refusals replace the last ones.
    /// Returns the notices then. One save at a time, so the file and the running app end up with the same settings.
    fn save_with(&self, path: &Path, retry: bool, register: impl FnOnce(&Settings) -> Vec<String>, make: impl FnOnce(Settings) -> Result<Settings, String>) -> Result<Vec<String>, String> {
        // Quitting waits for the file (`settings::flush`) from here: a save that is queued behind another, or still being made, is not lost to the click.
        let writing = settings::writing();
        let _one = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let new = usable(make(self.settings())?)?;
        settings::save(path, &new)?;
        drop(writing);
        self.apply(new.clone(), Restart::default(), retry);
        let refused = register(&new);
        self.lock().shortcuts = refused;
        Ok(self.notices())
    }

    /// The settings window's save: only the fields it changed, laid over the settings now, so a tray Pause since the window
    /// last read them isn't undone.
    pub fn save_change(&self, path: &Path, change: serde_json::Map<String, serde_json::Value>, register: impl FnOnce(&Settings) -> Vec<String>) -> Result<Vec<String>, String> {
        let retry = change.contains_key("grammar_model") || change.contains_key("grammar_dir");
        self.save_with(path, retry, register, |now| {
            let mut all = serde_json::to_value(now).map_err(|e| e.to_string())?;
            if let Some(fields) = all.as_object_mut() {
                if change.contains_key("rewriter") {
                    fields.insert("rewriter_chosen".into(), true.into());
                }
                fields.extend(change);
            }
            serde_json::from_value(all).map_err(|e| format!("That setting couldn't be read: {e}"))
        })
    }

    /// A model's files have just arrived (model_downloads.rs): the checks start again if they weren't running for want of it, and the model server if it is one of its.
    pub fn model_arrived(&self, server: bool) {
        self.apply(self.settings(), Restart { checks: false, server }, true);
    }

    /// The first-run window closing (Done, its Close, Alt+F4): the settings now are saved if there is no file yet, so it shows
    /// once. Under the save lock: a change still being saved lands first.
    pub fn save_if_missing(&self, path: &Path) -> Result<(), String> {
        let _one = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        if path.exists() {
            return Ok(());
        }
        settings::save(path, &self.settings())
    }

    /// Kept until the app quits; the same notice twice is kept once (a kept settings file refuses every Pause's save).
    pub fn add_notice(&self, notice: String) {
        let mut inner = self.lock();
        if !inner.other.contains(&notice) {
            inner.other.push(notice);
        }
    }

    /// The shortcuts that couldn't be registered (startup's; each save replaces them).
    pub fn set_shortcut_notices(&self, notices: Vec<String>) {
        self.lock().shortcuts = notices;
    }

    pub fn notices(&self) -> Vec<String> {
        let inner = self.lock();
        let mut all: Vec<String> = vec![];
        // The checks' notice first: the tray's tooltip shows the first one, and no checks is the news that matters most.
        for n in inner.checks_notice.iter().chain(&inner.other).chain(&inner.shortcuts).chain(&inner.server_notice) {
            let n = if inner.checks.is_none() { n.replace(QUICK_STILL_WORK, "") } else { n.clone() };
            if !all.contains(&n) {
                all.push(n);
            }
        }
        all
    }

    /// What the checks are doing, in a word or two, for the settings window.
    pub fn checking(&self) -> &'static str {
        let inner = self.lock();
        match (&inner.checks, &inner.checks_notice) {
            _ if inner.gpu_checking => "Checking the graphics card…",
            _ if inner.settings.paused => "Paused",
            (Some(_), _) => "On",
            (None, Some(_)) => "Not running",
            (None, None) => "Starting",
        }
    }

    /// What the extension is told (`/nitpicky/status`). The model files are looked at outside the lock.
    pub fn desk_status(&self) -> DeskStatus {
        let (s, running, has_12b) = {
            let inner = self.lock();
            (inner.settings.clone(), inner.running, inner.server.as_ref().is_some_and(|s| s.has_12b()))
        };
        desk(&s, running, has_12b)
    }

    /// The extension's model choice: refused with 409 and why when its files aren't there, else saved as the Settings window's
    /// change (`save_change`: blocks through the restart). The new status.
    pub fn choose(&self, path: &Path, model: GrammarModel, register: impl FnOnce(&Settings) -> Vec<String>) -> Result<DeskStatus, (u16, String)> {
        if let Some(m) = self.desk_status().models.into_iter().find(|m| m.id == model && !m.usable) {
            return Err((409, m.why.unwrap_or_default()));
        }
        let change = serde_json::Map::from_iter([("grammar_model".to_string(), serde_json::to_value(model).map_err(|e| (500, e.to_string()))?)]);
        self.save_change(path, change, register).map_err(|why| (500, why))?;
        Ok(self.desk_status())
    }

    /// Answers the extension's status and model choice from here on (once; a second desk is ignored).
    pub fn set_desk(&self, desk: Arc<dyn Desk>) {
        let _ = self.desk.set(desk);
    }

    /// From now on each sentence the extension's route checks, and each sentence of the app's own checks, adds its seconds to `timings.json` in `dir` (the speed estimate's real timings).
    pub fn record_check_times(&self, dir: PathBuf) {
        self.correct.record_times(move |model, seconds| crate::machine::Timings::record(&dir, &crate::machine::timing_key(model, nitpicky_engine::gpu()), seconds));
        // The desktop's own checks of the writer's text too (the quick stage of whatever model runs, on the device it runs on).
        let correct = self.correct.clone();
        nitpicky_win::run::set_check_timer(move |seconds| correct.record(seconds));
    }

    /// None when the server isn't running. Its HTTP call (up to 5 s) runs outside the lock.
    pub fn server_status(&self) -> Option<Status> {
        let server = self.lock().server.clone();
        server.map(|s| s.status())
    }

    /// From now on the old checks' updates are dropped (their pill, underlines and panel stay as they are: the windows are being hidden).
    pub fn hush(&self) {
        self.emit.lock().unwrap_or_else(|e| e.into_inner()).0 += 1;
    }

    /// Stops the model server and the checks, for quitting (quit.rs ends the process after it; it has its own limit). The server and its
    /// processes are killed, not waited for; the checks stop on a helper thread and get `QUIT_GRACE` (long enough for an accept already on
    /// its way to finish): a long check or a hung app holds nothing, and a model session is left for the process end to free.
    pub fn quit(&self) {
        self.hush();
        let (server, gate, checks) = {
            let mut inner = self.lock();
            (inner.server.take(), inner.gate.take(), inner.checks.take())
        };
        let (done, stopped) = channel();
        spawn(move || {
            drop(checks);
            let _ = done.send(());
        });
        if let Some(s) = server {
            // A status call still holding it: the Job Object takes llama-server when the process ends.
            if let Ok(s) = Arc::try_unwrap(s) {
                s.abandon();
            }
        }
        drop(gate);
        let _ = stopped.recv_timeout(QUIT_GRACE);
    }
}

/// What the ids of our models on the model server have in common, whichever size or the writer's own.
pub const REWRITER_ID: &str = "nitpicky-rewriter";
pub const GRAMMAR_ID: &str = "nitpicky-grammar";

/// What a model server that started says now: it stopped, or a model it should run isn't there or didn't load. `models`: its own list, None when it
/// didn't answer. The writer's own llama-server (not `managed`) needn't have ours.
fn server_failures(s: &Settings, managed: bool, exited: Option<String>, models: Option<&[(String, String)]>) -> Vec<Failure> {
    if let Some(why) = exited.filter(|_| s.rewrite_enabled || s.careful()) {
        return vec![Failure { part: Part::Server, why: format!("The model server stopped: {why}") }];
    }
    let Some(models) = models else { return vec![] };
    let mut all = vec![];
    let mut look = |part, id: &str, failed: String, missing: String| match models.iter().find(|(m, _)| m.contains(id)).map(|(_, at)| at.as_str()) {
        Some("failed") => all.push(Failure { part, why: failed }),
        None if managed => all.push(Failure { part, why: missing }),
        _ => {}
    };
    if s.careful() {
        let name = s.grammar_model.name();
        look(Part::Grammar, GRAMMAR_ID, format!("{name} couldn't be loaded, so only Standard checks."), format!("{name} isn't on the model server, so only Standard checks. Its file may be missing."));
    }
    if s.rewrite_enabled {
        look(Part::Rewriter, REWRITER_ID, "The model server couldn't load the rewriter.".into(), "The rewriter isn't on the model server. Its file may be missing.".into());
    }
    all
}

/// The extension's status for `s`: reasons without paths (`models::plain`); `careful` only while the checks run the 12B and the
/// server has it.
fn desk(s: &Settings, running: Option<GrammarModel>, has_12b: bool) -> DeskStatus {
    let missing = models::plain(s);
    let models = s.grammar_models().map(|id| {
        let why = missing.iter().find(|(m, _)| *m == id).map(|(_, why)| why.clone());
        ModelState { id, usable: why.is_none(), why }
    }).collect();
    DeskStatus { version: 1, grammar_model: s.grammar_model, running, models, careful: has_12b && running.is_some_and(GrammarModel::on_server), machine: None,
                dictation: DictationStatus { on: s.dictation.on, model: s.dictation.on.then(|| if s.dictation.model.is_empty() { crate::dictate::DEFAULT_SPEECH.to_string() } else { s.dictation.model.clone() }) },
                own_grammar: s.own_grammar.as_ref().map(|m| m.name.clone()), own_rewriter: s.own_rewriter_on().map(|m| m.name.clone()) }
}

/// Drops the server once no `server_status` call still holds it (one takes at most 5 s), so the port is free on return.
fn stop_server(mut server: Arc<Supervisor>) {
    for _ in 0..60 {
        match Arc::try_unwrap(server) {
            Ok(s) => return drop(s),
            Err(shared) => server = shared,
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Said after a server notice while the quick checks run; dropped from the notices when they don't (`notices`).
const QUICK_STILL_WORK: &str = " The quick checks still work.";

/// What the server in `mode` can't do, for the settings window: the writer's own llama-server has no gate of ours in front.
fn mode_notice(mode: Mode) -> Option<String> {
    (mode == Mode::External).then(|| "The extension can't use the desktop's models while your own llama-server runs on port 8080.".into())
}

/// The writer's own rewriter was moved or deleted: ours stands in, and their choice stays for when it is back. (A grammar model that has gone is
/// said with the checks': `new_checks`.)
fn own_notice(s: &Settings) -> Option<String> {
    let own = s.own_rewriter_on().filter(|m| !m.path.is_file())?;
    Some(format!("Your own rewriter's file isn't at {}, so Nitpicky 2B is used until it is back.", own.path.display()))
}

/// A server for `s` if its model folder exists (`local` answers its gate's local routes). When it can't start: why, and the gate
/// alone, so the extension still gets `local` (unless something else holds the port).
fn start_server(s: &Settings, port: u16, local: Arc<dyn Local>) -> (Option<Arc<Supervisor>>, Option<Gate>, Option<String>) {
    let why = match start_supervisor(s, port, local.clone()) {
        Ok(sup) => {
            let notice = mode_notice(sup.mode()).or_else(|| own_notice(s));
            return (Some(Arc::new(sup)), None, notice);
        }
        Err(why) => why,
    };
    match bare_gate(port, local) {
        Ok(gate) => (None, Some(gate), Some(why)),
        Err(_) => (None, None, Some(format!("{why} The extension can't use the desktop's models either: port {port} is taken."))),
    }
}

/// The words a section shows when its card couldn't load its model and the processor is used.
const CARD_COULDNT: &str = "Your graphics card couldn't load it, so the processor is used.";

/// After a model server start: a section whose card failed gets its note (the popup shows it, and the card is not tried again until the writer checks
/// it again); a section that asked for a card and got it has none. `asked`: (the 12B had a device, the rewriter had one).
fn note_card_fallback(asked: (bool, bool), fell: Option<&nitpicky_server::CardFallback>) {
    for (section, asked, failed) in [(Section::Grammar, asked.0, fell.is_some_and(|f| f.grammar)), (Section::Rewriter, asked.1, fell.is_some_and(|f| f.rewriter))] {
        if failed {
            crate::gpu_check::set_note(section, Some(CARD_COULDNT.into()));
        } else if asked {
            crate::gpu_check::set_note(section, None);
        }
    }
}

/// Whether the model server must restart for `new` (what its preset is made of).
fn server_differs(old: &Settings, new: &Settings) -> bool {
    // The grammar switch is llama-server's only for the 12B; for the other models it is the checks' own (they restart for it, the server doesn't).
    let key = |s: &Settings| (s.model_dir.clone(), s.llama_server.clone(), s.rewriter.clone(), s.careful(), s.careful().then(|| (s.grammar_gpu.clone(), s.own_grammar_on().map(|m| m.path.clone()))),
        s.rewriter_gpu.clone(), s.own_rewriter_on().map(|m| m.path.clone()));
    key(old) != key(new)
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What `App::apply` starts again whatever changed.
#[derive(Default, Clone, Copy)]
struct Restart {
    checks: bool,
    server: bool,
}

/// What a graphics card check holds while it runs, given back on drop (also when the runner panics): the app's own checks paused, the extension's
/// route held ("loading"), the "Checking the graphics card" status. A panic also lets the runner put its things back (the model server).
struct CheckHold<'a> {
    app: &'a App,
    _checks: HeldChecks<'a>,
    runner: &'a dyn Runner,
}

impl<'a> CheckHold<'a> {
    fn start(app: &'a App, runner: &'a dyn Runner) -> CheckHold<'a> {
        let _checks = app.hold_checks();
        app.lock().gpu_checking = true;
        CheckHold { app, _checks, runner }
    }
}

/// `App::hold_checks`.
pub(crate) struct HeldChecks<'a> {
    app: &'a App,
    checks: Option<Arc<dyn Checks>>,
}

impl Drop for HeldChecks<'_> {
    fn drop(&mut self) {
        if let Some(c) = &self.checks {
            c.pause(self.app.settings().paused);
        }
        self.app.correct.hold(false);
    }
}

impl Drop for CheckHold<'_> {
    fn drop(&mut self) {
        self.app.lock().gpu_checking = false;
        if std::thread::panicking() {
            self.runner.done(); // the normal path's `finish_check` does this after saving
        }
    }
}


/// What a check needs to know about this computer: the graphics cards, llama-server's Vulkan devices, where passes are saved, and whether the
/// writer's own llama-server owns the port.
pub struct GpuEnv<'a> {
    pub cards: &'a [crate::machine::Card],
    pub vulkan: &'a [(String, String)],
    pub state_dir: &'a Path,
    pub external: bool,
}

/// The model a section's check (and its saved pass) is for. A person's own: its file's name and size, so another file is checked again.
pub(crate) fn check_model(s: &Settings, section: Section) -> String {
    let own = |m: &settings::OwnModel| format!("own:{}:{}", m.path.file_name().unwrap_or_default().to_string_lossy(), std::fs::metadata(&m.path).map_or(0, |f| f.len()));
    match section {
        Section::Grammar => s.own_grammar_on().map_or_else(|| s.grammar_model.id().to_string(), own),
        Section::Rewriter => s.own_rewriter_on().map_or_else(|| s.rewriter.clone(), own),
        Section::Dictation => if s.dictation.model.is_empty() { crate::dictate::DEFAULT_SPEECH.to_string() } else { s.dictation.model.clone() },
    }
}

/// What the models of a section take on a card: the ONNX files' bytes, llama-server's file and its context in tokens (0: none).
pub(crate) fn job_sizes(s: &Settings, section: Section) -> (u64, u64, u32) {
    let sizes = |dir: &Path| -> Vec<(String, u64)> {
        std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "onnx")).filter_map(|e| Some((e.file_name().to_string_lossy().to_lowercase(), e.metadata().ok()?.len()))).collect()
    };
    // What the grammar pipeline holds on a card: the tagger and the easy model, and one graph each for the masked-LM check, its detector and the gap
    // detector (a folder can hold several precisions of one; the smallest is counted).
    let grammar = |dir: &Path| -> u64 {
        let all = sizes(dir);
        let named: u64 = all.iter().filter(|(n, _)| n == "model.onnx" || n == "easy.onnx").map(|(_, b)| b).sum();
        let one_of = |prefix: &str| all.iter().filter(|(n, _)| n.starts_with(prefix)).map(|(_, b)| *b).min().unwrap_or(0);
        named + one_of("mlm") + one_of("detector") + one_of("gap")
    };
    let speech = |dir: &Path| -> u64 { sizes(dir).iter().map(|(_, b)| b).sum() };
    let large = |dir: &Path| -> u64 { sizes(dir).iter().filter(|(n, _)| n.starts_with("model")).map(|(_, b)| *b).max().unwrap_or(0) };
    let file = |own: Option<&settings::OwnModel>, ours: &str| std::fs::metadata(own.map_or_else(|| s.model_dir.join(ours), |m| m.path.clone())).map_or(0, |m| m.len());
    match section {
        Section::Grammar => {
            let folder = if s.grammar_model == GrammarModel::Light { s.grammar_dir.join("light") } else { models::standard(&s.grammar_dir) };
            let large = match s.grammar_model {
                GrammarModel::Thorough => large(&folder.join("large")),
                GrammarModel::DebertaLarge => large(&folder.join(models::DEBERTA)),
                _ => 0,
            };
            (grammar(&folder) + large, if s.careful() { file(s.own_grammar_on(), models::GRAMMAR_12B) } else { 0 }, 4096)
        }
        Section::Rewriter => (0, file(s.own_rewriter_on(), nitpicky_server::rewriter_file_named(&s.rewriter)), 8192),
        Section::Dictation => (speech(&crate::dictate::speech_dir(&s.model_dir, &s.dictation.model, None)), 0, 0),
    }
}

/// What the writer's other "Use graphics card" switches already put on `card` (GB): each other section whose switch is on and names this card
/// adds what its models need (`gpu_check::needs_gb`). The three switches share one card's memory, so a check and the dropdown add this to the
/// models they are about to put there.
pub(crate) fn shared_gb(s: &Settings, section: Section, card: &crate::machine::Card, cards: &[crate::machine::Card]) -> f64 {
    [Section::Grammar, Section::Rewriter, Section::Dictation]
        .into_iter()
        .filter(|&other| other != section && crate::machine::resolve_card(crate::gpu_check::choice(s, other), cards) == Some(card.dxgi_index))
        .map(|other| {
            let (onnx, llama, ctx) = job_sizes(s, other);
            [(onnx, 0), (llama, ctx)].into_iter().filter(|(b, _)| *b > 0).map(|(b, c)| crate::gpu_check::needs_gb(b, c)).sum::<f64>()
        })
        .sum()
}

/// Where settings.json lives (`gpu-checks.json` and the other saved results sit beside it).
pub(crate) fn settings_dir() -> PathBuf {
    settings::default_path().parent().map(Path::to_path_buf).unwrap_or_default()
}

/// The Vulkan device each of the server's switches puts its sections on: (the 12B's, the rewriter's). A switch gives one only if
/// it is on, its saved card is still there (`machine::resolve_card`), its check passed for this model, app version and driver (`checks`) and
/// llama-server lists a Vulkan device of that name.
fn server_devices(s: &Settings, cards: &[crate::machine::Card], vulkan: &[(String, String)], checks: &crate::gpu_check::GpuChecks) -> (Option<String>, Option<String>) {
    use crate::gpu_check::Section;
    let device = |choice: &settings::GpuChoice, section: Section, model: &str| {
        let index = crate::machine::resolve_card(choice, cards)?;
        let card = cards.iter().find(|c| c.dxgi_index == index)?;
        checks.passed(section, model, card, env!("CARGO_PKG_VERSION"))?;
        crate::gpu_check::note(section).is_none().then(|| nitpicky_server::match_card(&card.name, vulkan)).flatten()
    };
    (device(&s.grammar_gpu, Section::Grammar, &check_model(s, Section::Grammar)), device(&s.rewriter_gpu, Section::Rewriter, &check_model(s, Section::Rewriter)))
}

/// The model server's config.
fn server_config(s: &Settings, port: u16) -> serde_json::Value {
    // llama-server is asked for its devices only when a switch is on.
    let devices = if s.grammar_gpu.on || s.rewriter_gpu.on {
        let llama = s.llama_server.clone().unwrap_or_else(|| "llama-server".into());
        server_devices(s, &crate::machine::cards(), &crate::machine::vulkan_list(&llama), &crate::gpu_check::GpuChecks::load(&settings_dir()))
    } else {
        (None, None)
    };
    server_config_on(s, port, devices)
}

/// `server_config` with the devices given (a graphics card check puts one section on the card it is trying).
pub(crate) fn server_config_on(s: &Settings, port: u16, (grammar_device, rewriter_device): (Option<String>, Option<String>)) -> serde_json::Value {
    serde_json::json!({
        "llama_server": s.llama_server,
        "model_dir": s.model_dir,
        "state_dir": local_dir().join("server"),
        "port": port,
        "grammar_12b": s.careful(),
        // The 2B stands in for an own rewriter whose file has gone (`own_notice`).
        "rewriter": if s.rewriter == "own" { "2b" } else { &s.rewriter },
        "own_rewriter": s.own_rewriter_on().map(|m| &m.path),
        "own_grammar": s.own_grammar_on().map(|m| &m.path),
        "grammar_device": grammar_device,
        "rewriter_device": rewriter_device,
        "rewriter_threads": crate::machine::rewriter_threads(),
    })
}

fn start_supervisor(s: &Settings, port: u16, local: Arc<dyn Local>) -> Result<Supervisor, String> {
    if let Some(p) = s.llama_server.as_ref().filter(|p| !p.is_file()) {
        return Err(format!("llama-server isn't at {}, so the model server isn't running.{QUICK_STILL_WORK}", p.display()));
    }
    if !s.model_dir.is_dir() {
        return Err(format!("The model folder {} doesn't exist, so the model server isn't running.{QUICK_STILL_WORK}", s.model_dir.display()));
    }
    let config = serde_json::from_value::<ServerConfig>(server_config(s, port)).map_err(|e| format!("The model server isn't running: {e}.{QUICK_STILL_WORK}"))?;
    // A model put on a graphics card that fails to load is started again on the processor, and the section says so.
    let asked = (config.grammar_device.is_some(), config.rewriter_device.is_some());
    let (started, fell) = nitpicky_server::start_on_cards(config, &|c| Supervisor::start_with(c.clone(), Some(local.clone())), &|sup| sup.status().models, Duration::from_secs(120), Duration::from_millis(500));
    note_card_fallback(asked, fell.as_ref());
    started.map_err(|e| format!("The model server isn't running: {e}.{QUICK_STILL_WORK}"))
}

/// `s` as it can be saved, or why it can't: the shortcuts must be usable (shortcut::refused) and the rewriter one there is. The
/// never list is kept lowercase, without blanks or repeats; paths lose surrounding spaces and quotes, the two folders can't be
/// empty, and an empty llama-server path is none.
fn usable(mut s: Settings) -> Result<Settings, String> {
    if let Some(why) = crate::shortcut::refused(&s) {
        return Err(why);
    }
    if (s.rewriter == "own" && s.own_rewriter.is_none()) || (s.grammar_model == GrammarModel::Own && s.own_grammar.is_none()) {
        return Err("Choose a model of your own first.".into());
    }
    if !["2b", "4b", "own"].contains(&s.rewriter.as_str()) {
        return Err(format!("There is no {} rewriter: pick the 2B or the 4B.", s.rewriter));
    }
    let mut never: Vec<String> = vec![];
    for exe in s.never.iter().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
        if !never.contains(&exe) {
            never.push(exe);
        }
    }
    // The apps turned on: the same clean-up, and an app that is turned off is not also on.
    let mut on: Vec<String> = vec![];
    for exe in s.apps_on.iter().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
        if !on.contains(&exe) && !never.contains(&exe) {
            on.push(exe);
        }
    }
    s.apps_on = on;
    s.never = never;
    s.rules = settings::clean_rules(&s.rules);
    settings::clean_memory(&mut s);
    // Pasted paths often come quoted (Explorer's Copy as path). An empty llama-server field: llama-server from PATH.
    let clean = |p: &Path| PathBuf::from(p.to_string_lossy().trim().trim_matches('"').trim());
    (s.grammar_dir, s.model_dir) = (clean(&s.grammar_dir), clean(&s.model_dir));
    s.llama_server = s.llama_server.map(|p| clean(&p)).filter(|p| !p.as_os_str().is_empty());
    for (what, dir) in [("grammar", &s.grammar_dir), ("model", &s.model_dir)] {
        if dir.as_os_str().is_empty() {
            return Err(format!("The {what} folder can't be empty. Type or paste the folder's path."));
        }
    }
    Ok(s)
}

/// The checks' and the extension route's grammar alike (`Correct::new`): grammars on one folder share a tagger and the stage graphs only when
/// the count is the same.
pub use crate::machine::grammar_threads;

/// The checks' config for `l`'s models. `rewriter` is always the server's preset: rewrites go to the gate whatever `careful` says.
pub(crate) fn run_config(l: models::Loads, s: &Settings, underline_apps: &[String]) -> Config {
    Config { grammar: l.grammar, threads: grammar_threads(), thorough: l.thorough, careful: l.careful.then(server_url), rewriter: s.rewrite_enabled.then(server_url), never: s.never.clone(), skip_new_apps: !s.check_new_apps, apps_on: s.apps_on.clone(), boxes: s.boxes.clone(), underline_apps: underline_apps.to_vec() }
}

fn start_handle(s: &Settings, underline_apps: &[String]) -> Result<(Box<dyn Checks>, Receiver<Update>), String> {
    if !s.check_writing {
        // Keep selection, speech and the field watcher usable without any grammar files.
        let config = run_config(models::Loads { grammar: PathBuf::new(), thorough: false, careful: false }, s, &[]);
        let (handle, updates) = run::start_without_grammar(config)?;
        return Ok((Box::new(handle), updates));
    }
    if !s.grammar_dir.is_dir() {
        return Err(format!("the grammar folder {} doesn't exist", s.grammar_dir.display()));
    }
    let l = models::loads(s)?;
    // The rewriter is always in the server's preset: rewrites go to the gate whatever `careful` says.
    let config = run_config(l, s, underline_apps);
    // The graphics card the grammar switch names (the saved one, still there): the models load on it, or on the processor if it fails.
    let device = if s.grammar_gpu.on { models::grammar_device(s, &crate::machine::cards(), &crate::gpu_check::GpuChecks::load(&settings_dir())) } else { None };
    let (started, note) = models::start_on_card(device, nitpicky_engine::set_gpu, || run::start(config.clone()));
    models::keep_fallback_note(note);
    let (handle, updates) = started?;
    Ok((Box::new(handle), updates))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nitpicky_win::session::Status as Shown;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::mpsc::Sender;
    use std::time::Instant;

    /// The extension route (`Correct`) loads its grammar with the app's own thread count (the checks' config), so the
    /// tagger cache (keyed by folder and thread count) gives it the checks' tagger, not a second one. Another count would be a second one.
    /// Needs data/onnx/browser2-heads (not in git); the count itself is asserted without it.
    #[test]
    fn the_extension_route_loads_with_the_checks_thread_count() {
        let config = run_config(models::Loads { grammar: PathBuf::from("g"), thorough: false, careful: false }, &Settings::default(), &[]);
        assert_eq!(config.threads, grammar_threads(), "one count for the checks and the route");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-state-threads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
            std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
        }
        let checks = nitpicky_engine::Grammar::load(&tmp, config.threads).unwrap();
        assert!(Correct::loader(grammar_threads())(&tmp).unwrap().shares_tagger(&checks), "the route's grammar shares the checks' tagger");
        assert!(!Correct::loader(grammar_threads() + 1)(&tmp).unwrap().shares_tagger(&checks), "another count is another session");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Stands in for run::Handle: logs its calls as "<start number> <call>"; with `hang`, dropping it (stopping) takes 60 s.
    struct Fake {
        n: usize,
        hang: bool,
        log: Log,
    }

    type Log = Arc<Mutex<Vec<String>>>;

    impl Checks for Fake {
        fn accept(&self, id: u64) {
            self.log.lock().unwrap().push(format!("{} accept {id}", self.n));
        }
        fn dismiss(&self, _: u64) {}
        fn unsure(&self, _: bool) {}
        fn pause(&self, on: bool) {
            self.log.lock().unwrap().push(format!("{} pause {on}", self.n));
        }
        fn set_never(&self, never: Vec<String>) {
            self.log.lock().unwrap().push(format!("{} never {}", self.n, never.join(",")));
        }
        fn set_apps_on(&self, skip_new: bool, allow: Vec<String>) {
            self.log.lock().unwrap().push(format!("{} apps_on skip_new={skip_new} {}", self.n, allow.join(",")));
        }
        fn set_boxes(&self, boxes: Vec<nitpicky_win::policy::BoxId>) {
            let names: Vec<String> = boxes.iter().map(|b| format!("{}:{}", b.app, b.automation_id)).collect();
            self.log.lock().unwrap().push(format!("{} boxes {}", self.n, names.join(",")));
        }
        fn set_rules(&self, rules: RuleSet) {
            let over: Vec<String> = rules.overrides().iter().map(|(id, on)| format!("{id}={on}")).collect();
            let m = rules.memory();
            let memory = if m.is_empty() { String::new() } else { format!(" +{} words {} ignored {}", m.dictionary().len(), m.ignored().len(), m.dialect()) };
            self.log.lock().unwrap().push(format!("{} rules {}{memory}", self.n, over.join(",")));
        }
        fn forget_dismissed(&self) {
            self.log.lock().unwrap().push(format!("{} forget", self.n));
        }
        fn relocate(&self) {}
        fn window_moved(&self) {}
        fn scrolled(&self) {}
        fn scroll_settled(&self) {}
        fn coverage(&self) -> Covers {
            Box::new(|_| Some(false))
        }
        fn selection(&self) -> Result<Selected, String> {
            Err("no selection in a test".into())
        }
        fn check_text(&self, _: &str) -> Result<Vec<Suggestion>, String> {
            Ok(vec![])
        }
        fn rewrite_as(&self, _: &str, _: Options) -> Result<Rewritten, String> {
            Err("no rewriter in a test".into())
        }
        fn cancel_rewrite(&self) {}
        fn replace_selection(&self, _: &Selected, _: &str) -> Result<(), ApplyError> {
            Err(ApplyError::NotFocused)
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.log.lock().unwrap().push(format!("{} dropped", self.n));
            if self.hang {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    }

    /// What the test sees of the fakes: starts, their calls, each start's update sender, and the updates emitted.
    struct Hooks {
        starts: Arc<AtomicUsize>,
        log: Log,
        senders: Arc<Mutex<Vec<Sender<Update>>>>,
        emitted: Arc<Mutex<Vec<Update>>>,
    }

    /// An App over fakes (no model folder, so no server; its gate on any free port). `slow`: every start after the first takes 2 s.
    fn app(hang: bool, slow: bool) -> (App, Hooks) {
        app_on(0, hang, slow)
    }

    fn app_on(port: u16, hang: bool, slow: bool) -> (App, Hooks) {
        let h = Hooks { starts: Arc::default(), log: Arc::default(), senders: Arc::default(), emitted: Arc::default() };
        let (starts, log, senders) = (h.starts.clone(), h.log.clone(), h.senders.clone());
        let start: StartChecks = Box::new(move |_: &Settings| {
            let n = starts.fetch_add(1, SeqCst) + 1;
            if slow && n > 1 {
                std::thread::sleep(Duration::from_secs(2));
            }
            let (tx, updates) = channel();
            senders.lock().unwrap().push(tx);
            Ok((Box::new(Fake { n, hang, log: log.clone() }) as Box<dyn Checks>, updates))
        });
        let settings = Settings { model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let emitted = h.emitted.clone();
        (App::with(settings, port, move |u, _| emitted.lock().unwrap().push(u.clone()), start), h)
    }

    fn update(notice: &str) -> Update {
        Update { field: None, items: vec![], status: Shown::Idle, notice: Some(notice.into()), lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() }
    }

    fn blank() -> Update {
        Update { notice: None, ..update("") }
    }

    /// Waits up to 2 s for `entry` in the log.
    fn logged(h: &Hooks, entry: &str) -> Vec<String> {
        let t = Instant::now();
        while !h.log.lock().unwrap().iter().any(|l| l == entry) && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        h.log.lock().unwrap().clone()
    }

    #[test]
    fn a_restart_pauses_the_old_checks_before_dropping_them_and_clears_what_they_showed() {
        let (app, h) = app(false, false);
        app.apply_settings(Settings { grammar_dir: "elsewhere".into(), ..app.settings() });
        let log = logged(&h, "1 dropped");
        let at = |e: &str| log.iter().position(|l| l == e);
        // Paused first: while it stops (a hung app can take seconds) it reads and types nothing more.
        assert!(at("1 pause true").is_some() && at("1 pause true") < at("1 dropped"), "{log:?}");
        // The pill, the underlines and the panel of the old checks go at once.
        assert_eq!(*h.emitted.lock().unwrap(), [blank()]);
    }

    #[test]
    fn a_model_folder_change_keeps_the_checks_and_a_grammar_model_restarts_them() {
        let (app, h) = app(false, false);
        let models = std::env::temp_dir().join("nitpicky-other-models");
        app.apply_settings(Settings { model_dir: models, rewriter: "2b".into(), never: vec!["slack.exe".into()], ..app.settings() });
        // The checks don't use the model folder or the rewriter's name (rewrites go to the gate): only the server restarts.
        assert_eq!(h.starts.load(SeqCst), 1, "the checks were restarted");
        assert_eq!(*h.log.lock().unwrap(), ["1 never slack.exe"]);
        assert!(h.emitted.lock().unwrap().is_empty());
        // The grammar model is the checks' own: they restart, once each time.
        for (n, m) in [GrammarModel::TwelveB, GrammarModel::Light, GrammarModel::Standard].into_iter().enumerate() {
            app.apply_settings(Settings { grammar_model: m, ..app.settings() });
            assert_eq!(h.starts.load(SeqCst), n + 2, "{m:?}");
        }
        app.apply_settings(app.settings());
        assert_eq!(h.starts.load(SeqCst), 4, "the same model again restarted the checks");
    }

    /// Another file as the writer's own grammar model: the checks start again, or they would keep the old model's answers.
    #[test]
    fn another_own_grammar_model_restarts_the_checks() {
        let (app, h) = app(false, false);
        let own = |file: &str| Settings { grammar_model: GrammarModel::Own, own_grammar: Some(settings::OwnModel { path: file.into(), ..Default::default() }), ..app.settings() };
        app.apply_settings(own("a.gguf"));
        let before = h.starts.load(SeqCst);
        app.apply_settings(own("b.gguf"));
        assert!(h.starts.load(SeqCst) > before);
        app.apply_settings(Settings { grammar_model: GrammarModel::Standard, ..own("b.gguf") });
        let before = h.starts.load(SeqCst);
        app.apply_settings(Settings { grammar_model: GrammarModel::Standard, ..own("c.gguf") });
        assert_eq!(h.starts.load(SeqCst), before, "one that isn't in use");
    }

    /// A model that can't start: the checks run on Standard, a notice says why, and a save once its files are there uses it.
    #[test]
    fn a_grammar_model_that_cannot_start_fallsback_to_standard_with_a_notice() {
        let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started: Arc<Mutex<Vec<GrammarModel>>> = Arc::default();
        let (files, log) = (there.clone(), started.clone());
        let start: StartChecks = Box::new(move |s: &Settings| {
            if s.grammar_model == GrammarModel::Thorough && !files.load(SeqCst) {
                return Err("model.onnx isn't in large".into());
            }
            log.lock().unwrap().push(s.grammar_model);
            Ok((Box::new(Fake { n: 0, hang: false, log: Log::default() }) as Box<dyn Checks>, channel().1))
        });
        let settings = Settings { model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let app = App::with(settings, 0, |_, _| {}, start);
        let path = file("fallback");
        let choose = |m: &str| app.save_change(&path, serde_json::json!({ "grammar_model": m }).as_object().unwrap().clone(), |_| vec![]);
        let notices = choose("thorough").unwrap();
        assert!(notices.iter().any(|n| n.contains("Thorough can't be used (model.onnx isn't in large)") && n.contains("Standard")), "{notices:?}");
        assert_eq!((app.checking(), app.settings().grammar_model), ("On", GrammarModel::Thorough));
        // Saving unrelated preferences or finishing setup must keep the running fallback.
        for change in [serde_json::json!({ "never": ["slack.exe"] }), serde_json::json!({})] {
            let notices = app.save_change(&path, change.as_object().unwrap().clone(), |_| vec![]).unwrap();
            assert!(notices.iter().any(|n| n.contains("Thorough can't be used")));
        }
        assert_eq!(started.lock().unwrap().len(), 2, "unrelated saves restarted the fallback");
        there.store(true, SeqCst);
        let notices = choose("thorough").unwrap();
        assert!(!notices.iter().any(|n| n.contains("Thorough")), "{notices:?}");
        assert_eq!(*started.lock().unwrap(), [GrammarModel::Standard, GrammarModel::Standard, GrammarModel::Thorough]);
        // A model there isn't is refused; the one chosen stays.
        assert!(choose("huge").is_err());
        assert_eq!(app.settings().grammar_model, GrammarModel::Thorough);
        let _ = std::fs::remove_file(&path);
    }

    /// The extension's sentence route runs the quick pipeline (Standard's folder for the 12B), so with the 12B running its seconds
    /// are Standard's, never the 12B's (that gave "12b" times about 10 times too short).
    #[test]
    fn the_twelve_b_running_never_feeds_its_own_timings_from_the_quick_route() {
        for (model, id) in [(GrammarModel::Light, "light"), (GrammarModel::Standard, "standard"), (GrammarModel::Thorough, "thorough"), (GrammarModel::DebertaLarge, "deberta-large"), (GrammarModel::TwelveB, "standard")] {
            let start: StartChecks = Box::new(|_: &Settings| Ok((Box::new(Fake { n: 0, hang: false, log: Log::default() }) as Box<dyn Checks>, channel().1)));
            let settings = Settings { grammar_model: model, model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
            let app = App::with(settings, 0, |_, _| {}, start);
            assert_eq!((app.desk_status().running, app.correct.model_id().as_str()), (Some(model), id), "{model:?}");
        }
    }

    /// `running` is the model that started: Standard after a fallback, None when nothing starts. The extension's check follows
    /// it (thorough only while Thorough runs).
    #[test]
    fn running_is_the_model_that_started() {
        let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let files = there.clone();
        let start: StartChecks = Box::new(move |s: &Settings| {
            if s.grammar_model == GrammarModel::Thorough && !files.load(SeqCst) {
                return Err("model.onnx isn't in large".into());
            }
            Ok((Box::new(Fake { n: 0, hang: false, log: Log::default() }) as Box<dyn Checks>, channel().1))
        });
        let settings = Settings { model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let app = App::with(settings, 0, |_, _| {}, start);
        assert_eq!(app.desk_status().running, Some(GrammarModel::Standard));
        app.apply_settings(Settings { grammar_model: GrammarModel::Thorough, ..app.settings() });
        let s = app.desk_status();
        assert_eq!((s.grammar_model, s.running), (GrammarModel::Thorough, Some(GrammarModel::Standard)));
        assert!(!app.correct.thorough.load(SeqCst));
        there.store(true, SeqCst);
        app.apply_settings(app.settings());
        assert_eq!(app.desk_status().running, Some(GrammarModel::Thorough));
        assert!(app.correct.thorough.load(SeqCst));
        let none: StartChecks = Box::new(|_: &Settings| Err("model.onnx isn't in grammar".into()));
        let settings = Settings { model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        assert_eq!(App::with(settings, 0, |_, _| {}, none).desk_status().running, None);
    }

    /// The status's models are `models::plain`'s, in the settings' order, and no 12B answers without a server.
    #[test]
    fn the_desk_status_lists_what_is_missing() {
        let (app, _h) = app(false, false);
        let s = app.desk_status();
        let missing = models::plain(&app.settings());
        assert_eq!(s.models.iter().map(|m| m.id).collect::<Vec<_>>(), GrammarModel::ALL);
        for m in &s.models {
            let why = missing.iter().find(|(id, _)| *id == m.id).map(|(_, w)| w.clone());
            assert_eq!((m.usable, &m.why), (why.is_none(), &why), "{:?}", m.id);
        }
        assert_eq!((s.version, s.careful), (1, false));
    }

    /// `careful`: the 12B is what the checks run and the server has it; chosen but fallen back to Standard is false.
    #[test]
    fn careful_means_the_12b_is_running() {
        let s = Settings { grammar_model: GrammarModel::TwelveB, ..Settings::default() };
        assert!(desk(&s, Some(GrammarModel::TwelveB), true).careful);
        assert!(!desk(&s, Some(GrammarModel::Standard), true).careful, "fell back to Standard");
        assert!(!desk(&s, Some(GrammarModel::TwelveB), false).careful, "no 12B in the server");
        assert!(!desk(&s, None, true).careful);
    }

    /// The extension is told the names of the writer's own models, never where they are, not even when one has gone.
    #[test]
    fn the_desk_names_the_writers_own_models_without_their_paths() {
        let own = |name: &str| Some(crate::settings::OwnModel { path: "C:/Users/someone/secret/x.gguf".into(), name: name.into(), ..Default::default() });
        let mut s = Settings { grammar_model: GrammarModel::Own, own_grammar: own("Gemma"), rewriter: "own".into(), own_rewriter: own("Qwen"), ..Settings::default() };
        let json = serde_json::to_string(&desk(&s, Some(GrammarModel::Own), true)).unwrap();
        assert!(json.contains(r#""own_grammar":"Gemma""#) && json.contains(r#""own_rewriter":"Qwen""#), "{json}");
        assert!(!json.contains("secret"), "{json}");
        s.rewriter = "2b".into();
        assert_eq!(desk(&s, None, false).own_rewriter, None, "ours is the one in use");
        assert!(!serde_json::to_string(&desk(&Settings::default(), None, false)).unwrap().contains("own"), "as before without one");
    }

    /// Dictation on with no model named uses the default one (dictate.rs `speech_dir`): the extension is told its name, or it falls back to its own and asks
    /// for a model folder.
    #[test]
    fn dictation_with_the_default_model_is_named_to_the_extension() {
        let mut s = Settings::default();
        s.dictation.on = true;
        assert_eq!(desk(&s, None, false).dictation.model.as_deref(), Some(crate::dictate::DEFAULT_SPEECH));
        s.dictation.model = "other".into();
        assert_eq!(desk(&s, None, false).dictation.model.as_deref(), Some("other"));
        s.dictation.on = false;
        assert_eq!(desk(&s, None, false).dictation.model, None, "off: no model");
    }

    /// The real App behind its bare gate, with a desk over it as main.rs's: a model choice from the extension changes the
    /// settings (saved), and one that can't be used is 409 with why.
    #[test]
    fn a_model_choice_through_the_gate_changes_the_settings() {
        use std::io::{Read, Write};
        struct Link(Arc<App>, PathBuf);
        impl Desk for Link {
            fn status(&self) -> DeskStatus {
                self.0.desk_status()
            }
            fn choose(&self, model: GrammarModel) -> Result<DeskStatus, (u16, String)> {
                self.0.choose(&self.1, model, |_| vec![])
            }
        }
        let dir = std::env::temp_dir().join(format!("nitpicky-state-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"] {
            std::fs::create_dir_all(dir.join("light")).unwrap();
            std::fs::write(dir.join("light").join(f), "").unwrap();
        }
        let (app, _h) = app(false, false);
        app.apply_settings(Settings { grammar_dir: dir.clone(), ..app.settings() });
        let app = Arc::new(app);
        let path = file("desk");
        let addr = gate(&app).expect("no gate");
        let post = |route: &str, body: &str| {
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            write!(s, "POST {route} HTTP/1.1\r\nHost: {addr}\r\nOrigin: chrome-extension://abc\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut reply = String::new();
            s.read_to_string(&mut reply).unwrap();
            let (head, body) = reply.split_once("\r\n\r\n").unwrap();
            (head[9..12].to_string(), serde_json::from_str::<serde_json::Value>(body).unwrap())
        };
        assert_eq!(post("/nitpicky/status", "").0, "503");
        app.set_desk(Arc::new(Link(app.clone(), path.clone())));
        let (code, status) = post("/nitpicky/model", r#"{"grammar_model":"light"}"#);
        assert_eq!((code.as_str(), status["grammar_model"].as_str()), ("200", Some("light")), "{status}");
        assert_eq!((app.settings().grammar_model, crate::settings::load(&path).0.grammar_model), (GrammarModel::Light, GrammarModel::Light));
        let (code, why) = post("/nitpicky/model", r#"{"grammar_model":"thorough"}"#);
        assert!(code == "409" && why["error"].as_str().unwrap().contains("isn't in"), "{code} {why}");
        assert_eq!(app.settings().grammar_model, GrammarModel::Light);
        assert_eq!(post("/nitpicky/status", "").1["grammar_model"], "light");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fresh install with no models: the tray's first notice (its tooltip) says the checks aren't running, and no notice
    /// claims the quick checks work.
    #[test]
    fn with_no_checks_their_notice_comes_first_and_nothing_says_they_work() {
        let start: StartChecks = Box::new(|_: &Settings| Err("model.onnx isn't in grammar".into()));
        let settings = Settings { model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let notices = App::with(settings, 0, |_, _| {}, start).notices();
        assert!(notices[0].starts_with("The checks aren't running"), "{notices:?}");
        assert!(notices.len() == 2 && !notices.iter().any(|n| n.contains("quick checks")), "{notices:?}");
    }

    fn failed(app: &App, models: &[(&str, &str)]) -> Vec<(Part, String)> {
        let models: Vec<(String, String)> = models.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        app.failures(Some(&models)).into_iter().map(|f| (f.part, f.why)).collect()
    }

    /// Troubleshooting: a part that failed is listed with its reason (the same words as the notice) until it works, and never one that is
    /// switched off. A rewriter behind a model server that is down is the server's failure.
    #[test]
    fn a_failed_part_is_listed_until_it_works() {
        let (app, _h) = app(false, false); // no model folder: no server
        let down = failed(&app, &[]);
        assert_eq!(down.len(), 1, "{down:?}");
        assert!(down[0].0 == Part::Server && app.notices().contains(&down[0].1), "{down:?}");
        assert!(app.retry_server().unwrap_err().contains("doesn't exist"), "tried again, and its reason");
        app.apply_settings(Settings { rewrite_enabled: false, ..app.settings() });
        assert_eq!(failed(&app, &[]), [], "nothing needs the server");
    }

    #[test]
    fn a_rewriter_that_did_not_load_is_its_own_failure() {
        let (app, _h) = app(false, false);
        app.lock().server_notice = None; // as with a server that runs
        assert_eq!(failed(&app, &[("nitpicky-rewriter-2b", "loading")]), []);
        assert_eq!(failed(&app, &[("nitpicky-rewriter-2b", "loaded")]), []);
        assert_eq!(failed(&app, &[("nitpicky-rewriter-2b", "failed")]).iter().map(|f| f.0).collect::<Vec<_>>(), [Part::Rewriter]);
        app.apply_settings(Settings { rewrite_enabled: false, ..app.settings() });
        app.lock().server_notice = None;
        assert_eq!(failed(&app, &[("nitpicky-rewriter-2b", "failed")]), [], "rewriting is off");
    }

    /// The 12B and a person's own model run on the model server, after a quick check that works without them: only the server's list tells.
    #[test]
    fn what_the_model_server_could_not_run_is_a_failure() {
        let s = |model| Settings { grammar_model: model, ..Settings::default() };
        let told = |s: &Settings, managed: bool, exited: Option<&str>, models: Option<&[(&str, &str)]>| {
            let models: Option<Vec<(String, String)>> = models.map(|m| m.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
            server_failures(s, managed, exited.map(str::to_string), models.as_deref()).into_iter().map(|f| (f.part, f.why)).collect::<Vec<_>>()
        };
        let parts = |f: Vec<(Part, String)>| f.into_iter().map(|f| f.0).collect::<Vec<_>>();
        const WRITER: (&str, &str) = ("nitpicky-rewriter-2b.Q8_0", "loaded");
        let twelve = s(GrammarModel::TwelveB);
        for (settings, id, name) in [(&twelve, "nitpicky-grammar-12b.Q4_K_M", "The 12B"), (&s(GrammarModel::Own), "nitpicky-grammar-own", "Your own model")] {
            let down = told(settings, true, None, Some(&[WRITER, (id, "failed")]));
            assert!(down.len() == 1 && down[0].0 == Part::Grammar && down[0].1.starts_with(name), "{down:?}");
            assert_eq!(told(settings, true, None, Some(&[WRITER, (id, "unloaded")])), [], "it loads with the first sentence");
        }
        assert_eq!(parts(told(&twelve, true, None, Some(&[WRITER]))), [Part::Grammar], "not even listed");
        let standard = s(GrammarModel::Standard);
        assert_eq!(told(&standard, true, None, Some(&[WRITER, ("nitpicky-grammar-12b.Q4_K_M", "failed")])), [], "not the chosen one");
        assert_eq!(parts(told(&standard, true, None, Some(&[]))), [Part::Rewriter], "its file is gone");
        assert_eq!(told(&standard, true, None, None), [], "busy: nothing is known");
        assert_eq!(told(&standard, false, None, Some(&[("their-model", "loaded")])), [], "the writer's own llama-server");
        let gone = told(&twelve, true, Some("out of memory (exit code: 1)"), None);
        assert!(gone.len() == 1 && gone[0].0 == Part::Server && gone[0].1.contains("out of memory"), "{gone:?}");
        assert_eq!(told(&Settings { rewrite_enabled: false, ..standard }, true, Some("x"), None), [], "nothing needs it");
    }

    /// Trying the 12B again is trying the model server again: without it the quick check alone would look like a success.
    #[test]
    fn a_retry_of_a_model_on_the_server_needs_the_server() {
        let start: StartChecks = Box::new(|_: &Settings| Ok((Box::new(Fake { n: 1, hang: false, log: Arc::default() }) as Box<dyn Checks>, channel().1)));
        let settings = Settings { grammar_model: GrammarModel::TwelveB, model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let app = App::with(settings, 0, |_, _| {}, start);
        assert!(app.retry_checks().is_err_and(|why| why.contains("doesn't exist")));
    }

    #[test]
    fn a_grammar_model_that_fell_back_is_a_failure_until_it_loads() {
        let there = Arc::new(AtomicBool::new(false));
        let ok = there.clone();
        let start: StartChecks = Box::new(move |s: &Settings| {
            if s.grammar_model == GrammarModel::Thorough && !ok.load(SeqCst) {
                return Err("model.onnx isn't in large".into());
            }
            Ok((Box::new(Fake { n: 1, hang: false, log: Arc::default() }) as Box<dyn Checks>, channel().1))
        });
        let settings = Settings { grammar_model: GrammarModel::Thorough, rewrite_enabled: false, model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let app = App::with(settings, 0, |_, _| {}, start);
        let down = failed(&app, &[]);
        assert!(down.len() == 1 && down[0].0 == Part::Grammar && down[0].1.contains("Thorough can't be used"), "{down:?}");
        assert!(app.retry_checks().is_err(), "still Standard");
        there.store(true, SeqCst);
        assert_eq!(app.retry_checks(), Ok(()));
        assert_eq!(failed(&app, &[]), []);
    }

    /// The real start over an empty folder: no panic, each model says what is missing.
    #[test]
    fn missing_model_files_are_a_reason_not_a_crash() {
        let dir = std::env::temp_dir().join(format!("nitpicky-state-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for m in GrammarModel::ALL {
            let s = Settings { grammar_dir: dir.clone(), model_dir: dir.clone(), grammar_model: m, ..Settings::default() };
            assert!(start_handle(&s, &[]).err().unwrap().contains("model.onnx isn't in"), "{m:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Quit: a handle that hangs while it stops (a UI Automation call into a hung app, a check that never ends: here 60 s) holds the quit for the
    /// short grace and no longer; quit.rs ends the process after it.
    #[test]
    fn quit_gives_the_hung_handle_only_a_short_grace() {
        let (app, h) = app(true, false);
        assert_eq!(h.starts.load(SeqCst), 1);
        let t = Instant::now();
        app.quit();
        assert!(t.elapsed() < Duration::from_millis(1500), "quit took {:?}", t.elapsed());
        assert!(logged(&h, "1 dropped").contains(&"1 dropped".to_string()), "the handle wasn't stopped");
    }

    /// Quit: the updates the old checks still send while they stop are dropped (a pill or underline can't come back on a window that is hidden).
    #[test]
    fn after_quit_the_checks_updates_draw_nothing() {
        let (app, h) = app(false, false);
        let tx = h.senders.lock().unwrap()[0].clone();
        tx.send(update("before")).unwrap();
        let t = Instant::now();
        while h.emitted.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(h.emitted.lock().unwrap().len(), 1, "an update before quit is drawn");
        app.hush();
        tx.send(update("after")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(h.emitted.lock().unwrap().len(), 1, "an update after quit was drawn");
    }

    /// Quit: a settings save that has begun (the writer changed a setting, then clicked Quit) is on disk before the process ends: `settings::flush` waits
    /// for it, from its start (before it takes the save lock or builds the new settings), not only from its file write.
    #[test]
    fn a_save_in_progress_is_flushed_before_quit() {
        let (app, _h) = app(false, false);
        let path = file("flush");
        let (app, to) = (Arc::new(app), path.clone());
        let saving = app.clone();
        let (begun, wait) = std::sync::mpsc::channel();
        let save = std::thread::spawn(move || {
            saving.save_with(&to, false, |_| vec![], |now| {
                begun.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300)); // building the new settings takes a while
                Ok(Settings { never: vec!["slack.exe".into()], ..now })
            })
        });
        wait.recv().unwrap();
        assert!(!path.exists(), "the save hasn't written yet");
        assert!(settings::flush(Duration::from_secs(5)));
        assert_eq!(crate::settings::load(&path).0.never, vec!["slack.exe".to_string()], "the save was on disk when flush returned");
        save.join().unwrap().unwrap();
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn changing_only_the_never_list_keeps_the_handle() {
        let (app, h) = app(false, false);
        let new = Settings { never: vec!["slack.exe".into()], ..app.settings() };
        app.apply_settings(new.clone());
        assert_eq!(h.starts.load(SeqCst), 1, "the handle was restarted");
        assert_eq!(*h.log.lock().unwrap(), ["1 never slack.exe"]);
        assert_eq!(app.settings(), new);
        app.apply_settings(Settings { grammar_dir: "elsewhere".into(), ..new });
        assert_eq!(h.starts.load(SeqCst), 2, "a new grammar folder restarts the handle");
    }

    #[test]
    fn changing_the_new_apps_default_or_the_apps_on_keeps_the_handle_and_reaches_the_checks() {
        let (app, h) = app(false, false);
        app.apply_settings(Settings { check_new_apps: false, ..app.settings() });
        app.apply_settings(Settings { check_new_apps: false, apps_on: vec!["winword.exe".into()], ..app.settings() });
        assert_eq!(h.starts.load(SeqCst), 1, "the handle was restarted");
        assert_eq!(*h.log.lock().unwrap(), ["1 apps_on skip_new=true ", "1 apps_on skip_new=true winword.exe"]);
        app.apply_settings(Settings { check_new_apps: true, ..app.settings() });
        assert_eq!(h.log.lock().unwrap().last().unwrap(), "1 apps_on skip_new=false winword.exe");
    }

    #[test]
    fn saving_cleans_the_apps_turned_on_and_a_new_app_is_a_fresh_start_for_the_checks() {
        let (app, _h) = app(false, false);
        let path = file("apps-on");
        let new = Settings { never: vec!["slack.exe".into()], apps_on: vec![" WinWord.EXE ".into(), "winword.exe".into(), "slack.exe".into(), "".into()], check_new_apps: false, ..app.settings() };
        app.save_settings(&path, new, |_| vec![]).unwrap();
        let saved = crate::settings::load(&path).0;
        assert_eq!((saved.apps_on, saved.check_new_apps, saved.never), (vec!["winword.exe".to_string()], false, vec!["slack.exe".to_string()]));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_new_grammar_folder_reaches_the_extensions_check() {
        let (app, _h) = app(false, false);
        assert_eq!(*app.correct.folder.lock().unwrap(), app.settings().grammar_dir);
        app.apply_settings(Settings { grammar_dir: "elsewhere".into(), ..app.settings() });
        assert_eq!(*app.correct.folder.lock().unwrap(), Path::new("elsewhere"));
    }

    /// The gate's address; None without one.
    fn gate(app: &App) -> Option<std::net::SocketAddr> {
        app.lock().gate.as_ref().map(|g| g.local_addr())
    }

    /// GET /health's status line at `addr`.
    fn health(addr: std::net::SocketAddr) -> String {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        reply.lines().next().unwrap_or_default().to_string()
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
    }

    #[test]
    fn the_extensions_gate_runs_without_a_model_server_and_stops_on_quit() {
        let (app, _h) = app(false, false);
        let addr = gate(&app).expect("no gate without a model server");
        assert_eq!(health(addr), "HTTP/1.1 200 OK");
        // No model server, so no 12B: the careful route says so.
        assert_eq!(app.careful.handle(br#"{"text": "She go home."}"#), Err((503, "the 12B isn't loaded".into())));
        assert!(app.server_status().is_none() && app.notices().iter().any(|n| n.contains("doesn't exist")), "{:?}", app.notices());
        app.quit();
        assert!(std::net::TcpListener::bind(addr).is_ok(), "the gate still holds its port after quit");
    }

    /// The supervisor's own refusals: no rewriter in the folder, no llama-server, a folder its preset can't hold, a rewriter there isn't.
    #[test]
    fn every_failed_start_leaves_the_extension_a_gate() {
        let dir = std::env::temp_dir().join(format!("nitpicky-state-#models-{}", std::process::id()));
        let empty = std::env::temp_dir().join(format!("nitpicky-state-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        let base = Settings { model_dir: empty.clone(), ..Settings::default() };
        for (s, why) in [
            (base.clone(), "rewriter model is missing"),
            (Settings { model_dir: dir.clone(), ..base.clone() }, "can't contain #"),
            (Settings { llama_server: Some("no-such-llama-server.exe".into()), ..base.clone() }, "llama-server isn't at"),
            (Settings { rewriter: "9b".into(), ..base.clone() }, "The model server isn't running"),
        ] {
            let (server, gate, notice) = start_server(&s, 0, Arc::new(Correct::new(Path::new("none"), grammar_threads())));
            let notice = notice.unwrap();
            assert!(server.is_none() && gate.is_some() && notice.contains(why), "{why}: {notice}");
        }
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(empty);
    }

    /// The old gate goes before the new server starts on the same port.
    #[test]
    fn a_model_setting_replaces_the_gate() {
        let port = free_port();
        let (app, _h) = app_on(port, false, false);
        assert_eq!(gate(&app).expect("no gate").port(), port);
        app.apply_settings(Settings { model_dir: std::env::temp_dir().join("nitpicky-other-models"), ..app.settings() });
        assert_eq!(health(gate(&app).expect("no gate after the change")), "HTTP/1.1 200 OK");
        assert!(!app.notices().iter().any(|n| n.contains("taken")), "{:?}", app.notices());
    }

    #[test]
    fn a_taken_port_is_a_notice() {
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (app, _h) = app_on(held.local_addr().unwrap().port(), false, false);
        assert!(gate(&app).is_none() && app.notices().iter().any(|n| n.contains("is taken")), "{:?}", app.notices());
    }

    #[test]
    fn a_program_on_8080_moves_the_gate_to_the_next_free_port_but_the_writers_own_llama_server_is_used() {
        assert_eq!(first_port(|_| true, |_| panic!("8080 is free: nobody is asked")), 8080);
        assert_eq!(first_port(|p| p != 8080, |_| true), 8080, "their llama-server");
        assert_eq!(first_port(|p| p != 8080, |_| false), 18080);
        assert_eq!(first_port(|p| p == 28080, |p| p != 8080), 28080, "only 8080 is looked at for a llama-server");
        assert_eq!(first_port(|_| false, |_| false), 8080, "the notice says it is taken");
    }

    #[test]
    fn only_the_writers_own_server_has_a_notice() {
        assert!(mode_notice(Mode::External).unwrap().contains("own llama-server runs on port 8080"));
        assert_eq!(mode_notice(Mode::Managed), None);
    }

    #[test]
    fn a_slow_restart_blocks_nothing_else() {
        let (app, h) = app(false, true);
        let app = Arc::new(app);
        let new = Settings { grammar_dir: "elsewhere".into(), ..app.settings() };
        let restart = {
            let app = app.clone();
            spawn(move || app.apply_settings(new))
        };
        std::thread::sleep(Duration::from_millis(300)); // inside the 2 s start
        for (what, call) in [
            ("accept", Box::new(|| app.accept(7)) as Box<dyn Fn()>),
            ("pause", Box::new(|| app.pause(true))),
            ("notices", Box::new(|| drop(app.notices()))),
            ("settings", Box::new(|| drop(app.settings()))),
            ("server_status", Box::new(|| drop(app.server_status()))),
        ] {
            let t = Instant::now();
            call();
            assert!(t.elapsed() < Duration::from_millis(100), "{what} took {:?} during a restart", t.elapsed());
        }
        restart.join().unwrap();
        assert_eq!(h.starts.load(SeqCst), 2);
        assert!(app.settings().paused && app.settings().grammar_dir.as_path() == std::path::Path::new("elsewhere"));
        // Paused during the restart: the new checks are paused too.
        assert!(h.log.lock().unwrap().contains(&"2 pause true".to_string()), "{:?}", h.log.lock().unwrap());
    }

    /// A settings file path of its own for one test (removed first).
    fn file(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nitpicky-state-{name}-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn saving_settings_applies_the_never_list_without_a_restart() {
        let (app, h) = app(false, false);
        let path = file("never");
        let new = Settings { never: vec!["Slack.exe".into()], ..app.settings() };
        let notices = app.save_settings(&path, new, |_| vec![]).unwrap();
        assert_eq!(h.starts.load(SeqCst), 1, "the checks were restarted");
        assert_eq!(*h.log.lock().unwrap(), ["1 never slack.exe"]);
        assert_eq!(crate::settings::load(&path).0.never, ["slack.exe"]);
        assert!(notices.iter().all(|n| !n.contains("never")), "{notices:?}");
        let _ = std::fs::remove_file(&path);
    }

    /// A save with rules reaches the running checks at once (no restart), unknown ids are dropped before they are
    /// saved, a restart gives the new checks the rules, and Reset (an empty map) reaches them too.
    #[test]
    fn saving_rules_reaches_the_running_checks_without_a_restart() {
        let (app, h) = app(false, false);
        let path = file("rules");
        let change = |v: serde_json::Value| v.as_object().unwrap().clone();
        app.save_change(&path, change(serde_json::json!({ "rules": { "cap1": false, "no-such-rule": false, "spelling": true } })), |_| vec![]).unwrap();
        assert_eq!(h.starts.load(SeqCst), 1, "the checks were restarted");
        assert_eq!(*h.log.lock().unwrap(), ["1 rules cap1=false"]);
        let kept = std::collections::BTreeMap::from([("cap1".to_string(), false)]);
        assert_eq!((app.settings().rules, crate::settings::load(&path).0.rules), (kept.clone(), kept));
        // Saving something else leaves the rules alone and doesn't send them again.
        app.save_change(&path, change(serde_json::json!({ "never": ["slack.exe"] })), |_| vec![]).unwrap();
        assert_eq!(*h.log.lock().unwrap(), ["1 rules cap1=false", "1 never slack.exe"]);
        // New checks (a restart) start with the writer's rules.
        app.save_change(&path, change(serde_json::json!({ "grammar_dir": "elsewhere" })), |_| vec![]).unwrap();
        assert_eq!(h.starts.load(SeqCst), 2);
        assert!(logged(&h, "2 rules cap1=false").contains(&"2 rules cap1=false".to_string()), "{:?}", h.log.lock().unwrap());
        // Reset to defaults.
        app.save_change(&path, change(serde_json::json!({ "rules": {} })), |_| vec![]).unwrap();
        assert!(logged(&h, "2 rules ").contains(&"2 rules ".to_string()), "{:?}", h.log.lock().unwrap());
        assert!(app.settings().rules.is_empty() && crate::settings::load(&path).0.rules.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    /// A dialect the writer picks is saved, reaches the running checks at once with no restart, and comes back after a restart.
    #[test]
    fn the_dialect_is_saved_and_reaches_the_running_checks() {
        let (app, h) = app(false, false);
        let path = file("dialect");
        let change = |v: serde_json::Value| v.as_object().unwrap().clone();
        app.save_change(&path, change(serde_json::json!({ "dialect": "uk", "dialect_set": true })), |_| vec![]).unwrap();
        assert_eq!(crate::settings::load(&path).0.dialect, "uk");
        assert_eq!(h.starts.load(SeqCst), 1, "no restart");
        assert_eq!(h.log.lock().unwrap().last().unwrap(), "1 rules  +0 words 0 ignored uk");
        app.save_change(&path, change(serde_json::json!({ "rules": { "spelling-dialect": true } })), |_| vec![]).unwrap();
        assert!(app.settings().rule_set().on("spelling-dialect") && app.settings().rule_set().memory().dialect() == "uk");
        let _ = std::fs::remove_file(&path);
    }

    /// The dictionary, the dismissals and the dialect are saved with the settings (cleaned: lowercase single words, real keys), reach the
    /// running checks at once with no restart, come back after a restart, and `remember` adds one entry without disturbing the rest.
    #[test]
    fn the_writers_memory_is_saved_and_reaches_the_checks() {
        let (app, h) = app(false, false);
        let path = file("memory");
        let change = |v: serde_json::Value| v.as_object().unwrap().clone();
        let key = "a".repeat(40);
        let ignored = serde_json::json!([{ "key": key, "original": "teh", "replacement": "the", "context": "saw teh cat", "at": 5 }, { "key": "nope" }]);
        app.save_change(&path, change(serde_json::json!({ "dictionary": ["Kubernetes", "kubernetes", "two words", ""], "ignored": ignored, "dialect": "klingon" })), |_| vec![]).unwrap();
        let saved = crate::settings::load(&path).0;
        assert_eq!((saved.dictionary.clone(), saved.ignored.len(), saved.ignored[0].original.as_str(), saved.dialect.as_str()), (vec!["kubernetes".to_string()], 1, "teh", "us"));
        assert_eq!(app.settings().dictionary, saved.dictionary);
        assert_eq!(*h.log.lock().unwrap(), ["1 rules  +1 words 1 ignored us"], "the checks started with it");
        // one more word, applied to the running checks with no restart
        app.remember(&path, |s| s.dictionary.push("Zed".into())).unwrap();
        assert_eq!(h.starts.load(SeqCst), 1, "no restart");
        assert_eq!(h.log.lock().unwrap().last().unwrap(), "1 rules  +2 words 1 ignored us");
        assert_eq!(crate::settings::load(&path).0.dictionary, ["kubernetes", "zed"]);
        // an unrelated save doesn't send it again
        let n = h.log.lock().unwrap().len();
        app.save_change(&path, change(serde_json::json!({ "never": ["slack.exe"] })), |_| vec![]).unwrap();
        assert_eq!(h.log.lock().unwrap().len(), n + 1, "only the never list went");
        // removing from the list (the settings screen) brings it back: the checks have no ignored key then, and the session forgets its own hiding
        app.save_change(&path, change(serde_json::json!({ "ignored": [] })), |_| vec![]).unwrap();
        let log = h.log.lock().unwrap().clone();
        assert_eq!(&log[log.len() - 2..], ["1 rules  +2 words 0 ignored us", "1 forget"]);
        // a restart gives the new checks the memory
        app.save_change(&path, change(serde_json::json!({ "grammar_dir": "elsewhere" })), |_| vec![]).unwrap();
        assert!(logged(&h, "2 rules  +2 words 0 ignored us").contains(&"2 rules  +2 words 0 ignored us".to_string()), "{:?}", h.log.lock().unwrap());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_invalid_shortcut_is_refused_with_a_reason() {
        let (app, h) = app(false, false);
        let path = file("shortcut");
        let before = app.settings();
        for (keys, reason) in [
            ("Ctrl+", "isn't a key combination"),
            ("N", "needs Ctrl, Alt or the Windows key"),
            ("Shift+K", "needs Ctrl, Alt or the Windows key"),
            ("Ctrl+Shift+Alt+Enter", "the same"),
            // What apps already use: copy, paste, undo, save, find, print, a new window; Alt+F opens a File menu.
            ("Ctrl+C", "apps already use"),
            ("Ctrl+V", "apps already use"),
            ("Ctrl+Z", "apps already use"),
            ("Ctrl+S", "apps already use"),
            ("Ctrl+N", "apps already use"),
            ("Alt+F", "apps already use"),
            ("Ctrl+Shift+N", "private window"),
        ] {
            let new = Settings { check_shortcut: keys.into(), never: vec!["slack.exe".into()], ..app.settings() };
            let why = app.save_settings(&path, new, |_| panic!("registered a refused shortcut")).unwrap_err();
            assert!(why.contains(reason) && (why.contains(keys) || reason == "the same"), "{keys}: {why}");
        }
        // With a second modifier they are free; the default stays allowed.
        for keys in ["Ctrl+Shift+C", "Ctrl+Alt+V", "Ctrl+Alt+Enter"] {
            assert_eq!(crate::shortcut::refused(&Settings { check_shortcut: keys.into(), ..Settings::default() }), None, "{keys}");
        }
        assert!(!path.exists(), "a refused change was saved");
        assert_eq!(app.settings(), before);
        assert!(h.log.lock().unwrap().is_empty(), "{:?}", h.log.lock().unwrap());
    }

    #[test]
    fn folder_paths_lose_their_quotes_and_an_empty_folder_is_refused() {
        let (app, _h) = app(false, false);
        let path = file("paths");
        let models = std::env::temp_dir().join("nitpicky-models-quoted");
        let quoted = format!("  \"{}\" ", models.display());
        let new = Settings { model_dir: quoted.into(), llama_server: Some(r#" "C:\llama\llama-server.exe""#.into()), ..app.settings() };
        app.save_settings(&path, new, |_| vec![]).unwrap();
        let saved = crate::settings::load(&path).0;
        assert_eq!(saved.model_dir, models);
        assert_eq!(saved.llama_server.as_deref(), Some(std::path::Path::new(r"C:\llama\llama-server.exe")));
        for empty in ["", "  ", "\"\""] {
            let why = app.save_settings(&path, Settings { grammar_dir: empty.into(), ..app.settings() }, |_| vec![]).unwrap_err();
            assert!(why.contains("grammar folder") && why.contains("empty"), "{empty:?}: {why}");
            let why = app.save_settings(&path, Settings { model_dir: empty.into(), ..app.settings() }, |_| vec![]).unwrap_err();
            assert!(why.contains("model folder") && why.contains("empty"), "{empty:?}: {why}");
        }
        let _ = std::fs::remove_file(&path);
    }

    /// The settings window sends only what it changed: a tray Pause since it last read the settings stays.
    #[test]
    fn a_change_keeps_a_pause_made_since() {
        let (app, _h) = app(false, false);
        let path = file("change");
        app.pause(true);
        let change = serde_json::json!({ "grammar_model": "12b" }).as_object().unwrap().clone();
        app.save_change(&path, change, |_| vec![]).unwrap();
        assert!(app.settings().paused && app.settings().careful(), "{:?}", app.settings());
        let saved = crate::settings::load(&path).0;
        assert!(saved.paused && saved.careful(), "{saved:?}");
        let _ = std::fs::remove_file(&path);
    }

    /// Picking a rewriter in Settings is a choice: it is kept as made (an old file's "1.7b" is only the old default, and moves to the 2B).
    #[test]
    fn picking_a_rewriter_is_remembered_as_a_choice() {
        let (app, _h) = app(false, false);
        let path = file("rewriter-choice");
        assert!(!app.settings().rewriter_chosen);
        app.save_change(&path, serde_json::json!({ "fast_rewrites": true }).as_object().unwrap().clone(), |_| vec![]).unwrap();
        assert!(!app.settings().rewriter_chosen, "another setting isn't a rewriter choice");
        app.save_change(&path, serde_json::json!({ "rewriter": "4b" }).as_object().unwrap().clone(), |_| vec![]).unwrap();
        let saved = crate::settings::load(&path).0;
        assert_eq!((saved.rewriter.as_str(), saved.rewriter_chosen, saved.fast_rewrites), ("4b", true, true), "{saved:?}");
        assert!(app.save_change(&path, serde_json::json!({ "rewriter": "1.7b" }).as_object().unwrap().clone(), |_| vec![]).is_err(), "the 1.7B is gone");
        let _ = std::fs::remove_file(&path);
    }

    /// The first-run window closing: the settings now are saved once, so it never shows again; a file already there is kept.
    #[test]
    fn closing_the_first_run_window_saves_the_settings_only_when_there_is_no_file() {
        let (app, _h) = app(false, false);
        let path = file("first");
        app.pause(true);
        app.save_if_missing(&path).unwrap();
        assert_eq!(crate::settings::load(&path), (app.settings(), None));
        std::fs::write(&path, r#"{"never": ["slack.exe"]}"#).unwrap();
        app.save_if_missing(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"never": ["slack.exe"]}"#);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_model_folder_is_saved_but_reported() {
        let (app, _h) = app(false, false);
        let path = file("models");
        let missing = std::env::temp_dir().join("nitpicky-models-not-here");
        let new = Settings { model_dir: missing.clone(), ..app.settings() };
        let notices = app.save_settings(&path, new, |_| vec![]).unwrap();
        let shown = missing.display().to_string();
        assert!(notices.iter().any(|n| n.contains(&shown) && n.contains("doesn't exist")), "{notices:?}");
        assert_eq!(crate::settings::load(&path).0.model_dir, missing);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_shortcut_notice_is_replaced_by_the_next_save_and_notices_never_repeat() {
        let (app, _h) = app(false, false);
        let path = file("notices");
        app.add_notice("kept".into());
        app.add_notice("kept".into());
        let s = app.settings();
        let notices = app.save_settings(&path, s.clone(), |_| vec!["taken".into()]).unwrap();
        assert_eq!(notices.iter().filter(|n| *n == "taken" || *n == "kept").count(), 2, "{notices:?}");
        let notices = app.save_settings(&path, s, |_| vec![]).unwrap();
        assert!(!notices.contains(&"taken".to_string()), "{notices:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_old_checks_updates_stop_at_a_restart() {
        let (app, h) = app(false, false);
        app.apply_settings(Settings { grammar_dir: "elsewhere".into(), ..app.settings() });
        let (old, new) = {
            let s = h.senders.lock().unwrap();
            (s[0].clone(), s[1].clone())
        };
        old.send(update("old")).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        new.send(update("new")).unwrap();
        let t = Instant::now();
        while h.emitted.lock().unwrap().len() < 2 && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*h.emitted.lock().unwrap(), [blank(), update("new")]);
    }

    /// The extras (Sources, Read aloud, Word lookup, the voice) never restart the model server; the rewriter choice does.
    #[test]
    fn the_extras_never_restart_the_server() {
        let s = Settings::default();
        for other in [Settings { citations: true, ..s.clone() }, Settings { read_aloud: true, ..s.clone() }, Settings { word_lookup: true, ..s.clone() }, Settings { voice: "bf_emma".into(), ..s.clone() }, Settings { voice_speed: 1.5, ..s.clone() }] {
            assert!(!server_differs(&s, &other), "{other:?}");
        }
        assert!(server_differs(&s, &Settings { rewriter: "4b".into(), ..s.clone() }));
        let config = |s: &Settings| server_config(s, 8080);
        assert!(config(&s).get("humanizer").is_none());
    }

    /// Each switch's card is matched to llama-server's own Vulkan list by name. A card llama.cpp doesn't list, one that is gone, and an
    /// off switch leave the section on the processor.
    #[test]
    fn the_server_gets_the_vulkan_device_of_each_switchs_card() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner()); // the fallback notes are the process's
        use crate::machine::Card;
        use crate::settings::{CardId, GpuChoice};
        let arc = Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, dxgi_index: 0, ..Card::default() };
        let amd = Card { name: "AMD Radeon RX 7600".into(), memory_mb: 8176, dxgi_index: 1, ..Card::default() };
        let vulkan = vec![("Vulkan0".to_string(), "Intel(R) Arc(TM) 140T GPU (16GB)".to_string())];
        let on = |c: &Card| GpuChoice { on: true, card: Some(CardId { name: c.name.clone(), memory_mb: c.memory_mb }) };
        let s = Settings { grammar_gpu: on(&arc), rewriter_gpu: on(&amd), grammar_model: GrammarModel::TwelveB, ..Settings::default() };
        let cards = [arc.clone(), amd.clone()];
        let pass = crate::gpu_check::GpuVerdict::Passed { cpu_s: 1.0, gpu_s: 0.5, slower: false };
        let mut checks = crate::gpu_check::GpuChecks::default();
        let v = env!("CARGO_PKG_VERSION");
        assert_eq!(server_devices(&s, &cards, &vulkan, &checks), (None, None), "a card that was never checked is not used");
        checks.remember(crate::gpu_check::Section::Grammar, "12b", &arc, v, &pass);
        checks.remember(crate::gpu_check::Section::Rewriter, "2b", &amd, v, &pass);
        checks.remember(crate::gpu_check::Section::Rewriter, "2b", &arc, v, &pass);
        assert_eq!(server_devices(&s, &cards, &vulkan, &checks), (Some("Vulkan0".to_string()), None), "llama.cpp can't use the AMD card");
        assert_eq!(server_devices(&Settings { rewriter_gpu: on(&arc), ..s.clone() }, &cards, &vulkan, &checks), (Some("Vulkan0".to_string()), Some("Vulkan0".to_string())));
        assert_eq!(server_devices(&s, &[amd.clone()], &vulkan, &checks), (None, None), "the saved card is gone");
        assert_eq!(server_devices(&Settings::default(), &cards, &vulkan, &checks), (None, None), "both switches off");
        assert_eq!(server_devices(&s, &cards, &[], &checks), (None, None), "a CPU-only llama-server");
    }

    /// The server gets a person's own files only while they are chosen; choosing one without having it is refused; a file that has gone leaves the
    /// choice as it is and says what is used meanwhile.
    #[test]
    fn own_models_go_to_the_server_only_while_they_are_chosen() {
        let dir = std::env::temp_dir().join(format!("nitpicky-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("mine.gguf");
        std::fs::write(&file, vec![0u8; 30]).unwrap();
        let own = settings::OwnModel { path: file.clone(), name: "Mine".into(), ..Default::default() };
        let has = Settings { own_rewriter: Some(own.clone()), own_grammar: Some(own.clone()), ..Settings::default() };
        let config = server_config(&has, 8080);
        assert_eq!((&config["own_rewriter"], &config["own_grammar"], &config["grammar_12b"]), (&serde_json::Value::Null, &serde_json::Value::Null, &false.into()));
        let on = Settings { rewriter: "own".into(), grammar_model: GrammarModel::Own, ..has.clone() };
        let config: ServerConfig = serde_json::from_value(server_config(&on, 8080)).unwrap();
        assert_eq!((config.own_rewriter.as_ref(), config.own_grammar.as_ref(), config.grammar_12b), (Some(&file), Some(&file), true));
        assert!(server_differs(&has, &on) && server_differs(&on, &Settings { own_rewriter: Some(settings::OwnModel { path: dir.join("b.gguf"), ..own.clone() }), ..on.clone() }));
        assert!(!server_differs(&has, &Settings { own_rewriter: None, ..has.clone() }), "one that isn't in use");
        assert!(usable(on.clone()).is_ok());
        for without in [Settings { own_rewriter: None, ..on.clone() }, Settings { own_grammar: None, ..on.clone() }] {
            assert_eq!(usable(without).unwrap_err(), "Choose a model of your own first.");
        }
        assert_eq!(own_notice(&on), None);
        // the card's check is for this file: another one, or a changed one, is checked again
        assert_eq!((check_model(&on, Section::Grammar), check_model(&on, Section::Rewriter)), ("own:mine.gguf:30".into(), "own:mine.gguf:30".into()));
        assert_eq!((job_sizes(&on, Section::Rewriter), job_sizes(&on, Section::Grammar).1), ((0, 30, 8192), 30));
        std::fs::remove_file(&file).unwrap();
        assert_eq!(own_notice(&on).unwrap(), format!("Your own rewriter's file isn't at {}, so Nitpicky 2B is used until it is back.", file.display()));
        assert_eq!(own_notice(&has), None);
        assert!(desk(&on, Some(GrammarModel::Own), true).careful && desk(&on, None, true).models.iter().any(|m| m.id == GrammarModel::Own && !m.usable));
        assert_eq!(desk(&Settings::default(), None, true).models.len(), 4, "the list has it only once there is one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A switch restarts the server (its preset has a device per section); the dictation switch doesn't touch the server.
    #[test]
    fn a_gpu_switch_restarts_the_server_but_dictations_does_not() {
        use crate::settings::{CardId, GpuChoice};
        let on = GpuChoice { on: true, card: Some(CardId { name: "X".into(), memory_mb: 1 }) };
        let s = Settings::default();
        // The grammar switch moves llama-server's 12B only; with Light or Standard it is the checks' own models (no restart).
        assert!(!server_differs(&s, &Settings { grammar_gpu: on.clone(), ..s.clone() }), "Light's switch leaves llama-server alone");
        let twelve = Settings { grammar_model: GrammarModel::TwelveB, ..s.clone() };
        assert!(server_differs(&twelve, &Settings { grammar_gpu: on.clone(), ..twelve.clone() }), "the 12B's switch restarts it");
        assert!(server_differs(&s, &Settings { rewriter_gpu: on.clone(), ..s.clone() }));
        assert!(!server_differs(&s, &Settings { dictation_gpu: on, ..s.clone() }));
        let config = server_config(&s, 8080);
        assert_eq!((&config["grammar_device"], &config["rewriter_device"]), (&serde_json::Value::Null, &serde_json::Value::Null));
    }

    /// What the check's tests stand on: a card, llama-server's own list, a folder for the saved passes.
    struct Env {
        cards: Vec<crate::machine::Card>,
        vulkan: Vec<(String, String)>,
        dir: PathBuf,
    }

    fn env(name: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("nitpicky-gpu-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let card = crate::machine::Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, shared_mb: 16000, dxgi_index: 0, driver: "32.0.101.6554".into() };
        Env { cards: vec![card], vulkan: vec![("Vulkan0".into(), "Intel(R) Arc(TM) 140T GPU (16GB)".into())], dir }
    }

    impl Env {
        fn gpu(&self, external: bool) -> GpuEnv<'_> {
            GpuEnv { cards: &self.cards, vulkan: &self.vulkan, state_dir: &self.dir, external }
        }
        fn card(&self) -> settings::CardId {
            settings::CardId { name: self.cards[0].name.clone(), memory_mb: self.cards[0].memory_mb }
        }
    }

    /// A runner whose card answers wrong on `wrong` sentences (and records that a check was running while it ran).
    struct Stand {
        wrong: usize,
        ran: Arc<std::sync::atomic::AtomicUsize>,
        saw_checking: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Stand {
        fn new(wrong: usize) -> Stand {
            Stand { wrong, ran: Arc::default(), saw_checking: Arc::default() }
        }
        fn answers(&self, n: usize, card: bool) -> crate::gpu_check::Run<Vec<Suggestion>> {
            self.ran.fetch_add(1, SeqCst);
            self.saw_checking.fetch_or(crate::gpu_check::checking(), SeqCst);
            let one = |i: usize| vec![Suggestion { start: i, end: i + 1, replacement: if card && i < self.wrong { "WRONG".into() } else { "ok".into() }, reason: "r".into(), kind: None, rule: None }];
            crate::gpu_check::Run { answers: (0..n).map(one).collect(), seconds: if card { 0.5 } else { 1.0 } }
        }
    }

    impl crate::gpu_check::Runner for Stand {
        fn grammar(&self, _: GrammarModel, d: Option<u32>, s: &[String]) -> Result<crate::gpu_check::Run<Vec<Suggestion>>, String> {
            Ok(self.answers(s.len(), d.is_some()))
        }
        fn llama(&self, _: crate::gpu_check::Llama, d: Option<&str>, p: &[String]) -> Result<crate::gpu_check::Run<String>, String> {
            let r = self.answers(p.len(), d.is_some());
            Ok(crate::gpu_check::Run { answers: r.answers.into_iter().map(|a| a[0].replacement.clone()).collect(), seconds: r.seconds })
        }
        fn speech(&self, _: Option<u32>) -> Result<crate::gpu_check::Run<String>, String> {
            Err("no clips".into())
        }
    }

    /// A card that loads but answers garbage ends with the switch off, in the file too, and the preset on the processor.
    #[test]
    fn a_card_that_answers_wrong_is_refused_and_the_switch_ends_off() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, h) = app(false, false);
        let (e, path) = (env("wrong"), file("gpu-wrong"));
        let stand = Stand::new(5);
        let v = app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &stand);
        assert_eq!(v, crate::gpu_check::GpuVerdict::Different { same: 15, of: 20 });
        assert!(stand.saw_checking.load(SeqCst), "the app says a check is running while it runs");
        assert!(!crate::gpu_check::checking(), "and stops saying it after");
        assert_eq!(app.settings().grammar_gpu, settings::GpuChoice::default());
        assert_eq!(settings::load(&path).0.grammar_gpu, settings::GpuChoice::default(), "off in the file too");
        assert!(!server_preset_names_a_device(&app.settings()), "the preset keeps device = none");
        assert_eq!(h.starts.load(SeqCst), 1, "the checks were not restarted for a refusal");
        // The checks were paused while it ran, then given back as the writer had them.
        let log = h.log.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|l| l.ends_with("pause true")).count(), 1, "{log:?}");
        assert_eq!(log.iter().filter(|l| l.ends_with("pause false")).count(), 1, "{log:?}");
        assert!(log.iter().position(|l| l.ends_with("pause true")) < log.iter().position(|l| l.ends_with("pause false")));
    }

    /// What a card must hold for a grammar model: the graphs the pipeline loads (one precision of each stage graph), not every file in the folder.
    #[test]
    fn a_grammar_models_size_counts_the_graphs_it_loads() {
        let dir = std::env::temp_dir().join(format!("nitpicky-sizes-{}", std::process::id()));
        let standard = dir.join("grammar/standard");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(standard.join("large")).unwrap();
        for (name, bytes) in [("model.onnx", 100), ("easy.onnx", 10), ("mlm.f16.onnx", 50), ("mlm.onnx", 200), ("detector.f16.onnx", 20), ("gap.f16.onnx", 5), ("model.fp16.onnx", 900), ("large/model.onnx", 400)] {
            std::fs::write(standard.join(name), vec![0u8; bytes]).unwrap();
        }
        std::fs::write(dir.join("models-12b.gguf"), vec![0u8; 30]).unwrap();
        let s = Settings { grammar_dir: dir.join("grammar"), model_dir: dir.clone(), ..Settings::default() };
        assert_eq!(job_sizes(&s, Section::Grammar), (100 + 10 + 50 + 20 + 5, 0, 4096));
        assert_eq!(job_sizes(&Settings { grammar_model: GrammarModel::Thorough, ..s.clone() }, Section::Grammar).0, 100 + 10 + 50 + 20 + 5 + 400);
        std::fs::create_dir_all(standard.join("deberta-large")).unwrap();
        std::fs::write(standard.join("deberta-large/model.onnx"), [0u8; 300]).unwrap();
        assert_eq!(job_sizes(&Settings { grammar_model: GrammarModel::DebertaLarge, ..s.clone() }, Section::Grammar).0, 100 + 10 + 50 + 20 + 5 + 300);
        assert_eq!(job_sizes(&s, Section::Rewriter), (0, 0, 8192), "no rewriter file there");
    }

    /// What the other switches put on the same card is summed for a check (the rewriter, the speech
    /// model, the 12B), a switch on another card or off counts for nothing.
    #[test]
    fn the_other_switches_on_the_same_card_are_summed() {
        use crate::machine::Card;
        let dir = std::env::temp_dir().join(format!("nitpicky-shared-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("speech/cohere-nano")).unwrap();
        let mb = 1 << 20;
        std::fs::write(dir.join(nitpicky_server::rewriter_file_named("2b")), vec![0u8; 3 * mb]).unwrap();
        std::fs::write(dir.join("speech/cohere-nano/model.onnx"), vec![0u8; mb]).unwrap();
        let (arc, amd) = (Card { name: "Arc".into(), memory_mb: 128, dxgi_index: 0, ..Card::default() }, Card { name: "AMD".into(), memory_mb: 8192, dxgi_index: 1, ..Card::default() });
        let on = |c: &Card| settings::GpuChoice { on: true, card: Some(settings::CardId { name: c.name.clone(), memory_mb: c.memory_mb }) };
        let cards = [arc.clone(), amd.clone()];
        let base = Settings { model_dir: dir.clone(), rewriter: "2b".into(), ..Settings::default() };
        assert_eq!(job_sizes(&base, Section::Rewriter).1, 3 * mb as u64);
        let gb = |s: &Settings, section| shared_gb(s, section, &arc, &cards);
        assert_eq!(gb(&base, Section::Grammar), 0.0, "nothing else is on");
        let mut s = Settings { rewriter_gpu: on(&arc), dictation_gpu: on(&arc), ..base.clone() };
        s.dictation.model = "cohere-nano".into();
        let (_, rewriter, ctx) = job_sizes(&s, Section::Rewriter);
        let (speech, _, _) = job_sizes(&s, Section::Dictation);
        assert!(speech > 0);
        let want = crate::gpu_check::needs_gb(rewriter, ctx) + crate::gpu_check::needs_gb(speech, 0);
        assert!((gb(&s, Section::Grammar) - want).abs() < 1e-9, "the grammar switch sees the rewriter's and dictation's models: {}", gb(&s, Section::Grammar));
        assert!((gb(&s, Section::Rewriter) - crate::gpu_check::needs_gb(speech, 0)).abs() < 1e-9, "a section never counts itself");
        let elsewhere = Settings { rewriter_gpu: on(&amd), ..s.clone() };
        assert!((gb(&elsewhere, Section::Grammar) - crate::gpu_check::needs_gb(speech, 0)).abs() < 1e-9, "a switch on another card puts nothing here");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The desktop's own checks of the writer's text are recorded in timings.json too, a sentence at a time, under the
    /// model that runs them (the 12B's quick stage is Standard's), as the extension's route is.
    #[test]
    fn the_desktops_own_checks_are_recorded_in_the_timings() {
        let dir = std::env::temp_dir().join(format!("nitpicky-own-timings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let start: StartChecks = Box::new(|_: &Settings| Ok((Box::new(Fake { n: 0, hang: false, log: Log::default() }) as Box<dyn Checks>, channel().1)));
        let settings = Settings { grammar_model: GrammarModel::Light, model_dir: std::env::temp_dir().join("nitpicky-no-such-models"), ..Settings::default() };
        let app = App::with(settings, 0, |_, _| {}, start);
        let _ = nitpicky_win::run::timed_check("A short one. Another.", || { std::thread::sleep(Duration::from_millis(40)); Ok(()) });
        assert!(crate::machine::Timings::load(&dir).0.is_empty(), "nothing is kept before the app asks for it");
        app.record_check_times(dir.clone());
        let _ = nitpicky_win::run::timed_check("A short one. Another.", || { std::thread::sleep(Duration::from_millis(40)); Ok(()) });
        let kept = crate::machine::Timings::load(&dir).0;
        let key = crate::machine::timing_key("light", nitpicky_engine::gpu());
        assert_eq!(kept.keys().collect::<Vec<_>>(), [&key], "under the running model and device");
        assert!((0.015..0.06).contains(&kept[&key][0]), "{kept:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A check whose runner panics still gives everything back (the extension's checks, the pause, the "Checking" status, the runner's
    /// own clean-up), through one guard, not only after a normal return.
    #[test]
    fn a_check_that_panics_still_gives_everything_back() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        struct Boom(Arc<std::sync::atomic::AtomicUsize>);
        impl crate::gpu_check::Runner for Boom {
            fn grammar(&self, _: GrammarModel, _: Option<u32>, _: &[String]) -> Result<crate::gpu_check::Run<Vec<Suggestion>>, String> {
                panic!("the card's driver crashed");
            }
            fn llama(&self, _: crate::gpu_check::Llama, _: Option<&str>, _: &[String]) -> Result<crate::gpu_check::Run<String>, String> {
                Err("no".into())
            }
            fn speech(&self, _: Option<u32>) -> Result<crate::gpu_check::Run<String>, String> {
                Err("no".into())
            }
            fn done(&self) {
                self.0.fetch_add(1, SeqCst);
            }
        }
        let (app, h) = app(false, false);
        let (e, path) = (env("panic"), file("gpu-panic"));
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let boom = Boom(done.clone());
        let gone = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &boom)));
        assert!(gone.is_err(), "the panic goes on");
        assert!(!app.correct.is_held(), "the extension's checks are let in again");
        assert_eq!(app.checking(), "On", "the status stops saying it is checking");
        assert!(!crate::gpu_check::checking());
        let log = h.log.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|l| l.ends_with("pause false")).count(), 1, "the app's own checks are un-paused: {log:?}");
        assert_eq!(done.load(SeqCst), 1, "the runner puts its things back");
    }

    /// The status the popup shows says so while a card check runs, and only then.
    #[test]
    fn the_status_says_checking_the_graphics_card_while_it_runs() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, _) = app(false, false);
        let (e, path) = (env("status"), file("gpu-status"));
        assert_eq!(app.checking(), "On");
        struct Looks<'a>(&'a App, std::sync::Mutex<Vec<&'static str>>);
        impl Runner for Looks<'_> {
            fn grammar(&self, _: GrammarModel, d: Option<u32>, s: &[String]) -> Result<crate::gpu_check::Run<Vec<Suggestion>>, String> {
                self.1.lock().unwrap().push(self.0.checking());
                Stand::new(0).grammar(GrammarModel::Standard, d, s)
            }
            fn llama(&self, _: crate::gpu_check::Llama, _: Option<&str>, _: &[String]) -> Result<crate::gpu_check::Run<String>, String> {
                Err("not here".into())
            }
            fn speech(&self, _: Option<u32>) -> Result<crate::gpu_check::Run<String>, String> {
                Err("not here".into())
            }
        }
        let looks = Looks(&app, Default::default());
        app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &looks);
        assert_eq!(looks.1.lock().unwrap()[0], "Checking the graphics card…");
        assert_eq!(app.checking(), "On");
    }

    /// The preset's text for `s` with the device the switches would give: any "n-gpu-layers" means a card.
    fn server_preset_names_a_device(s: &Settings) -> bool {
        let config = server_config(s, 8080);
        config["grammar_device"].is_string() || config["rewriter_device"].is_string()
    }

    #[test]
    fn a_card_that_agrees_is_turned_on_remembered_and_not_checked_again() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, h) = app(false, false);
        let (e, path) = (env("agrees"), file("gpu-agrees"));
        let stand = Stand::new(0);
        let v = app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &stand);
        assert!(matches!(v, crate::gpu_check::GpuVerdict::Passed { slower: false, .. }), "{v:?}");
        let on = settings::GpuChoice { on: true, card: Some(e.card()) };
        assert_eq!((app.settings().grammar_gpu, settings::load(&path).0.grammar_gpu), (on.clone(), on), "on, in the app and the file");
        assert_eq!(h.starts.load(SeqCst), 2, "the checks start again to load the models on the card");
        // Remembered: the same card and model again is not run.
        let ran = stand.ran.load(SeqCst);
        let again = app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &stand);
        assert_eq!((again, stand.ran.load(SeqCst)), (v, ran));
        // A driver update asks again.
        let mut newer = env("agrees2");
        newer.dir = e.dir.clone();
        newer.cards[0].driver = "32.0.101.9999".into();
        app.gpu_check(&path, crate::gpu_check::Section::Grammar, &newer.card(), &newer.gpu(false), &stand);
        assert!(stand.ran.load(SeqCst) > ran, "a new driver was checked again");
    }

    #[test]
    fn a_card_that_is_gone_or_a_busy_check_is_a_failure_not_a_crash() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, _) = app(false, false);
        let (e, path) = (env("gone"), file("gpu-gone"));
        let nobody = settings::CardId { name: "No such card".into(), memory_mb: 1 };
        assert!(matches!(app.gpu_check(&path, crate::gpu_check::Section::Grammar, &nobody, &e.gpu(false), &Stand::new(0)), crate::gpu_check::GpuVerdict::Failed { .. }));
        let busy = crate::gpu_check::Busy::start().unwrap();
        assert!(matches!(app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &Stand::new(0)), crate::gpu_check::GpuVerdict::Failed { .. }));
        drop(busy);
        assert_eq!(app.settings().grammar_gpu, settings::GpuChoice::default());
    }

    /// A re-check that passes with the saved choice unchanged (the switch was on, its pass out of date) starts the checks again, so the
    /// models load on the card; one for a switch already in use doesn't restart anything.
    #[test]
    fn a_recheck_that_passes_with_the_saved_choice_unchanged_restarts_the_checks() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, h) = app(false, false);
        let (e, path) = (env("recheck"), file("gpu-recheck"));
        let on = settings::GpuChoice { on: true, card: Some(e.card()) };
        app.save_change(&path, serde_json::json!({ "grammarGpu": on }).as_object().cloned().unwrap(), |_| vec![]).unwrap();
        let starts = h.starts.load(SeqCst);
        let v = app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &Stand::new(0));
        assert!(matches!(v, crate::gpu_check::GpuVerdict::Passed { .. }), "{v:?}");
        assert_eq!(app.settings().grammar_gpu, on, "the choice is the same");
        assert_eq!(h.starts.load(SeqCst), starts + 1, "the checks started again");
        // now its pass is current and it is in use: asking again restarts nothing
        app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &Stand::new(0));
        assert_eq!(h.starts.load(SeqCst), starts + 1);
    }

    /// After a model server start, a section whose card failed shows the note, one that got its card clears it, one that never asked is left.
    #[test]
    fn a_failed_card_note_is_set_for_the_section_that_failed_and_cleared_by_a_good_start() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let c = |g: bool, r: bool| nitpicky_server::CardFallback { cfg: serde_json::from_value(serde_json::json!({"model_dir": "m", "state_dir": "s"})).unwrap(), grammar: g, rewriter: r };
        note_card_fallback((true, true), Some(&c(false, true)));
        assert_eq!((crate::gpu_check::note(Section::Grammar), crate::gpu_check::note(Section::Rewriter).as_deref()), (None, Some("Your graphics card couldn't load it, so the processor is used.")));
        note_card_fallback((false, false), None);
        assert!(crate::gpu_check::note(Section::Rewriter).is_some(), "a start that asked for no card says nothing about the note");
        note_card_fallback((false, true), None);
        assert_eq!(crate::gpu_check::note(Section::Rewriter), None, "its card loaded this time");
    }

    /// The grammar models failing on the card put them back on the processor, with a note in the grammar section; a switch that is off does nothing.
    #[test]
    fn a_card_that_fails_in_use_puts_the_grammar_models_back_on_the_processor_with_a_note() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, h) = app(false, false);
        let path = file("gpu-lost");
        app.card_failed("onnx runtime: DXGI_ERROR_DEVICE_REMOVED");
        assert_eq!((h.starts.load(SeqCst), crate::gpu_check::note(Section::Grammar)), (1, None), "the switch is off: nothing happens");
        let e = env("lost");
        app.save_change(&path, serde_json::json!({ "grammarGpu": settings::GpuChoice { on: true, card: Some(e.card()) } }).as_object().cloned().unwrap(), |_| vec![]).unwrap();
        let starts = h.starts.load(SeqCst);
        app.card_failed("onnx runtime: DXGI_ERROR_DEVICE_REMOVED");
        assert_eq!(h.starts.load(SeqCst), starts + 1, "the checks started again");
        assert_eq!(crate::gpu_check::note(Section::Grammar).as_deref(), Some("The graphics card stopped working (DXGI_ERROR_DEVICE_REMOVED), so Nitpicky is using the processor."));
        crate::gpu_check::set_note(Section::Grammar, None);
    }

    /// A check refused because another is still running says nothing about the card, so a switch that was on stays on (it was saved off).
    #[test]
    fn a_busy_check_does_not_turn_a_saved_switch_off() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, _) = app(false, false);
        let (e, path) = (env("busy-keeps"), file("gpu-busy-keeps"));
        let on = settings::GpuChoice { on: true, card: Some(e.card()) };
        app.save_change(&path, serde_json::json!({ "grammarGpu": on }).as_object().cloned().unwrap(), |_| vec![]).unwrap();
        let busy = crate::gpu_check::Busy::start().unwrap();
        assert!(matches!(app.gpu_check(&path, crate::gpu_check::Section::Grammar, &e.card(), &e.gpu(false), &Stand::new(0)), crate::gpu_check::GpuVerdict::Failed { .. }));
        drop(busy);
        assert_eq!((app.settings().grammar_gpu, settings::load(&path).0.grammar_gpu), (on.clone(), on), "still on, in the app and the file");
    }

    /// The writer's own llama-server decides where its models run: the rewriter's switch is refused and stays off.
    #[test]
    fn external_mode_refuses() {
        let _one = crate::gpu_check::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, _) = app(false, false);
        let (e, path) = (env("external"), file("gpu-external"));
        let stand = Stand::new(0);
        assert_eq!(app.gpu_check(&path, crate::gpu_check::Section::Rewriter, &e.card(), &e.gpu(true), &stand), crate::gpu_check::GpuVerdict::External);
        assert_eq!((app.settings().rewriter_gpu, stand.ran.load(SeqCst)), (settings::GpuChoice::default(), 0));
        // The rewriter's own switch turns on the same way once it passes, and doesn't restart the grammar checks.
        let (app, h) = self::app(false, false);
        assert!(matches!(app.gpu_check(&path, crate::gpu_check::Section::Rewriter, &e.card(), &e.gpu(false), &stand), crate::gpu_check::GpuVerdict::Passed { .. }));
        assert_eq!((app.settings().rewriter_gpu.on, h.starts.load(SeqCst)), (true, 1));
    }

    // "Never check this box" from the card or the panel, and its undo in Settings.
    fn field_with(id: Option<nitpicky_win::policy::BoxId>) -> Update {
        let field = nitpicky_win::field::FieldInfo { app: "mail.exe".into(), rect: nitpicky_win::field::Rect { left: 0, top: 0, width: 100, height: 50 }, box_id: id };
        Update { field: Some(field), ..blank() }
    }

    /// Sends the update for a focused field and waits for the app to have seen it.
    fn focus(app: &App, h: &Hooks, id: Option<nitpicky_win::policy::BoxId>) {
        h.senders.lock().unwrap()[0].send(field_with(id.clone())).unwrap();
        let t = Instant::now();
        while app.shown_box() != id && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn never_this_box_keeps_the_box_in_front_saves_it_and_tells_the_checks_and_only_that_box() {
        use nitpicky_win::policy::box_id;
        let (app, h) = app(false, false);
        let path = file("never-box");
        let body = box_id("mail.exe", "Body", "", "");
        focus(&app, &h, body.clone());
        app.never_box(&path).unwrap();
        app.never_box(&path).unwrap();
        assert_eq!(app.settings().boxes, [body.clone().unwrap()], "twice is once");
        assert_eq!(crate::settings::load(&path).0.boxes, [body.clone().unwrap()], "saved");
        assert!(logged(&h, "1 boxes mail.exe:Body").contains(&"1 boxes mail.exe:Body".to_string()), "the running checks are told, with no restart");
        assert_eq!(h.starts.load(SeqCst), 1);
        // undo: the list without it
        app.save_change(&path, serde_json::from_value(serde_json::json!({ "boxes": [] })).unwrap(), |_| vec![]).unwrap();
        assert!(app.settings().boxes.is_empty());
        assert_eq!(h.log.lock().unwrap().last().unwrap(), "1 boxes ");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_box_with_no_identity_is_refused_with_a_reason_and_nothing_is_saved() {
        let (app, h) = app(false, false);
        let path = file("never-box-none");
        focus(&app, &h, None);
        let why = app.never_box(&path).unwrap_err();
        assert!(why.contains("can't tell this box"), "{why}");
        assert!(app.settings().boxes.is_empty() && !path.exists());
    }
}
