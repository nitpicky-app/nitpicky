//! A person's own model: a GGUF file they choose, or one downloaded for them (hub.rs), for grammar or for rewriting. It is tried on two
//! sentences before it is saved, so a file that can't work is never the one in use.

use crate::commands::SettingsFile;
use crate::gpu_run::Host;
use crate::settings::{local_dir, GrammarModel, OwnModel, Settings};
use crate::state::App;
use nitpicky_engine::decode::{self, Bound};
use nitpicky_engine::edits::voice_12b_edits_with;
use nitpicky_engine::server::{Server, ServerError};
use nitpicky_engine::RuleSet;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    Grammar,
    Rewriter,
}

/// What a model is tried on: a grammar mistake and a missing capital.
pub const SENTENCES: [&str; 2] = ["She go to school every day.", "The meeting has been moved to friday."];

const NOT_A_MODEL: &str = "This file isn't a model Nitpicky can read.";
const IN_PARTS: &str = "This model comes in several files. Choose one that is a single file.";
const NOT_TEXT: &str = "This file is the picture part of a model, not one that writes text. Choose the model's main file.";
const NOT_LOADED: &str = "This model couldn't be loaded. It may need a newer llama.cpp, or more memory than is free.";
const NOTHING_USABLE: &str = "This model answered with nothing Nitpicky can use.";
/// How long a model gets for one answer, its loading included.
const WAIT: Duration = Duration::from_secs(120);

/// Runs a model file on `SENTENCES`: its answers, and the seconds the last one took (the first includes loading). `tell` hears "trying" once it is loaded.
pub trait Tries {
    fn answers(&self, job: Job, file: &Path, tell: &dyn Fn(&str)) -> Result<(Vec<String>, f64), String>;
}

/// Why `file` can't be a model of ours to run, as far as can be told without starting it.
fn check_file(file: &Path) -> Result<(), String> {
    let mut magic = [0u8; 4];
    if !std::fs::File::open(file).and_then(|mut f| f.read_exact(&mut magic)).is_ok_and(|_| &magic == b"GGUF") {
        return Err(NOT_A_MODEL.into());
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    check_name(&name)?;
    if !nitpicky_server::preset_holds(file) {
        return Err("The file's folder or name can't contain # or ;. Rename it, then choose it again.".into());
    }
    Ok(())
}

/// The kinds of `.gguf` file that aren't a whole text model, by their usual (lowercase) names: one part of several (`…-00001-of-00003.gguf`), and the
/// part that reads pictures (`mmproj…`).
pub fn check_name(name: &str) -> Result<(), String> {
    let part = |s: &str| s.len() == 5 && s.bytes().all(|b| b.is_ascii_digit());
    let stem = name.trim_end_matches(".gguf");
    if stem.rsplit_once("-of-").is_some_and(|(before, total)| part(total) && before.rsplit_once('-').is_some_and(|(_, n)| part(n))) {
        return Err(IN_PARTS.into());
    }
    if name.contains("mmproj") { Err(NOT_TEXT.into()) } else { Ok(()) }
}

/// Tries `file`: the seconds it takes for a sentence, or why it can't be used. For grammar it must fix one of the two in a way the checks would show.
fn try_file(job: Job, file: &Path, tries: &dyn Tries, tell: &dyn Fn(&str)) -> Result<f64, String> {
    check_file(file)?;
    let (answers, seconds) = tries.answers(job, file, tell)?;
    let sw = RuleSet::default().sw();
    let mut pairs = SENTENCES.iter().zip(&answers);
    let usable = match job {
        Job::Grammar => pairs.any(|(s, a)| !voice_12b_edits_with(s, a, &sw).is_empty()),
        Job::Rewriter => pairs.all(|(_, a)| !a.trim().is_empty()),
    };
    if usable { Ok(seconds) } else { Err(NOTHING_USABLE.into()) }
}

/// The settings that make `m` the one in use for `job`.
fn chosen(job: Job, m: &OwnModel) -> serde_json::Map<String, serde_json::Value> {
    let change = match job {
        Job::Grammar => json!({ "grammar_model": "own", "ownGrammar": m }),
        Job::Rewriter => json!({ "rewriter": "own", "ownRewriter": m }),
    };
    change.as_object().cloned().unwrap_or_default()
}

/// The settings without `job`'s own model: ours again, if it was in use.
fn removed(s: &Settings, job: Job) -> serde_json::Map<String, serde_json::Value> {
    let (key, choice, ours, on) = match job {
        Job::Grammar => ("ownGrammar", "grammar_model", GrammarModel::Standard.id(), s.grammar_model == GrammarModel::Own),
        Job::Rewriter => ("ownRewriter", "rewriter", "2b", s.rewriter == "own"),
    };
    let mut change = serde_json::Map::from_iter([(key.to_string(), serde_json::Value::Null)]);
    if on {
        change.insert(choice.into(), ours.into());
    }
    change
}

fn of(s: &Settings, job: Job) -> Option<&OwnModel> {
    if job == Job::Grammar { s.own_grammar.as_ref() } else { s.own_rewriter.as_ref() }
}

/// Where the models Nitpicky downloads for the writer go.
pub fn folder(s: &Settings) -> PathBuf {
    s.model_dir.join("own")
}

/// Whether the file of `m`, a model no longer wanted, can be deleted: one Nitpicky downloaded, in its own folder, that neither job uses in `now`.
fn unused(now: &Settings, m: &OwnModel) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let (Some(file), Some(own)) = (real(&m.path), real(&folder(now))) else { return false };
    let used = [&now.own_grammar, &now.own_rewriter].into_iter().flatten().any(|o| real(&o.path).as_ref() == Some(&file));
    m.downloaded && file.parent() == Some(own.as_path()) && !used
}

/// Deletes the file of `m` if it is `unused`.
pub fn delete_unused(now: &Settings, m: Option<&OwnModel>) -> Result<(), String> {
    match m.filter(|m| unused(now, m)) {
        Some(m) => std::fs::remove_file(&m.path).map_err(|e| format!("Nitpicky no longer uses it, but the file couldn't be deleted ({e}). It is {}.", m.path.display())),
        None => Ok(()),
    }
}

/// The real trial: the app's model server gives way (two models at once may not fit the memory), and one of its own runs with only this file. Dropped,
/// the app's comes back.
struct Live<'a>(&'a App);

impl Drop for Live<'_> {
    fn drop(&mut self) {
        Host::restore_server(self.0);
    }
}

impl Tries for Live<'_> {
    fn answers(&self, job: Job, file: &Path, tell: &dyn Fn(&str)) -> Result<(Vec<String>, f64), String> {
        Host::stop_server(self.0);
        run(self.0.settings().llama_server, &local_dir().join("server").join("try"), job, file, tell)
    }
}

/// `file` on a llama-server of its own, which keeps its key and log in `state`.
fn run(llama_server: Option<PathBuf>, state: &Path, job: Job, file: &Path, tell: &dyn Fn(&str)) -> Result<(Vec<String>, f64), String> {
    // Any free port, never the app's: a llama-server of the writer's own there would answer instead.
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    std::fs::create_dir_all(state).map_err(|e| e.to_string())?;
    let (grammar, rewriter) = if job == Job::Grammar { (Some(file), None) } else { (None, Some(file)) };
    // Its model folder holds none of ours, so nothing else is loaded.
    let config = json!({ "llama_server": llama_server, "model_dir": state, "state_dir": state, "port": port, "grammar_12b": grammar.is_some(),
                         "own_grammar": grammar, "own_rewriter": rewriter, "rewriter_threads": crate::machine::rewriter_threads() });
    let config = serde_json::from_value(config).map_err(|e| e.to_string())?;
    let supervisor = nitpicky_server::Supervisor::start(config).map_err(|e| format!("The model couldn't be tried: {e}."))?;
    let server = Server::new(&format!("http://127.0.0.1:{port}"), WAIT);
    let ask = |sentence: &str| -> Result<String, ServerError> {
        match job {
            Job::Grammar => server.grammar(sentence, &[]),
            Job::Rewriter => {
                let bound = Bound { server: &server, model: server.model("rewriter")?, wrote: &|_| true };
                decode::ask_banned(&bound, sentence, decode::OWN, None, 0).map(|(out, _)| out)
            }
        }
    };
    let (mut answers, mut seconds) = (vec![], 0.0);
    for (i, sentence) in SENTENCES.iter().enumerate() {
        let began = Instant::now();
        answers.push(ask(sentence).map_err(|e| {
            eprintln!("own model: {e}");
            NOT_LOADED.to_string()
        })?);
        seconds = began.elapsed().as_secs_f64();
        if i == 0 {
            tell("trying");
        }
    }
    drop(supervisor); // its memory is free before the app's own server comes back
    Ok((answers, seconds))
}

/// A model that was tried and is now in use.
#[derive(Serialize)]
pub struct Tried {
    pub model: OwnModel,
    pub seconds: f64,
}

/// Tries `model` and, if it works, saves it as the one in use. The page hears `own-model` with "loading", then "trying".
pub fn use_model(job: Job, model: OwnModel, app: &AppHandle, file: &SettingsFile) -> Result<Tried, String> {
    let state = app.try_state::<App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    let tell = |step: &str| drop(app.emit("own-model", json!({ "job": job, "step": step })));
    tell("loading");
    check_file(&model.path)?;
    state.settled(); // the start may still be loading the models
    let Some(_one) = crate::gpu_check::Busy::start() else { return Err("Nitpicky is still trying another model. Try again in a moment.".into()) };
    let paused = state.hold_checks();
    let (live, before) = (Live(&state), state.settings());
    let seconds = try_file(job, &model.path, &live, &tell)?;
    drop(paused); // the save may put new checks in place of the held ones
    state.save_change(&file.0, chosen(job, &model), |s| crate::shortcut::reregister(app, s))?;
    drop(live);
    crate::tray::refresh(app);
    // The one it replaces goes, as the panel says. A file still held open stays: that is no reason to call the new model a failure.
    let _ = delete_unused(&state.settings(), of(&before, job)).inspect_err(|e| eprintln!("own model: {e}"));
    Ok(Tried { model, seconds })
}

/// Command: "Choose a file": Windows' file picker, then the trial. None: cancelled.
#[tauri::command(async)]
pub fn own_choose(job: Job, window: tauri::WebviewWindow, app: AppHandle, file: State<'_, SettingsFile>) -> Result<Option<Tried>, String> {
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let Some(path) = crate::setup::pick(owner, "Choose a model file (.gguf)", true)? else { return Ok(None) };
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    use_model(job, OwnModel { path, name, ..Default::default() }, &app, &file).map(Some)
}

/// Command: uses the model that is already there (picked again after ours).
#[tauri::command(async)]
pub fn own_use(job: Job, app: AppHandle, file: State<'_, SettingsFile>) -> Result<Tried, String> {
    let s = app.try_state::<App>().ok_or("Nitpicky is still starting. Try again in a moment.")?.settings();
    use_model(job, of(&s, job).cloned().ok_or("Choose a model of your own first.")?, &app, &file)
}

/// Command: forgets `job`'s own model (ours again, if it was in use) and deletes its file if Nitpicky downloaded it.
#[tauri::command(async)]
pub fn own_remove(job: Job, app: AppHandle, file: State<'_, SettingsFile>) -> Result<(), String> {
    let state = app.try_state::<App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    let s = state.settings();
    state.save_change(&file.0, removed(&s, job), |s| crate::shortcut::reregister(&app, s))?;
    crate::tray::refresh(&app);
    // The server that had it open has stopped by now (`save_change` restarts it).
    delete_unused(&state.settings(), of(&s, job))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;

    /// A model that answers `with(sentence)`, and what it was asked.
    struct Fake<F: Fn(&str) -> Result<String, String>>(F, RefCell<Vec<String>>);

    impl<F: Fn(&str) -> Result<String, String>> Tries for Fake<F> {
        fn answers(&self, _: Job, _: &Path, tell: &dyn Fn(&str)) -> Result<(Vec<String>, f64), String> {
            tell("trying");
            let answers = SENTENCES.iter().map(|s| { self.1.borrow_mut().push(s.to_string()); (self.0)(s) }).collect::<Result<Vec<_>, _>>()?;
            Ok((answers, 2.0))
        }
    }

    fn fake<F: Fn(&str) -> Result<String, String>>(f: F) -> Fake<F> {
        Fake(f, RefCell::default())
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-own-model-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("models/own")).unwrap();
        dir
    }

    fn gguf(path: PathBuf) -> PathBuf {
        fs::write(&path, b"GGUF\x03\0\0\0").unwrap();
        path
    }

    fn good(s: &str) -> Result<String, String> {
        Ok(s.replace("go to", "goes to").replace("friday", "Friday"))
    }

    #[test]
    fn a_model_that_answers_both_sentences_is_tried_and_timed() {
        let file = gguf(folder("good").join("mine.gguf"));
        for job in [Job::Grammar, Job::Rewriter] {
            let (f, steps) = (fake(good), RefCell::new(vec![]));
            assert_eq!(try_file(job, &file, &f, &|step| steps.borrow_mut().push(step.to_string())), Ok(2.0));
            assert_eq!(*f.1.borrow(), SENTENCES);
            assert_eq!(*steps.borrow(), ["trying"]);
        }
    }

    #[test]
    fn a_file_that_cannot_work_is_refused_before_a_model_starts() {
        let dir = folder("bad");
        let f = fake(good);
        let why = |p: PathBuf| try_file(Job::Grammar, &p, &f, &|_| ()).unwrap_err();
        fs::write(dir.join("text.gguf"), "hello").unwrap();
        fs::write(dir.join("empty.gguf"), "").unwrap();
        assert_eq!(why(dir.join("text.gguf")), NOT_A_MODEL);
        assert_eq!(why(dir.join("empty.gguf")), NOT_A_MODEL);
        assert_eq!(why(dir.join("gone.gguf")), NOT_A_MODEL);
        assert_eq!(why(gguf(dir.join("big-00001-of-00003.gguf"))), IN_PARTS);
        assert_eq!(why(gguf(dir.join("mmproj-model-f16.gguf"))), NOT_TEXT);
        fs::create_dir_all(dir.join("a#b")).unwrap();
        assert!(why(gguf(dir.join("a#b/mine.gguf"))).contains("# or ;"));
        assert!(f.1.borrow().is_empty(), "no model was started for them");
    }

    /// Nothing usable: an empty answer, no fix for either mistake, or the sentence said another way (which the checks would never show).
    #[test]
    fn a_model_with_nothing_usable_is_refused() {
        let file = gguf(folder("useless").join("mine.gguf"));
        let grammar = |f: &dyn Tries| try_file(Job::Grammar, &file, f, &|_| ());
        assert_eq!(grammar(&fake(|s| Ok(s.to_string()))), Err(NOTHING_USABLE.into()));
        assert_eq!(grammar(&fake(|_| Ok("Every single weekday, the young girl attends her lessons.".into()))), Err(NOTHING_USABLE.into()));
        assert_eq!(grammar(&fake(|s| Ok(s.replace("friday", "Friday")))), Ok(2.0), "one of the two is enough");
        assert_eq!(try_file(Job::Rewriter, &file, &fake(|s| Ok(if s.contains("go") { String::new() } else { s.into() })), &|_| ()), Err(NOTHING_USABLE.into()));
        assert_eq!(grammar(&fake(|_| Err("why".into()))), Err("why".into()));
    }

    /// The real trial on a real file, on purpose: NITPICKY_TEST_OWN=<a .gguf> cargo test -p nitpicky-app real_trial -- --ignored --nocapture
    #[test]
    #[ignore = "starts llama-server with the model in NITPICKY_TEST_OWN"]
    fn real_trial() {
        struct Real(PathBuf);
        impl Tries for Real {
            fn answers(&self, job: Job, file: &Path, tell: &dyn Fn(&str)) -> Result<(Vec<String>, f64), String> {
                run(None, &self.0, job, file, tell).inspect(|a| println!("{job:?}: {a:?}"))
            }
        }
        let file = PathBuf::from(std::env::var_os("NITPICKY_TEST_OWN").expect("NITPICKY_TEST_OWN"));
        let real = Real(folder("real"));
        for job in [Job::Rewriter, Job::Grammar] {
            println!("{job:?}: {:?}", try_file(job, &file, &real, &|step| println!("{step}")));
        }
        let broken = real.0.join("broken.gguf");
        println!("broken: {:?}", try_file(Job::Rewriter, &gguf(broken), &real, &|_| ()));
    }

    /// What choosing and removing save. Going back to ours happens only when the removed one was in use.
    #[test]
    fn the_changes_that_are_saved() {
        let m = OwnModel { path: "C:/m/a.gguf".into(), name: "A".into(), ..Default::default() };
        assert_eq!(serde_json::Value::from(chosen(Job::Grammar, &m)), serde_json::json!({ "grammar_model": "own", "ownGrammar": m }));
        assert_eq!(serde_json::Value::from(chosen(Job::Rewriter, &m)), serde_json::json!({ "rewriter": "own", "ownRewriter": m }));
        let s = Settings { rewriter: "own".into(), own_rewriter: Some(m.clone()), own_grammar: Some(m.clone()), ..Settings::default() };
        assert_eq!(serde_json::Value::from(removed(&s, Job::Rewriter)), serde_json::json!({ "rewriter": "2b", "ownRewriter": null }));
        assert_eq!(serde_json::Value::from(removed(&s, Job::Grammar)), serde_json::json!({ "ownGrammar": null }));
    }

    /// Only a file Nitpicky downloaded is deleted, only from its own folder, and not while the other job uses it.
    #[test]
    fn removing_deletes_only_our_own_downloads() {
        let dir = folder("remove");
        let models = dir.join("models");
        let (ours, theirs) = (gguf(models.join("own/a.gguf")), gguf(dir.join("theirs.gguf")));
        let entry = |path: &Path, downloaded| Some(OwnModel { path: path.into(), downloaded, ..Default::default() });
        let s = |r, g| Settings { model_dir: models.clone(), own_rewriter: r, own_grammar: g, ..Settings::default() };
        let gone = |now: &Settings, m: Option<OwnModel>| {
            delete_unused(now, m.as_ref()).unwrap();
            !ours.is_file() || !theirs.is_file()
        };
        assert!(!gone(&s(None, None), entry(&ours, false)), "a chosen file is only forgotten");
        assert!(!gone(&s(None, None), entry(&theirs, true)), "outside our folder (a hand-edited file)");
        assert!(!gone(&s(None, None), entry(&models.join("own/../../theirs.gguf"), true)));
        assert!(!gone(&s(None, entry(&ours, true)), entry(&ours, true)), "the other job still uses it");
        assert!(!gone(&s(entry(&ours, true), None), entry(&ours, true)), "the same model was chosen again");
        assert!(!gone(&s(None, None), None));
        assert!(gone(&s(entry(&theirs, false), None), entry(&ours, true)));
        assert!(theirs.is_file());
    }
}
