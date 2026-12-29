//! The gate with the app's sentence check behind it (no llama-server, a free port), on the real int8 grammar: the extension's
//! request gets what `Grammar::correct` gives. Needs data/onnx/browser2-heads (and large-g22 for thorough); skipped without.
//! The careful route against a fake llama-server (no model needed).

// the stage and merge routes are exercised in serve.rs's unit tests
#[allow(dead_code)]
#[path = "../src/serve.rs"]
mod serve;
// serve.rs's GrammarModel.
#[allow(dead_code)]
#[path = "../src/settings.rs"]
mod settings;

use nitpicky_engine::{Edit, Grammar};
use nitpicky_server::{Gate, Limits, Local, Policy};
use serde_json::{json, Value};
use serve::{Careful, Correct, Desk, DeskStatus, DictationStatus, Routes};
use std::io::{Read, Write};
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The int8 grammar folder for one test (with the thorough model, if asked), or None (skipped). data/ is the checkout's, or
/// NITPICKY_DATA_ROOT's (a git worktree has none).
fn grammar_folder(name: &str, thorough: bool) -> Option<PathBuf> {
    let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."), PathBuf::from);
    let (dir, large) = (root.join("data/onnx/browser2-heads"), root.join("data/onnx/large-g22/model.int8-heads.onnx"));
    if !dir.join("model.int8-heads.onnx").exists() || (thorough && !large.exists()) {
        println!("SKIP: {} or {} missing", dir.display(), large.display());
        return None;
    }
    let tmp = std::env::temp_dir().join(format!("nitpicky-serve-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("large")).unwrap();
    let link = |from: PathBuf, to: &str| std::fs::hard_link(&from, tmp.join(to)).or_else(|_| std::fs::copy(&from, tmp.join(to)).map(|_| ())).unwrap();
    for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"), ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
        link(dir.join(from), to);
    }
    if thorough {
        link(large, "large/model.int8-heads.onnx");
    }
    Some(tmp)
}

fn gate(correct: Arc<Correct>) -> Gate {
    gate_with(correct)
}

fn gate_with(local: Arc<dyn Local>) -> Gate {
    let any = "127.0.0.1:0".parse().unwrap();
    // Nothing listens on port 1: a request forwarded by mistake is 502.
    let up = "127.0.0.1:1".parse().unwrap();
    Gate::start_with(any, up, Policy { port: 0, extra_origins: vec![] }, Limits::default(), None, Some(local)).unwrap()
}

/// One request from `origin`: (status, reply).
fn post(gate: &Gate, origin: &str, body: &str) -> (u16, Value) {
    post_to(gate, "/nitpicky/correct", origin, body)
}

fn post_to(gate: &Gate, path: &str, origin: &str, body: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(gate.local_addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let port = gate.local_addr().port();
    let head = format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\nContent-Length: {}\r\n\r\n", body.len());
    s.write_all((head + body).as_bytes()).unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    (head[9..12].parse().unwrap(), serde_json::from_str(body).unwrap())
}

/// The extension's request, asked again (up to 60 s) while the model loads.
fn ask(gate: &Gate, sentence: &str, thorough: bool) -> (u16, Value) {
    let body = json!({ "sentence": sentence, "doc": [["home", false]], "thorough": thorough }).to_string();
    let t = Instant::now();
    loop {
        let got = post(gate, "chrome-extension://abc", &body);
        if got.0 != 503 || t.elapsed() > Duration::from_secs(60) {
            return got;
        }
    }
}

#[test]
fn the_extension_gets_what_the_engine_gives() {
    let Some(dir) = grammar_folder("same", false) else { return };
    let correct = Arc::new(Correct::new(&dir, 4));
    let g = gate(correct.clone());
    let mut engine = Grammar::load(&dir, 4).unwrap();
    for s in ["She go home every day.", "Nothing is wrong here.", "😀 They was at home.", &"a home ".repeat(200)] {
        let want = serde_json::to_value(engine.correct(s, false, &[("home".into(), false)]).unwrap()).unwrap();
        assert_eq!(ask(&g, s, false), (200, want), "{s}");
    }
    let (_, reply) = ask(&g, "She go home every day.", false);
    assert!(reply["content"].as_str().unwrap().contains("goes"), "{reply}");
    // A web page never reaches it.
    assert_eq!(post(&g, "https://example.com", r#"{"sentence": "She go home."}"#).0, 403);
    // The desktop on Thorough with no large model: the extension falls back to its own.
    correct.set_model(&dir, true);
    let (status, why) = ask(&g, "She go home every day.", false);
    assert!(status == 501 && why["error"].as_str().unwrap().contains("large model"), "{status} {why}");
    // The extension's own thorough flag is ignored: the desktop isn't on Thorough, so no large model is needed.
    correct.set_model(&dir, false);
    let want = serde_json::to_value(engine.correct("She go home every day.", false, &[("home".into(), false)]).unwrap()).unwrap();
    assert_eq!(ask(&g, "She go home every day.", true), (200, want));
    // Another folder in the settings: the next request loads that one, and the old one again.
    correct.set_model(Path::new("no-such-grammar"), false);
    assert_eq!(post(&g, "chrome-extension://abc", r#"{"sentence": "She go home."}"#).0, 503);
    correct.set_model(&dir, false);
    assert_eq!(ask(&g, "She go home every day.", false).0, 200);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Thorough: the held edits' positions are the extension's (UTF-16 units), past an emoji too.
#[test]
fn thorough_answers_with_the_extensions_positions() {
    let Some(dir) = grammar_folder("thorough", true) else { return };
    let correct = Arc::new(Correct::new(&dir, 4));
    correct.set_model(&dir, true); // the desktop runs Thorough
    let g = gate(correct);
    let s = "She said 😀 \"he go to school every day\" and left.";
    let (status, reply) = ask(&g, s, true);
    assert_eq!(status, 200, "{reply}");
    let want = Grammar::load(&dir, 4).unwrap().correct(s, true, &[("home".into(), false)]).unwrap();
    let held: Vec<Edit> = serde_json::from_value(reply["optional"].clone()).unwrap();
    assert_eq!((reply["content"].as_str(), held.len()), (Some(want.content.as_str()), want.optional.len()));
    assert!(!held.is_empty(), "nothing held in this sentence: {reply}");
    let units: Vec<u16> = s.encode_utf16().collect();
    for (h, w) in held.iter().zip(&want.optional) {
        let word: String = s.chars().skip(w.start).take(w.end - w.start).collect();
        assert_eq!((String::from_utf16_lossy(&units[h.start..h.end]), &h.replacement), (word, &w.replacement));
        assert_eq!(h.start, w.start + 1, "one emoji before it");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A large model that couldn't be read isn't read again on each request (60 s); standard sentences are unaffected.
#[test]
fn a_failed_thorough_model_is_not_read_again_at_once() {
    let Some(dir) = grammar_folder("broken", true) else { return };
    let (broken, good) = (dir.join("large/model.onnx"), dir.join("large/model.int8-heads.onnx"));
    std::fs::write(&broken, "not onnx").unwrap();
    let c = Correct::new(&dir, 4);
    let ask = |thorough: bool| {
        let body = json!({ "sentence": "She go home every day.", "thorough": thorough }).to_string();
        c.set_model(&dir, thorough);
        let t = Instant::now();
        loop {
            match c.handle("/nitpicky/correct", body.as_bytes()) {
                Err((503, why)) if why == "loading" && t.elapsed() < Duration::from_secs(60) => {}
                got => return got.map_err(|(code, why)| (code, why.contains("thorough model couldn't be loaded"))),
            }
        }
    };
    assert_eq!(ask(true), Err((503, true)));
    std::fs::remove_file(&broken).unwrap();
    std::fs::rename(&good, &broken).unwrap(); // it would load now
    assert_eq!(ask(true), Err((503, true)), "read again within the minute");
    assert!(ask(false).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A llama-server on a free loopback port with the 12B: /models lists it, /completion answers the sentence with "go" made "goes".
fn fake_12b() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut length) = (String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let reply = if first.starts_with("GET /models ") {
                json!({ "data": [{ "id": "nitpicky-grammar-12b.Q4_K_M" }] })
            } else {
                let prompt: Value = serde_json::from_slice(&body).unwrap();
                let sentence = prompt["prompt"].as_str().unwrap().trim_start_matches("Fix grammatical errors in this sentence: ").trim_end_matches("
Corrected:").to_string();
                json!({ "content": sentence.replace(" go ", " goes ") })
            }
            .to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK
Content-Type: application/json
Content-Length: {}

{reply}", reply.len());
        }
    });
    url
}

/// The extension's careful request through the gate: the 12B's suggestion at the extension's positions (past an emoji), a web
/// page refused, and 503 while the server has no 12B.
#[test]
fn the_careful_route_answers_through_the_gate_in_utf16_units() {
    let careful = Arc::new(Careful::new(&fake_12b()));
    let g = gate_with(Arc::new(Routes { correct: Arc::new(Correct::new(Path::new("no-such-grammar"), 4)), careful: careful.clone(), desk: Arc::default() }));
    let body = json!({ "text": "Fine here. 😀 She go home.", "breaks": [] }).to_string();
    assert_eq!(post_to(&g, "/nitpicky/careful", "chrome-extension://abc", &body), (503, json!({ "error": "the 12B isn't loaded" })));
    careful.set_available(true);
    let (status, reply) = post_to(&g, "/nitpicky/careful", "chrome-extension://abc", &body);
    assert_eq!(status, 200, "{reply}");
    let e = &reply["suggestions"][0];
    let units: Vec<u16> = "Fine here. 😀 She go home.".encode_utf16().collect();
    let (start, end) = (e["start"].as_u64().unwrap() as usize, e["end"].as_u64().unwrap() as usize);
    assert_eq!((String::from_utf16_lossy(&units[start..end]), e["replacement"].as_str(), reply["partial"].as_bool()), ("go".into(), Some("goes"), Some(false)), "{reply}");
    assert_eq!(reply["suggestions"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(post_to(&g, "/nitpicky/careful", "https://example.com", &body).0, 403);
    let long = json!({ "text": "a".repeat(20_001) }).to_string();
    assert_eq!(post_to(&g, "/nitpicky/careful", "chrome-extension://abc", &long).0, 413);
}

/// The extension's dictation through the gate: the key's place is the gate's (a web page and a wrong Host are refused as for every local
/// route), and two minutes of audio (5 MB in base64) gets past the gate's body limit, which is far above the other local routes' 256 KiB.
#[test]
fn dictate_needs_the_key_and_localhost() {
    use base64::Engine;
    struct Speaking;
    impl Desk for Speaking {
        fn status(&self) -> DeskStatus {
            DeskStatus { version: 1, grammar_model: settings::GrammarModel::Light, running: None, models: vec![], careful: false, machine: None,
                         dictation: DictationStatus { on: true, model: Some("stand-in".into()) }, own_grammar: None, own_rewriter: None }
        }
        fn choose(&self, _: settings::GrammarModel) -> Result<DeskStatus, (u16, String)> {
            Ok(self.status())
        }
        fn transcribe(&self, pcm: &[f32]) -> Result<String, (u16, String)> {
            Ok(format!("{} samples", pcm.len()))
        }
    }
    let routes = Routes { correct: Arc::new(Correct::new(Path::new("no-such-grammar"), 4)), careful: Arc::new(Careful::new(&fake_12b())), desk: Arc::default() };
    let _ = routes.desk.set(Arc::new(Speaking));
    let g = gate_with(Arc::new(routes));
    let audio = |seconds: usize| json!({ "pcm": base64::engine::general_purpose::STANDARD.encode(vec![0u8; seconds * 32_000]), "level": "a" }).to_string();
    // The extension, and a local program (no Origin header at all) as for the other local routes: two minutes in, its words out.
    let (code, reply) = post_to(&g, "/nitpicky/dictate", "chrome-extension://abc", &audio(120));
    assert_eq!((code, reply["text"].as_str()), (200, Some("1920000 samples")), "{reply}");
    let (code, reply) = post_to(&g, "/nitpicky/dictate-live", "moz-extension://abc", &audio(5));
    assert_eq!((code, reply["guessing"].as_str()), (200, Some("80000 samples")), "{reply}");
    // A web page is refused, however small its request.
    assert_eq!(post_to(&g, "/nitpicky/dictate", "https://example.com", &audio(1)).0, 403);
    // Over two minutes and the five seconds of margin (the client trims to 120 s): the route's own 413.
    assert_eq!(post_to(&g, "/nitpicky/dictate", "chrome-extension://abc", &audio(126)).0, 413);
    // The other local routes keep their small limit: the same audio sent to the sentence check is the gate's 413 (without reading it).
    assert_eq!(post_to(&g, "/nitpicky/correct", "chrome-extension://abc", &audio(120)).0, 413);
    // A wrong Host (a page reaching 127.0.0.1 through another name) is refused.
    let mut s = TcpStream::connect(g.local_addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    s.write_all(b"POST /nitpicky/dictate HTTP/1.1\r\nHost: evil.example\r\nOrigin: chrome-extension://abc\r\nContent-Length: 2\r\n\r\n{}").unwrap();
    let mut reply = String::new();
    s.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 403 "), "{reply}");
}
