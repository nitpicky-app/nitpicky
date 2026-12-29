//! The supervisor: writes a router-mode preset for the configured models, starts llama-server on a private port inside a Job
//! Object (so it dies with the app, however the app dies), waits for it, puts the gate in front on the public port and preloads
//! the rewriter. If the public port already answers as a llama-server (the writer's own), that one is used and nothing starts.
use crate::gate::{dechunk, find, Gate, Limits, Local, Policy};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// The default rewriter (Qwen3.5-2B, fine-tuned, then preference-trained on 3,550 pairs), on the desktop
/// and in the browser.
/// It needs llama.cpp build 12855 or newer, as does the 4B.
const REWRITER_2B: &str = "nitpicky-rewriter-2b.Q8_0.gguf";
/// The first llama.cpp build that loads Qwen3.5 (build 12144 cannot): what the 2B and the 4B rewriters need.
pub const MIN_QWEN35_BUILD: u32 = 12855;
/// The "best quality" rewriter (Qwen3.5-4B, trained the same way; Q8_0, 4.48 GB): about 4x slower than the 2B,
/// with a few more usable rewrites.
const REWRITER_4B: &str = "nitpicky-rewriter-4b-rs4d.Q8_0.gguf";
const GRAMMAR_12B: &str = "nitpicky-grammar-12b.Q4_K_M.gguf";
/// The ids a person's own models are listed under: every caller finds a rewriter or a grammar model by the start of these.
pub const OWN_REWRITER: &str = "nitpicky-rewriter-own";
pub const OWN_GRAMMAR: &str = "nitpicky-grammar-own";
/// How long llama-server gets to answer /health after it starts.
const READY_TIME: Duration = Duration::from_secs(30);
/// How long whatever holds the public port gets to answer /models as a llama-server.
const PROBE_TIME: Duration = Duration::from_secs(3);
/// The largest reply the supervisor reads (a router's /models is a few KiB).
const MAX_REPLY: usize = 1024 * 1024;

#[derive(Deserialize, Clone, Debug)]
pub struct ServerConfig {
    /// llama-server's path; None finds `llama-server` beside the app's exe (the setup puts it there), then on PATH: Windows' order for a bare name.
    #[serde(default)]
    pub llama_server: Option<PathBuf>,
    pub model_dir: PathBuf,
    /// Where the preset and llama-server's log go.
    pub state_dir: PathBuf,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_threads")]
    pub threads: usize,
    /// The rewriters' own count; None: `threads`. The app gives one a fast core (machine.rs `rewriter_threads`).
    #[serde(default)]
    pub rewriter_threads: Option<usize>,
    #[serde(default)]
    pub grammar_12b: bool,
    #[serde(default)]
    pub rewriter: Rewriter,
    /// The writer's own GGUF files: one rewrites in place of `rewriter`, the other checks in
    /// place of the 12B when `grammar_12b` is on. One that can't be used is left out (`left_out` says so).
    #[serde(default)]
    pub own_rewriter: Option<PathBuf>,
    #[serde(default)]
    pub own_grammar: Option<PathBuf>,
    /// The Vulkan device ("Vulkan0", from `vulkan_devices`) the 12B runs on, with every layer offloaded; None keeps `device = none`, the processor.
    #[serde(default)]
    pub grammar_device: Option<String>,
    /// The same for the rewriter.
    #[serde(default)]
    pub rewriter_device: Option<String>,
}

/// Which rewriter is in the preset: "2b" (the default) or "4b" (best quality); the dropped 1.7B's "1.7b" is the 2B; any other value fails the config load.
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rewriter {
    #[default]
    #[serde(rename = "2b", alias = "1.7b")]
    Mid,
    #[serde(rename = "4b")]
    Large,
}

fn default_port() -> u16 {
    8080
}

/// All but 4 logical CPUs (left for the writer's own work), at least 1.
fn default_threads() -> usize {
    thread::available_parallelism().map(|n| n.get()).unwrap_or(1).saturating_sub(4).max(1)
}

/// The file of the rewriter the settings name ("2b", "4b"; any other is the default, as the server's own default).
pub fn rewriter_file_named(name: &str) -> &'static str {
    match name {
        "4b" => REWRITER_4B,
        _ => REWRITER_2B,
    }
}

/// Our rewriter's file, whatever own one there is.
fn rewriter_file(cfg: &ServerConfig) -> &'static str {
    match cfg.rewriter {
        Rewriter::Mid => REWRITER_2B,
        Rewriter::Large => REWRITER_4B,
    }
}

/// Whether the preset's INI can hold this path: its parser cuts a value at `#` or `;`.
pub fn preset_holds(path: &std::path::Path) -> bool {
    !path.to_string_lossy().contains(['#', ';', '\n', '\r'])
}

/// A model as the preset lists it.
struct Listed {
    id: String,
    path: PathBuf,
}

impl Listed {
    fn ours(cfg: &ServerConfig, file: &str) -> Listed {
        Listed { id: file.trim_end_matches(".gguf").into(), path: cfg.model_dir.join(file) }
    }

    fn own(id: &str, path: &Option<PathBuf>) -> Option<Listed> {
        path.as_ref().filter(|p| p.is_file() && preset_holds(p)).map(|p| Listed { id: id.into(), path: p.clone() })
    }
}

/// The rewriter in use: the writer's own if it can be used, else ours.
fn rewriter(cfg: &ServerConfig) -> Listed {
    Listed::own(OWN_REWRITER, &cfg.own_rewriter).unwrap_or_else(|| Listed::ours(cfg, rewriter_file(cfg)))
}

/// The second grammar model, if one is on: the writer's own, or the 12B when they have none. An own one that can't be used isn't replaced by the
/// 12B, which they may never have downloaded: Standard's fixes stay.
fn grammar(cfg: &ServerConfig) -> Option<Listed> {
    let own = || Listed::own(OWN_GRAMMAR, &cfg.own_grammar);
    if !cfg.grammar_12b { None } else if cfg.own_grammar.is_some() { own() } else { Some(Listed::ours(cfg, GRAMMAR_12B)) }
}

/// The router preset: one section per configured model whose file exists, in a fixed order (rewriter, grammar).
/// Each section's name is the model's id (its file name without `.gguf`).
pub fn preset_ini(cfg: &ServerConfig) -> String {
    let models = [(Some(rewriter(cfg)), false), (grammar(cfg), true)];
    let sections: Vec<String> = models
        .into_iter()
        .filter_map(|(m, checks)| m.filter(|m| m.path.is_file()).map(|m| (m, checks)))
        .map(|(Listed { id, path }, checks)| {
            // device = none: the Vulkan build gives wrong results on the GPU (memory note vulkan-device-none).
            // The rewriters get four slots of 2048 tokens (a passage is at most 90 words): best of 4 sends its four tries at once, and
            // a lone request is no slower for the spare slots. The 12B keeps one.
            let (slots, ctx) = if checks { (1, 4096) } else { (4, 8192) };
            // Each switch covers its own sections; an off one keeps `device = none`.
            let device = if checks { &cfg.grammar_device } else { &cfg.rewriter_device };
            let device = device.as_ref().map_or("device = none\n".to_string(), |d| format!("device = {d}\nn-gpu-layers = 999\n"));
            let mut s = format!(
                "[{id}]\nmodel = {}\n{device}parallel = {slots}\nctx-size = {ctx}\nthreads = {}\n",
                path.display(),
                if checks { cfg.threads } else { cfg.rewriter_threads.unwrap_or(cfg.threads) }
            );
            if (slots, ctx) == (4, 8192) {
                // The rewriters' prompts never repeat, so llama-server's prompt cache (8 GB of RAM by default) only costs memory:
                // it took a rewriter from 2.4 GB to 10.5 GB over 100 passages.
                s += "cache-ram = 0\n";
            }
            if checks {
                s += "spec-type = ngram-simple\nspec-ngram-simple-size-n = 2\nspec-ngram-simple-size-m = 16\n"; // 2.05x faster, same outputs
            }
            s
        })
        .collect();
    sections.join("\n")
}

/// The Vulkan devices a llama-server build lists with `--list-devices`, as (id like "Vulkan0", name). A CPU-only build, or one that
/// can't be run, lists none (the card then isn't offered for the 12B or the rewriter).
pub fn vulkan_devices(llama: &std::path::Path) -> Vec<(String, String)> {
    let mut command = Command::new(llama);
    command.arg("--list-devices").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let Ok(mut child) = command.spawn() else { return vec![] };
    let mut out = child.stdout.take();
    // The list is a few lines; it is read on another thread so a build that hangs is killed after 20 s instead of freezing the caller.
    let reader = thread::spawn(move || {
        let mut text = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut text);
        }
        text
    });
    let start = Instant::now();
    while child.try_wait().ok().flatten().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let _ = child.wait();
    parse_devices(&reader.join().unwrap_or_default())
}

type DeviceKey = (PathBuf, Option<(u64, std::time::SystemTime)>, String);

/// `vulkan_devices` for one llama-server binary and graphics driver (`driver`: the cards' driver versions as the app reads them), asked for once a
/// session: listing starts llama-server, and the settings pages and each server start ask. An empty list isn't kept (llama-server may be
/// installed a moment later), and a rebuilt binary (size or time) or a new driver is another entry.
pub fn vulkan_devices_cached(llama: &std::path::Path, driver: &str) -> Vec<(String, String)> {
    cached_devices(llama, driver, || vulkan_devices(llama))
}

fn cached_devices(llama: &std::path::Path, driver: &str, list: impl FnOnce() -> Vec<(String, String)>) -> Vec<(String, String)> {
    // ponytail: one process-wide map, never trimmed (a few entries a session); a binary found only on PATH is keyed by its name alone.
    static KEPT: Mutex<Vec<(DeviceKey, Vec<(String, String)>)>> = Mutex::new(Vec::new());
    let file = fs::metadata(llama).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    let key: DeviceKey = (llama.to_path_buf(), file, driver.to_string());
    if let Some((_, found)) = KEPT.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key) {
        return found.clone();
    }
    let found = list();
    if !found.is_empty() {
        KEPT.lock().unwrap_or_else(|e| e.into_inner()).push((key, found.clone()));
    }
    found
}

/// `--list-devices`' output: the lines "  Vulkan0: <name> (<n> MiB, <m> MiB free)" give (id, name); other devices (the CPU) and other lines are left out.
pub fn parse_devices(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|line| {
            let (id, rest) = line.trim().split_once(": ")?;
            let valid = id.strip_prefix("Vulkan").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            let rest = rest.trim();
            // Drop the trailing "(18384 MiB, 17616 MiB free)", keep a "(16GB)" that is part of the name.
            let name = match rest.rfind(" (") {
                Some(at) if rest.ends_with(')') && rest[at..].contains("MiB") => &rest[..at],
                _ => rest,
            };
            (valid && !name.is_empty()).then(|| (id.to_string(), name.to_string()))
        })
        .collect()
}

/// The Vulkan device id of the graphics card named `card_name` (as DXGI names it): the first device whose name holds it or is held by it, ignoring
/// case and "(R)" / "(TM)". None when llama.cpp doesn't list it.
pub fn match_card(card_name: &str, devices: &[(String, String)]) -> Option<String> {
    let plain = |n: &str| n.to_lowercase().replace("(r)", "").replace("(tm)", "").split_whitespace().collect::<Vec<_>>().join(" ");
    let card = plain(card_name);
    if card.is_empty() {
        return None;
    }
    // The card's own name first (two adapters can have one name inside the other's), then a name that holds it or is held by it.
    let found = devices.iter().find(|(_, name)| plain(name) == card).or_else(|| devices.iter().find(|(_, name)| { let d = plain(name); d.contains(&card) || card.contains(&d) }));
    found.map(|(id, _)| id.clone())
}

/// Which sections' cards failed (`without_failed_cards`), and the config to start again with them on the processor.
#[derive(Debug)]
pub struct CardFallback {
    pub cfg: ServerConfig,
    /// The 12B's card failed.
    pub grammar: bool,
    /// The rewriter's card failed.
    pub rewriter: bool,
}

/// `cfg` without the devices of the models that failed to load, from a router's `models` (id, state), or None if none that was put on a card failed.
pub fn without_failed_cards(cfg: &ServerConfig, models: &[(String, String)]) -> Option<CardFallback> {
    let failed = |m: Listed| models.iter().any(|(id, state)| *id == m.id && state == "failed");
    let grammar = cfg.grammar_device.is_some() && grammar(cfg).is_some_and(failed);
    let rewriter = cfg.rewriter_device.is_some() && failed(rewriter(cfg));
    (grammar || rewriter).then(|| {
        let mut cfg = cfg.clone();
        if grammar {
            cfg.grammar_device = None;
        }
        if rewriter {
            cfg.rewriter_device = None;
        }
        CardFallback { cfg, grammar, rewriter }
    })
}

/// Starts a server with `start`; when a model put on a graphics card (a device in `cfg`) fails to load, stops it (drops it) and starts again with
/// that device dropped, so the model runs on the processor, and says which sections went back. Waits up to `patience` for the models that are on a card
/// to leave "loading" (asking `models` every `poll`); a start that answers nothing in that time is left as it is.
pub fn start_on_cards<S>(cfg: ServerConfig, start: &impl Fn(&ServerConfig) -> Result<S, StartError>, models: &impl Fn(&S) -> Option<Vec<(String, String)>>, patience: Duration, poll: Duration) -> (Result<S, StartError>, Option<CardFallback>) {
    let first = start(&cfg);
    let (Ok(server), true) = (&first, cfg.grammar_device.is_some() || cfg.rewriter_device.is_some()) else { return (first, None) };
    let on_card = |list: &[(String, String)]| {
        [(cfg.rewriter_device.is_some(), Some(rewriter(&cfg))), (cfg.grammar_device.is_some(), grammar(&cfg))]
            .into_iter()
            .filter_map(|(card, m)| m.filter(|_| card))
            .all(|m| list.iter().find(|(id, _)| *id == m.id).is_none_or(|(_, state)| state == "loaded" || state == "failed"))
    };
    let until = Instant::now() + patience;
    let list = loop {
        let list = models(server).unwrap_or_default();
        if on_card(&list) || Instant::now() >= until {
            break list;
        }
        thread::sleep(poll);
    };
    match without_failed_cards(&cfg, &list) {
        Some(fallback) => {
            drop(first); // stops the router and its gate: they hold the port
            (start(&fallback.cfg), Some(fallback))
        }
        None => (first, None),
    }
}

/// The second grammar model (the 12B or the writer's own) is in the preset: configured, and its file is there.
fn twelve_b_in(cfg: &ServerConfig) -> bool {
    grammar(cfg).is_some_and(|m| m.path.is_file())
}

/// The 12B, if switched on, but its file isn't in the model folder, and the writer's own models that can't be used: the preset leaves them out, silently.
fn left_out(cfg: &ServerConfig) -> Vec<String> {
    let twelve = (cfg.grammar_12b && cfg.own_grammar.is_none() && !cfg.model_dir.join(GRAMMAR_12B).is_file())
        .then(|| format!("{GRAMMAR_12B} is switched on but isn't in {}: it is left out", cfg.model_dir.display()));
    let own = [(cfg.own_rewriter.as_ref(), "rewriter"), (cfg.own_grammar.as_ref().filter(|_| cfg.grammar_12b), "grammar model")].into_iter().filter_map(|(path, what)| {
        let path = path?;
        let why = if !path.is_file() { "isn't there" } else if !preset_holds(path) { "has a # or ; in its path" } else { return None };
        Some(format!("Your own {what} ({}) {why}: it is left out", path.display()))
    });
    twelve.into_iter().chain(own).collect()
}

/// llama-server's log file, empty. The last run's is kept beside it as `.old` (a restart is often after a failure; the log was lost).
/// ponytail: the log isn't capped within a run (llama-server writes to it directly); cap it through a pipe if one grows too big.
fn open_log(path: &std::path::Path) -> io::Result<File> {
    if path.exists() {
        let mut old = path.as_os_str().to_owned();
        old.push(".old");
        let _ = fs::rename(path, old); // replaces an older .old; if it fails, the log is truncated as before
    }
    File::create(path)
}

/// What holds the port, from its answer to the /models probe (not a llama-server we can use): llama-server's own refusals are named
/// (401 with its authentication error: its own API key; 503 with its unavailable error: still loading), anything else is taken.
fn port_holder(port: u16, reply: &io::Result<(u16, Vec<u8>)>) -> StartError {
    let says = |body: &[u8], what: &str| String::from_utf8_lossy(body).contains(what);
    match reply {
        Ok((401, body)) if says(body, "authentication_error") => StartError::PortKeyed(port),
        Ok((503, body)) if says(body, "unavailable_error") => StartError::PortLoading(port),
        _ => StartError::PortTaken(port),
    }
}

/// Why the gate couldn't listen on the port: PermissionDenied is a port Windows keeps back (Hyper-V, WSL, Docker reserve ranges), the rest is a taken port.
fn bind_error(port: u16, e: &io::Error) -> StartError {
    if e.kind() == io::ErrorKind::PermissionDenied { StartError::PortDenied(port) } else { StartError::PortTaken(port) }
}

/// Managed: we started llama-server and the gate. External: the writer's own llama-server already owned the port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Managed,
    External,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub mode: Mode,
    /// (id, state): `loaded`, `loading`, `unloaded` or `failed` (as the router says; HF-cache entries left out). None when
    /// llama-server didn't answer within 5 s (dead, or busy): `Supervisor::exited` tells the two apart.
    pub models: Option<Vec<(String, String)>>,
}

#[derive(Debug)]
pub enum StartError {
    PortTaken(u16),
    /// The port is held by a llama-server that answers 401: it has its own API key, which Nitpicky doesn't have.
    PortKeyed(u16),
    /// The port is held by a llama-server that is still loading its model (503).
    PortLoading(u16),
    /// Windows doesn't let this program listen on the port (PermissionDenied: it is in a range Windows or Hyper-V keeps back).
    PortDenied(u16),
    NoLlamaServer,
    NoRewriter(PathBuf),
    /// llama-server is older than build `MIN_QWEN35_BUILD`, which the 2B and the 4B rewriters need (build, file name).
    OldLlama(u32, &'static str),
    Spawn(String),
    NotReady(String),
    BadModelDir(PathBuf),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            StartError::PortTaken(p) => write!(f, "port {p} is taken by another program (not a llama-server)"),
            StartError::PortKeyed(p) => write!(f, "port {p} is held by a llama-server that needs its own API key, which Nitpicky doesn't have: stop it, or start it without --api-key"),
            StartError::PortLoading(p) => write!(f, "port {p} is held by a llama-server that is still loading its model: try again in a moment"),
            StartError::PortDenied(p) => write!(f, "Windows doesn't allow port {p} (it is in a reserved range: see `netsh interface ipv4 show excludedportrange protocol=tcp`); pick another port"),
            StartError::NoLlamaServer => write!(f, "llama-server wasn't found. Run Nitpicky's setup again to put it back, or install llama.cpp"),
            StartError::NoRewriter(p) => write!(f, "the rewriter model is missing: {}", p.display()),
            StartError::OldLlama(build, file) => write!(
                f,
                "this llama-server (build {build}) is too old to load {file}: it needs build {MIN_QWEN35_BUILD} or newer. Update llama.cpp, or set llama_server to a newer one."
            ),
            StartError::Spawn(e) => write!(f, "llama-server couldn't be started: {e}"),
            StartError::NotReady(e) => write!(f, "llama-server didn't get ready: {e}"),
            StartError::BadModelDir(p) => write!(f, "the model folder can't contain # or ; (llama-server's preset cuts the path there): {}", p.display()),
        }
    }
}

/// A running (or reused) llama-server. Stopping or dropping it stops the gate, then kills llama-server and its model processes.
pub struct Supervisor {
    mode: Mode,
    /// Where llama-server itself listens: the private port (Managed) or the public one (External).
    upstream: u16,
    /// llama-server's API key for this run (Managed mode only).
    key: Option<String>,
    gate: Option<Gate>,
    /// The router (Managed mode). Behind a Mutex so `exited` can `try_wait` through `&self` (the Supervisor is shared by threads).
    child: Mutex<Option<Child>>,
    /// llama-server's log (Managed mode; empty in External mode).
    log: PathBuf,
    /// The 12B is in the preset (Managed mode only: `has_12b`).
    twelve_b: bool,
    /// Models switched on whose files are missing, so left out of the preset (`left_out`).
    notices: Vec<String>,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Supervisor {
    pub fn start(cfg: ServerConfig) -> Result<Supervisor, StartError> {
        Supervisor::start_with(cfg, None)
    }

    /// `start`, plus a handler for the gate's local routes (`/nitpicky/correct`, `/nitpicky/careful`). Only a Managed gate has
    /// them: in External mode the writer's own llama-server owns the port and there is no gate of ours, so `local` is dropped.
    pub fn start_with(cfg: ServerConfig, local: Option<Arc<dyn Local>>) -> Result<Supervisor, StartError> {
        // No connection (refused, or the 1 s connect timeout: Windows takes ~2 s to refuse) = free. A connection = something holds
        // the port (on 127.0.0.1 or 0.0.0.0), and only llama-server's /models JSON within the deadline makes it ours to use.
        if let Ok(s) = connect(cfg.port) {
            return match exchange(s, cfg.port, "GET", "/models", "", None, PROBE_TIME) {
                Ok((200, body)) if parse_models(&body).is_some() => {
                    Ok(Supervisor { mode: Mode::External, upstream: cfg.port, key: None, gate: None, child: Mutex::new(None), log: PathBuf::new(), twelve_b: false, notices: vec![], #[cfg(windows)] job: None })
                }
                other => Err(port_holder(cfg.port, &other)),
            };
        }
        if cfg.model_dir.to_string_lossy().contains(['#', ';']) {
            return Err(StartError::BadModelDir(cfg.model_dir.clone())); // the preset's INI parser would cut the path there
        }
        let writer = rewriter(&cfg);
        let writes = writer.path.is_file();
        if !writes && !twelve_b_in(&cfg) {
            return Err(StartError::NoRewriter(writer.path));
        }
        // Build 12144 can't load Qwen3.5, and says so only in its log: tell the writer why before anything starts.
        let exe = cfg.llama_server.clone().unwrap_or_else(|| "llama-server".into());
        if let Some(build) = llama_build(&exe).filter(|b| *b < MIN_QWEN35_BUILD && writes && writer.id != OWN_REWRITER) {
            return Err(StartError::OldLlama(build, rewriter_file(&cfg)));
        }
        let io_err = |e: io::Error| StartError::Spawn(e.to_string());
        fs::create_dir_all(&cfg.state_dir).map_err(io_err)?;
        let ini = cfg.state_dir.join("preset.ini");
        fs::write(&ini, preset_ini(&cfg)).map_err(io_err)?;
        let private = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(io_err)?.port();
        let log_path = cfg.state_dir.join("llama-server.log");
        let log = open_log(&log_path).map_err(io_err)?;
        // The private ports are plain loopback ports any web page could scan; llama-server answers any Origin. The key (by env,
        // so it isn't in argv or /models' status.args) makes the router and every model process it starts answer 401 without it.
        let key = api_key().map_err(io_err)?;
        let mut command = Command::new(cfg.llama_server.clone().unwrap_or_else(|| "llama-server".into()));
        // Started from the Tauri app (a GUI process), a console program gets its own visible console window, and closing it
        // kills llama-server: CREATE_NO_WINDOW. From a console (nitpicky-serve) it changes nothing visible.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let child = command
            .arg("--models-preset")
            .arg(&ini)
            .args(["--host", "127.0.0.1", "--port", &private.to_string(), "--no-slots", "--models-max", "3"])
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(io_err)?)
            .stderr(log)
            .spawn()
            .map_err(|e| if e.kind() == io::ErrorKind::NotFound { StartError::NoLlamaServer } else { io_err(e) })?;
        // The router starts model processes only on a load, after this, so they are all born inside the job.
        // ponytail: llama-server runs outside the job for the microseconds until here; CREATE_SUSPENDED would close that gap.
        #[cfg(windows)]
        let job = job::Job::hold(&child);
        // From here an early return drops `sup`, which kills llama-server.
        #[allow(unused_mut)] // set only on Windows
        let mut sup = Supervisor {
            mode: Mode::Managed,
            upstream: private,
            key: Some(key.clone()),
            gate: None,
            child: Mutex::new(Some(child)),
            log: log_path.clone(),
            twelve_b: twelve_b_in(&cfg),
            notices: left_out(&cfg),
            #[cfg(windows)]
            job: None,
        };
        #[cfg(windows)]
        {
            sup.job = Some(job.map_err(io_err)?);
        }
        let started = Instant::now();
        while !matches!(http(private, "GET", "/health", "", Some(&key), Duration::from_secs(2)), Ok((200, _))) {
            if let Some(why) = sup.exited() {
                return Err(StartError::NotReady(format!("llama-server exited: {why}")));
            }
            if started.elapsed() > READY_TIME {
                return Err(StartError::NotReady(format!("no answer within {} s: {}", READY_TIME.as_secs(), last_line(&log_path))));
            }
            thread::sleep(Duration::from_millis(100));
        }
        let listen = SocketAddr::from(([127, 0, 0, 1], cfg.port));
        let upstream = SocketAddr::from(([127, 0, 0, 1], private));
        let policy = Policy { port: cfg.port, extra_origins: vec![] };
        let gate = Gate::start_with(listen, upstream, policy, Limits::default(), Some(key.clone()), local);
        sup.gate = Some(gate.map_err(|e| bind_error(cfg.port, &e))?);
        // The router answers at once and loads in the background; a failed load shows in status().
        if writes {
            let _ = http(private, "POST", "/models/load", &serde_json::json!({ "model": writer.id }).to_string(), Some(&key), Duration::from_secs(5));
        }
        // A 12B put on a graphics card is loaded now too, so a card that can't hold it shows (`start_on_cards`) before the first check, not during it.
        if let Some(m) = grammar(&cfg).filter(|m| cfg.grammar_device.is_some() && m.path.is_file()) {
            let _ = http(private, "POST", "/models/load", &serde_json::json!({ "model": m.id }).to_string(), Some(&key), Duration::from_secs(5));
        }
        Ok(sup)
    }

    /// Whether this server's gate can answer with the 12B: it is configured and its file is there (Managed mode; the writer's own
    /// llama-server has no gate of ours). Whether it then loads shows in `status`.
    pub fn has_12b(&self) -> bool {
        self.twelve_b
    }

    /// What was left out at the start: a model that is switched on but whose file is missing (Managed mode; empty otherwise).
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// Known at the start, unlike the rest of `status` (an HTTP call).
    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn status(&self) -> Status {
        let models = match http(self.upstream, "GET", "/models", "", self.key.as_deref(), Duration::from_secs(5)) {
            Ok((200, body)) => parse_models(&body),
            _ => None,
        };
        Status { mode: self.mode, models }
    }

    /// Loads a model of the router's list now, not with its first request (Managed mode). Answers at once; `status` tells how it went.
    pub fn load(&self, id: &str) {
        let _ = http(self.upstream, "POST", "/models/load", &serde_json::json!({ "model": id }).to_string(), self.key.as_deref(), Duration::from_secs(5));
    }

    /// Why llama-server is gone, once it has exited on its own: its exit status and the log's last line. None while it runs, and
    /// always in External mode (not ours to watch). The gate can only answer 502 after this, so the app should say so and stop.
    pub fn exited(&self) -> Option<String> {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let status = child.as_mut()?.try_wait().ok()??;
        Some(format!("{} ({status})", last_line(&self.log)))
    }

    /// The router's process id (Managed mode only).
    pub fn llama_server_pid(&self) -> Option<u32> {
        self.child.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(Child::id)
    }

    pub fn stop(self) {} // Drop does the work

    /// `stop` for quitting: the gate is closed and llama-server and its model processes are killed (the Job Object), but not waited for.
    /// The port is the gate's, and is free on return.
    pub fn abandon(mut self) {
        self.gate.take();
        #[cfg(windows)]
        self.job.take();
        if let Some(mut child) = self.child.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.gate.take();
        #[cfg(windows)]
        self.job.take(); // closing the job kills the router and every model process it started
        if let Some(mut child) = self.child.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The gate alone on `port`, when no llama-server could start: the local routes work without one (`Gate::bare`). Drop it before
/// the next `Supervisor::start_with` on the port. PortTaken when anything holds it (looked for first, as in `start_with`).
pub fn bare_gate(port: u16, local: Arc<dyn Local>) -> Result<Gate, StartError> {
    if connect(port).is_ok() {
        return Err(StartError::PortTaken(port));
    }
    let listen = SocketAddr::from(([127, 0, 0, 1], port));
    Gate::bare(listen, Policy { port, extra_origins: vec![] }, local).map_err(|e| bind_error(port, &e))
}

/// The build number in `llama-server --version`'s text ("version: 1.1.0-dev (build 12855, commit 9a278b02b)").
fn parse_build(text: &str) -> Option<u32> {
    let rest = &text[text.find("build ")? + "build ".len()..];
    rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
}

/// The build of the llama-server at `exe`, or None when it can't be told (not found, no such line): then nothing is refused.
pub fn llama_build(exe: &std::path::Path) -> Option<u32> {
    let mut command = Command::new(exe);
    command.arg("--version");
    parse_build(&output_within(command, Duration::from_secs(5))?)
}

/// What `command` prints (stdout then stderr) if it ends within `time`; None if it can't start, or is killed for taking longer. Windows' own
/// programs answer in its code page, so bytes that aren't UTF-8 are replaced, not refused.
pub fn output_within(mut command: Command, time: Duration) -> Option<String> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + time;
    while child.try_wait().ok()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut out = vec![];
    child.stdout.take()?.read_to_end(&mut out).ok()?;
    child.stderr.take()?.read_to_end(&mut out).ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// The models a llama-server `/models` reply lists, or None if it isn't one (no `data` array). A router marks a model whose
/// load failed with `status.failed: true` (value stays `unloaded`); a plain llama-server has no status: its one model is loaded.
fn parse_models(body: &[u8]) -> Option<Vec<(String, String)>> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let models = v.get("data")?.as_array()?.iter().filter(|m| m["source"] != "cache").filter_map(|m| {
        let status = &m["status"];
        let state = if status["failed"] == true { "failed" } else { status["value"].as_str().unwrap_or("loaded") };
        Some((m["id"].as_str()?.to_string(), state.to_string()))
    });
    Some(models.collect())
}

/// Connects to 127.0.0.1:`port` within 1 s (a listener on loopback accepts at once).
fn connect(port: u16) -> io::Result<TcpStream> {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1))
}

/// One request to 127.0.0.1:`port`, see `exchange`.
fn http(port: u16, method: &str, path: &str, body: &str, key: Option<&str>, time: Duration) -> io::Result<(u16, Vec<u8>)> {
    exchange(connect(port)?, port, method, path, body, key, time)
}

/// Sends one request with `Connection: close` (and the API key, if any) and reads the reply to the close: (status, body), a
/// chunked body decoded. The whole reply must arrive within `time` (TimedOut) and be at most MAX_REPLY bytes (InvalidData),
/// so a server that trickles or floods can't hold the caller.
fn exchange(mut s: TcpStream, port: u16, method: &str, path: &str, body: &str, key: Option<&str>, time: Duration) -> io::Result<(u16, Vec<u8>)> {
    let deadline = Instant::now() + time;
    s.set_write_timeout(Some(time))?;
    let auth = key.map(|k| format!("Authorization: Bearer {k}\r\n")).unwrap_or_default();
    // One write: a server that reads once and closes would otherwise reset the connection over the unread rest.
    let request = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    s.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no whole reply in time"));
        }
        s.set_read_timeout(Some(left))?;
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) if raw.len() + n > MAX_REPLY => return Err(io::Error::new(io::ErrorKind::InvalidData, "reply over 1 MiB")),
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not an HTTP reply");
    let end = find(&raw, b"\r\n\r\n").ok_or_else(bad)?;
    let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
    let code = head.strip_prefix("http/1.").and_then(|h| h.get(2..5)).and_then(|c| c.parse().ok()).ok_or_else(bad)?;
    let body = raw.split_off(end + 4);
    let chunked = head.lines().any(|l| l.strip_prefix("transfer-encoding:").is_some_and(|v| v.trim() == "chunked"));
    Ok((code, if chunked { dechunk(&body).ok_or_else(bad)? } else { body }))
}

/// A fresh API key: 32 bytes from the OS's cryptographic RNG, as 64 hex digits.
fn api_key() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    #[cfg(windows)]
    {
        use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
        // SAFETY: the buffer is ours and its length is passed with it.
        let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
        if status != 0 {
            return Err(io::Error::other(format!("BCryptGenRandom failed: NTSTATUS {status:#x}")));
        }
    }
    #[cfg(not(windows))]
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn last_line(log: &std::path::Path) -> String {
    let text = fs::read(log).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("(empty log)").trim().to_string()
}

#[cfg(windows)]
mod job {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// A Job Object with KILL_ON_JOB_CLOSE. Its handle isn't inheritable, so only this process holds it: when the process ends
    /// for any reason (taskkill /F, a crash), Windows closes the handle and kills every process in the job.
    pub struct Job(HANDLE);

    // A kernel handle may be used and closed from any thread.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn hold(child: &std::process::Child) -> io::Result<Job> {
            // SAFETY: plain Win32 calls on a handle this struct owns; `info` outlives the call that reads it.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Job(handle);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
                if SetInformationJobObject(handle, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size) == 0
                    || AssignProcessToJobObject(handle, child.as_raw_handle() as HANDLE) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn cfg(dir: &std::path::Path) -> ServerConfig {
        serde_json::from_value(serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "threads": 12})).unwrap()
    }

    /// A port nothing listens on, for a test whose start must find its port free. Not one bound to 0 and then freed: a parallel test
    /// (a gate, a fake llama-server) can be handed that number at once, and `start` then finds the port taken. Binding to 0 never
    /// hands out a number this low, and nothing here listens on it.
    const UNUSED_PORT: u16 = 1;

    fn folder(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-preset-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("models")).unwrap();
        for f in files {
            fs::write(dir.join("models").join(f), "").unwrap();
        }
        dir
    }

    const ALL: [&str; 4] = [
        "nitpicky-rewriter-2b.Q8_0.gguf",
        "nitpicky-rewriter-4b-rs4d.Q8_0.gguf",
        "nitpicky-grammar-12b.Q4_K_M.gguf",
        "nitpicky-rewriter-2b.Q8_0.gguf",
    ];

    fn section(dir: &std::path::Path, file: &str, spec: bool) -> String {
        section_on(dir, file, spec, None)
    }

    /// `section` on a Vulkan device (None: `device = none`, the processor).
    fn section_on(dir: &std::path::Path, file: &str, spec: bool, device: Option<&str>) -> String {
        let id = file.strip_suffix(".gguf").unwrap();
        let (slots, ctx) = if file.contains("rewriter") { (4, 8192) } else { (1, 4096) };
        let device = device.map_or("device = none\n".to_string(), |d| format!("device = {d}\nn-gpu-layers = 999\n"));
        let mut s = format!("[{id}]\nmodel = {}\n{device}parallel = {slots}\nctx-size = {ctx}\nthreads = 12\n", dir.join("models").join(file).display());
        if slots == 4 {
            s += "cache-ram = 0\n";
        }
        if spec {
            s += "spec-type = ngram-simple\nspec-ngram-simple-size-n = 2\nspec-ngram-simple-size-m = 16\n";
        }
        s
    }

    /// A person's own file is listed under an id the apps already look for, in our model's place and with its limits.
    #[test]
    fn an_own_file_takes_our_models_place() {
        let dir = folder("own", &ALL);
        let own = dir.join("My mödels [v2]").join("Some model.gguf");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, "").unwrap();
        let ours = |file: &str, id: &str, spec| section(&dir, file, spec).replace(&format!("[{}]", file.trim_end_matches(".gguf")), &format!("[{id}]")).replace(&dir.join("models").join(file).display().to_string(), &own.display().to_string());
        let mut c = cfg(&dir);
        c.own_rewriter = Some(own.clone());
        let rewriter = ours(ALL[0], OWN_REWRITER, false);
        assert_eq!(preset_ini(&c), rewriter);
        (c.own_grammar, c.grammar_12b) = (Some(own.clone()), true);
        assert_eq!(preset_ini(&c), [rewriter.clone(), ours(ALL[2], OWN_GRAMMAR, true)].join("\n"));
        assert!(twelve_b_in(&c) && left_out(&c).is_empty());
        c.grammar_12b = false;
        assert_eq!(preset_ini(&c), rewriter, "the switch still decides");
    }

    /// One that is gone, or whose path the preset can't hold: the 2B rewrites, no second grammar model runs, and the notices say so.
    #[test]
    fn an_own_file_that_cannot_be_used_is_left_out() {
        let dir = folder("own-gone", &ALL);
        for name in ["gone.gguf", "a;b.gguf", "a#b.gguf"] {
            let own = dir.join(name);
            if name != "gone.gguf" {
                fs::write(&own, "").unwrap();
            }
            let mut c = cfg(&dir);
            (c.own_rewriter, c.own_grammar, c.grammar_12b) = (Some(own.clone()), Some(own), true);
            assert_eq!(preset_ini(&c), section(&dir, ALL[0], false), "{name}");
            assert!(!twelve_b_in(&c), "{name}");
            assert_eq!(left_out(&c).iter().filter(|n| n.contains(name)).count(), 2, "{name}: {:?}", left_out(&c));
        }
    }

    #[test]
    fn an_own_model_that_fails_on_its_card_goes_back_to_the_processor() {
        let dir = folder("own-card", &ALL);
        let own = dir.join("own.gguf");
        fs::write(&own, "").unwrap();
        let mut c = cfg(&dir);
        (c.own_rewriter, c.own_grammar, c.grammar_12b) = (Some(own.clone()), Some(own), true);
        (c.rewriter_device, c.grammar_device) = (Some("Vulkan0".into()), Some("Vulkan0".into()));
        let failed = |id: &str| without_failed_cards(&c, &[(id.to_string(), "failed".to_string())]).map(|f| (f.grammar, f.rewriter));
        assert_eq!((failed(OWN_REWRITER), failed(OWN_GRAMMAR), failed("nitpicky-rewriter-2b.Q8_0")), (Some((false, true)), Some((true, false)), None));
    }

    #[test]
    fn the_rewriters_have_their_own_thread_count() {
        let dir = folder("rewriter-threads", &ALL);
        let mut c = cfg(&dir);
        (c.grammar_12b, c.rewriter, c.rewriter_threads) = (true, Rewriter::Large, Some(6));
        let ini = preset_ini(&c);
        assert!(ini.contains(&section(&dir, ALL[1], false).replace("threads = 12", "threads = 6")), "{ini}");
        assert!(ini.contains(&section(&dir, ALL[2], true)), "the 12B keeps the server's count: {ini}");
        c.rewriter_threads = None;
        assert!(preset_ini(&c).contains(&section(&dir, ALL[1], false)), "none given: the server's count");
    }

    #[test]
    fn config_defaults() {
        let c: ServerConfig = serde_json::from_value(serde_json::json!({"model_dir": "m", "state_dir": "s"})).unwrap();
        assert_eq!((c.port, c.rewriter, c.grammar_12b, c.llama_server.is_none()), (8080, Rewriter::Mid, false, true));
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        assert_eq!(c.threads, cpus.saturating_sub(4).max(1));
    }

    /// The Humanizer was removed: a config that still carries its switch loads, and the key is ignored.
    #[test]
    fn config_with_the_old_humanizer_key_still_loads() {
        let c: ServerConfig = serde_json::from_value(serde_json::json!({"model_dir": "m", "state_dir": "s", "humanizer": true})).unwrap();
        assert_eq!((c.port, c.grammar_12b), (8080, false));
    }

    #[test]
    fn rs2b_is_the_default_rewriter() {
        let dir = folder("default", &ALL);
        assert_eq!(Rewriter::default(), Rewriter::Mid);
        assert_eq!(preset_ini(&cfg(&dir)), section(&dir, ALL[3], false), "the 2B is the default rewriter");
    }

    #[test]
    fn rs4d_is_the_opt_in() {
        let dir = folder("2b", &ALL);
        let mut c = cfg(&dir);
        c.rewriter = serde_json::from_value(serde_json::json!("4b")).unwrap();
        assert_eq!((c.rewriter, preset_ini(&c)), (Rewriter::Large, section(&dir, ALL[1], false)));
    }

    #[test]
    fn the_dropped_1_7b_is_the_2b() {
        let dir = folder("1.7b", &ALL);
        let mut c = cfg(&dir);
        c.rewriter = serde_json::from_value(serde_json::json!("1.7b")).unwrap();
        assert_eq!((c.rewriter, preset_ini(&c)), (Rewriter::Mid, section(&dir, ALL[3], false)), "its file, still on disk, is never loaded");
        assert!(preset_ini(&c).contains("parallel = 4"), "the rewriters get four slots");
        assert_eq!(rewriter_file_named("1.7b"), REWRITER_2B);
    }

    #[test]
    fn preset_rewriter_then_12b_in_order() {
        let dir = folder("all", &ALL);
        let mut c = cfg(&dir);
        c.grammar_12b = true;
        let want = [section(&dir, ALL[3], false), section(&dir, ALL[2], true)].join("\n");
        assert_eq!(preset_ini(&c), want);
    }

    /// Each section goes on the device its own switch names (the 12B by the grammar switch, the rewriter by the
    /// rewriter switch); a switch that is off keeps `device = none`, the processor.
    #[test]
    fn preset_ini_puts_each_section_on_its_own_device() {
        let dir = folder("devices", &ALL);
        for (grammar, rewriter) in [(None, None), (Some("Vulkan1"), None), (None, Some("Vulkan0")), (Some("Vulkan1"), Some("Vulkan0"))] {
            let mut c = cfg(&dir);
            c.grammar_12b = true;
                c.grammar_device = grammar.map(String::from);
            c.rewriter_device = rewriter.map(String::from);
            let want = [section_on(&dir, ALL[3], false, rewriter), section_on(&dir, ALL[2], true, grammar)].join("\n");
            assert_eq!(preset_ini(&c), want, "grammar {grammar:?}, rewriter {rewriter:?}");
        }
        // The default config has no device: every section stays on the processor (the Vulkan build gives wrong results with -ngl 0).
        let c = cfg(&dir);
        assert_eq!((c.grammar_device, c.rewriter_device), (None, None));
        assert!(!preset_ini(&cfg(&dir)).contains("n-gpu-layers"));
    }

    /// A card's own name beats a longer name that merely contains it (two adapters in one list).
    #[test]
    fn an_exact_name_match_wins_over_one_that_contains_it() {
        let devices = vec![("Vulkan0".to_string(), "Intel(R) Arc(TM) 140T GPU (16GB)".to_string()), ("Vulkan1".to_string(), "Intel(R) Arc(TM) 140T GPU".to_string())];
        assert_eq!(match_card("Intel(R) Arc(TM) 140T GPU", &devices).as_deref(), Some("Vulkan1"));
        assert_eq!(match_card("Intel(R) Arc(TM) 140T GPU (16GB)", &devices).as_deref(), Some("Vulkan0"));
        assert_eq!(match_card("NVIDIA GeForce RTX 4060", &devices), None, "another card is no match");
        assert_eq!(match_card("Intel Arc(TM) 140T GPU", &devices[..1]).as_deref(), Some("Vulkan0"), "still contained, with nothing better");
    }

    fn states(list: &[(&str, &str)]) -> Option<Vec<(String, String)>> {
        Some(list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect())
    }

    /// A model put on a card that fails to load is put back on the processor: its section's device is dropped, the other section's kept, and
    /// the writer is told which section.
    #[test]
    fn a_model_the_card_could_not_load_goes_back_to_the_processor() {
        let dir = folder("cards", &ALL);
        let mut c = cfg(&dir);
        c.grammar_12b = true;
        (c.grammar_device, c.rewriter_device) = (Some("Vulkan0".into()), Some("Vulkan0".into()));
        let ok = states(&[("nitpicky-rewriter-2b.Q8_0", "loaded"), ("nitpicky-grammar-12b.Q4_K_M", "loaded")]);
        assert!(without_failed_cards(&c, &ok.clone().unwrap()).is_none());
        let bad = states(&[("nitpicky-rewriter-2b.Q8_0", "loaded"), ("nitpicky-grammar-12b.Q4_K_M", "failed")]).unwrap();
        let back = without_failed_cards(&c, &bad).unwrap();
        assert_eq!((back.cfg.grammar_device.clone(), back.cfg.rewriter_device.clone(), back.grammar, back.rewriter), (None, Some("Vulkan0".to_string()), true, false));
        let both = states(&[("nitpicky-rewriter-2b.Q8_0", "failed")]).unwrap();
        let back = without_failed_cards(&c, &both).unwrap();
        assert_eq!((back.cfg.rewriter_device.is_none(), back.cfg.grammar_device.is_some(), back.rewriter), (true, true, true));
        // a model that was on the processor failing is no card's doing
        c.rewriter_device = None;
        assert!(without_failed_cards(&c, &both).is_none());
    }

    /// The restart. A start whose card failed is stopped and started again with the failed device dropped, and the note says which section;
    /// a start with no card, or whose models loaded, is the one start.
    #[test]
    fn start_on_cards_starts_again_without_the_card_that_failed() {
        let dir = folder("restart", &ALL);
        let mut c = cfg(&dir);
        c.rewriter_device = Some("Vulkan0".into());
        let flags = |f: &Option<CardFallback>| f.as_ref().map_or((false, false), |f| (f.grammar, f.rewriter));
        let started = std::cell::RefCell::new(Vec::<Option<String>>::new());
        let start = |cfg: &ServerConfig| -> Result<Option<String>, StartError> {
            started.borrow_mut().push(cfg.rewriter_device.clone());
            Ok(cfg.rewriter_device.clone())
        };
        // the first start (on the card) answers failed, the second (processor) loaded
        let models = |on: &Option<String>| if on.is_some() { states(&[("nitpicky-rewriter-2b.Q8_0", "failed")]) } else { states(&[("nitpicky-rewriter-2b.Q8_0", "loaded")]) };
        let (got, fell) = start_on_cards(c.clone(), &start, &models, Duration::from_secs(1), Duration::from_millis(1));
        assert_eq!(got.unwrap(), None);
        assert_eq!(*started.borrow(), [Some("Vulkan0".to_string()), None]);
        assert_eq!(flags(&fell), (false, true));
        // still loading for a while, then loaded: one start
        started.borrow_mut().clear();
        let polls = std::cell::Cell::new(0);
        let slow = |_: &Option<String>| { polls.set(polls.get() + 1); states(&[("nitpicky-rewriter-2b.Q8_0", if polls.get() < 3 { "loading" } else { "loaded" })]) };
        let (got, fell) = start_on_cards(c.clone(), &start, &slow, Duration::from_secs(1), Duration::from_millis(1));
        assert_eq!((got.unwrap(), started.borrow().len(), flags(&fell)), (Some("Vulkan0".to_string()), 1, (false, false)));
        assert!(polls.get() >= 3, "it waited for the load to finish");
        // no card asked for: the models aren't even asked about
        started.borrow_mut().clear();
        c.rewriter_device = None;
        let never = |_: &Option<String>| -> Option<Vec<(String, String)>> { panic!("asked") };
        let (got, fell) = start_on_cards(c, &start, &never, Duration::from_secs(1), Duration::from_millis(1));
        assert_eq!((got.unwrap(), started.borrow().len(), flags(&fell)), (None, 1, (false, false)));
    }

    /// `llama-server --list-devices` as build 13132 prints it, and a shorter sample.
    #[test]
    fn list_devices_output_is_parsed() {
        let real = "load_backend: loaded RPC backend from C:\\x\\ggml-rpc.dll\nAvailable devices:\n  Vulkan0: Intel(R) Arc(TM) 140T GPU (16GB) (18384 MiB, 17616 MiB free)\n";
        assert_eq!(parse_devices(real), [("Vulkan0".to_string(), "Intel(R) Arc(TM) 140T GPU (16GB)".to_string())]);
        let two = "Available devices:\n  Vulkan0: NVIDIA GeForce RTX 4060 (8188 MiB, 7000 MiB free)\n  Vulkan1: Intel(R) Arc(TM) 140T GPU (16 GB) (15000 MiB, 14000 MiB free)\n  CPU: 13th Gen Intel(R) Core(TM) i7 (32000 MiB, 20000 MiB free)\n";
        assert_eq!(parse_devices(two).iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["Vulkan0", "Vulkan1"], "only Vulkan devices, never the CPU entry");
        assert_eq!(parse_devices(two)[1].1, "Intel(R) Arc(TM) 140T GPU (16 GB)");
        // A CPU-only build lists none; garbage lists none.
        assert!(parse_devices("Available devices:\n").is_empty() && parse_devices("").is_empty() && parse_devices("error: unknown argument").is_empty());
    }

    /// The list is asked for once per llama-server binary and graphics driver, not at every Settings visit; an empty
    /// list (no llama-server yet, a CPU build) is asked for again, and another driver or another file is another entry.
    #[test]
    fn the_device_list_is_asked_for_once_per_binary_and_driver() {
        let asked = std::cell::Cell::new(0);
        let asked = &asked;
        let list = |ids: &'static [&'static str]| {
            move || {
                asked.set(asked.get() + 1);
                ids.iter().map(|i| (i.to_string(), "Card".to_string())).collect::<Vec<_>>()
            }
        };
        let bin = std::path::Path::new("a-llama-server-that-is-not-there-1");
        assert_eq!(cached_devices(bin, "drv1", list(&["Vulkan0"])).len(), 1);
        assert_eq!(cached_devices(bin, "drv1", list(&["Vulkan0"])).len(), 1);
        assert_eq!(asked.get(), 1, "the second visit asks nothing");
        cached_devices(bin, "drv2", list(&["Vulkan0"]));
        assert_eq!(asked.get(), 2, "a new driver asks again");
        cached_devices(std::path::Path::new("a-llama-server-that-is-not-there-2"), "drv1", list(&["Vulkan0"]));
        assert_eq!(asked.get(), 3, "another binary asks again");
        let none = std::path::Path::new("a-llama-server-that-is-not-there-3");
        cached_devices(none, "drv1", list(&[]));
        cached_devices(none, "drv1", list(&[]));
        assert_eq!(asked.get(), 5, "an empty list is not kept");
    }

    /// Runs the llama-server on PATH (or NITPICKY_TEST_LLAMA): lists this computer's Vulkan devices. `--ignored --nocapture`.
    #[test]
    #[ignore = "runs the real llama-server --list-devices"]
    fn vulkan_devices_on_this_computer() {
        let llama = std::env::var("NITPICKY_TEST_LLAMA").unwrap_or_else(|_| "llama-server".into());
        let devices = vulkan_devices(std::path::Path::new(&llama));
        println!("{devices:?}");
        assert!(!devices.is_empty(), "no Vulkan device listed");
    }

    #[test]
    fn a_card_is_matched_to_a_vulkan_device_by_name() {
        let devices = vec![("Vulkan0".to_string(), "NVIDIA GeForce RTX 4060".to_string()), ("Vulkan1".to_string(), "Intel(R) Arc(TM) 140T GPU (16GB)".to_string())];
        // DXGI names the card "Intel(R) Arc(TM) 140T GPU (16GB)" or without the size; (R) and (TM) and case don't matter; containment either way.
        assert_eq!(match_card("Intel(R) Arc(TM) 140T GPU", &devices), Some("Vulkan1".to_string()));
        assert_eq!(match_card("intel arc 140t gpu (16gb)", &devices), Some("Vulkan1".to_string()));
        assert_eq!(match_card("NVIDIA GeForce RTX 4060 Laptop GPU", &devices), Some("Vulkan0".to_string()));
        assert_eq!(match_card("AMD Radeon RX 7600", &devices), None, "llama.cpp can't use a card it doesn't list");
        assert_eq!(match_card("", &devices), None);
        assert_eq!(match_card("Intel(R) Arc(TM) 140T GPU", &[]), None);
    }

    #[test]
    fn preset_4b_with_the_12b() {
        let dir = folder("4b", &ALL);
        let mut c = cfg(&dir);
        c.rewriter = serde_json::from_value(serde_json::json!("4b")).unwrap();
        assert_eq!(c.rewriter, Rewriter::Large);
        c.grammar_12b = true;
        assert_eq!(preset_ini(&c), [section(&dir, ALL[1], false), section(&dir, ALL[2], true)].join("\n"));
    }

    #[test]
    fn the_12b_is_there_only_when_configured_and_present() {
        let (with, without) = (folder("12b-there", &ALL), folder("12b-missing", &[ALL[0]]));
        for (dir, on, want) in [(&with, true, true), (&with, false, false), (&without, true, false)] {
            let mut c = cfg(dir);
            c.grammar_12b = on;
            assert_eq!(twelve_b_in(&c), want, "{on}");
            assert_eq!(twelve_b_in(&c), preset_ini(&c).contains("nitpicky-grammar-12b"));
        }
    }

    #[test]
    fn preset_skips_missing_files() {
        let dir = folder("missing", &[ALL[3]]);
        let mut c = cfg(&dir);
        c.grammar_12b = true;
        assert_eq!(preset_ini(&c), section(&dir, ALL[3], false));
    }

    /// A grammar model alone is enough to start (a writer who uses only their own one has none of our rewriters): it gets past the rewriter check.
    #[test]
    fn a_grammar_model_alone_can_start() {
        let dir = folder("grammaronly", &[]);
        std::fs::write(dir.join("mine.gguf"), "").unwrap();
        let mut c = cfg(&dir);
        (c.port, c.grammar_12b, c.own_grammar, c.llama_server) = (UNUSED_PORT, true, Some(dir.join("mine.gguf")), Some(dir.join("no-such-llama-server.exe")));
        let why = Supervisor::start(c).err().expect("there is no llama-server there");
        assert!(!matches!(why, StartError::NoRewriter(_)), "{why}");
    }

    #[test]
    fn missing_rewriter_is_no_rewriter() {
        let dir = folder("norewriter", &[ALL[2]]);
        let mut c = cfg(&dir);
        c.port = UNUSED_PORT;
        match Supervisor::start(c) {
            Err(StartError::NoRewriter(p)) => assert_eq!(p, dir.join("models").join(ALL[3])),
            Err(e) => panic!("expected NoRewriter, got {e}"),
            Ok(_) => panic!("expected NoRewriter, got a supervisor"),
        }
        assert!(!dir.join("state").join("preset.ini").exists(), "nothing written");
    }

    #[test]
    fn unknown_rewriter_rejected_at_load() {
        for bad in ["3b", "4B", "2B", "", "1.7"] {
            let r: Result<ServerConfig, _> = serde_json::from_value(serde_json::json!({"model_dir": "m", "state_dir": "s", "rewriter": bad}));
            assert!(r.is_err(), "{bad:?} accepted");
        }
    }

    /// The INI parser cuts a value at '#' or ';', so such a model folder is refused before anything is written or started.
    #[test]
    fn model_dir_with_comment_chars_refused() {
        for name in ["a#b", "a;b"] {
            let dir = folder(name, &[ALL[0]]);
            let mut c = cfg(&dir);
            c.port = UNUSED_PORT;
            match Supervisor::start(c) {
                Err(StartError::BadModelDir(p)) => assert_eq!(p, dir.join("models")),
                Err(e) => panic!("expected BadModelDir, got {e}"),
                Ok(_) => panic!("expected BadModelDir, got a supervisor"),
            }
            assert!(!dir.join("state").join("preset.ini").exists(), "nothing written");
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_build_is_read_from_the_version_text() {
        assert_eq!(parse_build("version: 1.1.0-dev (build 12855, commit 9a278b02b)\nbuilt with Clang 22.1.8"), Some(12855));
        assert_eq!(parse_build("version: 6000 (build 12144)"), Some(12144));
        assert_eq!(parse_build("no such thing"), None);
        assert_eq!(parse_build("build x"), None);
    }

    /// A llama-server that hangs on --version must not hold the app's start: it is given up on (and killed) after the time given.
    #[cfg(windows)]
    #[test]
    fn a_version_check_that_hangs_gives_up() {
        let mut hangs = Command::new("ping");
        hangs.args(["-n", "30", "127.0.0.1"]);
        let began = Instant::now();
        assert_eq!(output_within(hangs, Duration::from_millis(600)), None);
        assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
        let mut quick = Command::new("cmd");
        quick.args(["/C", "echo build 12855"]);
        assert!(output_within(quick, Duration::from_secs(5)).is_some_and(|t| parse_build(&t) == Some(12855)));
    }

    /// netstat and netsh answer in Windows' own code page: a German one's "ABH\xd6REN" is not UTF-8, and its numbers must still be read.
    #[cfg(windows)]
    #[test]
    fn output_that_is_not_utf8_is_still_read() {
        let file = std::env::temp_dir().join(format!("nitpicky-oem-{}.txt", std::process::id()));
        fs::write(&file, b"127.0.0.1:8080 ABH\xd6REN 4312").unwrap();
        let mut says = Command::new("cmd");
        says.arg("/C").arg("type").arg(&file);
        let text = output_within(says, Duration::from_secs(5));
        let _ = fs::remove_file(&file);
        assert!(text.as_ref().is_some_and(|t| t.starts_with("127.0.0.1:8080 ABH") && t.ends_with("REN 4312")), "{text:?}");
    }

    #[test]
    fn a_build_too_old_for_the_2b_is_said_plainly() {
        let msg = StartError::OldLlama(12144, REWRITER_2B).to_string();
        assert!(msg.contains("build 12144") && msg.contains("nitpicky-rewriter-2b.Q8_0.gguf") && msg.contains("12855") && !msg.contains("1.7B"), "{msg}");
    }

    /// Llama-server.log was truncated at every start, so the run before a restart (often the one that failed) was lost.
    #[test]
    fn the_last_runs_log_is_kept_as_old() {
        let dir = folder("log", &[]);
        fs::create_dir_all(dir.join("state")).unwrap();
        let log = dir.join("state").join("llama-server.log");
        let old = dir.join("state").join("llama-server.log.old");
        drop(open_log(&log).unwrap()); // no log yet: nothing to keep
        assert!(!old.exists());
        fs::write(&log, "first run").unwrap();
        drop(open_log(&log).unwrap());
        assert_eq!((fs::read_to_string(&old).unwrap(), fs::read_to_string(&log).unwrap()), ("first run".to_string(), String::new()));
        fs::write(&log, "second run").unwrap();
        drop(open_log(&log).unwrap());
        assert_eq!(fs::read_to_string(&old).unwrap(), "second run", "one run back, no more");
        let _ = fs::remove_dir_all(dir);
    }

    /// The notice says what holds the port. A llama-server with its own API key (401) or still loading (503) is not "not a
    /// llama-server"; a port Windows keeps back (the gate can't bind it: PermissionDenied) is not "taken by another program".
    #[test]
    fn the_notice_says_what_holds_the_port() {
        let reply = |code: u16, body: &str| Ok((code, body.as_bytes().to_vec()));
        let keyed = reply(401, r#"{"error":{"code":401,"message":"Invalid API Key","type":"authentication_error"}}"#);
        let loading = reply(503, r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#);
        assert!(matches!(port_holder(8080, &keyed), StartError::PortKeyed(8080)));
        assert!(matches!(port_holder(8080, &loading), StartError::PortLoading(8080)));
        // Any other program, whatever it answers, is just taken.
        for other in [reply(200, "hello"), reply(401, "no"), reply(503, "busy"), Err(io::ErrorKind::TimedOut.into())] {
            assert!(matches!(port_holder(8080, &other), StartError::PortTaken(8080)), "{other:?}");
        }
        assert!(matches!(bind_error(8080, &io::ErrorKind::PermissionDenied.into()), StartError::PortDenied(8080)));
        assert!(matches!(bind_error(8080, &io::ErrorKind::AddrInUse.into()), StartError::PortTaken(8080)));
        let (k, l, d) = (StartError::PortKeyed(8080).to_string(), StartError::PortLoading(8080).to_string(), StartError::PortDenied(8080).to_string());
        assert!(k.contains("API key") && k.contains("8080"), "{k}");
        assert!(l.contains("still loading") && l.contains("8080"), "{l}");
        assert!(d.contains("Windows") && d.contains("reserved") && d.contains("8080"), "{d}");
    }

    /// A 12B that is switched on but whose file is missing is left out of the preset, and now says so.
    #[test]
    fn a_missing_model_file_is_a_notice() {
        let dir = folder("notice", &[ALL[3]]);
        let mut c = cfg(&dir);
        assert!(left_out(&c).is_empty(), "nothing is switched on");
        c.grammar_12b = true;
        let notes = left_out(&c);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("nitpicky-grammar-12b.Q4_K_M.gguf"), "{notes:?}");
        let dir = folder("notice2", &ALL);
        let mut c = cfg(&dir);
        c.grammar_12b = true;
        assert!(left_out(&c).is_empty());
    }

    #[test]
    fn api_key_is_64_hex_and_fresh() {
        let (a, b) = (api_key().unwrap(), api_key().unwrap());
        assert!(a.len() == 64 && a.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");
        assert_ne!(a, b);
    }
}
