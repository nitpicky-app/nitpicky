//! The speech models Settings > Dictation lists: the catalog the extension shares (extension/lib/dictation-models.json, built in), whether each is in the
//! models folder (`<models>/speech/<id>`), and Download and Remove. A download is the one place this app opens a connection, and only on the writer's
//! click: each file comes to `<name>.part`, its SHA-256 is checked against the catalog, and only then is it renamed, so a stopped or damaged download
//! never leaves a half file that looks like a model. When the connection stops, the `.part` stays, and the next Download asks only for the rest.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

const CATALOG: &str = include_str!("../../../../extension/lib/dictation-models.json");

/// One catalog entry (the fields the app uses; the file has more).
#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub role: String,
    pub apps: Vec<String>,
    pub download_mb: f64,
    pub memory_gb: Option<f64>,
    pub wer_clean: f64,
    pub wer_other: f64,
    pub seconds_per_10s: BTreeMap<String, f64>,
    pub licence: String,
    pub credit: String,
    pub url: String,
    /// File name -> URL, and file name -> SHA-256.
    pub files: BTreeMap<String, String>,
    pub sha256: BTreeMap<String, String>,
}

/// The models the desktop app offers, in the catalog's order.
pub fn desktop() -> Vec<Entry> {
    let all: Vec<Entry> = serde_json::from_str(CATALOG).expect("extension/lib/dictation-models.json is built into the app");
    all.into_iter().filter(|e| e.apps.iter().any(|a| a == "desktop")).collect()
}

pub fn find(id: &str) -> Option<Entry> {
    desktop().into_iter().find(|e| e.id == id)
}

/// The folder a model's files go to.
pub fn folder(models: &Path, id: &str) -> PathBuf {
    models.join("speech").join(id)
}

/// Whether every file of the model is in its folder.
pub fn installed(models: &Path, e: &Entry) -> bool {
    e.files.keys().all(|f| folder(models, &e.id).join(f).is_file())
}

/// What Settings lists: the catalog's numbers (word errors as percent) and whether it is installed.
pub fn listing(models: &Path) -> Vec<serde_json::Value> {
    desktop()
        .iter()
        .map(|e| {
            let pct = |x: f64| (x * 10_000.0).round() / 100.0;
            serde_json::json!({
                "id": e.id, "name": e.name, "role": e.role, "downloadMb": e.download_mb, "memoryGb": e.memory_gb, "werClean": pct(e.wer_clean), "werOther": pct(e.wer_other),
                "secondsPer10s": e.seconds_per_10s, "licence": e.licence, "credit": e.credit, "url": e.url,
                "installed": installed(models, e),
            })
        })
        .collect()
}

/// Deletes the model's folder in the models folder (a model that is only in a checkout's data/ is not ours to delete).
pub fn remove(models: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("That isn't a model.".into());
    }
    let dir = folder(models, id);
    if !dir.is_dir() {
        return Err("That model isn't in the models folder.".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("Couldn't remove the model ({e}). If Nitpicky is using it, turn Dictation off or quit Nitpicky and try again."))
}

pub fn agent() -> ureq::Agent {
    use std::time::Duration;
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    // No limit on the whole body: a model is hundreds of MB on a slow line. A stalled connection still fails at its first byte.
    ureq::Agent::config_builder().tls_config(tls).timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).build().into()
}

/// The download stops when no data has come for this long.
pub const STALL: std::time::Duration = std::time::Duration::from_secs(30);
/// What a cancelled download says (the writer pressed Cancel).
pub const CANCELLED: &str = "The download was cancelled.";
/// A file the server says isn't there or isn't public (404, 401, 403): the model isn't published yet.
const NOT_YET: &str = "not available yet";
const DAMAGED: &str = "the file arrived damaged (its checksum is wrong)";
/// The connection gave out: what has arrived stays for the next try.
const STOPPED: &str = "the download stopped: ";
/// Set by the Cancel button, cleared when a download starts.
pub static CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One file to its place: to `<dest>.part` (after what an earlier try left there), hashed as it arrives, renamed when the hash is `sha256`. `progress` gets the bytes of this file so far. The body is read
/// on a thread of its own so that a body that stops arriving (the socket has no read timeout) ends here after `stall`, and a cancel is seen within a quarter second.
// ponytail: the reading thread stays blocked in its read until the socket gives up; it holds no file and sends into a closed channel, then ends.
fn fetch(agent: &ureq::Agent, url: &str, sha256: &str, dest: &Path, progress: &mut dyn FnMut(u64), stall: std::time::Duration, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let place = || std::fs::rename(&part, dest).map_err(|e| format!("couldn't place {}: {e}", dest.display()));
    let is_right = |hash: &Sha256| hash.clone().finalize().iter().map(|b| format!("{b:02x}")).collect::<String>().eq_ignore_ascii_case(sha256);
    let result = (|| {
        let (mut hash, mut done) = (Sha256::new(), 0u64);
        if let Ok(mut before) = std::fs::File::open(&part) {
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = before.read(&mut buf).map_err(|e| format!("couldn't read {}: {e}", part.display()))?;
                if n == 0 {
                    break;
                }
                if cancel.load(Relaxed) {
                    return Err(CANCELLED.to_string());
                }
                hash.update(&buf[..n]);
                done += n as u64;
            }
        }
        if done > 0 && is_right(&hash) {
            return place();
        }
        let request = agent.get(url);
        let request = if done > 0 { request.header("Range", format!("bytes={done}-")) } else { request };
        let response = request.call().map_err(|e| match e {
            ureq::Error::StatusCode(401 | 403 | 404) => NOT_YET.to_string(),
            ureq::Error::StatusCode(416) => DAMAGED.to_string(), // what is there is longer than the file
            e => format!("couldn't reach {}: {e}", url.split('/').nth(2).unwrap_or(url)),
        })?;
        if response.status().as_u16() != 206 {
            (hash, done) = (Sha256::new(), 0); // the whole file again
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Vec<u8>, String>>(2);
        std::thread::spawn(move || {
            let mut body = response.into_body().into_reader();
            loop {
                let mut buf = vec![0u8; 1 << 20];
                match body.read(&mut buf) {
                    Ok(0) => return drop(tx.send(Ok(vec![]))),
                    Ok(n) => {
                        buf.truncate(n);
                        if tx.send(Ok(buf)).is_err() {
                            return;
                        }
                    }
                    Err(e) => return drop(tx.send(Err(format!("{STOPPED}{e}")))),
                }
            }
        });
        let file = if done > 0 { std::fs::File::options().append(true).open(&part) } else { std::fs::File::create(&part) };
        let mut file = file.map_err(|e| format!("couldn't write {}: {e}", part.display()))?;
        let mut heard = std::time::Instant::now();
        if done > 0 {
            progress(done);
        }
        loop {
            if cancel.load(Relaxed) {
                return Err(CANCELLED.to_string());
            }
            let chunk = match rx.recv_timeout(std::time::Duration::from_millis(250).min(stall)) {
                Ok(c) => c?,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if heard.elapsed() < stall => continue,
                Err(_) => return Err(format!("{STOPPED}no data came for {} seconds", stall.as_secs().max(1))),
            };
            heard = std::time::Instant::now();
            if chunk.is_empty() {
                break;
            }
            hash.update(&chunk);
            file.write_all(&chunk).map_err(|e| format!("couldn't write {}: {e}", part.display()))?;
            done += chunk.len() as u64;
            progress(done);
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        if !is_right(&hash) {
            return Err(DAMAGED.to_string());
        }
        place()
    })();
    // A cancel, a damaged file or a full disk gives the space back.
    if result.as_ref().is_err_and(|e| e == CANCELLED || e == DAMAGED || e.starts_with("couldn't write")) {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Downloads every file of `e` that isn't in its folder yet. `progress(file, bytes of this file)`; the catalog's sizes tell the page the rest.
pub fn download(models: &Path, e: &Entry, progress: &mut dyn FnMut(&str, u64)) -> Result<(), String> {
    CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
    download_with(models, e, progress, STALL, &CANCEL)
}

/// `download` with its stall time and cancel flag given.
pub fn download_with(models: &Path, e: &Entry, progress: &mut dyn FnMut(&str, u64), stall: std::time::Duration, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let dir = folder(models, &e.id);
    let files = e.files.iter().map(|(name, url)| {
        let sha256 = e.sha256.get(name).ok_or_else(|| format!("The catalog has no checksum for {name}."))?;
        Ok(Item { dest: dir.join(name), url: url.clone(), sha256: sha256.clone() })
    });
    fetch_all(&e.name, &files.collect::<Result<Vec<_>, String>>()?, progress, stall, cancel)
}

/// One file to download: where it goes, its address and its checksum.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub dest: PathBuf,
    pub url: String,
    pub sha256: String,
}

/// Downloads the files that aren't there yet, one after another (`model_downloads.rs` uses it too). `name` is what an error calls the model.
pub fn fetch_all(name: &str, items: &[Item], progress: &mut dyn FnMut(&str, u64), stall: std::time::Duration, cancel: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    let agent = agent();
    for item in items.iter().filter(|i| !i.dest.is_file()) {
        let file = item.dest.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(dir) = item.dest.parent() {
            std::fs::create_dir_all(dir).map_err(|err| format!("Couldn't make the folder {}: {err}", dir.display()))?;
        }
        fetch(&agent, &item.url, &item.sha256, &item.dest, &mut |bytes| progress(&file, bytes), stall, cancel).map_err(|why| match why.as_str() {
            CANCELLED => why,
            NOT_YET => format!("{name} isn't available to download yet."),
            _ if why.starts_with(STOPPED) => format!("Couldn't download {name} ({file}): {why}. Download again to carry on from there."),
            _ => format!("Couldn't download {name} ({file}): {why}."),
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// A stand-in server for the model's repo: `/<name>` answers with the bytes given, anything else 404. Serves `count` requests.
    fn serve(files: Vec<(&'static str, Vec<u8>)>, count: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..count {
                let (mut s, _) = listener.accept().unwrap();
                let mut line = String::new();
                let mut reader = BufReader::new(s.try_clone().unwrap());
                reader.read_line(&mut line).unwrap();
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                match files.iter().find(|(n, _)| *n == path) {
                    Some((_, body)) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        base
    }

    fn stand_in(base: &str, files: &[(&str, &[u8])], good_sums: bool) -> Entry {
        Entry {
            id: "stand-in".into(), name: "Stand-in".into(), role: "balanced".into(), apps: vec!["desktop".into()], download_mb: 1.0, memory_gb: None, wer_clean: 0.02, wer_other: 0.04,
            seconds_per_10s: BTreeMap::new(), licence: "Apache-2.0".into(), credit: "".into(), url: base.into(),
            files: files.iter().map(|(n, _)| (n.to_string(), format!("{base}/{n}"))).collect(),
            sha256: files.iter().map(|(n, b)| (n.to_string(), if good_sums { sha(b) } else { sha(b"other") })).collect(),
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-speech-models-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The catalog the extension shares is the desktop's: Nano, balanced, with the bake-off's word errors as percent and our own copy's address.
    #[test]
    fn the_desktop_lists_the_shared_catalog() {
        let models = temp("catalog");
        let list = listing(&models);
        assert_eq!(list.len(), 1, "the extension's own entry is not the desktop's");
        let nano = &list[0];
        assert_eq!((nano["id"].as_str(), nano["role"].as_str(), nano["installed"].as_bool()), (Some("cohere-nano"), Some("balanced"), Some(false)));
        assert_eq!(nano["werClean"].as_f64(), Some(2.31));
        assert_eq!(nano["secondsPer10s"]["desktop"].as_f64(), Some(0.237));
        let e = find("cohere-nano").unwrap();
        assert!(e.files.values().all(|u| u.starts_with("https://huggingface.co/motrky/cohere-transcribe-2-nano-onnx/resolve/main/")));
        assert!(e.files.keys().all(|f| e.sha256.get(f).is_some_and(|s| s.len() == 64)), "every file has a checksum");
        assert!(find("nothing").is_none());
    }

    #[test]
    fn download_fetches_checks_and_places_the_files() {
        let models = temp("get");
        let (a, b) = (vec![7u8; 3_000_000], b"vocab".to_vec());
        let base = serve(vec![("encoder.onnx", a.clone()), ("vocab.txt", b.clone())], 2);
        let e = stand_in(&base, &[("encoder.onnx", &a), ("vocab.txt", &b)], true);
        assert!(!installed(&models, &e));
        let mut seen = vec![];
        download(&models, &e, &mut |f, n| seen.push((f.to_string(), n))).unwrap();
        assert!(installed(&models, &e));
        assert_eq!(std::fs::read(folder(&models, "stand-in").join("encoder.onnx")).unwrap(), a);
        assert_eq!(seen.iter().filter(|(f, _)| f == "encoder.onnx").map(|(_, n)| *n).max(), Some(3_000_000), "progress counts the file's bytes");
        let mut names: Vec<_> = std::fs::read_dir(folder(&models, "stand-in")).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["encoder.onnx", "vocab.txt"], "no .part files are left");
    }

    #[test]
    fn a_file_with_the_wrong_checksum_is_refused_and_leaves_nothing() {
        let models = temp("sum");
        let body = b"not the model".to_vec();
        let base = serve(vec![("m.onnx", body.clone())], 1);
        let e = stand_in(&base, &[("m.onnx", &body)], false);
        let why = download(&models, &e, &mut |_, _| {}).unwrap_err();
        assert!(why.contains("damaged") && why.contains("Stand-in"), "{why}");
        assert_eq!(std::fs::read_dir(folder(&models, "stand-in")).unwrap().count(), 0);
        assert!(!installed(&models, &e));
    }

    #[test]
    fn a_missing_file_or_server_is_an_error_not_a_half_model() {
        let models = temp("404");
        let base = serve(vec![], 1);
        let e = stand_in(&base, &[("m.onnx", b"x")], true);
        let why = download(&models, &e, &mut |_, _| {}).unwrap_err();
        // Not there (404), or not public yet (401): said plainly, not as a connection failure.
        assert_eq!(why, "Stand-in isn't available to download yet.");
        assert!(!installed(&models, &e));
        // Nothing listening at all.
        let dead = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
        let e = stand_in(&dead, &[("m.onnx", b"x")], true);
        let why = download(&models, &e, &mut |_, _| {}).unwrap_err();
        assert!(why.starts_with("Couldn't download Stand-in (m.onnx): couldn't reach"), "{why}");
        assert!(std::fs::read_dir(folder(&models, "stand-in")).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().ends_with("part")));
    }

    /// A stand-in server that sends the headers and a few bytes of a big body, then says nothing for `pause`.
    fn serve_then_stall(pause: std::time::Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(s.try_clone().unwrap());
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                if h.trim().is_empty() {
                    break;
                }
            }
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 5000000\r\nConnection: close\r\n\r\n");
            let _ = s.write_all(&[1u8; 1000]);
            let _ = s.flush();
            std::thread::sleep(pause);
        });
        base
    }

    /// A body that stops arriving ends with a plain error after the stall time; what came stays under a name no model has.
    #[test]
    fn a_download_that_stalls_gives_a_plain_error() {
        use std::sync::atomic::AtomicBool;
        let models = temp("stall");
        let base = serve_then_stall(std::time::Duration::from_secs(5));
        let e = stand_in(&base, &[("m.onnx", b"x")], true);
        let t = std::time::Instant::now();
        let why = download_with(&models, &e, &mut |_, _| {}, std::time::Duration::from_millis(400), &AtomicBool::new(false)).unwrap_err();
        assert!(t.elapsed() < std::time::Duration::from_secs(3), "gave up at the stall time, not at the end of the body: {:?}", t.elapsed());
        assert!(why.starts_with("Couldn't download Stand-in (m.onnx)") && why.contains("stopped") && !why.contains("os error"), "{why}");
        assert!(!installed(&models, &e));
        assert_eq!(std::fs::metadata(folder(&models, "stand-in").join("m.onnx.part")).unwrap().len(), 1000);
    }

    /// A cancel ends the download, leaving nothing.
    #[test]
    fn a_cancel_ends_the_download() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let models = temp("cancel");
        let base = serve_then_stall(std::time::Duration::from_secs(5));
        let e = stand_in(&base, &[("m.onnx", b"x")], true);
        let cancel = AtomicBool::new(false);
        let t = std::time::Instant::now();
        let why = download_with(&models, &e, &mut |_, bytes| if bytes > 0 { cancel.store(true, Relaxed) }, std::time::Duration::from_secs(30), &cancel).unwrap_err();
        assert_eq!(why, CANCELLED);
        assert!(t.elapsed() < std::time::Duration::from_secs(3));
        assert!(!installed(&models, &e));
        assert!(std::fs::read_dir(folder(&models, "stand-in")).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().ends_with("part")));
    }

    /// Like the model host: the rest of a file for a `Range` request. The first `cut` answers drop the connection after 1000 bytes. Returns what was asked for.
    fn serve_ranges(body: Vec<u8>, cut: usize, ranges: bool) -> (String, std::sync::Arc<std::sync::Mutex<Vec<usize>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let log = asked.clone();
        std::thread::spawn(move || {
            for n in 0.. {
                let Ok((mut s, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(s.try_clone().unwrap());
                let mut from = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if let Some(r) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = r.trim().trim_end_matches('-').parse().unwrap();
                    }
                    if h.trim().is_empty() {
                        break;
                    }
                }
                log.lock().unwrap().push(from);
                let (status, rest) = if from > 0 && ranges { ("206 Partial Content", &body[from..]) } else { ("200 OK", &body[..]) };
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = s.write_all(if n < cut { &rest[..1000] } else { rest });
            }
        });
        (base, asked)
    }

    /// A 7 GB model on a poor line: what has arrived is kept, and the next Download asks only for the rest.
    #[test]
    fn a_download_that_stopped_goes_on_from_where_it_was() {
        let body: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let place = |m: &Path| std::fs::read(folder(m, "stand-in").join("m.onnx")).unwrap();
        let models = temp("resume");
        let (base, asked) = serve_ranges(body.clone(), 2, true);
        let e = stand_in(&base, &[("m.onnx", &body)], true);
        for _ in 0..2 {
            let why = download(&models, &e, &mut |_, _| {}).unwrap_err();
            assert!(why.contains("stopped"), "{why}");
            assert!(!installed(&models, &e));
        }
        let mut seen = vec![];
        download(&models, &e, &mut |_, n| seen.push(n)).unwrap();
        assert_eq!(*asked.lock().unwrap(), [0, 1000, 2000]);
        assert_eq!((seen[0], seen.last()), (2000, Some(&5000)), "progress starts where it stopped");
        assert!(place(&models) == body);
        assert_eq!(std::fs::read_dir(folder(&models, "stand-in")).unwrap().count(), 1, "no part file is left");
        // A server that sends the whole file anyway: taken from the start.
        let models = temp("resume-whole");
        let (base, _) = serve_ranges(body.clone(), 1, false);
        let e = stand_in(&base, &[("m.onnx", &body)], true);
        download(&models, &e, &mut |_, _| {}).unwrap_err();
        download(&models, &e, &mut |_, _| {}).unwrap();
        assert!(place(&models) == body);
        // The model was updated since: the old part is found out by the checksum and dropped, and the next try starts again.
        let models = temp("resume-other");
        std::fs::create_dir_all(folder(&models, "stand-in")).unwrap();
        std::fs::write(folder(&models, "stand-in").join("m.onnx.part"), [9u8; 1000]).unwrap();
        let (base, asked) = serve_ranges(body.clone(), 0, true);
        let e = stand_in(&base, &[("m.onnx", &body)], true);
        assert!(download(&models, &e, &mut |_, _| {}).unwrap_err().contains("damaged"));
        download(&models, &e, &mut |_, _| {}).unwrap();
        assert_eq!(*asked.lock().unwrap(), [1000, 0]);
        // Everything had arrived but the app closed before the check: nothing to ask for.
        let models = temp("resume-all");
        std::fs::create_dir_all(folder(&models, "stand-in")).unwrap();
        std::fs::write(folder(&models, "stand-in").join("m.onnx.part"), &body).unwrap();
        download(&models, &stand_in("http://127.0.0.1:9", &[("m.onnx", &body)], true), &mut |_, _| {}).unwrap();
        assert!(place(&models) == body);
    }

    #[test]
    fn files_already_there_are_not_fetched_again() {
        let models = temp("again");
        let body = b"one".to_vec();
        let e = stand_in("http://127.0.0.1:9", &[("a.onnx", &body)], true);
        std::fs::create_dir_all(folder(&models, "stand-in")).unwrap();
        std::fs::write(folder(&models, "stand-in").join("a.onnx"), &body).unwrap();
        download(&models, &e, &mut |_, _| panic!("fetched")).unwrap();
        assert!(installed(&models, &e));
    }

    #[test]
    fn remove_deletes_only_its_own_folder() {
        let models = temp("rm");
        let (mine, other) = (folder(&models, "stand-in"), folder(&models, "other"));
        for d in [&mine, &other] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("m.onnx"), "x").unwrap();
        }
        remove(&models, "stand-in").unwrap();
        assert!(!mine.exists() && other.join("m.onnx").is_file());
        assert_eq!(remove(&models, "stand-in"), Err("That model isn't in the models folder.".into()));
        assert!(remove(&models, "..").is_err() && remove(&models, "../x").is_err() && models.join("speech").is_dir(), "an id with dots never reaches outside the folder");
    }
}
