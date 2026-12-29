//! The setup window (Welcome.svelte, the window labelled "welcome"): when it opens, and its folder buttons.

use crate::models::{self, GRAMMAR_12B};
use crate::settings::{GrammarModel, Settings};
use std::path::{Path, PathBuf};

/// The setup window's "Open Nitpicky" (desktop/setup) starts the app with it.
pub const AFTER_SETUP: &str = "--after-setup";

/// Windows' own start at sign-in (autostart.rs `command`, the installer's "Start Nitpicky with Windows").
pub const AT_SIGN_IN: &str = "--at-sign-in";

/// Whether this launch opens the popup, which shows what is still loading: the writer started the app. Not at sign-in or for the extension's
/// Start button, not over the setup window, and not in a test's run.
pub fn popup_at_start(args: &[String], first_run: bool) -> bool {
    !first_run && !is_link(args) && ![AT_SIGN_IN, "--test-run", "--test-pill"].iter().any(|f| has(args, f))
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// Whether this launch opens the setup window: only on first run (no settings file), including after installation. Any other launch goes
/// silently to the tray (a `nitpicky:` start too, once there is a settings file). Test runs (--test-pill) only with their own --settings file, so a test never writes the writer's.
pub fn opens_at_start(args: &[String], has_file: bool) -> bool {
    !has_file && (!has(args, "--test-pill") || has(args, "--settings"))
}

/// What a second launch (the first one gets its arguments) shows.
#[derive(Debug, PartialEq)]
pub enum Launch {
    /// The popup: the writer started the app again.
    Popup,
    /// Nothing: the extension's Start button (a `nitpicky:` link, registered by the installer). The link's content is never acted on.
    Quiet,
}

/// Whether the launch carries a `nitpicky:` link (any letter case).
pub fn is_link(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a.get(..9).is_some_and(|s| s.eq_ignore_ascii_case("nitpicky:")))
}

/// The arguments of a link start: only the program name. A quote in the link splits it into more arguments (Windows puts the
/// link into `"exe" "%1"` as text), so nothing after the program name is trusted: no flag may arrive through a link.
pub fn without_link(args: Vec<String>) -> Vec<String> {
    if is_link(&args) { args.into_iter().take(1).collect() } else { args }
}

pub fn second_launch(args: &[String]) -> Launch {
    if is_link(args) || has(args, AFTER_SETUP) {
        Launch::Quiet
    } else {
        Launch::Popup
    }
}

/// The settings with `picked` as the folder the setup's button asked for: the 12B's file (`gguf`, the model folder), else the
/// chosen model's files (the grammar folder; the 12B's is Standard's). The picked folder may be the grammar folder or a model's
/// own folder in it (`standard`, `light`, `standard/large`): of it and the two folders above it, the one that makes the most
/// models usable (the nearest on a tie). None that holds the model: why, and nothing changes.
pub fn with_folder(s: &Settings, gguf: bool, picked: &Path) -> Result<Settings, String> {
    if gguf {
        if picked.join(GRAMMAR_12B).is_file() {
            return with_model_folder(s, picked, GRAMMAR_12B, "the 12B model's file");
        }
        return Err(format!("That folder can't be used: {GRAMMAR_12B} isn't in {}. Choose the folder that has the 12B model's file.", picked.display()));
    }
    let model = s.grammar_model.quick();
    let at = |dir: &Path| Settings { grammar_dir: dir.to_path_buf(), ..s.clone() };
    let tried: Vec<(PathBuf, Result<models::Loads, String>)> =
        picked.ancestors().take(3).map(|dir| (dir.to_path_buf(), models::loads(&Settings { grammar_model: model, ..at(dir) }))).collect();
    if let Some((dir, _)) = tried.iter().filter(|(_, l)| l.is_ok()).min_by_key(|(dir, _)| models::missing(&at(dir)).len()) {
        return Ok(at(dir));
    }
    // Why, from the nearest folder that holds the model's own folder (a Light folder lacking a file: that file, not a `light`
    // folder inside it).
    let own = |dir: &Path| if model == GrammarModel::Light { dir.join("light") } else { models::standard(dir) };
    let (_, why) = tried.iter().find(|(dir, _)| own(dir).is_dir()).unwrap_or(&tried[0]);
    let why = why.clone().err().unwrap_or_default();
    Err(format!("That folder can't be used: {why}. Choose the folder that has the {} model's files.", model.name()))
}

/// `picked`, which holds `file`, as the model folder. The model server reads every model from that one folder, so a folder without the
/// configured rewriter's file would take Rewrite away: refused, and the writer is told to move `file` into the current model folder instead.
fn with_model_folder(s: &Settings, picked: &Path, file: &str, what: &str) -> Result<Settings, String> {
    let rewriter = nitpicky_server::rewriter_file_named(&s.rewriter);
    if s.own_rewriter_on().is_some() || picked.join(rewriter).is_file() {
        return Ok(Settings { model_dir: picked.to_path_buf(), ..s.clone() });
    }
    Err(format!(
        "That folder can't be used: it has {what} ({file}) but not the rewriter ({rewriter}), so Rewrite would stop working. Move {file} into your current model folder ({}) instead.",
        s.model_dir.display()
    ))
}

/// What the setup window says once a folder was saved: whether the chosen model can be used now, or what it still lacks.
pub fn added(s: &Settings) -> String {
    match models::loads(s) {
        Ok(_) => "Added. Nitpicky can use it now.".into(),
        Err(why) => format!("Added, but {why}. Choose the folder that has it."),
    }
}

const STARTING: &str = "Nitpicky is still starting. Try again in a moment.";

/// The setup's "Choose the … model folder" (`gguf`: the 12B's file): Windows' folder picker, over the setup window. Cancelled:
/// None. A folder that holds the model is saved as the popup saves (checked, saved, applied); the answer says whether
/// the chosen model can be used now. One that doesn't: why, and nothing changes. Off the main thread (async): the picker waits
/// for the writer, and the save may restart the checks.
#[tauri::command(async)]
pub fn pick_folder(gguf: bool, rewriter: Option<bool>, window: tauri::WebviewWindow, app: tauri::AppHandle, file: tauri::State<'_, crate::commands::SettingsFile>) -> Result<Option<String>, String> {
    use tauri::Manager;
    let state = app.try_state::<crate::state::App>().ok_or(STARTING)?;
    let model = state.settings().grammar_model.quick();
    let rewrite = rewriter.unwrap_or(false);
    let title = if rewrite { "Choose the rewriter folder".into() } else if gguf { "Choose the folder with the 12B model's file".to_string() } else { format!("Choose the {} model folder", model.name()) };
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let Some(picked) = pick(owner, &title, false)? else { return Ok(None) };
    let s = state.settings();
    let new = if rewrite {
        let name = nitpicky_server::rewriter_file_named(&s.rewriter);
        if !picked.join(name).is_file() {
            return Err(format!("Choose the folder that contains {name}."));
        }
        Settings { model_dir: picked, ..s }
    } else {
        with_folder(&s, gguf, &picked)?
    };
    let (key, dir) = if gguf || rewrite { ("model_dir", &new.model_dir) } else { ("grammar_dir", &new.grammar_dir) };
    let change = serde_json::Map::from_iter([(key.to_string(), serde_json::json!(dir))]);
    state.save_change(&file.0, change, |s| crate::shortcut::reregister(&app, s))?;
    crate::tray::refresh(&app);
    Ok(Some(if rewrite { "Rewriter folder added.".into() } else { added(&state.settings()) }))
}

/// The setup's Try it step: Notepad, as a normal new program (it comes to the front, as anything the writer starts does).
#[tauri::command(async)]
pub fn open_notepad() -> Result<(), String> {
    std::process::Command::new(notepad_exe()).spawn().map(drop).map_err(|e| format!("Notepad couldn't be opened: {e}"))
}

/// Windows' own Notepad, by its full path: a bare `notepad.exe` is searched for in the app's folder and the current one first.
fn notepad_exe() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join(r"System32\notepad.exe")
}

/// Windows' own folder picker, or with `gguf` its file picker for model files (IFileOpenDialog), owned by `owner` (it can't be used meanwhile), on a thread
/// of its own: the picker needs COM in a single-threaded apartment, and an async command's thread may have another one.
pub(crate) fn pick(owner: isize, title: &str, gguf: bool) -> Result<Option<PathBuf>, String> {
    use ::windows::core::{w, HSTRING};
    use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use ::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use ::windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use ::windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    let title = HSTRING::from(title);
    let run = move || unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let picked = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
            if gguf {
                dialog.SetOptions(options)?;
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Model files (*.gguf)"), pszSpec: w!("*.gguf") }])?;
            } else {
                dialog.SetOptions(options | FOS_PICKFOLDERS)?;
            }
            dialog.SetTitle(&title)?;
            match dialog.Show(Some(HWND(owner as *mut _))) {
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
                shown => shown?,
            }
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string();
            CoTaskMemFree(Some(name.0 as *const _));
            Ok(Some(PathBuf::from(path?)))
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        picked.map_err(|e: ::windows::core::Error| format!("The folder picker couldn't be shown: {}", e.message()))
    };
    std::thread::spawn(run).join().map_err(|_| "The folder picker stopped.".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::GRAMMAR_12B;
    use crate::settings::GrammarModel::{self, *};
    use std::fs;
    use std::path::PathBuf;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_a_first_run_opens_setup_even_after_an_update() {
        let exe = "nitpicky-app.exe";
        // First run: no settings file yet.
        assert!(opens_at_start(&args(&[exe]), false));
        // The installer's Run Nitpicky, with a settings file there already.
        assert!(!opens_at_start(&args(&[exe, AFTER_SETUP]), true));
        assert!(opens_at_start(&args(&[exe, AFTER_SETUP]), false));
        // Any other launch: silently to the tray.
        assert!(!opens_at_start(&args(&[exe]), true));
        assert!(!opens_at_start(&args(&[exe, "--open-popup"]), true));
        // Test runs only with their own settings file, so a test never writes the writer's.
        assert!(!opens_at_start(&args(&[exe, "--test-pill"]), false));
        assert!(!opens_at_start(&args(&[exe, "--test-pill", AFTER_SETUP]), true));
        assert!(opens_at_start(&args(&[exe, "--test-pill", "--settings", "C:\\t.json"]), false));
        assert!(!opens_at_start(&args(&[exe, "--test-pill", "--settings", "C:\\t.json", AFTER_SETUP]), true));
        // The extension's Start button (nitpicky://start): quiet with a settings file, the setup on a first run.
        assert!(!opens_at_start(&args(&[exe, "nitpicky://start"]), true));
        assert!(opens_at_start(&args(&[exe, "nitpicky://start"]), false));
    }

    #[test]
    fn the_popup_opens_when_the_writer_starts_the_app() {
        let exe = "nitpicky-app.exe";
        assert!(popup_at_start(&args(&[exe]), false));
        assert!(popup_at_start(&args(&[exe, AFTER_SETUP]), false), "the installer's Run Nitpicky");
        assert!(!popup_at_start(&args(&[exe]), true), "the setup window is there instead");
        for quiet in [AT_SIGN_IN, "nitpicky://start", "--test-run", "--test-pill"] {
            assert!(!popup_at_start(&args(&[exe, quiet]), false), "{quiet}");
        }
    }

    #[test]
    fn a_link_never_carries_flags() {
        let exe = "nitpicky-app.exe";
        // A quote in the link makes Windows split it into more arguments: all of them go, the link itself too.
        let evil = args(&[exe, "nitpicky://x", "--settings", "C:\\evil"]);
        assert!(is_link(&evil));
        assert_eq!(without_link(evil.clone()), args(&[exe]));
        assert_eq!(second_launch(&evil), Launch::Quiet);
        // The link wins over --after-setup, whichever comes first.
        assert_eq!(second_launch(&args(&[exe, "--after-setup", "nitpicky://x"])), Launch::Quiet);
        assert_eq!(second_launch(&args(&[exe, "nitpicky://x", "--after-setup"])), Launch::Quiet);
        // Any letter case.
        assert!(is_link(&args(&[exe, "NITPICKY://start"])));
        assert_eq!(second_launch(&args(&[exe, "Nitpicky:start"])), Launch::Quiet);
        // No link: untouched.
        let plain = args(&[exe, "--settings", "C:\\t.json"]);
        assert!(!is_link(&plain));
        assert_eq!(without_link(plain.clone()), plain);
        // A link start is a plain launch: setup only on a genuine first run.
        assert!(opens_at_start(&without_link(args(&[exe, "nitpicky://x", "--after-setup"])), false));
        assert!(!opens_at_start(&without_link(args(&[exe, "nitpicky://x", "--after-setup"])), true));
    }

    #[test]
    fn a_second_launch_is_the_setup_settings_or_quiet() {
        let exe = "nitpicky-app.exe";
        assert_eq!(second_launch(&args(&[exe, AFTER_SETUP])), Launch::Quiet);
        assert_eq!(second_launch(&args(&[exe])), Launch::Popup);
        assert_eq!(second_launch(&args(&[exe, "--open-popup"])), Launch::Popup);
        // The link's content is never acted on: any nitpicky: argument is quiet.
        assert_eq!(second_launch(&args(&[exe, "nitpicky://start"])), Launch::Quiet);
        assert_eq!(second_launch(&args(&[exe, "nitpicky:whatever?x=1"])), Launch::Quiet);
    }

    /// A folder with empty files at `files`; the settings point elsewhere (`old`), on `model`.
    fn tree(name: &str, files: &[&str], model: GrammarModel) -> (PathBuf, Settings) {
        let dir = std::env::temp_dir().join(format!("nitpicky-setup-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for f in files {
            let path = dir.join(f);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let s = Settings { grammar_dir: dir.join("old-grammar"), model_dir: dir.join("old-models"), grammar_model: model, ..Settings::default() };
        (dir, s)
    }

    fn model(dir: &str) -> Vec<String> {
        ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"].iter().map(|f| format!("{dir}/{f}")).collect()
    }

    fn files(lists: &[Vec<String>]) -> Vec<String> {
        lists.concat()
    }

    #[test]
    fn a_picked_folder_sets_the_grammar_folder_that_holds_it() {
        let all = files(&[model("g/light"), model("g/standard"), vec!["g/standard/large/model.onnx".into()]]);
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        for (m, picked, grammar_dir) in [
            // The grammar folder itself, or the model's own folder in it.
            (Standard, "g", "g"),
            (Standard, "g/standard", "g"),
            (Light, "g", "g"),
            (Light, "g/light", "g"),
            (Thorough, "g", "g"),
            (Thorough, "g/standard", "g"),
            (Thorough, "g/standard/large", "g"),
            // The 12B checks after Standard: its grammar folder is Standard's.
            (TwelveB, "g/standard", "g"),
        ] {
            let (dir, s) = tree("grammar", &all, m);
            let new = with_folder(&s, false, &dir.join(picked)).unwrap_or_else(|e| panic!("{m:?} {picked}: {e}"));
            assert_eq!(new, Settings { grammar_dir: dir.join(grammar_dir), ..s.clone() }, "{m:?} {picked}");
        }
        // A folder with Standard's files in itself (the layout before the model list).
        let (dir, s) = tree("flat", &model("flat").iter().map(String::as_str).collect::<Vec<_>>(), Standard);
        assert_eq!(with_folder(&s, false, &dir.join("flat")).unwrap().grammar_dir, dir.join("flat"));
    }

    #[test]
    fn the_12b_file_sets_the_model_folder() {
        let gguf = format!("m/{GRAMMAR_12B}");
        let rewriter = format!("m/{}", nitpicky_server::rewriter_file_named("2b"));
        let (dir, s) = tree("gguf", &[&gguf, &rewriter, &format!("lone/{GRAMMAR_12B}")], TwelveB);
        assert_eq!(with_folder(&s, true, &dir.join("m")).unwrap(), Settings { model_dir: dir.join("m"), ..s.clone() });
        // A folder with the 12B's file but not the rewriter's would take Rewrite away: refused, with where to move the file.
        let err = with_folder(&s, true, &dir.join("lone")).unwrap_err();
        assert!(err.contains("Rewrite would stop working") && err.contains("Move ") && err.contains("into your current model folder") && err.contains(&s.model_dir.display().to_string()), "{err}");
        let err = with_folder(&s, true, &dir).unwrap_err();
        assert!(err.contains(GRAMMAR_12B) && err.contains("12B"), "{err}");
    }

    /// With a rewriter of their own, a model folder without ours takes nothing away.
    #[test]
    fn an_own_rewriter_needs_none_of_ours_in_the_folder() {
        let (dir, s) = tree("own-rewriter", &[&format!("lone/{GRAMMAR_12B}"), "mine.gguf"], TwelveB);
        let own = Some(crate::settings::OwnModel { path: dir.join("mine.gguf"), ..Default::default() });
        let s = Settings { rewriter: "own".into(), own_rewriter: own, ..s };
        assert_eq!(with_folder(&s, true, &dir.join("lone")).unwrap().model_dir, dir.join("lone"));
    }

    #[test]
    fn a_wrong_folder_changes_nothing_and_says_what_it_lacks() {
        let (dir, s) = tree("wrong", &["w/light/model.onnx", "w/standard/model.onnx", "empty/x.txt"], Light);
        let err = with_folder(&s, false, &dir.join("w").join("light")).unwrap_err();
        // What the Light folder lacks, named in it (not a light folder inside it).
        assert!(err.contains("config.json isn't in") && err.ends_with("Choose the folder that has the Light model's files."), "{err}");
        assert!(err.contains(&dir.join("w").join("light").display().to_string()) && !err.contains("light\\light"), "{err}");
        let err = with_folder(&Settings { grammar_model: Thorough, ..s.clone() }, false, &dir.join("empty")).unwrap_err();
        assert!(err.contains("model.onnx isn't in") && err.contains("Thorough"), "{err}");
        let err = with_folder(&Settings { grammar_model: TwelveB, ..s.clone() }, false, &dir.join("empty")).unwrap_err();
        assert!(err.contains("Standard model's files"), "{err}");
    }

    #[test]
    fn once_saved_it_says_whether_the_model_can_be_used() {
        let all = files(&[model("g/standard"), vec![format!("m/{GRAMMAR_12B}")]]);
        let (dir, s) = tree("added", &all.iter().map(String::as_str).collect::<Vec<_>>(), Standard);
        let s = Settings { grammar_dir: dir.join("g"), model_dir: dir.join("m"), ..s };
        assert_eq!(added(&s), "Added. Nitpicky can use it now.");
        assert_eq!(added(&Settings { grammar_model: TwelveB, ..s.clone() }), "Added. Nitpicky can use it now.");
        // The 12B's Standard folder chosen, its own file not yet.
        let half = added(&Settings { grammar_model: TwelveB, model_dir: dir.join("old-models"), ..s.clone() });
        assert!(half.starts_with("Added, but ") && half.contains(GRAMMAR_12B) && half.ends_with("Choose the folder that has it."), "{half}");
    }

    /// Notepad is started from Windows' own folder, never found by a search that begins in the app's folder and the current one.
    #[test]
    fn notepad_is_started_from_the_system_folder() {
        let path = notepad_exe();
        assert!(path.is_absolute() && path.ends_with(r"System32\notepad.exe") && path.is_file(), "{path:?}");
        assert!(path.starts_with(std::env::var_os("SystemRoot").unwrap()));
    }
}
