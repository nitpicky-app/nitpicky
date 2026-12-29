//! The gatekeeper: owns the public port (127.0.0.1:8080), lets through only the extension's and local programs' requests to six
//! routes (and, with a `Local` handler, to the four it answers itself), and streams llama-server's reply back as it arrives (except /models, which is cut down to the fields the extension
//! reads, see `models_reply`). llama-server itself listens on a private port: it answers any
//! web page (it reflects any Origin in Access-Control-Allow-Origin) and its `/slots` can show the writer's recent text.
//!
//! One request per connection, one thread per connection. Parsing is strict: anything ambiguous is refused, never guessed at.
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The request head (request line and headers, with the blank line) is at most this long, else 431.
pub const MAX_HEAD: usize = 16 * 1024;
/// The request body (by Content-Length) is at most this long, else 413.
pub const MAX_BODY: usize = 1024 * 1024;
/// The whole request, head and body, must arrive within this long of the connection opening, else 408 (slow-loris).
pub const REQUEST_TIME: Duration = Duration::from_secs(10);
const UPSTREAM_CONNECT: Duration = Duration::from_secs(2);
/// The longest wait for the next bytes of llama-server's reply (the 12B's first load takes tens of seconds).
const UPSTREAM_IDLE: Duration = Duration::from_secs(300);
/// How often the gate looks at the client while llama-server is working on its request.
const CLIENT_CHECK: Duration = Duration::from_millis(250);
const MAX_REPLY_HEAD: usize = 64 * 1024;
/// After the reply, unread client bytes are drained this long before closing, so the close is a FIN and not a reset that could
/// cost the client the end of the reply.
const LINGER: Duration = Duration::from_secs(1);

/// The only (method, exact request target) pairs forwarded. No query strings, no trailing slash, no absolute form, no decoding.
const ROUTES: [(&str, &str); 7] = [
    ("GET", "/models"),
    ("GET", "/health"),
    ("POST", "/completion"),
    ("POST", "/v1/chat/completions"),
    ("POST", "/tokenize"), // the rewriter's banlist client turns text into tokens and back
    ("POST", "/detokenize"),
    ("POST", "/apply-template"), // a person's own model is asked in its own chat format; this only formats text
];

/// The routes answered here, not forwarded: only when a `Local` handler is set (else 404, as for any unknown route).
const LOCAL_ROUTES: [(&str, &str); 7] = [
    ("POST", "/nitpicky/correct"),
    ("POST", "/nitpicky/careful"),
    ("POST", "/nitpicky/stage"),
    ("POST", "/nitpicky/status"),
    ("POST", "/nitpicky/model"),
    ("POST", "/nitpicky/dictate"), // the extension's audio: up to two minutes, base64
    ("POST", "/nitpicky/dictate-live"),
];
/// A local request's body is at most this long, else 413 (a sentence plus its context is far less).
pub const MAX_LOCAL_BODY: usize = 256 * 1024;
/// The dictation routes take audio: two minutes of 16 kHz 16-bit samples is 3.84 MB, 5.12 MB in base64 (with the JSON around it, under 6 MiB).
pub const MAX_AUDIO_BODY: usize = 6 * 1024 * 1024;

/// The largest body a local route takes.
fn local_limit(path: &str) -> usize {
    if path.starts_with("/nitpicky/dictate") { MAX_AUDIO_BODY } else { MAX_LOCAL_BODY }
}

/// What answers the local routes, on the connection's thread: the reply JSON, or a status and a plain reason (sent as `{"error"}`).
pub trait Local: Send + Sync {
    fn handle(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, (u16, String)>;
}

/// Who may use the gate. `port` is the public port the Host header must name; 0 means the port the gate is bound to.
#[derive(Clone, Debug)]
pub struct Policy {
    pub port: u16,
    /// Origins allowed by exact match besides the extensions' (e.g. the app's own webview). Empty by default.
    pub extra_origins: Vec<String>,
}

/// Whether a request may be forwarded, or answered here (the local routes); the refusal status if not. Host first (DNS rebinding), then Origin, then OPTIONS, then
/// the route, so a web origin is 403 whatever it asks for. `local`: whether the local routes exist (a handler is set).
pub fn decide(method: &str, path: &str, host: Option<&str>, origin: Option<&str>, policy: &Policy, local: bool) -> Result<(), u16> {
    let port = policy.port.to_string();
    let host_ok = host
        .and_then(|h| h.rsplit_once(':'))
        .is_some_and(|(name, p)| p == port && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")));
    let origin_ok = origin.is_none_or(|o| {
        o.starts_with("chrome-extension://") || o.starts_with("moz-extension://") || policy.extra_origins.iter().any(|e| e == o)
    });
    if !host_ok || !origin_ok || method == "OPTIONS" {
        return Err(403);
    }
    if ROUTES.contains(&(method, path)) || (local && LOCAL_ROUTES.contains(&(method, path))) {
        Ok(())
    } else {
        Err(404)
    }
}

/// The running gate. Stopping (or dropping) it stops accepting and frees the port; requests already in flight finish on their own.
pub struct Gate {
    addr: SocketAddr,
    stopping: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

/// Resource limits; the defaults are the real ones, tests lower them.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub write_timeout: Duration,
    pub max_connections: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { write_timeout: Duration::from_secs(30), max_connections: 256 }
    }
}

impl Gate {
    /// Listens on `listen` (loopback only) and forwards allowed requests to llama-server at `upstream`.
    pub fn start(listen: SocketAddr, upstream: SocketAddr, policy: Policy) -> io::Result<Gate> {
        Gate::start_with(listen, upstream, policy, Limits::default(), None, None)
    }

    /// `start` with other limits (for tests), an upstream key and a local handler. With a key, every forwarded request carries
    /// `Authorization: Bearer <key>` (llama-server's API key) and a client's own Authorization header is dropped. With a handler,
    /// the `/nitpicky/` routes (`LOCAL_ROUTES`) are answered by it and never forwarded.
    pub fn start_with(
        listen: SocketAddr, upstream: SocketAddr, policy: Policy, limits: Limits, key: Option<String>, local: Option<Arc<dyn Local>>,
    ) -> io::Result<Gate> {
        Gate::open(listen, Some(upstream), policy, limits, key, local)
    }

    fn open(
        listen: SocketAddr, upstream: Option<SocketAddr>, mut policy: Policy, limits: Limits, key: Option<String>, local: Option<Arc<dyn Local>>,
    ) -> io::Result<Gate> {
        if !listen.ip().is_loopback() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the gate listens on loopback only, not {listen}")));
        }
        let listener = TcpListener::bind(listen)?;
        let addr = listener.local_addr()?;
        if policy.port == 0 {
            policy.port = addr.port();
        }
        let policy = Arc::new(policy);
        let auth: Arc<Option<String>> = Arc::new(key.map(|k| format!("Authorization: Bearer {k}\r\n")));
        let stopping = Arc::new(AtomicBool::new(false));
        let flag = stopping.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let accept = thread::spawn(move || {
            for client in listener.incoming() {
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut client) = client else {
                    thread::sleep(Duration::from_millis(10)); // e.g. out of sockets: don't spin
                    continue;
                };
                // A stalled reader times out instead of holding llama-server's one slot (parallel = 1) forever.
                let _ = client.set_write_timeout(Some(limits.write_timeout));
                if active.load(Ordering::SeqCst) >= limits.max_connections {
                    let _ = refuse(&mut client, 503); // written on the accept thread: a fresh socket's send buffer takes it at once
                    continue;
                }
                let slot = Slot::take(&active);
                let policy = policy.clone();
                let auth = auth.clone();
                let local = local.clone();
                // Out of threads: the closure, with the client and the slot, is dropped, and the accept loop carries on.
                let _ = thread::Builder::new().spawn(move || {
                    let _slot = slot;
                    if let Err(status) = handle(&mut client, upstream, &policy, auth.as_deref(), local.as_deref()) {
                        let _ = refuse(&mut client, status);
                    }
                    linger(client);
                });
            }
        });
        Ok(Gate { addr, stopping, accept: Some(accept) })
    }

    /// A gate with no llama-server behind it: `local` answers its routes, /health is 200, the model routes are 502 (nothing is
    /// connected to).
    pub fn bare(listen: SocketAddr, policy: Policy, local: Arc<dyn Local>) -> io::Result<Gate> {
        Gate::open(listen, None, policy, Limits::default(), None, Some(local))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(self) {} // Drop does the work
}

impl Drop for Gate {
    fn drop(&mut self) {
        if let Some(accept) = self.accept.take() {
            self.stopping.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1)); // wakes the accept loop
            let _ = accept.join();
        }
    }
}

/// One counted connection; the count goes down when it's dropped, however the connection ends (a panic, or a thread not made).
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(active: &Arc<AtomicUsize>) -> Slot {
        active.fetch_add(1, Ordering::SeqCst);
        Slot(active.clone())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
}

impl Request {
    /// The value of a header that may appear at most once (any case); two of them is 400.
    fn one(&self, name: &str) -> Result<Option<&str>, u16> {
        let mut found = self.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
        let first = found.next().map(|(_, v)| v.as_str());
        if found.next().is_some() {
            return Err(400);
        }
        Ok(first)
    }
}

/// Reads, checks and forwards one request, then relays the reply. `Err` is a refusal, only ever before any reply byte is sent.
fn handle(client: &mut TcpStream, upstream: Option<SocketAddr>, policy: &Policy, auth: Option<&str>, local: Option<&dyn Local>) -> Result<(), u16> {
    let deadline = Instant::now() + REQUEST_TIME;
    let mut buf = Vec::new();
    let end = loop {
        if let Some(end) = find(&buf, b"\r\n\r\n") {
            break end;
        }
        if buf.len() >= MAX_HEAD {
            return Err(431);
        }
        read_more(client, &mut buf, deadline)?;
    };
    if end + 4 > MAX_HEAD {
        return Err(431);
    }
    let req = parse(&buf[..end])?;
    decide(&req.method, &req.target, req.one("host")?, req.one("origin")?, policy, local.is_some())?;
    // A page's blind request (an <img>, fetch's no-cors mode) has no Origin on a GET, but the browser says what it is: never forwarded.
    if req.one("sec-fetch-mode")?.is_some_and(|m| m.eq_ignore_ascii_case("no-cors")) {
        return Err(403);
    }
    let is_local = local.is_some() && LOCAL_ROUTES.contains(&(req.method.as_str(), req.target.as_str()));
    if !matches!(req.one("transfer-encoding"), Ok(None)) {
        return Err(411); // in any case, any value, once or more: only Content-Length bodies
    }
    let length = match req.one("content-length")? {
        None => 0, // no Content-Length and no Transfer-Encoding: no body
        Some(v) if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) => return Err(400),
        Some(v) => v.parse::<usize>().ok().filter(|&n| n <= if is_local { local_limit(&req.target) } else { MAX_BODY }).ok_or(413u16)?,
    };
    let mut body = buf.split_off(end + 4);
    while body.len() < length {
        read_more(client, &mut body, deadline)?;
    }
    body.truncate(length); // anything after the body (a pipelined second request) is never forwarded
    if let (true, Some(local)) = (is_local, local) {
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| local.handle(&req.target, &body)))
            .unwrap_or_else(|_| Err((500, "the check failed unexpectedly".into())));
        let _ = match answer {
            Ok(json) => reply(client, 200, &json),
            Err((code, why)) => reply(client, code, serde_json::json!({ "error": why }).to_string().as_bytes()),
        }; // a client that went away gets nothing more
        return Ok(());
    }
    let Some(upstream) = upstream else {
        if req.target == "/health" {
            let _ = reply(client, 200, br#"{"status":"ok"}"#);
            return Ok(());
        }
        return Err(502);
    };

    let mut forwarded = format!("{} {} HTTP/1.1\r\n", req.method, req.target).into_bytes();
    for (name, value) in &req.headers {
        let lower = name.to_ascii_lowercase();
        let dropped = matches!(lower.as_str(), "connection" | "keep-alive" | "upgrade" | "expect") || lower.starts_with("proxy-");
        if !dropped && !(auth.is_some() && lower == "authorization") {
            forwarded.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
    }
    forwarded.extend_from_slice(auth.unwrap_or("").as_bytes());
    forwarded.extend_from_slice(b"Connection: close\r\n\r\n");
    forwarded.extend_from_slice(&body);
    let mut up = TcpStream::connect_timeout(&upstream, UPSTREAM_CONNECT).map_err(|_| 502u16)?;
    up.write_all(&forwarded).map_err(|_| 502u16)?;
    up.set_read_timeout(Some(UPSTREAM_IDLE)).map_err(|_| 502u16)?;
    if req.target == "/models" {
        return models_reply(client, &mut up);
    }
    // While llama-server works, look at the client every CLIENT_CHECK: one that has gone gets its upstream closed, which stops the turn.
    // ponytail: a client that half-closes after its request counts as gone; browsers, fetch and curl don't.
    up.set_read_timeout(Some(CLIENT_CHECK)).map_err(|_| 502u16)?;
    let waiting = Instant::now();

    let mut reply = Vec::new();
    let mut chunk = [0u8; 8192];
    let end = loop {
        if let Some(end) = find(&reply, b"\r\n\r\n") {
            break end;
        }
        if reply.len() > MAX_REPLY_HEAD {
            return Err(502);
        }
        match up.read(&mut chunk) {
            Ok(n) if n > 0 => reply.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) && waiting.elapsed() < UPSTREAM_IDLE => {
                if client_gone(client) {
                    return Ok(());
                }
            }
            _ => return Err(502),
        }
    };
    up.set_read_timeout(Some(UPSTREAM_IDLE)).map_err(|_| 502u16)?;
    let mut head = Vec::new();
    for line in reply[..end + 2].split_inclusive(|&b| b == b'\n') {
        let lower = line.to_ascii_lowercase();
        if !lower.starts_with(b"access-control-") && !lower.starts_with(b"connection:") && !lower.starts_with(b"keep-alive:") {
            head.extend_from_slice(line);
        }
    }
    head.extend_from_slice(b"Connection: close\r\n\r\n");
    head.extend_from_slice(&reply[end + 4..]);
    if client.write_all(&head).is_err() {
        return Ok(());
    }
    // The body as it arrives: TcpStream is unbuffered, so each chunk goes out before the next is read.
    while let Ok(n) = up.read(&mut chunk) {
        if n == 0 || client.write_all(&chunk[..n]).is_err() {
            break;
        }
    }
    Ok(())
}

/// GET /models, read whole (the router writes a few KiB at once; it isn't streamed) and cut down to each entry's id, object,
/// source and status.value, plus the top-level object and data. The router's entries also carry its command line and preset:
/// full paths with the Windows user name, the install folder, a model process's private port. No extension needs those.
/// Anything but a 200 with llama-server's JSON (a `data` array) is 502.
fn models_reply(client: &mut TcpStream, up: &mut TcpStream) -> Result<(), u16> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 8192];
    // To the close (the request said Connection: close), or Content-Length's end if the router keeps the socket open anyway.
    loop {
        if let Some(end) = find(&raw, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
            let length = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()));
            if length.is_some_and(|n| raw.len() >= end + 4 + n) {
                break;
            }
        }
        match up.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) if raw.len() + n <= MAX_BODY => raw.extend_from_slice(&chunk[..n]),
            _ => return Err(502),
        }
    }
    let end = find(&raw, b"\r\n\r\n").ok_or(502u16)?;
    let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
    if head.strip_prefix("http/1.").and_then(|h| h.get(2..5)) != Some("200") {
        return Err(502);
    }
    let chunked = head.lines().any(|l| l.strip_prefix("transfer-encoding:").is_some_and(|v| v.trim() == "chunked"));
    let body = if chunked { dechunk(&raw[end + 4..]).ok_or(502u16)? } else { raw[end + 4..].to_vec() };
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|_| 502u16)?;
    let text = |x: Option<&serde_json::Value>| x.filter(|x| x.is_string()).cloned();
    // The Hugging Face cache's entries are dropped: the writer's other models aren't any extension's business.
    let entries = v.get("data").and_then(|d| d.as_array()).ok_or(502u16)?;
    let data: Vec<serde_json::Value> = entries.iter().filter(|m| m.get("source").and_then(|s| s.as_str()) != Some("cache")).map(|m| {
        let mut out = serde_json::Map::new();
        for key in ["id", "object", "source"] {
            if let Some(x) = text(m.get(key)) {
                out.insert(key.into(), x);
            }
        }
        if let Some(value) = text(m.get("status").and_then(|s| s.get("value"))) {
            let mut status = serde_json::json!({ "value": value });
            // a model that failed to load stays "unloaded" with failed: true; kept, so it isn't shown as present
            if m.get("status").and_then(|s| s.get("failed")) == Some(&serde_json::Value::Bool(true)) {
                status["failed"] = true.into();
            }
            out.insert("status".into(), status);
        }
        out.into()
    }).collect();
    let mut top = serde_json::json!({ "data": data });
    if let Some(object) = text(v.get("object")) {
        top["object"] = object;
    }
    let body = top.to_string();
    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = client.write_all(reply.as_bytes()); // a client that went away gets nothing more
    Ok(())
}

/// Whether the client has closed (or reset) its end: a peek finds the end of the stream, or an error other than "nothing yet".
fn client_gone(client: &TcpStream) -> bool {
    if client.set_nonblocking(true).is_err() {
        return false;
    }
    let gone = match client.peek(&mut [0u8; 1]) {
        Ok(n) => n == 0,
        Err(e) => e.kind() != io::ErrorKind::WouldBlock,
    };
    let _ = client.set_nonblocking(false);
    gone
}

/// One read from the client into `buf`, within the request's deadline: 408 when it passes, 400 when the client closes.
fn read_more(client: &mut TcpStream, buf: &mut Vec<u8>, deadline: Instant) -> Result<(), u16> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(408);
    }
    client.set_read_timeout(Some(left)).map_err(|_| 408u16)?;
    let mut chunk = [0u8; 8192];
    match client.read(&mut chunk) {
        Ok(0) => Err(400),
        Ok(n) => {
            buf.extend_from_slice(&chunk[..n]);
            Ok(())
        }
        Err(_) => Err(408),
    }
}

/// The request line and headers (without the final blank line), strictly: UTF-8, CRLF only, `METHOD SP target SP HTTP/1.x`,
/// header names that are tokens with no space before the colon, no folded lines, no control characters in values.
fn parse(head: &[u8]) -> Result<Request, u16> {
    let text = std::str::from_utf8(head).map_err(|_| 400u16)?;
    let mut lines = text.split("\r\n");
    let parts: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    let [method, target, version] = parts[..] else { return Err(400) };
    if !is_token(method) || target.is_empty() || target.chars().any(char::is_control) || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(400);
    }
    let mut headers = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        let value = value.trim_matches([' ', '\t']);
        if !is_token(name) || value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(400);
        }
        headers.push((name.to_string(), value.to_string()));
    }
    Ok(Request { method: method.to_string(), target: target.to_string(), headers })
}

fn is_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// A chunked body decoded (None if it's cut short or malformed).
pub(crate) fn dechunk(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line = find(b, b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&b[..line]).ok()?.split(';').next()?.trim(), 16).ok()?;
        b = &b[line + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b.get(size + 2..)?;
    }
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn refuse(client: &mut TcpStream, status: u16) -> io::Result<()> {
    let error = match status {
        400 => "malformed request",
        403 => "not allowed from this host or origin",
        404 => "no such route",
        408 => "request too slow",
        411 => "only Content-Length bodies are accepted",
        413 => "body too large",
        431 => "head over 16 KiB",
        503 => "too many connections",
        _ => "model server not reachable",
    };
    reply(client, status, format!("{{\"error\": \"{error}\"}}").as_bytes())
}

/// A whole JSON reply, then close.
fn reply(client: &mut TcpStream, status: u16, body: &[u8]) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Bad Gateway",
    };
    let head = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    client.write_all(&[head.as_bytes(), body].concat())
}

/// Ends the connection: no more writes, then unread client bytes are drained for up to LINGER so the close isn't a reset.
fn linger(mut client: TcpStream) {
    let _ = client.shutdown(Shutdown::Write);
    let until = Instant::now() + LINGER;
    let mut sink = [0u8; 8192];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || client.set_read_timeout(Some(left)).is_err() || !matches!(client.read(&mut sink), Ok(n) if n > 0) {
            break;
        }
    }
}
