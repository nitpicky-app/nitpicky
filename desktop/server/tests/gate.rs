//! The gatekeeper: `decide`'s rules, then the gate in front of a fake upstream that records every request reaching it.
use nitpicky_server::{decide, Gate, Limits, Local, Policy};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

fn policy(port: u16) -> Policy {
    Policy { port, extra_origins: vec![] }
}

const H: Option<&str> = Some("127.0.0.1:8080");

#[test]
fn decide_allows_the_forwarded_routes() {
    let p = policy(8080);
    assert_eq!(decide("GET", "/models", H, None, &p, false), Ok(()));
    assert_eq!(decide("GET", "/health", Some("localhost:8080"), None, &p, false), Ok(()));
    assert_eq!(decide("GET", "/health", Some("LocalHost:8080"), None, &p, false), Ok(()));
    assert_eq!(decide("POST", "/completion", H, Some("chrome-extension://abc"), &p, false), Ok(()));
    assert_eq!(decide("POST", "/v1/chat/completions", H, Some("moz-extension://1234-abcd"), &p, false), Ok(()));
    // The rewriter's banlist tokenizes and detokenizes through the gate; only by POST, and a web page still can't.
    assert_eq!(decide("POST", "/tokenize", H, Some("chrome-extension://abc"), &p, false), Ok(()));
    assert_eq!(decide("POST", "/detokenize", H, None, &p, false), Ok(()));
    assert_eq!(decide("POST", "/tokenize", H, Some("https://example.com"), &p, false), Err(403));
    assert_eq!(decide("GET", "/tokenize", H, None, &p, false), Err(404));
    // A person's own model is asked in its own chat format, which llama-server writes (it only formats text); a web page still can't.
    assert_eq!(decide("POST", "/apply-template", H, Some("chrome-extension://abc"), &p, false), Ok(()));
    assert_eq!(decide("POST", "/apply-template", H, Some("https://example.com"), &p, false), Err(403));
    assert_eq!(decide("POST", "/props", H, None, &p, false), Err(404));
}

#[test]
fn decide_host() {
    let p = policy(8080);
    for host in [None, Some("evil.example:8080"), Some("127.0.0.1:9999"), Some("127.0.0.1"), Some("localhost"), Some("127.0.0.1:08080"),
        Some("evil:127.0.0.1:8080"), Some("[::1]:8080"), Some("localhost.:8080"), Some("127.0.0.2:8080"), Some("")]
    {
        assert_eq!(decide("GET", "/models", host, None, &p, false), Err(403), "{host:?}");
    }
}

#[test]
fn decide_origin() {
    let mut p = policy(8080);
    for origin in ["null", "https://example.com", "http://127.0.0.1:8080", "http://localhost:8080", "file://", "", "tauri://localhost",
        "Chrome-Extension://abc", " chrome-extension://abc"]
    {
        assert_eq!(decide("POST", "/completion", H, Some(origin), &p, false), Err(403), "{origin:?}");
    }
    p.extra_origins.push("tauri://localhost".into());
    assert_eq!(decide("POST", "/completion", H, Some("tauri://localhost"), &p, false), Ok(()));
    assert_eq!(decide("POST", "/completion", H, Some("tauri://localhostx"), &p, false), Err(403));
}

#[test]
fn decide_routes() {
    let p = policy(8080);
    assert_eq!(decide("OPTIONS", "/completion", H, Some("chrome-extension://abc"), &p, false), Err(403));
    assert_eq!(decide("OPTIONS", "*", H, None, &p, false), Err(403));
    for (method, path) in [("GET", "/slots"), ("GET", "/props"), ("GET", "/"), ("POST", "/models"), ("GET", "/completion"), ("HEAD", "/models"),
        ("get", "/models"), ("GET", "/models?x=1"), ("GET", "/models/"), ("GET", "http://127.0.0.1:8080/models"), ("GET", "/%6dodels"),
        ("GET", "/slots/../models"), ("GET", "//models"), ("POST", "/models/load"), ("POST", "/v1/completions"), ("GET", "/MODELS")]
    {
        assert_eq!(decide(method, path, H, None, &p, false), Err(404), "{method} {path}");
    }
    // A refused origin is 403 whatever the route.
    assert_eq!(decide("GET", "/slots", H, Some("https://example.com"), &p, false), Err(403));
}

type Record = Arc<Mutex<Vec<String>>>;

/// A fake llama-server: records each request (head and Content-Length body, as text) and answers with `reply`.
fn upstream(reply: fn(&mut TcpStream)) -> (SocketAddr, Record) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let record = Record::default();
    let log = record.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut raw = Vec::new();
            let mut byte = [0u8; 1];
            while !raw.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                raw.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&raw).to_string();
            let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse().unwrap())).unwrap_or(0);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            log.lock().unwrap().push(head + &String::from_utf8_lossy(&body));
            reply(&mut stream);
        }
    });
    (addr, record)
}

fn models(stream: &mut TcpStream) {
    let body = r#"{"data":[{"id":"nitpicky-rewriter-1.7b.Q8_0"}]}"#;
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
}

fn gate(up: SocketAddr) -> Gate {
    Gate::start("127.0.0.1:0".parse().unwrap(), up, policy(0)).unwrap()
}

/// Sends `raw` and reads the reply to the gate's close.
fn send(gate: &Gate, raw: &str) -> String {
    let mut client = TcpStream::connect(gate.local_addr()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    client.write_all(raw.as_bytes()).unwrap();
    let mut reply = Vec::new();
    client.read_to_end(&mut reply).unwrap();
    String::from_utf8_lossy(&reply).to_string()
}

fn host(gate: &Gate) -> String {
    format!("127.0.0.1:{}", gate.local_addr().port())
}

fn status(reply: &str) -> &str {
    reply.get(9..12).unwrap_or(reply)
}

/// With an upstream key, every forwarded request carries `Authorization: Bearer <key>`; a client's own Authorization is dropped,
/// in any case and however many.
#[test]
fn upstream_key_added_and_client_auth_replaced() {
    let (up, record) = upstream(models);
    let g = Gate::start_with("127.0.0.1:0".parse().unwrap(), up, policy(0), Limits::default(), Some("k3y".into()), None).unwrap();
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer guess\r\nAUTHORIZATION: x\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n") && !reply.contains("k3y"), "{reply}");
    let reply = send(&g, &format!("POST /completion HTTP/1.1\r\nHost: {}\r\nContent-Length: 2\r\n\r\n{{}}", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    let record = record.lock().unwrap();
    assert_eq!(record.len(), 2);
    for seen in record.iter() {
        let lower = seen.to_ascii_lowercase();
        assert_eq!(lower.matches("authorization").count(), 1, "{seen}");
        assert!(seen.contains("\r\nAuthorization: Bearer k3y\r\n"), "{seen}");
    }
}

#[test]
fn allowed_get_models_passes() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\nConnection: keep-alive\r\nKeep-Alive: timeout=5\r\nProxy-Authorization: x\r\nProxy-Connection: keep-alive\r\nUpgrade: websocket\r\nExpect: 100-continue\r\nAccept: */*\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    assert!(reply.ends_with(r#"{"data":[{"id":"nitpicky-rewriter-1.7b.Q8_0"}]}"#), "{reply}");
    assert!(reply.contains("\r\nConnection: close\r\n"), "{reply}");
    let record = record.lock().unwrap();
    assert_eq!(record.len(), 1);
    let seen = record[0].to_ascii_lowercase();
    assert!(seen.starts_with("get /models http/1.1\r\n"), "{seen}");
    assert!(seen.contains(&format!("\r\nhost: {}\r\n", host(&g))) && seen.contains("\r\naccept: */*\r\n"), "{seen}");
    assert_eq!(seen.matches("connection").count(), 1, "{seen}");
    assert!(seen.contains("\r\nconnection: close\r\n"), "{seen}");
    for gone in ["keep-alive", "proxy-", "upgrade", "expect"] {
        assert!(!seen.contains(gone), "{gone} forwarded: {seen}");
    }
}

#[test]
fn post_body_forwarded_and_engine_http10_passes() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let body = r#"{"prompt":"x","stream":false}"#;
    let reply = send(&g, &format!("POST /completion HTTP/1.0\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", host(&g), body.len()));
    assert_eq!(status(&reply), "200", "{reply}");
    let record = record.lock().unwrap();
    assert_eq!(record.len(), 1);
    assert!(record[0].starts_with("POST /completion HTTP/1.1\r\n") && record[0].ends_with(&format!("\r\n\r\n{body}")), "{}", record[0]);
}

#[test]
fn refused_never_reaches_upstream() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let h = host(&g);
    for (raw, want) in [
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nOrigin: https://example.com\r\nContent-Length: 2\r\n\r\n{{}}"), "403"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nOrigin: null\r\nContent-Length: 2\r\n\r\n{{}}"), "403"),
        ("GET /models HTTP/1.1\r\nHost: evil.example:8080\r\n\r\n".to_string(), "403"),
        (format!("GET /slots HTTP/1.1\r\nHost: {h}\r\n\r\n"), "404"),
        (format!("OPTIONS /completion HTTP/1.1\r\nHost: {h}\r\nOrigin: chrome-extension://abc\r\n\r\n"), "403"),
    ] {
        let reply = send(&g, &raw);
        assert_eq!(status(&reply), want, "{raw}\n{reply}");
        assert!(reply.contains("\r\nConnection: close\r\n") && reply.contains("\r\n\r\n{\"error\": \""), "{reply}");
    }
    assert!(record.lock().unwrap().is_empty());
}

/// Malformed or ambiguous heads: refused, and nothing reaches the upstream.
#[test]
fn parsing_refusals() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let h = host(&g);
    for (raw, want) in [
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nHost: {h}\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nhost: evil.example:8080\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nOrigin: chrome-extension://a\r\nOrigin: https://example.com\r\n\r\n"), "400"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{{}}"), "400"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nContent-Length: 2, 2\r\n\r\n{{}}"), "400"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nContent-Length: +2\r\n\r\n{{}}"), "400"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nContent-Length: 2097152\r\n\r\n"), "413"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nContent-Length: 99999999999999999999999\r\n\r\n"), "413"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\ntransfer-encoding: identity\r\nContent-Length: 2\r\n\r\n{{}}"), "411"),
        (format!("POST /completion HTTP/1.1\r\nHost: {h}\r\nTRANSFER-ENCODING: Chunked\r\n\r\n2\r\n{{}}\r\n0\r\n\r\n"), "411"),
        (format!("GET /models HTTP/1.1\r\nhost: {h}\r\norigin: https://example.com\r\n\r\n"), "403"),
        (format!("GET http://{h}/models HTTP/1.1\r\nHost: {h}\r\n\r\n"), "404"),
        (format!("GET /%73lots HTTP/1.1\r\nHost: {h}\r\n\r\n"), "404"),
        (format!("GET /models?x HTTP/1.1\r\nHost: {h}\r\n\r\n"), "404"),
        (format!("GET /models/ HTTP/1.1\r\nHost: {h}\r\n\r\n"), "404"),
        (format!("GET /models HTTP/1.1\r\nHost : {h}\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nX-A: 1\r\n Origin: https://example.com\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nX-A: 1\nOrigin: https://example.com\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1\r\nHost: {h}\r\nX-A: a\u{0}b\r\n\r\n"), "400"),
        (format!("GET /models HTTP/2.0\r\nHost: {h}\r\n\r\n"), "400"),
        (format!("GET  /models HTTP/1.1\r\nHost: {h}\r\n\r\n"), "400"),
        (format!("GET /models HTTP/1.1 x\r\nHost: {h}\r\n\r\n"), "400"),
        ("GET /models HTTP/1.1\r\n\r\n".to_string(), "403"),
    ] {
        let reply = send(&g, &raw);
        assert_eq!(status(&reply), want, "{raw:?}\n{reply}");
    }
    assert!(record.lock().unwrap().is_empty(), "{:?}", record.lock().unwrap());
}

fn sse(stream: &mut TcpStream) {
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nAccess-Control-Allow-Origin: chrome-extension://abc\r\n\r\ndata: {\"content\":\"One\"}\n\n").unwrap();
    stream.flush().unwrap();
    thread::sleep(Duration::from_millis(1500));
    stream.write_all(b"data: {\"content\":\" two\",\"stop\":true}\n\n").unwrap();
}

#[test]
fn stream_arrives_incrementally() {
    let (up, _) = upstream(sse);
    let g = gate(up);
    let start = Instant::now();
    let mut client = TcpStream::connect(g.local_addr()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = r#"{"prompt":"x","stream":true}"#;
    write!(client, "POST /completion HTTP/1.1\r\nHost: {}\r\nOrigin: chrome-extension://abc\r\nContent-Length: {}\r\n\r\n{body}", host(&g), body.len()).unwrap();
    let mut got = Vec::new();
    let mut chunk = [0u8; 4096];
    while !String::from_utf8_lossy(&got).contains("data: {\"content\":\"One\"}") {
        let n = client.read(&mut chunk).unwrap();
        assert!(n > 0, "closed before the first chunk");
        got.extend_from_slice(&chunk[..n]);
    }
    assert!(start.elapsed() < Duration::from_secs(1), "first chunk after {:?}", start.elapsed());
    client.read_to_end(&mut got).unwrap();
    assert!(start.elapsed() >= Duration::from_millis(1400));
    let got = String::from_utf8_lossy(&got);
    assert!(got.ends_with("data: {\"content\":\"One\"}\n\ndata: {\"content\":\" two\",\"stop\":true}\n\n"), "{got}");
    assert!(!got.to_ascii_lowercase().contains("access-control"), "{got}");
}

#[test]
fn second_request_on_same_connection_not_forwarded() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let one = format!("GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g));
    let reply = send(&g, &format!("{one}GET /slots HTTP/1.1\r\nHost: {}\r\n\r\n{one}", host(&g)));
    assert_eq!(reply.matches("HTTP/1.1 ").count(), 1, "{reply}");
    assert_eq!(status(&reply), "200");
    // Sent after the reply: the gate has closed the connection, so it can't arrive.
    let mut client = TcpStream::connect(g.local_addr()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    client.write_all(one.as_bytes()).unwrap();
    let mut first = vec![0u8; 4096];
    let mut n = 0;
    while !String::from_utf8_lossy(&first[..n]).contains("nitpicky-rewriter") {
        let k = client.read(&mut first[n..]).unwrap();
        assert!(k > 0);
        n += k;
    }
    let _ = client.write_all(one.as_bytes());
    let mut rest = Vec::new();
    let _ = client.read_to_end(&mut rest);
    assert!(rest.is_empty(), "{}", String::from_utf8_lossy(&rest));
    thread::sleep(Duration::from_millis(200));
    let record = record.lock().unwrap();
    assert_eq!(record.len(), 2, "{record:?}");
    assert!(record.iter().all(|r| r.starts_with("GET /models ")));
}

/// The router's /models as build 12144 writes it: each entry's status carries the command line and preset (paths with the user name,
/// the model process's private port).
fn router_models(stream: &mut TcpStream) {
    let body = r#"{"object":"list","extra":{"path":"C:\\Users\\someone\\x"},"data":[
        {"id":"nitpicky-rewriter-1.7b.Q8_0","object":"model","owned_by":"llamacpp","created":1,"path":"C:\\Users\\someone\\models\\r.gguf",
         "status":{"value":"loaded","args":["llama-server","--port","51234","-m","C:\\Users\\someone\\models\\r.gguf"],"preset":"[r]\nmodel = C:\\Users\\someone\\models\\r.gguf"}},
        {"id":"some/hf:Q8_0","object":"model","source":"cache","status":{"value":"unloaded","failed":true,"exit_code":1}},
        {"id":"nitpicky-rewriter-4b.Q4_K_M","object":"model","source":"preset","status":{"value":"unloaded","failed":true,"exit_code":1,"args":["C:\\Users\\someone"]}},
        {"id":"no-status"}]}"#;
    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
}

/// /models through the gate keeps only each entry's id, object, source and status.value (and the top-level object and data): the
/// router's paths (the Windows user name, the install folder) and private ports never reach an extension. status.failed is kept
/// (a model that failed to load isn't shown as present), and the Hugging Face cache's entries are dropped.
#[test]
fn models_reply_keeps_only_safe_fields() {
    let (up, _) = upstream(router_models);
    let g = gate(up);
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\nOrigin: chrome-extension://abc\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n") && reply.contains("\r\nConnection: close\r\n"), "{reply}");
    assert!(!reply.to_ascii_lowercase().contains("access-control-") && !reply.contains("someone") && !reply.contains("51234"), "{reply}");
    let (head, body) = reply.split_once("\r\n\r\n").unwrap();
    assert!(head.contains(&format!("\r\nContent-Length: {}", body.len())), "{head}");
    let got: serde_json::Value = serde_json::from_str(body).unwrap();
    let want = serde_json::json!({"object": "list", "data": [
        {"id": "nitpicky-rewriter-1.7b.Q8_0", "object": "model", "status": {"value": "loaded"}},
        {"id": "nitpicky-rewriter-4b.Q4_K_M", "object": "model", "source": "preset", "status": {"value": "unloaded", "failed": true}},
        {"id": "no-status"},
    ]});
    assert_eq!(got, want);
}

/// A /models reply that isn't llama-server's JSON is never passed on as it is.
#[test]
fn models_reply_not_json_502() {
    let (up, _) = upstream(|s| s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 18\r\n\r\nC:\\Users\\someone\\x").unwrap());
    let g = gate(up);
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g)));
    assert_eq!(status(&reply), "502", "{reply}");
    assert!(!reply.contains("someone"), "{reply}");
}

fn cors(stream: &mut TcpStream) {
    let body = "{\"status\":\"ok\"}";
    write!(stream, "HTTP/1.1 200 OK\r\nAccess-Control-Allow-Origin: https://evil.example\r\naccess-control-allow-credentials: true\r\nACCESS-CONTROL-ALLOW-HEADERS: *\r\nAccess-Control-Expose-Headers: x\r\nKeep-Alive: timeout=5\r\nConnection: keep-alive\r\nContent-Type: application/json\r\nX-Access-Control-Note: kept\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
}

#[test]
fn cors_headers_stripped() {
    let (up, _) = upstream(cors);
    let g = gate(up);
    let reply = send(&g, &format!("GET /health HTTP/1.1\r\nHost: {}\r\nOrigin: chrome-extension://abc\r\n\r\n", host(&g)));
    assert_eq!(reply, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Access-Control-Note: kept\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}");
}

#[test]
fn chunked_body_411() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let reply = send(&g, &format!("POST /completion HTTP/1.1\r\nHost: {}\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{{}}\r\n0\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 411 "), "{reply}");
    assert!(record.lock().unwrap().is_empty());
}

#[test]
fn big_head_431() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\nX-Big: {}\r\n\r\n", host(&g), "a".repeat(20 * 1024)));
    assert!(reply.starts_with("HTTP/1.1 431 "), "{reply}");
    assert!(record.lock().unwrap().is_empty());
}

#[test]
fn big_body_413() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let body = "a".repeat(1024 * 1024 + 1);
    let reply = send(&g, &format!("POST /completion HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n\r\n{body}", host(&g), body.len()));
    assert!(reply.starts_with("HTTP/1.1 413 "), "{reply}");
    assert!(record.lock().unwrap().is_empty());
}

#[test]
fn upstream_down_502() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let g = gate(closed);
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 502 ") && reply.ends_with("\r\n\r\n{\"error\": \"model server not reachable\"}"), "{reply}");
}

/// Slow-loris: a head that never finishes gets 408 after the request time (10 s), and nothing is forwarded.
#[test]
fn slow_head_408() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let start = Instant::now();
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 408 "), "{reply}");
    assert!(start.elapsed() >= Duration::from_secs(9) && start.elapsed() < Duration::from_secs(13), "{:?}", start.elapsed());
    assert!(record.lock().unwrap().is_empty());
}

#[test]
fn loopback_only_and_stop_frees_port() {
    let (up, _) = upstream(models);
    assert!(Gate::start("0.0.0.0:0".parse().unwrap(), up, policy(0)).is_err());
    let g = gate(up);
    let addr = g.local_addr();
    g.stop();
    drop(TcpListener::bind(addr).expect("port still held after stop"));
    let g = gate(up);
    let addr = g.local_addr();
    drop(g);
    drop(TcpListener::bind(addr).expect("port still held after drop"));
}

/// A caller that stops reading mustn't hold llama-server's one slot: after the write timeout the gate closes both sockets, and
/// the upstream's writes fail.
#[test]
fn stalled_reader_frees_upstream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let up = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0u8; 4096]);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
        let (chunk, start) = (vec![b'a'; 64 * 1024], Instant::now());
        while stream.write_all(&chunk).is_ok() && start.elapsed() < Duration::from_secs(60) {}
        let _ = tx.send(start.elapsed());
    });
    let limits = Limits { write_timeout: Duration::from_secs(1), ..Limits::default() };
    let g = Gate::start_with("127.0.0.1:0".parse().unwrap(), up, policy(0), limits, None, None).unwrap();
    let mut client = TcpStream::connect(g.local_addr()).unwrap();
    write!(client, "GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g)).unwrap();
    let held = rx.recv_timeout(Duration::from_secs(10)).expect("the gate still holds the upstream connection after 10 s");
    assert!(held < Duration::from_secs(10), "{held:?}");
    drop(client);
}

/// Over the connection cap, a new connection gets 503 and is closed; when connections end, requests pass again.
#[test]
fn connection_cap_503() {
    let (up, _) = upstream(models);
    let limits = Limits { max_connections: 2, ..Limits::default() };
    let g = Gate::start_with("127.0.0.1:0".parse().unwrap(), up, policy(0), limits, None, None).unwrap();
    let idle: Vec<TcpStream> = (0..2).map(|_| TcpStream::connect(g.local_addr()).unwrap()).collect();
    thread::sleep(Duration::from_millis(200));
    let mut third = TcpStream::connect(g.local_addr()).unwrap();
    third.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut reply = String::new();
    third.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 503 ") && reply.contains("\r\nConnection: close\r\n"), "{reply}");
    drop(idle);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut client = TcpStream::connect(g.local_addr()).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let _ = write!(client, "GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g));
        let mut reply = Vec::new();
        let _ = client.read_to_end(&mut reply);
        let reply = String::from_utf8_lossy(&reply);
        if status(&reply) == "200" {
            break;
        }
        assert!(Instant::now() < deadline, "still refused after the idle clients left: {reply}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// llama-server build 12144's router answers chunked with Connection: close and no Content-Length; it passes byte for byte.
fn chunked(stream: &mut TcpStream) {
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\nAccess-Control-Allow-Origin: x\r\n\r\n").unwrap();
    for part in ["data: {\"content\":\"One\"}\n\n", "data: {\"content\":\" two\",\"stop\":true}\n\n"] {
        write!(stream, "{:x}\r\n{part}\r\n", part.len()).unwrap();
        stream.flush().unwrap();
        thread::sleep(Duration::from_millis(50));
    }
    stream.write_all(b"0\r\n\r\n").unwrap();
}

#[test]
fn router_chunked_reply_passes() {
    let (up, _) = upstream(chunked);
    let g = gate(up);
    let body = r#"{"prompt":"x","stream":true}"#;
    let reply = send(&g, &format!("POST /completion HTTP/1.1\r\nHost: {}\r\nOrigin: chrome-extension://abc\r\nContent-Length: {}\r\n\r\n{body}", host(&g), body.len()));
    assert_eq!(reply, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
        19\r\ndata: {\"content\":\"One\"}\n\n\r\n26\r\ndata: {\"content\":\" two\",\"stop\":true}\n\n\r\n0\r\n\r\n");
}

/// A fake local handler: records every call (path, body); answers `{"ok":true}`, or an error / a panic for the bodies below.
#[derive(Default)]
struct Fake(Mutex<Vec<(String, Vec<u8>)>>);

impl Local for Fake {
    fn handle(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, (u16, String)> {
        self.0.lock().unwrap().push((path.to_string(), body.to_vec()));
        match body {
            b"fail" => Err((503, "loading \"the model\"".into())),
            b"conflict" => Err((409, "not set up".into())),
            b"panic" => panic!("boom"),
            _ => Ok(br#"{"ok":true}"#.to_vec()),
        }
    }
}

fn local_gate(up: SocketAddr) -> (Gate, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    let g = Gate::start_with("127.0.0.1:0".parse().unwrap(), up, policy(0), Limits::default(), None, Some(fake.clone())).unwrap();
    (g, fake)
}

fn post(g: &Gate, path: &str, origin: Option<&str>, body: &[u8]) -> String {
    let origin = origin.map(|o| format!("Origin: {o}\r\n")).unwrap_or_default();
    let mut raw = format!("POST {path} HTTP/1.1\r\nHost: {}\r\n{origin}Content-Length: {}\r\n\r\n", host(g), body.len()).into_bytes();
    raw.extend_from_slice(body);
    send(g, &String::from_utf8_lossy(&raw))
}

#[test]
fn decide_local_routes_need_a_handler() {
    let p = policy(8080);
    for path in ["/nitpicky/correct", "/nitpicky/careful", "/nitpicky/status", "/nitpicky/model", "/nitpicky/stage"] {
        assert_eq!(decide("POST", path, H, Some("chrome-extension://abc"), &p, true), Ok(()));
        assert_eq!(decide("POST", path, H, None, &p, false), Err(404));
        assert_eq!(decide("GET", path, H, None, &p, true), Err(404));
        assert_eq!(decide("POST", path, H, Some("https://example.com"), &p, true), Err(403));
    }
    for path in ["/nitpicky/correct/", "/nitpicky/other", "/nitpicky/correct?x=1"] {
        assert_eq!(decide("POST", path, H, None, &p, true), Err(404), "{path}");
    }
}

#[test]
fn local_route_reaches_the_handler_and_never_the_upstream() {
    let (up, record) = upstream(models);
    let (g, fake) = local_gate(up);
    for path in ["/nitpicky/correct", "/nitpicky/careful", "/nitpicky/status", "/nitpicky/model", "/nitpicky/stage"] {
        let reply = post(&g, path, Some("chrome-extension://abc"), br#"{"sentence":"hi"}"#);
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n") && reply.contains("Content-Type: application/json\r\n"), "{reply}");
        assert!(reply.contains("\r\nConnection: close\r\n") && reply.ends_with("\r\n\r\n{\"ok\":true}"), "{reply}");
        assert!(reply.contains("Content-Length: 11\r\n"), "{reply}");
    }
    assert_eq!(*fake.0.lock().unwrap(), vec![
        ("/nitpicky/correct".to_string(), br#"{"sentence":"hi"}"#.to_vec()),
        ("/nitpicky/careful".to_string(), br#"{"sentence":"hi"}"#.to_vec()),
        ("/nitpicky/status".to_string(), br#"{"sentence":"hi"}"#.to_vec()),
        ("/nitpicky/model".to_string(), br#"{"sentence":"hi"}"#.to_vec()),
        ("/nitpicky/stage".to_string(), br#"{"sentence":"hi"}"#.to_vec()),
    ]);
    assert!(record.lock().unwrap().is_empty(), "the upstream saw {:?}", record.lock().unwrap());
    // llama-server routes are unchanged with a handler set.
    let reply = send(&g, &format!("GET /models HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g)));
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
    assert_eq!(record.lock().unwrap().len(), 1);
}

#[test]
fn local_route_refuses_web_origins_and_a_bad_host_without_calling_the_handler() {
    let (up, _) = upstream(models);
    let (g, fake) = local_gate(up);
    for path in ["/nitpicky/correct", "/nitpicky/status", "/nitpicky/model"] {
        for origin in ["https://example.com", "null", "http://127.0.0.1:8080"] {
            assert_eq!(status(&post(&g, path, Some(origin), br#"{"grammar_model":"light"}"#)), "403", "{path} {origin}");
        }
    }
    let reply = send(&g, "POST /nitpicky/correct HTTP/1.1\r\nHost: evil.example:8080\r\nContent-Length: 2\r\n\r\n{}");
    assert_eq!(status(&reply), "403", "{reply}");
    assert!(fake.0.lock().unwrap().is_empty());
}

/// Without a llama-server: the local routes and /health answer, the model routes are 502 at once, and who may ask is the same.
#[test]
fn a_bare_gate_serves_only_the_local_routes_and_health() {
    let fake = Arc::new(Fake::default());
    let g = Gate::bare("127.0.0.1:0".parse().unwrap(), policy(0), fake.clone()).unwrap();
    let reply = post(&g, "/nitpicky/correct", Some("chrome-extension://abc"), b"{}");
    assert!(reply.starts_with("HTTP/1.1 200 OK\r\n") && reply.ends_with("{\"ok\":true}"), "{reply}");
    let health = send(&g, &format!("GET /health HTTP/1.1\r\nHost: {}\r\n\r\n", host(&g)));
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n") && health.ends_with("{\"status\":\"ok\"}"), "{health}");
    let t = Instant::now();
    for (method, path) in [("GET", "/models"), ("POST", "/completion"), ("POST", "/v1/chat/completions")] {
        let reply = send(&g, &format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nOrigin: chrome-extension://abc\r\n\r\n", host(&g)));
        assert!(reply.starts_with("HTTP/1.1 502") && reply.ends_with("{\"error\": \"model server not reachable\"}"), "{path}: {reply}");
    }
    assert!(t.elapsed() < Duration::from_secs(1), "no connection is tried: {:?}", t.elapsed());
    for (path, origin, want) in [("/health", "https://example.com", "403"), ("/nitpicky/correct", "https://example.com", "403"), ("/slots", "chrome-extension://abc", "404")] {
        let reply = send(&g, &format!("GET {path} HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\n\r\n", host(&g)));
        assert_eq!(status(&reply), want, "{path} {origin}");
    }
    assert_eq!(fake.0.lock().unwrap().len(), 1);
}

#[test]
fn local_route_without_a_handler_is_404() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let reply = post(&g, "/nitpicky/correct", Some("chrome-extension://abc"), b"{}");
    assert_eq!(status(&reply), "404", "{reply}");
    assert!(record.lock().unwrap().is_empty());
}

#[test]
fn local_body_over_256_kib_is_413_without_calling_the_handler() {
    let (up, _) = upstream(models);
    let (g, fake) = local_gate(up);
    let reply = post(&g, "/nitpicky/correct", None, &vec![b'a'; 260 * 1024]);
    assert!(reply.starts_with("HTTP/1.1 413 "), "{reply}");
    assert!(fake.0.lock().unwrap().is_empty());
    // exactly at the cap passes
    let reply = post(&g, "/nitpicky/correct", None, &vec![b'a'; 256 * 1024]);
    assert_eq!(status(&reply), "200", "{reply}");
    assert_eq!(fake.0.lock().unwrap().len(), 1);
    // the model choice has the same cap
    let reply = post(&g, "/nitpicky/model", Some("chrome-extension://abc"), &vec![b'a'; 260 * 1024]);
    assert!(reply.starts_with("HTTP/1.1 413 "), "{reply}");
    assert_eq!(fake.0.lock().unwrap().len(), 1);
}

/// The model choice's refusal (the model can't be used) keeps its own reason phrase.
#[test]
fn a_local_409_is_conflict() {
    let (up, _) = upstream(models);
    let (g, _) = local_gate(up);
    let reply = post(&g, "/nitpicky/model", None, b"conflict");
    assert!(reply.starts_with("HTTP/1.1 409 Conflict\r\n"), "{reply}");
}

#[test]
fn local_handler_error_is_its_status_with_a_json_error() {
    let (up, _) = upstream(models);
    let (g, _) = local_gate(up);
    let reply = post(&g, "/nitpicky/careful", None, b"fail");
    assert!(reply.starts_with("HTTP/1.1 503 Service Unavailable\r\n") && reply.contains("Content-Type: application/json\r\n"), "{reply}");
    assert!(reply.ends_with("\r\n\r\n{\"error\":\"loading \\\"the model\\\"\"}"), "{reply}");
    // a handler that panics is a 500, and the gate carries on
    let reply = post(&g, "/nitpicky/careful", None, b"panic");
    assert!(reply.starts_with("HTTP/1.1 500 ") && reply.contains("\"error\""), "{reply}");
    assert_eq!(status(&post(&g, "/nitpicky/careful", None, b"{}")), "200");
}

/// A page's blind request (`<img src>`, `fetch(..., {mode: "no-cors"})`) has no Origin on a GET; the browser says so in
/// Sec-Fetch-Mode, and the gate refuses it before it reaches llama-server. The extension's own (cors) and a tab opened on /health
/// (navigate) and a program that sends none still pass.
#[test]
fn a_no_cors_request_is_refused_and_never_reaches_the_upstream() {
    let (up, record) = upstream(models);
    let g = gate(up);
    let h = host(&g);
    let get = |mode: &str| send(&g, &format!("GET /models HTTP/1.1\r\nHost: {h}\r\n{mode}\r\n"));
    for mode in ["Sec-Fetch-Mode: no-cors\r\n", "sec-fetch-mode: No-Cors\r\n"] {
        let reply = get(mode);
        assert_eq!(status(&reply), "403", "{mode}\n{reply}");
    }
    assert!(record.lock().unwrap().is_empty(), "a refused request reached the upstream");
    for mode in ["Sec-Fetch-Mode: cors\r\n", "Sec-Fetch-Mode: navigate\r\n", ""] {
        assert_eq!(status(&get(mode)), "200", "{mode}");
    }
}

/// A body shorter than its Content-Length on a local route (the client closes its end) is 400, and the handler is never called.
#[test]
fn a_local_body_that_stops_short_never_reaches_the_handler() {
    let (up, _) = upstream(models);
    let (g, fake) = local_gate(up);
    let mut client = TcpStream::connect(g.local_addr()).unwrap();
    client.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    write!(client, "POST /nitpicky/correct HTTP/1.1\r\nHost: {}\r\nContent-Length: 50\r\n\r\n{{\"sentence\"", host(&g)).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    let mut reply = Vec::new();
    let _ = client.read_to_end(&mut reply);
    assert!(String::from_utf8_lossy(&reply).starts_with("HTTP/1.1 400 "), "{}", String::from_utf8_lossy(&reply));
    assert!(fake.0.lock().unwrap().is_empty());
}

/// A client that goes away while llama-server is still working: the gate closes its connection to llama-server, which then stops
/// the turn (it notices a closed socket), instead of running a request nobody is waiting for.
#[test]
fn a_client_that_leaves_frees_the_upstream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let up = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0u8; 4096];
        let _ = stream.read(&mut head); // the request; no reply is ever sent
        let start = Instant::now();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let closed = matches!(stream.read(&mut head), Ok(0) | Err(_)) && start.elapsed() < Duration::from_secs(19);
        let _ = tx.send((closed, start.elapsed()));
    });
    let g = gate(up);
    let mut client = TcpStream::connect(g.local_addr()).unwrap();
    let body = r#"{"prompt":"hi"}"#;
    write!(client, "POST /completion HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\n\r\n{body}", host(&g), body.len()).unwrap();
    thread::sleep(Duration::from_millis(500));
    drop(client);
    let (closed, after) = rx.recv_timeout(Duration::from_secs(25)).expect("the upstream saw nothing");
    assert!(closed && after < Duration::from_secs(5), "the upstream connection stayed open for {after:?}");
}
