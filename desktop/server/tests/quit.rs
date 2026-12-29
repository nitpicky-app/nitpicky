//! Quitting, against the real llama-server (router mode) and the small edits model hardlinked as the 2B rewriter: after `abandon` (what the
//! app's quit calls) and after nitpicky-serve's `quit` line, llama-server and every model process it started are gone, and the gate's port is free
//! at once. Each test prints SKIPPED and passes when llama-server or the model file is missing (as supervisor.rs). Own ports, never 8080.
#![cfg(windows)]
use nitpicky_server::supervisor::{ServerConfig, Supervisor};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const REWRITER: &str = "nitpicky-rewriter-2b.Q8_0";

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn small_model() -> PathBuf {
    std::env::var_os("NITPICKY_TEST_GGUF")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/models/nitpicky-edits.Q8_0.gguf"))
}

fn missing() -> Option<String> {
    if Command::new("llama-server").arg("--version").output().is_err() {
        return Some("llama-server isn't on PATH".into());
    }
    let model = small_model();
    (!model.is_file()).then(|| format!("{} is absent (set NITPICKY_TEST_GGUF)", model.display()))
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nitpicky-quit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    std::fs::hard_link(small_model(), dir.join("models").join(format!("{REWRITER}.gguf"))).unwrap();
    dir
}

fn config(dir: &Path, port: u16) -> ServerConfig {
    serde_json::from_value(serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "port": port, "rewriter": "2b"})).unwrap()
}

fn running(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

fn child_pids(parent: u32) -> Vec<u32> {
    let query = format!("Get-CimInstance Win32_Process -Filter 'ParentProcessId={parent}' | ForEach-Object {{ $_.ProcessId }}");
    let out = Command::new("powershell").args(["-NoProfile", "-Command", &query]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
}

/// Waits up to `within` for every pid in `all` to be gone.
fn all_gone(all: &[u32], within: Duration) -> Result<(), Vec<u32>> {
    let deadline = Instant::now() + within;
    loop {
        let alive: Vec<u32> = all.iter().copied().filter(|&p| running(p)).collect();
        if alive.is_empty() {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(alive);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The app's quit stops the server without waiting for it: the call returns at once, the gate's port is free on return, and llama-server (the
/// router) and its model process are gone a moment later.
#[test]
fn abandon_returns_at_once_and_leaves_no_llama_server_process() {
    if let Some(why) = missing() {
        eprintln!("SKIPPED: {why}");
        return;
    }
    let dir = folder("abandon");
    let port = free_port();
    let sup = Supervisor::start(config(&dir, port)).unwrap();
    let started = Instant::now();
    let router = sup.llama_server_pid().unwrap();
    // The rewriter is preloaded by the start: wait until the router has its model process.
    let mut children = child_pids(router);
    while children.is_empty() && started.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(250));
        children = child_pids(router);
    }
    assert!(!children.is_empty(), "the router never started a model process");
    let t = Instant::now();
    sup.abandon();
    let took = t.elapsed();
    assert!(took < Duration::from_millis(500), "abandon took {took:?}");
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the gate's port is taken after abandon");
    let all: Vec<u32> = std::iter::once(router).chain(children).collect();
    if let Err(alive) = all_gone(&all, Duration::from_secs(3)) {
        panic!("still running 3 s after abandon: {alive:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The stand-alone server (`nitpicky-serve`): its `quit` line ends it within a few seconds with no llama-server process left.
#[test]
fn serves_quit_line_leaves_no_llama_server_process() {
    if let Some(why) = missing() {
        eprintln!("SKIPPED: {why}");
        return;
    }
    let dir = folder("serve");
    let config_file = dir.join("config.json");
    let port = free_port();
    std::fs::write(&config_file, serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "port": port, "rewriter": "2b"}).to_string()).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_nitpicky-serve")).arg(&config_file).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(serve.stdout.take().unwrap()).lines();
    let ready: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let router = ready["llama_server_pid"].as_u64().unwrap() as u32;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            if line.contains(&format!("\"{REWRITER}\":\"loaded\"")) {
                let _ = tx.send(());
            }
        }
    });
    if rx.recv_timeout(Duration::from_secs(90)).is_err() {
        let _ = serve.kill();
        let _ = serve.wait();
        panic!("nitpicky-serve didn't report the rewriter loaded within 90 s");
    }
    let children = child_pids(router);
    assert!(!children.is_empty(), "the router has no model process");
    let t = Instant::now();
    writeln!(serve.stdin.as_mut().unwrap(), "quit").unwrap();
    let code = loop {
        if let Some(code) = serve.try_wait().unwrap() {
            break code.code();
        }
        if t.elapsed() > Duration::from_secs(5) {
            let _ = serve.kill();
            let _ = serve.wait();
            panic!("nitpicky-serve still running 5 s after quit");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(code, Some(0));
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the gate's port is taken after quit");
    let all: Vec<u32> = std::iter::once(router).chain(children).collect();
    if let Err(alive) = all_gone(&all, Duration::from_secs(3)) {
        panic!("still running 3 s after quit: {alive:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
