//! `nitpicky-serve <config.json>`: the model server on its own, without the desktop app. Starts the supervisor (llama-server behind
//! the gate on the public port), prints one JSON line when ready — `{"mode": ..., "port": ..., "llama_server_pid": ...}` (and `"notices": [...]` for a switched-on model whose file is missing) — then a
//! `{"models": {id: state}}` line each time a model's state changes (`{"models": null}` while llama-server doesn't answer within
//! 5 s). Stops on stdin EOF or the line `quit` (exit 0). A start error is printed to stderr with exit code 2. If llama-server exits
//! on its own, it prints `{"error": "llama-server exited: ..."}` and exits with code 3. Killed hard, the Job Object takes
//! llama-server with it.
use nitpicky_server::{Mode, ServerConfig, Supervisor};
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use std::{fs, process::exit, thread};

const POLL: Duration = Duration::from_millis(500);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 {
        eprintln!("usage: nitpicky-serve <config.json>");
        exit(2);
    }
    let cfg: ServerConfig = match fs::read_to_string(&args[0]).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(cfg) => cfg,
        Err(e) => fail(&format!("{}: {e}", args[0])),
    };
    let port = cfg.port;
    let sup = Supervisor::start(cfg).unwrap_or_else(|e| fail(&e.to_string()));
    let mode = match sup.status().mode {
        Mode::Managed => "managed",
        Mode::External => "external",
    };
    let mut ready = serde_json::json!({"mode": mode, "port": port, "llama_server_pid": sup.llama_server_pid()});
    if !sup.notices().is_empty() {
        ready["notices"] = sup.notices().into(); // a switched-on model whose file is missing
    }
    line(&ready);
    // The status thread is not scoped: a parent that stopped reading stdout blocks its write, and quit must not wait for that.
    let sup = Arc::new(sup);
    let done = Arc::new(AtomicBool::new(false));
    let (ended, stopped) = mpsc::channel();
    {
        let (sup, done) = (sup.clone(), done.clone());
        thread::spawn(move || {
            let mut last = None;
            while !done.load(Ordering::Relaxed) {
                if let Some(why) = sup.exited() {
                    // The gate could only answer 502 from now on. Exiting closes the Job Object (any model process goes with it).
                    line(&serde_json::json!({ "error": format!("llama-server exited: {why}") }));
                    exit(3);
                }
                // null: llama-server didn't answer within 5 s (busy); it's still running.
                let models: Option<serde_json::Map<String, serde_json::Value>> =
                    sup.status().models.map(|m| m.into_iter().map(|(id, state)| (id, state.into())).collect());
                if last.as_ref() != Some(&models) {
                    line(&serde_json::json!({ "models": models }));
                    last = Some(models);
                }
                thread::sleep(POLL);
            }
            let _ = ended.send(());
        });
    }
    for l in std::io::stdin().lock().lines() {
        match l {
            Ok(l) if l.trim() == "quit" => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    done.store(true, Ordering::Relaxed);
    let _ = stopped.recv_timeout(Duration::from_secs(2));
    match Arc::try_unwrap(sup) {
        Ok(sup) => sup.stop(),
        Err(_) => exit(0), // the thread is stuck in a write nobody reads: the process ends, and the Job Object takes llama-server with it
    }
}

fn line(v: &serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn fail(message: &str) -> ! {
    eprintln!("nitpicky-serve: {message}");
    exit(2);
}
