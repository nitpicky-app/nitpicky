//! Hugging Face, for a model of the writer's own: search, one model's files, and the download. The app asks huggingface.co only from
//! these commands, which run on Search and Download alone, and sends the search words or the model's name, never any of the writer's text.

use crate::commands::SettingsFile;
use crate::own_model::{self, check_name, Job, Tried};
use crate::settings::OwnModel;
use crate::speech_models::{self, fetch_all, Item, STALL};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};

const HUB: &str = "https://huggingface.co";
const NOT_A_LINK: &str = "Paste a Hugging Face link, or download the file and choose it here.";
const SIGN_IN: &str = "This model needs a Hugging Face account. Download it in your browser, then choose the file here.";
const NO_ANSWER: &str = "Couldn't reach Hugging Face. Check your connection, then try again.";
/// Left free on the disk after a download.
const SPARE: u64 = 1_000_000_000;

/// A model page (`owner/name`), or one file of it.
#[derive(Debug, PartialEq)]
struct Link {
    repo: String,
    file: Option<String>,
}

/// Reads `owner/name`, or an address on huggingface.co of a model or one of its files. None: anything else.
fn parse_link(text: &str) -> Option<Link> {
    let (web, rest) = text.trim().strip_prefix("https://").map_or((false, text.trim()), |r| (true, r));
    let mut parts = rest.split(['?', '#']).next()?.trim_end_matches('/').split('/').peekable();
    let hub = parts.next_if(|h| matches!(*h, "huggingface.co" | "www.huggingface.co" | "hf.co")).is_some();
    if web && !hub {
        return None;
    }
    let (owner, name) = (parts.next()?, parts.next()?);
    // Without huggingface.co in front, a first part with a dot is another site's address.
    if !is_name(owner) || !is_name(name) || (!hub && owner.contains('.')) {
        return None;
    }
    let file = match parts.next() {
        None => None,
        Some("tree") if hub => None,
        // ponytail: only the main version of a file, the one a model page shows.
        Some("blob" | "resolve") if hub && parts.next() == Some("main") => Some(parts.collect::<Vec<_>>().join("/")).filter(|f| !f.is_empty()),
        _ => return None,
    };
    Some(Link { repo: format!("{owner}/{name}"), file })
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && !s.contains("..") && s != "." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn is_repo(s: &str) -> bool {
    s.split_once('/').is_some_and(|(owner, name)| is_name(owner) && is_name(name))
}

/// One model of a search.
#[derive(Serialize, Debug, PartialEq)]
pub struct Found {
    repo: String,
    license: String,
    downloads: u64,
}

/// One file that can be downloaded and used. `fits`: this computer's memory holds it.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct HubFile {
    name: String,
    bytes: u64,
    sha256: String,
    fits: bool,
}

/// One model and its files.
#[derive(Serialize, Debug, PartialEq)]
pub struct Model {
    repo: String,
    license: String,
    files: Vec<HubFile>,
}

/// What the search box gives: the models found, or the one a link names.
#[derive(Serialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Answered {
    Found(Vec<Found>),
    Model(Model),
}

/// Hugging Face's description of a model, as far as it is used here.
#[derive(Deserialize)]
struct Page {
    id: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    tags: Vec<String>,
    /// false, or how access is given ("auto", "manual").
    #[serde(default)]
    gated: serde_json::Value,
    #[serde(default)]
    siblings: Vec<Sibling>,
}

#[derive(Deserialize)]
struct Sibling {
    rfilename: String,
    #[serde(default)]
    size: u64,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    sha256: String,
}

impl Page {
    fn license(&self) -> String {
        match self.tags.iter().find_map(|t| t.strip_prefix("license:")) {
            None => "Licence not stated".into(),
            Some("apache-2.0") => "Apache 2.0".into(),
            Some("mit") => "MIT".into(),
            Some("other") => "Its own licence".into(),
            Some(l) => l.into(),
        }
    }
}

/// `text` as part of an address; `/` stays.
fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_./~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Whether `url` is on `base` itself or one of Hugging Face's own hosts.
fn ours(base: &str, url: &str) -> bool {
    let Some(host) = url.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()) else { return url.starts_with(&format!("{base}/")) };
    let plain = host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b));
    plain && ["huggingface.co", "hf.co"].iter().any(|h| host.strip_suffix(h).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

/// Asks for `url`, following redirects to Hugging Face's own hosts only: the address that answered, and the answer. Err: the status, 0 for no answer.
fn open(base: &str, url: &str, range: Option<&str>) -> Result<(String, ureq::http::Response<ureq::Body>), u16> {
    let (agent, mut url) = (speech_models::agent(), url.to_string());
    for _ in 0..6 {
        let request = agent.get(&url).config().max_redirects(0).timeout_global(Some(Duration::from_secs(60))).build();
        let request = if let Some(r) = range { request.header("Range", r) } else { request };
        let response = request.call().map_err(|e| if let ureq::Error::StatusCode(n) = e { n } else { 0 })?;
        if !response.status().is_redirection() {
            return Ok((url, response));
        }
        let to = response.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or_default();
        url = if to.starts_with('/') && !to.starts_with("//") { format!("{base}{to}") } else { to.to_string() };
        if !ours(base, &url) {
            return Err(0);
        }
    }
    Err(0)
}

fn read<T: serde::de::DeserializeOwned>(base: &str, path: &str) -> Result<T, u16> {
    let text = open(base, &format!("{base}{path}"), None)?.1.body_mut().read_to_string().map_err(|_| 0u16)?;
    serde_json::from_str(&text).map_err(|_| 0)
}

/// The search box: words are searched for, a link or `owner/name` is opened.
fn find(base: &str, text: &str, ram_gb: Option<f64>) -> Result<Answered, String> {
    let text = text.trim();
    if let Some(link) = parse_link(text) {
        if let Some(file) = &link.file {
            check_name(&file.to_lowercase())?;
        }
        let mut model = files(base, &link.repo, ram_gb)?;
        if model.files.iter().any(|f| Some(&f.name) == link.file.as_ref()) {
            model.files.retain(|f| Some(&f.name) == link.file.as_ref());
        }
        return Ok(Answered::Model(model));
    }
    if text.contains("://") || text.split_once('/').is_some_and(|(host, _)| host.contains('.')) {
        return Err(NOT_A_LINK.into());
    }
    if text.is_empty() {
        return Ok(Answered::Found(vec![]));
    }
    let words = encode(text).replace('/', "%2F");
    let list: Vec<Page> = read(base, &format!("/api/models?search={words}&filter=gguf&sort=downloads&limit=20")).map_err(|_| NO_ANSWER)?;
    Ok(Answered::Found(list.into_iter().filter(|p| is_repo(&p.id)).map(|p| Found { license: p.license(), repo: p.id, downloads: p.downloads }).collect()))
}

/// The files of `repo` that can be used here. What fits the memory comes first: the size most people use (Q4_K_M, a good answer at a fair speed), then the
/// larger ones; then what doesn't fit, smallest first.
fn files(base: &str, repo: &str, ram_gb: Option<f64>) -> Result<Model, String> {
    if !is_repo(repo) {
        return Err(NOT_A_LINK.into());
    }
    let page: Page = read(base, &format!("/api/models/{repo}?blobs=true")).map_err(|status| match status {
        401 | 403 | 404 => format!("There's no public model called {repo} on Hugging Face."),
        _ => NO_ANSWER.into(),
    })?;
    if !matches!(page.gated, serde_json::Value::Null | serde_json::Value::Bool(false)) {
        return Err(SIGN_IN.into());
    }
    let license = page.license();
    // A model takes about a fifth more than its file, and Windows and the other programs keep 4 GB.
    let room = ram_gb.map_or(0.0, |ram| (ram - 4.0) * f64::from(1 << 30) / 1.2);
    let mut files: Vec<HubFile> = page.siblings.into_iter().filter_map(|s| {
        let name = s.rfilename.to_lowercase();
        let sha256 = s.lfs?.sha256;
        let usable = name.ends_with(".gguf") && check_name(&name).is_ok() && sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        usable.then(|| HubFile { fits: s.size as f64 <= room, name: s.rfilename, bytes: s.size, sha256 })
    }).collect();
    files.sort_by_key(|f| (!f.fits, f.fits && !f.name.to_lowercase().contains("q4_k_m"), if f.fits { u64::MAX - f.bytes } else { f.bytes }));
    if files.is_empty() {
        return Err(format!("{repo} has no file Nitpicky can use. It needs a single .gguf file."));
    }
    Ok(Model { repo: page.id, license, files })
}

fn address(base: &str, repo: &str, file: &str) -> String {
    format!("{base}/{repo}/resolve/main/{}", encode(file))
}

/// The address the file is really at, its redirects followed and checked.
fn resolve(base: &str, url: &str) -> Result<String, String> {
    open(base, url, Some("bytes=0-0")).map(|(url, _)| url).map_err(|status| match status {
        401 | 403 => SIGN_IN.into(),
        404 => "That file isn't on Hugging Face any more. Search again.".into(),
        _ => NO_ANSWER.into(),
    })
}

/// The file's name in our folder: its own, with nothing Windows or the model server can't hold, and the start of its checksum, so that two models' files
/// of the same name are two files.
fn on_disk(f: &HubFile) -> String {
    let name = f.name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem: String = name[..name.len().saturating_sub(".gguf".len())].chars().take(80).map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
    format!("{stem}-{}.gguf", &f.sha256[..8])
}

/// Downloads `f` of `repo` into `dir`: where it is now. Nothing is asked for if it is already there. `free`: the bytes free on the disk, if Windows says.
fn download(base: &str, repo: &str, f: &HubFile, dir: &Path, free: Option<u64>, progress: &mut dyn FnMut(&str, u64), cancel: &AtomicBool) -> Result<PathBuf, String> {
    let dest = dir.join(on_disk(f));
    if dest.is_file() {
        return Ok(dest);
    }
    let needs = f.bytes.saturating_add(SPARE);
    if free.is_some_and(|free| free < needs) {
        return Err(format!("There isn't enough free space on this disk. It needs {:.1} GB.", needs as f64 / 1e9));
    }
    let item = Item { dest: dest.clone(), url: resolve(base, &address(base, repo, &f.name))?, sha256: f.sha256.clone() };
    fetch_all(&f.name, &[item], progress, STALL, cancel)?;
    Ok(dest)
}

/// Command: Search. The words go to huggingface.co, or the model's name if it is a link.
#[tauri::command(async)]
pub fn hub_search(words: String) -> Result<Answered, String> {
    find(HUB, &words, crate::machine::read_machine().ram_gb)
}

/// Command: opens one model of a search.
#[tauri::command(async)]
pub fn hub_files(repo: String) -> Result<Model, String> {
    files(HUB, &repo, crate::machine::read_machine().ram_gb)
}

/// Command: Download: one file of a model into Nitpicky's own folder, then the trial and the switch to it (own_model.rs). The page hears `model-download`
/// with the percent, then `own-model`; `model_cancel` stops the download. A file that turns out not to work isn't kept.
#[tauri::command(async)]
pub fn hub_get(job: Job, repo: String, file: String, app: AppHandle, settings: State<'_, SettingsFile>) -> Result<Tried, String> {
    let state = app.try_state::<crate::state::App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    let page = files(HUB, &repo, None)?;
    let f = page.files.iter().find(|f| f.name == file).ok_or("That file isn't on Hugging Face any more. Search again.")?;
    let dir = own_model::folder(&state.settings());
    let path = crate::model_downloads::one_at_a_time(&app, f.bytes, |progress, cancel| download(HUB, &repo, f, &dir, crate::machine::disk_free(&dir), progress, cancel))?;
    let name = Path::new(&f.name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let model = OwnModel { path, name, license: page.license, downloaded: true };
    own_model::use_model(job, model.clone(), &app, &settings).inspect_err(|_| own_model::delete_unused(&state.settings(), Some(&model)).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    type Answer = (u16, String, Vec<u8>);

    /// A stand-in for huggingface.co: `answer(path)` gives the status, a Location (or ""), and the body. Returns its address and the paths asked for.
    fn serve(answer: impl Fn(&str) -> Answer + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let mut s = s.unwrap();
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines();
                let path = lines.next().unwrap().unwrap().split(' ').nth(1).unwrap().to_string();
                while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
                log.lock().unwrap().push(path.clone());
                let (status, location, body) = answer(&path);
                let location = if location.is_empty() { location } else { format!("Location: {location}\r\n") };
                let _ = write!(s, "HTTP/1.1 {status} X\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        (base, asked)
    }

    fn sha(bytes: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-hub-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn link(repo: &str, file: Option<&str>) -> Option<Link> {
        Some(Link { repo: repo.into(), file: file.map(Into::into) })
    }

    #[test]
    fn a_link_names_a_model_or_a_file() {
        for text in ["owner/na.me-1_B", " https://huggingface.co/owner/na.me-1_B ", "https://huggingface.co/owner/na.me-1_B/", "huggingface.co/owner/na.me-1_B/tree/main", "https://hf.co/owner/na.me-1_B?library=gguf#files"] {
            assert_eq!(parse_link(text), link("owner/na.me-1_B", None), "{text}");
        }
        assert_eq!(parse_link("https://huggingface.co/o/n/blob/main/x.gguf"), link("o/n", Some("x.gguf")));
        assert_eq!(parse_link("https://huggingface.co/o/n/resolve/main/q4/x.gguf?download=true"), link("o/n", Some("q4/x.gguf")));
        for text in ["", "qwen 2b", "qwen", "http://huggingface.co/o/n", "https://huggingface.co.evil.com/o/n", "https://evil.com/o/n", "https://evil.com@huggingface.co/o/n", "https://huggingface.co/o", "../n", "o/..", "o/a..b", "o/n/../x",
                     "https://huggingface.co/datasets/o/n", "https://huggingface.co/spaces/o/n", "o/n/x", "https://huggingface.co/o/n/blob/other/x.gguf", "www.example.com/x", "o/n m"] {
            assert_eq!(parse_link(text), None, "{text}");
        }
    }

    /// Words are searched for; another site's address isn't, and isn't sent anywhere.
    #[test]
    fn an_address_that_is_not_hugging_faces_is_refused_without_a_request() {
        let (base, asked) = serve(|_| (200, String::new(), b"[]".to_vec()));
        for text in ["https://evil.com/o/n", "http://huggingface.co/o/n", "huggingface.co/o", "www.example.com/x.gguf"] {
            assert_eq!(find(&base, text, None).unwrap_err(), "Paste a Hugging Face link, or download the file and choose it here.", "{text}");
        }
        assert!(asked.lock().unwrap().is_empty());
        assert!(matches!(find(&base, "  ", None).unwrap(), Answered::Found(list) if list.is_empty()));
        assert!(asked.lock().unwrap().is_empty(), "nothing typed, nothing asked");
    }

    #[test]
    fn a_search_lists_the_models_with_their_licence_and_downloads() {
        let (base, asked) = serve(|_| (200, String::new(), json!([
            { "id": "unsloth/Qwen3.5-2B-GGUF", "downloads": 1592040, "tags": ["gguf", "license:apache-2.0"] },
            { "id": "someone/odd", "downloads": 3, "tags": ["gguf"] },
            { "id": "../evil", "downloads": 3, "tags": [] },
        ]).to_string().into_bytes()));
        let Answered::Found(list) = find(&base, "qwen 2b & more", None).unwrap() else { panic!("a list") };
        assert_eq!(list, [Found { repo: "unsloth/Qwen3.5-2B-GGUF".into(), license: "Apache 2.0".into(), downloads: 1592040 }, Found { repo: "someone/odd".into(), license: "Licence not stated".into(), downloads: 3 }]);
        let path = asked.lock().unwrap()[0].clone();
        assert!(path.starts_with("/api/models?") && path.contains("filter=gguf") && path.contains("sort=downloads") && path.contains("limit=20"), "{path}");
        assert!(path.contains("search=qwen%202b%20%26%20more"), "{path}");
    }

    fn repo_page(gated: serde_json::Value) -> Vec<u8> {
        let gb = |n: f64| (n * 1e9) as u64;
        let file = |name: &str, size: u64, sum: &str| json!({ "rfilename": name, "size": size, "lfs": { "sha256": sum, "size": size } });
        let good = "a".repeat(64);
        json!({ "id": "o/n", "gated": gated, "tags": ["gguf", "license:mit"], "siblings": [
            { "rfilename": "README.md", "size": 10 },
            file("n-Q8_0.gguf", gb(4.0), &good), file("n-Q4_K_M.gguf", gb(2.0), &good), file("n-Q2_K.gguf", gb(1.0), &good), file("n-F16.gguf", gb(9.0), &good), file("n-F32.gguf", gb(18.0), &good),
            file("n-00001-of-00002.gguf", gb(1.0), &good), file("mmproj-F16.gguf", gb(0.5), &good), file("short-sum.gguf", gb(1.0), "abc"), file("model.safetensors", gb(1.0), &good),
            { "rfilename": "no-lfs.gguf", "size": 10 },
        ] }).to_string().into_bytes()
    }

    /// Only what can be used is listed. What fits the memory comes first: the usual size, then the larger ones; then what doesn't fit, smallest first.
    #[test]
    fn a_models_files_are_the_ones_that_can_be_used_the_best_fit_first() {
        let (base, asked) = serve(|_| (200, String::new(), repo_page(json!(false))));
        let m = files(&base, "o/n", Some(10.0)).unwrap();
        assert_eq!((m.repo.as_str(), m.license.as_str()), ("o/n", "MIT"));
        let names: Vec<_> = m.files.iter().map(|f| (f.name.as_str(), f.fits)).collect();
        assert_eq!(names, [("n-Q4_K_M.gguf", true), ("n-Q8_0.gguf", true), ("n-Q2_K.gguf", true), ("n-F16.gguf", false), ("n-F32.gguf", false)]);
        assert_eq!(asked.lock().unwrap()[0], "/api/models/o/n?blobs=true");
        assert!(files(&base, "o/n", None).unwrap().files.iter().all(|f| !f.fits), "memory unknown: nothing is said to fit");
        assert!(files(&base, "../n", None).is_err());
        // A link to one file shows that one; to a part of a model, why not.
        let one = |file: &str| find(&base, &format!("https://huggingface.co/o/n/blob/main/{file}"), None);
        let Answered::Model(m) = one("n-Q2_K.gguf").unwrap() else { panic!("a model") };
        assert_eq!(m.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["n-Q2_K.gguf"]);
        assert!(one("n-00001-of-00002.gguf").unwrap_err().contains("several files"));
    }

    #[test]
    fn a_model_behind_a_sign_in_or_not_there_says_so() {
        let (base, _) = serve(|_| (200, String::new(), repo_page(json!("manual"))));
        assert_eq!(files(&base, "o/n", None).unwrap_err(), SIGN_IN);
        // Hugging Face answers 401 for a model that doesn't exist or is private.
        let (base, _) = serve(|_| (401, String::new(), vec![]));
        assert_eq!(files(&base, "o/n", None).unwrap_err(), "There's no public model called o/n on Hugging Face.");
        let (base, _) = serve(|_| (200, String::new(), json!({ "id": "o/n", "tags": [], "siblings": [] }).to_string().into_bytes()));
        assert!(files(&base, "o/n", None).unwrap_err().contains("no file Nitpicky can use"));
        let dead = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
        assert_eq!(files(&dead, "o/n", None).unwrap_err(), "Couldn't reach Hugging Face. Check your connection, then try again.");
    }

    fn hub_file(name: &str, body: &[u8], sum: String) -> HubFile {
        HubFile { name: name.into(), bytes: body.len() as u64, sha256: sum, fits: true }
    }

    const PLENTY: Option<u64> = Some(u64::MAX);

    #[test]
    fn a_download_follows_hugging_faces_redirect_checks_the_file_and_names_it_by_its_content() {
        let body = b"GGUF the model".to_vec();
        let (b, dir) = (body.clone(), temp("get"));
        let (base, asked) = serve(move |path| if path.starts_with("/o/n/resolve/main/q%204/x.gguf") { (302, "/cdn/file?sig=1".into(), vec![]) } else { (200, String::new(), b.clone()) });
        let f = hub_file("q 4/x.gguf", &body, sha(&body));
        let mut seen = 0;
        let to = download(&base, "o/n", &f, &dir, PLENTY, &mut |_, n| seen = n, &AtomicBool::new(false)).unwrap();
        assert_eq!((to.parent(), std::fs::read(&to).unwrap()), (Some(dir.as_path()), body.clone()));
        assert_eq!(to.file_name().unwrap().to_string_lossy(), format!("x-{}.gguf", &sha(&body)[..8]));
        assert_eq!(seen, body.len() as u64);
        // Already there: nothing is asked for again.
        let before = asked.lock().unwrap().len();
        download(&base, "o/n", &f, &dir, Some(0), &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), before);
    }

    #[test]
    fn a_redirect_to_another_site_is_not_followed() {
        let (elsewhere, other) = serve(|_| (200, String::new(), b"GGUF".to_vec()));
        let (base, _) = serve(move |_| (302, format!("{elsewhere}/x.gguf"), vec![]));
        let dir = temp("redirect");
        assert!(download(&base, "o/n", &hub_file("x.gguf", b"GGUF", sha(b"GGUF")), &dir, PLENTY, &mut |_, _| {}, &AtomicBool::new(false)).is_err());
        assert!(other.lock().unwrap().is_empty());
        for url in ["https://huggingface.co/x", "https://cdn-lfs.huggingface.co/x", "https://us.aws.cdn.hf.co/x?y=https://a"] {
            assert!(ours(HUB, url), "{url}");
        }
        for url in ["http://huggingface.co/x", "https://huggingface.co.evil.com/x", "https://evil.com/huggingface.co", "https://evilhf.co/x", "https://a@evil.com/.hf.co", "https://evil.com\\.hf.co/x", "https://evil.com?.hf.co", "//evil.com/x", "ftp://hf.co/x"] {
            assert!(!ours(HUB, url), "{url}");
        }
    }

    #[test]
    fn a_wrong_checksum_leaves_nothing_and_a_full_disk_stops_before_any_request() {
        let (base, asked) = serve(|_| (200, String::new(), b"GGUF".to_vec()));
        let dir = temp("bad");
        let bad = hub_file("x.gguf", b"GGUF", "b".repeat(64));
        let why = download(&base, "o/n", &bad, &dir, Some(3_000_000_000), &mut |_, _| {}, &AtomicBool::new(false)).unwrap_err();
        assert!(why.contains("damaged"), "{why}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let before = asked.lock().unwrap().len();
        let why = download(&base, "o/n", &bad, &dir, Some(900_000_000), &mut |_, _| {}, &AtomicBool::new(false)).unwrap_err();
        assert!(why.starts_with("There isn't enough free space on this disk."), "{why}");
        assert_eq!(asked.lock().unwrap().len(), before);
    }

    #[test]
    fn a_download_that_needs_an_account_says_what_to_do() {
        for status in [401, 403] {
            let (base, _) = serve(move |_| (status, String::new(), vec![]));
            let f = hub_file("x.gguf", b"GGUF", sha(b"GGUF"));
            assert_eq!(download(&base, "o/n", &f, &temp("401"), PLENTY, &mut |_, _| {}, &AtomicBool::new(false)).unwrap_err(), SIGN_IN);
        }
        assert_eq!(SIGN_IN, "This model needs a Hugging Face account. Download it in your browser, then choose the file here.");
    }

    /// A file's name comes from a stranger: it can't lead out of the folder, or be a name Windows or the model server can't hold.
    #[test]
    fn the_name_on_disk_is_safe() {
        let sum = "0123456789abcdef".repeat(4);
        for (name, safe) in [("a/b/..\\..\\x.gguf", "x-01234567.gguf"), ("CON.gguf", "CON-01234567.gguf"), ("x#;y:z.gguf", "x__y_z-01234567.gguf"), ("é ok.gguf", "__ok-01234567.gguf")] {
            assert_eq!(on_disk(&HubFile { name: name.into(), bytes: 1, sha256: sum.clone(), fits: true }), safe, "{name}");
        }
        assert!(on_disk(&HubFile { name: format!("{}.gguf", "x".repeat(500)), bytes: 1, sha256: sum, fits: true }).len() < 120);
    }

    /// The real huggingface.co: `cargo test -p nitpicky-app --bins real_hub -- --ignored --nocapture`. Small answers only, nothing is downloaded.
    #[test]
    #[ignore]
    fn real_hub() {
        let Answered::Found(list) = find(HUB, "qwen3.5 2b", Some(32.0)).unwrap() else { panic!("a list") };
        println!("{list:#?}");
        let m = files(HUB, &list[0].repo, Some(32.0)).unwrap();
        println!("{m:#?}");
        let url = resolve(HUB, &address(HUB, &m.repo, &m.files[0].name)).unwrap();
        println!("{}", url.split('?').next().unwrap());
    }
}
