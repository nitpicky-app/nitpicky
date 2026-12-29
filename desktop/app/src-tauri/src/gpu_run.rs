//! The real runner of the graphics card check (gpu_check.rs `Runner`): the engine's grammar pipeline and speech models loaded on the
//! processor and on the card, and llama-server started on the processor and on the card. The logic that judges the answers is gpu_check.rs's.
use crate::gpu_check::{Llama, Run, Runner};
use crate::settings::{GrammarModel, Settings};
use crate::state::{server_config_on, App, grammar_threads};
use nitpicky_engine::edits::Suggestion;
use nitpicky_engine::server::Server;
use nitpicky_engine::{Checker, Grammar};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long llama-server gets for a request while it loads a model and answers (the 12B's first request loads it).
const WAIT: Duration = Duration::from_secs(900);

/// What the real runner needs of the running app: the settings now, the model server's stopping and restoring, and its port. `App` is the
/// app's; the hardware test's has no server to move.
pub trait Host {
    fn settings(&self) -> Settings;
    fn stop_server(&self);
    fn restore_server(&self);
    /// The port of the model server's gate (0: any free one).
    fn port(&self) -> u16;
}

impl Host for App {
    fn settings(&self) -> Settings {
        App::settings(self)
    }
    fn stop_server(&self) {
        self.stop_server_for_check()
    }
    fn restore_server(&self) {
        App::restore_server(self)
    }
    fn port(&self) -> u16 {
        App::port(self)
    }
}

pub struct Live<'a> {
    app: &'a dyn Host,
    /// The check stopped the writer's model server: `done` starts it again.
    took_server: Cell<bool>,
    /// Items run so far of the total (`Runner::begin`), told to `progress` as each one ends.
    ran: Cell<(u32, u32)>,
    progress: Box<dyn Fn(u32, u32) + 'a>,
}

impl<'a> Live<'a> {
    pub fn new(app: &'a dyn Host) -> Live<'a> {
        Live { app, took_server: Cell::new(false), ran: Cell::new((0, 0)), progress: Box::new(|_, _| {}) }
    }

    /// `progress(done, total)` after each item the check runs.
    pub fn with_progress(self, progress: impl Fn(u32, u32) + 'a) -> Live<'a> {
        Live { progress: Box::new(progress), ..self }
    }

    fn tick(&self) {
        let (done, total) = self.ran.get();
        self.ran.set((done + 1, total));
        (self.progress)(done + 1, total);
    }
}

/// The ONNX models of a grammar pipeline on `device` for each sentence: the same loads and checks the app makes (`Checker::check`, the
/// writer's rules), the first call untimed (a card compiles its graphs on the first run).
fn grammar_run(s: &Settings, model: GrammarModel, device: Option<u32>, sentences: &[String], tick: &dyn Fn()) -> Result<Run<Vec<Suggestion>>, String> {
    // The 12B and a person's own model check after Standard's models; their card is the same switch's.
    let loads = crate::models::loads(&Settings { grammar_model: model.quick(), ..s.clone() })?;
    let before = nitpicky_engine::gpu();
    nitpicky_engine::set_gpu(device);
    let run = (|| {
        let grammar = Grammar::load(&loads.grammar, grammar_threads())?;
        let mut checker = if loads.thorough { Checker::thorough(grammar)? } else { Checker::new(grammar) };
        let rules = s.rule_set();
        checker.check("This is a short sentence to get the model going.", &[], &rules)?;
        let start = Instant::now();
        let answers = sentences.iter().map(|t| checker.check(t, &[], &rules).map(|c| c.suggestions).inspect(|_| tick())).collect::<Result<Vec<_>, _>>()?;
        Ok(Run { answers, seconds: start.elapsed().as_secs_f64() })
    })();
    nitpicky_engine::set_gpu(before);
    let _ = nitpicky_engine::take_gpu_error(); // the check's own failure is its verdict, not a card lost in use
    run
}

/// A 16-bit mono WAV's samples in -1..1 (what nitpicky_eval/make_speech_fixture.py writes): None when it isn't one.
pub fn wav_samples(bytes: &[u8]) -> Option<Vec<f32>> {
    let at = bytes.windows(4).position(|w| w == b"data")? + 8;
    (bytes.len() >= at).then(|| bytes[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect())
}

/// The ten test clips of the speech check, inside the app (resources/gpu-check-speech: sentences of the clean-up set said in the Read aloud
/// voice, made by nitpicky_eval/make_dictation_clips.py --gpu-check; about 1.2 MB).
const SHIPPED: [&[u8]; 10] = [
    include_bytes!("../resources/gpu-check-speech/00.wav"),
    include_bytes!("../resources/gpu-check-speech/01.wav"),
    include_bytes!("../resources/gpu-check-speech/02.wav"),
    include_bytes!("../resources/gpu-check-speech/03.wav"),
    include_bytes!("../resources/gpu-check-speech/04.wav"),
    include_bytes!("../resources/gpu-check-speech/05.wav"),
    include_bytes!("../resources/gpu-check-speech/06.wav"),
    include_bytes!("../resources/gpu-check-speech/07.wav"),
    include_bytes!("../resources/gpu-check-speech/08.wav"),
    include_bytes!("../resources/gpu-check-speech/09.wav"),
];

pub fn shipped_clips() -> Result<Vec<Vec<f32>>, String> {
    SHIPPED.iter().enumerate().map(|(i, b)| wav_samples(b).ok_or(format!("The built-in test clip {i} isn't a 16-bit WAV file."))).collect()
}

/// The clips of a test run: the WAV files in `NITPICKY_GPU_CLIPS` (the first ten by name) when that is set, else the ones inside the app.
fn clips() -> Result<Vec<Vec<f32>>, String> {
    let Some(dir) = std::env::var_os("NITPICKY_GPU_CLIPS").map(PathBuf::from) else { return shipped_clips() };
    let files = wav_files(&dir);
    if files.is_empty() {
        return Err(format!("There are no WAV files in {}.", dir.display()));
    }
    files.iter().map(|f| std::fs::read(f).ok().and_then(|b| wav_samples(&b)).ok_or(format!("{} isn't a 16-bit WAV file", f.display()))).collect()
}

pub fn wav_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav"))).collect();
    files.sort();
    files.truncate(10);
    files
}

fn speech_run(s: &Settings, device: Option<u32>, tick: &dyn Fn()) -> Result<Run<String>, String> {
    let clips = clips()?;
    let root = std::env::var_os("NITPICKY_DATA_ROOT").map(PathBuf::from);
    let model = crate::dictate::speech_dir(&s.model_dir, &s.dictation.model, root.as_deref());
    let speech = nitpicky_engine::speech::Speech::load_on(&model, 4, device)?;
    speech.transcribe_long(&clips[0])?; // untimed: a card compiles its graphs on the first run
    let start = Instant::now();
    let answers = clips.iter().map(|c| speech.transcribe_long(c).inspect(|_| tick())).collect::<Result<Vec<_>, _>>()?;
    Ok(Run { answers, seconds: start.elapsed().as_secs_f64() })
}

impl Runner for Live<'_> {
    fn grammar(&self, model: GrammarModel, device: Option<u32>, sentences: &[String]) -> Result<Run<Vec<Suggestion>>, String> {
        grammar_run(&self.app.settings(), model, device, sentences, &|| self.tick())
    }

    fn llama(&self, kind: Llama, device: Option<&str>, passages: &[String]) -> Result<Run<String>, String> {
        let settings = self.app.settings();
        // The writer's server gives way: two copies of the 12B would need about 18 GB of RAM. Its checks are paused meanwhile.
        self.app.stop_server();
        self.took_server.set(true);
        let port = match self.app.port() {
            0 => std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port(),
            p => p,
        };
        let on = device.map(String::from);
        let devices = if kind == Llama::Grammar { (on, None) } else { (None, on) };
        let mut config = server_config_on(&settings, port, devices);
        // Only the model under test: the 12B for the grammar check, the chosen rewriter for the rewriter check.
        config["grammar_12b"] = (kind == Llama::Grammar).into();
        let config: nitpicky_server::ServerConfig = serde_json::from_value(config).map_err(|e| e.to_string())?;
        let supervisor = nitpicky_server::Supervisor::start(config).map_err(|e| e.to_string())?;
        let server = Server::new(&format!("http://127.0.0.1:{port}"), WAIT);
        let ask = |passage: &str| -> Result<String, String> {
            let answer = match kind {
                // Greedy, as the checks ask it (Server::grammar and rewrite_request's first try).
                Llama::Grammar => server.grammar(passage, &[]).map_err(|e| e.to_string())?,
                Llama::Rewriter => {
                    let model = server.model("rewriter").map_err(|e| e.to_string())?;
                    server.complete(nitpicky_engine::rewrite::rewrite_request(passage, false, ""), &model).map_err(|e| e.to_string())?.trim().to_string()
                }
            };
            if std::env::var_os("NITPICKY_GPU_DEBUG").is_some() {
                eprintln!("GPU_DEBUG {} | {passage} => {answer}", device.unwrap_or("cpu"));
            }
            Ok(answer)
        };
        ask(&passages[0])?; // untimed: the first request loads the model
        let start = Instant::now();
        let answers = passages.iter().map(|p| ask(p).inspect(|_| self.tick())).collect::<Result<Vec<_>, _>>()?;
        let seconds = start.elapsed().as_secs_f64();
        drop(supervisor); // stops its gate and llama-server before the next side starts on the same port
        Ok(Run { answers, seconds })
    }

    fn speech(&self, device: Option<u32>) -> Result<Run<String>, String> {
        speech_run(&self.app.settings(), device, &|| self.tick())
    }

    fn begin(&self, total: u32) {
        self.ran.set((0, total));
    }

    fn done(&self) {
        if self.took_server.replace(false) {
            self.app.restore_server();
        }
    }
}

/// What a "Use graphics card" dropdown shows for a section: its cards (each with why it isn't a choice, if so) and whether the writer's own
/// llama-server decides (the switch is then disabled).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuCards {
    pub cards: Vec<crate::gpu_check::Offer>,
    pub external: bool,
    /// What the saved switch comes to now (in use, needs a check, card gone, couldn't load): the popup shows this, not the saved `on`.
    pub state: crate::gpu_check::GpuState,
}

/// Command: the cards for a section's dropdown. The sizes of the section's models decide which are too small; llama-server's Vulkan list (run
/// only for the sections that use it) decides which it can use.
#[tauri::command(async)]
pub fn gpu_cards(section: crate::gpu_check::Section, app: tauri::AppHandle) -> Result<GpuCards, String> {
    use tauri::Manager;
    let state = app.try_state::<App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    let settings = state.settings();
    let cards = crate::machine::cards();
    let uses_llama = section == crate::gpu_check::Section::Rewriter || (section == crate::gpu_check::Section::Grammar && settings.grammar_model.on_server());
    let vulkan = if uses_llama { crate::machine::vulkan_list(&settings.llama_server.clone().unwrap_or_else(|| "llama-server".into())) } else { vec![] };
    let (onnx_bytes, llama_bytes, llama_ctx) = crate::state::job_sizes(&settings, section);
    let offers = crate::gpu_check::offers(&cards, |card| crate::gpu_check::Job {
        section,
        grammar: settings.grammar_model,
        card,
        vulkan: nitpicky_server::match_card(&card.name, &vulkan),
        external: false,
        onnx_bytes,
        llama_bytes,
        llama_ctx,
        shared_gb: crate::state::shared_gb(&settings, section, card, &cards),
    });
    let offers = crate::gpu_check::refuse_without_directml(offers, section, nitpicky_engine::directml_available());
    let checks = crate::gpu_check::GpuChecks::load(&crate::state::settings_dir());
    let gpu_state = crate::gpu_check::section_state(crate::gpu_check::choice(&settings, section), section, &crate::state::check_model(&settings, section), &cards, &checks, env!("CARGO_PKG_VERSION"), crate::gpu_check::note(section));
    Ok(GpuCards { cards: offers, external: uses_llama && state.server_is_external(), state: gpu_state })
}

/// Command: the check for a card (blocks for as long as it runs; the page says "Checking the graphics card…" meanwhile). The switch is saved
/// on or off as the verdict says.
#[tauri::command(async)]
pub fn gpu_check(section: crate::gpu_check::Section, card: crate::settings::CardId, app: tauri::AppHandle, file: tauri::State<'_, crate::commands::SettingsFile>) -> Result<crate::gpu_check::GpuVerdict, String> {
    use tauri::Manager;
    let state = app.try_state::<App>().ok_or("Nitpicky is still starting. Try again in a moment.")?;
    state.settled(); // the start may still be loading the models
    let settings = state.settings();
    let cards = crate::machine::cards();
    let uses_llama = section == crate::gpu_check::Section::Rewriter || (section == crate::gpu_check::Section::Grammar && settings.grammar_model.on_server());
    let vulkan = if uses_llama { crate::machine::vulkan_list(&settings.llama_server.clone().unwrap_or_else(|| "llama-server".into())) } else { vec![] };
    let dir = file.0.parent().unwrap_or(Path::new(".")).to_path_buf();
    let env = crate::state::GpuEnv { cards: &cards, vulkan: &vulkan, state_dir: &dir, external: state.server_is_external() };
    let tell = |done: u32, total: u32| {
        use tauri::Emitter;
        let _ = app.emit("gpu-check-progress", serde_json::json!({ "section": section, "done": done, "total": total }));
    };
    let verdict = state.gpu_check(&file.0, section, &card, &env, &Live::new(&*state).with_progress(tell));
    // The speech model is read once: the next dictation reads it again, on the card the switch names now.
    if section == crate::gpu_check::Section::Dictation {
        if let Some(rt) = app.try_state::<std::sync::Arc<crate::dictate::Runtime>>() {
            rt.inner().set_speech(None);
        }
    }
    crate::tray::refresh(&app);
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(samples: &[i16]) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80>\0\0\0}\0\0\x02\0\x10\0data".to_vec();
        b.extend(((samples.len() * 2) as u32).to_le_bytes());
        b.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        b
    }

    /// This computer's own graphics card, through the same code the popup's switch runs (no windows, no app state). Run on purpose, alone:
    ///   NITPICKY_TEST_GRAMMAR=<folder with light/ and standard/> NITPICKY_TEST_MODELS=<folder with the gguf files> NITPICKY_TEST_SECTION=grammar|rewriter|dictation
    /// (dictation: NITPICKY_DATA_ROOT=<the checkout> finds data/onnx/speech/<id>; NITPICKY_TEST_MODEL=cohere-nano, or left alone for the default)
    ///   NITPICKY_TEST_MODEL=light|standard|thorough (grammar) or 1.7b|2b|4b (rewriter)  cargo test -p nitpicky-app arc_check -- --ignored --nocapture
    /// Prints the verdict as JSON. A card that fails the check is a result, not a bug.
    #[test]
    #[ignore = "uses the real graphics card and models; see the doc comment"]
    fn arc_check() {
        struct Bare(Settings);
        impl Host for Bare {
            fn settings(&self) -> Settings {
                self.0.clone()
            }
            fn stop_server(&self) {}
            fn restore_server(&self) {}
            fn port(&self) -> u16 {
                0
            }
        }
        let env = |k: &str| std::env::var(k).ok();
        let section = match env("NITPICKY_TEST_SECTION").as_deref() {
            Some("rewriter") => crate::gpu_check::Section::Rewriter,
            Some("dictation") => crate::gpu_check::Section::Dictation,
            _ => crate::gpu_check::Section::Grammar,
        };
        let model = env("NITPICKY_TEST_MODEL").unwrap_or_else(|| "light".into());
        let mut s = Settings { grammar_dir: env("NITPICKY_TEST_GRAMMAR").map(PathBuf::from).unwrap_or_else(|| { assert!(section == crate::gpu_check::Section::Dictation, "NITPICKY_TEST_GRAMMAR"); PathBuf::new() }), ..Settings::default() };
        if let Some(m) = env("NITPICKY_TEST_MODELS") {
            s.model_dir = PathBuf::from(m);
        }
        match section {
            crate::gpu_check::Section::Dictation => s.dictation.model = if model == "light" { String::new() } else { model.clone() },
            crate::gpu_check::Section::Rewriter => s.rewriter = model.clone(),
            _ => s.grammar_model = serde_json::from_value(model.clone().into()).expect("light, standard, thorough or 12b"),
        }
        let cards = crate::machine::cards();
        let card = cards.first().expect("a graphics card");
        let llama = s.llama_server.clone().unwrap_or_else(|| "llama-server".into());
        let vulkan = nitpicky_server::match_card(&card.name, &nitpicky_server::vulkan_devices(&llama));
        let (onnx_bytes, llama_bytes, llama_ctx) = crate::state::job_sizes(&s, section);
        let job = crate::gpu_check::Job { section, grammar: s.grammar_model, card, vulkan, external: false, onnx_bytes, llama_bytes, llama_ctx, shared_gb: 0.0 };
        let host = Bare(s);
        let started = Instant::now();
        let verdict = crate::gpu_check::run_check(&job, &crate::gpu_check::data(), &Live::new(&host));
        println!("ARC_VERDICT {}", serde_json::json!({"section": section, "model": model, "card": card.name, "driver": card.driver, "usableMb": card.usable_mb(), "verdict": verdict, "wallSeconds": started.elapsed().as_secs_f64()}));
    }

    #[test]
    fn a_wav_reads_as_samples_between_minus_one_and_one() {
        let got = wav_samples(&wav(&[0, 16384, -32768])).unwrap();
        assert_eq!(got, vec![0.0, 0.5, -1.0]);
        assert_eq!(wav_samples(b"not a wav"), None);
        assert_eq!(wav_samples(&wav(&[])).unwrap(), Vec::<f32>::new());
    }

    /// The check's ten clips ship inside the app (made by nitpicky_eval/make_dictation_clips.py with the Read aloud voice).
    #[test]
    fn the_shipped_clips_are_ten_16k_speech_wavs() {
        let clips = shipped_clips().unwrap();
        assert_eq!(clips.len(), 10);
        for (i, c) in clips.iter().enumerate() {
            let seconds = c.len() as f32 / 16000.0;
            assert!((2.0..8.0).contains(&seconds), "clip {i} is {seconds} s");
            let loud = c.iter().filter(|x| x.abs() > 0.05).count();
            assert!(loud > 4000, "clip {i} has speech in it ({loud} loud samples)");
        }
        assert_eq!(clips.iter().map(|c| c.len()).collect::<std::collections::BTreeSet<_>>().len(), 10, "ten different clips");
    }

    #[test]
    fn the_clips_are_the_first_ten_wav_files_by_name() {
        let dir = std::env::temp_dir().join(format!("nitpicky-clips-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in (0..14).rev() {
            std::fs::write(dir.join(format!("c{i:02}.wav")), wav(&[0])).unwrap();
        }
        std::fs::write(dir.join("references.json"), "{}").unwrap();
        let names: Vec<String> = wav_files(&dir).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 10);
        assert_eq!((names[0].as_str(), names[9].as_str()), ("c00.wav", "c09.wav"));
        assert!(wav_files(&dir.join("nowhere")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
