//! The app's settings file: `%APPDATA%\nitpicky\settings.json`.

use nitpicky_engine::memory::{clean_dialect, clean_ignored, clean_words};
use nitpicky_engine::{Ignored, Memory, RuleSet};
use nitpicky_win::policy::{box_id, BoxId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Settings files that couldn't be loaded or moved aside (another program may hold a good file): never saved over. Its lock
/// also makes saves one at a time.
static KEEP: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn keep() -> MutexGuard<'static, Vec<PathBuf>> {
    KEEP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The extension's default Read aloud voice (model-catalog.js DEFAULT_VOICE).
pub const DEFAULT_VOICE: &str = "alba";

/// The extension's reading speed slider (Tools.svelte: min 0.7, max 1.5).
pub const SPEEDS: (f64, f64) = (0.7, 1.5);

/// The extension's voices (model-catalog.js VOICES; a test keeps them equal). The id is passed to the voice page, so nothing else goes.
pub const VOICES: [&str; 9] = ["alba", "anna", "eponine", "fantine", "paul", "vera", "bill_boerst", "george", "jane"];
pub fn is_voice(id: &str) -> bool {
    VOICES.contains(&id)
}

/// The grammar model the checks use: one choice.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub enum GrammarModel {
    #[serde(rename = "light")]
    Light,
    #[default]
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "thorough")]
    Thorough,
    /// Standard first, then the 12B's answer (through the model server).
    #[serde(rename = "12b")]
    TwelveB,
    /// Standard first, then the writer's own GGUF file (`Settings::own_grammar`), through the model server.
    #[serde(rename = "own")]
    Own,
    /// gotutiyan's DeBERTa-large in Thorough's place: not ours, and listed only once its file is there.
    #[serde(rename = "deberta-large")]
    DebertaLarge,
}

impl GrammarModel {
    /// Ours. DeBERTa-large and a person's own are listed beside them once they are there (`Settings::grammar_models`).
    pub const ALL: [GrammarModel; 4] = [GrammarModel::Light, GrammarModel::Standard, GrammarModel::Thorough, GrammarModel::TwelveB];

    /// The id the apps and the feedback server know it by (the serde names).
    pub fn id(self) -> &'static str {
        match self {
            GrammarModel::Light => "light",
            GrammarModel::Standard => "standard",
            GrammarModel::Thorough => "thorough",
            GrammarModel::TwelveB => "12b",
            GrammarModel::Own => "own",
            GrammarModel::DebertaLarge => "deberta-large",
        }
    }

    /// Whether llama-server runs it, after a quick check of ours: the 12B and a person's own.
    pub fn on_server(self) -> bool {
        matches!(self, GrammarModel::TwelveB | GrammarModel::Own)
    }

    /// Whether a large model of its own makes the edits, with Standard's other parts around it.
    pub fn on_large(self) -> bool {
        matches!(self, GrammarModel::Thorough | GrammarModel::DebertaLarge)
    }

    /// Made by the project: only these models' fixes may be shared.
    pub fn made_here(self) -> bool {
        !matches!(self, GrammarModel::Own | GrammarModel::DebertaLarge)
    }

    /// The model of ours that checks first: Standard for the two on the server.
    pub fn quick(self) -> GrammarModel {
        if self.on_server() { GrammarModel::Standard } else { self }
    }

    /// The model the extension's sentence route runs when this one is the desktop's: the 12B's quick check is Standard's.
    pub fn quick_id(self) -> &'static str {
        self.quick().id()
    }

    pub fn name(self) -> &'static str {
        match self {
            GrammarModel::Light => "Light",
            GrammarModel::Standard => "Standard",
            GrammarModel::Thorough => "Thorough",
            GrammarModel::TwelveB => "The 12B",
            GrammarModel::Own => "Your own model",
            GrammarModel::DebertaLarge => "DeBERTa-large",
        }
    }
}

/// The Theme setting, with the extension's three choices and its default (popup > Appearance): "Match the app" (the extension's "Match the
/// site"; the extension's value is "site"), "Light" and "Dark". The app windows follow the background behind the followed field in
/// Match mode (theme.rs).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    #[serde(rename = "match")]
    Match,
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
}

/// Dictation: how much of the clean-up the spoken text gets. "b" (the default) drops fillers and applies simple self-corrections, "a" keeps the words exactly
/// as the model heard them.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CleanLevel {
    #[serde(rename = "a")]
    A,
    #[default]
    #[serde(rename = "b")]
    B,
}

/// Dictation: hold the shortcut while speaking (the default), or press it to start and again to stop.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Trigger {
    #[default]
    #[serde(rename = "hold")]
    Hold,
    #[serde(rename = "toggle")]
    Toggle,
}

/// Dictation: where the words show while speaking. "bar": in the floating bar, and typed on release (the default); "type": settled words are typed
/// into the app as they come, and replaced on release by the cleaned text.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LiveWords {
    #[default]
    #[serde(rename = "bar")]
    Bar,
    #[serde(rename = "type")]
    Type,
}

/// Dictation: "Lay out emails". "auto" (the default): only in a mail app (nitpicky_win::dictate::is_mail_app); "always"; "off".
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EmailLayout {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "always")]
    Always,
    #[serde(rename = "off")]
    Off,
}

/// Dictation: what happens to grammar mistakes in the words. "auto" (the default): the clean-up fixes them; "suggest": they go in as said and the ordinary
/// check underlines them.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fixes {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "suggest")]
    Suggest,
}

impl CleanLevel {
    /// Whether the clean-up fixes grammar itself.
    pub fn fixes_grammar(self, fixes: Fixes) -> bool {
        !(self == CleanLevel::B && fixes == Fixes::Suggest)
    }
}

/// The Dictation section. Off until the writer turns it on: the microphone is used only then. A value the file has wrong is the default
/// one (`parse`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct Dictation {
    pub on: bool,
    pub level: CleanLevel,
    /// The catalog's id of the speech model; "" is the catalog's balanced desktop one (the bake-off's picks are not in yet).
    pub model: String,
    /// "default", or an input device's name.
    pub mic: String,
    pub mode: Trigger,
    pub shortcut: String,
    pub live: LiveWords,
    pub layout: EmailLayout,
    pub fixes: Fixes,
}

impl Default for Dictation {
    fn default() -> Dictation {
        Dictation { on: false, level: CleanLevel::B, model: String::new(), mic: "default".into(), mode: Trigger::Hold, shortcut: "Ctrl+Shift+Space".into(), live: LiveWords::Bar, layout: EmailLayout::Auto, fixes: Fixes::Auto }
    }
}

/// A graphics card as the settings keep it: its name and dedicated video memory in MB, not its place in the adapter list (that changes
/// with a driver or a monitor), so a saved card is found again by `machine::resolve_card`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct CardId {
    pub name: String,
    #[serde(rename = "memoryMb")]
    pub memory_mb: u64,
}

/// One "Use graphics card" switch (grammar, rewriter, dictation): off by default; `on` is saved true only after the check passed.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct GpuChoice {
    pub on: bool,
    pub card: Option<CardId>,
}

/// A model of the person's own, for one job: a GGUF file they chose, or one Nitpicky downloaded for them.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct OwnModel {
    pub path: PathBuf,
    pub name: String,
    /// "" when it isn't known (a chosen file).
    #[serde(default)]
    pub license: String,
    /// Nitpicky downloaded it, so removing it deletes the file; a chosen file is only forgotten.
    #[serde(default)]
    pub downloaded: bool,
}

/// Every field has a default: a file missing some (or with extra ones) still loads.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub paused: bool,
    /// Independent of the temporary tray pause. Before setup by use both were always available.
    #[serde(rename = "checkWriting")]
    pub check_writing: bool,
    #[serde(rename = "rewriteEnabled")]
    pub rewrite_enabled: bool,
    /// Exe names never checked, on top of the built-in list (the apps turned off).
    pub never: Vec<String>,
    /// "Check new apps by default" (on). Off: only the apps in `apps_on` are checked.
    pub check_new_apps: bool,
    /// Exe names turned on (lowercase); they matter when new apps aren't checked by default.
    pub apps_on: Vec<String>,
    /// Single text boxes turned off with "Never check this box" (app plus AutomationId, else class plus name). Cleaned on
    /// load and save (`clean_memory`): an identity that isn't one, and repeats, are dropped.
    pub boxes: Vec<BoxId>,
    pub check_shortcut: String,
    pub pause_shortcut: String,
    /// Accepts the fix at the caret (the open card's, else the next one), the same default and spelling as the extension's `acceptKey`.
    /// Registered only while a checked field has focus (shortcut.rs `Armed`).
    pub accept_shortcut: String,
    /// Holds each grammar model's folder (models.rs).
    pub grammar_dir: PathBuf,
    pub model_dir: PathBuf,
    /// None: llama-server from PATH.
    pub llama_server: Option<PathBuf>,
    pub grammar_model: GrammarModel,
    /// Match the app (the default), Light or Dark: the look of the pill, the cards and the panel (theme.rs). A file from before it, or
    /// one that names a theme there isn't, matches the app.
    pub theme: Theme,
    /// "2b" (the default), "4b" (best quality, slower) or "own" (`own_rewriter`). The 1.7B was dropped: a saved "1.7b" is the 2B.
    pub rewriter: String,
    /// Fast rewrites: one try and one retry. Off (the default): four versions at once and the best shown (best of 4,
    /// 80.0% usable against 72.8% with one retry, about twice as slow). Replaces the old opt-in `thorough_rewrites`, whose saved `false` was only
    /// the old default, so it is ignored.
    pub fast_rewrites: bool,
    /// The writer picked `rewriter` in Settings (rather than it being the default): an old file's "1.7b" without this is the old default.
    pub rewriter_chosen: bool,
    /// Rule toggles: `{rule id: on}` for the rules the writer changed from rules.json's default (nothing else is kept: `clean_rules`).
    pub rules: BTreeMap<String, bool>,
    /// What the writer told the app (the extension keeps the same three in chrome.storage): their dictionary (lowercase words never
    /// flagged or changed), the suggestions they dismissed (kept until the words around them change) and their dialect ("us" by default).
    /// Cleaned on load and on save (`clean_memory`); the checks read them with the rules (`rule_set`).
    pub dictionary: Vec<String>,
    pub ignored: Vec<Ignored>,
    pub dialect: String,
    /// The dialect has been set (by the system language's default or by the writer); one that has not is given the language's at startup
    /// (`apply_locale_default`), and `dialect_note` is then true until the settings or setup window has said so once.
    pub dialect_set: bool,
    pub dialect_note: bool,
    /// The selection row's opt-in extras, with the extension's names and defaults (all off). The buttons show only when their setting
    /// is on; their code is elsewhere (Find sources, Read aloud).
    pub citations: bool,
    /// camelCase like the extension's key; older files said `read_aloud`.
    #[serde(rename = "readAloud", alias = "read_aloud")]
    pub read_aloud: bool,
    /// Double-click a word for its card (sends that word to Wiktionary): off until the writer turns it on.
    #[serde(rename = "wordLookup")]
    pub word_lookup: bool,
    /// Always show the word and character count: the pill shows it after its suggestion count, as the extension's pill does (its `alwaysWordCount`).
    #[serde(rename = "alwaysWordCount")]
    pub always_word_count: bool,
    /// The Read aloud voice, one of `VOICES` (the extension's `voice`).
    pub voice: String,
    /// The Read aloud speed (the extension's `voiceSpeed`: a slider from `SPEEDS.0` to `SPEEDS.1`, 1 by default).
    #[serde(rename = "voiceSpeed")]
    pub voice_speed: f64,
    /// Opt-in sharing, "Share suggestions to help improve Nitpicky" (the extension's `shareFeedback`): off until the writer turns it on. When on, each suggestion
    /// accepted or dismissed is sent, masked, to the project's feedback server (feedback.rs, ui/feedback.ts).
    #[serde(rename = "shareFeedback")]
    pub share_feedback: bool,
    /// "Tell me when a new version is out": the popup asks GitHub for the newest version number, at most once a day (extension/lib/update.ts).
    #[serde(rename = "updateCheck")]
    pub update_check: bool,
    /// The Dictation section: speak, and the words are typed where the writer is.
    pub dictation: Dictation,
    /// "Use graphics card" in Settings > Model (the grammar model; for the 12B also llama-server on Vulkan), Tools > Rewriter (the rewriters,
    /// through llama-server) and Settings > Dictation (the speech model). Off by default; on only after the check passed (gpu_check.rs).
    #[serde(rename = "grammarGpu")]
    pub grammar_gpu: GpuChoice,
    #[serde(rename = "rewriterGpu")]
    pub rewriter_gpu: GpuChoice,
    #[serde(rename = "dictationGpu")]
    pub dictation_gpu: GpuChoice,
    /// The writer's own models. Kept while ours are chosen, so going back needs no new download.
    #[serde(rename = "ownRewriter")]
    pub own_rewriter: Option<OwnModel>,
    #[serde(rename = "ownGrammar")]
    pub own_grammar: Option<OwnModel>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            paused: false,
            check_writing: true,
            rewrite_enabled: true,
            never: vec![],
            check_new_apps: true,
            apps_on: vec![],
            boxes: vec![],
            check_shortcut: "Ctrl+Alt+Enter".into(),
            pause_shortcut: "Ctrl+Shift+Alt+Enter".into(),
            accept_shortcut: "Alt+Enter".into(),
            grammar_dir: local_dir().join("grammar"),
            model_dir: local_dir().join("models"),
            llama_server: None,
            grammar_model: GrammarModel::Standard,
            theme: Theme::Match,
            rewriter: "2b".into(),
            fast_rewrites: false,
            rewriter_chosen: false,
            rules: BTreeMap::new(),
            dictionary: vec![],
            ignored: vec![],
            dialect: "us".into(),
            dialect_set: false,
            dialect_note: false,
            citations: false,
            read_aloud: false,
            word_lookup: false,
            always_word_count: false,
            voice: DEFAULT_VOICE.into(),
            voice_speed: 1.0,
            share_feedback: false,
            update_check: true,
            dictation: Dictation::default(),
            grammar_gpu: GpuChoice::default(),
            rewriter_gpu: GpuChoice::default(),
            dictation_gpu: GpuChoice::default(),
            own_rewriter: None,
            own_grammar: None,
        }
    }
}

/// `rules` without an id rules.json lacks (a rule removed or renamed since) and without an override equal to the default.
pub fn clean_rules(rules: &BTreeMap<String, bool>) -> BTreeMap<String, bool> {
    RuleSet::new(rules.iter().map(|(id, on)| (id.as_str(), *on))).overrides().clone()
}

/// `s`'s dictionary, dismissals and dialect in the form the checks read: one word each, lowercase, no repeats; only entries with a real key; a known dialect.
pub fn clean_memory(s: &mut Settings) {
    s.dictionary = clean_words(&s.dictionary);
    s.ignored = clean_ignored(std::mem::take(&mut s.ignored));
    s.dialect = clean_dialect(&s.dialect);
    let mut boxes: Vec<BoxId> = vec![];
    for b in std::mem::take(&mut s.boxes) {
        if let Some(b) = box_id(&b.app, &b.automation_id, &b.class, &b.name).filter(|b| !b.app.is_empty()) {
            if !boxes.contains(&b) {
                boxes.push(b);
            }
        }
    }
    s.boxes = boxes;
}

/// The Windows user locale name ("en-GB"), or "" when it can't be read (the language of the region the writer set, not the display language).
#[cfg(windows)]
pub fn user_locale() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut name = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    // SAFETY: the buffer is the length the call is told; it writes a NUL-terminated name into it and returns its length with the NUL.
    let n = unsafe { GetUserDefaultLocaleName(&mut name) };
    if n > 1 { String::from_utf16_lossy(&name[..n as usize - 1]) } else { String::new() }
}

#[cfg(not(windows))]
pub fn user_locale() -> String {
    std::env::var("LANG").unwrap_or_default().split('.').next().unwrap_or_default().to_string()
}

/// A settings file with no dialect chosen yet (a first run, or one from before the setting) gets the one the system language gives
/// (nitpicky_engine::memory::dialect_for_locale), with `dialect_note` so the next settings or setup window says so once. Never overwrites a choice.
pub fn apply_locale_default(s: &mut Settings, locale: &str) {
    if !s.dialect_set {
        s.dialect = nitpicky_engine::memory::dialect_for_locale(locale).to_string();
        s.dialect_set = true;
        s.dialect_note = true;
    }
}

impl Settings {
    /// The selection row's and the selection panel's extra buttons that are turned on, in the extension's order (content.js
    /// `updateRewriteButton`): Find sources, Read aloud. Rewrite has its own switch.
    pub fn selection_extras(&self) -> Vec<&'static str> {
        [(self.citations, "sources"), (self.read_aloud, "read")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect()
    }

    /// Whether the 12B or the writer's own model checks after the quick check.
    pub fn careful(&self) -> bool {
        self.check_writing && self.grammar_model.on_server()
    }

    /// The writer's own rewriter, while it is the one chosen.
    pub fn own_rewriter_on(&self) -> Option<&OwnModel> {
        self.own_rewriter.as_ref().filter(|_| self.rewriter == "own")
    }

    /// The writer's own grammar model, while it is the one chosen.
    pub fn own_grammar_on(&self) -> Option<&OwnModel> {
        self.own_grammar.as_ref().filter(|_| self.grammar_model == GrammarModel::Own)
    }

    /// What the checks read each time (`run::Handle::set_rules`).
    pub fn rule_set(&self) -> RuleSet {
        RuleSet::new(self.rules.iter().map(|(id, on)| (id.as_str(), *on))).with_memory(Memory::new(&self.dictionary, self.ignored.iter().map(|i| i.key.as_str()), &self.dialect))
    }
}

/// `%LOCALAPPDATA%\nitpicky`: the default grammar and model folders, and the model server's files.
pub fn local_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("nitpicky")
}

/// `%APPDATA%\nitpicky\settings.json`.
pub fn default_path() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("nitpicky").join("settings.json")
}

/// The settings, and a notice when the file couldn't be used. A missing file is the defaults; an unreadable or invalid one is
/// renamed to `settings.json.bad` and the defaults are used. One that can't be renamed either is left alone and never saved over.
pub fn load(path: &Path) -> (Settings, Option<String>) {
    let read = fs::read_to_string(path);
    if read.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        return (Settings::default(), None);
    }
    let why = match read.map_err(|e| e.to_string()).and_then(|t| parse(&t)) {
        Ok(s) => return s,
        Err(why) => why,
    };
    let bad = path.with_extension("json.bad");
    let after = match fs::rename(path, &bad) {
        Ok(()) => format!("The old file is now {}.", bad.display()),
        Err(_) => {
            keep().push(path.to_path_buf());
            "Nitpicky won't save over it: close any program that has it open, then restart Nitpicky.".into()
        }
    };
    (Settings::default(), Some(format!("Your settings file couldn't be read ({why}), so the defaults are in use. {after}")))
}

/// A file's settings. One from before the model list has `careful` (true: the 12B) instead of `grammar_model`; a model there isn't
/// is Standard, with a notice.
fn parse(text: &str) -> Result<(Settings, Option<String>), String> {
    let mut all: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut notice = None;
    if let Some(fields) = all.as_object_mut() {
        // "1.7b" and then "4b" were once the default and every saved file said so: it is only a choice once the writer made it.
        // The 1.7B itself is gone, so even a chosen one is the 2B.
        if fields.get("rewriter") == Some(&"1.7b".into()) || ["4b"].iter().any(|r| fields.get("rewriter") == Some(&(*r).into())) && fields.get("rewriter_chosen") != Some(&true.into()) {
            fields.insert("rewriter".into(), "2b".into());
        }
        // Ctrl+Shift+N was once the default; it is the browsers' private window.
        for (key, old) in [("check_shortcut", "Ctrl+Shift+N"), ("pause_shortcut", "Ctrl+Shift+Alt+N")] {
            if fields.get(key) == Some(&old.into()) {
                fields.remove(key);
            }
        }
        // Rule toggles: only known ids and non-defaults are kept; anything that isn't an object of bools is no overrides (never a bad file).
        if let Some(rules) = fields.get("rules") {
            let kept = RuleSet::from_json(rules);
            fields.insert("rules".into(), serde_json::to_value(kept.overrides()).map_err(|e| e.to_string())?);
        }
        // The writer's memory: a list of the wrong kind, or an entry that isn't one, is dropped (never a bad file); `clean_memory` does the rest.
        for key in ["dictionary", "ignored", "boxes"] {
            if !fields.get(key).is_some_and(serde_json::Value::is_array) {
                fields.remove(key);
            }
        }
        if let Some(list) = fields.get_mut("dictionary").and_then(serde_json::Value::as_array_mut) {
            list.retain(serde_json::Value::is_string);
        }
        if let Some(list) = fields.get_mut("ignored").and_then(serde_json::Value::as_array_mut) {
            list.retain(|v| serde_json::from_value::<Ignored>(v.clone()).is_ok());
        }
        if let Some(list) = fields.get_mut("boxes").and_then(serde_json::Value::as_array_mut) {
            list.retain(|v| serde_json::from_value::<BoxId>(v.clone()).is_ok());
        }
        if fields.get("dialect").is_some_and(|v| !v.is_string()) {
            fields.remove("dialect");
        }
        // A theme there isn't (a hand-edited file) is the default one, with no fuss.
        if fields.get("theme").is_some_and(|v| serde_json::from_value::<Theme>(v.clone()).is_err()) {
            fields.remove("theme");
        }
        // Dictation: a value of the wrong kind (a hand-edited file) is that field's default; the others stay.
        match fields.get_mut("dictation") {
            Some(serde_json::Value::Object(d)) => d.retain(|k, v| serde_json::from_value::<Dictation>(serde_json::json!({ k: v })).is_ok()),
            Some(_) => {
                fields.remove("dictation");
            }
            None => {}
        }
        // A graphics card switch of the wrong kind (a hand-edited file) is off, with no fuss.
        for key in ["grammarGpu", "rewriterGpu", "dictationGpu"] {
            if fields.get(key).is_some_and(|v| serde_json::from_value::<GpuChoice>(v.clone()).is_err()) {
                fields.remove(key);
            }
        }
        // An own model of the wrong kind is none, and a choice of one that isn't there is ours, with no fuss.
        for (key, choice) in [("ownRewriter", "rewriter"), ("ownGrammar", "grammar_model")] {
            if !fields.get(key).is_some_and(|v| serde_json::from_value::<OwnModel>(v.clone()).is_ok()) {
                fields.remove(key);
                if fields.get(choice) == Some(&"own".into()) {
                    fields.remove(choice);
                }
            }
        }
        // A voice that isn't a voice id (a hand-edited file) is the default one, with no fuss.
        if fields.get("voice").is_some_and(|v| !v.as_str().is_some_and(is_voice)) {
            fields.remove("voice");
        }
        // A speed the slider can't give is the default one.
        if fields.get("voiceSpeed").is_some_and(|v| !v.as_f64().is_some_and(|x| (SPEEDS.0..=SPEEDS.1).contains(&x))) {
            fields.remove("voiceSpeed");
        }
        match fields.get("grammar_model") {
            None if fields.get("careful") == Some(&true.into()) => {
                fields.insert("grammar_model".into(), "12b".into());
            }
            Some(m) if serde_json::from_value::<GrammarModel>(m.clone()).is_err() => {
                notice = Some(format!("Your settings name a grammar model there isn't ({m}), so Standard is used."));
                fields.remove("grammar_model");
            }
            _ => {}
        }
    }
    serde_json::from_value(all)
        .map(|mut s: Settings| {
            clean_memory(&mut s);
            (s, notice)
        })
        .map_err(|e| e.to_string())
}

/// Settings files being written: quitting waits for them (`flush`, quit.rs), so a save the writer made a moment before is on disk.
pub struct Writes(Mutex<usize>, Condvar);

static WRITES: Writes = Writes::new();

/// A write that has begun or is about to; dropped when its file is written (or the write is given up).
pub struct Writing<'a>(&'a Writes);

impl Writes {
    const fn new() -> Writes {
        Writes(Mutex::new(0), Condvar::new())
    }

    fn begin(&self) -> Writing<'_> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        Writing(self)
    }

    /// Waits until no `Writing` is left, at most `limit`. Whether none is.
    fn flush(&self, limit: Duration) -> bool {
        let n = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (n, _) = self.1.wait_timeout_while(n, limit, |n| *n > 0).unwrap_or_else(|e| e.into_inner());
        *n == 0
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        *(self.0).0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        (self.0).1.notify_all();
    }
}

pub fn writing() -> Writing<'static> {
    WRITES.begin()
}

pub fn flush(limit: Duration) -> bool {
    WRITES.flush(limit)
}

/// Writes a temp file next to `path` (flushed to disk), then renames it over `path`: a crash mid-write never leaves half a file.
pub fn save(path: &Path, s: &Settings) -> Result<(), String> {
    let _writing = writing(); // quitting waits for the write (`flush`)
    let keep = keep();
    if keep.iter().any(|p| p == path) {
        return Err("The settings weren't saved: the settings file couldn't be read when Nitpicky started, and saving would replace it. Close any program that has it open, then restart Nitpicky.".into());
    }
    let failed = |e: io::Error| format!("The settings couldn't be saved: {e}");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(failed)?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let mut file = fs::File::create(&tmp).map_err(failed)?;
    file.write_all(json.as_bytes()).and_then(|_| file.sync_all()).map_err(failed)?;
    drop(file);
    fs::rename(&tmp, path).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A write that has begun is waited for, and one that never ends is given up on at the limit.
    #[test]
    fn flush_waits_for_a_write_and_gives_up_on_one_that_never_ends() {
        let writes: &'static Writes = Box::leak(Box::new(Writes::new())); // its own count: other tests save settings meanwhile
        assert!(writes.flush(Duration::from_millis(10)), "nothing is being written");
        let write = writes.begin();
        let t = Instant::now();
        assert!(!writes.flush(Duration::from_millis(200)), "a write is still going");
        assert!(t.elapsed() >= Duration::from_millis(200));
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(write);
        });
        let t = Instant::now();
        assert!(writes.flush(Duration::from_secs(5)));
        assert!(t.elapsed() >= Duration::from_millis(100) && t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        ender.join().unwrap();
    }

    /// ui/settingsMap.json says where each setting lives in the tray popup (the old settings window is gone): one line for every setting the
    /// file holds, and none for one it doesn't. The page test (ui-test/popup-test.ts) changes each through its control.
    #[test]
    fn every_setting_has_a_place_in_the_popup() {
        let map: serde_json::Map<String, serde_json::Value> = serde_json::from_str(include_str!("../../ui/settingsMap.json")).unwrap();
        let mut mapped: Vec<&str> = map.keys().map(String::as_str).filter(|k| *k != "_about").collect();
        let saved = serde_json::to_value(Settings::default()).unwrap();
        let mut held: Vec<&str> = saved.as_object().unwrap().keys().map(String::as_str).collect();
        mapped.sort_unstable();
        held.sort_unstable();
        assert_eq!(mapped, held, "ui/settingsMap.json and Settings differ");
    }

    /// Off until the writer turns it on; every choice keeps its own name in the file; a file from before it has the defaults;
    /// a value there isn't (a hand-edited file) is the default one, never a bad file.
    #[test]
    fn setup_uses_are_independent_and_preserve_old_settings() {
        let legacy = serde_json::to_value(parse(r#"{"paused":true}"#).unwrap().0).unwrap();
        assert_eq!(legacy["checkWriting"], true);
        assert_eq!(legacy["rewriteEnabled"], true);
        let only_read = parse(r#"{"checkWriting":false,"rewriteEnabled":false,"readAloud":true}"#).unwrap().0;
        assert_eq!(only_read.selection_extras(), ["read"]);
        assert_eq!(serde_json::to_value(only_read).unwrap()["rewriteEnabled"], false);
    }

    #[test]
    fn dictation_settings_default_off_and_round_trip() {
        let d = Settings::default().dictation;
        assert!(!d.on);
        assert_eq!((d.level, d.mode, d.live, d.layout), (CleanLevel::B, Trigger::Hold, LiveWords::Bar, EmailLayout::Auto));
        assert_eq!((d.mic.as_str(), d.shortcut.as_str(), d.model.as_str()), ("default", "Ctrl+Shift+Space", ""));
        let json = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(json["dictation"], serde_json::json!({"on": false, "level": "b", "model": "", "mic": "default", "mode": "hold", "shortcut": "Ctrl+Shift+Space", "live": "bar", "layout": "auto", "fixes": "auto"}));
        let path = folder("dictation").join("settings.json");
        let s = Settings { dictation: Dictation { on: true, level: CleanLevel::A, mode: Trigger::Toggle, live: LiveWords::Type, mic: "USB mic".into(), layout: EmailLayout::Always, fixes: Fixes::Suggest, ..Dictation::default() }, ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), (s, None));
        // An older file, a partly written one, and a hand-edited one with odd values
        assert_eq!(parse("{}").unwrap().0.dictation, Dictation::default());
        assert_eq!(parse(r#"{"dictation": {"on": true}}"#).unwrap().0.dictation, Dictation { on: true, ..Dictation::default() });
        let odd = parse(r#"{"dictation": {"on": true, "level": "z", "mode": 3, "live": "both", "mic": 5, "layout": "sometimes", "fixes": "never"}}"#).unwrap();
        assert_eq!(odd.0.dictation, Dictation { on: true, ..Dictation::default() });
        // "Polish it" (c, no longer offered) reads as Clean up
        assert_eq!(parse(r#"{"dictation": {"on": true, "level": "c"}}"#).unwrap().0.dictation, Dictation { on: true, ..Dictation::default() });
        // "Show them as suggestions" leaves the grammar to the ordinary check
        assert!(CleanLevel::B.fixes_grammar(Fixes::Auto) && !CleanLevel::B.fixes_grammar(Fixes::Suggest));
    }

    /// The graphics card switches are off in a new file and in one from before them, the card is kept by name and video memory (the
    /// adapter's place in the list can change), and a value there isn't (a hand-edited file) is off, never a bad file.
    #[test]
    fn gpu_choices_default_off_and_round_trip() {
        let d = Settings::default();
        for choice in [&d.grammar_gpu, &d.rewriter_gpu, &d.dictation_gpu] {
            assert_eq!(*choice, GpuChoice { on: false, card: None });
        }
        let json = serde_json::to_value(&d).unwrap();
        for key in ["grammarGpu", "rewriterGpu", "dictationGpu"] {
            assert_eq!(json[key], serde_json::json!({"on": false, "card": null}), "{key}");
        }
        let card = CardId { name: "X".into(), memory_mb: 8192 };
        let text = r#"{"grammarGpu":{"on":true,"card":{"name":"X","memoryMb":8192}}}"#;
        let (s, notice) = parse(text).unwrap();
        assert_eq!((s.grammar_gpu.clone(), notice), (GpuChoice { on: true, card: Some(card.clone()) }, None));
        assert_eq!((s.rewriter_gpu.clone(), s.dictation_gpu.clone()), (GpuChoice::default(), GpuChoice::default()));
        assert_eq!(serde_json::to_value(&s).unwrap()["grammarGpu"], serde_json::json!({"on": true, "card": {"name": "X", "memoryMb": 8192}}));
        let path = folder("gpu").join("settings.json");
        let all = Settings { rewriter_gpu: GpuChoice { on: true, card: Some(card.clone()) }, dictation_gpu: GpuChoice { on: false, card: Some(card) }, ..s };
        save(&path, &all).unwrap();
        assert_eq!(load(&path), (all, None));
        assert_eq!(parse("{}").unwrap().0.grammar_gpu, GpuChoice::default(), "a file from before the switches");
        for odd in [r#"{"grammarGpu": 5}"#, r#"{"grammarGpu": {"on": "yes"}}"#, r#"{"grammarGpu": {"on": true, "card": {"name": 3}}}"#] {
            assert_eq!(parse(odd).unwrap().0.grammar_gpu, GpuChoice::default(), "{odd}");
        }
    }

    /// Opt-in sharing is off in a new file and in one from before it, and a saved "on" survives a round trip (under the extension's name for it).
    #[test]
    fn sharing_is_off_until_it_is_turned_on() {
        assert!(!Settings::default().share_feedback);
        assert!(!parse(r#"{"paused": true}"#).unwrap().0.share_feedback);
        let on = parse(r#"{"shareFeedback": true}"#).unwrap().0;
        assert!(on.share_feedback);
        assert_eq!(serde_json::to_value(&on).unwrap()["shareFeedback"], true);
    }

    /// Asking for the newest version is on in a new file and in one from before it, and a saved "off" stays off.
    #[test]
    fn the_update_check_is_on_until_it_is_turned_off() {
        assert!(Settings::default().update_check);
        assert!(parse(r#"{"paused": true}"#).unwrap().0.update_check);
        let off = parse(r#"{"updateCheck": false}"#).unwrap().0;
        assert!(!off.update_check);
        assert_eq!(serde_json::to_value(&off).unwrap()["updateCheck"], false);
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A dialect not chosen yet gets the system language's with a note, once; a chosen one is never replaced (nitpicky_model/dialect.py's
    /// table, one row per locale in shared/fixtures/dialect.json, is tested in the engine; this is the settings' half).
    #[test]
    fn a_dialect_not_chosen_yet_gets_the_system_languages() {
        let mut s = Settings::default();
        apply_locale_default(&mut s, "en-GB");
        assert_eq!((s.dialect.as_str(), s.dialect_set, s.dialect_note), ("uk", true, true));
        s.dialect_note = false; // the settings window said it once
        apply_locale_default(&mut s, "en-AU");
        assert_eq!((s.dialect.as_str(), s.dialect_note), ("uk", false), "a set dialect is not replaced");
        let mut fresh = Settings::default();
        apply_locale_default(&mut fresh, "fr-FR");
        assert_eq!((fresh.dialect.as_str(), fresh.dialect_set), ("us", true));
        // an old file (no dialect fields) loads as not chosen; the fields survive a round trip
        let old = parse(r#"{"paused": true}"#).unwrap().0;
        assert!(!old.dialect_set && old.dialect == "us");
        let json = serde_json::to_string(&s).unwrap();
        let back = parse(&json).unwrap().0;
        assert_eq!((back.dialect.as_str(), back.dialect_set, back.dialect_note), ("uk", true, false));
        assert!(user_locale().len() < 85, "the system's own locale name is read without a crash");
    }

    /// The dictionary, the dismissals and the dialect survive a save and a load (a restart), a hand-edited file is cleaned (one lowercase
    /// word each, real keys only, a known dialect), lists of the wrong kind are nothing (never a bad file), and a file from before has none.
    #[test]
    fn the_writers_memory_round_trips_and_a_hand_edited_file_is_cleaned() {
        let path = folder("memory").join("settings.json");
        let key = "a".repeat(40);
        let s = Settings {
            dictionary: vec!["kubernetes".into(), "zed".into()],
            ignored: vec![Ignored { key: key.clone(), original: "teh".into(), replacement: "the".into(), context: "saw teh cat".into(), at: 1_700_000_000_000 }],
            dialect: "uk".into(),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), (s.clone(), None), "a restart gives back what was saved");
        assert_eq!(s.rule_set().memory().dictionary().len(), 2, "and the checks read it");
        fs::write(&path, format!(r#"{{"dictionary": ["Foo", 3, "two words", "foo", "bar", ""], "ignored": [{{"key": "zz"}}, 5, {{"key": "{key}", "original": "x"}}, {{"key": "{key}"}}], "dialect": "mars", "paused": true}}"#)).unwrap();
        let (loaded, notice) = load(&path);
        assert_eq!((loaded.dictionary.clone(), loaded.ignored.len(), loaded.ignored[0].original.as_str(), loaded.dialect.as_str(), loaded.paused, notice), (vec!["foo".to_string(), "bar".to_string()], 1, "x", "us", true, None));
        fs::write(&path, r#"{"dictionary": "foo", "ignored": {}, "dialect": 3, "paused": true}"#).unwrap();
        let (loaded, notice) = load(&path);
        assert_eq!((loaded.dictionary, loaded.ignored, loaded.dialect, loaded.paused, notice), (vec![], vec![], "us".to_string(), true, None));
        fs::write(&path, r#"{"paused": true}"#).unwrap();
        assert!(load(&path).0.dictionary.is_empty(), "a file from before has none");
    }

    #[test]
    fn a_missing_settings_file_gives_defaults() {
        assert_eq!(load(&folder("none").join("settings.json")), (Settings::default(), None));
    }

    #[test]
    fn a_broken_settings_file_is_kept_aside_and_reported() {
        let dir = folder("broken");
        fs::write(dir.join("settings.json"), "{not json").unwrap();
        let (s, notice) = load(&dir.join("settings.json"));
        assert_eq!(s, Settings::default());
        assert!(notice.is_some_and(|n| n.contains("settings.json.bad")));
        assert_eq!(fs::read_to_string(dir.join("settings.json.bad")).unwrap(), "{not json");
        assert!(!dir.join("settings.json").exists());
    }

    #[test]
    fn unknown_and_missing_fields_fall_back_to_defaults() {
        let dir = folder("partial");
        fs::write(dir.join("settings.json"), r#"{"paused": true, "colour": 3}"#).unwrap();
        assert_eq!(load(&dir.join("settings.json")), (Settings { paused: true, ..Settings::default() }, None));
    }

    /// Before the model list, the 12B was a switch (`careful`).
    #[test]
    fn an_older_file_keeps_its_careful_choice() {
        let path = folder("migrate").join("settings.json");
        for (file, model) in [
            (r#"{"careful": true}"#, GrammarModel::TwelveB),
            (r#"{"careful": false}"#, GrammarModel::Standard),
            (r#"{"grammar_model": "light", "careful": true}"#, GrammarModel::Light),
        ] {
            fs::write(&path, file).unwrap();
            let (s, notice) = load(&path);
            assert_eq!((&s, &notice), (&Settings { grammar_model: model, ..Settings::default() }, &None), "{file}");
            save(&path, &s).unwrap();
            assert!(!fs::read_to_string(&path).unwrap().contains("careful"), "{file}");
            assert_eq!(load(&path), (s, None), "{file}");
        }
    }

    #[test]
    fn every_grammar_model_round_trips_and_an_unknown_one_is_standard_with_a_notice() {
        let path = folder("model").join("settings.json");
        for (m, word) in GrammarModel::ALL.into_iter().chain([GrammarModel::DebertaLarge]).zip(["light", "standard", "thorough", "12b", "deberta-large"]) {
            let s = Settings { grammar_model: m, ..Settings::default() };
            save(&path, &s).unwrap();
            assert!(fs::read_to_string(&path).unwrap().contains(&format!(r#""grammar_model": "{word}""#)));
            assert_eq!(load(&path), (s, None));
        }
        for unknown in [r#""huge""#, "3", "null"] {
            fs::write(&path, format!(r#"{{"grammar_model": {unknown}, "never": ["slack.exe"]}}"#)).unwrap();
            let (s, notice) = load(&path);
            assert_eq!(s, Settings { never: vec!["slack.exe".into()], ..Settings::default() }, "{unknown}");
            assert!(notice.is_some_and(|n| n.contains(unknown) && n.contains("Standard")), "{unknown}");
            assert!(path.exists(), "the file was moved aside");
        }
    }

    /// A person's own models: what they chose is kept; a choice of one that isn't there is ours, never a bad file.
    #[test]
    fn own_models_round_trip_and_a_choice_without_one_is_ours() {
        let path = folder("own").join("settings.json");
        let one = |name: &str| Some(OwnModel { path: format!("C:/m/{name}.gguf").into(), name: name.into(), license: "MIT".into(), downloaded: true });
        let s = Settings { rewriter: "own".into(), rewriter_chosen: true, grammar_model: GrammarModel::Own, own_rewriter: one("r"), own_grammar: one("g"), ..Settings::default() };
        save(&path, &s).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""ownRewriter""#) && text.contains(r#""ownGrammar""#) && text.contains(r#""grammar_model": "own""#), "{text}");
        assert_eq!(load(&path), (s.clone(), None));
        assert!(s.careful() && !Settings { check_writing: false, ..s.clone() }.careful(), "it checks after Standard, as the 12B does");
        assert_eq!((GrammarModel::Own.quick(), GrammarModel::TwelveB.quick(), GrammarModel::Light.quick()), (GrammarModel::Standard, GrammarModel::Standard, GrammarModel::Light));
        for odd in [r#""rewriter": "own", "grammar_model": "own""#, r#""rewriter": "own", "grammar_model": "own", "ownRewriter": 3, "ownGrammar": {"name": "x"}"#] {
            let (s, notice) = parse(&format!("{{{odd}}}")).unwrap();
            assert_eq!((s, notice), (Settings::default(), None), "{odd}");
        }
    }

    #[test]
    fn default_rewriter_is_2b() {
        let d = Settings::default();
        assert_eq!((d.rewriter.as_str(), d.fast_rewrites), ("2b", false), "the 2B is the default; best of 4 is the default decoding, Fast rewrites the opt-out");
        assert_eq!(parse("{}").unwrap().0.rewriter, "2b");
        assert_eq!(parse(r#"{"rewriter": "2b"}"#).unwrap().0.rewriter, "2b");
        // A file from before the switch says "thorough_rewrites": false only because that was the default: best of 4 now.
        assert!(!parse(r#"{"thorough_rewrites": false}"#).unwrap().0.fast_rewrites);
    }

    #[test]
    fn the_old_default_shortcuts_become_the_new_ones() {
        let s = parse(r#"{"check_shortcut": "Ctrl+Shift+N", "pause_shortcut": "Ctrl+Shift+Alt+N"}"#).unwrap().0;
        assert_eq!((s.check_shortcut.as_str(), s.pause_shortcut.as_str()), ("Ctrl+Alt+Enter", "Ctrl+Shift+Alt+Enter"));
        assert_eq!(parse(r#"{"check_shortcut": "Ctrl+Alt+K"}"#).unwrap().0.check_shortcut, "Ctrl+Alt+K");
    }

    #[test]
    fn unchosen_4b_migrates_to_2b() {
        // A file saved while the 4B (or the 1.7B) was the default says so only because that was the default: it moves to the 2B.
        let (s, notice) = parse(r#"{"rewriter": "4b", "paused": true}"#).unwrap();
        assert_eq!((s.rewriter.as_str(), s.fast_rewrites, s.paused, notice), ("2b", false, true, None));
        assert_eq!(parse(r#"{"rewriter": "4b", "rewriter_chosen": false}"#).unwrap().0.rewriter, "2b");
        assert_eq!(parse(r#"{"rewriter": "1.7b"}"#).unwrap().0.rewriter, "2b");
    }

    #[test]
    fn chosen_4b_is_kept() {
        // A choice made in the Settings window (it sets `rewriter_chosen`) stays, whatever it is.
        assert_eq!(parse(r#"{"rewriter": "4b", "rewriter_chosen": true}"#).unwrap().0.rewriter, "4b");
        assert_eq!(parse(r#"{"rewriter": "1.7b", "rewriter_chosen": true}"#).unwrap().0.rewriter, "2b", "the 1.7B is gone: its choice is the 2B");
        assert_eq!(parse(r#"{"rewriter": "2b", "rewriter_chosen": true}"#).unwrap().0.rewriter, "2b");
    }

    /// Only overrides that differ from rules.json's default are kept, and only ids it has.
    #[test]
    fn rule_overrides_round_trip_and_unknown_ones_are_dropped_on_load() {
        let path = folder("rules").join("settings.json");
        let s = Settings { rules: [("cap1".to_string(), false), ("oxford-comma".to_string(), true)].into(), ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), (s.clone(), None));
        assert!(!s.rule_set().on("cap1"));
        assert!(s.rule_set().on("oxford-comma"));
        // A removed or renamed rule, and an override equal to the default, are ignored with no notice; the file loads.
        fs::write(&path, r#"{"rules": {"cap1": false, "no-such-rule": false, "spelling": true, "oxford-comma": "yes"}, "paused": true}"#).unwrap();
        let (loaded, notice) = load(&path);
        assert_eq!((&loaded.rules, loaded.paused, notice), (&[("cap1".to_string(), false)].into(), true, None));
        // Not an object at all: no overrides, the rest of the file still loads.
        for bad in ["3", "null", "[1]", r#""x""#] {
            fs::write(&path, format!(r#"{{"rules": {bad}, "paused": true}}"#)).unwrap();
            let (loaded, notice) = load(&path);
            assert_eq!((loaded, notice), (Settings { paused: true, ..Settings::default() }, None), "{bad}");
        }
        // A file from before the rules has none.
        fs::write(&path, r#"{"paused": true}"#).unwrap();
        assert!(load(&path).0.rules.is_empty());
    }

    #[test]
    fn the_theme_defaults_to_match_the_app_and_old_or_odd_files_migrate_to_it() {
        assert_eq!(Settings::default().theme, Theme::Match);
        // A file from before the setting, and ones that name a theme there isn't (or not as a word), match the app and load.
        for old in [r#"{"paused": true}"#, r#"{"theme": "sepia", "paused": true}"#, r#"{"theme": 3, "paused": true}"#, r#"{"theme": null, "paused": true}"#, r#"{"theme": "site", "paused": true}"#] {
            let (s, notice) = parse(old).unwrap();
            assert_eq!((s.theme, s.paused, notice), (Theme::Match, true, None), "{old}");
        }
        // The three choices keep their names on disk and round trip.
        for (name, theme) in [("match", Theme::Match), ("light", Theme::Light), ("dark", Theme::Dark)] {
            assert_eq!(parse(&format!(r#"{{"theme": "{name}"}}"#)).unwrap().0.theme, theme);
            assert_eq!(serde_json::to_value(theme).unwrap(), name);
        }
        let path = folder("theme").join("settings.json");
        let s = Settings { theme: Theme::Dark, ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), (s, None));
    }

    #[test]
    fn the_extras_default_to_off_and_come_in_the_extensions_order() {
        let s = Settings::default();
        assert_eq!((s.citations, s.read_aloud), (false, false));
        assert!(s.selection_extras().is_empty());
        assert_eq!(Settings { read_aloud: true, citations: true, ..s.clone() }.selection_extras(), ["sources", "read"]);
        // A file from before them loads with them off.
        assert!(!parse(r#"{"paused": true}"#).unwrap().0.citations);
    }

    /// The Humanizer was removed: a settings file that still has its keys loads without a notice, the rest of the file is
    /// kept, and the next save drops them.
    #[test]
    fn the_old_humanizer_keys_are_ignored_and_dropped_on_save() {
        let (s, notice) = parse(r#"{"humanizer": true, "humanizeRetries": true, "citations": true}"#).unwrap();
        assert_eq!((s.citations, notice), (true, None));
        let wire = serde_json::to_value(&s).unwrap();
        assert!(wire.get("humanizer").is_none() && wire.get("humanizeRetries").is_none(), "{wire}");
    }

    /// The extension's five names (camelCase on the wire), off by default (voice: the extension's default voice).
    #[test]
    fn the_extras_use_the_extensions_names_and_old_files_migrate() {
        let s = Settings::default();
        assert_eq!((s.citations, s.read_aloud, s.word_lookup, s.voice.as_str()), (false, false, false, "alba"));
        let on = Settings { citations: true, read_aloud: true, word_lookup: true, voice: "vera".into(), ..s.clone() };
        let wire = serde_json::to_value(&on).unwrap();
        for key in ["citations", "readAloud", "wordLookup", "voice"] {
            assert!(wire.get(key).is_some(), "{key} missing from {wire}");
        }
        assert!(wire.get("read_aloud").is_none() && wire.get("word_lookup").is_none());
        // older files said `read_aloud`: it still loads, and is saved as readAloud.
        let (old, notice) = parse(r#"{"read_aloud": true, "citations": true}"#).unwrap();
        assert_eq!((old.read_aloud, old.citations, notice), (true, true, None));
        let (new, _) = parse(&serde_json::to_string(&on).unwrap()).unwrap();
        assert_eq!(new, on);
        // A file from before them has them off; a voice that isn't a voice id is the default one.
        let (none, _) = parse(r#"{"paused": true}"#).unwrap();
        assert_eq!((none.word_lookup, none.voice.as_str()), (false, "alba"));
        // The pill's word count (the extension's alwaysWordCount) is off until it is turned on, and round trips under that name.
        assert!(!none.always_word_count);
        let (counted, _) = parse(r#"{"alwaysWordCount": true}"#).unwrap();
        assert!(counted.always_word_count);
        assert_eq!(serde_json::to_value(&counted).unwrap().get("alwaysWordCount"), Some(&serde_json::json!(true)));
        for bad in ["3", "null", r#""""#, r#""../x""#, r#""af_heart""#] {
            let (s, notice) = parse(&format!(r#"{{"voice": {bad}, "wordLookup": true}}"#)).unwrap();
            assert_eq!((s.voice.as_str(), s.word_lookup, notice), ("alba", true, None), "{bad}");
        }
        assert_eq!(parse(r#"{"voice": "jane"}"#).unwrap().0.voice, "jane");
        let catalog = include_str!("../../../../extension/public/model-catalog.js");
        let offered = &catalog[catalog.find("const VOICES").unwrap()..catalog.find("const knownVoice").unwrap()];
        assert!(VOICES.iter().all(|v| offered.contains(&format!("[\"{v}\","))) && offered.matches("\", \"").count() == VOICES.len(), "the extension's voices: {offered}");
        // Word lookup, Sources and Read aloud change what leaves or runs on this computer, so none is on by an old file's silence.
        assert_eq!(Settings { word_lookup: true, ..Settings::default() }.selection_extras(), Vec::<&str>::new());
    }

    /// The extension's `voiceSpeed` (1, a slider from 0.7 to 1.5 in steps of 0.1).
    #[test]
    fn voice_speed_uses_the_extensions_name() {
        let s = Settings::default();
        assert_eq!(s.voice_speed, 1.0);
        let on = Settings { voice_speed: 1.3, ..s };
        let wire = serde_json::to_value(&on).unwrap();
        assert_eq!(&wire["voiceSpeed"], &serde_json::json!(1.3));
        assert_eq!(parse(&serde_json::to_string(&on).unwrap()).unwrap().0, on);
        let (none, _) = parse(r#"{"paused": true}"#).unwrap();
        assert_eq!(none.voice_speed, 1.0, "an old file has the defaults");
        // A speed the slider can't give (out of range, not a number, NaN-like) is the default one, and the rest of the file stays.
        for bad in ["0.5", "2", "0", "-1", "null", r#""fast""#, "true"] {
            let (s, notice) = parse(&format!(r#"{{"voiceSpeed": {bad}, "wordLookup": true}}"#)).unwrap();
            assert_eq!((s.voice_speed, s.word_lookup, notice), (1.0, true, None), "{bad}");
        }
        for good in ["0.7", "1.5", "1.1"] {
            assert_eq!(parse(&format!(r#"{{"voiceSpeed": {good}}}"#)).unwrap().0.voice_speed, good.parse::<f64>().unwrap());
        }
    }

    #[test]
    fn a_file_from_before_checks_new_apps_and_has_none_turned_on() {
        let s = parse(r#"{"never": ["slack.exe"]}"#).unwrap().0;
        assert!(s.check_new_apps && s.apps_on.is_empty(), "{s:?}");
        let s = parse(r#"{"check_new_apps": false, "apps_on": ["winword.exe"]}"#).unwrap().0;
        assert!(!s.check_new_apps && s.apps_on == ["winword.exe"], "{s:?}");
    }

    #[test]
    fn a_file_from_before_has_no_boxes_turned_off_and_bad_ones_are_dropped() {
        assert!(parse(r#"{"never": ["slack.exe"]}"#).unwrap().0.boxes.is_empty());
        let s = parse(r#"{"boxes": [{"app": "Mail.exe", "automation_id": " Body "}, {"app": "mail.exe", "automation_id": "Body"}, {"app": "mail.exe", "class": "Edit"}, {"app": "", "automation_id": "x"}, {"automation_id": "y"}]}"#).unwrap().0;
        assert_eq!(s.boxes, [box_id("mail.exe", "Body", "", "").unwrap()], "{s:?}");
    }

    #[test]
    fn settings_round_trip() {
        let path = folder("round").join("deeper").join("settings.json");
        let s = Settings {
            paused: true,
            never: vec!["slack.exe".into()],
            check_new_apps: false,
            apps_on: vec!["winword.exe".into()],
            boxes: vec![box_id("mail.exe", "Body", "", "").unwrap(), box_id("notepad.exe", "", "Edit", "Subject").unwrap()],
            check_shortcut: "Ctrl+Alt+K".into(),
            grammar_dir: "C:\\g".into(),
            llama_server: Some("C:\\llama\\llama-server.exe".into()),
            rewriter: "2b".into(),
            rewriter_chosen: true,
            fast_rewrites: true,
            rules: [("cap1".to_string(), false)].into(),
            ..Settings::default()
        };
        save(&path, &s).unwrap();
        assert_eq!(load(&path), (s, None));
        assert!(!path.with_extension("json.tmp").exists());
    }

    /// Held open with no sharing (another program has it): it can be neither read nor moved aside, so it must not be saved over.
    #[test]
    fn a_file_that_cannot_be_moved_aside_is_never_saved_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = folder("locked").join("settings.json");
        fs::write(&path, r#"{"careful": true}"#).unwrap();
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let (s, notice) = load(&path);
        assert_eq!(s, Settings::default());
        assert!(notice.as_deref().is_some_and(|n| n.contains("won't save")), "{notice:?}");
        drop(held);
        assert!(save(&path, &Settings::default()).is_err(), "saved over the writer's file");
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"careful": true}"#);
    }

    #[test]
    fn saves_at_the_same_time_all_land() {
        let path = folder("many").join("settings.json");
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || save(&path, &Settings { never: vec![format!("app{i}.exe")], ..Settings::default() }))
            })
            .collect();
        for t in threads {
            t.join().unwrap().unwrap();
        }
        let (s, notice) = load(&path);
        assert!(notice.is_none() && s.never.len() == 1, "{s:?} {notice:?}");
    }
}
