//! llama-server on this computer (default http://127.0.0.1:8080), asked as the extension asks it: `/models`, and `/completion`
//! with the extension's request bodies and `stream: false` (the app has no 30-second worker limit to stream around).
//!
//! Plain HTTP/1.1 over std's TcpStream with `Connection: close`: the server is local and never TLS. llama-server may still keep
//! the socket open after its reply, so the reply is read by its Content-Length, and to the close only when it has none. The
//! router answers a `stream: false` request with `Transfer-Encoding: chunked` and no Content-Length, which is decoded here.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The most a reply body may be (a rewrite or a model list is a few KiB).
const MAX_BODY: u64 = 16 << 20;

/// The most one header line, and the whole head, may be (llama-server's are a few hundred bytes).
const MAX_HEAD_LINE: usize = 8 << 10;
const MAX_HEAD: usize = 64 << 10;

/// One line into `line` (cleared first), at most `MAX_HEAD_LINE` bytes: a longer one, or one that isn't UTF-8, is an InvalidData error.
fn head_line(reader: &mut impl BufRead, line: &mut String) -> std::io::Result<usize> {
    line.clear();
    let n = reader.take(MAX_HEAD_LINE as u64 + 1).read_line(line)?;
    if n > MAX_HEAD_LINE {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(n)
}

/// Why a request to llama-server gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerError {
    /// Not answering (not running, refused, timed out, cut off).
    Down(String),
    /// Running, but without a model of this kind ("grammar", "rewriter").
    Missing(&'static str),
    /// An HTTP status other than 200, with its whole body (read as lossy UTF-8; `Display` shows the start of it).
    Http(u16, String),
    /// An answer that isn't what llama-server sends (not JSON, a Content-Length or chunk size that can't be read, too big...).
    Bad(String),
    /// `should_stop` said to stop.
    Cancelled,
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ServerError::Down(why) => f.write_str(why),
            ServerError::Missing(kind) => write!(f, "no {kind} model on llama-server"),
            ServerError::Http(code, body) => write!(f, "llama-server answered {code}: {}", body.chars().take(200).collect::<String>()),
            ServerError::Bad(why) => f.write_str(why),
            ServerError::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for ServerError {}

pub struct Server {
    host: String,
    timeout: Duration,
    /// `until`: no request starts after it, and each waits at most the time left.
    deadline: Option<Instant>,
    /// Each kind's resolved model id; a kind is left out until a lookup finds one.
    models: Mutex<HashMap<&'static str, String>>,
}

/// The id a person's own grammar model is listed under (nitpicky_server's supervisor), and what it is asked, before the sentence.
const OWN_GRAMMAR: &str = "nitpicky-grammar-own";
pub const OWN_GRAMMAR_ASK: &str = "Fix only the spelling, grammar and punctuation mistakes in this sentence. Change as few words as possible. Reply with the sentence only.\n\n";

/// The id fragment each kind of model is found by (the JS's /name/i).
fn name_of(kind: &str) -> &'static str {
    match kind {
        "grammar" => "nitpicky-grammar",
        _ => "nitpicky-rewriter",
    }
}

/// `host`'s addresses, IPv4 first: "localhost" is ::1 first on Windows, and llama-server listens on 127.0.0.1, so each call waited about 2 s for ::1 to refuse.
fn addresses(host: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    let mut all: Vec<_> = host.to_socket_addrs()?.collect();
    all.sort_by_key(|a| a.is_ipv6());
    Ok(all)
}

impl Server {
    /// `url`: "http://host:port". `timeout` bounds connecting, and each wait for the server: a rewrite's answer comes word by word (`post`),
    /// so for one it is the longest silence; any other answer arrives at once, so it is the whole wait.
    pub fn new(url: &str, timeout: Duration) -> Server {
        let host = url.strip_prefix("http://").unwrap_or(url).trim_end_matches('/');
        let host = if host.contains(':') { host.to_string() } else { format!("{host}:80") };
        Server { host, timeout, deadline: None, models: Mutex::new(HashMap::new()) }
    }

    /// The same server with a deadline over all its requests (a rewrite's limit): past it a request fails at once (Down), and
    /// before it each one waits at most the time left (or `timeout`, if shorter).
    // ponytail: the time left is set once per request as the socket's timeouts, which bound each read, not the whole reply;
    // llama-server sends its reply at once, so one read is the wait. Track the deadline per read if a server drips.
    pub fn until(mut self, deadline: Instant) -> Server {
        self.deadline = Some(deadline);
        self
    }

    /// The ids /models lists, without a router's cached entries (background.js's serverModels); a router lists its preset's models loaded or not.
    pub fn models(&self) -> Result<Vec<String>, ServerError> {
        let reply = self.call("GET", "/models", "")?;
        let data = reply["data"].as_array().ok_or_else(|| ServerError::Bad("llama-server's /models has no data".into()))?;
        Ok(data.iter().filter(|m| m["source"] != "cache").filter_map(|m| m["id"].as_str().map(String::from)).collect())
    }

    /// The first model whose id contains `name`, ignoring ASCII case (the JS's /name/i).
    pub fn find_model(&self, name: &str) -> Result<Option<String>, ServerError> {
        Ok(self.models()?.into_iter().find(|id| id.to_ascii_lowercase().contains(name)))
    }

    /// The id of the `kind` model ("grammar" or "rewriter"). `/models` is asked once: the id is kept until a request names it in
    /// an HTTP 400 or 404 (see `complete`), and a kind that wasn't found is asked for again at the next call.
    pub fn model(&self, kind: &'static str) -> Result<String, ServerError> {
        if let Some(id) = self.models.lock().unwrap_or_else(|e| e.into_inner()).get(kind) {
            return Ok(id.clone());
        }
        let id = self.find_model(name_of(kind))?.ok_or(ServerError::Missing(kind))?;
        self.models.lock().unwrap_or_else(|e| e.into_inner()).insert(kind, id.clone());
        Ok(id)
    }

    /// The 12B's correction of one sentence: llm-engine.js complete()'s request when it asked llama-server, to the model named
    /// like nitpicky-grammar. `doc` (the document's repeated words) is for the tagger's spelling guard; the 12B's prompt has none.
    /// No neighbour-sentence context: the 12B was trained without it. A model trained
    /// with context would add a context argument here.
    pub fn grammar(&self, sentence: &str, _doc: &[(String, bool)]) -> Result<String, ServerError> {
        let model = self.model("grammar")?;
        let n_predict = sentence.encode_utf16().count().max(64);
        let plain = || format!("Fix grammatical errors in this sentence: {sentence}\nCorrected:");
        // A person's own model is asked in its own chat format, and what it says around the sentence is cut (decode.rs).
        let own = model.contains(OWN_GRAMMAR);
        let prompt = if own {
            let post = |mut body: Value| {
                body["model"] = model.as_str().into();
                self.call("POST", "/apply-template", &body.to_string())
            };
            crate::decode::chat_prompt(&format!("{OWN_GRAMMAR_ASK}{sentence}"), post)?.unwrap_or_else(plain)
        } else {
            plain()
        };
        let answer = self.complete(json!({"prompt": prompt, "temperature": 0, "top_k": 1, "repeat_penalty": 1.0, "n_predict": n_predict, "stop": ["\n"]}), &model)?;
        // max.py correct()'s answer line, the voice filters' input: the first line, Python's whitespace collapsed; an empty one keeps
        // the sentence (never a suggestion to delete it). max.py strips before taking the first line, so a leading line break gives
        // its second line there; "stop": ["\n"] means no answer here has one.
        let answer = if own { crate::decode::own_answer(sentence, &answer) } else { answer };
        let line = crate::edits::collapse_spaces(answer.lines().next().unwrap_or(""));
        Ok(if line.is_empty() { sentence.to_string() } else { line })
    }

    /// `/completion` with `body` (a JSON object) for `model`; the answer's content, as it came.
    pub fn complete(&self, mut body: Value, model: &str) -> Result<String, ServerError> {
        body["model"] = model.into();
        body["stream"] = false.into();
        match self.call("POST", "/completion", &body.to_string()) {
            Ok(reply) => Ok(reply["content"].as_str().unwrap_or_default().to_string()),
            Err(ServerError::Http(code @ (400 | 404), text)) if text.contains(model) => {
                // The server doesn't know that model any more (unloaded, renamed): look it up again next time.
                self.models.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, id| id != model);
                Err(ServerError::Http(code, text))
            }
            Err(e) => Err(e),
        }
    }

    /// `route` ("/completion", "/tokenize" or "/detokenize") with `body` for `model`: the answer's JSON. A completion is streamed, so a slow
    /// computer is told from a server that stopped: `wrote` hears how many bytes of text just came, and ends the request with false. The
    /// model's name goes into every request, as a router needs it.
    pub fn post(&self, route: &str, mut body: Value, model: &str, wrote: &dyn Fn(usize) -> bool) -> Result<Value, ServerError> {
        body["model"] = model.into();
        let reply = if route == "/completion" {
            body["stream"] = true.into();
            let mut events = Events::default();
            self.ask("POST", route, &body.to_string(), &mut |bytes| wrote(events.read(bytes))).and_then(|raw| if events.any { events.answer() } else { json_of(route, &raw) })
        } else {
            self.call("POST", route, &body.to_string())
        };
        match reply {
            Err(ServerError::Http(code @ (400 | 404), text)) if text.contains(model) => {
                self.models.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, id| id != model); // as `complete`
                Err(ServerError::Http(code, text))
            }
            other => other,
        }
    }

    fn call(&self, method: &str, path: &str, body: &str) -> Result<Value, ServerError> {
        self.ask(method, path, body, &mut |_| true).and_then(|raw| json_of(path, &raw))
    }

    /// The body of the answer to a request. `came` gets each piece of a chunked one as it arrives; false from it ends the request (Cancelled).
    fn ask(&self, method: &str, path: &str, body: &str, came: &mut dyn FnMut(&[u8]) -> bool) -> Result<Vec<u8>, ServerError> {
        let down = |e: std::io::Error| ServerError::Down(format!("llama-server at {} isn't answering: {e}", self.host));
        let wait = self.deadline.map_or(self.timeout, |d| d.saturating_duration_since(Instant::now()).min(self.timeout));
        if wait.is_zero() {
            return Err(down(std::io::ErrorKind::TimedOut.into()));
        }
        let mut last = None;
        let mut stream = None;
        for addr in addresses(&self.host).map_err(down)? {
            match TcpStream::connect_timeout(&addr, wait) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(e) => last = Some(e),
            }
        }
        let mut stream = stream.ok_or_else(|| down(last.unwrap_or_else(|| std::io::ErrorKind::AddrNotAvailable.into())))?;
        stream.set_read_timeout(Some(wait)).map_err(down)?;
        stream.set_write_timeout(Some(wait)).map_err(down)?;
        let head = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", self.host, body.len());
        stream.write_all(format!("{head}{body}").as_bytes()).map_err(down)?;
        let mut reader = BufReader::new(stream);
        let early = || ServerError::Down(format!("llama-server at {} closed the {path} answer early", self.host));
        let mut line = String::new();
        // A line that is too long or isn't UTF-8 is Bad (the server is answering, wrongly); anything else is Down.
        let unreadable = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::InvalidData => ServerError::Bad(format!("llama-server's {path} answer has a header line that is over {} KiB or isn't UTF-8", MAX_HEAD_LINE >> 10)),
            _ => down(e),
        };
        if head_line(&mut reader, &mut line).map_err(unreadable)? == 0 {
            return Err(ServerError::Down(format!("llama-server at {} closed the connection without answering {path}", self.host)));
        }
        // No Expect header is sent, so no 1xx interim reply is expected: a status other than 200 is the answer.
        let code: u16 = line.split(' ').nth(1).and_then(|c| c.trim().parse().ok()).ok_or_else(|| ServerError::Bad(format!("llama-server's {path} answer has no status line")))?;
        let (mut length, mut chunked, mut head_bytes) = (None, false, line.len());
        loop {
            let n = head_line(&mut reader, &mut line).map_err(unreadable)?;
            head_bytes += n;
            if n == 0 {
                return Err(early()); // closed inside the headers
            }
            if head_bytes > MAX_HEAD {
                return Err(ServerError::Bad(format!("llama-server's {path} answer has a head over {} KiB", MAX_HEAD >> 10)));
            }
            if line.trim().is_empty() {
                break;
            }
            let Some((name, value)) = line.split_once(':') else { continue };
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            if name == "content-length" {
                let n = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) { value.parse::<u64>().ok() } else { None };
                match (n, length) {
                    (Some(n), None) => length = Some(n),
                    (Some(n), Some(m)) if n == m => {}
                    _ => return Err(ServerError::Bad(format!("llama-server's {path} answer has a Content-Length that can't be trusted: {value:?}"))),
                }
            } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
        let mut raw = Vec::new();
        let too_big = || ServerError::Bad(format!("llama-server's {path} answer is over {} MiB", MAX_BODY >> 20));
        if chunked {
            loop {
                if head_line(&mut reader, &mut line).map_err(unreadable)? == 0 {
                    return Err(early());
                }
                let size = line.split(';').next().unwrap_or_default().trim();
                let size = u64::from_str_radix(size, 16).map_err(|_| ServerError::Bad(format!("llama-server's {path} answer has a bad chunk size {size:?}")))?;
                if size == 0 {
                    // Trailers, up to the blank line.
                    loop {
                        if head_line(&mut reader, &mut line).map_err(unreadable)? == 0 {
                            return Err(early());
                        }
                        if line.trim().is_empty() {
                            break;
                        }
                    }
                    break;
                }
                if raw.len() as u64 + size > MAX_BODY {
                    return Err(too_big());
                }
                let before = raw.len();
                (&mut reader).take(size).read_to_end(&mut raw).map_err(down)?;
                let mut crlf = [0; 2];
                if (raw.len() - before) as u64 != size || reader.read_exact(&mut crlf).is_err() || &crlf != b"\r\n" {
                    return Err(early());
                }
                if code == 200 && !came(&raw[before..]) {
                    return Err(ServerError::Cancelled);
                }
            }
        } else {
            if length.is_some_and(|n| n > MAX_BODY) {
                return Err(too_big());
            }
            reader.take(length.unwrap_or(MAX_BODY + 1)).read_to_end(&mut raw).map_err(down)?; // to the close only without a Content-Length
            if length.is_some_and(|n| raw.len() as u64 != n) {
                return Err(early());
            }
            if raw.len() as u64 > MAX_BODY {
                return Err(too_big());
            }
        }
        if code != 200 {
            // The whole body, however long or encoded: `complete` looks for the model's id in it. Display cuts it short.
            return Err(ServerError::Http(code, String::from_utf8_lossy(&raw).trim().to_string()));
        }
        Ok(raw)
    }
}

fn json_of(path: &str, raw: &[u8]) -> Result<Value, ServerError> {
    serde_json::from_slice(raw).map_err(|e| ServerError::Bad(format!("llama-server's {path} answer: {e}")))
}

/// A streamed completion (`data: {...}` lines) put together as the one answer it would have been: its text and its tokens, in order.
#[derive(Default)]
struct Events {
    pending: Vec<u8>,
    any: bool,
    content: String,
    tokens: Vec<Value>,
    error: Option<String>,
}

impl Events {
    /// The bytes of text that `bytes` brought.
    fn read(&mut self, bytes: &[u8]) -> usize {
        let before = self.content.len();
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let Some(event) = line.strip_prefix(b"data: ").and_then(|l| serde_json::from_slice::<Value>(l).ok()) else { continue };
            self.any = true;
            self.content += event["content"].as_str().unwrap_or_default();
            self.tokens.extend(event["tokens"].as_array().into_iter().flatten().cloned());
            if !event["error"].is_null() {
                self.error = Some(event["error"].to_string());
            }
        }
        self.content.len() - before
    }

    fn answer(self) -> Result<Value, ServerError> {
        self.error.map_or_else(|| Ok(json!({"content": self.content, "tokens": self.tokens})), |e| Err(ServerError::Bad(format!("llama-server stopped the answer: {e}"))))
    }
}
