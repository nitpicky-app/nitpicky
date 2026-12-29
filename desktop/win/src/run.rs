//! The run loop: the watcher thread (all UI Automation), the brain thread (the session and the
//! quick check) and the careful thread (the 12B through llama-server), talking over channels.

use crate::apply::{method_for, ApplyError};
use crate::field::{focused, foreground_exe, uia, Field, FieldInfo, Focus, Read, Rect, Ui, Window};
use crate::locate::{ancestors_of, covers_control, Range};
use crate::scroll::{Anchors, Scrolled};
use crate::policy::{Policy, Skip};
use crate::select::{append_to_field, field_text, peek, replace_selection, selection, selection_by_copy, Selected};
use crate::selwatch::{Memo, Sel};
use crate::session::{Session, Stage, Update};
use nitpicky_engine::edits::Suggestion;
use nitpicky_engine::rewrite::{rewrite_with, Options, Rewritten};
use nitpicky_engine::server::{Server, ServerError};
use nitpicky_engine::{Checked, Checker, Grammar, RuleSet};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::{Relaxed, SeqCst}};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{spawn, JoinHandle};
use std::time::{Duration, Instant};
use uiautomation::events::{CustomFocusChangedEventHandlerFn, UIFocusChangedEventHandler};
use uiautomation::UIElement;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_MENU};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow};

/// The typing pause before a read (the extension's), from the last keyboard or mouse input.
pub const PAUSE_MS: u32 = 500;
/// How long `Handle::selection` and `replace_selection` wait for the watcher.
const ANSWER: Duration = Duration::from_secs(5);
/// Reads kept for `Locate` and `Apply`: the session may still hold one older than the newest.
const KEPT_READS: usize = 4;
/// How long `covers_control` waits for the watcher (unless it has started): the pill is placed on every update.
const COVERS: Duration = Duration::from_millis(300);
/// How long the rewriter may say nothing at all before a rewrite gives up. Its words come as they are written, so a slow or busy computer never
/// reaches it: this is for loading the model and reading the text, which are silent. Stop works at any time.
const REWRITE_SILENCE: Duration = Duration::from_secs(300);
/// What one `Cmd::Locate` may spend: the items past it are answered with no rects (no line rather than one on the wrong word
/// after a scroll). A hung app's one timeout overruns it; the next relocate is then skipped.
const LOCATE_BUDGET: Duration = Duration::from_millis(200);
/// How long a check's update waits for its rects (`Locates::hold`) before it goes without them.
const HOLD: Duration = Duration::from_millis(300);
/// Locates the watchers have run (tests count them).
#[doc(hidden)]
pub static LOCATES: AtomicU64 = AtomicU64::new(0);
/// Rule toggles: the user's overrides, read at the start of every check (so a change applies on the next check, with no restart).
/// `Handle::set_rules` is the seam the desktop's settings use; until then it holds the defaults.
type SharedRules = Arc<Mutex<RuleSet>>;

fn current(rules: &SharedRules) -> RuleSet {
    rules.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The answer to a brain request once the handle has stopped.
const STOPPED: &str = "The checks have stopped.";

#[derive(Deserialize, Debug, Clone)]
pub struct Config {
    pub grammar: PathBuf,
    #[serde(default = "threads")]
    pub threads: usize,
    /// The quick checker's edits come from the grammar folder's `large/` model; `start` fails without it.
    #[serde(default)]
    pub thorough: bool,
    /// The gate's URL ("http://127.0.0.1:8080"): turns the careful stage on.
    pub careful: Option<String>,
    /// The gate's URL for `Handle::rewrite` (the model server loads the rewriter); None: no rewrites.
    #[serde(default)]
    pub rewriter: Option<String>,
    /// Exe names never read, on top of `policy::EXCLUDED`.
    #[serde(default)]
    pub never: Vec<String>,
    /// "Check new apps by default" is off, so only the exe names in `apps_on` are read (and none of `never`).
    #[serde(default)]
    pub skip_new_apps: bool,
    #[serde(default)]
    pub apps_on: Vec<String>,
    /// Single boxes turned off ("Never check this box").
    #[serde(default)]
    pub boxes: Vec<crate::policy::BoxId>,
    /// Exe names whose fixes are located on screen (`Item::rects`, for underlines: the app's notepad.exe and winword.exe).
    /// Elsewhere no Locate, no hold for one and no relocates: nothing draws the rects, and each Locate costs the app's UI thread.
    #[serde(default)]
    pub underline_apps: Vec<String>,
}

fn threads() -> usize {
    4
}

/// Where the seconds a check of the writer's text took go (a sentence's worth of them), set by the app for its speed estimate's real timings.
static CHECK_TIMER: Mutex<Option<Box<dyn Fn(f64) + Send>>> = Mutex::new(None);

/// From now on each check of a field's text that worked reports its seconds a sentence to `timer`.
pub fn set_check_timer(timer: impl Fn(f64) + Send + 'static) {
    *CHECK_TIMER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(timer));
}

/// Runs `check` on `text`; a check that worked reports its seconds divided by the text's sentences (a text with none reports nothing).
pub fn timed_check<T>(text: &str, check: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let start = Instant::now();
    let result = check();
    if result.is_ok() {
        let sentences = nitpicky_engine::edits::sentences_of(text, &[]).len();
        if let (Some(timer), true) = (&*CHECK_TIMER.lock().unwrap_or_else(|e| e.into_inner()), sentences > 0) {
            timer(start.elapsed().as_secs_f64() / sentences as f64);
        }
    }
    result
}

/// To the brain.
enum Msg {
    /// The new field (or why there is none), its visible lines and its window. Every rect the watcher sends comes with where
    /// the window was when it was taken (the session keeps them in one frame while the window moves).
    Focus(Option<FieldInfo>, Option<String>, Vec<Rect>, Option<Window>),
    /// The field's visible lines changed.
    Lines(Vec<Rect>, Option<Rect>),
    /// `Cmd::Place`'s answer: the field's place (None: it can't be asked), its lines and its window now.
    Placed(Option<Rect>, Vec<Rect>, Option<Window>),
    Typing(bool),
    /// The field's text as the writer starts typing (`Watcher::peek`): marks the fixes it changed, checks nothing.
    Edited(String),
    Text(u64, String),
    Checked(u64, Stage, Result<Checked, String>),
    /// The items' rects for a read, whether the Locate overran its budget (a slow or hung app), and the window's rect.
    Located(u64, Vec<(u64, Vec<Rect>)>, bool, Option<Rect>),
    /// An item's apply, by item id.
    Applied(u64, Result<(), ApplyError>),
    Accept(u64),
    Dismiss(u64),
    /// `Handle::unsure`.
    Unsure(bool),
    Pause(bool),
    /// `Handle::set_rules`: the rules or the writer's memory changed, so the same text is checked again at its next read.
    Rules,
    /// `Handle::forget_dismissed`: the writer took a dismissal back.
    Forget,
    /// `Handle::relocate`.
    Relocate,
    /// `Cmd::Scroll`'s answer: the field's text moved by (dx, dy); None: by how far can't be told (no fix's words left on
    /// screen to measure by).
    Scrolled(Option<(i32, i32)>),
    /// `Handle::scroll_settled`.
    ScrollSettled,
    /// `Handle::check_text`.
    CheckText(String, Sender<Result<Vec<Suggestion>, String>>),
    Stop,
}

/// A rewrite for the rewrite thread: its number (the newest asked, unless cancelled since) and where to answer.
struct RewriteJob {
    id: u64,
    text: String,
    opts: Options,
    reply: Sender<Result<Rewritten, String>>,
}

/// To the watcher.
enum Cmd {
    Locate(u64, Vec<(u64, usize, usize)>),
    Apply { read_id: u64, item: u64, suggestion: Suggestion },
    Selection(Ask<Result<Selected, String>>),
    ReplaceSelection(Selected, String, Ask<Result<(), ApplyError>>),
    /// `Handle::field_text` and `append_to_field`.
    FieldText(Selected, Ask<Result<String, String>>),
    Append(Selected, String, Ask<Result<(), ApplyError>>),
    Pause(bool),
    Never(Vec<String>),
    /// "Check new apps by default" (as `skip_new`) and the apps turned on.
    AppsOn(bool, Vec<String>),
    Boxes(Vec<crate::policy::BoxId>),
    Covers(Rect, Ask<Option<bool>>),
    /// `Handle::window_moved`.
    Place,
    /// `Handle::scrolled`.
    Scroll,
    /// `Handle::caret`.
    Caret(Ask<Option<usize>>),
    /// `Handle::selection_span`.
    SelectionSpan(Ask<Option<(usize, usize)>>),
    /// `Handle::text`.
    Text(Ask<Option<String>>),
    /// `Handle::peek_selection`.
    Peek(Ask<Option<Sel>>),
    /// `Handle::selection_by_copy`.
    SelectionCopy(Ask<Result<Selected, String>>),
    Stop,
}

/// A request its caller may give up on. Whoever claims it first decides: the watcher claims it
/// before starting, so a request the caller gave up on never runs (nothing is copied or typed
/// after the caller reported a timeout), and a caller whose request has started waits for its answer.
struct Ask<T> {
    claim: Arc<AtomicBool>,
    reply: Sender<T>,
}

impl<T> Ask<T> {
    fn run(self, op: impl FnOnce() -> T) {
        if !self.claim.swap(true, SeqCst) {
            let _ = self.reply.send(op());
        }
    }
}

/// Sends a request and waits `limit` for its answer; past it, gives up unless it has started
/// (then waits for it: the operations are bounded by UI Automation's timeouts). None: gave up,
/// or the watcher has stopped.
fn ask<T>(watcher: &Sender<Cmd>, limit: Duration, make: impl FnOnce(Ask<T>) -> Cmd) -> Option<T> {
    let (reply, rx) = channel();
    let claim = Arc::new(AtomicBool::new(false));
    let _ = watcher.send(make(Ask { claim: claim.clone(), reply }));
    match rx.recv_timeout(limit) {
        Ok(answer) => Some(answer),
        Err(RecvTimeoutError::Timeout) if claim.swap(true, SeqCst) => rx.recv().ok(),
        Err(_) => None,
    }
}

/// The running checks; `stop` or dropping the handle ends them.
pub struct Handle {
    brain: Sender<Msg>,
    watcher: Sender<Cmd>,
    threads: Vec<JoinHandle<()>>,
    /// The rewrite thread (None without `Config::rewriter`), and the newest rewrite's number: a rewrite stops before its next
    /// request once that moves on (a newer rewrite, `cancel_rewrite`, or MAX when stopping).
    rewrites: Option<Sender<RewriteJob>>,
    rewriting: Arc<AtomicU64>,
    /// A `Cmd::Scroll` waits for the watcher (it clears this when it takes it).
    scroll: Arc<AtomicBool>,
    rules: SharedRules,
}

impl Handle {
    /// The rules the next checks run under (the user's overrides only; `RuleSet::default()` is today's behaviour). No restart.
    pub fn set_rules(&self, rules: RuleSet) {
        *self.rules.lock().unwrap_or_else(|e| e.into_inner()) = rules;
        let _ = self.brain.send(Msg::Rules);
    }

    /// A dismissal taken back (the settings list): what this session hid by its own page-only key shows again at the next read.
    pub fn forget_dismissed(&self) {
        let _ = self.brain.send(Msg::Forget);
    }

    pub fn accept(&self, id: u64) {
        let _ = self.brain.send(Msg::Accept(id));
    }

    pub fn dismiss(&self, id: u64) {
        let _ = self.brain.send(Msg::Dismiss(id));
    }

    /// Shows the fixes the engine isn't sure of among the current field's, or hides them again.
    pub fn unsure(&self, on: bool) {
        let _ = self.brain.send(Msg::Unsure(on));
    }

    /// To the brain first (resuming, it then takes the watcher's new focus), then straight to the watcher: it stops reading even
    /// while the brain is busy.
    pub fn pause(&self, on: bool) {
        let _ = self.brain.send(Msg::Pause(on));
        let _ = self.watcher.send(Cmd::Pause(on));
    }

    /// Finds the current items' words again and sends an update if any moved within the window (scrolled; a window move is
    /// `window_moved`'s: rects are kept in the window's frame); nothing without a
    /// field's read, outside `Config::underline_apps`, while the writer is typing, while another Locate is in flight (they never
    /// pile up) or while a check's update waits for its rects.
    /// Each Locate spends at most LOCATE_BUDGET.
    // ponytail: the items are located in text order within the budget, so past ~40-100 items (a long Word document) the later
    // ones get no line; locate only the items near the visible lines then.
    pub fn relocate(&self) {
        let _ = self.brain.send(Msg::Relocate);
    }

    /// The field's window has stopped moving (or was resized): the field's place and lines are taken again, then the fixes'
    /// rects (a relocate). Once per move: the app follows the move itself meanwhile.
    pub fn window_moved(&self) {
        let _ = self.watcher.send(Cmd::Place);
    }

    /// The field's text may have scrolled (the app's WinEvent hook saw a scroll bar move): the fixes' rects move with it at once,
    /// by how far one of their words moved (`scroll::Anchors`: one UI Automation call), and an update goes out if they moved.
    /// At most one measure waits for the watcher: a slow app's frames don't queue up (ahead of an Accept).
    pub fn scrolled(&self) {
        ask_scroll(&self.scroll, &self.watcher);
    }

    /// The field's text has stopped scrolling: the fixes' exact rects (a relocate), unless the text was edited since the last
    /// read (typing scrolled it: the writer's app is busiest then, and the read after the pause locates anyway).
    pub fn scroll_settled(&self) {
        let _ = self.brain.send(Msg::ScrollSettled);
    }

    /// A new never-check list; the field in front is looked at again under it.
    pub fn set_never(&self, never: Vec<String>) {
        let _ = self.watcher.send(Cmd::Never(never));
    }

    /// "Check new apps by default" off (`skip_new`) and the apps turned on; the field in front is looked at again under them.
    pub fn set_apps_on(&self, skip_new: bool, allow: Vec<String>) {
        let _ = self.watcher.send(Cmd::AppsOn(skip_new, allow));
    }

    /// The boxes turned off ("Never check this box"); the field in front is looked at again under them.
    pub fn set_boxes(&self, boxes: Vec<crate::policy::BoxId>) {
        let _ = self.watcher.send(Cmd::Boxes(boxes));
    }

    /// The foreground app's selected text. Blocks on the watcher: 5 s unless it has started.
    pub fn selection(&self) -> Result<Selected, String> {
        ask(&self.watcher, ANSWER, Cmd::Selection).unwrap_or_else(|| Err("The app didn't answer in time.".into()))
    }

    /// Replaces the selection read by `selection`. Blocks on the watcher: 5 s unless it has
    /// started; a timeout means nothing was typed.
    pub fn replace_selection(&self, sel: &Selected, text: &str) -> Result<(), ApplyError> {
        ask(&self.watcher, ANSWER, |a| Cmd::ReplaceSelection(sel.clone(), text.into(), a))
            .unwrap_or_else(|| Err(ApplyError::Failed("the app didn't answer in time".into())))
    }

    /// The whole text of the field `sel` was read in (up to 20,000 characters), through its TextPattern.
    pub fn field_text(&self, sel: &Selected) -> Result<String, String> {
        ask(&self.watcher, ANSWER, |a| Cmd::FieldText(sel.clone(), a)).unwrap_or_else(|| Err("The app didn't answer in time.".into()))
    }

    /// Pastes `text` at the very end of the field `sel` was read in (Add citation's reference list). Same wait as `replace_selection`.
    pub fn append_to_field(&self, sel: &Selected, text: &str) -> Result<(), ApplyError> {
        ask(&self.watcher, ANSWER, |a| Cmd::Append(sel.clone(), text.into(), a))
            .unwrap_or_else(|| Err(ApplyError::Failed("the app didn't answer in time".into())))
    }

    /// The quick check's suggestions for `text` (not a field: the selection), positions in characters of `text`. Blocks until
    /// the brain answers (behind a check or a rewrite it is busy with).
    pub fn check_text(&self, text: &str) -> Result<Vec<Suggestion>, String> {
        let (tx, rx) = channel();
        let _ = self.brain.send(Msg::CheckText(text.into(), tx));
        rx.recv().unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// `text` rewritten by the rewriter on the gate (`Config::rewriter`), passage by passage, on a thread of its own; a rewrite
    /// that adds a grammar mistake (its own quick checker counts them) is retried. At most 120 s for each passage. Blocks
    /// until it is done, cancelled (`cancel_rewrite`, or a newer `rewrite`: before its next request) or the handle stops.
    pub fn rewrite(&self, text: &str) -> Result<Rewritten, String> {
        self.rewrite_as(text, Options::default())
    }

    /// `rewrite` decoded as `opts` says: best of 4 (Thorough), or "Rewrite more" (`Mode::Force`, keeping `opts.fallback`'s passages
    /// where it finds nothing).
    pub fn rewrite_as(&self, text: &str, opts: Options) -> Result<Rewritten, String> {
        let Some(jobs) = &self.rewrites else { return Err("The rewriter isn't set up.".into()) };
        let id = self.rewriting.fetch_add(1, SeqCst) + 1;
        let (reply, rx) = channel();
        let _ = jobs.send(RewriteJob { id, text: text.into(), opts, reply });
        rx.recv().unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// Stops the rewrite in progress before its next request (the selection panel closed).
    pub fn cancel_rewrite(&self) {
        self.rewriting.fetch_add(1, SeqCst);
    }

    /// What the focused field's selection is and where, for the selection row and the pill (selwatch.rs): a TextPattern read, never
    /// a copy. None: no field, paused, or the app doesn't answer in 300 ms.
    pub fn peek_selection(&self) -> Option<Sel> {
        ask(&self.watcher, COVERS, Cmd::Peek).flatten()
    }

    /// `selection`, read by Ctrl+C: for a field `peek_selection` called unreadable, from the writer's click on "Use selected text".
    pub fn selection_by_copy(&self) -> Result<Selected, String> {
        ask(&self.watcher, ANSWER, Cmd::SelectionCopy).unwrap_or_else(|| Err("The app didn't answer in time.".into()))
    }

    /// Where the caret is in the newest read's text (characters), for the click card (hover.rs): None with a selection, no field or
    /// read, or when the app doesn't answer in 300 ms.
    // ponytail: the newest read, not the read the fixes were made from; a text edited since a check is marked (`Update::edited`)
    // and its Accept is refused, so a card opened on a shifted word does no harm. Pass the read's id if that proves wrong.
    pub fn caret(&self) -> Option<usize> {
        ask(&self.watcher, COVERS, Cmd::Caret).flatten()
    }

    /// Where the selection is in the newest read's text (characters, start and end), for the pill's count of the suggestions inside it: None with nothing
    /// selected, no field or read, or when the app doesn't answer in 300 ms.
    pub fn selection_span(&self) -> Option<(usize, usize)> {
        ask(&self.watcher, COVERS, Cmd::SelectionSpan).flatten()
    }

    /// The text of the newest read of the focused field (the panel's Stats tab and the pill's word count): what was read for the last check, not a
    /// new read. None: no field, no read yet, or the app doesn't answer in 300 ms.
    pub fn text(&self) -> Option<String> {
        ask(&self.watcher, COVERS, Cmd::Text).flatten()
    }

    /// Whether the pill at `spot` would cover one of the app's controls (`locate::covers_control`: control types only).
    /// None when it can't say: no field, UI Automation failed (a hung app), or the watcher didn't start on it within 300 ms.
    pub fn covers_control(&self, spot: Rect) -> Option<bool> {
        self.coverage().covers_control(spot)
    }

    /// `covers_control` for another thread.
    pub fn coverage(&self) -> Coverage {
        Coverage(self.watcher.clone())
    }

    /// Ends every thread and waits for them (what dropping the handle does).
    pub fn stop(self) {
        drop(self);
    }
}

/// `Handle::covers_control` for another thread (`Send`, cloneable); None once the handle has stopped.
#[derive(Clone)]
pub struct Coverage(Sender<Cmd>);

impl Coverage {
    pub fn covers_control(&self, spot: Rect) -> Option<bool> {
        ask(&self.0, COVERS, |a| Cmd::Covers(spot, a)).flatten()
    }
}

impl Drop for Handle {
    /// UI Automation is dropped on its own thread.
    // ponytail: waits for a careful request already in flight (up to the 120 s timeout); give
    // Server a cancel if quitting mid-request must be instant.
    fn drop(&mut self) {
        // The rewrite thread isn't waited for: it holds no UI Automation, and a request in flight can take up to 2 minutes.
        self.rewriting.store(u64::MAX, SeqCst);
        self.rewrites = None;
        let _ = self.brain.send(Msg::Stop);
        let _ = self.watcher.send(Cmd::Stop);
        for t in std::mem::take(&mut self.threads) {
            let _ = t.join();
        }
    }
}

/// Loads the grammar (an error returns before any thread starts) and starts the threads.
pub fn start(config: Config) -> Result<(Handle, Receiver<Update>), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); // fails if already set
    }
    let grammar = Grammar::load(&config.grammar, config.threads)?;
    // The quick checker only: the careful stage's and the rewriter's error count stay on the main model.
    let checker = if config.thorough { Checker::thorough(grammar)? } else { Checker::new(grammar) };
    start_workers(config, Some(checker))
}

/// Run selection tools and dictation without loading a grammar model or producing fixes.
pub fn start_without_grammar(mut config: Config) -> Result<(Handle, Receiver<Update>), String> {
    config.careful = None;
    start_workers(config, None)
}

fn start_workers(config: Config, checker: Option<Checker>) -> Result<(Handle, Receiver<Update>), String> {
    // ponytail: the careful stage loads the grammar a second time (its own Checker: the model's
    // memory and load time again) so it never waits on the quick one; split Checker so both
    // stages share one tagger if that memory matters.
    let careful = match &config.careful {
        Some(url) => Some((Checker::new(Grammar::load(&config.grammar, config.threads)?), Server::new(url, Duration::from_secs(120)))),
        None => None,
    };
    let rules: SharedRules = Arc::default(); // the defaults until `Handle::set_rules`
    let policy = Policy { never: config.never, builtin: true, skip_new: config.skip_new_apps, allow: config.apps_on, boxes: config.boxes };
    let (brain_tx, brain_rx) = channel();
    let (watch_tx, watch_rx) = channel();
    let (update_tx, update_rx) = channel();
    let (ready_tx, ready_rx) = channel();
    let to_brain = brain_tx.clone();
    let scroll = Arc::new(AtomicBool::new(false));
    let pending = scroll.clone();
    let mut threads = vec![spawn(move || watcher(policy, watch_rx, to_brain, ready_tx, pending))];
    ready_rx.recv().map_err(|_| "the watcher stopped".to_string())??;
    let latest = Arc::new(AtomicU64::new(0));
    let careful_tx = careful.map(|(checker, server)| {
        let (tx, rx) = channel();
        let (to_brain, latest, rules) = (brain_tx.clone(), latest.clone(), rules.clone());
        threads.push(spawn(move || careful_loop(checker, server, rx, to_brain, latest, rules)));
        tx
    });
    let (to_watcher, apps, brain_rules) = (watch_tx.clone(), config.underline_apps, rules.clone());
    threads.push(spawn(move || brain(checker, brain_rx, update_tx, to_watcher, careful_tx, latest, apps, brain_rules)));
    let rewriting = Arc::new(AtomicU64::new(0));
    let rewrites = config.rewriter.map(|url| {
        let (tx, rx) = channel();
        let (grammar, n, current, rules) = (config.grammar.clone(), config.threads, rewriting.clone(), rules.clone());
        spawn(move || rewrite_loop(&grammar, n, &url, rx, current, rules));
        tx
    });
    Ok((Handle { brain: brain_tx, watcher: watch_tx, threads, rewrites, rewriting, scroll, rules }, update_rx))
}

/// Owns the session and the quick checker. `latest`: the read the careful stage should finish
/// (0 for none, MAX once stopping). `apps`: `Config::underline_apps`.
#[allow(clippy::too_many_arguments)] // the thread's whole state, moved in once from `start`
fn brain(mut checker: Option<Checker>, rx: Receiver<Msg>, updates: Sender<Update>, watcher: Sender<Cmd>, careful: Option<Sender<(u64, String)>>, latest: Arc<AtomicU64>, apps: Vec<String>, rules: SharedRules) {
    let mut session = Session::new(careful.is_some());
    let mut paused = false;
    let mut locates = Locates::default();
    // A long text the quick check has more of to read (`Checked::more`): read on, a slice at a time, whenever nothing else waits.
    let mut rest: Option<(u64, String)> = None;
    // True if a Locate went out (the watcher always answers): items to locate, in one of `apps`.
    let locate = |session: &Session, read_id: u64| {
        let spans = session.spans();
        let any = locates_for(&apps, &session.update(), &spans);
        if any {
            let _ = watcher.send(Cmd::Locate(read_id, spans));
        }
        any
    };
    loop {
        // While a check's update is held, wait for its rects only until the hold ends; then it goes without them.
        let msg = match locates.deadline() {
            Some(end) => match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    locates.placing = None;
                    let _ = updates.send(session.update());
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match if rest.is_some() { rx.try_recv() } else { rx.recv().map_err(|_| TryRecvError::Disconnected) } {
                Ok(m) => m,
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => {
                    let (Some((read_id, text)), Some(checker)) = (rest.take(), checker.as_mut()) else { continue };
                    let next = checker.check(&text, &[], &current(&rules));
                    let more = next.as_ref().is_ok_and(|c| c.more);
                    // an answer to an older read is dropped here, and its reading ends
                    if session.checked(read_id, Stage::Quick, next) {
                        if more {
                            rest = Some((read_id, text));
                        }
                        if locate(&session, read_id) {
                            locates.hold(read_id, Instant::now());
                        } else {
                            let _ = updates.send(session.update());
                        }
                    }
                    continue;
                }
            },
        };
        // Counted even while paused, so none stays in flight forever.
        let waited = if let Msg::Located(read_id, _, overran, _) = &msg { locates.answered(*read_id, *overran) } else { false };
        let now = goes_now(&msg);
        match msg {
            // Paused: nothing the watcher or the careful stage sent is shown; resuming starts over.
            Msg::Focus(..) | Msg::Lines(..) | Msg::Placed(..) | Msg::Typing(..) | Msg::Edited(..) | Msg::Text(..) | Msg::Checked(..) | Msg::Located(..) | Msg::Relocate | Msg::Scrolled(..) | Msg::ScrollSettled if paused => continue,
            Msg::Focus(field, skipped, lines, window) => {
                latest.store(0, Relaxed);
                let at = window.map(|w| w.rect);
                session.focus(field, skipped, window);
                session.lines(lines, at);
            }
            Msg::Lines(lines, at) => session.lines(lines, at),
            // Out at once (the fixes moved with the window); their exact rects follow if a relocate may go now: once per finished
            // move, and not after an edit since the last read (`typing` isn't asked: the pointer's input counts as typing).
            Msg::Placed(rect, lines, window) => {
                session.placed(rect, lines, window);
                if let Some(read_id) = session.read_id().filter(|_| locates.may_relocate(session.update().edited)) {
                    if locate(&session, read_id) {
                        locates.sent();
                    }
                }
            }
            Msg::Typing(on) => session.typing(on),
            Msg::Edited(text) => {
                if !session.edited(&text) {
                    continue;
                }
            }
            Msg::Text(read_id, text) => {
                // False: the read isn't adopted, so nothing may go out under its id. The checked text again (an edit undone):
                // the edit's marks go.
                if !session.text(read_id, text.clone()) {
                    if session.clear_edit() {
                        let _ = updates.send(session.update());
                    }
                    continue;
                }
                latest.store(read_id, Relaxed);
                let _ = updates.send(session.update());
                let quick = match checker.as_mut() {
                    Some(checker) => timed_check(&text, || checker.check(&text, &[], &current(&rules))),
                    None => Ok(Checked { suggestions: vec![], ..Checked::default() }),
                };
                let ok = quick.is_ok();
                // with the careful stage on, its answer covers the rest
                rest = (careful.is_none() && quick.as_ref().is_ok_and(|c| c.more)).then(|| (read_id, text.clone()));
                session.checked(read_id, Stage::Quick, quick);
                if ok {
                    // Only now: a careful answer can't be overwritten by this read's quick one.
                    if let Some(c) = &careful {
                        let _ = c.send((read_id, text));
                    }
                    if locate(&session, read_id) {
                        locates.hold(read_id, Instant::now());
                        continue;
                    }
                }
            }
            Msg::Checked(read_id, stage, result) => {
                if !session.checked(read_id, stage, result) {
                    continue;
                }
                if locate(&session, read_id) {
                    locates.hold(read_id, Instant::now());
                    continue;
                }
            }
            Msg::Located(read_id, rects, _, at) => {
                if !session.located(read_id, rects, at) && !waited {
                    continue;
                }
            }
            Msg::Relocate => {
                if let Some(read_id) = session.read_id().filter(|_| locates.may_relocate(session.update().typing)) {
                    if locate(&session, read_id) {
                        locates.sent();
                    }
                }
                continue;
            }
            Msg::Scrolled(d) => {
                if !session.scrolled(d) {
                    continue;
                }
            }
            // Not after an edit since the last read (typing scrolled the text): the read after the pause locates anyway.
            Msg::ScrollSettled => {
                if let Some(read_id) = session.read_id().filter(|_| locates.may_relocate(session.update().edited)) {
                    if locate(&session, read_id) {
                        locates.sent();
                    }
                }
                continue;
            }
            Msg::Applied(item, Ok(())) => session.applied(item),
            // The fix went in; only the writer's clipboard couldn't be put back.
            Msg::Applied(item, Err(e @ ApplyError::ClipboardLost)) => {
                session.applied(item);
                session.notice(e.message());
            }
            Msg::Applied(item, Err(e)) => {
                if !session.failed(item, e.message()) {
                    continue;
                }
            }
            Msg::Accept(id) => {
                if let Some((read_id, suggestion)) = session.take(id) {
                    let _ = watcher.send(Cmd::Apply { read_id, item: id, suggestion });
                }
                continue;
            }
            Msg::Dismiss(id) => session.dismiss(id),
            // Out at once (the click shows); their rects follow.
            Msg::Unsure(on) => {
                session.unsure(on);
                if let Some(read_id) = session.read_id() {
                    if locate(&session, read_id) {
                        locates.sent();
                    }
                }
            }
            // `Handle::pause` tells the watcher itself.
            Msg::Pause(on) => {
                paused = on;
                session.pause(on);
            }
            // A change of rules or of the writer's memory is checked at the next read of the field.
            Msg::Rules => {
                session.rules_changed();
                continue;
            }
            Msg::Forget => {
                session.forget_dismissed();
                continue;
            }
            // Asked by the writer (the selection shortcut): answered even while paused; nothing in the session changes.
            Msg::CheckText(text, reply) => {
                let _ = reply.send(checker.as_mut().map_or_else(|| Ok(vec![]), |c| loop {
                    match c.check(&text, &[], &current(&rules)) {
                        Ok(got) if got.more => {}
                        got => break got.map(|c| c.suggestions),
                    }
                }));
                continue;
            }
            Msg::Stop => {
                latest.store(u64::MAX, Relaxed);
                break;
            }
        }
        // A held check's update goes out with its rects (or at the hold's end): typing, lines or a relocate's answer meanwhile
        // ride along with it. A pause and an edit's dims go out at once (`goes_now`).
        if !now && locates.holding(session.read_id(), Instant::now()) {
            continue;
        }
        let _ = updates.send(session.update());
    }
}

/// Sends `Cmd::Scroll` unless one still waits for the watcher (`pending`).
fn ask_scroll(pending: &AtomicBool, watcher: &Sender<Cmd>) {
    if !pending.swap(true, SeqCst) {
        let _ = watcher.send(Cmd::Scroll);
    }
}

/// The brain's Locate bookkeeping: the Locates the watcher hasn't answered, and a check's update held for its rects (an update's
/// items then carry them, so underlines don't blink off and on between the check and its rects).
#[derive(Default)]
struct Locates {
    in_flight: u32,
    /// The held check's read and when the hold ends.
    placing: Option<(u64, Instant)>,
    /// The last Locate overran its budget: the next relocate tick is skipped, so a slow app's watcher gets a breather.
    skip: bool,
}

impl Locates {
    fn sent(&mut self) {
        self.in_flight += 1;
    }

    /// A check's Locate: its update waits for the answer, until HOLD.
    fn hold(&mut self, read_id: u64, now: Instant) {
        self.sent();
        self.placing = Some((read_id, now + HOLD));
    }

    /// A Located for `read_id` (`overran`: its budget): true if the held update waited for it (it goes out now).
    fn answered(&mut self, read_id: u64, overran: bool) -> bool {
        self.in_flight = self.in_flight.saturating_sub(1);
        self.skip |= overran;
        let waited = self.placing.is_some_and(|p| p.0 == read_id);
        if waited {
            self.placing = None;
        }
        waited
    }

    /// A relocate only while the writer isn't `typing` (or editing, for a settle: Word's UI thread is busiest then, and the next
    /// read's check locates anyway), with no Locate in flight (none pile up behind a slow app), no update held, and not right after a Locate that
    /// overran its budget (that tick is skipped).
    fn may_relocate(&mut self, typing: bool) -> bool {
        if typing || self.in_flight > 0 || self.placing.is_some() {
            return false;
        }
        !std::mem::take(&mut self.skip)
    }

    /// Whether updates wait now, `current` being the session's read: the hold ends at its deadline or once the read changed.
    fn holding(&mut self, current: Option<u64>, now: Instant) -> bool {
        match self.placing {
            Some((id, until)) if current == Some(id) && now < until => true,
            _ => {
                self.placing = None;
                false
            }
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.placing.map(|p| p.1)
    }
}

/// Whether the update after `msg` goes out even while a check's update is held for its rects: a pause, a click on the unsure fixes, and an edit's dims
/// (the writer is typing; they must not wait behind an underline app's Locate).
fn goes_now(msg: &Msg) -> bool {
    matches!(msg, Msg::Pause(_) | Msg::Edited(_) | Msg::Unsure(_))
}

/// Whether an update's `spans` (its items, the accepted words) get a Locate: there are some, and their app gets underlines
/// (`Config::underline_apps`). Elsewhere (Outlook, Slack, Teams) nothing draws the rects, and each Locate costs the app up to
/// LOCATE_BUDGET on its UI thread.
fn locates_for(apps: &[String], u: &Update, spans: &[(u64, usize, usize)]) -> bool {
    !spans.is_empty() && u.field.as_ref().is_some_and(|f| apps.iter().any(|a| a.eq_ignore_ascii_case(&f.app)))
}

/// `locate` for each span, in order, until `budget` is spent; the rest are answered `T::default()` (no rects).
fn within<T: Default>(spans: Vec<(u64, usize, usize)>, budget: Duration, mut locate: impl FnMut(usize, usize) -> T) -> Vec<(u64, T)> {
    let start = Instant::now();
    spans.into_iter().map(|(id, s, e)| (id, if start.elapsed() < budget { locate(s, e) } else { T::default() })).collect()
}

/// The rewrite thread: one job at a time, each stopped before its next request once `current` moves past it. It loads its own
/// grammar check on the first rewrite, without the text stage's graphs (it only counts errors).
// ponytail: its own Grammar (spelling data, load time) so a rewrite and the quick checks never wait on each other; the tagger model
// itself is shared with the other loads (TAGGERS), so the memory cost is small.
fn rewrite_loop(grammar: &std::path::Path, threads: usize, url: &str, rx: Receiver<RewriteJob>, current: Arc<AtomicU64>, rules: SharedRules) {
    let mut checker: Option<Result<Checker, String>> = None;
    for job in rx {
        let stale = || current.load(SeqCst) != job.id;
        if stale() {
            let _ = job.reply.send(Err(rewrite_error(&ServerError::Cancelled)));
            continue;
        }
        let checker = checker.get_or_insert_with(|| {
            if grammar.as_os_str().is_empty() { return Err("Writing checks are off.".into()); }
            Grammar::load_sentence_only(grammar, threads).map(Checker::new)
        });
        let server = Server::new(url, REWRITE_SILENCE);
        // A grammar check that couldn't load is skipped, never a failure (as rewrite_with_model treats its errors).
        let mut count = |t: &str| match checker {
            Ok(c) => c.count_errors(t, &self::current(&rules)),
            Err(e) => Err(e.clone()),
        };
        let result = rewrite_with(&server, &job.text, &job.opts, &stale, Some(&mut count)).map_err(|e| rewrite_error(&e));
        let _ = job.reply.send(result);
    }
}

/// What the writer is told when a rewrite gives nothing, the extension's words where it has them.
fn rewrite_error(e: &ServerError) -> String {
    match e {
        ServerError::Cancelled => "The rewrite was stopped. Your text is unchanged.".into(),
        ServerError::Missing(_) => "The rewriter model isn't running on the model server. Your text is unchanged.".into(),
        e => format!("The rewriter didn't answer ({e}). Your text is unchanged."),
    }
}

/// The 12B stage: only the newest job runs, and it stops between sentences once a newer read exists.
fn careful_loop(mut checker: Checker, server: Server, rx: Receiver<(u64, String)>, brain: Sender<Msg>, latest: Arc<AtomicU64>, rules: SharedRules) {
    while let Ok(mut job) = rx.recv() {
        while let Ok(newer) = rx.try_recv() {
            job = newer;
        }
        let (read_id, text) = job;
        let stale = || latest.load(Relaxed) != read_id;
        if stale() {
            continue;
        }
        // a long text's later paragraphs come a slice a call (`Checked::more`; the 12B's own answers are kept)
        loop {
            let result = checker.check_careful(&server, &text, &[], &stale, &current(&rules)).map_err(|e| e.to_string());
            let more = result.as_ref().is_ok_and(|c| c.more);
            if brain.send(Msg::Checked(read_id, Stage::Careful, result)).is_err() {
                return;
            }
            if !more || stale() {
                break;
            }
        }
    }
}

/// How old the first keystroke of a burst must be before `Watcher::peek` reads the text: the app has handled it by then.
const PEEK_AFTER_MS: u32 = 30;

/// Whether `Watcher::peek` is due: not `peeked` since the last read, with input since it (`input` vs `seen`) whose newest
/// isn't a pointer move (`moved_at`: a mouse burst alone changes no text), at least PEEK_AFTER_MS old (`idle`). One read per
/// keyboard burst after each read, whether or not `typing` stayed on through that read.
fn peek_due(peeked: bool, input: u32, seen: u32, moved_at: u32, idle: u32) -> bool {
    !peeked && input != seen && input != moved_at && idle >= PEEK_AFTER_MS
}

/// The extension's PILL_FADE_MS: the pill stays faded this long after the last keystroke.
pub const FADE_MS: u32 = 900;

/// Whether the writer is typing, from the newest input's tick (`input`), the input seen at the last read (`seen`), the input
/// tick when the pointer was last seen moving (`moved_at`), the time since the newest input (`idle`), and the last answer
/// (`was`). Typing is input since the last read that is newer than the last pointer move (a mouse moved and then at rest
/// isn't typing); once on it lasts until FADE_MS without input, or until the mouse moves.
// ponytail: a click or a wheel turn without a pointer move counts too; GetLastInputInfo can't tell keys apart.
fn typing(was: bool, input: u32, seen: u32, moved_at: u32, idle: u32) -> bool {
    idle < FADE_MS && input != moved_at && (was || input != seen)
}

fn last_input() -> u32 {
    let mut li = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut li) };
    li.dwTime
}

/// UI Automation answers E_FAIL when two threads of one process register focus handlers at the
/// same moment (seen with three watchers starting together): one registration at a time.
static EVENTS: Mutex<()> = Mutex::new(());

fn watcher(policy: Policy, rx: Receiver<Cmd>, brain: Sender<Msg>, ready: Sender<Result<(), String>>, scroll: Arc<AtomicBool>) {
    let ui = match Ui::new() {
        Ok(ui) => ui,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    // True at the start: whatever is focused now counts as a change.
    let changed = Arc::new(AtomicBool::new(true));
    let flag = changed.clone();
    // The handler runs on a UI Automation thread: it only sets the flag.
    let handler: Box<CustomFocusChangedEventHandlerFn> = Box::new(move |_: &UIElement| {
        flag.store(true, Relaxed);
        Ok(())
    });
    let handler = UIFocusChangedEventHandler::from(handler);
    let added = {
        let _one = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        ui.auto.add_focus_changed_event_handler(None, &handler)
    };
    if let Err(e) = added {
        let _ = ready.send(Err(uia(e)));
        return;
    }
    let _ = ready.send(Ok(()));
    let mut w = Watcher {
        ui,
        policy,
        brain,
        changed,
        field: None,
        reads: vec![],
        sent_skip: None,
        read_at: None,
        input_seen: last_input(),
        foreground: 0,
        paused: false,
        lines: vec![],
        typing: false,
        peeked: false,
        memo: Memo::default(),
        cursor: cursor(),
        moved_at: last_input(),
        ancestors: None,
        anchors: Anchors::default(),
        scroll,
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(cmd) => w.command(cmd),
            Err(RecvTimeoutError::Timeout) => {}
        }
        w.tick();
    }
    let _one = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    let _ = w.ui.auto.remove_focus_changed_event_handler(&handler);
}

struct Watcher {
    ui: Ui,
    policy: Policy,
    brain: Sender<Msg>,
    /// Set by the focus-changed handler (and by resuming).
    changed: Arc<AtomicBool>,
    field: Option<Field>,
    /// The last selection poll's rects (`select::peek`).
    memo: Memo,
    /// The reads sent to the brain, newest last.
    reads: Vec<Read>,
    /// The last non-field focus sent (its skip message), so a run of them isn't repeated.
    sent_skip: Option<Option<String>>,
    /// The first read of a newly focused field.
    read_at: Option<Instant>,
    /// The last input's time (`GetLastInputInfo`) when the field was last read.
    input_seen: u32,
    foreground: isize,
    paused: bool,
    /// The field's visible lines as last sent.
    lines: Vec<Rect>,
    /// As last sent.
    typing: bool,
    /// `peek` has run since the last read.
    peeked: bool,
    /// The mouse pointer at the last tick, and the input tick when a tick last saw it move: input up to then was the mouse.
    cursor: (i32, i32),
    moved_at: u32,
    /// The field's ancestors, for `covers_control` (looked up once per field).
    ancestors: Option<Vec<UIElement>>,
    /// The words the last Locate found on screen: a scroll is measured by them (`Cmd::Scroll`).
    anchors: Anchors<Range>,
    /// `Handle::scroll`.
    scroll: Arc<AtomicBool>,
}

/// What the cards (hover.rs) see of the pointer and keys at one look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub cursor: (i32, i32),
    /// The left button is down.
    pub down: bool,
    /// It went down and up again between two looks (a quick click): the caller feeds a press and a release.
    pub tapped: bool,
    /// Escape was pressed since the last look.
    pub escape: bool,
    /// A key that changes text (a letter, digit, space, Backspace, Delete, Enter, Tab, a number pad key, an IME's key, or Ctrl+X, V,
    /// Z or Y) was pressed since the last look: the typing that closes a card. Arrow keys, F-keys, Home, End and shortcuts don't.
    pub typed: bool,
}

/// Whether the keys have been seen down at the last look (`GetAsyncKeyState`), to tell a new press. Polled, not hooked: the
/// keys still reach the app.
pub struct Keys {
    was: [bool; 256],
}

impl Default for Keys {
    fn default() -> Keys {
        Keys { was: [false; 256] }
    }
}

/// The virtual keys that put text in or take it out. Ctrl or Alt held (a shortcut) turns them off, unless both are (AltGr, which
/// types characters on many layouts), and Ctrl+X, V, Z and Y still count (they change the text).
const TEXT_KEYS: [(u16, u16); 11] =
    [(0x08, 0x09), (0x0D, 0x0D), (0x20, 0x20), (0x2E, 0x2E), (0x30, 0x39), (0x41, 0x5A), (0x60, 0x6F), (0xBA, 0xC0), (0xDB, 0xDF), (0xE2, 0xE2), (0xE5, 0xE5)];

/// Whether a key or button with `GetAsyncKeyState` value `v` is newly pressed: down now and not at the last look, or pressed
/// since the last call (a tap shorter than a look; any program's call clears that bit, so it is only a help).
fn newly_pressed(was: &mut bool, v: i16) -> bool {
    let down = v < 0;
    let new = !*was && (down || v & 1 != 0);
    *was = down;
    new
}

impl Keys {
    pub fn look(&mut self) -> Look {
        self.read(cursor(), |vk| unsafe { GetAsyncKeyState(vk as i32) })
    }

    /// `look` with the pointer and the key states given (`state(vk)` is `GetAsyncKeyState`'s answer).
    fn read(&mut self, cursor: (i32, i32), state: impl Fn(u16) -> i16) -> Look {
        let l = state(VK_LBUTTON.0);
        let down = l < 0;
        let tapped = !self.was[VK_LBUTTON.0 as usize] && !down && l & 1 != 0;
        self.was[VK_LBUTTON.0 as usize] = down;
        let escape = newly_pressed(&mut self.was[VK_ESCAPE.0 as usize], state(VK_ESCAPE.0));
        let (ctrl, alt) = (state(VK_CONTROL.0) < 0, state(VK_MENU.0) < 0);
        let mut typed = false;
        for vk in TEXT_KEYS.iter().flat_map(|&(a, b)| a..=b) {
            let new = newly_pressed(&mut self.was[vk as usize], state(vk));
            let shortcut = (ctrl != alt) && !(ctrl && matches!(vk, 0x58 | 0x56 | 0x5A | 0x59));
            typed |= new && !shortcut;
        }
        Look { cursor, down, tapped, escape, typed }
    }
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

impl Watcher {
    fn send(&self, msg: Msg) {
        let _ = self.brain.send(msg);
    }

    /// The field's window and where it is now.
    fn window(&self) -> Option<Window> {
        Window::of(self.field.as_ref()?.window().0 as isize)
    }

    fn window_rect(&self) -> Option<Rect> {
        self.window().map(|w| w.rect)
    }

    fn tick(&mut self) {
        if self.paused {
            return;
        }
        // The foreground window too: some apps raise no focus event when they come to the front.
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        if self.changed.swap(false, Relaxed) || fg != self.foreground {
            self.foreground = fg;
            self.refocus();
        }
        // A typing pause: input since the last one, then PAUSE_MS without any.
        let input = last_input();
        let idle = unsafe { GetTickCount() }.wrapping_sub(input);
        let pause = input != self.input_seen && idle >= PAUSE_MS;
        let now = cursor();
        if now != self.cursor {
            self.cursor = now;
            self.moved_at = input;
        }
        if pause {
            self.input_seen = input;
            // PowerPoint raises no focus event when the writer moves to another box with the
            // keyboard (Esc, Tab, F2): look again there. A same field keeps its reads. Only there:
            // elsewhere a field whose read failed would come back (and fail again) every pause.
            if foreground_exe().as_deref() == Some(crate::powerpoint::EXE) {
                self.refocus();
            }
        }
        if self.field.is_none() {
            return;
        }
        let typing = typing(self.typing, input, self.input_seen, self.moved_at, idle);
        if typing != self.typing {
            self.typing = typing;
            self.send(Msg::Typing(typing));
        }
        match self.read_at {
            Some(t) if Instant::now() >= t => {
                self.read_at = None;
                self.read();
            }
            Some(_) => {}
            None if pause => self.read(),
            None => {}
        }
        if self.field.is_some() && peek_due(self.peeked, input, self.input_seen, self.moved_at, idle) {
            self.peek();
        }
    }

    /// The writer started typing again since the last read (`peek_due`): the text now goes to the brain as `Edited` (not a
    /// read: nothing is checked before the pause), so the panel dims the fixes it changed at once. A failed read skips the
    /// field, as `read`'s does.
    fn peek(&mut self) {
        self.peeked = true;
        let Some(field) = &self.field else { return };
        match field.read(&self.ui) {
            Ok(r) if self.reads.last().is_some_and(|l| l.text != r.text) => self.send(Msg::Edited(r.text)),
            Ok(_) => {}
            Err(e) => self.lose(Some(Skip::Unreadable(e).message())),
        }
    }

    fn refocus(&mut self) {
        match focused(&self.ui, &self.policy) {
            Focus::Field(mut f) => {
                if self.field.as_ref().is_some_and(|old| old.same_as(&f)) {
                    return;
                }
                // A new field: its identity is looked up once here, not on every tick (three UI Automation calls).
                f.info.box_id = f.box_id();
                if self.policy.box_off(f.info.box_id.as_ref()) {
                    return self.lose(Some(Skip::BoxOff(f.info.app.clone()).message()));
                }
                self.lines = f.lines();
                self.ancestors = None;
                self.anchors = Anchors::default();
                let window = Window::of(f.window().0 as isize);
                self.send(Msg::Focus(Some(f.info.clone()), None, self.lines.clone(), window));
                self.field = Some(f);
                self.reads.clear();
                self.sent_skip = None;
                self.read_at = Some(Instant::now() + Duration::from_millis(150));
            }
            other => {
                let skipped = match other {
                    Focus::Skipped(s) => Some(s.message()),
                    _ => None,
                };
                self.lose(skipped);
            }
        }
    }

    /// No field to watch any more.
    fn lose(&mut self, skipped: Option<String>) {
        let had_field = self.field.take().is_some();
        self.reads.clear();
        self.read_at = None;
        self.lines.clear();
        self.ancestors = None;
        self.anchors = Anchors::default();
        self.typing = false;
        if had_field || self.sent_skip.as_ref() != Some(&skipped) {
            self.send(Msg::Focus(None, skipped.clone(), vec![], None));
            self.sent_skip = Some(skipped);
        }
    }

    /// Reads the field; a text that differs from the last one sent goes to the brain.
    fn read(&mut self) {
        self.input_seen = last_input(); // before reading: input during the read means another
        let peeked = std::mem::take(&mut self.peeked);
        let Some(field) = &self.field else { return };
        let read = field.read(&self.ui);
        // The lines first: the update for a new text then has them. Not if the window moved while they were taken.
        let at = self.window_rect();
        let lines = field.lines();
        if read.is_ok() && lines != self.lines && self.window_rect() == at {
            self.lines = lines.clone();
            self.send(Msg::Lines(lines, at));
        }
        match read {
            // The last read's text again: nothing to check, but an edit peeked at since was undone, and its marks must go.
            Ok(r) if self.reads.last().is_some_and(|l| l.text == r.text) => {
                if peeked {
                    self.send(Msg::Edited(r.text));
                }
            }
            Ok(r) => {
                self.send(Msg::Text(r.id, r.text.clone()));
                self.reads.push(r);
                if self.reads.len() > KEPT_READS {
                    self.reads.remove(0);
                }
            }
            // A hung or protected app: skipped until the focus moves.
            Err(e) => self.lose(Some(Skip::Unreadable(e).message())),
        }
    }

    fn command(&mut self, cmd: Cmd) {
        match cmd {
            // Always answered (no rects without the field or the read: the words can't be checked), within LOCATE_BUDGET (the
            // rest without rects): the brain counts the Locates in flight, may hold an update for one, and skips a relocate
            // after one that overran.
            // An answer with no items changes nothing: the window is minimized (nothing to locate), or it moved during the
            // Locate twice running (its rects mix two places; the next relocate or the move's exact place takes them again).
            // The second try (a drag's steps are ~16 ms apart, a Locate a few) shares the one budget.
            Cmd::Locate(read_id, spans) => {
                LOCATES.fetch_add(1, Relaxed);
                let start = Instant::now();
                let read = self.reads.iter().find(|r| r.id == read_id);
                let (mut found, mut at) = (vec![], None);
                for _ in 0..2 {
                    at = self.window_rect();
                    let left = LOCATE_BUDGET.saturating_sub(start.elapsed());
                    found = match (&self.field, read) {
                        (Some(_), _) if at.is_none() => vec![],
                        (Some(field), Some(read)) => within(spans.clone(), left, |s, e| field.located(read, s, e)),
                        _ => spans.iter().map(|&(id, _, _)| (id, Default::default())).collect(),
                    };
                    if self.window_rect() == at {
                        break;
                    }
                    found = vec![];
                    // Too little budget left for a second try: past it every span would be answered with no rects.
                    if start.elapsed() >= LOCATE_BUDGET / 2 {
                        break;
                    }
                }
                // A scroll is measured from these rects on (the brain gets them first: one channel); an empty answer keeps the last.
                if let (Some(w), Some(field)) = (at, &self.field) {
                    if !found.is_empty() {
                        let words = found.iter_mut().filter_map(|(_, (r, a))| Some((a.take()?, r.clone()))).collect();
                        self.anchors = Anchors::new(words, field.info.rect, w);
                    }
                }
                let rects = found.into_iter().map(|(id, (r, _))| (id, r)).collect();
                self.send(Msg::Located(read_id, rects, start.elapsed() >= LOCATE_BUDGET, at));
            }
            Cmd::Apply { read_id, item, suggestion } => {
                let result = match (&self.field, self.reads.iter().find(|r| r.id == read_id)) {
                    (None, _) => Err(ApplyError::NotFocused),
                    (_, None) => Err(ApplyError::TextChanged),
                    (Some(f), Some(read)) => f.apply(&self.ui, read, &suggestion, method_for(&f.info.app, &suggestion.replacement)),
                };
                // Refused for focus: the field we hold may be one the writer has left without an event we heard (the events are
                // all that tells us). The real focus is looked at now, so the next check is of the right field (it used to wait
                // for the writer to alt-tab, which changes the foreground window and so looks again).
                let not_focused = result == Err(ApplyError::NotFocused);
                self.send(Msg::Applied(item, result));
                if not_focused {
                    self.refocus();
                }
                self.read();
            }
            Cmd::Selection(a) => a.run(|| selection(&self.ui, &self.policy)),
            Cmd::ReplaceSelection(sel, text, a) => a.run(|| replace_selection(&self.ui, &sel, &text)),
            Cmd::FieldText(sel, a) => a.run(|| field_text(&self.ui, &sel)),
            Cmd::Append(sel, text, a) => a.run(|| append_to_field(&self.ui, &sel, &text)),
            Cmd::Pause(on) => {
                self.paused = on;
                if !on {
                    // Start over: the field in front now is a new focus, read and checked again.
                    self.field = None;
                    self.reads.clear();
                    self.sent_skip = None;
                    self.changed.store(true, Relaxed);
                }
            }
            // The next tick looks at the focus again: a field now on the list is lost (with its skip), one off it comes
            // back; a field still allowed keeps its reads (`refocus` returns early for the same field).
            Cmd::Never(never) => {
                self.policy.never = never;
                self.changed.store(true, Relaxed);
            }
            Cmd::AppsOn(skip_new, allow) => {
                (self.policy.skip_new, self.policy.allow) = (skip_new, allow);
                self.changed.store(true, Relaxed);
            }
            Cmd::Boxes(boxes) => {
                self.policy.boxes = boxes;
                // The field in front stays "the same field" for `refocus`, so one just turned off is let go here.
                if let Some(f) = self.field.as_ref().filter(|f| self.policy.box_off(f.info.box_id.as_ref())) {
                    let why = Skip::BoxOff(f.info.app.clone()).message();
                    self.lose(Some(why));
                }
                self.changed.store(true, Relaxed);
            }
            Cmd::Covers(spot, a) => a.run(|| {
                let field = self.field.as_ref()?;
                let ancestors = self.ancestors.get_or_insert_with(|| ancestors_of(&self.ui, field.element()));
                covers_control(&self.ui, field, ancestors, spot)
            }),
            // Nothing while paused, without a field (the next focus has its own place) or with its window minimized (no place to
            // take: the session keeps the last one for the restore). The lines are taken again here, once per move.
            Cmd::Place => {
                let window = self.window();
                let Some(field) = self.field.as_mut().filter(|_| !self.paused && window.is_some()) else { return };
                let rect = field.bounds();
                if let Some(r) = rect {
                    field.info.rect = r;
                }
                self.lines = field.lines();
                self.send(Msg::Placed(rect, self.lines.clone(), window));
            }
            // The field's text may have scrolled: by how far one of the fixes' words moved (one UI Automation call).
            Cmd::Scroll => {
                self.scroll.store(false, SeqCst);
                let Some(w) = self.window_rect().filter(|_| !self.paused) else { return };
                match self.anchors.measure(w, |r: &Range| r.rects()) {
                    Scrolled::By(d) => self.send(Msg::Scrolled(Some(d))),
                    Scrolled::Lost => self.send(Msg::Scrolled(None)),
                    Scrolled::Still => {}
                }
            }
            Cmd::Caret(a) => a.run(|| self.field.as_ref()?.caret(self.reads.last()?)),
            Cmd::SelectionSpan(a) => a.run(|| self.field.as_ref()?.selection_span(self.reads.last()?)),
            Cmd::Text(a) => a.run(|| self.reads.last().map(|r| r.text.clone())),
            // Paused, or no field followed (an app that isn't checked, a box turned off): nothing is read, not even the focus.
            Cmd::Peek(a) => {
                let followed = !self.paused && self.field.is_some();
                let window = self.window_rect();
                if !followed {
                    self.memo.forget();
                }
                a.run(|| if followed { peek(&self.ui, &self.policy, window, &mut self.memo) } else { None })
            }
            Cmd::SelectionCopy(a) => a.run(|| selection_by_copy(&self.ui, &self.policy)),
            Cmd::Stop => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rewrite_that_gives_nothing_says_why() {
        assert!(rewrite_error(&ServerError::Cancelled).contains("was stopped"));
        assert!(rewrite_error(&ServerError::Down("no".into())).contains("didn't answer (no)"));
    }

    /// The app's own check of a field's text reports its seconds a sentence (the speed estimate's real timings), only when
    /// it worked, and nothing when no timer is set.
    #[test]
    fn a_checks_seconds_go_to_the_timer_a_sentence() {
        let seen: Arc<Mutex<Vec<f64>>> = Arc::default();
        assert!(timed_check("Nobody listens. Yet.", || Ok(1)).is_ok(), "no timer set: the check runs as it did");
        let log = seen.clone();
        set_check_timer(move |per_sentence| log.lock().unwrap().push(per_sentence));
        let got = timed_check("One thing. Another thing. A third thing.", || {
            std::thread::sleep(Duration::from_millis(60));
            Ok(7)
        });
        assert_eq!(got, Ok(7));
        let failed: Result<u8, String> = timed_check("One thing. Another thing.", || Err("model failed".into()));
        assert_eq!(failed, Err("model failed".into()));
        assert_eq!(timed_check("", || Ok(1)), Ok(1));
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "one report, for the check that worked and had words: {seen:?}");
        assert!((0.02..0.06).contains(&seen[0]), "60 ms over 3 sentences is about 20 ms each: {seen:?}");
    }

    /// The watcher side, run on another thread after `delay`: claims the request, then answers after `work`.
    fn watcher_after(rx: Receiver<Cmd>, delay: Duration, work: Duration, ran: Arc<AtomicBool>) -> JoinHandle<()> {
        spawn(move || {
            let Ok(Cmd::Selection(a)) = rx.recv() else { panic!("not a selection") };
            std::thread::sleep(delay);
            a.run(|| {
                ran.store(true, SeqCst);
                std::thread::sleep(work);
                Err("done".into())
            });
        })
    }

    #[test]
    fn a_scroll_measure_waits_for_the_watcher_once_never_in_a_queue() {
        let (tx, rx) = channel();
        let pending = AtomicBool::new(false);
        for _ in 0..5 {
            ask_scroll(&pending, &tx);
        }
        assert_eq!(rx.try_iter().count(), 1, "one measure waiting, however many scroll frames");
        pending.store(false, SeqCst); // the watcher took it
        ask_scroll(&pending, &tx);
        assert_eq!(rx.try_iter().count(), 1);
    }

    #[test]
    fn typing_is_keyboard_input_until_the_extensions_fade_time() {
        // Keys after the last read, 100 ms ago, the pointer last moved before them (tick 10): typing.
        assert!(typing(false, 50, 20, 10, 100));
        // A mouse move, then the pointer at rest: the newest input is the move itself, not typing.
        assert!(!typing(false, 50, 20, 50, 100));
        // Nothing since the last read: not typing.
        assert!(!typing(false, 20, 20, 10, 100));
        // Once typing, it stays past the pause (500 ms, when the read happens) until 900 ms without input.
        assert!(typing(true, 50, 50, 10, 600));
        assert!(!typing(true, 50, 50, 10, FADE_MS));
        // Typing, then the mouse moves (its input resets `idle`): the newest input is the move, typing ends.
        assert!(!typing(true, 60, 50, 60, 0));
    }

    #[test]
    fn an_edits_dims_never_wait_behind_a_held_update() {
        assert!(goes_now(&Msg::Edited("She go.".into())) && goes_now(&Msg::Pause(true)));
        assert!(!goes_now(&Msg::Typing(true)) && !goes_now(&Msg::Relocate));
    }

    #[test]
    fn a_peek_comes_once_per_keyboard_burst_after_each_read() {
        // Keys since the last read (seen 20), the newest 40 ms old, the pointer last moved before them: due.
        assert!(peek_due(false, 50, 20, 10, 40));
        // Too fresh (the app may not have handled the key yet), already peeked since the read, or nothing new since it.
        assert!(!peek_due(false, 50, 20, 10, 10));
        assert!(!peek_due(true, 50, 20, 10, 40));
        assert!(!peek_due(false, 20, 20, 10, 40));
        // The newest input was the pointer moving (selecting with the mouse): not yet; the Delete after it is.
        assert!(!peek_due(false, 50, 20, 50, 40));
        assert!(peek_due(false, 60, 20, 50, 40));
        // Typing again 600 ms after the pause's read (`typing` still on from before it): due again, since that read.
        assert!(peek_due(false, 900, 800, 10, 40));
    }

    #[test]
    fn relocates_never_pile_up_and_a_held_update_waits_at_most_the_hold() {
        let t = Instant::now();
        let mut l = Locates::default();
        assert!(l.may_relocate(false));
        l.sent(); // a relocate's Locate
        assert!(!l.may_relocate(false), "a second relocate while one is in flight");
        assert!(!l.answered(5, false), "a relocate's answer held nothing");
        assert!(l.may_relocate(false));
        // A check's update waits for its rects: no relocate meanwhile, and other updates wait too.
        l.hold(6, t);
        assert!(!l.may_relocate(false));
        assert!(l.holding(Some(6), t + Duration::from_millis(100)));
        assert!(l.answered(6, false), "the held update goes out with its rects");
        assert!(!l.holding(Some(6), t + Duration::from_millis(100)));
        assert!(l.may_relocate(false));
        // Its Locate never answered in time: the hold ends at HOLD; another read ends it at once.
        l.hold(7, t);
        assert_eq!(l.deadline(), Some(t + HOLD));
        assert!(!l.holding(Some(7), t + HOLD));
        l.hold(8, t);
        assert!(!l.holding(Some(9), t), "the read changed");
        // The late answers still count (nothing stays in flight forever).
        l.answered(7, false);
        l.answered(8, false);
        assert!(l.may_relocate(false));
        // A Locate that overran its budget (a slow or hung app): the next relocate tick is skipped, then they go on.
        l.sent();
        l.answered(5, true);
        assert!(!l.may_relocate(false), "back to back after an overrun");
        assert!(l.may_relocate(false));
        // Never while typing (the next read's check locates anyway), and a skipped tick isn't spent on it.
        assert!(!l.may_relocate(true), "typing");
        l.sent();
        l.answered(5, true);
        assert!(!l.may_relocate(true), "typing");
        assert!(!l.may_relocate(false), "the overrun's skip is still due");
        assert!(l.may_relocate(false));
    }

    fn item() -> crate::session::Item {
        crate::session::Item { id: 1, start: 0, end: 1, original: "a".into(), replacement: "b".into(), reason: String::new(), careful: false, kind: None, rule: None, rects: vec![], key: String::new(), context: String::new(), sentence: String::new() }
    }

    fn on(app: &str, items: Vec<crate::session::Item>) -> Update {
        let field = Some(FieldInfo { app: app.into(), rect: Rect { left: 0, top: 0, width: 100, height: 20 }, box_id: None });
        Update { field, items, status: crate::session::Status::Done { partial: false }, notice: None, lines: vec![], typing: false, window: None, flash: None, edited: false, stale: vec![], ..Update::default() }
    }

    #[test]
    fn only_the_underline_apps_fixes_are_located() {
        let apps = ["notepad.exe".to_string(), "winword.exe".to_string()];
        let one = [(1, 0, 1)];
        assert!(locates_for(&apps, &on("notepad.exe", vec![item()]), &one));
        assert!(locates_for(&apps, &on("WINWORD.EXE", vec![item()]), &one), "exe names are compared without case");
        // Outlook, Slack, Teams: no Locate (UI Automation on their UI thread), so no hold and no relocates either.
        assert!(!locates_for(&apps, &on("outlook.exe", vec![item()]), &one));
        assert!(!locates_for(&apps, &on("notepad.exe", vec![]), &[]), "nothing to locate");
        assert!(locates_for(&apps, &on("notepad.exe", vec![]), &[(crate::session::FLASH, 4, 8)]), "only the accepted words");
        assert!(!locates_for(&[], &on("notepad.exe", vec![item()]), &one), "no underline apps: never");
        assert!(!locates_for(&apps, &Update { field: None, ..on("notepad.exe", vec![item()]) }, &one));
    }

    #[test]
    fn locating_stops_once_its_budget_is_spent() {
        let spans = (1..=10).map(|id| (id, 0, 1)).collect();
        let done = within(spans, Duration::from_millis(200), |_, _| {
            std::thread::sleep(Duration::from_millis(80));
            true
        });
        // At 0, 80 and 160 ms it may start one more; from 240 the rest are answered empty (no line rather than a stale one).
        assert_eq!(done.iter().map(|d| d.0).collect::<Vec<_>>(), (1..=10).collect::<Vec<_>>());
        assert_eq!(done.iter().filter(|d| d.1).count(), 3);
        assert!(done[..3].iter().all(|d| d.1));
    }

    #[test]
    fn a_request_given_up_on_never_runs() {
        let (tx, rx) = channel();
        let ran = Arc::new(AtomicBool::new(false));
        let w = watcher_after(rx, Duration::from_millis(300), Duration::ZERO, ran.clone());
        assert!(ask(&tx, Duration::from_millis(50), Cmd::Selection).is_none());
        w.join().unwrap();
        assert!(!ran.load(SeqCst), "it ran after the caller was told it timed out");
    }

    #[test]
    fn a_started_request_is_waited_for_past_the_limit() {
        let (tx, rx) = channel();
        let ran = Arc::new(AtomicBool::new(false));
        let w = watcher_after(rx, Duration::ZERO, Duration::from_millis(300), ran.clone());
        assert_eq!(ask(&tx, Duration::from_millis(50), Cmd::Selection).map(|r| r.unwrap_err()), Some("done".to_string()));
        w.join().unwrap();
    }

    /// A fake keyboard: the keys (and the left button) down now, and those pressed since the last look.
    #[derive(Default)]
    struct Pad {
        down: Vec<u16>,
        tapped: Vec<u16>,
    }

    impl Pad {
        fn state(&self) -> impl Fn(u16) -> i16 + '_ {
            |vk| (if self.down.contains(&vk) { i16::MIN } else { 0 }) | i16::from(self.tapped.contains(&vk))
        }
    }

    const AT: (i32, i32) = (5, 6);
    const KEY_A: u16 = 0x41;
    const CTRL: u16 = 0x11;
    const ALT: u16 = 0x12;

    #[test]
    fn a_look_sees_the_pointer_the_button_and_a_quick_click() {
        let mut k = Keys::default();
        assert_eq!(k.read(AT, Pad::default().state()), Look { cursor: AT, ..Look::default() });
        let held = Pad { down: vec![0x01], ..Pad::default() };
        assert_eq!(k.read(AT, held.state()), Look { cursor: AT, down: true, ..Look::default() });
        assert!(!k.read(AT, Pad::default().state()).down, "released");
        // Down and up again between two looks: only the 'pressed since' bit is left.
        let quick = Pad { tapped: vec![0x01], ..Pad::default() };
        assert_eq!(k.read(AT, quick.state()), Look { cursor: AT, tapped: true, ..Look::default() });
    }

    #[test]
    fn escape_counts_once_per_press() {
        let mut k = Keys::default();
        let esc = Pad { down: vec![0x1B], ..Pad::default() };
        assert!(k.read(AT, esc.state()).escape);
        assert!(!k.read(AT, esc.state()).escape, "held: not a new press");
        k.read(AT, Pad::default().state());
        assert!(k.read(AT, esc.state()).escape);
        k.read(AT, Pad::default().state());
        let tap = Pad { tapped: vec![0x1B], ..Pad::default() };
        assert!(k.read(AT, tap.state()).escape, "a press shorter than a look");
    }

    #[test]
    fn typing_is_a_text_key_never_an_arrow_or_a_shortcut() {
        let typed = |keys: &[u16]| Keys::default().read(AT, Pad { down: keys.to_vec(), ..Pad::default() }.state()).typed;
        for key in [KEY_A, 0x39, 0x20, 0x08, 0x2E, 0x0D, 0x09, 0x61, 0xBC, 0xE5] {
            assert!(typed(&[key]), "{key:#x}");
        }
        // Arrows, Home, End, Page keys, F-keys, Shift, Escape and the mouse buttons.
        for key in [0x25, 0x26, 0x27, 0x28, 0x24, 0x23, 0x21, 0x22, 0x70, 0x10, 0x1B, 0x01, 0x02] {
            assert!(!typed(&[key]), "{key:#x}");
        }
        // Shift+letter types; Ctrl+C, Alt+Tab and the like don't; Ctrl+V and Ctrl+Z change the text; AltGr (Ctrl+Alt) types.
        assert!(typed(&[0x10, KEY_A]));
        assert!(!typed(&[CTRL, 0x43]) && !typed(&[ALT, 0x09]) && !typed(&[CTRL, KEY_A]));
        assert!(typed(&[CTRL, 0x56]) && typed(&[CTRL, 0x5A]) && typed(&[CTRL, 0x58]) && typed(&[CTRL, 0x59]));
        assert!(typed(&[CTRL, ALT, 0x45]));
    }

    #[test]
    fn a_held_key_types_once_and_again_after_release() {
        let mut k = Keys::default();
        let a = Pad { down: vec![KEY_A], ..Pad::default() };
        assert!(k.read(AT, a.state()).typed);
        assert!(!k.read(AT, a.state()).typed, "held");
        k.read(AT, Pad::default().state());
        assert!(k.read(AT, a.state()).typed);
        let tap = Pad { tapped: vec![KEY_A], ..Pad::default() };
        k.read(AT, Pad::default().state());
        assert!(k.read(AT, tap.state()).typed, "a tap shorter than a look");
    }
}
