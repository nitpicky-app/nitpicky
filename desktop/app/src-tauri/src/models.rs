//! Where each grammar model's files are, and what the checks load for the one chosen. The grammar folder holds a folder per model:
//! `light/`, and `standard/` with the Thorough model in its `large/` (the extension's models/grammar and models/grammar-large). A
//! grammar folder with model.onnx in itself is Standard's alone (the layout before the model list). The 12B is a file in the model
//! folder; Standard checks first.

use crate::settings::{GrammarModel, Settings};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a model's folder must hold (the extension's GRAMMAR_FILES); the other files are optional (Grammar::load).
const FILES: [&str; 4] = ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"];
/// Grammar::load's names for the Thorough model, in its order.
const LARGE: [&str; 2] = ["model.onnx", "model.int8-heads.onnx"];
/// The model server's file name for it (nitpicky_server's supervisor).
pub const GRAMMAR_12B: &str = "nitpicky-grammar-12b.Q4_K_M.gguf";

/// Runs `start` (which loads the grammar models) with the process-wide card set to `device`. A card that fails to load falls back to the
/// processor: `start` runs again with `set(None)`, and the note says why. `set` is the engine's `set_gpu`.
pub fn start_on_card<T>(device: Option<u32>, set: impl Fn(Option<u32>), mut start: impl FnMut() -> Result<T, String>) -> (Result<T, String>, Option<String>) {
    set(device);
    let first = start();
    let Some(_) = device else { return (first, None) };
    match first {
        Ok(_) => (first, None),
        Err(why) => {
            set(None);
            (start(), Some(format!("The graphics card couldn't load the grammar model ({why}), so Nitpicky is using the processor.")))
        }
    }
}

/// The DXGI card a switch's models load on: the one `choice` names, if it is still there (`machine::resolve_card`) and its check passed for this
/// section, model, app version and driver (`GpuChecks`). A switch that is on but whose pass is out of date (a new driver, an update) waits for a new check.
fn card_device(choice: &crate::settings::GpuChoice, section: crate::gpu_check::Section, model: &str, cards: &[crate::machine::Card], checks: &crate::gpu_check::GpuChecks) -> Option<u32> {
    let state = crate::gpu_check::section_state(choice, section, model, cards, checks, env!("CARGO_PKG_VERSION"), crate::gpu_check::note(section));
    // A card that failed to load (its note) is not tried again until the writer checks it again.
    matches!(state, crate::gpu_check::GpuState::InUse { .. }).then(|| crate::machine::resolve_card(choice, cards)).flatten()
}

/// The card the grammar models load on (the grammar switch).
pub fn grammar_device(s: &Settings, cards: &[crate::machine::Card], checks: &crate::gpu_check::GpuChecks) -> Option<u32> {
    card_device(&s.grammar_gpu, crate::gpu_check::Section::Grammar, &crate::state::check_model(s, crate::gpu_check::Section::Grammar), cards, checks)
}

/// The card the speech model loads on (the Dictation switch).
pub fn dictation_device(s: &Settings, cards: &[crate::machine::Card], checks: &crate::gpu_check::GpuChecks) -> Option<u32> {
    let model = if s.dictation.model.is_empty() { crate::dictate::DEFAULT_SPEECH } else { &s.dictation.model };
    card_device(&s.dictation_gpu, crate::gpu_check::Section::Dictation, model, cards, checks)
}

/// Why the last start of the checks went back to the processor (None: it didn't); `state::App` shows it as a notice.
// ponytail: a process-wide note, as the engine's card is process-wide; a per-start result type when a second reader needs it.
static FALLBACK: Mutex<Option<String>> = Mutex::new(None);

pub fn take_fallback_note() -> Option<String> {
    FALLBACK.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn keep_fallback_note(note: Option<String>) {
    *FALLBACK.lock().unwrap_or_else(|e| e.into_inner()) = note;
}

/// What the checks load for the chosen model.
#[derive(Clone, PartialEq, Debug)]
pub struct Loads {
    pub grammar: PathBuf,
    pub thorough: bool,
    /// The 12B after the quick check.
    pub careful: bool,
}

/// Standard's folder.
pub fn standard(base: &Path) -> PathBuf {
    let own = base.join("standard");
    if own.is_dir() && !base.join("model.onnx").is_file() { own } else { base.to_path_buf() }
}

/// DeBERTa-large's folder, inside Standard's: the engine takes everything but its large model from Standard's (grammar.rs load_with).
pub const DEBERTA: &str = "deberta-large";

/// Whether DeBERTa-large's file is in the grammar folder `base`.
pub fn has_deberta(base: &Path) -> bool {
    standard(base).join(DEBERTA).join(LARGE[0]).is_file()
}

// Here rather than in settings.rs, which tests/serve.rs includes on its own.
impl Settings {
    /// The grammar models to choose from: ours, DeBERTa-large once its file is there (or while it is chosen), and the writer's own once they have one.
    /// The popup lists DeBERTa-large always, with its download; the extension, which can't download it, only when it can run.
    pub fn grammar_models(&self) -> impl Iterator<Item = GrammarModel> {
        let deberta = self.grammar_model == GrammarModel::DebertaLarge || has_deberta(&self.grammar_dir);
        GrammarModel::ALL.into_iter().chain(deberta.then_some(GrammarModel::DebertaLarge)).chain(self.own_grammar.as_ref().map(|_| GrammarModel::Own))
    }
}

/// Where a missing file should be: the model's own grammar folder, Thorough's `large/`, DeBERTa-large's, or the model folder (the 12B).
#[derive(Clone, Copy)]
enum Place {
    Grammar,
    Large,
    Deberta,
    Models,
    /// Where the writer's own file was.
    Own,
}

/// The grammar folder `s`'s model loads from.
fn grammar(s: &Settings) -> PathBuf {
    if s.grammar_model == GrammarModel::Light { s.grammar_dir.join("light") } else { standard(&s.grammar_dir) }
}

/// What `s`'s model loads, or where its first missing file should be.
fn find(s: &Settings) -> Result<Loads, (Place, &'static str)> {
    let model = s.grammar_model;
    let grammar = grammar(s);
    if let Some(file) = FILES.into_iter().find(|f| !grammar.join(f).is_file()) {
        return Err((Place::Grammar, file));
    }
    if model == GrammarModel::Thorough && !LARGE.iter().any(|f| grammar.join("large").join(f).is_file()) {
        return Err((Place::Large, LARGE[0]));
    }
    if model == GrammarModel::DebertaLarge && !has_deberta(&s.grammar_dir) {
        return Err((Place::Deberta, LARGE[0]));
    }
    if model == GrammarModel::Own && !s.own_grammar.as_ref().is_some_and(|m| m.path.is_file()) {
        return Err((Place::Own, "the file"));
    }
    if model == GrammarModel::TwelveB && !s.model_dir.join(GRAMMAR_12B).is_file() {
        return Err((Place::Models, GRAMMAR_12B));
    }
    let grammar = if model == GrammarModel::DebertaLarge { grammar.join(DEBERTA) } else { grammar };
    Ok(Loads { grammar, thorough: model.on_large(), careful: s.careful() })
}

/// What `s`'s model loads, or which of its files is missing (with the folder's path: the Settings window's).
pub fn loads(s: &Settings) -> Result<Loads, String> {
    find(s).map_err(|(place, file)| {
        let dir = match place {
            Place::Grammar => grammar(s),
            Place::Large => grammar(s).join("large"),
            Place::Deberta => grammar(s).join(DEBERTA),
            Place::Models => s.model_dir.clone(),
            Place::Own => return s.own_grammar.as_ref().map_or("you haven't chosen one yet".into(), |m| format!("its file isn't at {}", m.path.display())),
        };
        format!("{file} isn't in {}", dir.display())
    })
}

/// The files of `s`'s model that take memory: the grammar folder's model, the large one, and the 12B or the writer's own.
pub fn heavy(s: &Settings, l: &Loads) -> Vec<PathBuf> {
    let mut all = vec![];
    if s.grammar_model == GrammarModel::DebertaLarge {
        all.extend([standard(&s.grammar_dir).join(FILES[0]), l.grammar.join(LARGE[0])]);
    } else {
        all.push(l.grammar.join(FILES[0]));
    }
    if s.grammar_model == GrammarModel::Thorough {
        let large = l.grammar.join("large");
        all.push(LARGE.iter().map(|f| large.join(f)).find(|p| p.is_file()).unwrap_or_else(|| large.join(LARGE[0])));
    }
    match s.grammar_model {
        GrammarModel::TwelveB => all.push(s.model_dir.join(GRAMMAR_12B)),
        GrammarModel::Own => all.extend(s.own_grammar.as_ref().map(|m| m.path.clone())),
        _ => {}
    }
    all
}

/// The folder the extension's sentence check (serve::Correct) loads: the chosen model's, or Standard's when it can't start (the
/// checks fall back to it too). Thorough's large model is found in it when the extension asks for thorough.
pub fn quick(s: &Settings) -> PathBuf {
    loads(s).map(|l| l.grammar).unwrap_or_else(|_| standard(&s.grammar_dir))
}

/// The models that can't be used with `s`'s folders, and why.
pub fn missing(s: &Settings) -> Vec<(GrammarModel, String)> {
    s.grammar_models().filter_map(|m| loads(&Settings { grammar_model: m, ..s.clone() }).err().map(|why| (m, why))).collect()
}

/// `missing` for the extension: the file and which folder, never a path (it holds the Windows user name).
pub fn plain(s: &Settings) -> Vec<(GrammarModel, String)> {
    s.grammar_models().filter_map(|m| {
        let (place, file) = find(&Settings { grammar_model: m, ..s.clone() }).err()?;
        let own = if m == GrammarModel::Light { "Light" } else { "Standard" };
        Some((m, match place {
            Place::Grammar => format!("{file} isn't in the {own} model's folder"),
            Place::Large => format!("{file} isn't in the Thorough model's folder"),
            Place::Deberta => format!("{file} isn't in DeBERTa-large's folder"),
            Place::Models => format!("the 12B's file ({file}) isn't in the model folder"),
            Place::Own => "your own model's file isn't where it was".into(),
        }))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use GrammarModel::*;

    /// A grammar folder (and model folder) with empty files at `files`.
    fn folders(name: &str, files: &[&str]) -> Settings {
        let dir = std::env::temp_dir().join(format!("nitpicky-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for f in files {
            let path = dir.join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        Settings { grammar_dir: dir.join("grammar"), model_dir: dir.join("models"), ..Settings::default() }
    }

    fn whole(dir: &str) -> Vec<String> {
        FILES.iter().map(|f| format!("{dir}/{f}")).collect()
    }

    fn with(name: &str, files: Vec<String>) -> Settings {
        folders(name, &files.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn choose(s: &Settings, m: GrammarModel) -> Result<Loads, String> {
        loads(&Settings { grammar_model: m, ..s.clone() })
    }

    #[test]
    fn each_model_loads_its_own_files() {
        let large = vec!["grammar/standard/large/model.onnx".to_string(), format!("models/{GRAMMAR_12B}")];
        let s = with("all", [whole("grammar/light"), whole("grammar/standard"), large].concat());
        let (light, standard) = (s.grammar_dir.join("light"), s.grammar_dir.join("standard"));
        assert_eq!(choose(&s, Light), Ok(Loads { grammar: light, thorough: false, careful: false }));
        assert_eq!(choose(&s, Standard), Ok(Loads { grammar: standard.clone(), thorough: false, careful: false }));
        assert_eq!(choose(&s, Thorough), Ok(Loads { grammar: standard.clone(), thorough: true, careful: false }));
        assert_eq!(choose(&s, TwelveB), Ok(Loads { grammar: standard, thorough: false, careful: true }));
        assert!(missing(&s).is_empty());
    }

    /// DeBERTa-large runs in Thorough's place from its own folder in Standard's. It is listed only once its file is there, or while it is chosen.
    #[test]
    fn deberta_large_loads_its_own_folder_and_is_listed_once_it_is_there() {
        let s = with("deberta", [whole("grammar/standard"), vec!["grammar/standard/deberta-large/model.onnx".into()]].concat());
        let own = s.grammar_dir.join("standard").join("deberta-large");
        assert_eq!(choose(&s, DebertaLarge), Ok(Loads { grammar: own.clone(), thorough: true, careful: false }));
        assert_eq!(quick(&Settings { grammar_model: DebertaLarge, ..s.clone() }), own);
        assert!(s.grammar_models().any(|m| m == DebertaLarge) && !missing(&s).iter().any(|(m, _)| *m == DebertaLarge));
        let none = with("no-deberta", whole("grammar/standard"));
        assert!(!none.grammar_models().any(|m| m == DebertaLarge) && !missing(&none).iter().any(|(m, _)| *m == DebertaLarge));
        let chosen = Settings { grammar_model: DebertaLarge, ..none.clone() };
        assert_eq!(quick(&chosen), none.grammar_dir.join("standard"), "Standard checks until it is there");
        assert_eq!(plain(&chosen).into_iter().find(|(m, _)| *m == DebertaLarge).unwrap().1, "model.onnx isn't in DeBERTa-large's folder");
        assert!(loads(&chosen).unwrap_err().contains("deberta-large"));
    }

    /// The folder before the model list: model.onnx directly in it, and `large/` beside it.
    #[test]
    fn a_folder_with_the_model_in_itself_is_standard() {
        let s = with("single", [whole("grammar"), vec!["grammar/large/model.int8-heads.onnx".into()]].concat());
        assert_eq!(choose(&s, Standard).unwrap().grammar, s.grammar_dir);
        assert_eq!(choose(&s, Thorough), Ok(Loads { grammar: s.grammar_dir.clone(), thorough: true, careful: false }));
        assert_eq!(missing(&s).iter().map(|(m, _)| *m).collect::<Vec<_>>(), [Light, TwelveB]);
    }

    /// The extension's sentence check uses the desktop's chosen model, or Standard's when it can't start (as the checks do).
    #[test]
    fn the_extension_gets_the_chosen_folder_or_standards() {
        let s = with("quick", [whole("grammar/light"), whole("grammar/standard")].concat());
        assert_eq!(quick(&Settings { grammar_model: Light, ..s.clone() }), s.grammar_dir.join("light"));
        assert_eq!(quick(&Settings { grammar_model: TwelveB, ..s.clone() }), s.grammar_dir.join("standard"));
        let none = with("quick-none", vec![]);
        assert_eq!(quick(&Settings { grammar_model: Light, ..none.clone() }), none.grammar_dir);
    }

    /// What the extension is told names the file and the model's folder, never a path; the Settings window keeps the path.
    #[test]
    fn the_extensions_reasons_name_no_paths() {
        let standard = with("plain", whole("grammar/standard"));
        let none = with("plain-none", vec![]);
        let reasons = [plain(&standard), plain(&none)].concat();
        let tmp = std::env::temp_dir().display().to_string();
        for (m, why) in &reasons {
            assert!(!why.contains(":\\") && !why.contains(&tmp) && !why.contains("nitpicky-models-"), "{m:?}: {why}");
        }
        assert_eq!(plain(&standard), [
            (Light, "model.onnx isn't in the Light model's folder".to_string()),
            (Thorough, "model.onnx isn't in the Thorough model's folder".to_string()),
            (TwelveB, format!("the 12B's file ({GRAMMAR_12B}) isn't in the model folder")),
        ]);
        let all_four = plain(&none);
        assert_eq!(all_four.iter().map(|(m, _)| *m).collect::<Vec<_>>(), GrammarModel::ALL);
        assert_eq!(all_four[1].1, "model.onnx isn't in the Standard model's folder");
        // The same models are missing as for the Settings window, which shows the paths.
        assert_eq!(missing(&standard).iter().map(|(m, _)| *m).collect::<Vec<_>>(), [Light, Thorough, TwelveB]);
        assert!(missing(&standard)[0].1.contains(&standard.grammar_dir.display().to_string()));
    }

    /// A person's own model checks after Standard, so it loads what the 12B does, less the 12B. It is listed only once there is one.
    #[test]
    fn an_own_model_loads_standard_and_its_own_file() {
        let s = with("own", [whole("grammar/standard"), vec!["elsewhere/mine.gguf".into()]].concat());
        let own = |file: &str| Settings { own_grammar: Some(crate::settings::OwnModel { path: s.grammar_dir.with_file_name("elsewhere").join(file), name: "Mine".into(), ..Default::default() }), ..s.clone() };
        assert_eq!(choose(&own("mine.gguf"), Own), Ok(Loads { grammar: s.grammar_dir.join("standard"), thorough: false, careful: true }));
        assert!(!plain(&own("mine.gguf")).iter().any(|(m, _)| *m == Own) && !plain(&s).iter().any(|(m, _)| *m == Own));
        let gone = own("gone.gguf");
        let why = choose(&gone, Own).unwrap_err();
        assert!(why.contains("gone.gguf") && why.contains("elsewhere"), "{why}");
        let told = plain(&gone).into_iter().find(|(m, _)| *m == Own).unwrap().1;
        assert_eq!(told, "your own model's file isn't where it was");
    }

    /// The grammar models load on the card the switch names; one that fails to load falls back to the processor, and the reason is
    /// kept for the notice. No card: one load, on the processor, no note.
    #[test]
    fn a_card_that_fails_to_load_falls_back_to_the_processor_and_says_why() {
        let set: Mutex<Vec<Option<u32>>> = Mutex::default();
        let load = |_: ()| -> Result<&'static str, String> {
            if set.lock().unwrap().last() == Some(&Some(1)) { Err("DirectML: the device was removed".into()) } else { Ok("loaded") }
        };
        let (got, note) = start_on_card(Some(1), |d| set.lock().unwrap().push(d), || load(()));
        assert_eq!(got, Ok("loaded"));
        assert_eq!(*set.lock().unwrap(), [Some(1), None], "the card first, then the processor");
        let note = note.unwrap();
        assert!(note.contains("device was removed") && note.contains("processor"), "{note}");
        // No card: the processor, once.
        set.lock().unwrap().clear();
        assert_eq!(start_on_card(None, |d| set.lock().unwrap().push(d), || load(())), (Ok("loaded"), None));
        assert_eq!(*set.lock().unwrap(), [None]);
        // The processor failing too is its own error, not a card note.
        let (got, note) = start_on_card(Some(1), |_| {}, || Err::<(), _>("model.onnx is damaged".to_string()));
        assert_eq!(got, Err("model.onnx is damaged".to_string()));
        assert!(note.is_some(), "the card was tried and failed first");
    }

    /// A switch that is on is used only while its saved check is for this model, app version and driver.
    #[test]
    fn a_card_without_a_current_pass_is_not_used() {
        use crate::gpu_check::{GpuChecks, GpuVerdict, Section};
        use crate::machine::Card;
        use crate::settings::{CardId, GpuChoice};
        let card = Card { name: "NVIDIA GeForce RTX 4060".into(), memory_mb: 8188, dxgi_index: 1, driver: "31.0.15.5222".into(), ..Card::default() };
        let s = Settings { grammar_gpu: GpuChoice { on: true, card: Some(CardId { name: card.name.clone(), memory_mb: 8188 }) }, ..Settings::default() };
        let mut checks = GpuChecks::default();
        assert_eq!(grammar_device(&s, &[card.clone()], &checks), None, "never checked");
        checks.remember(Section::Grammar, "standard", &card, env!("CARGO_PKG_VERSION"), &GpuVerdict::Passed { cpu_s: 0.1, gpu_s: 0.05, slower: false });
        assert_eq!(grammar_device(&s, &[card.clone()], &checks), Some(1));
        let other = Settings { grammar_model: Light, ..s.clone() };
        assert_eq!(grammar_device(&other, &[card.clone()], &checks), None, "another model is checked on its own");
        let updated = Card { driver: "31.0.15.9999".into(), ..card.clone() };
        assert_eq!(grammar_device(&s, &[updated], &checks), None, "a new driver is checked again");
        // Dictation has its own switch, section and model.
        let d = Settings { dictation_gpu: s.grammar_gpu.clone(), ..Settings::default() };
        assert_eq!(dictation_device(&d, &[card.clone()], &checks), None, "the grammar's pass is not dictation's");
        checks.remember(Section::Dictation, "cohere-nano", &card, env!("CARGO_PKG_VERSION"), &GpuVerdict::Passed { cpu_s: 1.0, gpu_s: 0.5, slower: false });
        assert_eq!(dictation_device(&d, &[card.clone()], &checks), Some(1));
        assert_eq!(dictation_device(&Settings::default(), &[card], &checks), None, "off");
    }

    #[test]
    fn a_missing_file_is_named() {
        let s = with("partial", [whole("grammar/standard"), vec!["grammar/light/model.onnx".into()]].concat());
        let why = |m| choose(&s, m).unwrap_err();
        assert!(why(Light).contains("config.json isn't in") && why(Light).contains("light"), "{}", why(Light));
        assert!(why(Thorough).contains("model.onnx isn't in") && why(Thorough).contains("large"), "{}", why(Thorough));
        assert!(why(TwelveB).contains(GRAMMAR_12B), "{}", why(TwelveB));
        let none = with("none", vec![]);
        assert!(choose(&none, Standard).unwrap_err().contains("model.onnx isn't in"));
        assert_eq!(missing(&none).len(), 4);
    }
}
