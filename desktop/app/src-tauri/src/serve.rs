//! The extension's sentence check (`POST /nitpicky/correct` on the gate): the same request and reply as its offscreen page
//! (grammar-engine.js `correct`), answered by a Grammar of its own on its own thread. And its careful check (`POST
//! /nitpicky/careful`): a whole text asked of the 12B on the gate's llama-server, one text at a time, the newest first. And what
//! the desktop has and which model it uses (`POST /nitpicky/status`), and the extension's choice of it (`POST /nitpicky/model`). And its
//! dictation: audio in, words out (`POST /nitpicky/dictate`, and `/nitpicky/dictate-live` for the words so far).

use nitpicky_engine::check::first_time;
use nitpicky_engine::Memory;
use nitpicky_engine::edits::{sentences_of, Suggestion};
use nitpicky_engine::server::{Server, ServerError};
use nitpicky_engine::{Checked, Grammar, Reply, RuleSet};
use crate::settings::{CleanLevel, Fixes, GrammarModel};
use nitpicky_server::Local;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{channel, sync_channel, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A sentence over this many characters is 413.
const MAX_SENTENCE: usize = 4000;
/// Requests waiting for the grammar thread; one more is 503.
const QUEUE: usize = 8;
/// What a reply waits before it says the model is loading: inside the extension's 1.5 s.
const LOADING_WAIT: Duration = Duration::from_secs(1);
/// A large model that couldn't be read isn't tried again for this long.
const LARGE_RETRY: Duration = Duration::from_secs(60);
/// How long a request waits for its answer (503 after it): a busy or stuck thread can't hold the gate's connections.
const WAIT: Duration = Duration::from_secs(2);
/// A text-stage ask waits this long for its answer before it looks whether a model is loading (the cold start: its job has only just
/// reached the grammar thread): then it answers "loading" at once, inside the 100 ms the extension is promised.
const STAGE_PEEK: Duration = Duration::from_millis(50);

/// The extension's request. `doc`: the document's repeated words in the sentence, (word, ever capitalized).
#[derive(Deserialize, Clone)]
struct Ask {
    sentence: String,
    #[serde(default)]
    doc: Vec<(String, bool)>,
    /// The document has a capital somewhere (llm-engine.js hasCaps); an older extension leaves it out.
    #[serde(default = "yes")]
    caps: bool,
    /// The whole text the sentence is in (llm-engine.js complete, its first 15,000 characters), for the message-level foreign check;
    /// an older extension leaves it out: the sentence itself.
    #[serde(default)]
    text: Option<String>,
    /// The sentence follows a stop in its text (only the rule "capitals" reads it); an older extension leaves it out.
    #[serde(default)]
    after_stop: bool,
    /// Rule toggles: the extension's overrides, `{id: bool}`. A missing field is the defaults, an unknown id is ignored; a check is made under
    /// the request's rules, never the desktop's own (so the extension sees what its own settings say).
    #[serde(default, deserialize_with = "rule_set")]
    rules: RuleSet,
    /// The extension's dictionary, dismissed keys and dialect (see `Wire`).
    #[serde(flatten)]
    memory: Wire,
    /// The desktop's (Thorough runs); a request's own is ignored.
    #[serde(skip_deserializing)]
    thorough: bool,
    /// What the grammar thread does with it: a sentence check, unless the desktop itself asks for the text stage or the 12B's spelling layer.
    #[serde(skip_deserializing)]
    work: Work,
}

/// A job on the grammar thread that isn't the extension's sentence check. Both reuse `Ask`: for `Stage` `sentence` is the
/// merged text and `text` the writer's; for `Merge` `sentence` is the writer's sentence and the string the 12B's answer through the voice filters.
#[derive(Clone, Default)]
enum Work {
    #[default]
    Check,
    /// The whole-message text stage; `mc8`: with the gap detector (Standard's tier only).
    Stage { mc8: bool },
    Merge(String),
}

const FAILED: &str = "the check failed";

fn yes() -> bool {
    true
}

/// A request's `rules`: any JSON; what isn't an object of bools is no overrides, and an unknown id is ignored (RuleSet::from_json).
fn rule_set<'de, D: serde::Deserializer<'de>>(d: D) -> Result<RuleSet, D::Error> {
    Ok(RuleSet::from_json(&serde_json::Value::deserialize(d)?))
}

/// What the extension's request says of the writer's memory (extension/public/memory.js `wire`): `dictionary` words, `ignored` keys and a
/// `dialect`. Anything else in those fields is ignored, and a missing one is nothing. The memory goes into the request's rules (`RuleSet::with_memory`),
/// so the checks and the filters read it where they read the rule toggles. Each route applies what it can: a sentence or a merged text the
/// dictionary (`Memory::keep_words`), a text the dictionary and the dismissals too (the context of a dismissal is the text around it).
#[derive(Deserialize, Default, Clone)]
struct Wire {
    #[serde(default, deserialize_with = "strings")]
    dictionary: Vec<String>,
    #[serde(default, deserialize_with = "strings")]
    ignored: Vec<String>,
    #[serde(default, deserialize_with = "text_or_none")]
    dialect: Option<String>,
}

impl Wire {
    fn memory(&self) -> Memory {
        Memory::from_request(&self.dictionary, &self.ignored, self.dialect.as_deref())
    }

    fn rules_with_memory(&self, rules: RuleSet) -> RuleSet {
        rules.with_memory(self.memory())
    }
}

fn strings<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Array(list) => list.into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    })
}

fn text_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_str().map(str::to_string))
}

type Answer = Result<Reply, (u16, String)>;

/// One request on its way to the grammar thread. `until`: its caller is gone after this, so it isn't worth checking.
struct Job {
    ask: Ask,
    until: Instant,
    answer: Sender<Answer>,
}

/// Answers `/nitpicky/correct`. Nothing is loaded until the first request; the thread ends when this is dropped.
pub struct Correct {
    pub(crate) folder: Arc<Mutex<PathBuf>>,
    /// The desktop's checks run Thorough: so does the extension's.
    pub(crate) thorough: AtomicBool,
    jobs: SyncSender<Job>,
    /// A model is being read. Its requests answer 503 with exactly "loading", which the extension tells from a failure.
    loading: Arc<AtomicBool>,
    /// The running model's id and who is told each sentence check's seconds (machine.rs `Timings`); nothing until set.
    timing: Arc<Mutex<(String, Option<Recorder>)>>,
    /// A graphics card check is running (`App::gpu_check`): every check answers 503 "loading", asking nothing of the grammar.
    held: AtomicBool,
}

type Recorder = Box<dyn Fn(&str, f64) + Send>;

impl Correct {
    // ponytail: a grammar of its own beside the checks' (it shares their tagger and stage graphs, so the cost is its small heads and
    // dictionary, plus the large model's once thorough is asked), so a long check in an app never delays the extension beyond a turn at
    // the shared tagger. One thread: while the large model loads, standard sentences wait too (503 after 2 s).
    ///
    /// `threads`: ONNX Runtime's threads per model, the SAME count the app's checks load with (`state::grammar_threads`): the tagger cache
    /// is keyed by folder and thread count, so another count would load a second tagger beside the checks' own.
    pub fn new(grammar: &Path, threads: usize) -> Correct {
        Correct::with_loader(grammar, Correct::loader(threads))
    }

    /// How `new` reads a grammar from a folder.
    pub(crate) fn loader(threads: usize) -> impl Fn(&Path) -> Result<Grammar, String> + Send + 'static {
        move |dir| Grammar::load(dir, threads)
    }

    /// `new` with the way a grammar is read from a folder (tests count the loads). The app's checks and rewrite thread load with the same
    /// thread count, so the grammars on one folder share one tagger and one set of stage graphs (Grammar's cache).
    fn with_loader(grammar: &Path, load: impl Fn(&Path) -> Result<Grammar, String> + Send + 'static) -> Correct {
        let folder = Arc::new(Mutex::new(grammar.to_path_buf()));
        let wanted = folder.clone();
        let loading = Arc::new(AtomicBool::new(false));
        let reading = loading.clone();
        // The bool: its large model has been read. `failed`: the folder whose large model couldn't be, and when.
        let mut loaded: Option<(PathBuf, Grammar, bool)> = None;
        let mut on: Option<u32> = None; // the card `loaded` was read for
        let mut failed: Option<(PathBuf, Instant)> = None;
        let mut stage_logged: HashSet<String> = HashSet::new();
        Correct::over(folder, loading, move |ask| {
            let dir = wanted.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if ask.thorough && failed.as_ref().is_some_and(|(d, at)| *d == dir && at.elapsed() < LARGE_RETRY) {
                return Err(no_large());
            }
            // Taken out: an old folder's grammar goes before the new one loads.
            // A new card (the grammar switch) loads it again: the models on a card are not the ones on the processor.
            let kept = loaded.take().filter(|(d, _, _)| *d == dir && on == nitpicky_engine::gpu());
            let (mut grammar, large) = match kept {
                Some((_, g, large)) => (g, large),
                // The reason (with its paths) is in the app's settings, for the same folder: no extension needs it.
                None => {
                    reading.store(true, SeqCst);
                    on = nitpicky_engine::gpu();
                    (load(&dir).map_err(|_| (503, "the desktop app's grammar model couldn't be loaded".to_string()))?, false)
                }
            };
            if !matches!(ask.work, Work::Check) {
                // A panic inside the work is this request's 500; the grammar it left is kept (its tagger is shared and its caches are plain data).
                let answer = catch_unwind(AssertUnwindSafe(|| other_work(&mut grammar, ask, &mut stage_logged))).unwrap_or_else(|_| Err((500, FAILED.into())));
                loaded = Some((dir, grammar, large));
                return answer;
            }
            reading.store(ask.thorough && !large, SeqCst);
            let reply = catch_unwind(AssertUnwindSafe(|| {
                grammar.set_ruleset(&ask.rules);
                grammar.set_after_stop(ask.after_stop);
                grammar.correct_in(&ask.sentence, ask.thorough, &ask.doc, ask.caps, ask.text.as_deref().unwrap_or(&ask.sentence))
            }))
                .unwrap_or_else(|_| Err("the check panicked".into()));
            let unread = reply.as_ref().is_err_and(|e| e.starts_with("the thorough model:"));
            if unread {
                failed = Some((dir.clone(), Instant::now()));
            }
            loaded = Some((dir, grammar, large || (ask.thorough && reply.is_ok())));
            reply.map_err(|e| match e {
                e if e.contains("needs the large model") => (501, e),
                _ if unread => no_large(),
                _ => (500, FAILED.into()),
            })
        })
    }

    /// `check` runs on its own thread, one request at a time; it sets `loading` while it reads a model (cleared after each check).
    fn over(folder: Arc<Mutex<PathBuf>>, loading: Arc<AtomicBool>, mut check: impl FnMut(&Ask) -> Answer + Send + 'static) -> Correct {
        let (jobs, queue) = sync_channel::<Job>(QUEUE);
        let reading = loading.clone();
        let timing: Arc<Mutex<(String, Option<Recorder>)>> = Arc::default();
        let timed = timing.clone();
        std::thread::spawn(move || {
            for job in queue {
                if Instant::now() >= job.until {
                    continue;
                }
                let started = Instant::now();
                let answer = catch_unwind(AssertUnwindSafe(|| check(&job.ask))).unwrap_or_else(|_| Err((500, FAILED.into())));
                if answer.is_ok() && matches!(job.ask.work, Work::Check) {
                    record_seconds(&timed, started.elapsed().as_secs_f64());
                }
                reading.store(false, SeqCst);
                let _ = job.answer.send(answer); // its caller may be gone
            }
        });
        Correct { folder, thorough: AtomicBool::new(false), jobs, loading, timing, held: AtomicBool::new(false) }
    }

    pub(crate) fn is_held(&self) -> bool {
        self.held.load(SeqCst)
    }

    /// While held, the extension's checks say "loading" (a graphics card check is using the models).
    pub fn hold(&self, on: bool) {
        self.held.store(on, SeqCst);
    }

    /// From now on each sentence check's seconds go to `record` with the running model's id (`set_model_id`).
    pub fn record_times(&self, record: impl Fn(&str, f64) + Send + 'static) {
        self.timing.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(Box::new(record));
    }

    /// Adds `seconds` (a sentence's check) to the timings under the running model: the desktop's own checks of the writer's text come here.
    pub fn record(&self, seconds: f64) {
        record_seconds(&self.timing, seconds);
    }

    /// The model the checks run now (its id, as the settings name it).
    pub fn set_model_id(&self, model: &str) {
        self.timing.lock().unwrap_or_else(|e| e.into_inner()).0 = model.to_string();
    }

    /// The id the checks' seconds are recorded under now.
    #[cfg(test)]
    pub(crate) fn model_id(&self) -> String {
        self.timing.lock().unwrap_or_else(|e| e.into_inner()).0.clone()
    }

    /// The desktop's running model: its grammar folder (if it changed, the next request loads it), and whether it is Thorough.
    pub fn set_model(&self, grammar: &Path, thorough: bool) {
        *self.folder.lock().unwrap_or_else(|e| e.into_inner()) = grammar.to_path_buf();
        self.thorough.store(thorough, SeqCst);
    }

    fn check(&self, ask: Ask) -> Answer {
        if self.held.load(SeqCst) {
            return Err((503, "loading".into())); // a graphics card check owns the models for now
        }
        let (answer, got) = channel();
        let (wait, stage) = match ask.work {
            Work::Check => (WAIT, false),
            Work::Stage { .. } => (STAGE_WAIT, true),
            Work::Merge(_) => (MERGE_WAIT, false),
        };
        if stage && self.loading.load(SeqCst) {
            return Err(self.busy()); // a model is loading: "loading" now, not after the queue (the extension falls back and asks again)
        }
        self.jobs.try_send(Job { ask, until: Instant::now() + wait, answer }).map_err(|_| self.busy())?;
        if stage {
            // a cold start: the grammar thread has just begun reading the model, so the ask says "loading" after a short look
            match got.recv_timeout(STAGE_PEEK) {
                Ok(answer) => return answer,
                Err(_) if self.loading.load(SeqCst) => return Err(self.busy()),
                Err(_) => {}
            }
            return got.recv_timeout(wait - STAGE_PEEK).unwrap_or_else(|_| Err(self.busy()));
        }
        if wait != WAIT {
            // a spelling merge may follow a model load: it waits the longer time, with no "loading" answer
            return got.recv_timeout(wait).unwrap_or_else(|_| Err(self.busy()));
        }
        match got.recv_timeout(LOADING_WAIT) {
            Ok(answer) => answer,
            Err(_) if self.loading.load(SeqCst) => Err(self.busy()),
            Err(_) => got.recv_timeout(WAIT - LOADING_WAIT).unwrap_or_else(|_| Err(self.busy())),
        }
    }

    /// The text stage on the desktop's Grammar (`POST /nitpicky/stage`: `{ text, merged, tier }` -> `{ merged }`), with the tier's layers
    /// (consolidate.py: "std" = MLM, CAP1, MC8; "thorough" and "12b" = MLM, CAP1), as `Checker::with_stage` runs them. 501 when the grammar
    /// folder has no spelling data (no dictionary, no stage): the extension then uses its own. A folder with spelling data but no MLM or gap
    /// graphs (the Light folder, browser2-heads) answers 200 with the text as it is (Light runs without CAP1). 400 when `merged` is not `text` with sentence edits applied
    /// (`related`); 503 "loading" at once while a model loads.
    fn stage(&self, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        let ask: StageAsk = serde_json::from_slice(body).map_err(|e| (400, format!("not a text to stage: {e}")))?;
        if ask.text.chars().nth(MAX_STAGE).is_some() || ask.merged.chars().nth(MAX_STAGE).is_some() {
            return Err((413, format!("a text is at most {MAX_STAGE} characters")));
        }
        if !related(&ask.text, &ask.merged) {
            return Err((400, "merged is not the text with its sentence edits applied".into()));
        }
        let mc8 = match ask.tier.as_str() {
            "std" => true,
            "thorough" | "12b" => false,
            other => return Err((400, format!("no such tier: {other}"))),
        };
        let work = Work::Stage { mc8 };
        let memory = ask.memory.memory();
        let merged = ask.merged.clone();
        let rules = ask.memory.rules_with_memory(ask.rules);
        let reply = self.check(Ask { sentence: ask.merged, doc: Vec::new(), caps: true, text: Some(ask.text), after_stop: false, rules, memory: Wire::default(), thorough: false, work })?;
        // a dictionary word the stage would change (CAP1's capital, the masked-LM's swap, the gap detector) stays as it was
        // `owners`: which rule made each change from `merged` (provenance.rs), for the extension's suggestions
        let mut body = serde_json::json!({ "merged": memory.keep_words(&merged, &reply.content) });
        if reply.more {
            body["more"] = true.into(); // a long text, read a slice a request: the same request again reads on
        }
        if !reply.owners.is_empty() {
            let at = units(&merged);
            body["owners"] = serde_json::json!(reply.owners.iter().map(|o| (at[o.0], at[o.1], &o.2)).collect::<Vec<_>>()); // UTF-16 units, as the extension's positions
        }
        serde_json::to_vec(&body).map_err(|_| (500, FAILED.into()))
    }

    /// The 12B's spelling layer on one sentence (`Grammar::merge_careful`), for the careful thread: the merged sentence.
    fn merge(&self, sentence: &str, careful: &str, doc: &[(String, bool)], caps: bool, message: &str, rules: &RuleSet) -> Result<String, String> {
        let ask = Ask { sentence: sentence.into(), doc: doc.to_vec(), caps, text: Some(message.into()), after_stop: false, rules: rules.clone(), memory: Wire::default(), thorough: false, work: Work::Merge(careful.into()) };
        self.check(ask).map(|r| r.content).map_err(|(code, why)| format!("{code} {why}"))
    }

    fn busy(&self) -> (u16, String) {
        (503, if self.loading.load(SeqCst) { "loading" } else { "the desktop app's grammar model is busy" }.into())
    }
}

impl Local for Correct {
    fn handle(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        if path == "/nitpicky/stage" {
            return self.stage(body);
        }
        if path != "/nitpicky/correct" {
            return Err((404, "no such route".into()));
        }
        let mut ask: Ask = serde_json::from_slice(body).map_err(|e| (400, format!("not a sentence to check: {e}")))?;
        ask.thorough = self.thorough.load(SeqCst);
        let memory = ask.memory.memory();
        ask.rules = ask.memory.rules_with_memory(std::mem::take(&mut ask.rules));
        if ask.sentence.chars().nth(MAX_SENTENCE).is_some() {
            return Err((413, format!("a sentence is at most {MAX_SENTENCE} characters")));
        }
        let mut reply = if ask.sentence.trim().is_empty() {
            Reply { content: ask.sentence.clone(), ..Reply::default() } // as the engine does, without loading it
        } else {
            self.check(ask.clone())?
        };
        memory.keep_reply(&ask.sentence, &mut reply);  // a dictionary word no layer changed
        let at = units(&ask.sentence);
        for e in reply.optional.iter_mut().chain(&mut reply.maybe) {
            (e.start, e.end) = (at[e.start], at[e.end]);
        }
        for o in &mut reply.owners {
            (o.0, o.1) = (at[o.0], at[o.1]); // the rule owners too, at the extension's positions
        }
        serde_json::to_vec(&reply).map_err(|_| (500, FAILED.into()))
    }
}

/// A text over this many characters is 413 (the gate refuses a body over 256 KiB too: two texts of 20,000 characters, even Chinese,
/// are about 120 KB).
const MAX_TEXT: usize = 20_000;
/// The same for the text stage, which reads a long text a slice a request (the extension's STAGE_MAX).
const MAX_STAGE: usize = 100_000;

/// Whether `merged` can be `text` after the sentence stage's edits: those change words and marks inside sentences, so the two split
/// into about the same number of sentences. A run-on fix adds a stop (a sentence more) and a few edits join two; anything past that
/// (2 and a fifth of the sentences) is some other text, and the models are not asked about it.
fn related(text: &str, merged: &str) -> bool {
    let (n, m) = (sentences_of(text, &[]).len(), sentences_of(merged, &[]).len());
    n.abs_diff(m) <= 2 + n / 5
}

/// The extension's text-stage request: the writer's text, the merged text (the sentence answers applied), and the tier's layers.
#[derive(Deserialize)]
struct StageAsk {
    text: String,
    merged: String,
    tier: String,
    /// Rule toggles (see `Ask::rules`).
    #[serde(default, deserialize_with = "rule_set")]
    rules: RuleSet,
    #[serde(flatten)]
    memory: Wire,
}

/// How long a text-stage request waits (the stage is bounded to about a second on a long text, a little more behind queued
/// sentences); past it the extension goes on without the stage.
const STAGE_WAIT: Duration = Duration::from_secs(5);
/// How long the careful thread waits for one sentence's spelling merge (a first one follows the grammar model's load).
const MERGE_WAIT: Duration = Duration::from_secs(60);

/// A text-stage or spelling-merge job, on the grammar thread, in the grammar the checks use.
fn other_work(grammar: &mut Grammar, ask: &Ask, logged: &mut HashSet<String>) -> Answer {
    #[cfg(test)]
    if ask.sentence == "\u{0}panic" {
        panic!("injected by a test");
    }
    match &ask.work {
        Work::Check => unreachable!("a sentence check"),
        Work::Stage { mc8 } => {
            grammar.set_ruleset(&ask.rules);
            if grammar.spell().is_none() {
                return Err((501, "the desktop app's grammar folder has no spelling data, so no text stage".into()));
            }
            let (merged, failed, owners) = grammar.text_stage_traced(ask.text.as_deref().unwrap_or(&ask.sentence), &ask.sentence, *mc8);
            if let Some(e) = failed.filter(|e| first_time(logged, e)) {
                eprintln!("the text stage's model check failed: {e}"); // the other layers' result stands; each message is logged once
            }
            Ok(Reply { content: merged, owners, more: grammar.stage_more(), ..Reply::default() })
        }
        Work::Merge(careful) => {
            grammar.set_ruleset(&ask.rules);
            grammar.set_after_stop(false);
            grammar
            .merge_careful(&ask.sentence, careful, &ask.doc, ask.caps, ask.text.as_deref().unwrap_or(&ask.sentence))
            .map(|content| Reply { content, ..Reply::default() })
            .map_err(|_| (500, FAILED.into()))
        }
    }
}
const NO_12B: &str = "the 12B isn't loaded";

/// The extension's careful request: a text, and where a rich editor starts its blocks (UTF-16 units, as its positions).
#[derive(Deserialize)]
struct CarefulAsk {
    text: String,
    #[serde(default)]
    breaks: Vec<usize>,
    /// Rule toggles (see `Ask::rules`).
    #[serde(default, deserialize_with = "rule_set")]
    rules: RuleSet,
    #[serde(flatten)]
    memory: Wire,
}

/// One careful request on its way to the 12B's thread: the text and breaks in characters, and when its caller gives up.
struct CarefulJob {
    text: String,
    breaks: Vec<usize>,
    rules: RuleSet,
    /// Which run of the model server it is for (`Careful::set_available`).
    run: u64,
    until: Instant,
    answer: Sender<Result<Checked, (u16, String)>>,
}

#[derive(Default)]
struct Waiting {
    job: Option<CarefulJob>,
    closed: bool,
}

/// How long a careful request waits for its answer; then 504, and the 12B stops working on it. Under the extension's own 120 s
/// timeout, so it hears why instead of giving up while the 12B works on for nobody; long enough for the 12B's first load (tens
/// of seconds) plus a paragraph. What was checked by then stays cached, so the next request goes on from there.
const CAREFUL_WAIT: Duration = Duration::from_secs(110);
/// Each request to llama-server, as nitpicky_win's careful stage (the job's deadline cuts it shorter).
const CAREFUL_TIMEOUT: Duration = Duration::from_secs(120);
const REPLACED: &str = "a newer careful check replaced this one";
const TOO_LONG: &str = "the 12B took too long";

/// Answers `/nitpicky/careful` (503 until `set_available(true)`). One text at a time on its own thread, the newest first: a newer
/// request replaces one still waiting (409) and stops the running one before its next sentence (409). The thread ends when
/// this is dropped.
pub struct Careful {
    waiting: Arc<(Mutex<Waiting>, Condvar)>,
    available: AtomicBool,
    /// Counts the model server's stops: behind the same name there may be another model after one (the writer's own), so kept answers don't outlive it.
    run: AtomicU64,
    wait: Duration,
}

impl Careful {
    /// The 12B on the llama-server behind the gate at `url`. Loads no model of its own (the 12B lives in llama-server); its
    /// cache of the 12B's answers is its own, apart from the checks' careful stage. Voice filters only (tests; the app uses `with_spelling`).
    #[cfg(test)]
    #[allow(dead_code)] // the integration test builds it; the unit tests don't
    pub fn new(url: &str) -> Careful {
        let (url, mut cache) = (url.to_string(), nitpicky_engine::Careful::default());
        Careful::over(CAREFUL_WAIT, move |job, stop| cache.check(&Server::new(&url, CAREFUL_TIMEOUT).until(job.until), &job.text, &job.breaks, stop, &job.rules))
    }

    /// `new`, with Standard's spelling layer on each of the 12B's sentences, run by `correct`'s grammar thread (consolidate.setup("12b")): no second grammar in memory.
    pub fn with_spelling(url: &str, correct: Arc<Correct>) -> Careful {
        let (url, mut cache, mut run) = (url.to_string(), nitpicky_engine::Careful::default(), 0);
        Careful::over(CAREFUL_WAIT, move |job, stop| {
            if std::mem::replace(&mut run, job.run) != job.run {
                cache = nitpicky_engine::Careful::default();
            }
            let mut merge = |s: &str, voice: &str, doc: &[(String, bool)], caps: bool, message: &str, rules: &RuleSet| correct.merge(s, voice, doc, caps, message, rules);
            cache.check_with(&Server::new(&url, CAREFUL_TIMEOUT).until(job.until), &job.text, &job.breaks, stop, &mut merge, &job.rules)
        })
    }

    /// `check` runs on its own thread, one job at a time, with a `stop` that turns true once a newer job waits or the job's time
    /// is up.
    fn over(wait: Duration, mut check: impl FnMut(&CarefulJob, &dyn Fn() -> bool) -> Result<Checked, ServerError> + Send + 'static) -> Careful {
        let waiting: Arc<(Mutex<Waiting>, Condvar)> = Arc::default();
        let shared = waiting.clone();
        std::thread::spawn(move || {
            let lock = || shared.0.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                let job = {
                    let mut w = lock();
                    loop {
                        if w.closed {
                            return;
                        }
                        if let Some(job) = w.job.take() {
                            break job;
                        }
                        w = shared.1.wait(w).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let stop = || Instant::now() >= job.until || lock().job.is_some() || lock().closed;
                let answer = match catch_unwind(AssertUnwindSafe(|| check(&job, &stop))) {
                    Ok(Ok(checked)) => Ok(checked),
                    Ok(Err(_)) if Instant::now() >= job.until => Err((504, TOO_LONG.into())),
                    Ok(Err(ServerError::Cancelled)) => Err((409, REPLACED.into())),
                    Ok(Err(ServerError::Missing(_))) => Err((503, NO_12B.into())),
                    Ok(Err(_)) => Err((502, "the 12B didn't answer".into())),
                    Err(_) => Err((500, FAILED.into())),
                };
                let _ = job.answer.send(answer); // its caller may be gone
            }
        });
        Careful { waiting, available: AtomicBool::new(false), run: AtomicU64::new(0), wait }
    }

    /// Whether the model server has the 12B (`Supervisor::has_12b`); without it every request is 503.
    pub fn set_available(&self, on: bool) {
        if !on {
            self.run.fetch_add(1, SeqCst);
        }
        self.available.store(on, SeqCst);
    }

    pub fn handle(&self, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        if !self.available.load(SeqCst) {
            return Err((503, NO_12B.into()));
        }
        let ask: CarefulAsk = serde_json::from_slice(body).map_err(|e| (400, format!("not a text to check: {e}")))?;
        if ask.text.chars().nth(MAX_TEXT).is_some() {
            return Err((413, format!("a text is at most {MAX_TEXT} characters")));
        }
        let at = units(&ask.text);
        let (answer, got) = channel();
        let rules = ask.memory.rules_with_memory(ask.rules);
        let job = CarefulJob { breaks: breaks_in_chars(&at, &ask.breaks), rules, text: ask.text, run: self.run.load(SeqCst), until: Instant::now() + self.wait, answer };
        {
            let (lock, ready) = &*self.waiting;
            lock.lock().unwrap_or_else(|e| e.into_inner()).job = Some(job); // one still waiting is dropped: its caller hears 409
            ready.notify_all();
        }
        let checked = match got.recv_timeout(self.wait) {
            Ok(answer) => answer?,
            Err(RecvTimeoutError::Disconnected) => return Err((409, REPLACED.into())),
            Err(RecvTimeoutError::Timeout) => return Err((504, TOO_LONG.into())),
        };
        serde_json::to_vec(&in_units(&at, checked)).map_err(|_| (500, FAILED.into()))
    }
}

impl Drop for Careful {
    fn drop(&mut self) {
        let (lock, ready) = &*self.waiting;
        lock.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        ready.notify_all();
    }
}

/// What the desktop has and which model it uses, for the extension (`/nitpicky/status`).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct DeskStatus {
    /// The protocol: 1.
    pub version: u32,
    /// The saved choice.
    pub grammar_model: GrammarModel,
    /// The model the checks use now: Standard after a fallback, None when none could start.
    pub running: Option<GrammarModel>,
    pub models: Vec<ModelState>,
    /// The 12B is chosen and the model server has it.
    pub careful: bool,
    /// This computer's details and speed test (machine.rs), for the extension's speed estimate. Left out until the test has run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<serde_json::Value>,
    pub dictation: DictationStatus,
    /// The names of the writer's own models (never where they are): grammar's if there is one, the rewriter's if it is in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_grammar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_rewriter: Option<String>,
}

/// Whether Dictation is on in the desktop app, and the speech model it would use (None: none chosen or none installed).
#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct DictationStatus {
    pub on: bool,
    pub model: Option<String>,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct ModelState {
    pub id: GrammarModel,
    pub usable: bool,
    /// Why it can't be used.
    pub why: Option<String>,
}

/// The running app, as the extension sees it (main.rs's DeskLink).
pub trait Desk: Send + Sync {
    fn status(&self) -> DeskStatus;
    /// Saves the choice as the Settings window does: 409 with why for a model that can't be used.
    fn choose(&self, model: GrammarModel) -> Result<DeskStatus, (u16, String)>;
    /// The words in `pcm` (16 kHz mono, any length up to two minutes): 503 while no speech model is loaded.
    fn transcribe(&self, _pcm: &[f32]) -> Result<String, (u16, String)> {
        Err((503, NO_SPEECH.into()))
    }
    /// What was heard, cleaned to `level` (the desktop's own clean-up B has the grammar check; C adds the rewriter).
    fn tidy(&self, level: CleanLevel, _fixes: Fixes, heard: &str) -> String {
        use nitpicky_engine::dictation::{clean, Level};
        clean(heard, if level == CleanLevel::A { Level::A } else { Level::B }, None)
    }
}

/// The extension's model choice.
#[derive(Deserialize)]
struct Choice {
    grammar_model: GrammarModel,
}

/// Gives `seconds` to the recorder under the model id, when there is both (no model runs: nothing to record under).
fn record_seconds(timing: &Mutex<(String, Option<Recorder>)>, seconds: f64) {
    let (model, record) = &*timing.lock().unwrap_or_else(|e| e.into_inner());
    if let (false, Some(record)) = (model.is_empty(), record) {
        record(model, seconds);
    }
}

/// The gate's local routes.
pub struct Routes {
    pub correct: Arc<Correct>,
    pub careful: Arc<Careful>,
    /// Set once the app has started; until then status and model are 503 "starting".
    pub desk: Arc<OnceLock<Arc<dyn Desk>>>,
}

impl Local for Routes {
    fn handle(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        match path {
            "/nitpicky/careful" => self.careful.handle(body),
            "/nitpicky/dictate" | "/nitpicky/dictate-live" => self.dictate(path == "/nitpicky/dictate-live", body),
            "/nitpicky/status" | "/nitpicky/model" => {
                let desk = self.desk.get().ok_or((503, "starting".to_string()))?;
                let status = if path == "/nitpicky/status" {
                    desk.status()
                } else {
                    let choice: Choice = serde_json::from_slice(body).map_err(|e| (400, format!("not a model choice: {e}")))?;
                    // A graphics card check owns the models and the model server for now: a choice would race its own switch and restart.
                    if self.correct.is_held() {
                        return Err((503, "busy, try again".into()));
                    }
                    desk.choose(choice.grammar_model)?
                };
                serde_json::to_vec(&status).map_err(|_| (500, FAILED.into()))
            }
            _ => self.correct.handle(path, body),
        }
    }
}

/// The extension's audio: 16 kHz mono 16-bit little-endian samples in base64, at most two minutes (the longest the desktop's own dictation takes).
#[derive(Deserialize)]
struct Speech {
    pcm: String,
    #[serde(default)]
    level: Option<CleanLevel>,
    #[serde(default)]
    fixes: Option<Fixes>,
    /// The live route only: the words the last pass heard, in full. The words this pass shares with them (in order) are settled.
    #[serde(default)]
    previous: Option<String>,
}

const NO_SPEECH: &str = "no speech model is loaded in the desktop app";
const OFF: &str = "Dictation is off in the desktop app";
/// Two minutes and a margin of 16 kHz 16-bit audio, in bytes: the extension trims to 120 s, but its clock and the sample count can disagree by a little, and a
/// dictation that ran the whole two minutes must not fail with a 413 at its end.
const MAX_AUDIO: usize = 125 * 16_000 * 2;

impl Routes {
    /// `/nitpicky/dictate`: the audio's words, cleaned to the level. `live`: `/nitpicky/dictate-live`, the words so far, as `settled`
    /// (this pass and the `previous` one agree on them) and `guessing`, uncleaned: the extension's own liveTidy covers its live view.
    fn dictate(&self, live: bool, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        use base64::Engine;
        let desk = self.desk.get().ok_or((503, "starting".to_string()))?;
        let ask: Speech = serde_json::from_slice(body).map_err(|e| (400, format!("not dictation audio: {e}")))?;
        if !desk.status().dictation.on {
            return Err((409, OFF.into()));
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(&ask.pcm).map_err(|_| (400, "the audio isn't base64".to_string()))?;
        if bytes.len() % 2 != 0 {
            return Err((400, "the audio isn't whole 16-bit samples".into()));
        }
        if bytes.len() > MAX_AUDIO {
            return Err((413, "the audio is longer than two minutes".into()));
        }
        let pcm: Vec<f32> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let heard = desk.transcribe(&pcm)?;
        let reply = if live {
            let mut words = nitpicky_engine::speech::Live::new();
            words.update(ask.previous.as_deref().unwrap_or_default());
            let (settled, guessing) = words.update(&heard);
            serde_json::json!({ "settled": settled, "guessing": guessing })
        } else {
            serde_json::json!({ "text": desk.tidy(ask.level.unwrap_or_default(), ask.fixes.unwrap_or_default(), &heard) })
        };
        serde_json::to_vec(&reply).map_err(|_| (500, FAILED.into()))
    }
}

/// Each character's place in UTF-16 units (the extension's positions), and the text's end: one more entry than characters.
fn units(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.chars().scan(0, |n, c| { *n += c.len_utf16(); Some(*n) })).collect()
}

/// The extension's break offsets (UTF-16 units) as characters: one inside an emoji goes to its end, one past the text to the end.
fn breaks_in_chars(units: &[usize], breaks: &[usize]) -> Vec<usize> {
    breaks.iter().map(|&b| units.partition_point(|&u| u < b).min(units.len() - 1)).collect()
}

/// The 12B's suggestions (characters) at the extension's positions (UTF-16 units).
fn in_units(units: &[usize], checked: Checked) -> Checked {
    let suggestions = checked.suggestions.into_iter().map(|e| Suggestion { start: units[e.start], end: units[e.end], ..e }).collect();
    Checked { suggestions, ..checked }
}

fn no_large() -> (u16, String) {
    (503, "the desktop app's thorough model couldn't be loaded".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    const GRAMMAR_THREADS: usize = 4;
    use std::sync::atomic::AtomicUsize;

    const PATH: &str = "/nitpicky/correct";

    fn over(check: impl FnMut(&Ask) -> Answer + Send + 'static) -> Correct {
        Correct::over(Arc::default(), Arc::default(), check)
    }

    fn echo(ask: &Ask) -> Answer {
        Ok(Reply { content: ask.sentence.clone(), ..Reply::default() })
    }

    /// A handler that counts its checks.
    fn counted() -> (Correct, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let n = calls.clone();
        let c = over(move |ask| {
            n.fetch_add(1, SeqCst);
            echo(ask)
        });
        (c, calls)
    }

    fn body(sentence: &str) -> Vec<u8> {
        serde_json::json!({ "sentence": sentence, "doc": [["word", true]], "thorough": false }).to_string().into_bytes()
    }

    fn code(r: Result<Vec<u8>, (u16, String)>) -> u16 {
        r.map_or_else(|e| e.0, |_| 200)
    }

    /// While a graphics card check runs (it loads models on the card under the process-wide device), the extension's sentence check and
    /// stage say "loading" and ask nothing of the grammar: the extension falls back and asks again.
    #[test]
    fn the_extensions_checks_say_loading_while_a_graphics_card_check_runs() {
        let (c, calls) = counted();
        assert_eq!(code(c.handle(PATH, &body("She go home."))), 200);
        c.hold(true);
        assert_eq!(c.handle(PATH, &body("She go home.")), Err((503, "loading".into())));
        assert_eq!(c.handle("/nitpicky/stage", serde_json::json!({ "text": "a", "merged": "a", "tier": "std" }).to_string().as_bytes()), Err((503, "loading".into())));
        c.hold(false);
        assert_eq!((code(c.handle(PATH, &body("He run."))), calls.load(SeqCst)), (200, 2), "only the two real asks reached the grammar");
    }

    /// The sentence route and the stage route hand the extension which rule made each change (`owners`: [start, end, rule id]);
    /// a reply with none has no such field.
    #[test]
    fn the_routes_pass_the_rule_owners_to_the_extension() {
        use nitpicky_engine::provenance::Owner;
        let c = over(move |ask| match ask.work {
            Work::Stage { .. } => Ok(Reply { content: "M".into(), owners: vec![Owner(0, 1, "cap1".into())], ..Reply::default() }),
            _ => Ok(Reply { content: ask.sentence.clone(), owners: vec![Owner(2, 5, "spelling".into())], ..Reply::default() }),
        });
        let sentence: serde_json::Value = serde_json::from_slice(&c.handle(PATH, &body("I teh x.")).unwrap()).unwrap();
        assert_eq!(sentence["owners"], serde_json::json!([[2, 5, "spelling"]]));
        let stage: serde_json::Value = serde_json::from_slice(&c.handle("/nitpicky/stage", serde_json::json!({ "text": "m", "merged": "m", "tier": "std" }).to_string().as_bytes()).unwrap()).unwrap();
        assert_eq!(stage, serde_json::json!({ "merged": "M", "owners": [[0, 1, "cap1"]] }));
        let plain = over(|ask| Ok(Reply { content: ask.sentence.clone(), ..Reply::default() }));
        let none: serde_json::Value = serde_json::from_slice(&plain.handle(PATH, &body("x")).unwrap()).unwrap();
        assert!(none.get("owners").is_none(), "no owners, no field");
        // positions are the extension's UTF-16 units: after an emoji (two units, one character) the owner moves one on
        let emoji = over(|ask| Ok(Reply { content: ask.sentence.clone(), owners: vec![Owner(3, 5, "spelling".into())], ..Reply::default() }));
        let got: serde_json::Value = serde_json::from_slice(&emoji.handle(PATH, &body("😀 teh")).unwrap()).unwrap();
        assert_eq!(got["owners"], serde_json::json!([[4, 6, "spelling"]]));
    }

    /// `POST /nitpicky/stage` asks the grammar thread for the text stage with the tier's layers (the missing-word pass for "std" only) and
    /// answers `{ merged }`; a bad body, tier or text is refused before any work.
    #[test]
    fn the_stage_route_runs_the_tiers_layers() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let c = over(move |ask| {
            let Work::Stage { mc8 } = ask.work else { panic!("a stage job") };
            log.lock().unwrap().push((ask.text.clone().unwrap(), ask.sentence.clone(), mc8));
            Ok(Reply { content: format!("{}!", ask.sentence), ..Reply::default() })
        });
        let stage = |tier: &str, text: &str| c.handle("/nitpicky/stage", serde_json::json!({ "text": text, "merged": "m", "tier": tier }).to_string().as_bytes());
        for (tier, mc8) in [("std", true), ("thorough", false), ("12b", false)] {
            let reply: serde_json::Value = serde_json::from_slice(&stage(tier, "w").unwrap()).unwrap();
            assert_eq!(reply, serde_json::json!({ "merged": "m!" }), "{tier}");
            assert_eq!(seen.lock().unwrap().pop(), Some(("w".to_string(), "m".to_string(), mc8)), "{tier}");
        }
        assert_eq!(code(stage("huge", "w")), 400);
        assert_eq!(code(stage("std", &"a".repeat(MAX_STAGE + 1))), 413);
        for bad in ["", "[]", "{}", r#"{"text":"a","merged":"b"}"#, r#"{"text":1,"merged":"b","tier":"std"}"#] {
            assert_eq!(code(c.handle("/nitpicky/stage", bad.as_bytes())), 400, "{bad}");
        }
        assert!(seen.lock().unwrap().is_empty(), "nothing refused reached the grammar thread");
    }

    /// The check, stage and careful routes read `rules` (the extension's overrides) from the body. A missing field is the defaults, an
    /// unknown id or a value that is no bool is ignored, and a body that is not an object is no overrides. The grammar thread gets them with the job.
    #[test]
    fn the_routes_read_the_rules_in_the_body() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let c = over(move |ask| {
            log.lock().unwrap().push((ask.rules.on("cap1"), ask.rules.on("capitals"), ask.rules.on("spelling"), ask.rules.hash() == 0));
            Ok(Reply { content: ask.sentence.clone(), ..Reply::default() })
        });
        let stage = |rules: serde_json::Value| {
            let body = if rules.is_null() { serde_json::json!({ "text": "w", "merged": "m", "tier": "std" }) } else { serde_json::json!({ "text": "w", "merged": "m", "tier": "std", "rules": rules }) };
            assert_eq!(code(c.handle("/nitpicky/stage", body.to_string().as_bytes())), 200);
            seen.lock().unwrap().pop().unwrap()
        };
        let check = |rules: serde_json::Value| {
            let body = serde_json::json!({ "sentence": "s", "rules": rules });
            assert_eq!(code(c.handle(PATH, body.to_string().as_bytes())), 200);
            seen.lock().unwrap().pop().unwrap()
        };
        assert_eq!(stage(serde_json::Value::Null), (true, false, true, true), "no field: the defaults");
        assert_eq!(stage(serde_json::json!({ "cap1": false })), (false, false, true, false));
        assert_eq!(stage(serde_json::json!({ "capitals": true, "spelling": false })), (true, true, false, false));
        assert_eq!(stage(serde_json::json!({ "no-such-rule": false, "cap1": "no", "capitals": 1 })), (true, false, true, true), "unknown ids and non-bools are ignored");
        assert_eq!(stage(serde_json::json!([1, 2])), (true, false, true, true), "not an object: no overrides");
        assert_eq!(stage(serde_json::json!({ "cap1": true })), (true, false, true, true), "an override equal to the default is the default");
        assert_eq!(check(serde_json::json!({ "cap1": false })), (false, false, true, false));
        assert_eq!(check(serde_json::json!({})), (true, false, true, true));
        // one request's rules never leak into the next
        assert!(!check(serde_json::json!({ "cap1": false })).0);
        assert_eq!(c.handle(PATH, &body("s")).map(|_| seen.lock().unwrap().pop().unwrap()), Ok((true, false, true, true)));
    }

    /// The routes read the extension's `dictionary`, `ignored` and `dialect`. A sentence answer and a stage answer come back with a
    /// dictionary word as the writer had it, the next request without a dictionary gets the full answer (no stale one), and the careful job carries all
    /// three to the checks (which filter its list, `Careful::check_with`). Junk in those fields is nothing.
    #[test]
    fn the_routes_apply_the_writers_dictionary_and_pass_the_rest_on() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let c = over(move |ask| {
            let m = ask.rules.memory();
            log.lock().unwrap().push((m.dictionary().len(), m.ignored().len(), m.dialect().to_string(), m.hash(true) == 0));
            // the layers' answer: a fix, and a capital on a word the writer may have in the dictionary
            Ok(Reply { content: ask.sentence.replace("teh", "the").replace("kubernetes", "Kubernetes"), ..Reply::default() })
        });
        let key = "c".repeat(40);
        let sent = |extra: serde_json::Value| {
            let mut b = serde_json::json!({ "sentence": "I use kubernetes and teh cat." });
            b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let r: serde_json::Value = serde_json::from_slice(&c.handle(PATH, b.to_string().as_bytes()).unwrap()).unwrap();
            (r["content"].as_str().unwrap().to_string(), seen.lock().unwrap().pop().unwrap())
        };
        assert_eq!(sent(serde_json::json!({})), ("I use Kubernetes and the cat.".to_string(), (0, 0, "us".to_string(), true)));
        let with = sent(serde_json::json!({ "dictionary": ["kubernetes", "Foo"], "ignored": [key, "junk"], "dialect": "uk" }));
        assert_eq!(with, ("I use kubernetes and the cat.".to_string(), (2, 1, "uk".to_string(), false)), "the dictionary word stays, the other fix is made");
        assert_eq!(sent(serde_json::json!({})).0, "I use Kubernetes and the cat.", "the next request has no memory: no stale answer");
        assert_eq!(sent(serde_json::json!({ "dictionary": "kubernetes", "ignored": 3, "dialect": 7 })), ("I use Kubernetes and the cat.".to_string(), (0, 0, "us".to_string(), true)), "junk is nothing");
        // the stage route
        let stage = |dictionary: serde_json::Value| {
            let b = serde_json::json!({ "text": "w", "merged": "I use kubernetes and the cat.", "tier": "std", "dictionary": dictionary });
            let r: serde_json::Value = serde_json::from_slice(&c.handle("/nitpicky/stage", b.to_string().as_bytes()).unwrap()).unwrap();
            seen.lock().unwrap().pop();
            r["merged"].as_str().unwrap().to_string()
        };
        assert_eq!(stage(serde_json::json!(["kubernetes"])), "I use kubernetes and the cat.");
        assert_eq!(stage(serde_json::json!([])), "I use Kubernetes and the cat.");
    }

    /// A careful request's job carries the dictionary, the dismissal keys and the dialect.
    #[test]
    fn a_careful_job_carries_the_writers_memory() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let c = careful(true, Duration::from_secs(5), move |job, _| {
            let m = job.rules.memory();
            log.lock().unwrap().push((m.dictionary().iter().cloned().collect::<Vec<_>>(), m.ignored().len(), m.dialect().to_string()));
            Ok(one(0, 1, "x"))
        });
        let body = serde_json::json!({ "text": "Fine.", "dictionary": ["Zed"], "ignored": ["d".repeat(40)], "dialect": "au" });
        assert!(c.handle(body.to_string().as_bytes()).is_ok());
        assert_eq!(seen.lock().unwrap().pop(), Some((vec!["zed".to_string()], 1, "au".to_string())));
        assert!(c.handle(&text("Fine.")).is_ok());
        assert_eq!(seen.lock().unwrap().pop(), Some((vec![], 0, "us".to_string())), "the next one has none");
    }

    /// A stage request with `rules: {"cap1": false}` gives no CAP1 edit, the same text with no rules gives one (no
    /// stale answer from the other overrides: the masked-LM memo and the stage's caches key on them), and asking again either way gives the same.
    /// Skipped without data/onnx/se2-heads.
    #[test]
    fn a_stage_request_with_cap1_off_gets_no_capital_and_the_next_without_rules_gets_one() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let c = Correct::new(&dir, GRAMMAR_THREADS);
        let stage = |rules: Option<serde_json::Value>| -> String {
            let mut body = serde_json::json!({ "text": "but also I would like to say sorry.", "merged": "but also I would like to say sorry.", "tier": "std" });
            if let Some(r) = rules {
                body["rules"] = r;
            }
            let reply = ask_loaded(&c, "/nitpicky/stage", body.to_string().as_bytes()).unwrap();
            serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["merged"].as_str().unwrap().to_string()
        };
        let off = Some(serde_json::json!({ "cap1": false }));
        assert_eq!(stage(None), "But also I would like to say sorry.");
        assert_eq!(stage(off.clone()), "but also I would like to say sorry.", "CAP1 off: no capital");
        assert_eq!(stage(None), "But also I would like to say sorry.", "no rules again: the defaults, not the cached overridden answer");
        assert_eq!(stage(off), "but also I would like to say sorry.");
        assert_eq!(stage(Some(serde_json::json!({ "not-a-rule": false }))), "But also I would like to say sorry.", "an unknown id is ignored");
        // the sentence check under rules: the lower-case guard off gives the capital the model proposes back (no guard, no lowering)
        let check = |rules: serde_json::Value| -> String {
            let body = serde_json::json!({ "sentence": "i dont know if hes coming.", "rules": rules, "caps": false });
            let reply = ask_loaded(&c, PATH, body.to_string().as_bytes()).unwrap();
            serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["content"].as_str().unwrap().to_string()
        };
        assert_eq!(check(serde_json::json!({})), "i don't know if he's coming.", "the text is all lowercase: the guard keeps it so");
        assert_eq!(check(serde_json::json!({ "lower-guard": false })), "I don't know if he's coming.", "guard off: no lowering");
        assert_eq!(check(serde_json::json!({})), "i don't know if he's coming.", "and back: the defaults");
    }

    /// A text-stage ask while the grammar loads gets "loading" at once (under 100 ms), the first one (a cold start, the job just reached the
    /// thread) and the ones after it, so the extension falls back for that check and asks again at the next, with no 60 s back-off.
    #[test]
    fn a_stage_ask_during_the_model_load_says_loading_within_100_ms() {
        let (go, loaded) = channel::<()>();
        let loading = Arc::new(AtomicBool::new(false));
        let flag = loading.clone();
        let c = Correct::over(Arc::default(), loading, move |_| {
            flag.store(true, SeqCst); // the grammar thread begins to read the model
            let _ = loaded.recv();
            Err((503, "the model came late".into()))
        });
        let stage = || c.handle("/nitpicky/stage", serde_json::json!({ "text": "She go home.", "merged": "She go home.", "tier": "std" }).to_string().as_bytes());
        for n in 0..3 {
            let t = Instant::now();
            assert_eq!(stage(), Err((503, "loading".into())), "ask {n}");
            assert!(t.elapsed() < Duration::from_millis(100), "ask {n} took {:?}", t.elapsed());
        }
        drop(go);
    }

    /// A `merged` that isn't `text` with sentence edits applied is refused before any work (400); a run-on fix's extra stop passes.
    #[test]
    fn a_merged_text_that_does_not_relate_to_the_text_is_400() {
        let c = over(|ask| Ok(Reply { content: ask.sentence.clone(), ..Reply::default() }));
        let stage = |text: &str, merged: &str| code(c.handle("/nitpicky/stage", serde_json::json!({ "text": text, "merged": merged, "tier": "std" }).to_string().as_bytes()));
        let text = "She go home. He run fast. They is late.";
        assert_eq!(stage(text, "She goes home. He runs fast. They are late."), 200);
        assert_eq!(stage(text, "She goes home. He runs fast. They are late. And so it ends."), 200, "one stop more (a run-on fix)");
        let other = "One. Two. Three. Four. Five. Six. Seven. Eight. Nine. Ten. Eleven. Twelve.";
        assert_eq!(stage(text, other), 400);
        assert_eq!(stage(other, text), 400);
        assert_eq!(stage(text, "Word"), 200, "a sentence fewer is within the slack");
    }

    /// A folder like the Light model's (browser2-heads: the int8 model, the heads and spelling.json; no MLM or gap graphs) in the temp dir.
    fn light_folder(name: &str) -> Option<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return None;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt"), ("spelling.json", "spelling.json"), ("head-soundalike.json", "head-soundalike.json"),
                           ("head-possessive.json", "head-possessive.json"), ("head-punct.json", "head-punct.json")] {
            std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
        }
        Some(tmp)
    }

    /// Asks until the model is in ("loading" answers wait).
    fn ask_loaded(c: &Correct, path: &str, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        let t = Instant::now();
        loop {
            match c.handle(path, body) {
                Err((503, why)) if why == "loading" || why.ends_with("is busy") => {
                    assert!(t.elapsed() < Duration::from_secs(120), "the model never loaded");
                    std::thread::sleep(Duration::from_millis(200));
                }
                other => return other,
            }
        }
    }

    /// What the route really gives for the Light folder. It has spelling data but no MLM or gap graph, and runs
    /// without CAP1, so the stage gives the text back as it is, and the answer is 200, not 501 (that is only for a folder with no
    /// spelling.json). Skipped without data/onnx/browser2-heads.
    #[test]
    fn the_stage_route_on_a_light_folder_gives_no_cap1() {
        let Some(tmp) = light_folder("light") else { return };
        let c = Correct::new(&tmp, GRAMMAR_THREADS);
        let text = "but we went home. I was tired. Reduce amount of work needed in other components by orchestrating common functionalities.";
        for tier in ["std", "thorough", "12b"] {
            let body = serde_json::json!({ "text": text, "merged": text, "tier": tier }).to_string();
            let reply = ask_loaded(&c, "/nitpicky/stage", body.as_bytes()).unwrap_or_else(|e| panic!("{tier}: {e:?}"));
            let merged = serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["merged"].as_str().unwrap().to_string();
            assert_eq!(merged, text, "{tier}: Light has no CAP1 (and no MLM or gap graph): the text as it is");
        }
        // a folder with no spelling data is the 501
        std::fs::remove_file(tmp.join("spelling.json")).unwrap();
        std::fs::remove_file(tmp.join("head-possessive.json")).unwrap(); // the possessive head needs spelling.json's dictionary
        let c = Correct::new(&tmp, GRAMMAR_THREADS);
        let body = serde_json::json!({ "text": text, "merged": text, "tier": "std" }).to_string();
        assert_eq!(ask_loaded(&c, "/nitpicky/stage", body.as_bytes()).unwrap_err().0, 501);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A panic inside a request is that request's 500 and the loaded grammar stays (no second load); the next ones are answered.
    #[test]
    fn a_panic_inside_a_request_keeps_the_loaded_grammar() {
        let Some(tmp) = light_folder("panic") else { return };
        let loads = Arc::new(AtomicUsize::new(0));
        let n = loads.clone();
        let c = Correct::with_loader(&tmp, move |dir| {
            n.fetch_add(1, SeqCst);
            Grammar::load(dir, 1)
        });
        let correct = |s: &str| ask_loaded(&c, PATH, &body(s));
        assert!(correct("She go home.").is_ok());
        let stage = |text: &str, merged: &str| ask_loaded(&c, "/nitpicky/stage", serde_json::json!({ "text": text, "merged": merged, "tier": "std" }).to_string().as_bytes());
        assert_eq!(stage("Panic.", "\u{0}panic").unwrap_err().0, 500);
        assert_eq!(code(stage("She go home.", "She goes home.")), 200);
        assert!(correct("They was late.").is_ok());
        assert_eq!(loads.load(SeqCst), 1, "the grammar was never read again");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The same on a real grammar folder (Standard's: the tagger, the spelling data, the MLM, detector and gap graphs): the capitals rule per tier, and the missing
    /// word ("the") for "std" only. Skipped without data/onnx/se2-heads (not in git).
    #[test]
    fn the_stage_route_on_the_real_models() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let c = Correct::new(&dir, GRAMMAR_THREADS);
        let stage = |tier: &str, text: &str| -> String {
            let body = serde_json::json!({ "text": text, "merged": text, "tier": tier }).to_string();
            // the first ask loads the models, which takes longer than the route's short wait: "loading" until they are in
            let reply = loop {
                match c.handle("/nitpicky/stage", body.as_bytes()) {
                    Err((503, _)) => std::thread::sleep(Duration::from_millis(200)),
                    other => break other.unwrap(),
                }
            };
            serde_json::from_slice::<serde_json::Value>(&reply).unwrap()["merged"].as_str().unwrap().to_string()
        };
        let text = "but we went home. I was tired. Reduce amount of work needed in other components by orchestrating common functionalities.";
        assert_eq!(stage("std", text), "But we went home. I was tired. Reduce the amount of work needed in other components by orchestrating common functionalities.");
        for tier in ["thorough", "12b"] {
            assert_eq!(stage(tier, text), "But we went home. I was tired. Reduce amount of work needed in other components by orchestrating common functionalities.", "{tier}: CAP1, no MC8");
        }
    }

    #[test]
    fn a_malformed_request_is_400() {
        let (c, calls) = counted();
        for bad in ["", "not json", "[]", "{}", r#"{"sentence": 1}"#, r#"{"sentence": "a", "doc": [["b"]]}"#, r#"{"sentence": "\ud83d"}"#,
                    r#"{"sentence": "a", "caps": "yes"}"#, r#"{"sentence": "a", "caps": null}"#] {
            assert_eq!(code(c.handle(PATH, bad.as_bytes())), 400, "{bad}");
        }
        assert_eq!(code(c.handle(PATH, b"{\"sentence\": \"\xff\"}")), 400);
        // `doc` and `thorough` may be left out; a route that isn't here yet is 404.
        assert_eq!(code(c.handle(PATH, br#"{"sentence": "Fine."}"#)), 200);
        assert_eq!(code(c.handle("/nitpicky/careful", &body("Fine."))), 404);
        assert_eq!(calls.load(SeqCst), 1);
    }

    #[test]
    fn a_sentence_over_4000_characters_is_413_before_any_check() {
        let (c, calls) = counted();
        // Characters, not bytes: 4,000 two-byte ones pass.
        assert_eq!(code(c.handle(PATH, &body(&"é".repeat(4000)))), 200);
        assert_eq!(code(c.handle(PATH, &body(&"a".repeat(4001)))), 413);
        assert_eq!(calls.load(SeqCst), 1);
    }

    #[test]
    fn a_blank_sentence_comes_back_without_a_check() {
        let (c, calls) = counted();
        for s in ["", "  ", "\u{A0}\n"] {
            let reply: serde_json::Value = serde_json::from_slice(&c.handle(PATH, &body(s)).unwrap()).unwrap();
            assert_eq!(reply, serde_json::json!({ "content": s }));
        }
        assert_eq!(calls.load(SeqCst), 0);
    }

    /// A stuck check: each request waits 2 s at most, 8 wait at most (the next is refused at once), and those whose time ran
    /// out are never checked.
    #[test]
    fn a_stuck_check_holds_a_request_two_seconds_and_eight_at_most() {
        let (go, stuck) = channel::<()>();
        let calls = Arc::new(AtomicUsize::new(0));
        let n = calls.clone();
        let c = Arc::new(over(move |ask| {
            if n.fetch_add(1, SeqCst) == 0 {
                let _ = stuck.recv();
            }
            echo(ask)
        }));
        let ask = || {
            let c = c.clone();
            std::thread::spawn(move || {
                let t = Instant::now();
                (code(c.handle(PATH, &body("She go home."))), t.elapsed())
            })
        };
        let first = ask();
        let t = Instant::now();
        while calls.load(SeqCst) == 0 {
            assert!(t.elapsed() < Duration::from_secs(5), "the first request never reached the check");
            std::thread::sleep(Duration::from_millis(5));
        }
        let waiting: Vec<_> = (0..QUEUE).map(|_| ask()).collect();
        std::thread::sleep(Duration::from_millis(500)); // all queued
        let (status, took) = ask().join().unwrap();
        assert!(status == 503 && took < Duration::from_millis(500), "{status} after {took:?}");
        for w in waiting.into_iter().chain([first]) {
            let (status, took) = w.join().unwrap();
            assert!(status == 503 && took >= Duration::from_millis(1900) && took < Duration::from_secs(4), "{status} after {took:?}");
        }
        go.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(200)); // the queue empties
        assert_eq!(code(c.handle(PATH, &body("Fine."))), 200); // it works again
        assert_eq!(calls.load(SeqCst), 2, "a request whose time ran out was checked");
    }

    /// While the model loads the reply is the exact "loading", before the extension gives up (1.5 s); a busy model says otherwise.
    #[test]
    fn a_loading_model_says_so_in_time() {
        let (go, loaded) = channel::<()>();
        let loading = Arc::new(AtomicBool::new(false));
        let flag = loading.clone();
        let c = Correct::over(Arc::default(), loading, move |ask| {
            if ask.sentence == "load" {
                flag.store(true, SeqCst);
            }
            let _ = loaded.recv();
            echo(ask)
        });
        for s in ["load", "She go home."] {
            let t = Instant::now();
            assert_eq!(c.handle(PATH, &body(s)), Err((503, "loading".into())), "{s}");
            assert!(t.elapsed() < Duration::from_millis(1400), "{:?}", t.elapsed());
        }
        drop(go); // it never waits again
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(code(c.handle(PATH, &body("She go home."))), 200);
        let (hold, stuck) = channel::<()>();
        let c = over(move |ask| {
            let _ = stuck.recv();
            echo(ask)
        });
        let (status, why) = c.handle(PATH, &body("She go home.")).unwrap_err();
        assert!(status == 503 && why != "loading", "{why}");
        drop(hold);
    }

    #[test]
    fn a_panic_is_500_and_the_next_request_still_works() {
        let mut first = true;
        let c = over(move |ask| {
            if std::mem::take(&mut first) {
                panic!("in a test");
            }
            echo(ask)
        });
        assert_eq!(code(c.handle(PATH, &body("She go home."))), 500);
        assert_eq!(code(c.handle(PATH, &body("She go home."))), 200);
    }

    /// The race this had: loading a grammar takes the process-wide tagger cache's lock, which another test's real load holds for seconds,
    /// so under a full run the one `handle` could answer "loading" (the read had begun, 1 s passed) before the failure came. It is asked
    /// until the model is settled, as the extension does.
    #[test]
    fn a_folder_that_cannot_load_is_503_without_its_path() {
        let c = Correct::new(Path::new("C:/Users/someone/no-such-grammar"), GRAMMAR_THREADS);
        let (status, why) = ask_loaded(&c, PATH, &body("She go home.")).unwrap_err();
        assert!(status == 503 && why.contains("grammar model") && !why.contains("someone"), "{status} {why}");
    }

    /// The same race made certain: a read that fails only after longer than a check waits is "loading" first, then the failure.
    #[test]
    fn a_slow_load_that_fails_answers_loading_first() {
        let first = AtomicBool::new(true);
        let c = Correct::with_loader(Path::new("C:/Users/someone/no-such-grammar"), move |dir| {
            if first.swap(false, SeqCst) {
                std::thread::sleep(LOADING_WAIT + Duration::from_millis(500)); // a lock held by another read
            }
            Err(format!("{}: slow", dir.display()))
        });
        assert_eq!(c.handle(PATH, &body("She go home.")).unwrap_err(), (503, "loading".to_string()));
        let (status, why) = ask_loaded(&c, PATH, &body("She go home.")).unwrap_err();
        assert!(status == 503 && why.contains("grammar model") && !why.contains("someone"), "{status} {why}");
    }

    #[test]
    fn positions_become_utf16_units() {
        assert_eq!(units("😀 he go")[2], 3);
        assert_eq!(units("é😀😀 x")[4], 6);
        assert_eq!(units("plain")[5], 5);
        // A suggestion whose span is the emoji itself: characters 0..1 are units 0..2.
        let got = in_units(&units("😀 hi"), one(0, 1, ""));
        assert_eq!((got.suggestions[0].start, got.suggestions[0].end), (0, 2));
    }

    /// The thorough mode's held edits (`optional`) go through the same table: past an emoji, and over one.
    #[test]
    fn held_edits_are_in_utf16_units() {
        let c = over(|ask| {
            let held = |start, end| nitpicky_engine::Edit { start, end, replacement: "x".into() };
            Ok(Reply { content: ask.sentence.clone(), optional: vec![held(2, 4), held(0, 1)], ..Reply::default() })
        });
        let reply: serde_json::Value = serde_json::from_slice(&c.handle(PATH, &body("😀 he go")).unwrap()).unwrap();
        let spans: Vec<(u64, u64)> = reply["optional"].as_array().unwrap().iter().map(|e| (e["start"].as_u64().unwrap(), e["end"].as_u64().unwrap())).collect();
        assert_eq!(spans, [(3, 5), (0, 2)]);
    }

    // --- the careful route

    fn careful(available: bool, wait: Duration, check: impl FnMut(&CarefulJob, &dyn Fn() -> bool) -> Result<Checked, ServerError> + Send + 'static) -> Arc<Careful> {
        let c = Careful::over(wait, check);
        c.set_available(available);
        Arc::new(c)
    }

    fn text(t: &str) -> Vec<u8> {
        serde_json::json!({ "text": t, "breaks": [] }).to_string().into_bytes()
    }

    fn one(start: usize, end: usize, replacement: &str) -> Checked {
        Checked { suggestions: vec![Suggestion { start, end, replacement: replacement.into(), reason: "r".into(), kind: Some("grammar".into()), rule: None }], ..Checked::default() }
    }

    /// The 12B's positions (characters) become the extension's (UTF-16 units) after an emoji, for an edit and an insertion,
    /// and the extension's breaks become characters.
    #[test]
    fn careful_positions_become_utf16_units_and_breaks_characters() {
        let t = "😀 I has a cat.😀x";
        let u = units(t);
        assert_eq!(u.len(), t.chars().count() + 1);
        let mut c = one(4, 7, "have");
        c.suggestions.push(Suggestion { start: 2, end: 2, replacement: "Oh, ".into(), reason: "r".into(), kind: None, rule: None });
        let got = in_units(&u, c);
        let units16: Vec<u16> = t.encode_utf16().collect();
        assert_eq!((got.suggestions[0].start, got.suggestions[0].end), (5, 8));
        assert_eq!(String::from_utf16_lossy(&units16[5..8]), "has");
        assert_eq!((got.suggestions[1].start, got.suggestions[1].end), (3, 3), "an insertion after the emoji");
        // Unit 3 is after "😀 " (character 2); one inside an emoji is its end (units 1 and 16: characters 1 and 15); past the
        // text is its end.
        assert_eq!(breaks_in_chars(&u, &[3, 1, 16, 17, 99]), [2, 1, 15, 15, 16]);
    }

    /// The model server started again, maybe with another model behind the same name: each job says so, so the old model's kept answers go.
    #[test]
    fn a_restarted_server_is_a_new_run() {
        let runs = Arc::new(Mutex::new(vec![]));
        let seen = runs.clone();
        let c = careful(true, Duration::from_secs(5), move |job, _| {
            seen.lock().unwrap().push(job.run);
            Ok(one(0, 1, "x"))
        });
        c.handle(&text("She go home.")).unwrap();
        c.handle(&text("She go home.")).unwrap();
        c.set_available(false);
        c.set_available(true);
        c.handle(&text("She go home.")).unwrap();
        let runs = runs.lock().unwrap();
        assert!(runs[0] == runs[1] && runs[1] != runs[2], "{runs:?}");
    }

    #[test]
    fn careful_without_the_12b_is_503_and_asks_nothing() {
        let asked = Arc::new(AtomicUsize::new(0));
        let n = asked.clone();
        let c = careful(false, Duration::from_secs(5), move |_, _| {
            n.fetch_add(1, SeqCst);
            Ok(one(0, 1, "x"))
        });
        assert_eq!(c.handle(&text("She go home.")), Err((503, NO_12B.into())));
        // The extension's look (an empty ask): 503 without the 12B, 400 with it, and never a check.
        assert_eq!(c.handle(b""), Err((503, NO_12B.into())));
        c.set_available(true);
        assert_eq!(code(c.handle(b"")), 400);
        assert_eq!(code(c.handle(&text("She go home."))), 200);
        assert_eq!(asked.load(SeqCst), 1);
    }

    #[test]
    fn careful_refuses_a_bad_body_and_a_text_over_20000_characters_before_asking() {
        let asked = Arc::new(AtomicUsize::new(0));
        let n = asked.clone();
        let c = careful(true, Duration::from_secs(5), move |_, _| {
            n.fetch_add(1, SeqCst);
            Ok(Checked { suggestions: vec![], ..Checked::default() })
        });
        for bad in ["", "{}", r#"{"text": 1}"#, r#"{"text": "a", "breaks": [-1]}"#, r#"{"text": "a", "breaks": "x"}"#] {
            assert_eq!(code(c.handle(bad.as_bytes())), 400, "{bad}");
        }
        assert_eq!(code(c.handle(&text(&"a".repeat(20_001)))), 413);
        assert_eq!(code(c.handle(&text(&"é".repeat(20_000)))), 200, "characters, not bytes");
        assert_eq!(asked.load(SeqCst), 1);
    }

    #[test]
    fn careful_answers_in_the_extensions_units() {
        let c = careful(true, Duration::from_secs(5), |job, _| {
            assert_eq!((job.text.as_str(), job.breaks.as_slice()), ("😀 She go home.", &[2][..]));
            Ok(one(6, 8, "goes"))
        });
        let body = serde_json::json!({ "text": "😀 She go home.", "breaks": [3] }).to_string();
        let reply: serde_json::Value = serde_json::from_slice(&c.handle(body.as_bytes()).unwrap()).unwrap();
        assert_eq!(reply, serde_json::json!({ "suggestions": [{ "start": 7, "end": 9, "replacement": "goes", "reason": "r", "type": "grammar" }], "partial": false }));
    }

    /// Newest wins: a newer text stops the running one at its next sentence (409), and replaces one still waiting (409 at once).
    #[test]
    fn a_newer_careful_text_stops_the_older() {
        let c = careful(true, Duration::from_secs(20), |job, stop| {
            if job.text == "fast" {
                return Ok(one(0, 1, "F"));
            }
            let t = Instant::now();
            while !stop() {
                assert!(t.elapsed() < Duration::from_secs(10), "never told to stop");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(ServerError::Cancelled)
        });
        let ask = |t: &'static str| {
            let c = c.clone();
            std::thread::spawn(move || {
                let at = Instant::now();
                (code(c.handle(&text(t))), at.elapsed())
            })
        };
        let first = ask("slow one");
        std::thread::sleep(Duration::from_millis(200)); // running
        let second = ask("slow two");
        let (status, took) = first.join().unwrap();
        assert!(status == 409 && took < Duration::from_secs(2), "{status} after {took:?}");
        std::thread::sleep(Duration::from_millis(200)); // the second runs now
        let third = ask("slow three");
        std::thread::sleep(Duration::from_millis(100));
        let fourth = ask("fast");
        let (status, took) = third.join().unwrap();
        assert!(status == 409 && took < Duration::from_secs(2), "the waiting one: {status} after {took:?}");
        assert_eq!(second.join().unwrap().0, 409, "the running one");
        assert_eq!(fourth.join().unwrap().0, 200);
    }

    /// A text the 12B can't finish in time is 504, and the 12B stops working on it then.
    #[test]
    fn a_careful_text_past_its_wait_is_504_and_stopped() {
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let c = careful(true, Duration::from_millis(300), move |_, stop| {
            let t = Instant::now();
            while !stop() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(5));
            }
            flag.store(t.elapsed() < Duration::from_secs(1), SeqCst);
            Err(ServerError::Cancelled)
        });
        let t = Instant::now();
        assert_eq!(code(c.handle(&text("long"))), 504);
        assert!(t.elapsed() < Duration::from_millis(800), "{:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(200));
        assert!(stopped.load(SeqCst), "the 12B kept working past the wait");
    }

    #[test]
    fn careful_failures_have_their_own_codes() {
        for (e, want) in [(ServerError::Missing("grammar"), (503, NO_12B)), (ServerError::Down("x".into()), (502, "the 12B didn't answer")),
                          (ServerError::Http(500, "failed to load".into()), (502, "the 12B didn't answer"))] {
            let e2 = e.clone();
            let c = careful(true, Duration::from_secs(5), move |_, _| Err(e2.clone()));
            assert_eq!(c.handle(&text("She go home.")), Err((want.0, want.1.into())), "{e:?}");
        }
        let c = careful(true, Duration::from_secs(5), |_, _| panic!("in a test"));
        assert_eq!(code(c.handle(&text("a"))), 500);
    }

    fn routes(correct: Correct) -> Routes {
        Routes { correct: Arc::new(correct), careful: careful(false, Duration::from_secs(5), |_, _| Ok(one(0, 1, "x"))), desk: Arc::default() }
    }

    #[test]
    fn the_routes_send_each_path_to_its_handler() {
        let routes = routes(over(echo));
        assert_eq!(code(routes.handle(PATH, &body("Fine."))), 200);
        assert_eq!(routes.handle("/nitpicky/careful", &text("Fine.")), Err((503, NO_12B.into())));
    }

    // --- status and the model choice

    /// A desk with Light usable and the 12B not; Standard chosen. Records each choice.
    #[derive(Default)]
    struct FakeDesk(Mutex<Vec<GrammarModel>>);

    impl Desk for FakeDesk {
        fn status(&self) -> DeskStatus {
            let state = |id, why: Option<&str>| ModelState { id, usable: why.is_none(), why: why.map(String::from) };
            let models = vec![state(GrammarModel::Light, None), state(GrammarModel::Standard, None), state(GrammarModel::Thorough, None),
                              state(GrammarModel::TwelveB, Some("no 12B file"))];
            let chosen = self.0.lock().unwrap().last().copied().unwrap_or_default();
            DeskStatus { version: 1, grammar_model: chosen, running: Some(chosen), models, careful: false, machine: None, dictation: DictationStatus::default(), own_grammar: None, own_rewriter: None }
        }
        fn choose(&self, model: GrammarModel) -> Result<DeskStatus, (u16, String)> {
            if model == GrammarModel::TwelveB {
                return Err((409, "no 12B file".into()));
            }
            self.0.lock().unwrap().push(model);
            Ok(self.status())
        }
    }

    fn json(r: Result<Vec<u8>, (u16, String)>) -> serde_json::Value {
        serde_json::from_slice(&r.unwrap()).unwrap()
    }

    #[test]
    fn status_and_model_answer_starting_until_the_desk_is_set() {
        let routes = routes(over(echo));
        assert_eq!(routes.handle("/nitpicky/status", b""), Err((503, "starting".into())));
        assert_eq!(routes.handle("/nitpicky/model", br#"{"grammar_model":"light"}"#), Err((503, "starting".into())));
        assert!(routes.desk.set(Arc::new(FakeDesk::default())).is_ok());
        assert_eq!(code(routes.handle("/nitpicky/status", b"")), 200);
    }

    /// While a graphics card check holds the models, the extension's model choice is refused ("busy, try again") and the
    /// desk never sees it, so it can't race the check's own switch; the status still answers, and the choice goes through once the check is over.
    #[test]
    fn a_model_choice_waits_out_a_graphics_card_check() {
        let routes = routes(over(echo));
        let desk = Arc::new(FakeDesk::default());
        let _ = routes.desk.set(desk.clone());
        routes.correct.hold(true);
        assert_eq!(routes.handle("/nitpicky/model", br#"{"grammar_model":"light"}"#), Err((503, "busy, try again".into())));
        assert!(desk.0.lock().unwrap().is_empty(), "nothing was chosen");
        assert_eq!(code(routes.handle("/nitpicky/status", b"")), 200);
        routes.correct.hold(false);
        assert_eq!(code(routes.handle("/nitpicky/model", br#"{"grammar_model":"light"}"#)), 200);
        assert_eq!(*desk.0.lock().unwrap(), [GrammarModel::Light]);
    }

    #[test]
    fn the_status_has_exactly_its_fields() {
        let routes = routes(over(echo));
        let _ = routes.desk.set(Arc::new(FakeDesk::default()));
        // Its body is ignored.
        assert_eq!(json(routes.handle("/nitpicky/status", b"anything")), serde_json::json!({
            "version": 1, "grammar_model": "standard", "running": "standard", "careful": false,
            "models": [
                { "id": "light", "usable": true, "why": null },
                { "id": "standard", "usable": true, "why": null },
                { "id": "thorough", "usable": true, "why": null },
                { "id": "12b", "usable": false, "why": "no 12B file" },
            ],
            "dictation": { "on": false, "model": null },
        }));
    }

    /// The speed test and this computer's details ride on the status, for the extension's estimate; they stay on this computer (the gate
    /// answers only 127.0.0.1). Absent, the status has no `machine` key at all (the test above).
    #[test]
    fn the_status_route_carries_the_machine() {
        struct WithMachine;
        impl Desk for WithMachine {
            fn status(&self) -> DeskStatus {
                let machine = serde_json::json!({ "machine": { "threads": 8 }, "bench": { "single": 1.0, "multi": 2.0, "memGbps": 3.0 } });
                DeskStatus { version: 1, grammar_model: GrammarModel::Light, running: Some(GrammarModel::Light), models: vec![], careful: false, machine: Some(machine), dictation: DictationStatus::default(), own_grammar: None, own_rewriter: None }
            }
            fn choose(&self, _: GrammarModel) -> Result<DeskStatus, (u16, String)> {
                Ok(self.status())
            }
        }
        let routes = routes(over(echo));
        let _ = routes.desk.set(Arc::new(WithMachine));
        let got = json(routes.handle("/nitpicky/status", b""));
        assert_eq!(got["machine"]["machine"]["threads"], 8);
        assert_eq!(got["machine"]["bench"]["memGbps"], 3.0);
    }

    #[test]
    fn a_model_choice_is_checked_then_answers_the_new_status() {
        let routes = routes(over(echo));
        let desk = Arc::new(FakeDesk::default());
        let _ = routes.desk.set(desk.clone());
        for bad in [&br#"{"grammar_model":"huge"}"#[..], b"x", b"", b"{}", br#"{"grammar_model":1}"#] {
            assert_eq!(code(routes.handle("/nitpicky/model", bad)), 400, "{}", String::from_utf8_lossy(bad));
        }
        assert_eq!(routes.handle("/nitpicky/model", br#"{"grammar_model":"12b"}"#), Err((409, "no 12B file".into())));
        let got = json(routes.handle("/nitpicky/model", br#"{"grammar_model":"light"}"#));
        assert_eq!((got["grammar_model"].as_str(), got["running"].as_str()), (Some("light"), Some("light")), "{got}");
        assert_eq!(*desk.0.lock().unwrap(), [GrammarModel::Light]);
    }

    // --- dictation: the extension's audio, in and out

    /// A desk with a stand-in speech model: any audio of a second or more "says" the long sentence, shorter audio its first words.
    struct Speaking {
        on: bool,
        model: bool,
    }

    impl Desk for Speaking {
        fn status(&self) -> DeskStatus {
            let dictation = DictationStatus { on: self.on, model: self.model.then(|| "stand-in".to_string()) };
            DeskStatus { version: 1, grammar_model: GrammarModel::Light, running: None, models: vec![], careful: false, machine: None, dictation, own_grammar: None, own_rewriter: None }
        }
        fn choose(&self, _: GrammarModel) -> Result<DeskStatus, (u16, String)> {
            Ok(self.status())
        }
        fn transcribe(&self, pcm: &[f32]) -> Result<String, (u16, String)> {
            if !self.model {
                return Err((503, NO_SPEECH.into()));
            }
            Ok(if pcm.len() >= 16_000 { "um meet at five, I mean six" } else { "um meet at five" }.into())
        }
        fn tidy(&self, level: CleanLevel, fixes: Fixes, heard: &str) -> String {
            use nitpicky_engine::dictation::{clean, Level};
            let text = clean(heard, if level == CleanLevel::A { Level::A } else { Level::B }, None);
            if fixes == Fixes::Suggest { text + " (as heard)" } else { text }
        }
    }

    /// `seconds` of silence as the extension sends it: 16 kHz mono 16-bit little-endian, base64.
    fn audio(seconds: f64) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(vec![0u8; (seconds * 16_000.0) as usize * 2])
    }

    fn dictating(on: bool, model: bool) -> Routes {
        let routes = routes(over(echo));
        let _ = routes.desk.set(Arc::new(Speaking { on, model }));
        routes
    }

    fn say(routes: &Routes, path: &str, body: serde_json::Value) -> Result<Vec<u8>, (u16, String)> {
        routes.handle(path, body.to_string().as_bytes())
    }

    #[test]
    fn dictate_returns_the_cleaned_text() {
        let routes = dictating(true, true);
        let at = |level: Option<&str>| json(say(&routes, "/nitpicky/dictate", serde_json::json!({ "pcm": audio(2.0), "level": level })))["text"].clone();
        assert_eq!(at(None), "Meet at six"); // b is the default
        assert_eq!(at(Some("b")), "Meet at six");
        assert_eq!(at(Some("a")), "um meet at five, I mean six"); // a: exactly what was heard
        let unfixed = json(say(&routes, "/nitpicky/dictate", serde_json::json!({ "pcm": audio(2.0), "level": "b", "fixes": "suggest" })))["text"].clone();
        assert_eq!(unfixed, "Meet at six (as heard)"); // the extension's "Show them as suggestions" reaches the clean-up
    }

    #[test]
    fn dictate_with_dictation_off_is_409() {
        let got = say(&dictating(false, true), "/nitpicky/dictate", serde_json::json!({ "pcm": audio(1.0) }));
        assert_eq!(got.unwrap_err().0, 409);
        let got = say(&dictating(false, true), "/nitpicky/dictate-live", serde_json::json!({ "pcm": audio(1.0) }));
        assert_eq!(got.unwrap_err().0, 409);
    }

    #[test]
    fn dictate_without_a_model_or_before_the_app_is_ready_is_503() {
        assert_eq!(say(&dictating(true, false), "/nitpicky/dictate", serde_json::json!({ "pcm": audio(1.0) })), Err((503, NO_SPEECH.into())));
        let starting = routes(over(echo));
        assert_eq!(say(&starting, "/nitpicky/dictate", serde_json::json!({ "pcm": audio(1.0) })), Err((503, "starting".into())));
    }

    #[test]
    fn dictate_refuses_over_two_minutes_and_a_margin() {
        // The extension trims to 120 s; a recording a few samples or a second over (the limit is read by two clocks) is still taken: 413 only past 125 s.
        let routes = dictating(true, true);
        for seconds in [120.0, 120.5, 125.0] {
            assert_eq!(code(say(&routes, "/nitpicky/dictate", serde_json::json!({ "pcm": audio(seconds) }))), 200, "{seconds} s");
        }
        for path in ["/nitpicky/dictate", "/nitpicky/dictate-live"] {
            let got = say(&routes, path, serde_json::json!({ "pcm": audio(125.001) }));
            assert_eq!(got.unwrap_err().0, 413, "{path}");
        }
    }

    #[test]
    fn dictate_refuses_a_bad_body() {
        let routes = dictating(true, true);
        for bad in [serde_json::json!({}), serde_json::json!({ "pcm": 5 }), serde_json::json!({ "pcm": "not base64!" }),
                    serde_json::json!({ "pcm": "AAAA" }), // 3 bytes: half a sample
                    serde_json::json!({ "pcm": audio(1.0), "level": "z" })] {
            assert_eq!(code(say(&routes, "/nitpicky/dictate", bad.clone())), 400, "{bad}");
        }
        assert_eq!(code(routes.handle("/nitpicky/dictate", b"not json")), 400);
    }

    #[test]
    fn dictate_live_returns_settled_and_guessing() {
        let routes = dictating(true, true);
        let live = |previous: Option<&str>| json(say(&routes, "/nitpicky/dictate-live", serde_json::json!({ "pcm": audio(2.0), "previous": previous })));
        // No earlier pass to agree with: nothing is settled yet.
        let first = live(None);
        assert_eq!((first["settled"].as_str(), first["guessing"].as_str()), (Some(""), Some("um meet at five, I mean six")), "{first}");
        // The words the last pass and this one share, in order, are settled; the rest is still a guess.
        let next = live(Some("um meet at five I mean"));
        assert_eq!((next["settled"].as_str(), next["guessing"].as_str()), (Some("um meet at five, I mean"), Some("six")), "{next}");
        assert_eq!(live(Some("so um meet"))["settled"], "");
    }

    #[test]
    fn the_status_carries_dictation() {
        let on = json(dictating(true, true).handle("/nitpicky/status", b""));
        assert_eq!(on["dictation"], serde_json::json!({ "on": true, "model": "stand-in" }));
        let off = json(dictating(false, false).handle("/nitpicky/status", b""));
        assert_eq!(off["dictation"], serde_json::json!({ "on": false, "model": null }));
    }

    /// Each sentence check's seconds go to the recorder with the running model's id (the speed estimate's real timings); stage and merge
    /// work, failures and a missing model name or recorder record nothing. Seconds only: nothing that was checked.
    #[test]
    fn a_check_records_its_seconds_for_the_running_model() {
        let c = over(|ask| if ask.sentence.starts_with("Bad") { Err((500, FAILED.into())) } else { std::thread::sleep(Duration::from_millis(20)); echo(ask) });
        let seen: Arc<Mutex<Vec<(String, f64)>>> = Arc::default();
        assert_eq!(code(c.handle(PATH, &body("Nobody listens."))), 200); // no recorder yet
        let log = seen.clone();
        c.record_times(move |model, seconds| log.lock().unwrap().push((model.to_string(), seconds)));
        assert_eq!(code(c.handle(PATH, &body("No model named."))), 200); // a recorder but no running model: nothing recorded
        c.set_model_id("standard");
        assert_eq!(code(c.handle(PATH, &body("She go home."))), 200);
        assert_eq!(code(c.handle(PATH, &body("Bad one."))), 500);
        c.set_model_id("light");
        assert_eq!(code(c.handle(PATH, &body("He go too."))), 200);
        let got = seen.lock().unwrap().clone();
        assert_eq!(got.iter().map(|(m, _)| m.as_str()).collect::<Vec<_>>(), ["standard", "light"], "{got:?}");
        assert!(got.iter().all(|(_, s)| (0.015..5.0).contains(s)), "{got:?}");
    }

    /// The desktop's model decides thorough; the extension's flag is ignored.
    #[test]
    fn thorough_follows_the_desktop_not_the_request() {
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let log = seen.clone();
        let c = over(move |ask| {
            log.lock().unwrap().push(ask.thorough);
            echo(ask)
        });
        let ask = |thorough: bool| serde_json::json!({ "sentence": "She go home.", "thorough": thorough }).to_string().into_bytes();
        assert_eq!(code(c.handle(PATH, &ask(true))), 200);
        c.set_model(Path::new("standard"), true);
        assert_eq!(code(c.handle(PATH, &ask(false))), 200);
        assert_eq!(*c.folder.lock().unwrap(), Path::new("standard"));
        assert_eq!(*seen.lock().unwrap(), [false, true]);
    }
}
