//! The troubleshooting pages: what each page checks on this computer, and what to
//! do about a check that fails. The page (extension/lib/ui/Troubleshoot.svelte) names a part and one of its checks (`checks`); it can't pass a
//! command. The checks only read: Nitpicky stops no other program and changes no setting here. Nothing is sent anywhere.

use crate::dictate::Runtime;
use crate::models;
use crate::settings::{GrammarModel, Settings};
use crate::state::{App, GRAMMAR_ID, REWRITER_ID};
use nitpicky_server::Local;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Manager};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Server,
    Grammar,
    Rewriter,
    Dictation,
    Nothing,
}

/// A part that didn't start, and why (Home's rows, `App::failures`).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Failure {
    pub part: Part,
    pub why: String,
}

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum At {
    Passed,
    Failed,
    /// The check couldn't finish: never told as passed.
    Unknown,
}

/// A button on a failed check: the popup does the work (Popup.svelte).
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Action {
    id: &'static str,
    label: &'static str,
}

impl Action {
    pub fn new(id: &'static str, label: &'static str) -> Action {
        Action { id, label }
    }
}

/// What a check found (troubleshoot.ts Result). `command`: for the writer to look for themselves; it only reads. `log`: for the details.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Outcome {
    pub at: At,
    pub say: Option<String>,
    pub fix: Option<String>,
    pub action: Option<Action>,
    pub command: Option<String>,
    pub log: Vec<String>,
}

impl Outcome {
    fn new(at: At, say: Option<String>) -> Outcome {
        Outcome { at, say, fix: None, action: None, command: None, log: vec![] }
    }
    fn passed() -> Outcome {
        Outcome::new(At::Passed, None)
    }
    fn fine(say: impl Into<String>) -> Outcome {
        Outcome::new(At::Passed, Some(say.into()))
    }
    fn unknown(say: impl Into<String>) -> Outcome {
        Outcome::new(At::Unknown, Some(say.into()))
    }
    fn failed(say: impl Into<String>, fix: impl Into<String>) -> Outcome {
        Outcome { fix: Some(fix.into()), ..Outcome::new(At::Failed, Some(say.into())) }
    }
    fn button(self, id: &'static str, label: &'static str) -> Outcome {
        Outcome { action: Some(Action::new(id, label)), ..self }
    }
    fn look(self, command: impl Into<String>) -> Outcome {
        Outcome { command: Some(command.into()), ..self }
    }
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Check {
    pub id: &'static str,
    name: String,
}

/// The page (troubleshoot.ts Topic).
#[derive(Serialize)]
pub struct Topic {
    title: &'static str,
    error: Option<String>,
    checks: Vec<Check>,
    retry: Option<&'static str>,
}

fn checks(part: Part, port: u16) -> Vec<Check> {
    let list: &[(&'static str, &str)] = match part {
        Part::Server => &[("program", "llama-server is installed"), ("build", "It is new enough"), ("model", "The model folder has a model for it"), ("port", "Port {port} is free"), ("reserved", "Windows allows port {port}"), ("log", "Its log has no errors")],
        Part::Grammar => &[("files", "The model's files are there"), ("memory", "There is enough free memory"), ("card", "The graphics card can load it")],
        Part::Rewriter => &[("server", "The model server is running"), ("files", "The rewriter's file is there"), ("memory", "There is enough free memory"), ("log", "The server's log has no errors")],
        Part::Dictation => &[("files", "The speech model's files are there"), ("microphone", "A microphone is connected"), ("allowed", "Windows lets apps use the microphone"), ("opens", "The microphone opens")],
        Part::Nothing => &[("on", "Checking is on"), ("app", "The app you write in is checked"), ("model", "A grammar model is running"), ("sentence", "It finds the mistake in a test sentence")],
    };
    list.iter().map(|&(id, name)| Check { id, name: name.replace("{port}", &port.to_string()) }).collect()
}

fn known(part: Part, id: &str, port: u16) -> bool {
    checks(part, port).iter().any(|c| c.id == id)
}

/// The process listening on `port`, from `netstat -ano`. Its words are translated, so only the columns count: a listener's other end has port 0.
fn holder(netstat: &str, port: u16) -> Option<u32> {
    let ours = format!(":{port}");
    netstat.lines().find_map(|l| {
        let t: Vec<&str> = l.split_whitespace().collect();
        (t.len() >= 4 && t[0] == "TCP" && t[1].ends_with(&ours) && t[2].ends_with(":0")).then(|| t[t.len() - 1].parse().ok())?
    })
}

/// Whether `port` is in one of the ranges `netsh interface ipv4 show excludedportrange` lists.
fn reserved(netsh: &str, port: u16) -> bool {
    netsh.lines().any(|l| {
        let mut n = l.split_whitespace().map(str::parse::<u16>);
        matches!((n.next(), n.next()), (Some(Ok(from)), Some(Ok(to))) if (from..=to).contains(&port))
    })
}

/// `text` with the user's folder written as `~`, however its slashes and letters are written: the page and its details can be copied.
fn tidy(text: &str, home: &str) -> String {
    let slash = |c: char| c == '\\' || c == '/';
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let (text, home): (Vec<char>, Vec<char>) = (text.chars().collect(), home.trim_end_matches(slash).chars().collect());
    if home.is_empty() {
        return text.into_iter().collect();
    }
    // Where the folder ends in `text` if it starts at `at`. A slash may be written twice (escaped).
    let ends = |at: usize| {
        let mut i = at;
        for &h in &home {
            let c = *text.get(i)?;
            if slash(h) {
                if !slash(c) {
                    return None;
                }
                while text.get(i).copied().is_some_and(slash) {
                    i += 1;
                }
            } else if low(c) == low(h) {
                i += 1;
            } else {
                return None;
            }
        }
        (!text.get(i).is_some_and(|c| c.is_alphanumeric())).then_some(i)
    };
    let (mut out, mut i) = (String::new(), 0);
    while i < text.len() {
        if let Some(end) = ends(i) {
            out.push('~');
            i = end;
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// The last ten lines of llama-server's log that tell of a failure. A line about an exception is left out: it can quote a request, and so the
/// writer's text.
fn log_errors(log: &str) -> Vec<String> {
    let mut kept: Vec<String> = log.lines().rev().filter(|l| {
        let l = l.to_lowercase();
        ["error", "fail", "unable"].iter().any(|w| l.contains(w)) && !l.contains("exception")
    }).take(10).map(|l| l.trim().chars().take(300).collect()).collect();
    kept.reverse();
    kept
}

fn port_check(port: u16, held: Option<(u32, Option<String>)>, own: u32) -> Outcome {
    let Some((pid, name)) = held.filter(|(pid, _)| *pid != own) else { return Outcome::passed() };
    let name = name.unwrap_or_else(|| "Another program".into());
    Outcome::failed(format!("{name} (process {pid}) is using it."), "Close that program, then try to start again.").look(format!("Get-NetTCPConnection -LocalPort {port} -State Listen"))
}

/// `path` is a file with something in it, or `missing` (its fix and button) with what is wrong.
fn file_check(path: &Path, missing: Outcome) -> Outcome {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() > 0 => Outcome::passed(),
        Ok(m) if m.is_file() => Outcome { say: Some(format!("{name} is empty. Its download may have stopped.")), ..missing },
        _ => Outcome { say: Some(format!("{name} isn't in {}.", path.parent().unwrap_or(Path::new("")).display())), ..missing },
    }
}

/// ponytail: the files' size stands for the memory a model needs (it also takes some for its work); a figure per model if this is ever wrong.
fn memory_check(loaded: bool, free: Option<u64>, needs: u64, smaller: Option<Action>) -> Outcome {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / (1u64 << 30) as f64);
    match free {
        _ if loaded => Outcome::fine("It is loaded."),
        _ if needs == 0 => Outcome::unknown("The model's file isn't there, so its size isn't known."),
        None => Outcome::unknown("Windows didn't say how much is free."),
        Some(free) if free < needs => Outcome { action: smaller, ..Outcome::failed(format!("{} is free. The model needs about {}.", gb(free), gb(needs)), "Close some programs or browser tabs, then try to load it again.") },
        Some(free) => Outcome::fine(format!("{} is free.", gb(free))),
    }
}

/// `work`'s outcome if it ends within `limit`; a check that hangs is left behind on its thread.
fn within(limit: Duration, work: impl FnOnce() -> Outcome + Send + 'static) -> Outcome {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(limit).unwrap_or_else(|e| Outcome::unknown(if e == std::sync::mpsc::RecvTimeoutError::Timeout { "This check took too long." } else { "This check couldn't finish." }))
}

const SENTENCE: &str = "She go to school every day.";

fn sentence_check(answer: Result<Vec<u8>, (u16, String)>) -> Outcome {
    match answer {
        Ok(body) => match serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|v| v["content"].as_str().map(str::to_string)) {
            Some(content) if content != SENTENCE => Outcome::fine(format!("\"{SENTENCE}\" became \"{content}\"")),
            _ => Outcome::failed(format!("It found nothing wrong with \"{SENTENCE}\""), "The model may be damaged. Download it again under Settings, Model.").button("open-model", "Open Model settings"),
        },
        Err((503, why)) if not_yet(&why) => still_loading(),
        Err((_, why)) => Outcome::failed(format!("The check didn't work: {why}."), "See what is wrong with the grammar model.").button("part-grammar", "Check the grammar model"),
    }
}

/// `ask`'s answer once the model has loaded, or its last one when `limit` is up.
fn once_loaded(limit: Duration, mut ask: impl FnMut() -> Result<Vec<u8>, (u16, String)>) -> Result<Vec<u8>, (u16, String)> {
    let end = std::time::Instant::now() + limit;
    loop {
        match ask() {
            Err((503, why)) if not_yet(&why) && std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(200)),
            answer => return answer,
        }
    }
}

fn not_yet(why: &str) -> bool {
    why == "loading" || why.ends_with("is busy")
}

fn still_loading() -> Outcome {
    Outcome::unknown("The model is still loading. Run the checks again in a moment.")
}

/// `running`: the grammar model that checks. `didnt_load`: the chosen one on the model server, when that failed and the quick check is alone.
fn model_check(running: Option<&str>, starting: bool, didnt_load: bool) -> Outcome {
    match running {
        _ if starting => still_loading(),
        Some(name) if didnt_load => Outcome::fine(format!("Standard is running. {name} didn't load.")),
        Some(name) => Outcome::fine(format!("{name} is running.")),
        None => Outcome::failed("No grammar model is running.", "See what is wrong with it.").button("part-grammar", "Check the grammar model"),
    }
}

fn app_check(s: &Settings, recent: Option<&str>) -> Outcome {
    let Some(app) = recent else { return Outcome::unknown("Click into a text box in the app you write in, then run the checks again.") };
    let listed = |list: &[String]| list.iter().any(|a| a.eq_ignore_ascii_case(app));
    if listed(&s.never) || (!s.check_new_apps && !listed(&s.apps_on)) {
        return Outcome::failed(format!("{app} is turned off."), "Turn it on under Settings, Apps.").button("open-apps", "Open Apps settings");
    }
    Outcome::fine(if s.boxes.is_empty() { format!("{app} is checked.") } else { format!("{app} is checked. Some text boxes are turned off: see Settings, Apps.") })
}

// --- the checks on the running app

/// llama-server: the settings' own, or the one on PATH.
fn llama_server(s: &Settings) -> PathBuf {
    s.llama_server.clone().unwrap_or_else(|| "llama-server".into())
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// The rewriter's file as the settings name it.
fn rewriter_file(s: &Settings) -> PathBuf {
    s.own_rewriter_on().map_or_else(|| s.model_dir.join(nitpicky_server::rewriter_file_named(&s.rewriter)), |m| m.path.clone())
}

/// The large files the chosen grammar model loads, wherever they are.
fn grammar_files(s: &Settings) -> Vec<PathBuf> {
    models::loads(s).map(|l| models::heavy(s, &l)).unwrap_or_default()
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

/// What one of Windows' own programs prints, from its own folder (never one of the same name on PATH).
fn windows_says(program: &str, args: &[&str]) -> Option<String> {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut command = Command::new(root.join("System32").join(program));
    command.args(args);
    nitpicky_server::output_within(command, Duration::from_secs(4))
}

/// The server's log from this start of the app: an older one tells of another day.
fn log() -> Option<Vec<String>> {
    let path = crate::settings::local_dir().join("server").join("llama-server.log");
    let began = SystemTime::now().checked_sub(Duration::from_millis(crate::timing::since_start() as u64))?;
    if std::fs::metadata(&path).and_then(|m| m.modified()).ok()? < began {
        return None;
    }
    Some(log_errors(&String::from_utf8_lossy(&std::fs::read(path).ok()?)))
}

fn log_check(works: bool) -> Outcome {
    let Some(log) = log() else { return Outcome::unknown("It has no log from this start of Nitpicky.") };
    match log.last().cloned() {
        Some(last) if !works => Outcome { log, ..Outcome::failed(last, "Copy the details below and report the problem if you can't tell what this means.") },
        _ => Outcome { log, ..Outcome::passed() },
    }
}

/// Windows' switch for desktop apps and the microphone: the person's own, and the one for apps that aren't from the Store.
fn microphone_allowed() -> Option<bool> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let says = |key: &str| user.open_subkey(key).and_then(|k| k.get_value::<String, _>("Value")).ok().map(|v| v != "Deny");
    let all = [says(KEY), says(&format!(r"{KEY}\NonPackaged"))];
    if all.contains(&Some(false)) { Some(false) } else { all.iter().flatten().next().copied() }
}

fn rewriter_loaded(app: &App) -> bool {
    app.model_loaded(REWRITER_ID) == Some(true)
}

/// The grammar model loads now: at the app's start, or again.
fn starting(app: &App) -> bool {
    crate::startup::loading(crate::startup::GRAMMAR) || app.checking() == "Starting"
}

fn check(handle: &AppHandle, part: Part, id: &str) -> Outcome {
    let Some(app) = handle.try_state::<App>() else { return Outcome::unknown("Nitpicky is still starting.") };
    let (s, port) = (app.settings(), app.port());
    match (part, id) {
        (Part::Server, "program") => {
            let gone = |say: String| Outcome::failed(say, "Run Nitpicky's setup again to put it back.").look("Get-Command llama-server");
            match &s.llama_server {
                Some(p) if p.is_file() => Outcome::passed(),
                Some(p) => gone(format!("It isn't at {}.", p.display())),
                None if on_path("llama-server.exe") => Outcome::passed(),
                None => gone("It wasn't found on this computer.".into()),
            }
        }
        (Part::Server, "build") => match nitpicky_server::llama_build(&llama_server(&s)) {
            None => Outcome::unknown("It didn't say which build it is."),
            Some(b) if b < nitpicky_server::MIN_QWEN35_BUILD => Outcome::failed(format!("It is build {b}. The rewriter needs build {} or newer.", nitpicky_server::MIN_QWEN35_BUILD), "Run Nitpicky's setup again, or update llama.cpp."),
            Some(b) => Outcome::fine(format!("Build {b}.")),
        },
        (Part::Server, "model") => {
            let get = Outcome::failed("", "Download one under Settings, Model.").button("open-model", "Open Model settings");
            if !s.model_dir.is_dir() {
                return Outcome { say: Some(format!("The folder {} doesn't exist.", s.model_dir.display())), ..get };
            }
            if !nitpicky_server::preset_holds(&s.model_dir) {
                return Outcome { say: Some("The folder's path has a # or ; in it, which llama-server can't read.".into()), fix: Some("Move the folder, or rename it.".into()), ..get };
            }
            let grammar = s.own_grammar_on().map_or_else(|| s.model_dir.join(models::GRAMMAR_12B), |m| m.path.clone());
            if s.careful() && size(&grammar) > 0 { Outcome::passed() } else { file_check(&rewriter_file(&s), get) }
        }
        (Part::Server, "port") => {
            // A server that runs has it: ours, or the writer's own llama-server, which Nitpicky then uses.
            if app.has_server() {
                return Outcome::fine("The model server is using it.");
            }
            match windows_says("netstat.exe", &["-ano"]) {
                Some(text) => port_check(port, holder(&text, port).map(|pid| (pid, nitpicky_win::field::process_name(pid))), std::process::id()),
                None => Outcome::unknown("Windows didn't say what is using it."),
            }
        }
        (Part::Server, "reserved") => match windows_says("netsh.exe", &["interface", "ipv4", "show", "excludedportrange", "protocol=tcp"]) {
            None => Outcome::unknown("Windows didn't say which ports it keeps back."),
            Some(text) if reserved(&text, port) && !app.has_server() => Outcome::failed("Windows is keeping this port back for itself.", "Restart the computer, which often frees it. Hyper-V, WSL and Docker are the usual reason.").look("netsh interface ipv4 show excludedportrange protocol=tcp"),
            Some(_) => Outcome::passed(),
        },
        (Part::Server, "log") => log_check(app.has_server()),
        (Part::Grammar, "files") => {
            let again = Outcome::failed("", "Download it again under Settings, Model.").button("open-model", "Open Model settings");
            match models::loads(&s) {
                Err(why) => Outcome { say: Some(format!("{}: {why}.", s.grammar_model.name())), ..again },
                Ok(l) => models::heavy(&s, &l).iter().map(|f| file_check(f, again.clone())).find(|o| o.at == At::Failed).unwrap_or_else(Outcome::passed),
            }
        }
        (Part::Grammar, "memory") if starting(&app) => still_loading(),
        (Part::Grammar, "memory") => {
            let loaded = if s.careful() { app.model_loaded(GRAMMAR_ID) == Some(true) } else { app.desk_status().running == Some(s.grammar_model) };
            let smaller = (s.grammar_model != GrammarModel::Standard && s.grammar_model != GrammarModel::Light).then(|| Action::new("use-standard", "Use Standard instead"));
            memory_check(loaded, crate::machine::memory_free(), grammar_files(&s).iter().map(|f| size(f)).sum(), smaller)
        }
        (Part::Grammar, "card") => match crate::gpu_check::note(crate::gpu_check::Section::Grammar) {
            _ if !s.grammar_gpu.on => Outcome::fine("It isn't used: the processor runs the model."),
            Some(why) => Outcome::failed(why, "Checks still work, only slower. You can check the card again under Settings, Model.").button("open-model", "Open Model settings"),
            None => Outcome::passed(),
        },
        (Part::Rewriter, "server") if app.has_server() => Outcome::passed(),
        (Part::Rewriter, "server") => Outcome::failed("It isn't running, and the rewriter needs it.", "See what is wrong with it first.").button("part-server", "Check the model server"),
        (Part::Rewriter, "files") => file_check(&rewriter_file(&s), Outcome::failed("", "Download it again under Tools, Rewriter.").button("open-rewriter", "Open Rewriter settings")),
        (Part::Rewriter, "memory") => memory_check(rewriter_loaded(&app), crate::machine::memory_free(), size(&rewriter_file(&s)), (s.rewriter == "4b").then(|| Action::new("use-2b", "Use the smaller rewriter"))),
        (Part::Rewriter, "log") => log_check(rewriter_loaded(&app)),
        (Part::Dictation, "files") => {
            let dir = crate::dictate::speech_dir(&s.model_dir, &s.dictation.model, std::env::var_os("NITPICKY_DATA_ROOT").map(PathBuf::from).as_deref());
            match crate::dictate::start_refusal(&dir, false) {
                Some(_) => Outcome::failed("Some or all of them are missing.", "Download the model under Settings, Dictation.").button("open-dictation", "Open Dictation settings"),
                None => Outcome::passed(),
            }
        }
        (Part::Dictation, "microphone") => {
            let found = crate::dictate::input_devices();
            if found.is_empty() {
                Outcome::failed("Windows found no microphone.", "Connect one, or turn it on in Windows' sound settings.").look("Get-PnpDevice -Class AudioEndpoint -Status OK")
            } else if s.dictation.mic != "default" && !found.contains(&s.dictation.mic) {
                Outcome::fine(format!("{} isn't connected, so Windows' default microphone is used.", s.dictation.mic))
            } else {
                Outcome::passed()
            }
        }
        (Part::Dictation, "allowed") => match microphone_allowed() {
            Some(true) => Outcome::passed(),
            Some(false) => Outcome::failed("Windows' privacy settings stop apps from using it.", "Turn on microphone access, and \"Let desktop apps access your microphone\" below it.").button("microphone-settings", "Open Windows' microphone settings"),
            None => Outcome::unknown("Windows didn't say."),
        },
        // Opened for a moment and let go: nothing of it is kept.
        (Part::Dictation, "opens") => match crate::dictate::Recorder::start(&s.dictation.mic) {
            Ok(rec) => {
                drop(rec);
                Outcome::passed()
            }
            Err(why) => Outcome::failed(why, "Close other programs that may be using it, or choose another under Settings, Dictation.").button("open-dictation", "Open Dictation settings"),
        },
        (Part::Nothing, "on") if s.paused => Outcome::failed("Nitpicky is paused.", "Resume it.").button("resume", "Resume"),
        (Part::Nothing, "on") if !s.check_writing => Outcome::failed("Writing checks are turned off.", "Turn them on.").button("turn-on", "Turn on"),
        (Part::Nothing, "on") => Outcome::passed(),
        (Part::Nothing, "app") => app_check(&s, crate::commands::recent_app().as_deref()),
        (Part::Nothing, "model") => {
            let didnt_load = s.careful() && app.model_loaded(GRAMMAR_ID) == Some(false);
            model_check(app.desk_status().running.map(GrammarModel::name), starting(&app), didnt_load)
        }
        (Part::Nothing, "sentence") => {
            let body = serde_json::json!({ "sentence": SENTENCE }).to_string();
            sentence_check(once_loaded(Duration::from_secs(4), || app.correct().handle("/nitpicky/correct", body.as_bytes())))
        }
        _ => Outcome::unknown("There is no such check."),
    }
}

/// What failed now, for Home and the pages.
pub fn failures(handle: &AppHandle, models: Option<&[(String, String)]>) -> Vec<Failure> {
    let Some(app) = handle.try_state::<App>() else { return vec![] };
    let mut all = app.failures(models);
    if app.settings().dictation.on {
        if let Some(why) = handle.try_state::<Arc<Runtime>>().and_then(|rt| rt.last_error()) {
            all.push(Failure { part: Part::Dictation, why: format!("The speech model couldn't be loaded: {}.", why.trim_end_matches('.')) });
        }
    }
    all
}

fn home() -> String {
    std::env::var("USERPROFILE").unwrap_or_default()
}

// --- the commands

/// A part's page: its title, its last error and what to check.
#[tauri::command(async)]
pub fn troubleshoot(part: Part, app: AppHandle) -> Topic {
    let models = app.try_state::<App>().and_then(|a| a.server_status()).and_then(|s| s.models);
    let error = failures(&app, models.as_deref()).into_iter().find(|f| f.part == part).map(|f| tidy(&f.why, &home()));
    let (title, retry) = match part {
        Part::Server => ("Model server didn't start", Some("Try to start again")),
        Part::Grammar => ("Grammar model didn't load", Some("Try to load again")),
        Part::Rewriter => ("Rewriter didn't load", Some("Try to load again")),
        Part::Dictation => ("Dictation didn't load", Some("Try to load again")),
        Part::Nothing => ("Nothing gets underlined", None),
    };
    Topic { title, error, checks: checks(part, app.try_state::<App>().map_or(8080, |a| a.port())), retry }
}

/// One of the page's checks, 5 seconds at most.
#[tauri::command(async)]
pub fn troubleshoot_check(part: Part, id: String, app: AppHandle) -> Outcome {
    let port = app.try_state::<App>().map_or(8080, |a| a.port());
    if !known(part, &id, port) {
        return Outcome::unknown("There is no such check.");
    }
    let home = home();
    let o = within(Duration::from_secs(5), move || check(&app, part, &id));
    let clean = |t: String| tidy(&t, &home);
    Outcome { say: o.say.map(clean), fix: o.fix.map(clean), log: o.log.into_iter().map(clean).collect(), ..o }
}

/// How long a model may take to load before the page says it didn't.
const LOADS: Duration = Duration::from_secs(120);

/// Returns once the model server has loaded `model`, or why it hasn't.
fn wait_for_model(app: &App, model: &str, name: &str) -> Result<(), String> {
    let end = std::time::Instant::now() + LOADS;
    loop {
        match app.model_loaded(model) {
            Some(true) => return Ok(()),
            Some(false) => return Err(format!("The model server couldn't load {name}.")),
            None if std::time::Instant::now() > end => return Err(format!("The model server is still loading {name}. Give it another minute.")),
            None => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

/// The page's "Try to start again": that part alone. Its reason when it fails again.
#[tauri::command(async)]
pub fn troubleshoot_retry(part: Part, app: AppHandle) -> Result<(), String> {
    let state = app.try_state::<App>().ok_or("Nitpicky is still starting.")?;
    let done = match part {
        Part::Server => state.retry_server(),
        Part::Grammar => state.retry_checks().and_then(|()| {
            if !state.settings().careful() {
                return Ok(());
            }
            state.load_model(GRAMMAR_ID);
            wait_for_model(&state, GRAMMAR_ID, "the grammar model")
        }),
        Part::Rewriter => state.retry_server().and_then(|()| wait_for_model(&state, REWRITER_ID, "the rewriter")),
        Part::Dictation => {
            let rt = app.try_state::<Arc<Runtime>>().ok_or("Nitpicky is still starting.")?;
            rt.inner().load_in_background(&app);
            rt.wait_for_speech(LOADS).map(|_| ())
        }
        Part::Nothing => Ok(()),
    };
    done.map_err(|why| tidy(&why, &home()))
}

/// Windows Settings, Privacy, Microphone: that page and no other.
#[tauri::command(async)]
pub fn open_microphone_settings() -> Result<(), String> {
    crate::link::open_microphone_settings()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A German Windows: only the numbers are read. A dual-stack listener shows on `[::]` alone.
    #[test]
    fn the_program_on_a_port_is_read_from_netstat_whatever_its_language() {
        let text = "\r\nAktive Verbindungen\r\n\r\n  Proto  Lokale Adresse         Remoteadresse          Status           PID\r\n  \
            TCP    127.0.0.1:49152        127.0.0.1:8080         HERGESTELLT      900\r\n  TCP    127.0.0.1:8080         127.0.0.1:49152        HERGESTELLT      901\r\n  \
            TCP    127.0.0.1:8080         0.0.0.0:0              ABHÖREN          4312\r\n  UDP    0.0.0.0:28080          *:*                                    77\r\n";
        assert_eq!(holder(text, 8080), Some(4312));
        assert_eq!((holder(text, 18080), holder(text, 28080), holder(text, 80), holder("", 8080)), (None, None, None, None));
        assert_eq!(holder("  TCP    0.0.0.0:8080           0.0.0.0:0              LISTENING       12", 8080), Some(12));
        assert_eq!(holder("  TCP    [::]:8080              [::]:0                 LISTENING       13", 8080), Some(13));
    }

    #[test]
    fn a_reserved_port_is_inside_one_of_netshs_ranges() {
        let text = "\r\nProtocol tcp Port Exclusion Ranges\r\n\r\nStart Port    End Port\r\n----------    --------\r\n      5357        5357\r\n      8000        8099     *\r\n\r\n* - Administered port exclusions.\r\n";
        assert!(reserved(text, 8080) && reserved(text, 8000) && reserved(text, 8099) && reserved(text, 5357));
        assert!(!reserved(text, 8100) && !reserved(text, 7999) && !reserved("", 8080));
    }

    #[test]
    fn the_users_folder_is_written_as_a_tilde() {
        let home = r"C:\Users\Zoë B";
        assert_eq!(tidy(r"C:\Users\Zoë B\models is gone", home), r"~\models is gone");
        assert_eq!(tidy(r"no c:\users\zoë b\models", home), r"no ~\models");
        assert_eq!(tidy("load C:/Users/Zoë B/models", home), "load ~/models");
        assert_eq!(tidy(r"C:\\Users\\Zoë B\\models", home), r"~\\models");
        assert_eq!(tidy(r"'C:\Users\Zoë B' and C:\Users\Zoë B", home), "'~' and ~");
        assert_eq!(tidy(r"C:\Users\Zoë Blake\models", home), r"C:\Users\Zoë Blake\models", "another user's");
        assert_eq!(tidy("nothing here", ""), "nothing here");
    }

    /// The writer's words are in no line kept: llama-server quotes a request only when it threw.
    #[test]
    fn the_log_gives_its_last_errors_and_no_request() {
        let log = "load_model: loading\nllama_model_load: ERROR loading model: bad magic\nsrv got exception: {\"error\":\"near 'Dear Anna'\"}\nmain: Unable to load\n\nall good\n";
        assert_eq!(log_errors(log), ["llama_model_load: ERROR loading model: bad magic", "main: Unable to load"]);
        let many: String = (0..30).map(|n| format!("failed {n}\n")).collect();
        let kept = log_errors(&many);
        assert_eq!((kept.len(), kept[9].as_str()), (10, "failed 29"));
        assert_eq!(log_errors(&"error ".repeat(200))[0].chars().count(), 300, "a long line is cut");
    }

    #[test]
    fn a_port_is_fine_when_nobody_or_nitpicky_holds_it() {
        assert_eq!(port_check(8080, None, 50).at, At::Passed);
        assert_eq!(port_check(8080, Some((50, Some("nitpicky.exe".into()))), 50).at, At::Passed, "our own gate");
        let taken = port_check(8080, Some((4312, Some("node.exe".into()))), 50);
        assert_eq!((taken.at, taken.say.as_deref()), (At::Failed, Some("node.exe (process 4312) is using it.")));
        assert!(taken.fix.is_some() && taken.command.as_deref() == Some("Get-NetTCPConnection -LocalPort 8080 -State Listen"));
        assert_eq!(port_check(8080, Some((4, None)), 50).say.as_deref(), Some("Another program (process 4) is using it."));
    }

    #[test]
    fn a_missing_and_an_empty_model_file_are_told_apart() {
        let dir = std::env::temp_dir().join(format!("nitpicky-trouble-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (empty, full) = (dir.join("empty.gguf"), dir.join("full.gguf"));
        std::fs::write(&empty, "").unwrap();
        std::fs::write(&full, "x").unwrap();
        let fix = || Outcome::failed("", "Download it again.");
        assert_eq!(file_check(&full, fix()).at, At::Passed);
        assert_eq!(file_check(&empty, fix()).say.as_deref(), Some("empty.gguf is empty. Its download may have stopped."));
        let gone = file_check(&dir.join("gone.gguf"), fix());
        assert_eq!((gone.at, gone.fix.as_deref()), (At::Failed, Some("Download it again.")));
        assert!(gone.say.unwrap().starts_with("gone.gguf isn't in "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn memory_is_short_only_for_a_model_that_is_not_loaded() {
        const GB: u64 = 1 << 30;
        assert_eq!(memory_check(false, Some(2 * GB), 3 * GB, None).at, At::Failed);
        assert_eq!(memory_check(true, Some(2 * GB), 3 * GB, None).at, At::Passed);
        assert_eq!(memory_check(false, Some(4 * GB), 3 * GB, None).at, At::Passed);
        assert_eq!(memory_check(false, None, 3 * GB, None).at, At::Unknown);
        assert_eq!(memory_check(false, Some(2 * GB), 3 * GB, None).say.as_deref(), Some("2.0 GB is free. The model needs about 3.0 GB."));
    }

    #[test]
    fn a_check_that_takes_too_long_or_breaks_is_not_a_pass() {
        let slow = within(Duration::from_millis(50), || { std::thread::sleep(Duration::from_secs(2)); Outcome::passed() });
        assert_eq!(slow.at, At::Unknown);
        assert_eq!(within(Duration::from_secs(5), Outcome::passed).at, At::Passed);
        assert_eq!(within(Duration::from_secs(5), || panic!("a check broke")).at, At::Unknown);
    }

    /// Only the page's own checks can be asked for, and each has a name the page shows.
    #[test]
    fn every_part_has_its_own_checks() {
        let ids = |p: Part| checks(p, 8080).into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(Part::Server), ["program", "build", "model", "port", "reserved", "log"]);
        assert_eq!(ids(Part::Grammar), ["files", "memory", "card"]);
        assert_eq!(ids(Part::Rewriter), ["server", "files", "memory", "log"]);
        assert_eq!(ids(Part::Dictation), ["files", "microphone", "allowed", "opens"]);
        assert_eq!(ids(Part::Nothing), ["on", "app", "model", "sentence"]);
        assert!(!known(Part::Grammar, "port", 8080) && known(Part::Server, "port", 8080));
    }

    /// The page reads these (extension/lib/troubleshoot.ts).
    #[test]
    fn an_outcome_is_sent_as_the_page_reads_it() {
        let o = Outcome { action: Some(Action::new("open-model", "Open Model settings")), ..Outcome::failed("Gone.", "Get it.") };
        assert_eq!(serde_json::to_value(&o).unwrap(), serde_json::json!({ "at": "failed", "say": "Gone.", "fix": "Get it.", "action": { "id": "open-model", "label": "Open Model settings" }, "command": null, "log": [] }));
        assert_eq!(serde_json::to_value(Part::Nothing).unwrap(), "nothing");
    }

    #[test]
    fn the_known_sentence_is_right_only_when_it_was_changed() {
        let answer = |content: &str| Ok(serde_json::json!({ "content": content }).to_string().into_bytes());
        assert_eq!(sentence_check(answer("She goes to school every day.")).at, At::Passed);
        assert_eq!(sentence_check(answer(SENTENCE)).at, At::Failed);
        assert_eq!(sentence_check(Err((503, "loading".into()))).at, At::Unknown);
        assert_eq!(sentence_check(Err((503, "the desktop app's grammar model couldn't be loaded".into()))).at, At::Failed);
    }

    /// The model loads a moment after the page opens: asked again until it answers, and no longer than the check may take.
    #[test]
    fn the_known_sentence_waits_for_a_model_that_loads() {
        let mut asked = 0;
        let answer = once_loaded(Duration::from_secs(5), || { asked += 1; if asked < 3 { Err((503, "loading".into())) } else { Ok(vec![1]) } });
        assert_eq!((answer, asked), (Ok(vec![1]), 3));
        let began = std::time::Instant::now();
        assert_eq!(once_loaded(Duration::from_millis(300), || Err((503, "loading".into()))), Err((503, "loading".into())));
        assert!(began.elapsed() < Duration::from_secs(3));
        let mut asked = 0;
        let _ = once_loaded(Duration::from_secs(5), || { asked += 1; Err((500, "broken".into())) });
        assert_eq!(asked, 1, "a real failure is told at once");
    }

    #[test]
    fn a_model_that_is_still_loading_or_stands_alone_is_not_told_as_working_or_broken() {
        assert_eq!(model_check(None, true, false).at, At::Unknown, "still loading");
        assert_eq!(model_check(None, false, false).at, At::Failed);
        assert_eq!(model_check(Some("Standard"), false, false).say.as_deref(), Some("Standard is running."));
        let alone = model_check(Some("The 12B"), false, true);
        assert!(alone.at == At::Passed && alone.say.as_ref().is_some_and(|t| t.starts_with("Standard is running. The 12B didn't load")), "{alone:?}");
    }

    #[test]
    fn an_app_that_is_turned_off_is_named() {
        let s = |never: &[&str], new: bool, on: &[&str]| crate::settings::Settings { never: never.iter().map(|x| x.to_string()).collect(), check_new_apps: new, apps_on: on.iter().map(|x| x.to_string()).collect(), ..Default::default() };
        assert_eq!(app_check(&s(&["slack.exe"], true, &[]), Some("slack.exe")).at, At::Failed);
        assert_eq!(app_check(&s(&[], false, &["notepad.exe"]), Some("slack.exe")).at, At::Failed);
        assert_eq!(app_check(&s(&[], false, &["slack.exe"]), Some("Slack.exe")).at, At::Passed);
        assert_eq!(app_check(&s(&[], true, &[]), Some("slack.exe")).at, At::Passed);
        assert_eq!(app_check(&s(&[], true, &[]), None).at, At::Unknown);
    }
}
