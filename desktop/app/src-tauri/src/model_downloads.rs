//! The setup window's Download buttons: a grammar model's or a rewriter's files from our Hugging Face repos, into the folders the app reads them from
//! (models.rs). What to fetch is the extension's list, built in (extension/lib/model-downloads.json, written by extension/tools/model_downloads.py); the work is
//! speech_models.rs's: each file is checked before it takes its name, and one that is already there isn't fetched again.

use crate::settings::Settings;
use crate::speech_models::{fetch_all, Item, STALL};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const LIST: &str = include_str!("../../../../extension/lib/model-downloads.json");

#[derive(Deserialize)]
struct Set {
    id: String,
    repo: String,
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    name: String,
    bytes: u64,
    sha256: String,
}

/// The files model `id` (a grammar model's or a rewriter's id in the settings) still needs in `s`'s folders, and their bytes. Thorough and the 12B come with Standard's.
fn needed(s: &Settings, id: &str) -> Result<(Vec<Item>, u64), String> {
    // Standard's own folder: the grammar folder itself if a Standard is already right in it (the layout before the model list).
    let standard = if s.grammar_dir.join("model.onnx").is_file() { s.grammar_dir.clone() } else { s.grammar_dir.join("standard") };
    let parts: Vec<(&str, PathBuf)> = match id {
        "standard" => vec![("standard", standard)],
        "light" => vec![("light", s.grammar_dir.join("light"))],
        "thorough" => vec![("standard", standard.clone()), ("thorough", standard.join("large"))],
        "deberta-large" => vec![("standard", standard.clone()), ("deberta-large", standard.join(crate::models::DEBERTA))],
        "12b" => vec![("standard", standard), ("12b", s.model_dir.clone())],
        "2b" => vec![("rewriter-2b", s.model_dir.clone())],
        "4b" => vec![("rewriter-4b", s.model_dir.clone())],
        _ => return Err("That isn't one of the models.".into()),
    };
    let list: Vec<Set> = serde_json::from_str(LIST).expect("extension/lib/model-downloads.json is built into the app");
    let (mut items, mut bytes) = (vec![], 0);
    for (part, dir) in parts {
        let set = list.iter().find(|l| l.id == part).expect("every model is in the list");
        for f in &set.files {
            let dest = dir.join(&f.name);
            if !dest.is_file() {
                items.push(Item { dest, url: format!("https://huggingface.co/{}/resolve/main/{}", set.repo, f.name), sha256: f.sha256.clone() });
                bytes += f.bytes;
            }
        }
    }
    Ok((items, bytes))
}

static CANCEL: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);

/// Download a model, then start what was waiting for it. The page hears `model-download` with the percent while it runs. One at a time.
#[tauri::command(async)]
pub fn model_get(id: String, app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let state = app.try_state::<crate::state::App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    let (items, total) = needed(&state.settings(), &id)?;
    let name = match id.as_str() {
        "2b" | "4b" => format!("The {} rewriter", id.to_uppercase()),
        _ => crate::settings::GrammarModel::ALL.into_iter().chain([crate::settings::GrammarModel::DebertaLarge]).find(|m| m.id() == id).map_or(id.as_str(), |m| m.name()).to_string(),
    };
    one_at_a_time(&app, total, |progress, cancel| fetch_all(&name, &items, progress, STALL, cancel))?;
    state.model_arrived(matches!(id.as_str(), "12b" | "2b" | "4b"));
    crate::tray::refresh(&app);
    Ok(())
}

/// Runs the download `work` (`total` bytes) if no other is running: the page hears `model-download` with the percent, and Cancel (`model_cancel`) sets the flag.
pub fn one_at_a_time<T>(app: &tauri::AppHandle, total: u64, work: impl FnOnce(&mut dyn FnMut(&str, u64), &AtomicBool) -> Result<T, String>) -> Result<T, String> {
    use tauri::Emitter;
    if BUSY.swap(true, Relaxed) {
        return Err("Another model is still downloading.".into());
    }
    CANCEL.store(false, Relaxed);
    let (mut finished, mut current, mut seen, mut last) = (0u64, String::new(), 0u64, None::<std::time::Instant>);
    let result = work(&mut |file, bytes| {
        if current != file {
            finished += seen;
            current = file.to_string();
        }
        seen = bytes;
        if last.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(250)) {
            last = Some(std::time::Instant::now());
            let _ = app.emit("model-download", ((finished + bytes) * 100 / total.max(1)).min(99));
        }
    }, &CANCEL);
    BUSY.store(false, Relaxed);
    result
}

/// Cancel the download in progress.
#[tauri::command]
pub fn model_cancel() {
    CANCEL.store(true, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models;
    use crate::settings::GrammarModel::*;

    fn at(name: &str) -> Settings {
        let dir = std::env::temp_dir().join(format!("nitpicky-model-downloads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Settings { grammar_dir: dir.join("grammar"), model_dir: dir.join("models"), ..Settings::default() }
    }

    fn arrive(items: &[Item]) {
        for i in items {
            std::fs::create_dir_all(i.dest.parent().unwrap()).unwrap();
            std::fs::write(&i.dest, "").unwrap();
        }
    }

    /// The files go where the app looks for them: once they are there the model is no longer missing, and nothing is left to fetch.
    #[test]
    fn a_downloaded_model_is_one_the_app_can_load() {
        for (id, model) in [("light", Light), ("standard", Standard), ("thorough", Thorough), ("12b", TwelveB), ("deberta-large", DebertaLarge)] {
            let s = Settings { grammar_model: model, ..at(id) };
            assert!(models::loads(&s).is_err(), "{id}");
            let (items, bytes) = needed(&s, id).unwrap();
            // Ours are under nitpicky-app; the copy of another project's model, which DeBERTa-large adds to Standard's files, under motrky.
            let ours = |url: &str| url.starts_with("https://huggingface.co/nitpicky-app/") || url.starts_with("https://huggingface.co/motrky/gector-deberta-large-5k-onnx/");
            assert!(bytes > 300_000_000 && items.iter().all(|i| ours(&i.url) && i.sha256.len() == 64), "{id}");
            arrive(&items);
            assert!(models::loads(&s).is_ok(), "{id}: {:?}", models::loads(&s));
            assert_eq!(needed(&s, id).unwrap(), (vec![], 0), "{id}");
        }
        for id in ["2b", "4b"] {
            let s = at(id);
            let (items, _) = needed(&s, id).unwrap();
            assert_eq!(items.iter().map(|i| i.dest.clone()).collect::<Vec<_>>(), [s.model_dir.join(nitpicky_server::rewriter_file_named(id))], "the name the model server reads");
        }
        assert!(needed(&at("none"), "../x").is_err());
    }

    #[test]
    fn thorough_after_standard_fetches_only_its_own_files_and_an_old_flat_folder_is_kept() {
        let s = at("after");
        arrive(&needed(&s, "standard").unwrap().0);
        assert_eq!(needed(&s, "thorough").unwrap().0.len(), 3);
        let flat = at("flat");
        std::fs::create_dir_all(&flat.grammar_dir).unwrap();
        std::fs::write(flat.grammar_dir.join("model.onnx"), "").unwrap();
        let (items, _) = needed(&flat, "thorough").unwrap();
        assert!(items.iter().any(|i| i.dest == flat.grammar_dir.join("large").join("model.onnx")) && items.iter().all(|i| i.dest != flat.grammar_dir.join("model.onnx")));
    }
}
