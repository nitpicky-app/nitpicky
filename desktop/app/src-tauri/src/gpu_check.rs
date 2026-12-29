//! The check before a graphics card is used .
//!
//! Turning a "Use graphics card" switch on, or picking another card, runs the model on the processor and on the card and compares what
//! they say. The card is used only when they agree: 19 of 20 sentences for the grammar models, 9 of 10 passages for llama-server's models
//! (the 12B, the rewriters; a rewrite agrees when it is the same or as good and close, `rewrites_agree`) and 9 of 10 clips for the
//! speech models. The processor's answers are made live, never shipped, so a
//! different CPU build can't fail a good card. A card that loads but answers garbage is refused here, and the switch ends off.
//!
//! The logic is pure over a `Runner`; the real runner (state.rs `App::gpu_check`) loads the engine's models and restarts llama-server.
use crate::machine::Card;
use crate::settings::GrammarModel;
use nitpicky_engine::edits::{suggestions, Suggestion};
use nitpicky_engine::rewrite::rewrite_problems;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// The fixed sentences and passages of the check (resources/gpu-check.json, built into the app).
const DATA: &str = include_str!("../resources/gpu-check.json");

/// How many of the sentences, passages and clips must give the same answer on the card as on the processor.
pub const GRAMMAR_NEED: u32 = 19;
pub const LLAMA_NEED: u32 = 9;
pub const SPEECH_NEED: u32 = 9;
/// The speech check's clips (gpu_run.rs, shipped inside the app).
pub const CLIPS: usize = 10;

/// A check is running: the checks pause, the extension's sentence check says "loading", and the pill and popup say "Checking the graphics card…".
static CHECKING: AtomicBool = AtomicBool::new(false);

pub fn checking() -> bool {
    CHECKING.load(SeqCst)
}

/// Marks a check as running until the guard is dropped (also when the check panics).
pub struct Busy;

impl Busy {
    /// None when another check is already running: one at a time.
    pub fn start() -> Option<Busy> {
        (!CHECKING.swap(true, SeqCst)).then_some(Busy)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        CHECKING.store(false, SeqCst);
    }
}

/// The tests that run a check (or look at the flag) one at a time: the flag is the process's.
#[cfg(test)]
pub static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Which switch a check is for.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Grammar,
    Rewriter,
    Dictation,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Section::Grammar => "grammar",
            Section::Rewriter => "rewriter",
            Section::Dictation => "dictation",
        }
    }
}

/// What a saved "Use graphics card" switch comes to now. The popup shows this, not the saved `on` alone: a switch that is saved on can still run
/// on the processor.
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GpuState {
    /// The switch is off.
    Off,
    /// On, the card is there and its check passed for this model, app version and driver: the models run on it. `verdict` is that saved pass.
    InUse { verdict: GpuVerdict },
    /// On, but there is no pass for this model, app version and driver (an update, or another model): the processor is used until it is checked again.
    NeedsCheck,
    /// On, but the saved card isn't in this computer.
    CardGone,
    /// On and checked, but the models couldn't load on the card (or it failed in use): the processor is used.
    FellBack { why: String },
}

/// `choice`'s state for `section`'s `model`. `fell_back`: the note of a card that failed to load (`note`).
pub fn section_state(choice: &crate::settings::GpuChoice, section: Section, model: &str, cards: &[Card], checks: &GpuChecks, version: &str, fell_back: Option<String>) -> GpuState {
    if !choice.on {
        return GpuState::Off;
    }
    let Some(card) = crate::machine::resolve_card(choice, cards).and_then(|i| cards.iter().find(|c| c.dxgi_index == i)) else { return GpuState::CardGone };
    if let Some(why) = fell_back {
        return GpuState::FellBack { why };
    }
    checks.passed(section, model, card, version).map_or(GpuState::NeedsCheck, |v| GpuState::InUse { verdict: v.clone() })
}

/// The switch `section` has in the settings.
pub fn choice(s: &crate::settings::Settings, section: Section) -> &crate::settings::GpuChoice {
    match section {
        Section::Grammar => &s.grammar_gpu,
        Section::Rewriter => &s.rewriter_gpu,
        Section::Dictation => &s.dictation_gpu,
    }
}

/// Why a section's models went back to the processor when the card couldn't load them (or failed in use), until the writer checks the card again.
// ponytail: process-wide, one note a section: the checks and the model server start on other threads and the popup reads it later.
static NOTES: std::sync::Mutex<BTreeMap<&'static str, String>> = std::sync::Mutex::new(BTreeMap::new());

pub fn set_note(section: Section, note: Option<String>) {
    let mut notes = NOTES.lock().unwrap_or_else(|e| e.into_inner());
    match note {
        Some(n) => notes.insert(section.name(), n),
        None => notes.remove(section.name()),
    };
}

pub fn note(section: Section) -> Option<String> {
    NOTES.lock().unwrap_or_else(|e| e.into_inner()).get(section.name()).cloned()
}

/// What a check found, in the shape the popup reads (`kind` names the variant). Seconds are per sentence (or passage, or clip).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GpuVerdict {
    /// The card agrees with the processor. `slower`: the card took longer (the switch stays on and says so; the writer decides).
    Passed { cpu_s: f64, gpu_s: f64, slower: bool },
    /// The card answered differently: `same` of `of` agreed. The switch ends off.
    Different { same: u32, of: u32 },
    /// The model and its context don't fit the card's memory. Nothing was run.
    TooBig { needs_gb: f64, has_gb: f64 },
    /// The card (or the processor side of the comparison) couldn't run the check at all. The reason is for the writer.
    Failed { why: String },
    /// The writer's own llama-server owns the port, so Nitpicky doesn't decide where models run.
    External,
}

/// Whether `cpu` and `gpu` give the same suggestions, sentence by sentence, on at least `need` of them. A different length is no match.
pub fn same_suggestions(cpu: &[Vec<Suggestion>], gpu: &[Vec<Suggestion>], need: u32) -> bool {
    cpu.len() == gpu.len() && count_same(cpu, gpu) >= need
}

fn count_same(cpu: &[Vec<Suggestion>], gpu: &[Vec<Suggestion>]) -> u32 {
    cpu.iter().zip(gpu).filter(|(a, b)| a == b).count() as u32
}

/// A transcript as the speech check compares it: lowercase, letters, digits and apostrophes only (punctuation is the model's to vary).
pub fn plain_words(text: &str) -> String {
    let t: String = text.to_lowercase().replace('\u{2019}', "'").chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How many transcripts agree after `plain_words`.
fn count_same_text(cpu: &[String], gpu: &[String]) -> u32 {
    cpu.iter().zip(gpu).filter(|(a, b)| plain_words(a) == plain_words(b)).count() as u32
}

const GB: f64 = 1_073_741_824.0;

/// The memory a model needs on a card, in GB: its file size plus 10%, and 0.5 GB for each 4096 tokens of context.
pub fn needs_gb(model_bytes: u64, ctx_tokens: u32) -> f64 {
    model_bytes as f64 * 1.1 / GB + 0.5 * f64::from(ctx_tokens) / 4096.0
}

/// Whether the model fits: what it needs must be at most 90% of the card's memory.
pub fn fits(model_bytes: u64, ctx_tokens: u32, card_mb: u64) -> bool {
    needs_gb(model_bytes, ctx_tokens) <= card_mb as f64 / 1024.0 * 0.9
}

/// One side of a comparison: the answers and the seconds they took altogether.
pub struct Run<T> {
    pub answers: Vec<T>,
    pub seconds: f64,
}

/// Which llama-server model a llama check is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Llama {
    /// The 12B: "Fix grammatical errors in this sentence:", greedy.
    Grammar,
    /// The chosen rewriter, greedy.
    Rewriter,
}

/// What a check runs. The real one loads the engine's models and restarts llama-server; the tests' stands in. A `device` of None is the
/// processor. An error from the card's side is the card's `Failed`, never a quiet run on the processor.
pub trait Runner {
    /// The grammar model's whole pipeline on each sentence.
    fn grammar(&self, model: GrammarModel, device: Option<u32>, sentences: &[String]) -> Result<Run<Vec<Suggestion>>, String>;
    /// llama-server's model on each passage, with the section's device (a Vulkan id; None: `device = none`): its answers as it gave them.
    fn llama(&self, kind: Llama, device: Option<&str>, passages: &[String]) -> Result<Run<String>, String>;
    /// The speech model on each of the test clips: transcripts.
    fn speech(&self, device: Option<u32>) -> Result<Run<String>, String>;
    /// Called once the check and the saving of its result are over: the real runner puts llama-server back as the settings now say.
    fn done(&self) {}
    /// Before the first item: how many the check runs, each on the processor and on the card (the popup counts them off).
    fn begin(&self, _total: u32) {}
}

/// The sentences and passages of the check.
#[derive(Deserialize)]
pub struct Data {
    pub sentences: Vec<String>,
    pub passages: Vec<String>,
}

pub fn data() -> Data {
    serde_json::from_str(DATA).expect("resources/gpu-check.json is built into the app")
}

/// What a check is about.
pub struct Job<'a> {
    pub section: Section,
    /// The grammar model (Grammar section), whose pipeline runs; for the 12B also llama-server's part.
    pub grammar: GrammarModel,
    /// The card, and the Vulkan device llama.cpp calls it (None: llama.cpp can't use this card).
    pub card: &'a Card,
    pub vulkan: Option<String>,
    /// The writer's own llama-server owns the port.
    pub external: bool,
    /// The ONNX models' size on disk (the grammar pipeline, or the speech model), and llama-server's model's size and context (0 when none).
    pub onnx_bytes: u64,
    pub llama_bytes: u64,
    pub llama_ctx: u32,
    /// GB the writer's other graphics card switches already put on this same card (`state::shared_gb`): what is left for this job is the card less this.
    pub shared_gb: f64,
}

fn uses_llama(job: &Job) -> bool {
    job.section == Section::Rewriter || (job.section == Section::Grammar && job.grammar.on_server())
}

/// Why this card is no choice for the job before anything runs: the model and its context don't fit its memory, or llama.cpp doesn't list it.
pub fn precheck(job: &Job) -> Option<GpuVerdict> {
    let llama = uses_llama(job);
    let parts = [(job.onnx_bytes, 0), (if llama { job.llama_bytes } else { 0 }, if llama { job.llama_ctx } else { 0 })];
    let has_gb = round1(job.card.usable_mb() as f64 / 1024.0);
    // Each model alone first (the refusal names the one that can't fit), then everything the switches put on this card together.
    for (bytes, ctx) in parts {
        if bytes > 0 && !fits(bytes, ctx, job.card.usable_mb()) {
            return Some(GpuVerdict::TooBig { needs_gb: round1(needs_gb(bytes, ctx)), has_gb });
        }
    }
    let total = job.shared_gb + parts.iter().filter(|(b, _)| *b > 0).map(|&(b, c)| needs_gb(b, c)).sum::<f64>();
    if total > job.card.usable_mb() as f64 / 1024.0 * 0.9 {
        return Some(GpuVerdict::TooBig { needs_gb: round1(total), has_gb });
    }
    (llama && job.vulkan.is_none()).then(|| GpuVerdict::Failed { why: "llama.cpp on this computer can't use this card.".into() })
}

/// One card in a dropdown: its name and memory (the card's identity), what it can use, and why it isn't a choice (None: it is).
#[derive(Serialize, Clone, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub name: String,
    pub memory_mb: u64,
    pub usable_mb: u64,
    pub refusal: Option<GpuVerdict>,
}

/// The dropdown's cards for a section: `job_for` builds the job of each card (its sizes and Vulkan match).
pub fn offers<'a>(cards: &'a [Card], job_for: impl Fn(&'a Card) -> Job<'a>) -> Vec<Offer> {
    cards.iter().map(|c| Offer { name: c.name.clone(), memory_mb: c.memory_mb, usable_mb: c.usable_mb(), refusal: precheck(&job_for(c)) }).collect()
}

/// Offers with a refusal for every card when DirectML isn't on this computer (`nitpicky_engine::directml_available`): the grammar and dictation models are
/// ONNX models, which only DirectML puts on a card. The rewriter's are llama-server's, on Vulkan.
pub fn refuse_without_directml(offers: Vec<Offer>, section: Section, available: bool) -> Vec<Offer> {
    if available || section == Section::Rewriter {
        return offers;
    }
    let why = "DirectML isn't on this computer (it comes with Windows 10 version 1903 or later), so the processor is used.";
    offers.into_iter().map(|o| Offer { refusal: o.refusal.or_else(|| Some(GpuVerdict::Failed { why: why.into() })), ..o }).collect()
}

/// Runs the check for `job`: too big, then the processor, then the card, then the comparison.
pub fn run_check(job: &Job, data: &Data, runner: &dyn Runner) -> GpuVerdict {
    let llama = uses_llama(job);
    if llama && job.external {
        return GpuVerdict::External;
    }
    if let Some(no) = precheck(job) {
        return no;
    }
    let index = Some(job.card.dxgi_index);
    let each = (job.section == Section::Grammar) as usize * data.sentences.len() + llama as usize * data.passages.len() + (job.section == Section::Dictation) as usize * CLIPS;
    runner.begin(2 * each as u32);
    let mut parts: Vec<GpuVerdict> = Vec::new();
    if job.section == Section::Grammar {
        parts.push(compare_suggestions(GRAMMAR_NEED, &data.sentences, |d| runner.grammar(job.grammar, d, &data.sentences), index));
    }
    // The 12B's llama-server part (about 20 s) is skipped when the ONNX part before it already failed.
    if llama && parts.iter().all(|p| matches!(p, GpuVerdict::Passed { .. })) {
        let vulkan = job.vulkan.as_deref().unwrap_or_default();
        let kind = if job.section == Section::Rewriter { Llama::Rewriter } else { Llama::Grammar };
        parts.push(compare_llama(kind, &data.passages, runner, vulkan));
    }
    if job.section == Section::Dictation {
        parts.push(compare_speech(runner, index));
    }
    combine(parts)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// The verdicts of a check's parts as one: the first that isn't a pass, else a pass with the times added (a sentence goes through each part).
fn combine(parts: Vec<GpuVerdict>) -> GpuVerdict {
    let mut total = (0.0, 0.0);
    for p in parts {
        match p {
            GpuVerdict::Passed { cpu_s, gpu_s, .. } => total = (total.0 + cpu_s, total.1 + gpu_s),
            other => return other,
        }
    }
    GpuVerdict::Passed { cpu_s: total.0, gpu_s: total.1, slower: total.1 > total.0 }
}

fn per_item(run: f64, n: usize) -> f64 {
    run / n.max(1) as f64
}

fn compare_suggestions(need: u32, items: &[String], run: impl Fn(Option<u32>) -> Result<Run<Vec<Suggestion>>, String>, card: Option<u32>) -> GpuVerdict {
    let cpu = match run(None) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why: format!("The processor's side of the check failed: {why}") },
    };
    let gpu = match run(card) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why },
    };
    verdict(count_same(&cpu.answers, &gpu.answers), items.len() as u32, same_suggestions(&cpu.answers, &gpu.answers, need), per_item(cpu.seconds, items.len()), per_item(gpu.seconds, items.len()))
}

fn compare_llama(kind: Llama, passages: &[String], runner: &dyn Runner, vulkan: &str) -> GpuVerdict {
    let cpu = match runner.llama(kind, None, passages) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why: format!("The processor's side of the check failed: {why}") },
    };
    let gpu = match runner.llama(kind, Some(vulkan), passages) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why },
    };
    let n = passages.len();
    let same = if cpu.answers.len() != n || gpu.answers.len() != n {
        0
    } else if kind == Llama::Rewriter {
        passages.iter().zip(cpu.answers.iter().zip(&gpu.answers)).filter(|(p, (c, g))| rewrites_agree(p, c, g)).count() as u32
    } else {
        // The 12B: the same suggestions, as the grammar models.
        let as_suggestions = |answers: &[String]| passages.iter().zip(answers).map(|(p, a)| suggestions(p, a)).collect::<Vec<_>>();
        count_same(&as_suggestions(&cpu.answers), &as_suggestions(&gpu.answers))
    };
    verdict(same, n as u32, same >= LLAMA_NEED, per_item(cpu.seconds, n), per_item(gpu.seconds, n))
}

/// The share of the longer rewrite's words the card's must share with the processor's (`rewrites_agree`).
const CLOSE: f64 = 0.7;

/// Whether the card's rewrite of `passage` agrees with the processor's. Word for word is too strict for a sampler on another device
/// (on Vulkan the card against itself gave 6 to 8 of 10): the same text, or one the app's rewrite gate finds nothing new in (nothing it
/// didn't find in the processor's) that shares most of the processor's words.
pub fn rewrites_agree(passage: &str, cpu: &str, gpu: &str) -> bool {
    if cpu.trim() == gpu.trim() {
        return true;
    }
    let had = rewrite_problems(passage, cpu);
    rewrite_problems(passage, gpu).iter().all(|p| had.contains(p)) && shared_words(cpu, gpu) >= CLOSE
}

/// The words `a` and `b` have in common (each counted as often as both have it, after `plain_words`), as a share of the longer one's.
fn shared_words(a: &str, b: &str) -> f64 {
    let (a, b) = (plain_words(a), plain_words(b));
    let mut left: Vec<&str> = a.split_whitespace().collect();
    let longer = left.len().max(b.split_whitespace().count()).max(1);
    let common = b.split_whitespace().filter(|w| left.iter().position(|x| x == w).map(|i| left.swap_remove(i)).is_some()).count();
    common as f64 / longer as f64
}

fn compare_speech(runner: &dyn Runner, card: Option<u32>) -> GpuVerdict {
    let cpu = match runner.speech(None) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why: format!("The processor's side of the check failed: {why}") },
    };
    let gpu = match runner.speech(card) {
        Ok(r) => r,
        Err(why) => return GpuVerdict::Failed { why },
    };
    let n = cpu.answers.len();
    verdict(count_same_text(&cpu.answers, &gpu.answers), n as u32, n == gpu.answers.len() && count_same_text(&cpu.answers, &gpu.answers) >= SPEECH_NEED, per_item(cpu.seconds, n), per_item(gpu.seconds, n))
}

fn verdict(same: u32, of: u32, passed: bool, cpu_s: f64, gpu_s: f64) -> GpuVerdict {
    if of == 0 {
        return GpuVerdict::Failed { why: "The check had nothing to run.".into() };
    }
    if passed {
        GpuVerdict::Passed { cpu_s, gpu_s, slower: gpu_s > cpu_s }
    } else {
        GpuVerdict::Different { same, of }
    }
}

/// The checks that passed, kept beside settings.json (`gpu-checks.json`): a key of section, model, card (name and memory), app version and driver
/// version maps to the pass, so a pass is not repeated until the app, the driver or the model changes. Only passes are kept.
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct GpuChecks(BTreeMap<String, GpuVerdict>);

const FILE: &str = "gpu-checks.json";

impl GpuChecks {
    pub fn load(dir: &Path) -> GpuChecks {
        std::fs::read_to_string(dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        // A result that can't be saved is just checked again next time.
        let _ = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(dir.join(FILE), serde_json::to_string_pretty(self).unwrap_or_default()));
    }

    pub fn key(section: Section, model: &str, card: &Card, app_version: &str) -> String {
        format!("{}|{model}|{}|{}|{app_version}|{}", section.name(), card.name, card.memory_mb, card.driver)
    }

    /// The saved pass for this section, model and card, if any.
    pub fn passed(&self, section: Section, model: &str, card: &Card, app_version: &str) -> Option<&GpuVerdict> {
        self.0.get(&GpuChecks::key(section, model, card, app_version)).filter(|v| matches!(v, GpuVerdict::Passed { .. }))
    }

    /// Keeps `verdict` if it is a pass.
    pub fn remember(&mut self, section: Section, model: &str, card: &Card, app_version: &str, verdict: &GpuVerdict) {
        if matches!(verdict, GpuVerdict::Passed { .. }) {
            self.0.insert(GpuChecks::key(section, model, card, app_version), verdict.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn sug(start: usize, end: usize, to: &str) -> Suggestion {
        Suggestion { start, end, replacement: to.into(), reason: "r".into(), kind: None, rule: None }
    }

    /// One answer per item: the item's own number as a suggestion, so a wrong answer is a different number.
    fn answers(n: usize, wrong: &[usize]) -> Vec<Vec<Suggestion>> {
        (0..n).map(|i| vec![sug(i, i + 1, if wrong.contains(&i) { "WRONG" } else { "ok" })]).collect()
    }

    fn arc() -> Card {
        Card { name: "Intel(R) Arc(TM) 140T GPU".into(), memory_mb: 128, shared_mb: 16000, dxgi_index: 0, driver: "32.0.101.6554".into() }
    }

    const GB_12B: u64 = 7_400_000_000;

    /// A runner whose card answers wrong on the items in `wrong` and takes `gpu_s` for the whole run (the processor `cpu_s`).
    struct Stand {
        wrong: Vec<usize>,
        cpu_s: f64,
        gpu_s: f64,
        fail_card: Option<String>,
        calls: RefCell<Vec<String>>,
        total: std::cell::Cell<u32>,
    }

    impl Stand {
        fn new(wrong: &[usize]) -> Stand {
            Stand { wrong: wrong.to_vec(), cpu_s: 2.0, gpu_s: 1.0, fail_card: None, calls: RefCell::default(), total: Default::default() }
        }
        fn run(&self, what: &str, card: bool, n: usize) -> Result<Run<Vec<Suggestion>>, String> {
            self.calls.borrow_mut().push(format!("{what} {}", if card { "card" } else { "cpu" }));
            if card {
                if let Some(why) = &self.fail_card {
                    return Err(why.clone());
                }
            }
            Ok(Run { answers: answers(n, if card { &self.wrong } else { &[] }), seconds: if card { self.gpu_s } else { self.cpu_s } })
        }
    }

    impl Runner for Stand {
        fn grammar(&self, _: GrammarModel, device: Option<u32>, s: &[String]) -> Result<Run<Vec<Suggestion>>, String> {
            self.run("grammar", device.is_some(), s.len())
        }
        fn llama(&self, _: Llama, device: Option<&str>, p: &[String]) -> Result<Run<String>, String> {
            let run = self.run("llama", device.is_some(), p.len())?;
            // The model's answer is its passage back; a wrong one is another text altogether.
            let answers = run.answers.iter().zip(p).map(|(a, p)| if a[0].replacement == "WRONG" { "Something else entirely.".to_string() } else { p.clone() }).collect();
            Ok(Run { answers, seconds: run.seconds })
        }
        fn begin(&self, total: u32) {
            self.total.set(total);
        }
        fn speech(&self, device: Option<u32>) -> Result<Run<String>, String> {
            self.calls.borrow_mut().push(format!("speech {}", if device.is_some() { "card" } else { "cpu" }));
            if let (Some(_), Some(why)) = (device, &self.fail_card) {
                return Err(why.clone());
            }
            let texts = (0..10).map(|i| match (device.is_some(), self.wrong.contains(&i)) {
                (true, true) => "something else".to_string(),
                (true, false) => format!("clip {i} said plainly"),
                (false, _) => format!("Clip {i}, said plainly."),
            });
            Ok(Run { answers: texts.collect(), seconds: if device.is_some() { self.gpu_s } else { self.cpu_s } })
        }
    }

    fn job(section: Section, grammar: GrammarModel, card: &Card) -> Job<'_> {
        Job { section, grammar, card, vulkan: Some("Vulkan0".into()), external: false, onnx_bytes: 310_000_000, llama_bytes: GB_12B, llama_ctx: 4096, shared_gb: 0.0 }
    }

    fn the_data() -> Data {
        data()
    }

    #[test]
    fn the_shipped_lists_are_20_sentences_and_10_passages() {
        let d = the_data();
        assert_eq!((d.sentences.len(), d.passages.len()), (20, 10));
        assert!(d.sentences.iter().chain(&d.passages).all(|s| s.split_whitespace().count() >= 5 && !s.trim().is_empty()));
    }

    /// A card that loads but answers garbage must be refused even when it is the only adapter, and the switch must end off.
    /// (The setting staying off is the app's half: state.rs `a_card_that_answers_wrong_is_refused_and_the_switch_ends_off`.)
    #[test]
    fn a_card_that_answers_wrong_is_refused() {
        let wrong = Stand::new(&[1, 4, 7, 10, 13]);
        let v = run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &the_data(), &wrong);
        assert_eq!(v, GpuVerdict::Different { same: 15, of: 20 });
        assert_eq!(*wrong.calls.borrow(), ["grammar cpu", "grammar card"]);
    }

    #[test]
    fn nineteen_of_twenty_passes_and_eighteen_does_not() {
        let d = the_data();
        let one = run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &d, &Stand::new(&[3]));
        assert!(matches!(one, GpuVerdict::Passed { .. }), "{one:?}");
        let two = run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &d, &Stand::new(&[3, 9]));
        assert_eq!(two, GpuVerdict::Different { same: 18, of: 20 });
        // The same rule as a function, on a stand-in list.
        assert!(same_suggestions(&answers(20, &[]), &answers(20, &[0]), 19) && !same_suggestions(&answers(20, &[]), &answers(20, &[0, 1]), 19));
        assert!(!same_suggestions(&answers(20, &[]), &answers(19, &[]), 19), "a different length is no match");
    }

    /// On Vulkan the card against itself gave 6, 7 and 8 of 10
    /// identical rewrites. A rewrite agrees when it is identical, or when the app's own rewrite gate finds nothing in it that it didn't
    /// find in the processor's and it shares most of its words.
    #[test]
    fn a_card_rewrite_agrees_when_it_is_as_good_and_close_not_only_when_identical() {
        let p = "The meeting was moved to Friday because the room was not free on Thursday.";
        let cpu = "We moved the meeting to Friday because the room was not free on Thursday.";
        assert!(rewrites_agree(p, cpu, cpu));
        // A word or two differs and the gate finds nothing new: it agrees.
        assert!(rewrites_agree(p, cpu, "We moved the meeting to Friday since the room was not free on Thursday."));
        // Close, but the "not" is gone: the gate refuses it where it passed the processor's.
        assert!(!rewrites_agree(p, cpu, "We moved the meeting to Friday because the room was free on Thursday."));
        // Passes the gate, but in other words altogether: not the processor's rewrite.
        assert!(!rewrites_agree(p, cpu, "Since nobody could book a space on Thursday, Friday became the day."));
        // A problem the processor's rewrite has too (barely changed) is no reason to refuse the card.
        assert!(rewrites_agree(p, p, "The meeting was moved to Friday because the room was not free on Thursday!"));
    }

    /// The check says up front how many items it will run (each on
    /// the processor and on the card), so the popup can count them off.
    #[test]
    fn the_check_says_how_many_items_it_runs() {
        let (card, d) = (arc(), the_data());
        let total = |j: &Job| {
            let stand = Stand::new(&[]);
            run_check(j, &d, &stand);
            stand.total.get()
        };
        assert_eq!(total(&job(Section::Grammar, GrammarModel::Standard, &card)), 40);
        assert_eq!(total(&job(Section::Grammar, GrammarModel::TwelveB, &card)), 60);
        let rewriter = Job { llama_bytes: 2_000_000_000, llama_ctx: 8192, ..job(Section::Rewriter, GrammarModel::Standard, &card) };
        assert_eq!(total(&rewriter), 20);
        assert_eq!(total(&job(Section::Dictation, GrammarModel::Standard, &card)), 20);
        // Refused before anything runs: nothing to count.
        assert_eq!(total(&Job { external: true, ..rewriter }), 0);
    }

    #[test]
    fn nine_of_ten_passes_and_eight_does_not() {
        let d = the_data();
        let card = arc();
        let mut j = job(Section::Rewriter, GrammarModel::Standard, &card);
        j.llama_bytes = 2_000_000_000;
        j.llama_ctx = 8192;
        assert!(matches!(run_check(&j, &d, &Stand::new(&[2])), GpuVerdict::Passed { .. }));
        assert_eq!(run_check(&j, &d, &Stand::new(&[2, 5])), GpuVerdict::Different { same: 8, of: 10 });
        // Speech: 9 of 10 clips, compared after lowercasing and without punctuation.
        let card = arc();
        let speech = job(Section::Dictation, GrammarModel::Standard, &card);
        assert!(matches!(run_check(&speech, &d, &Stand::new(&[6])), GpuVerdict::Passed { .. }), "punctuation and capitals don't count");
        assert_eq!(run_check(&speech, &d, &Stand::new(&[1, 6])), GpuVerdict::Different { same: 8, of: 10 });
    }

    /// 9 of the 10 clips giving the same words on the card as on the processor (lowercase, no punctuation) passes; 8 does not.
    #[test]
    fn dictation_gpu_check_passes_9_of_10() {
        let card = arc();
        let speech = job(Section::Dictation, GrammarModel::Standard, &card);
        let stand = Stand::new(&[4]);
        assert!(matches!(run_check(&speech, &the_data(), &stand), GpuVerdict::Passed { slower: false, .. }));
        assert_eq!(*stand.calls.borrow(), ["speech cpu", "speech card"], "the processor's words first, then the card's");
    }

    #[test]
    fn dictation_gpu_check_fails_on_8() {
        let card = arc();
        let speech = job(Section::Dictation, GrammarModel::Standard, &card);
        assert_eq!(run_check(&speech, &the_data(), &Stand::new(&[0, 9])), GpuVerdict::Different { same: 8, of: 10 });
        // A card that cannot run the speech model at all is the card's failure, never a quiet pass.
        let mut broken = Stand::new(&[]);
        broken.fail_card = Some("DirectML: out of memory".into());
        assert!(matches!(run_check(&speech, &the_data(), &broken), GpuVerdict::Failed { .. }));
    }

    /// The 12B on a card too small to hold it is not offered; Light on the same card is.
    #[test]
    fn a_card_too_small_for_the_model_is_not_offered() {
        let small = Card { name: "Small".into(), memory_mb: 6144, dxgi_index: 0, ..Card::default() };
        let d = the_data();
        let stand = Stand::new(&[]);
        match run_check(&job(Section::Grammar, GrammarModel::TwelveB, &small), &d, &stand) {
            GpuVerdict::TooBig { needs_gb, has_gb } => assert_eq!((needs_gb, has_gb), (8.1, 6.0)),
            other => panic!("{other:?}"),
        }
        assert!(stand.calls.borrow().is_empty(), "nothing is run on a card the model can't fit");
        let light = Job { onnx_bytes: 310_000_000, ..job(Section::Grammar, GrammarModel::Light, &small) };
        assert!(matches!(run_check(&light, &d, &Stand::new(&[])), GpuVerdict::Passed { .. }));
        assert!(fits(310_000_000, 0, 6144) && !fits(GB_12B, 4096, 6144) && fits(GB_12B, 4096, 16128));
        // 8.1 GB with the 90% allowance: a card with 8 GB can't hold the 12B, one with 9.5 can.
        assert!(!fits(GB_12B, 4096, 8192) && fits(GB_12B, 4096, 9500));
    }

    /// The Arc test's card: an integrated one counts the memory it shares (128 MB of its own is not "no room").
    #[test]
    fn an_integrated_card_is_judged_by_its_shared_memory() {
        let d = the_data();
        assert!(matches!(run_check(&job(Section::Grammar, GrammarModel::TwelveB, &arc()), &d, &Stand::new(&[])), GpuVerdict::Passed { .. }));
    }

    #[test]
    fn a_slower_card_passes_and_says_so() {
        let mut slow = Stand::new(&[]);
        (slow.cpu_s, slow.gpu_s) = (1.4, 2.4);
        match run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &the_data(), &slow) {
            GpuVerdict::Passed { cpu_s, gpu_s, slower } => {
                assert!(slower);
                assert!((cpu_s - 0.07).abs() < 1e-9 && (gpu_s - 0.12).abs() < 1e-9, "per sentence: {cpu_s} {gpu_s}");
            }
            other => panic!("{other:?}"),
        }
        let fast = run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &the_data(), &Stand::new(&[]));
        assert!(matches!(fast, GpuVerdict::Passed { slower: false, .. }));
    }

    #[test]
    fn external_mode_refuses_the_llama_servers_models_only() {
        let d = the_data();
        let card = arc();
        let mut j = job(Section::Rewriter, GrammarModel::Standard, &card);
        j.external = true;
        assert_eq!(run_check(&j, &d, &Stand::new(&[])), GpuVerdict::External);
        j.section = Section::Grammar;
        j.grammar = GrammarModel::TwelveB;
        assert_eq!(run_check(&j, &d, &Stand::new(&[])), GpuVerdict::External);
        // Standard's ONNX models don't depend on llama-server.
        j.grammar = GrammarModel::Standard;
        assert!(matches!(run_check(&j, &d, &Stand::new(&[])), GpuVerdict::Passed { .. }));
    }

    #[test]
    fn a_card_llama_cpp_cannot_use_is_failed_not_run() {
        let card = arc();
        let mut j = job(Section::Rewriter, GrammarModel::Standard, &card);
        j.vulkan = None;
        let stand = Stand::new(&[]);
        assert_eq!(run_check(&j, &the_data(), &stand), GpuVerdict::Failed { why: "llama.cpp on this computer can't use this card.".into() });
        assert!(stand.calls.borrow().is_empty());
    }

    #[test]
    fn a_card_that_will_not_load_is_a_failure_with_its_reason() {
        let mut broken = Stand::new(&[]);
        broken.fail_card = Some("DirectML: the device was removed".into());
        assert_eq!(run_check(&job(Section::Grammar, GrammarModel::Standard, &arc()), &the_data(), &broken), GpuVerdict::Failed { why: "DirectML: the device was removed".into() });
    }

    /// The 12B's check has two parts (Standard's ONNX models and llama-server's 12B): both must pass, and the times add.
    #[test]
    fn the_12b_needs_both_its_parts_to_pass() {
        let d = the_data();
        let both = Stand::new(&[]);
        match run_check(&job(Section::Grammar, GrammarModel::TwelveB, &arc()), &d, &both) {
            GpuVerdict::Passed { cpu_s, gpu_s, .. } => assert!((cpu_s - (0.1 + 0.2)).abs() < 1e-9 && (gpu_s - (0.05 + 0.1)).abs() < 1e-9, "{cpu_s} {gpu_s}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(*both.calls.borrow(), ["grammar cpu", "grammar card", "llama cpu", "llama card"]);
    }

    /// What a saved switch comes to now, so the popup shows what is true (off, in use, needs a check, card gone, couldn't load).
    #[test]
    fn a_saved_switch_is_in_use_only_with_its_card_there_and_a_current_pass() {
        use crate::settings::{CardId, GpuChoice};
        let card = arc();
        let on = GpuChoice { on: true, card: Some(CardId { name: card.name.clone(), memory_mb: card.memory_mb }) };
        let pass = GpuVerdict::Passed { cpu_s: 1.0, gpu_s: 0.5, slower: false };
        let mut checks = GpuChecks::default();
        let state = |choice: &GpuChoice, cards: &[Card], checks: &GpuChecks, why: Option<&str>| section_state(choice, Section::Grammar, "standard", cards, checks, "1.0", why.map(String::from));
        assert_eq!(state(&GpuChoice::default(), &[card.clone()], &checks, None), GpuState::Off);
        assert_eq!(state(&on, &[card.clone()], &checks, None), GpuState::NeedsCheck, "on, the card is there, no pass for it");
        checks.remember(Section::Grammar, "standard", &card, "1.0", &pass);
        assert_eq!(state(&on, &[card.clone()], &checks, None), GpuState::InUse { verdict: pass.clone() });
        assert_eq!(state(&on, &[], &checks, None), GpuState::CardGone, "the saved card isn't in the computer");
        let newer = Card { driver: "32.0.101.9999".into(), ..card.clone() };
        assert_eq!(state(&on, &[newer], &checks, None), GpuState::NeedsCheck, "a new driver wants a new check");
        assert_eq!(state(&on, &[card.clone()], &checks, Some("couldn't load")), GpuState::FellBack { why: "couldn't load".into() });
        let v = serde_json::to_value(GpuState::InUse { verdict: pass }).unwrap();
        assert_eq!((v["kind"].as_str(), v["verdict"]["kind"].as_str()), (Some("inUse"), Some("passed")));
    }

    /// A fallback note belongs to a section and is cleared with None.
    #[test]
    fn a_fallback_note_is_kept_per_section_until_cleared() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        set_note(Section::Rewriter, Some("Your graphics card couldn't load it, so the processor is used.".into()));
        assert_eq!(note(Section::Rewriter).as_deref(), Some("Your graphics card couldn't load it, so the processor is used."));
        assert_eq!(note(Section::Grammar), None);
        set_note(Section::Rewriter, None);
        assert_eq!(note(Section::Rewriter), None);
    }

    /// With no DirectML.dll on this computer no card is offered for the sections that run ONNX models on it (grammar, dictation), whatever the
    /// card; the rewriter (llama-server's Vulkan) is not DirectML's business.
    #[test]
    fn no_card_is_offered_for_onnx_models_without_directml() {
        let cards = [arc()];
        let offered = |section: Section, available: bool| {
            let offers = offers(&cards, |c| job(section, GrammarModel::Standard, c));
            refuse_without_directml(offers, section, available).iter().map(|o| o.refusal.clone()).collect::<Vec<_>>()
        };
        assert_eq!(offered(Section::Grammar, true), [None]);
        for section in [Section::Grammar, Section::Dictation] {
            match &offered(section, false)[0] {
                Some(GpuVerdict::Failed { why }) => assert!(why.contains("DirectML"), "{why}"),
                other => panic!("{section:?}: {other:?}"),
            }
        }
        assert_eq!(offered(Section::Rewriter, false), [None]);
    }

    /// When the 12B's ONNX part has already failed the whole check is failed, so the 12B's own part (about 20 s of llama-server) isn't run.
    #[test]
    fn the_12b_part_is_skipped_when_the_onnx_part_already_failed() {
        let bad = Stand::new(&[0, 1, 2]);
        let v = run_check(&job(Section::Grammar, GrammarModel::TwelveB, &arc()), &the_data(), &bad);
        assert_eq!(v, GpuVerdict::Different { same: 17, of: 20 });
        assert_eq!(*bad.calls.borrow(), ["grammar cpu", "grammar card"]);
    }

    /// A check busy flag, one at a time, released on drop.
    /// Each model fits the card alone, but the switches that share a card add up: the 12B (8.1 GB) and a rewriter
    /// that already sit on a card leave no room for the speech model, and the sum is what the refusal says.
    #[test]
    fn what_the_other_switches_put_on_the_same_card_counts_too() {
        let card = arc(); // 15.75 GB, 90% of it usable
        let alone = job(Section::Grammar, GrammarModel::TwelveB, &card);
        assert_eq!(precheck(&alone), None, "alone it fits");
        let shared = Job { shared_gb: 6.5, ..job(Section::Grammar, GrammarModel::TwelveB, &card) };
        match precheck(&shared) {
            Some(GpuVerdict::TooBig { needs_gb, has_gb }) => assert!(needs_gb > 14.5 && has_gb == 15.8, "{needs_gb} {has_gb}"),
            other => panic!("{other:?}"),
        }
        let stand = Stand::new(&[]);
        assert!(matches!(run_check(&shared, &the_data(), &stand), GpuVerdict::TooBig { .. }));
        assert!(stand.calls.borrow().is_empty(), "nothing is run on a card the sum doesn't fit");
        // A job's own models count together too (the grammar pipeline and the 12B are on one card).
        let two = Job { onnx_bytes: 7_500_000_000, llama_bytes: 7_500_000_000, ..job(Section::Grammar, GrammarModel::TwelveB, &card) };
        assert!(matches!(precheck(&two), Some(GpuVerdict::TooBig { .. })));
        let sizes = offers(&[arc()], |c| Job { shared_gb: 6.5, ..job(Section::Grammar, GrammarModel::TwelveB, c) });
        assert!(matches!(sizes[0].refusal, Some(GpuVerdict::TooBig { .. })), "the dropdown says so too");
    }

    /// The dropdown: each card with why it isn't a choice. The 12B is too big for a 6 GB card, which is still offered for Light.
    #[test]
    fn the_dropdown_marks_the_cards_a_model_does_not_fit() {
        let small = Card { name: "Small".into(), memory_mb: 6144, dxgi_index: 1, ..Card::default() };
        let cards = [arc(), small];
        let twelve = offers(&cards, |c| Job { vulkan: Some("Vulkan0".into()), ..job(Section::Grammar, GrammarModel::TwelveB, c) });
        assert_eq!(twelve[0].refusal, None);
        assert!(matches!(twelve[1].refusal, Some(GpuVerdict::TooBig { .. })), "{:?}", twelve[1]);
        assert_eq!((twelve[0].usable_mb, twelve[0].memory_mb, twelve[0].name.as_str()), (16128, 128, "Intel(R) Arc(TM) 140T GPU"));
        let light = offers(&cards, |c| job(Section::Grammar, GrammarModel::Light, c));
        assert_eq!((&light[0].refusal, &light[1].refusal), (&None, &None));
        // llama.cpp doesn't list the card: no choice for the rewriter, a choice for Light.
        let unlisted = offers(&cards, |c| Job { vulkan: None, ..job(Section::Rewriter, GrammarModel::Light, c) });
        assert!(matches!(&unlisted[0].refusal, Some(GpuVerdict::Failed { .. })), "{:?}", unlisted[0]);
    }

    #[test]
    fn checks_pause_while_it_runs() {
        let _one = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        assert!(!checking());
        let first = Busy::start().expect("the first check starts");
        assert!(checking(), "the checks see it and wait");
        assert!(Busy::start().is_none(), "one check at a time");
        drop(first);
        assert!(!checking());
    }

    #[test]
    fn a_saved_pass_skips_the_check_until_the_driver_changes() {
        let dir = std::env::temp_dir().join(format!("nitpicky-gpu-checks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pass = GpuVerdict::Passed { cpu_s: 0.1, gpu_s: 0.05, slower: false };
        let mut saved = GpuChecks::default();
        saved.remember(Section::Grammar, "standard", &arc(), "0.1.0", &pass);
        saved.remember(Section::Grammar, "light", &arc(), "0.1.0", &GpuVerdict::Different { same: 3, of: 20 });
        saved.save(&dir);
        let again = GpuChecks::load(&dir);
        assert_eq!(again, saved);
        assert_eq!(again.passed(Section::Grammar, "standard", &arc(), "0.1.0"), Some(&pass));
        assert_eq!(again.passed(Section::Grammar, "light", &arc(), "0.1.0"), None, "only a pass is kept");
        let newer_driver = Card { driver: "32.0.101.9999".into(), ..arc() };
        assert_eq!(again.passed(Section::Grammar, "standard", &newer_driver, "0.1.0"), None, "a new driver is checked again");
        assert_eq!(again.passed(Section::Grammar, "standard", &arc(), "0.2.0"), None, "a new app version too");
        assert_eq!(again.passed(Section::Grammar, "thorough", &arc(), "0.1.0"), None, "another model");
        assert_eq!(again.passed(Section::Rewriter, "standard", &arc(), "0.1.0"), None, "another section");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(GpuChecks::load(&dir), GpuChecks::default(), "no file is no passes");
    }

    #[test]
    fn the_verdict_reaches_the_popup_by_name() {
        let v = serde_json::to_value(GpuVerdict::Passed { cpu_s: 0.07, gpu_s: 0.12, slower: true }).unwrap();
        assert_eq!(v, serde_json::json!({"kind": "passed", "cpuS": 0.07, "gpuS": 0.12, "slower": true}));
        assert_eq!(serde_json::to_value(GpuVerdict::TooBig { needs_gb: 8.1, has_gb: 6.0 }).unwrap(), serde_json::json!({"kind": "tooBig", "needsGb": 8.1, "hasGb": 6.0}));
        assert_eq!(serde_json::to_value(GpuVerdict::External).unwrap(), serde_json::json!({"kind": "external"}));
        assert_eq!(serde_json::to_value(GpuVerdict::Different { same: 15, of: 20 }).unwrap(), serde_json::json!({"kind": "different", "same": 15, "of": 20}));
        assert_eq!(serde_json::to_value(GpuVerdict::Failed { why: "x".into() }).unwrap(), serde_json::json!({"kind": "failed", "why": "x"}));
    }
}
