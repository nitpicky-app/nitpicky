//! The llama-server client and rewrite_with_model against a fake server on a free port.
use nitpicky_engine::edits;
use nitpicky_engine::rewrite::{rewrite_with, rewrite_with_model, Hook, Options, PartAt, Rewritten, NOTHING_BACK};
use nitpicky_engine::server::{Server, ServerError};
use nitpicky_engine::{Careful, Checked, Checker, Grammar, RuleSet};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MODEL: &str = "nitpicky-rewriter-1.7b.Q8_0.gguf";
const GRAMMAR: &str = "nitpicky-grammar-12b.Q4_K_M.gguf";
const TEXT: &str = "We tested the new engine on Monday and it worked well.";
const GOOD: &str = "On Monday we tried the new engine, and it worked well.";
const OTHER: &str = "We gave the new engine a try on Monday, and it worked well.";

/// What a fake server sends back for a request, and whether it then leaves the socket open (keep-alive).
struct Reply {
    raw: Vec<u8>,
    keep_open: bool,
}

fn status(line: &str, body: impl AsRef<[u8]>) -> Reply {
    let body = body.as_ref();
    let mut raw = format!("HTTP/1.1 {line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
    raw.extend_from_slice(body);
    Reply { raw, keep_open: false }
}

/// A reply with exactly these bytes, then the socket closed (`keep_open` false) or left open.
fn raw(bytes: impl AsRef<[u8]>, keep_open: bool) -> Reply {
    Reply { raw: bytes.as_ref().to_vec(), keep_open }
}

fn ok(body: &str) -> Reply {
    status("200 OK", body)
}

/// A server answering each request through `handler(request line, body)`. Returns its URL and every request head it got (request
/// line and headers, one string each).
fn serve(mut handler: impl FnMut(&str, &[u8]) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heads = Arc::new(Mutex::new(Vec::new()));
    let log = heads.clone();
    thread::spawn(move || {
        let mut open = Vec::new(); // sockets kept open while the test runs
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut head, mut length) = (String::new(), String::new(), 0);
            reader.read_line(&mut first).unwrap();
            head.push_str(&first);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            log.lock().unwrap().push(head);
            let reply = handler(first.trim_end(), &body);
            stream.write_all(&reply.raw).unwrap();
            if reply.keep_open {
                open.push((stream, reader));
            }
        }
    });
    (url, heads)
}

fn models_reply() -> Reply {
    ok(&serde_json::json!({"data": [{"id": GRAMMAR}, {"id": "old.gguf", "source": "cache"}, {"id": MODEL}]}).to_string())
}

/// A server that lists the 12B, a cached entry and the rewriter at /models and answers each /completion with the next of `answers`. Returns its URL and
/// the bodies of the /completion requests it got.
fn fake(answers: &[&str]) -> (String, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, mut answers) = (seen.clone(), answers.iter().map(|a| a.to_string()).collect::<Vec<_>>().into_iter());
    let (url, _) = serve(move |first, body| {
        if first.starts_with("GET /models ") {
            models_reply()
        } else if first.starts_with("POST /tokenize ") {
            status("404 Not Found", "{}") // a server without it (an old gate): the rewriter decodes plainly
        } else {
            assert!(first.starts_with("POST /completion "), "{first}");
            log.lock().unwrap().push(serde_json::from_slice(body).unwrap());
            ok(&serde_json::json!({"content": answers.next().expect("more requests than answers")}).to_string())
        }
    });
    (url, seen)
}

fn server(url: &str) -> Server {
    Server::new(url, Duration::from_secs(5))
}

fn count(heads: &Arc<Mutex<Vec<String>>>, start: &str) -> usize {
    heads.lock().unwrap().iter().filter(|h| h.starts_with(start)).count()
}

#[test]
fn retry_on_copy() {
    let (url, seen) = fake(&[TEXT, GOOD]);
    let got = rewrite_with_model(&server(&url), TEXT, &|| false, None).unwrap();
    assert_eq!((got.text.as_str(), got.tries, got.problems), (GOOD, 2, vec![Vec::<String>::new()]));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!((&seen[0]["temperature"], &seen[0]["top_k"], &seen[0]["model"], &seen[0]["stream"]), (&0.into(), &1.into(), &MODEL.into(), &true.into()));
    assert_eq!((&seen[1]["temperature"], &seen[1]["seed"], &seen[1]["top_p"], &seen[1]["top_k"]), (&0.7.into(), &14.into(), &0.8.into(), &20.into()));
    assert_eq!(seen[1]["prompt"], format!("Rewrite this text so it reads more clearly, in the writer's own voice: {TEXT}\nRewritten:"));
}

#[test]
fn empty_keeps_text() {
    let (url, _) = fake(&["", "  "]);
    let text = format!("  {TEXT}\n");
    let got = rewrite_with_model(&server(&url), &text, &|| false, None).unwrap();
    assert_eq!((got.text, got.tries, got.problems), (text, 2, vec![vec![NOTHING_BACK.to_string()]]));
}

/// Each passage is told as it starts, with the share of the text behind it (the panel's and the pill's progress) and the whole text as it
/// stands then: the finished passages rewritten, the rest (also given alone) the writer's own (the live view, "Keep finished parts").
#[test]
fn on_part_tells_each_passage() {
    let (url, _) = fake(&[GOOD, GOOD]);
    let told = Arc::new(Mutex::new(vec![]));
    let log = told.clone();
    let on_part: Hook<nitpicky_engine::rewrite::Tell> = Hook(Some(Arc::new(move |at, so_far: &Rewritten, rest: &str| log.lock().unwrap().push((at, so_far.clone(), rest.to_string())))));
    let opts = Options { mode: nitpicky_engine::decode::Mode::Retry, on_part, ..Default::default() };
    rewrite_with(&server(&url), &format!(" {TEXT}\n{TEXT} "), &opts, &|| false, None).unwrap();
    let told = told.lock().unwrap();
    assert_eq!(told.iter().map(|t| t.0).collect::<Vec<_>>(), [PartAt { part: 1, parts: 2, share: 0.0, len: TEXT.len() }, PartAt { part: 2, parts: 2, share: 0.5, len: TEXT.len() }]);
    assert_eq!((told[0].1.text.as_str(), told[0].2.as_str()), (format!(" {TEXT}\n{TEXT} ").as_str(), format!("{TEXT}\n{TEXT} ").as_str()));
    assert_eq!((told[1].1.text.as_str(), told[1].2.as_str()), (format!(" {GOOD}\n{TEXT} ").as_str(), format!("{TEXT} ").as_str()));
    assert_eq!((told[1].1.chunks.as_slice(), told[1].1.problems.len()), ([GOOD.to_string(), TEXT.to_string()].as_slice(), 2));
}

/// A streamed answer, one event each `gap`, as llama-server sends it (chunked, then an event with only the end of the turn).
fn drip(url_says: &'static str, gap: Duration) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let sent = Arc::new(AtomicUsize::new(0));
    let count = sent.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>().unwrap())).unwrap_or(0);
            stream.read_exact(&mut vec![0; length]).unwrap();
            if head.starts_with("GET /models ") {
                stream.write_all(&models_reply().raw).unwrap();
                continue;
            }
            if head.starts_with("POST /tokenize ") {
                stream.write_all(&status("404 Not Found", "{}").raw).unwrap();
                continue;
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
            let pieces = url_says.split_inclusive(' ').map(|w| serde_json::json!({"content": w, "tokens": [1], "stop": false})).chain([serde_json::json!({"content": "", "tokens": [], "stop": true})]);
            for piece in pieces {
                thread::sleep(gap);
                let event = format!("data: {piece}\n\n");
                if stream.write_all(format!("{:x}\r\n{event}\r\n", event.len()).as_bytes()).is_err() {
                    break; // the client hung up
                }
                count.fetch_add(1, Ordering::SeqCst);
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        }
    });
    (url, sent)
}

/// A rewrite on a busy computer ended in an error at the 2-minute limit while it was still being written. The limit is now on
/// silence: an answer that takes longer than it in all goes through while its words keep coming, and the share done follows them.
#[test]
fn a_slow_rewrite_goes_on_while_its_words_come() {
    let (url, _) = drip(GOOD, Duration::from_millis(60));
    let shares = Arc::new(Mutex::new(vec![]));
    let log = shares.clone();
    let opts = Options { on_share: Hook(Some(Arc::new(move |s| log.lock().unwrap().push(s)))), ..Default::default() };
    let patience = Duration::from_millis(400);
    let began = Instant::now();
    let got = rewrite_with(&Server::new(&url, patience), TEXT, &opts, &|| false, None).unwrap();
    assert!(began.elapsed() > patience, "{:?}", began.elapsed());
    assert_eq!(got.text, GOOD);
    let shares = shares.lock().unwrap();
    assert!(shares.len() > 1 && shares.windows(2).all(|w| w[0] < w[1]), "{shares:?}");
    assert!(shares[0] < 0.2 && shares.iter().all(|s| *s < 1.0), "{shares:?}");
}

/// Stop ends the answer under way, not only the next request: the server is told by the closed connection.
#[test]
fn stop_ends_an_answer_under_way() {
    let (url, sent) = drip(GOOD, Duration::from_millis(60));
    let seen = sent.clone();
    let err = rewrite_with_model(&server(&url), TEXT, &move || seen.load(Ordering::SeqCst) >= 2, None).unwrap_err();
    assert_eq!(err, ServerError::Cancelled);
    assert!(sent.load(Ordering::SeqCst) < 6, "{}", sent.load(Ordering::SeqCst));
}

#[test]
fn cancel_between_requests() {
    let (url, seen) = fake(&[TEXT, GOOD]);
    let asked = AtomicUsize::new(0);
    // the first request goes (the 404 on /tokenize, then the greedy try), the retry doesn't
    let stop = || asked.fetch_add(1, Ordering::SeqCst) + 1 > 2;
    let err = rewrite_with_model(&server(&url), TEXT, &stop, None).unwrap_err();
    assert_eq!(err, ServerError::Cancelled);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn grammar_mistake_retried() {
    let (url, seen) = fake(&[GOOD, OTHER]);
    let mut count = |t: &str| Ok(usize::from(t == GOOD)); // the greedy rewrite adds a mistake, the retry doesn't
    let got = rewrite_with_model(&server(&url), TEXT, &|| false, Some(&mut count)).unwrap();
    assert_eq!((got.text.as_str(), got.tries, got.problems), (OTHER, 2, vec![Vec::<String>::new()]));
    assert_eq!(seen.lock().unwrap().len(), 2);
}

#[test]
fn server_down_is_an_error() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed once dropped
    let server = Server::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2));
    // The error type is the assertion: Windows takes about 2 s to refuse a connection, and a time limit here failed in a loaded full run.
    assert!(matches!(rewrite_with_model(&server, TEXT, &|| false, None), Err(ServerError::Down(_))));
    assert!(matches!(server.grammar("I has a cat.", &[]), Err(ServerError::Down(_))));
}

#[test]
fn grammar_request() {
    let (url, seen) = fake(&["I have a cat.\n"]);
    let server = server(&url);
    assert_eq!(server.models().unwrap(), [GRAMMAR, MODEL]); // not the router's cached entry
    assert_eq!(server.grammar("I has a cat.", &[]).unwrap(), "I have a cat."); // the first line, trimmed (max.py)
    let expected = serde_json::json!({"prompt": "Fix grammatical errors in this sentence: I has a cat.\nCorrected:", "temperature": 0, "top_k": 1,
        "repeat_penalty": 1.0, "n_predict": 64, "stop": ["\n"], "model": GRAMMAR, "stream": false});
    assert_eq!(seen.lock().unwrap()[0], expected);
}

/// An empty answer keeps the sentence (max.py's fallback), never a suggestion to delete it.
#[test]
fn grammar_empty_answer_keeps_the_sentence() {
    let (url, _) = fake(&["  ", "\nI have a cat."]);
    let server = server(&url);
    assert_eq!(server.grammar("Hi.", &[]).unwrap(), "Hi.");
    assert_eq!(server.grammar("Hi.", &[]).unwrap(), "Hi.");
}

/// llama-server answers with Content-Length and keeps the socket open: the reply is read by its length, not by waiting for the close.
#[test]
fn keep_alive_reply_is_read_by_length() {
    let (url, _) = serve(|_, _| Reply { keep_open: true, ..ok(r#"{"data": [{"id": "a"}]}"#) });
    let t0 = Instant::now();
    assert_eq!(server(&url).models().unwrap(), ["a"]);
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
}

#[test]
fn request_says_connection_close() {
    let (url, heads) = serve(|_, _| ok(r#"{"data": []}"#));
    server(&url).models().unwrap();
    let head = heads.lock().unwrap()[0].to_ascii_lowercase();
    assert!(head.contains("connection: close"), "{head}");
}

/// Windows gives ::1 first for "localhost" and takes about 2 s to refuse it when the server listens on 127.0.0.1 only.
#[test]
fn localhost_answers_at_once() {
    let (url, _) = serve(|_, _| models_reply());
    let from = Instant::now();
    server(&url.replace("127.0.0.1", "localhost")).models().unwrap();
    assert!(from.elapsed() < Duration::from_secs(1), "{:?}", from.elapsed());
}

#[test]
fn grammar_asks_models_once() {
    let (url, heads) = serve(|first, _| if first.starts_with("GET /models ") { models_reply() } else { ok(r#"{"content": "I have a cat."}"#) });
    let server = server(&url);
    for _ in 0..3 {
        assert_eq!(server.grammar("I has a cat.", &[]).unwrap(), "I have a cat.");
    }
    assert_eq!((count(&heads, "GET /models "), count(&heads, "POST /completion ")), (1, 3));
}

/// A model the server no longer has (HTTP 404 naming it) is looked up again; so is one that wasn't there at the first look.
#[test]
fn model_is_asked_again_after_404_or_missing() {
    let mut completions = 0;
    let (url, heads) = serve(move |first, _| {
        if first.starts_with("GET /models ") {
            return models_reply();
        }
        completions += 1;
        if completions == 1 {
            status("404 Not Found", format!(r#"{{"error": "model {GRAMMAR} not found"}}"#))
        } else {
            ok(r#"{"content": "I have a cat."}"#)
        }
    });
    let first = server(&url);
    assert!(matches!(first.grammar("I has a cat.", &[]), Err(ServerError::Http(404, _))));
    assert_eq!(first.grammar("I has a cat.", &[]).unwrap(), "I have a cat.");
    assert_eq!(count(&heads, "GET /models "), 2);

    let (url, heads) = serve(|_, _| ok(r#"{"data": []}"#));
    let server = server(&url);
    for _ in 0..2 {
        assert_eq!(server.grammar("Hi.", &[]).unwrap_err(), ServerError::Missing("grammar"));
    }
    assert_eq!(count(&heads, "GET /models "), 2); // nothing was cached, so each call looked again
}

#[test]
fn errors_are_typed() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed once dropped
    let closed = Server::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2));
    assert!(matches!(closed.models(), Err(ServerError::Down(_))));

    let (url, _) = serve(|_, _| ok(&serde_json::json!({"data": [{"id": MODEL}]}).to_string()));
    let err = server(&url).grammar("Hi.", &[]).unwrap_err();
    assert_eq!((&err, err.to_string()), (&ServerError::Missing("grammar"), "no grammar model on llama-server".to_string()));

    let (url, _) = serve(|_, _| status("500 Internal Server Error", "boom"));
    assert_eq!(server(&url).models().unwrap_err(), ServerError::Http(500, "boom".into()));

    let (url, _) = serve(|_, _| ok("not json"));
    assert!(matches!(server(&url).models(), Err(ServerError::Bad(_))));
    // llama-server's router answers a stream:false request chunked; the engine decodes it.
    let body = r#"{"data":[{"id":"a"}]}"#;
    let (url, _) = serve(move |_, _| raw(format!("HTTP/1.1 200 OK\r\nTRANSFER-encoding: Chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()), false));
    assert_eq!(server(&url).models().unwrap(), ["a"]);

    let (url, seen) = fake(&[TEXT]);
    assert_eq!(rewrite_with_model(&server(&url), TEXT, &|| true, None).unwrap_err(), ServerError::Cancelled);
    assert!(seen.lock().unwrap().is_empty());

    let (url, _) = serve(|_, _| ok(&serde_json::json!({"data": [{"id": GRAMMAR}]}).to_string()));
    assert_eq!(rewrite_with_model(&server(&url), TEXT, &|| false, None).unwrap_err(), ServerError::Missing("rewriter"));
}

/// What the router (llama-server build 12144) sends for a stream:false /completion: chunked, Connection: close, no Content-Length.
fn chunked(sizes_and_extensions: &[(usize, &str)], json: &str, trailers: &str) -> Vec<u8> {
    let mut out = b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n".to_vec();
    let mut rest = json.as_bytes();
    for (size, extension) in sizes_and_extensions {
        let (now, later) = rest.split_at((*size).min(rest.len()));
        out.extend_from_slice(format!("{size:X}{extension}\r\n").as_bytes());
        out.extend_from_slice(now);
        out.extend_from_slice(b"\r\n");
        rest = later;
    }
    out.extend_from_slice(format!("0\r\n{trailers}\r\n").as_bytes());
    out
}

#[test]
fn chunked_router_reply_is_decoded() {
    let json = format!(r#"{{"index":0,"content":"{}","stop":true}}"#, "a".repeat(3000));
    let rest = json.len() - 0x677 - 17;
    let bytes = chunked(&[(0x677, ""), (17, ";x=y"), (rest, "")], &json, "X-Trailer: 1\r\nY: 2\r\n");
    assert!(bytes.windows(5).any(|w| w == b"677\r\n"));
    let (url, _) = serve(move |_, _| raw(&bytes, false));
    assert_eq!(server(&url).complete(serde_json::json!({"prompt": "x"}), MODEL).unwrap(), "a".repeat(3000));
}

#[test]
fn chunked_cut_short_is_down_and_huge_chunk_is_bad() {
    let json = r#"{"content":"abc"}"#;
    let mut cut = chunked(&[(json.len(), "")], json, "");
    cut.truncate(cut.len() - 8); // inside the last chunk's data
    let (url, _) = serve(move |_, _| raw(&cut, false));
    assert!(matches!(server(&url).complete(serde_json::json!({}), MODEL), Err(ServerError::Down(_))));
    let (url, _) = serve(|_, _| raw("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2000000\r\n", true)); // 32 MiB
    let t0 = Instant::now();
    assert!(matches!(server(&url).complete(serde_json::json!({}), MODEL), Err(ServerError::Bad(_))));
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
    let (url, _) = serve(|_, _| raw("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", true));
    assert!(matches!(server(&url).complete(serde_json::json!({}), MODEL), Err(ServerError::Bad(_))));
}

/// A Content-Length that can't be trusted is Bad at once, not a wait for the close.
#[test]
fn bad_content_length_is_bad_without_waiting() {
    for lengths in ["Content-Length: abc", "Content-Length: -1", "Content-Length: 5, 5", "Content-Length: 5\r\nContent-Length: 7"] {
        let reply = format!("HTTP/1.1 200 OK\r\n{lengths}\r\n\r\n{{\"data\": []}}");
        let (url, _) = serve(move |_, _| raw(&reply, true));
        let t0 = Instant::now();
        assert!(matches!(server(&url).models(), Err(ServerError::Bad(_))), "{lengths}");
        assert!(t0.elapsed() < Duration::from_secs(1), "{lengths}: {:?}", t0.elapsed());
    }
    // Two headers that agree are fine.
    let (url, _) = serve(|_, _| raw("HTTP/1.1 200 OK\r\nContent-Length: 12\r\ncontent-length: 12\r\n\r\n{\"data\": []}", true));
    assert!(server(&url).models().unwrap().is_empty());
}

/// A header line or head of any size is read whole today; one over the cap is Bad, and so is a header that isn't UTF-8 (not Down).
#[test]
fn an_endless_or_unreadable_head_is_bad() {
    let long_line = format!("HTTP/1.1 200 OK\r\nX-Pad: {}\r\n\r\n{{\"data\": []}}", "a".repeat(100 << 10));
    let many_lines = format!("HTTP/1.1 200 OK\r\n{}\r\n{{\"data\": []}}", "X-A: b\r\n".repeat(20_000));
    let no_newline = format!("HTTP/1.1 200 OK\r\nX-Pad: {}", "a".repeat(200 << 10));
    let mut not_utf8 = b"HTTP/1.1 200 OK\r\nX-Name: caf\xe9\r\n\r\n{\"data\": []}".to_vec();
    for head in [long_line.into_bytes(), many_lines.into_bytes(), no_newline.into_bytes(), std::mem::take(&mut not_utf8)] {
        let (url, _) = serve(move |_, _| raw(&head, true));
        let t0 = Instant::now();
        let got = server(&url).models();
        assert!(matches!(got, Err(ServerError::Bad(_))), "{got:?}");
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    }
}

#[test]
fn closed_inside_the_headers_is_down() {
    let (url, _) = serve(|_, _| raw("HTTP/1.1 200 OK\r\nContent-Le", false));
    assert!(matches!(server(&url).models(), Err(ServerError::Down(_))));
}

/// The stale-id check reads the whole error body, whatever its length or encoding.
#[test]
fn stale_model_check_reads_the_full_error_body() {
    let long_id = format!("nitpicky-grammar-{}", "a".repeat(143));
    assert_eq!(long_id.len(), 160);
    let cases: [(&str, Vec<u8>); 3] = [
        ("long body naming a 160-char id past the message cut", format!("{} {long_id}", "x".repeat(300)).into_bytes()),
        ("the router's own 400", format!(r#"{{"error":{{"code":400,"message":"model '{long_id}' not found","type":"invalid_request_error"}}}}"#).into_bytes()),
        ("non-UTF-8 around the id", [b"\xff\xfe ".as_slice(), long_id.as_bytes(), b" \xc3".as_slice()].concat()),
    ];
    for (what, error) in cases {
        let id = long_id.clone();
        let mut completions = 0;
        let (url, heads) = serve(move |first, _| {
            if first.starts_with("GET /models ") {
                return ok(&serde_json::json!({"data": [{"id": id}]}).to_string());
            }
            completions += 1;
            if completions == 1 { status("400 Bad Request", &error) } else { ok(r#"{"content": "Hi."}"#) }
        });
        let s = server(&url);
        assert!(matches!(s.grammar("Hi.", &[]), Err(ServerError::Http(400, _))), "{what}");
        assert_eq!(s.grammar("Hi.", &[]).unwrap(), "Hi.", "{what}");
        assert_eq!(count(&heads, "GET /models "), 2, "{what}: the id was not looked up again");
    }
    // A 400 that doesn't name the model keeps the cache.
    let mut completions = 0;
    let (url, heads) = serve(move |first, _| {
        if first.starts_with("GET /models ") {
            return models_reply();
        }
        completions += 1;
        if completions == 1 { status("400 Bad Request", "bad prompt") } else { ok(r#"{"content": "Hi."}"#) }
    });
    let s = server(&url);
    assert!(matches!(s.grammar("Hi.", &[]), Err(ServerError::Http(400, _))));
    s.grammar("Hi.", &[]).unwrap();
    assert_eq!(count(&heads, "GET /models "), 1);
}

/// A Checker on the int8 tagger (data/onnx/browser2-heads, not in git, a quick load), in a folder of its own; None without it.
fn checker(name: &str) -> Option<Checker> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/onnx/browser2-heads");
    if !dir.join("model.int8-heads.onnx").exists() {
        eprintln!("SKIP: {} missing", dir.display());
        return None;
    }
    let tmp = std::env::temp_dir().join(format!("nitpicky-careful-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                       ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
        std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
    }
    Some(Checker::new(Grammar::load(&tmp, 1).unwrap()))
}

fn closed() -> Server {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed once dropped
    Server::new(&format!("http://127.0.0.1:{port}"), Duration::from_secs(2))
}

/// The 12B's answers are cached per sentence: the same text again asks nothing. Positions are in the whole text, and the answer's
/// inner spaces are collapsed as max.py does before the filters.
#[test]
fn careful_uses_its_cache() {
    let Some(mut checker) = checker("cache") else { return };
    let (url, seen) = fake(&["Hello there.", "I  have a  cat."]);
    let s = server(&url);
    let text = "Hello there. I has a cat.";
    let first = checker.check_careful(&s, text, &[], &|| false, &RuleSet::default()).unwrap();
    assert_eq!(first.suggestions.len(), 1, "{first:?}");
    let e = &first.suggestions[0];
    assert_eq!((e.start, e.end, e.replacement.as_str(), e.kind.as_deref(), first.partial), (15, 18, "have", Some("grammar"), false));
    assert_eq!(checker.check_careful(&s, text, &[], &|| false, &RuleSet::default()).unwrap(), first);
    assert_eq!(seen.lock().unwrap().len(), 2);
}

/// The careful stage alone (the desktop app's /nitpicky/careful) needs no grammar model: the same answers, cached the same way,
/// positions in characters.
#[test]
fn careful_alone_needs_no_grammar() {
    let (url, seen) = fake(&["Hello there.", "😀 I have a cat."]);
    let (s, mut careful) = (server(&url), Careful::default());
    let text = "Hello there. 😀 I has a cat.";
    let got = careful.check(&s, text, &[], &|| false, &RuleSet::default()).unwrap();
    let e = &got.suggestions[0];
    assert_eq!((got.suggestions.len(), e.start, e.end, e.replacement.as_str(), got.partial), (1, 17, 20, "have", false), "{got:?}");
    assert_eq!(careful.check(&s, text, &[], &|| false, &RuleSet::default()).unwrap(), got);
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(careful.check(&s, "Not cached yet.", &[], &|| true, &RuleSet::default()), Err(ServerError::Cancelled));
}

/// A failed spelling merge leaves the sentence's voice text, marks the answer partial (so the extension asks again), is not cached,
/// and costs no second 12B call; the next call's merge that works gives the whole answer.
#[test]
fn careful_failed_merge_is_partial_and_asked_again() {
    let (url, seen) = fake(&["I have a cat."]);
    let (s, mut careful) = (server(&url), Careful::default());
    let mut broken = |_: &str, _: &str, _: &[(String, bool)], _: bool, _: &str, _: &RuleSet| -> Result<String, String> { Err("busy".into()) };
    let got = careful.check_with(&s, "I has a cat.", &[], &|| false, &mut broken, &RuleSet::default()).unwrap();
    assert_eq!((got.suggestions.len(), got.partial), (1, true), "{got:?}");
    let mut fine = |_: &str, voice: &str, _: &[(String, bool)], _: bool, _: &str, _: &RuleSet| -> Result<String, String> { Ok(voice.to_string()) };
    let got = careful.check_with(&s, "I has a cat.", &[], &|| false, &mut fine, &RuleSet::default()).unwrap();
    assert_eq!((got.suggestions.len(), got.partial), (1, false), "{got:?}");
    assert_eq!(seen.lock().unwrap().len(), 1, "the 12B was asked once");
}

#[test]
fn careful_cancel_between_sentences() {
    let Some(mut checker) = checker("cancel") else { return };
    let (url, seen) = fake(&["I have a cat.", "She goes home."]);
    let stop = || !seen.lock().unwrap().is_empty(); // set once the first answer is in
    assert_eq!(checker.check_careful(&server(&url), "I has a cat. She go home.", &[], &stop, &RuleSet::default()), Err(ServerError::Cancelled));
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn careful_down_leaves_check_working() {
    let Some(mut checker) = checker("down") else { return };
    assert!(matches!(checker.check_careful(&closed(), "I has a cat.", &[], &|| false, &RuleSet::default()), Err(ServerError::Down(_))));
    assert!(!checker.check("I has a cat.", &[], &RuleSet::default()).unwrap().suggestions.is_empty());
}

#[test]
fn careful_blank_no_request() {
    let Some(mut checker) = checker("blank") else { return };
    for text in ["", "   \n "] {
        assert_eq!(checker.check_careful(&closed(), text, &[], &|| false, &RuleSet::default()).unwrap(), Checked { suggestions: vec![], ..Checked::default() });
    }
}

#[test]
fn careful_drops_hyphen_join() {
    let Some(mut checker) = checker("hyphen") else { return };
    let (url, seen) = fake(&["a wood-pigeon sat there."]);
    let got = checker.check_careful(&server(&url), "a wood pigeon sat there.", &[], &|| false, &RuleSet::default()).unwrap();
    assert_eq!(got, Checked { suggestions: vec![], ..Checked::default() });
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// The voice version's filters: a hyphen join is dropped, other edits stay, whitespace is normalized (edits.py's tests).
#[test]
fn voice_12b_filters() {
    assert_eq!(edits::without_hyphen_joins("a wood pigeon sat there.", "a wood-pigeon sat their."), "a wood pigeon sat their.");
    assert_eq!(edits::without_hyphen_joins("It  is\tfine.", "It  is\tfine."), "It is fine.");
    assert_eq!(edits::voice_12b("a wood pigeon sat there .", "a wood-pigeon sat there."), "a wood pigeon sat there.");
    assert_eq!(edits::voice_12b("I'm gonna go.", "I am going to go."), "I'm gonna go.");
    // Python's Unicode \b (max.py), where the tagger path keeps the JS's ASCII one
    assert_eq!(edits::voice_12b("Chloé'd gone home.", "Chloé had gone home."), "Chloé'd gone home.");
    assert_eq!(edits::suggestions("Chloé'd gone home.", "Chloé had gone home.").len(), 1);
    assert_eq!(edits::voice_12b("I said okã then left.", "I said oka then left."), "I said oka then left.");
    assert!(edits::suggestions("I said okã then left.", "I said oka then left.").is_empty());
    assert_eq!(edits::voice_12b("We use Ïleverage here.", "We use leverage here."), "We use Ïleverage here.");
    assert_eq!(edits::suggestions("We use Ïleverage here.", "We use leverage here.").len(), 1);
}

/// A 12B on a fake server: /models lists it, and each /completion is answered by `answer(sentence)`. Returns the URL and the
/// request heads.
fn twelve_b(answer: impl Fn(&str) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    serve(move |first, body| {
        if first.starts_with("GET /models ") {
            return models_reply();
        }
        let body: Value = serde_json::from_slice(body).unwrap();
        let prompt = body["prompt"].as_str().unwrap();
        answer(prompt.strip_prefix("Fix grammatical errors in this sentence: ").unwrap().strip_suffix("\nCorrected:").unwrap())
    })
}

fn content(text: &str) -> Reply {
    ok(&serde_json::json!({"content": text}).to_string())
}

/// The careful stage never touches the writer's spacing: an NBSP, a double space or a tab the 12B's answer (collapsed, as max.py's)
/// doesn't keep is no suggestion, and a real fix next to one leaves it as it is.
#[test]
fn careful_keeps_the_writers_spacing() {
    let Some(mut checker) = checker("spacing") else { return };
    let (url, _) = twelve_b(|s| content(&s.replace("I  has", "I have")));
    let s = server(&url);
    for text in ["We drove 10\u{A0}km to see Mr.\u{A0}Smith.", "I  have a cat.", "It is\tfine."] {
        assert_eq!(checker.check_careful(&s, text, &[], &|| false, &RuleSet::default()).unwrap(), Checked { suggestions: vec![], ..Checked::default() }, "{text:?}");
    }
    let got = checker.check_careful(&s, "I  has a cat.", &[], &|| false, &RuleSet::default()).unwrap();
    assert_eq!(got.suggestions.len(), 1, "{got:?}");
    let e = &got.suggestions[0];
    assert_eq!((e.start, e.end, e.replacement.as_str()), (3, 6, "have"));
}

/// An answer that changes too much gives no suggestions, and the sentence counts as unchecked, cached or not.
#[test]
fn careful_too_much_is_partial() {
    let Some(mut checker) = checker("toomuch") else { return };
    let (url, seen) = fake(&["A dog lay upon a rug all day."]);
    let s = server(&url);
    for _ in 0..2 {
        assert_eq!(checker.check_careful(&s, "The cat sat on the mat.", &[], &|| false, &RuleSet::default()).unwrap(), Checked { suggestions: vec![], partial: true, ..Checked::default() });
    }
    assert_eq!(seen.lock().unwrap().len(), 1);
}

/// An HTTP error for one sentence leaves it unchecked (partial, asked again next time); the others still get their suggestions.
#[test]
fn careful_http_error_is_one_sentence() {
    let Some(mut checker) = checker("http") else { return };
    let (url, heads) = twelve_b(|s| if s.contains("first") { status("400 Bad Request", "bad prompt") } else { content("I have a cat.") });
    let s = server(&url);
    let text = "This is the first one. I has a cat.";
    for asked in [2, 3] {
        let got = checker.check_careful(&s, text, &[], &|| false, &RuleSet::default()).unwrap();
        assert!(got.partial);
        assert_eq!(got.suggestions.iter().map(|e| (e.start, e.replacement.as_str())).collect::<Vec<_>>(), [(25, "have")]);
        assert_eq!(count(&heads, "POST /completion "), asked);
    }
}

/// A 12B that fails to load (the router answers 500 "failed to load" and respawns a load for every request) or a
/// gate whose llama-server is gone (502) is the whole model's failure: the careful call ends with that error after one request,
/// instead of a quiet partial result that asks again on every pause.
#[test]
fn careful_model_failure_ends_the_call() {
    let Some(mut checker) = checker("failed-load") else { return };
    for (line, body) in [("500 Internal Server Error", r#"{"error":{"code":500,"message":"model name=nitpicky-grammar-12b.Q4_K_M failed to load"}}"#),
                         ("502 Bad Gateway", r#"{"error": "model server not reachable"}"#)] {
        let (url, heads) = twelve_b(move |_| status(line, body));
        let got = checker.check_careful(&server(&url), "This is the first one. I has a cat.", &[], &|| false, &RuleSet::default());
        assert!(matches!(got, Err(ServerError::Http(code, _)) if code == 500 || code == 502), "{line}: {got:?}");
        assert_eq!(count(&heads, "POST /completion "), 1, "{line}");
    }
}

/// A deadline bounds every request's wait (the rewrite's 2 minutes across all its requests): a server slower than the time left
/// is given up on then, and once it has passed nothing is sent.
#[test]
fn a_deadline_bounds_each_request_by_the_time_left() {
    let (url, heads) = serve(|first, _| {
        if first.starts_with("POST ") {
            thread::sleep(Duration::from_secs(3));
        }
        ok(r#"{"content": "late"}"#)
    });
    let s = Server::new(&url, Duration::from_secs(120)).until(Instant::now() + Duration::from_millis(400));
    let t = Instant::now();
    assert!(matches!(s.complete(serde_json::json!({}), MODEL), Err(ServerError::Down(_))));
    assert!(t.elapsed() < Duration::from_millis(1500), "waited {:?}", t.elapsed());
    thread::sleep(Duration::from_millis(100)); // past the deadline now
    assert!(matches!(s.complete(serde_json::json!({}), MODEL), Err(ServerError::Down(_))));
    assert_eq!(count(&heads, "POST /completion "), 1, "a request went out past the deadline");
}

/// A person's own grammar model: asked in its own chat format, and what a chatty one says around the sentence is never a fix.
#[test]
fn an_own_grammar_model_is_asked_in_its_chat_format() {
    let ask = |answer: &'static str| {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let (url, _) = serve(move |first, body| {
            if first.starts_with("GET /models ") {
                return ok(r#"{"data": [{"id": "nitpicky-grammar-own"}]}"#);
            }
            let body: Value = serde_json::from_slice(body).unwrap();
            log.lock().unwrap().push((first.split(' ').nth(1).unwrap().to_string(), body.clone()));
            if first.starts_with("POST /apply-template ") {
                return ok(&serde_json::json!({"prompt": format!("<user>{}<end>", body["messages"][0]["content"].as_str().unwrap())}).to_string());
            }
            ok(&serde_json::json!({"content": answer}).to_string())
        });
        let got = server(&url).grammar("He go to school every day.", &[]).unwrap();
        let seen = seen.lock().unwrap().clone();
        (got, seen)
    };
    let (got, seen) = ask("He goes to school every day.");
    assert_eq!(got, "He goes to school every day.");
    assert_eq!(seen[0].0, "/apply-template");
    assert_eq!((&seen[0].1["model"], &seen[0].1["chat_template_kwargs"]["enable_thinking"]), (&"nitpicky-grammar-own".into(), &false.into()));
    let prompt = seen[1].1["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("<user>Fix only the") && prompt.ends_with("He go to school every day.<end>"), "{prompt}");
    for chatty in ["Sure! Here is the corrected sentence:", "<think>Let me see.", ""] {
        assert_eq!(ask(chatty).0, "He go to school every day.", "{chatty}: no fix");
    }
}

/// An own model that rewords the sentence instead of fixing it shows nothing: the same limits as our 12B's answers.
#[test]
fn an_own_model_that_rewords_shows_no_fix() {
    assert!(edits::voice_12b_edits_with("He go to school every day.", "Every single day, the young boy attends his classes.", &RuleSet::default().sw()).is_empty());
}
