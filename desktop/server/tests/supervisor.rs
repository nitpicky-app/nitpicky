//! The supervisor against the real llama-server (router mode) and the small edits model hardlinked as the 2B rewriter, plus
//! fake servers for the port checks. Tests that need llama-server or the model file print SKIPPED and pass when either is
//! missing. The model is `NITPICKY_TEST_GGUF` if set, else the repo's `data/models/nitpicky-edits.Q8_0.gguf`.
use nitpicky_server::supervisor::{bare_gate, Mode, ServerConfig, StartError, Supervisor};
use nitpicky_server::Local;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const REWRITER: &str = "nitpicky-rewriter-2b.Q8_0";
const GRAMMAR: &str = "nitpicky-grammar-12b.Q4_K_M";

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn small_model() -> PathBuf {
    std::env::var_os("NITPICKY_TEST_GGUF")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/models/nitpicky-edits.Q8_0.gguf"))
}

/// Why the real-server tests can't run here, if they can't.
fn missing() -> Option<String> {
    if Command::new("llama-server").arg("--version").output().is_err() {
        return Some("llama-server isn't on PATH".into());
    }
    let model = small_model();
    (!model.is_file()).then(|| format!("{} is absent (set NITPICKY_TEST_GGUF)", model.display()))
}

macro_rules! need_real_server {
    () => {
        if let Some(why) = missing() {
            eprintln!("SKIPPED: {why}");
            return;
        }
    };
}

/// The test folder `name` of the process `pid`.
fn folder_of(name: &str, pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("nitpicky-supervisor-{name}-{pid}"))
}

/// A fresh folder with `models/` (the small model hardlinked as the 2B rewriter) and `state/`.
fn folder(name: &str) -> PathBuf {
    let dir = folder_of(name, std::process::id());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::create_dir_all(dir.join("state")).unwrap();
    if small_model().is_file() {
        std::fs::hard_link(small_model(), dir.join("models").join(format!("{REWRITER}.gguf"))).unwrap();
    }
    dir
}

fn config(dir: &Path, port: u16) -> ServerConfig {
    serde_json::from_value(serde_json::json!({
        "model_dir": dir.join("models"),
        "state_dir": dir.join("state"),
        "port": port,
        "rewriter": "2b", // the small test model is hardlinked under the 2B's name
    }))
    .unwrap()
}

/// One request through `port`, read to the server's close.
fn request(port: u16, method: &str, path: &str, body: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = Vec::new();
    s.read_to_end(&mut reply).unwrap();
    String::from_utf8_lossy(&reply).into_owned()
}

/// Reads a request head (to the blank line), so closing afterwards isn't a reset over unread bytes.
fn read_head(s: &mut TcpStream) {
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") && matches!(s.read(&mut byte), Ok(1)) {
        raw.push(byte[0]);
    }
}

/// Whether `text` has `n` hex digits in a row (the API key is 64).
fn has_hex_run(text: &str, n: usize) -> bool {
    text.as_bytes().split(|b| !b.is_ascii_hexdigit()).any(|run| run.len() >= n)
}

/// start() gives PortTaken within `within` (on a thread, so a start() that blocks fails the test instead of hanging it).
fn expect_port_taken(port: u16, dir: &Path, within: Duration) {
    let cfg = config(dir, port);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(Supervisor::start(cfg).map(|s| s.status().mode));
    });
    match rx.recv_timeout(within) {
        Ok(Err(StartError::PortTaken(p))) => assert_eq!(p, port),
        Ok(Err(e)) => panic!("expected PortTaken, got {e}"),
        Ok(Ok(mode)) => panic!("expected PortTaken, got a supervisor ({mode:?})"),
        Err(_) => panic!("start() still blocked after {within:?}"),
    }
}

/// A listener on 127.0.0.1 whose connections are handled by `serve` (each on its own thread).
fn fake(serve: fn(TcpStream)) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for s in listener.incoming() {
            let s = s.unwrap();
            thread::spawn(move || serve(s));
        }
    });
    port
}

fn state_of(sup: &Supervisor, id: &str) -> Option<String> {
    sup.status().models.unwrap_or_default().into_iter().find(|(m, _)| m == id).map(|(_, s)| s)
}

/// Whether a process with this PID is running (tasklist; Windows only, like the Job Object).
#[cfg(windows)]
fn running(pid: u32) -> bool {
    let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
}

#[test]
fn starts_and_serves_through_gate() {
    need_real_server!();
    let dir = folder("serves");
    let port = free_port();
    let sup = Supervisor::start(config(&dir, port)).unwrap();
    assert_eq!(sup.status().mode, Mode::Managed);
    assert!(dir.join("state/preset.ini").is_file() && dir.join("state/llama-server.log").is_file());
    let models = request(port, "GET", "/models", "");
    assert!(models.starts_with("HTTP/1.1 200") && models.contains(&format!("\"id\":\"{REWRITER}\"")), "{models}");
    let slots = request(port, "GET", "/slots", "");
    assert!(slots.starts_with("HTTP/1.1 404"), "{slots}");
    let body = format!(r#"{{"model":"{REWRITER}","prompt":"Hello","n_predict":4,"stream":true}}"#);
    let stream = request(port, "POST", "/completion", &body);
    assert!(stream.starts_with("HTTP/1.1 200") && stream.contains("\ndata: {"), "{stream}");
    // The private ports need the per-start key: a page scanning loopback gets 401 from the router and from the model process.
    assert!(!has_hex_run(&models, 64) && !models.to_ascii_lowercase().contains("api-key"), "the key shows in /models: {models}");
    let log = std::fs::read_to_string(dir.join("state/llama-server.log")).unwrap();
    assert!(!has_hex_run(&log, 64), "the key shows in the log");
    let port_after = |marker: &str| -> u16 {
        let line = log.lines().find(|l| !l.starts_with('[') && l.contains(marker)).unwrap_or_else(|| panic!("no {marker:?} in the log"));
        line.rsplit([':', ' ']).next().unwrap().trim().parse().unwrap()
    };
    let router = port_after("I srv  server_on_li: listening on http://127.0.0.1:");
    // Older llama-server builds log the model's port on its first request, newer ones (build 13132) when they spawn it.
    let child_line = [format!("proxying request to model {REWRITER} on port "), format!("spawning server instance with name={REWRITER} on port ")]
        .into_iter()
        .find(|m| log.contains(m.as_str()))
        .unwrap_or_else(|| panic!("no line with {REWRITER}'s port in the log"));
    let child = port_after(&child_line);
    assert_ne!(router, child);
    for p in [router, child] {
        let direct = request(p, "GET", "/models", "");
        assert!(direct.starts_with("HTTP/1.1 401"), "port {p}: {direct}");
        let direct = request(p, "POST", "/completion", r#"{"prompt":"Hello","n_predict":1}"#);
        assert!(direct.starts_with("HTTP/1.1 401"), "port {p}: {direct}");
    }
    sup.stop();
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the gate's port is free again after stop");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn external_server_is_reused() {
    let port = fake(|mut s| {
        read_head(&mut s);
        let body = r#"{"data":[{"id":"my-own-model","status":{"value":"loaded"}},{"id":"some/hf:Q8_0","source":"cache","status":{"value":"unloaded"}}]}"#;
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    });
    let dir = folder("external");
    let mut cfg = config(&dir, port);
    cfg.llama_server = Some(dir.join("no-such-llama-server.exe")); // spawning anything would fail with NoLlamaServer
    let sup = Supervisor::start(cfg).unwrap();
    assert_eq!(sup.llama_server_pid(), None);
    let status = sup.status();
    assert_eq!((status.mode, sup.mode()), (Mode::External, Mode::External));
    assert_eq!(status.models, Some(vec![("my-own-model".to_string(), "loaded".to_string())]));
    assert!(!dir.join("state/preset.ini").exists());
    let _ = std::fs::remove_dir_all(dir);
}

struct Yes;

impl Local for Yes {
    fn handle(&self, _: &str, _: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        Ok(b"{}".to_vec())
    }
}

#[test]
fn a_bare_gate_refuses_a_taken_port_and_frees_its_own() {
    let held = TcpListener::bind("127.0.0.1:0").unwrap(); // never 0.0.0.0 here: Windows Firewall asks the user about it
    let port = held.local_addr().unwrap().port();
    assert!(matches!(bare_gate(port, Arc::new(Yes)), Err(StartError::PortTaken(p)) if p == port));
    let port = free_port();
    let g = bare_gate(port, Arc::new(Yes)).unwrap();
    assert!(request(port, "GET", "/health", "").starts_with("HTTP/1.1 200"));
    drop(g);
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok(), "the port is free again");
}

/// The bare gate dropped, with a client still connected, llama-server's takes its place on the same port at once.
#[test]
fn a_supervisor_takes_a_bare_gates_place() {
    need_real_server!();
    let dir = folder("bare");
    let port = free_port();
    let bare = bare_gate(port, Arc::new(Yes)).unwrap();
    let _client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    thread::sleep(Duration::from_millis(200)); // accepted
    drop(bare);
    let sup = Supervisor::start_with(config(&dir, port), Some(Arc::new(Yes))).unwrap();
    assert_eq!(sup.mode(), Mode::Managed);
    assert!(request(port, "GET", "/models", "").starts_with("HTTP/1.1 200"));
    assert!(request(port, "POST", "/nitpicky/correct", "{}").starts_with("HTTP/1.1 200"));
    sup.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn port_taken_by_other_program() {
    let port = fake(|mut s| {
        read_head(&mut s);
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\nhello");
    });
    let dir = folder("taken");
    expect_port_taken(port, &dir, Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(dir);
}

/// A program that accepts and never answers holds the port: PortTaken once the probe's 3 s deadline passes, not "free".
#[test]
fn silent_listener_is_port_taken() {
    let port = fake(|s| {
        thread::sleep(Duration::from_secs(30));
        drop(s);
    });
    let dir = folder("silent");
    expect_port_taken(port, &dir, Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(dir);
}

/// A reply that trickles (a header, then a byte every 500 ms) can't hold start() past the probe's overall deadline.
#[test]
fn trickling_port_is_taken_within_deadline() {
    let port = fake(|mut s| {
        read_head(&mut s);
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n");
        while s.write_all(b" ").is_ok() {
            thread::sleep(Duration::from_millis(500));
        }
    });
    let dir = folder("trickle");
    expect_port_taken(port, &dir, Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(dir);
}

/// A flood is cut at 1 MiB at once (not read until the deadline).
#[test]
fn flooding_port_is_cut_at_1_mib() {
    let port = fake(|mut s| {
        read_head(&mut s);
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
        let _ = s.write_all(&vec![b' '; 2 << 20]);
        thread::sleep(Duration::from_secs(30));
    });
    let dir = folder("flood");
    expect_port_taken(port, &dir, Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn failed_model_reported() {
    need_real_server!();
    let dir = folder("failed");
    std::fs::write(dir.join("models").join(format!("{GRAMMAR}.gguf")), "not a gguf").unwrap();
    let port = free_port();
    let mut cfg = config(&dir, port);
    cfg.grammar_12b = true;
    let sup = Supervisor::start(cfg).unwrap();
    assert_eq!(state_of(&sup, GRAMMAR).as_deref(), Some("unloaded"));
    // The careful stage's first request is what loads the 12B.
    let reply = request(port, "POST", "/completion", &format!(r#"{{"model":"{GRAMMAR}","prompt":"x","n_predict":1}}"#));
    assert!(reply.starts_with("HTTP/1.1 500"), "{reply}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while state_of(&sup, GRAMMAR).as_deref() != Some("failed") {
        assert!(Instant::now() < deadline, "not failed within 60 s: {:?}", sup.status().models);
        thread::sleep(Duration::from_millis(200));
    }
    sup.stop();
    let _ = std::fs::remove_dir_all(dir);
}

/// Through the real binary: `nitpicky-serve` runs as a child; its ready line gives llama-server's PID, and its status
/// lines say when the rewriter is loaded (so llama-server has its model child too). It is then killed with `taskkill /F`, as Task
/// Manager would. The Job Object must take llama-server and its children with it.
#[cfg(windows)]
#[test]
fn killed_app_takes_llama_server_with_it() {
    need_real_server!();
    /// Kills nitpicky-serve if an assert fails before the taskkill, so it can't linger with its llama-server.
    struct Serve(std::process::Child);
    impl Drop for Serve {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let dir = folder("killed");
    let config = dir.join("config.json");
    let json = serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "port": free_port(), "rewriter": "2b"});
    std::fs::write(&config, json.to_string()).unwrap();
    let mut serve = Serve(
        Command::new(env!("CARGO_BIN_EXE_nitpicky-serve")).arg(&config).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap(),
    );
    let stdout = serve.0.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut pid = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let v: serde_json::Value = serde_json::from_str(&line).unwrap();
            pid = pid.or(v["llama_server_pid"].as_u64());
            if v["models"][REWRITER] == "loaded" {
                let _ = tx.send(pid.unwrap() as u32);
            }
        }
    });
    let pid = rx.recv_timeout(Duration::from_secs(90)).expect("nitpicky-serve didn't report the rewriter loaded within 90 s");
    let children = child_pids(pid);
    assert!(!children.is_empty(), "the router has no model process");
    let killed = Command::new("taskkill").args(["/F", "/PID", &serve.0.id().to_string()]).output().unwrap();
    assert!(killed.status.success(), "{}", String::from_utf8_lossy(&killed.stderr));
    let _ = serve.0.wait();
    let deadline = Instant::now() + Duration::from_secs(5);
    let all: Vec<u32> = std::iter::once(pid).chain(children).collect();
    while all.iter().any(|&p| running(p)) {
        assert!(Instant::now() < deadline, "still running 5 s after the app was killed: {:?}", all.iter().filter(|&&p| running(p)).collect::<Vec<_>>());
        thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// llama-server dying on its own (here killed by PID) shows in exited() within 3 s, with the log's last line; status() then says the
/// router didn't answer (None), not "no models".
#[cfg(windows)]
#[test]
fn router_exit_is_reported() {
    need_real_server!();
    let dir = folder("exited");
    let sup = Supervisor::start(config(&dir, free_port())).unwrap();
    assert!(sup.exited().is_none());
    assert!(sup.status().models.is_some());
    let pid = sup.llama_server_pid().unwrap();
    let killed = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output().unwrap();
    assert!(killed.status.success(), "{}", String::from_utf8_lossy(&killed.stderr));
    let deadline = Instant::now() + Duration::from_secs(3);
    let why = loop {
        if let Some(why) = sup.exited() {
            break why;
        }
        assert!(Instant::now() < deadline, "exited() still None 3 s after the router was killed");
        thread::sleep(Duration::from_millis(50));
    };
    assert!(!why.is_empty());
    assert_eq!(sup.status().models, None);
    sup.stop();
    let _ = std::fs::remove_dir_all(dir);
}

/// nitpicky-serve exits with code 3 and an `{"error": "llama-server exited: ..."}` line when its llama-server dies, instead of
/// running on with a gate that can only answer 502.
#[cfg(windows)]
#[test]
fn serve_exits_3_when_router_dies() {
    need_real_server!();
    let dir = folder("serve-exit");
    let config = dir.join("config.json");
    let json = serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "port": free_port(), "rewriter": "2b"});
    std::fs::write(&config, json.to_string()).unwrap();
    let mut serve =
        Command::new(env!("CARGO_BIN_EXE_nitpicky-serve")).arg(&config).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let stdout = serve.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(serde_json::from_str::<serde_json::Value>(&line).unwrap());
        }
    });
    let ready = rx.recv_timeout(Duration::from_secs(60)).expect("no ready line");
    let pid = ready["llama_server_pid"].as_u64().unwrap();
    let killed = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output().unwrap();
    assert!(killed.status.success(), "{}", String::from_utf8_lossy(&killed.stderr));
    let deadline = Instant::now() + Duration::from_secs(5);
    let code = loop {
        if let Some(code) = serve.try_wait().unwrap() {
            break code.code();
        }
        if Instant::now() > deadline {
            let _ = serve.kill();
            panic!("nitpicky-serve still running 5 s after its llama-server was killed");
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(code, Some(3));
    let lines: Vec<serde_json::Value> = rx.try_iter().collect();
    let error = lines.iter().find_map(|l| l["error"].as_str()).unwrap_or_else(|| panic!("no error line: {lines:?}"));
    assert!(error.starts_with("llama-server exited: "), "{error}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A parent that stops reading nitpicky-serve's stdout (the pipe fills, a status line blocks in its write) must still be able to
/// stop it: `quit` ends it within a few seconds instead of waiting for the blocked write.
#[test]
fn quit_stops_serve_even_when_the_parent_stopped_reading() {
    let port = fake(|mut s| {
        read_head(&mut s);
        let body = format!(r#"{{"data":[{{"id":"{}","status":{{"value":"loaded"}}}}]}}"#, "m".repeat(300 << 10)); // one status line far bigger than a pipe
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    });
    let dir = folder("quit-blocked");
    let config = dir.join("config.json");
    let json = serde_json::json!({"model_dir": dir.join("models"), "state_dir": dir.join("state"), "port": port});
    std::fs::write(&config, json.to_string()).unwrap();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_nitpicky-serve")).arg(&config).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdout = BufReader::new(serve.stdout.take().unwrap());
    let mut ready = String::new();
    stdout.read_line(&mut ready).unwrap(); // the ready line; the status line after it is never read
    assert!(ready.contains("external"), "{ready}");
    thread::sleep(Duration::from_millis(1500)); // the status line is now stuck in the pipe
    writeln!(serve.stdin.as_mut().unwrap(), "quit").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let code = loop {
        if let Some(code) = serve.try_wait().unwrap() {
            break code.code();
        }
        if Instant::now() > deadline {
            let _ = serve.kill();
            let _ = serve.wait();
            panic!("nitpicky-serve still running 10 s after quit, its stdout unread");
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(code, Some(0));
    let _ = std::fs::remove_dir_all(dir);
}

/// A switched-on model whose file is missing is told at the start (`notices`), not left out in silence.
#[test]
fn a_missing_12b_file_is_reported_at_the_start() {
    need_real_server!();
    let dir = folder("notice");
    let mut cfg = config(&dir, free_port());
    cfg.grammar_12b = true; // no such file in the folder
    let sup = Supervisor::start(cfg).unwrap();
    assert!(!sup.has_12b());
    assert!(sup.notices().len() == 1 && sup.notices()[0].contains(GRAMMAR), "{:?}", sup.notices());
    sup.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(windows)]
fn child_pids(parent: u32) -> Vec<u32> {
    let query = format!("Get-CimInstance Win32_Process -Filter 'ParentProcessId={parent}' | ForEach-Object {{ $_.ProcessId }}");
    let out = Command::new("powershell").args(["-NoProfile", "-Command", &query]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
}
