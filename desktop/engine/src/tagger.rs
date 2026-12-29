//! The grammar model: a port of extension/public/tagger-engine.js. Text in, span edits out, as nitpicky_model/tagger.py's
//! Tagger.correct does: words from word_split, model input from bpe, the ONNX model through ONNX Runtime (CPU), labels applied by
//! tagger_core over up to five passes. nitpicky_model/test_engine_parity.py (with --rust) holds it to tagger.py on the same file.
use crate::bpe::{Bpe, Encoded};
use crate::heads::softmax;
use crate::tagger_core::{apply_labels, edits_between, Edit, VerbDecoder};
use crate::word_split::WordSplit;
use ort::session::{builder::GraphOptimizationLevel, Session};
use ort::value::{DynValue, Tensor};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{OnceLock, RwLock};

// The settings every grammar-engine.js correct() call passes (tagger-engine.js's defaults; only maxLength differs per model, so
// it is Tagger::new's); tagger.py's per-label minimums are 0 there, so none here.
const KEEP_CONFIDENCE: f64 = 0.0;
const MIN_ERROR_PROB: f64 = 0.6;

/// The tagger's two dials: a label other than $KEEP must beat $KEEP by `keep_confidence` (negative = a bias towards edits), and the
/// sentence's error probability and the label's own must reach `min_error_prob`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dials {
    pub keep_confidence: f64,
    pub min_error_prob: f64,
}

impl Dials {
    pub const DEFAULT: Dials = Dials { keep_confidence: KEEP_CONFIDENCE, min_error_prob: MIN_ERROR_PROB };

    /// "keep,minerr" as the scoring CLI's NITPICKY_TAGGER_DIALS gives it, e.g. "-0.05,0.5".
    pub fn from_text(text: &str) -> Result<Dials, String> {
        let bad = || format!("NITPICKY_TAGGER_DIALS={text:?}: expected \"keep,minerr\", e.g. \"0,0.5\"");
        let (keep, min) = text.split_once(',').ok_or_else(bad)?;
        Ok(Dials { keep_confidence: keep.trim().parse().map_err(|_| bad())?, min_error_prob: min.trim().parse().map_err(|_| bad())? })
    }

    /// The label one word gets: `other` when it beats $KEEP by the margin and the sentence and the label are sure enough.
    fn picks(&self, p_keep: f64, p_other: f64, sentence_error: f64) -> bool {
        p_other > p_keep + self.keep_confidence && sentence_error >= self.min_error_prob && p_other >= self.min_error_prob
    }
}

static DIALS: OnceLock<Dials> = OnceLock::new();

/// Scoring only: other dials for every tagger in this process, set once at start (the test CLI reads NITPICKY_TAGGER_DIALS; the apps never call this).
pub fn set_dials(dials: Dials) {
    DIALS.set(dials).expect("the dials are set once, before any check");
}

fn dials() -> Dials {
    DIALS.get().copied().unwrap_or(Dials::DEFAULT)
}
const ITERATIONS: usize = 5;
const BATCH_SIZE: usize = 32;
const KEPT: usize = 64; // token lists whose scores and hidden vectors are kept, evicted together (tagger-engine.js's KEPT)
const TOP: usize = 64; // labels kept per word for the spelling layer's context (spell.py label_probs' topk)

/// Per token list: the highest error probability over its words, per word ($KEEP probability, best other label, its probability),
/// per word its TOP likeliest labels (id, probability), and each of those words' token index (owner).
type Scores = (f64, Vec<(f64, usize, f64)>, Vec<Vec<(usize, f64)>>, Vec<usize>);

/// One word's labels as `labels_for` gives them: its TOP likeliest (id, probability), or None past the model's cut.
pub type WordLabels = Option<Vec<(usize, f64)>>;

/// Per word of a token list (the first token, $START, not counted): its labels, see `labels_for`.
pub type TokenLabels = Vec<WordLabels>;

/// The `TOP` likeliest labels of one piece, by logit with ties to the lower id (tagger-engine.js), with their probabilities.
fn top_labels(logits: &[f32], p: &[f64]) -> Vec<(usize, f64)> {
    let mut top: Vec<(usize, f32)> = Vec::with_capacity(TOP + 1);
    for (c, &v) in logits.iter().enumerate() {
        if top.len() == TOP && v <= top[TOP - 1].1 {
            continue;
        }
        let at = top.iter().rposition(|&(_, x)| x >= v).map_or(0, |k| k + 1);
        top.insert(at, (c, v));
        top.truncate(TOP);
    }
    top.into_iter().map(|(c, _)| (c, p[c])).collect()
}

/// The last hidden layer for one token list (models exported with --hidden): [pieces, dim] values and each piece's word.
struct Hidden {
    data: Vec<f32>,
    owners: Vec<Option<usize>>,
    dim: usize,
}

/// The hidden vectors of one token list the model has read, the punctuation and sound-alike heads' input.
pub struct Vectors<'a> {
    data: &'a [f32],
    owners: &'a [Option<usize>],
    dim: usize,
}

impl<'a> Vectors<'a> {
    /// `data`: `dim` values per piece; `owners`: each piece's token index ("$START" is token 0), None for [CLS]/[SEP]. The tagger
    /// builds these from the model's hidden output; a test can build its own.
    pub fn new(data: &'a [f32], owners: &'a [Option<usize>], dim: usize) -> Vectors<'a> {
        Vectors { data, owners, dim }
    }

    /// The vector at the first piece of word `pos` (not counting "$START"), or None when it was cut off.
    pub fn at(&self, pos: usize) -> Option<&'a [f32]> {
        let j = self.owners.iter().position(|&w| w == Some(pos + 1))?;
        self.data.get(j * self.dim..(j + 1) * self.dim)
    }
}

pub struct Tagger {
    session: Session,
    split: WordSplit,
    bpe: Bpe,
    decode: VerbDecoder,
    id2label: HashMap<usize, String>,
    keep: usize,
    capital: Option<usize>,
    incorrect: usize,
    max_length: usize,
    cache: HashMap<Vec<String>, Scores>, // the newest KEPT, as in the JS
    order: VecDeque<Vec<String>>,       // the cache's keys, oldest first
    hidden: Vec<(Vec<String>, Hidden)>, // only for keys in the cache
    pub(crate) min_error_prob: Option<f64>, // this model's own, in place of the shared dial
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn read_json(path: &Path) -> Result<Value, String> {
    serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn ort_err(e: impl std::fmt::Display) -> String {
    format!("onnx runtime: {e}")
}

/// Model input for token lists: their encodings, the batch width (the longest), and ids and mask padded with 0 to that width.
fn encode_batch(bpe: &Bpe, todo: &[&Vec<String>], max_length: usize) -> (Vec<Encoded>, usize, Vec<i64>, Vec<i64>) {
    let encoded: Vec<Encoded> = todo.iter().map(|t| bpe.encode_typed(t, max_length)).collect();
    let (n, width) = (todo.len(), encoded.iter().map(|e| e.ids.len()).max().unwrap_or(0));
    let (mut ids, mut mask) = (vec![0i64; n * width], vec![0i64; n * width]);
    for (i, e) in encoded.iter().enumerate() {
        ids[i * width..i * width + e.ids.len()].copy_from_slice(&e.ids);
        mask[i * width..i * width + e.ids.len()].fill(1);
    }
    (encoded, width, ids, mask)
}

/// A model output that must be f32 [n, width, k]: its k and its values, or the problem (missing, wrong type or shape).
pub(crate) fn per_piece<'a>(value: Option<&'a DynValue>, name: &str, n: usize, width: usize) -> Result<(usize, &'a [f32]), String> {
    let value = value.ok_or_else(|| format!("the model has no {name:?} output"))?;
    let (shape, data) = value.try_extract_tensor::<f32>().map_err(|e| format!("{name}: {}", ort_err(e)))?;
    match shape[..] {
        [a, b, k] if a == n as i64 && b == width as i64 && k > 0 => Ok((k as usize, data)),
        _ => Err(format!("{name}: shape {:?}, expected [{n}, {width}, k]", &shape[..])),
    }
}

/// The graphics card the grammar models' sessions run on: the DXGI index, which is DirectML's device id. None (the default) is the
/// processor. The app sets it before it loads the grammar models and again when the writer's switch changes (never by itself).
// ponytail: one device for the process; per-session if two models ever need different cards (dictation's speech model takes its
// own through `Speech::load_on`).
static GPU: RwLock<Option<u32>> = RwLock::new(None);

pub fn set_gpu(device: Option<u32>) {
    *GPU.write().unwrap_or_else(|e| e.into_inner()) = device;
}

pub fn gpu() -> Option<u32> {
    *GPU.read().unwrap_or_else(|e| e.into_inner())
}

/// The first error of a grammar session that ran on the card (`device` is the card it was running on), kept for the app to read (`take_gpu_error`): it then
/// starts the grammar models again on the processor. Errors on the processor are not noted.
static GPU_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn note_gpu_error(device: Option<u32>, why: &str) {
    if device.is_some() {
        GPU_ERROR.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| why.chars().take(200).collect());
    }
}

pub fn take_gpu_error() -> Option<String> {
    GPU_ERROR.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether the library `dll` (searched as a program's own: its folder, then the system's) holds the function `symbol`. The library stays loaded.
#[cfg(windows)]
pub(crate) fn library_has(dll: &str, symbol: &str) -> bool {
    use std::ffi::{c_void, CString};
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    const SEARCH_APPLICATION_DIR_AND_SYSTEM32: u32 = 0x200 | 0x800;
    let (wide, name) = (dll.encode_utf16().chain([0]).collect::<Vec<u16>>(), CString::new(symbol).unwrap_or_default());
    // SAFETY: plain Win32 calls on strings that live through them; the module handle is only passed back to GetProcAddress.
    unsafe {
        let module = LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), SEARCH_APPLICATION_DIR_AND_SYSTEM32);
        !module.is_null() && !GetProcAddress(module, name.as_ptr().cast()).is_null()
    }
}

/// Whether DirectML can be used here: nitpicky-app.exe delay-loads DirectML.dll and d3d12.dll (a computer without them, Windows 10 before 1903 or
/// the installer's fallback bundle, still starts), so a card session first needs them found. Looked for once.
#[cfg(windows)]
pub fn directml_available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| library_has("d3d12.dll", "D3D12CreateDevice") && library_has("DirectML.dll", "DMLCreateDevice1"))
}

#[cfg(not(windows))]
pub fn directml_available() -> bool {
    false
}

/// A card session needs DirectML; the processor never does.
fn need_directml(device: Option<u32>, available: impl Fn() -> bool) -> Result<(), String> {
    if device.is_some() && !available() {
        return Err("DirectML isn't on this computer (DirectML.dll comes with Windows 10 version 1903 or later), so the graphics card can't be used; the processor is used.".into());
    }
    Ok(())
}

/// An ONNX Runtime session on `onnx` for the grammar models: the card `gpu()` names, else the processor.
pub(crate) fn open_session(onnx: &Path, threads: usize) -> Result<Session, String> {
    open_session_on(onnx, threads, gpu())
}

/// An ONNX Runtime session on `onnx`: on the processor (`device` None) with full graph optimization and `threads` intra-op threads, or on
/// the DirectML card with that DXGI index (DirectML needs memory patterns off and sequential execution; `threads` is then the
/// processor's share only). A card that can't be used is an error, never a quiet run on the processor: the caller decides to fall back.
/// ONNX Runtime allows one environment per process, so every session (the main model, easy.onnx, the run-on model) shares it.
pub fn open_session_on(onnx: &Path, threads: usize, device: Option<u32>) -> Result<Session, String> {
    need_directml(device, directml_available)?;
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    let env = ENV.get_or_init(|| ort::init().build().map_err(ort_err)).as_ref().map_err(Clone::clone)?;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut builder = Session::builder(env).map_err(ort_err)?.with_optimization_level(GraphOptimizationLevel::Level3).map_err(ort_err)?.with_intra_threads(threads).map_err(ort_err)?;
    #[cfg(windows)] // elsewhere need_directml has already refused a card
    if let Some(id) = device {
        builder = builder
            .with_memory_pattern(false)
            .map_err(ort_err)?
            .with_parallel_execution(false)
            .map_err(ort_err)?
            .with_execution_providers([ort::ep::DirectML::default().with_device_id(id as i32).build().error_on_failure()])
            .map_err(ort_err)?;
    }
    // Models load side by side on the processor, one at a time on a card.
    static CARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = device.map(|_| CARD.lock().unwrap_or_else(|e| e.into_inner()));
    builder.commit_from_file(onnx).map_err(|e| format!("{}: {}", onnx.display(), ort_err(e)))
}

impl Tagger {
    /// `model_dir` holds config.json and tokenizer.json; `onnx` is the exported model; `verbs` gector's verb-form-vocab.txt;
    /// `rules` the word splitter's tokenizer-rules.json; `max_length` the model's input limit in pieces (80, the easy-mistakes
    /// model 128, as grammar-engine.js creates them); `threads` ONNX Runtime's intra-op threads.
    pub fn new(model_dir: &Path, onnx: &Path, verbs: &Path, rules: &Path, max_length: usize, threads: usize) -> Result<Tagger, String> {
        Tagger::with_rules(model_dir, onnx, verbs, &read_json(rules)?, max_length, threads)
    }

    /// `new` with the word splitter's rules already parsed (grammar.rs builds them into the engine).
    pub fn with_rules(model_dir: &Path, onnx: &Path, verbs: &Path, rules: &Value, max_length: usize, threads: usize) -> Result<Tagger, String> {
        let config = read_json(&model_dir.join("config.json"))?;
        let bad = |what: &str| format!("{}: {what}", model_dir.join("config.json").display());
        let id2label = config["id2label"].as_object().ok_or_else(|| bad("\"id2label\" is missing"))?;
        let id2label = id2label
            .iter()
            .map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string())))
            .collect::<Option<HashMap<_, _>>>()
            .ok_or_else(|| bad("\"id2label\" is not {\"id\": \"label\"}"))?;
        let id = |map: &str, label: &str| {
            let name = config[label].as_str().ok_or_else(|| bad(&format!("\"{label}\" is missing")))?;
            config[map][name].as_u64().map(|n| n as usize).ok_or_else(|| bad(&format!("\"{map}\" has no {name:?}")))
        };
        let (keep, incorrect) = (id("label2id", "keep_label")?, id("d_label2id", "incorrect_label")?);
        let capital = config["label2id"]["$TRANSFORM_CASE_CAPITAL"].as_u64().map(|n| n as usize);
        let bpe = Bpe::try_load(&read_json(&model_dir.join("tokenizer.json"))?)?;
        let split = WordSplit::try_load(rules)?;
        let decode = VerbDecoder::try_from_text(&read(verbs)?)?;
        let session = open_session(onnx, threads)?;
        Ok(Tagger { session, split, bpe, decode, id2label, keep, capital, incorrect, max_length, cache: HashMap::new(), order: VecDeque::new(), hidden: Vec::new(), min_error_prob: None })
    }

    /// Runs the model on the token lists not yet scored (each once, padded to the longest in the batch) and caches the result.
    fn score(&mut self, batch: &[Vec<String>]) -> Result<(), String> {
        let mut todo: Vec<&Vec<String>> = Vec::new();
        for t in batch {
            if !self.cache.contains_key(t) && !todo.contains(&t) {
                todo.push(t);
            }
        }
        if todo.is_empty() {
            return Ok(());
        }
        let (encoded, width, ids, mask) = encode_batch(&self.bpe, &todo, self.max_length);
        let n = todo.len();
        let inputs = ort::inputs![
            "input_ids" => Tensor::from_array(([n, width], ids)).map_err(ort_err)?,
            "attention_mask" => Tensor::from_array(([n, width], mask)).map_err(ort_err)?,
        ];
        let out = self.session.run(inputs).map_err(|e| {
            let why = ort_err(e);
            note_gpu_error(gpu(), &why);
            why
        })?;
        let (n_labels, labels) = per_piece(out.get("logits_labels"), "logits_labels", n, width)?;
        let (n_d, detected) = per_piece(out.get("logits_d"), "logits_d", n, width)?;
        if self.keep >= n_labels || self.incorrect >= n_d {
            return Err(format!("the model gives {n_labels} labels and {n_d} detection classes; the config's $KEEP is {} and $INCORRECT {}", self.keep, self.incorrect));
        }
        let hidden = match out.get("hidden") {
            Some(h) => Some(per_piece(Some(h), "hidden", n, width)?),
            None => None,
        };
        for (i, e) in encoded.iter().enumerate() {
            // The first piece of each word.
            let first: Vec<usize> = (0..e.owners.len()).filter(|&j| e.owners[j].is_some() && (j == 0 || e.owners[j - 1] != e.owners[j])).collect();
            let mut sentence_error: f64 = 0.0;
            let mut tops = Vec::new();
            let per_word = first
                .iter()
                .map(|&j| {
                    let base = (i * width + j) * n_labels;
                    let p = softmax(&labels[base..base + n_labels]);
                    tops.push(top_labels(&labels[base..base + n_labels], &p));
                    let (mut other, mut p_other) = (usize::MAX, -1.0);
                    for (c, &pc) in p.iter().enumerate() {
                        if c != self.keep && pc > p_other {
                            (other, p_other) = (c, pc);
                        }
                    }
                    let d_base = (i * width + j) * n_d;
                    sentence_error = sentence_error.max(softmax(&detected[d_base..d_base + n_d])[self.incorrect]);
                    (p[self.keep], other, p_other)
                })
                .collect();
            let owners = first.iter().map(|&j| e.owners[j].unwrap_or(0)).collect();
            self.cache.insert(todo[i].clone(), (if first.is_empty() { 0.0 } else { sentence_error }, per_word, tops, owners));
            self.order.push_back(todo[i].clone());
            if let Some((dim, data)) = hidden {
                let h = Hidden { data: data[i * width * dim..(i + 1) * width * dim].to_vec(), owners: e.owners.clone(), dim };
                self.hidden.push((todo[i].clone(), h));
            }
        }
        // Evict the oldest lists, scores and vectors together, so a list scored again gets its vectors back; never
        // this call's own lists, which the caller reads next.
        let mut k = 0;
        while self.cache.len() > KEPT && k < self.order.len() {
            if batch.contains(&self.order[k]) {
                k += 1;
                continue;
            }
            let old = self.order.remove(k).expect("k < len");
            self.cache.remove(&old);
            self.hidden.retain(|(t, _)| *t != old);
        }
        Ok(())
    }

    /// Word labels for each token list, with tagger-engine.js's two dials.
    fn tag(&mut self, batch: &[Vec<String>]) -> Result<Vec<Vec<String>>, String> {
        self.score(batch)?;
        Ok(batch
            .iter()
            .map(|t| {
                let (sentence_error, per_word, _, _) = &self.cache[t];
                let dials = Dials { min_error_prob: self.min_error_prob.unwrap_or(dials().min_error_prob), ..dials() };
                per_word
                    .iter()
                    .map(|&(p_keep, other, p_other)| {
                        let label = self.id2label.get(&other).map_or("$KEEP", String::as_str);
                        (if label != "$KEEP" && dials.picks(p_keep, p_other, *sentence_error) { label } else { "$KEEP" }).to_string()
                    })
                    .collect()
            })
            .collect())
    }

    /// Edits on each original text; only sentences that changed in a pass are tagged again, as in the original.
    pub fn correct(&mut self, texts: &[String]) -> Result<Vec<Vec<Edit>>, String> {
        let all_words: Vec<_> = texts.iter().map(|t| self.split.words(t)).collect();
        let mut states: Vec<Vec<(String, Option<usize>)>> = all_words
            .iter()
            .map(|ws| std::iter::once(("$START".to_string(), None)).chain(ws.iter().enumerate().map(|(k, w)| (w.0.clone(), Some(k)))).collect())
            .collect();
        let tokens = |state: &[(String, Option<usize>)]| state.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>();
        let mut active: Vec<usize> = (0..states.len()).collect();
        for _ in 0..ITERATIONS {
            if active.is_empty() {
                break;
            }
            let mut still = Vec::new();
            for chunk in active.chunks(BATCH_SIZE) {
                let batch: Vec<Vec<String>> = chunk.iter().map(|&k| tokens(&states[k])).collect();
                let tags = self.tag(&batch)?;
                for ((&k, labels), before) in chunk.iter().zip(&tags).zip(&batch) {
                    let next = apply_labels(&states[k], labels, &self.decode);
                    if tokens(&next) != *before {
                        still.push(k);
                    }
                    states[k] = next;
                }
            }
            active = still;
        }
        Ok(texts
            .iter()
            .zip(&all_words)
            .zip(&states)
            .map(|((text, words), state)| {
                let fin: Vec<String> = state.iter().map(|(t, _)| t.clone()).filter(|t| t != "$START").collect();
                edits_between(text, words, &fin)
            })
            .collect())
    }

    /// The hidden vectors of a token list the model has read ("$START" first), or None (not read lately, or no hidden output).
    pub fn vectors_for(&self, tokens: &[String]) -> Option<Vectors<'_>> {
        self.hidden.iter().find(|(t, _)| t == tokens).map(|(_, h)| Vectors::new(&h.data, &h.owners, h.dim))
    }

    /// Per word of a token list the model has read ("$START" first, not counted), its TOP likeliest labels, None past the model's
    /// cut; None if the list wasn't read lately (tagger-engine.js labelsFor).
    pub fn labels_for(&self, tokens: &[String]) -> Option<TokenLabels> {
        let (_, _, tops, owners) = self.cache.get(tokens)?;
        let mut out = vec![None; tokens.len().saturating_sub(1)];
        for (top, &owner) in tops.iter().zip(owners) {
            if owner > 0 && owner <= out.len() {
                out[owner - 1] = Some(top.clone());
            }
        }
        Some(out)
    }

    /// The $KEEP label's id.
    pub fn keep_id(&self) -> usize {
        self.keep
    }

    /// The id of the label that only gives the word a capital, if the model has it.
    pub fn capital_id(&self) -> Option<usize> {
        self.capital
    }

    /// `labels_for` of each token list, the ones not yet read scored now in one batch: keep_rerank puts a word's best candidates
    /// into its sentence and reads the $KEEP probability at the word in each (tagger-engine.js labelsOf).
    pub fn labels_of(&mut self, lists: &[Vec<String>]) -> Result<Vec<TokenLabels>, String> {
        self.score(lists)?;
        Ok(lists.iter().map(|l| self.labels_for(l).unwrap_or_default()).collect())
    }

    /// Whether every word of `text` reaches the model: past `max_length` pieces the rest is cut off and goes unchecked.
    pub fn fits(&self, text: &str) -> bool {
        let words = self.split.words(text);
        let tokens: Vec<String> = std::iter::once("$START".to_string()).chain(words.iter().map(|w| w.0.clone())).collect();
        self.bpe.encode_typed(&tokens, self.max_length).owners.contains(&Some(words.len()))
    }

    /// How many token lists the model has scored (grammar.rs's test: a blank sentence makes no model call).
    #[cfg(test)]
    pub(crate) fn scored(&self) -> usize {
        self.cache.len()
    }

    /// The hidden vectors of any token list ("$START" first), read now if not yet read.
    pub fn read_vectors(&mut self, tokens: &[String]) -> Result<Option<Vectors<'_>>, String> {
        self.score(&[tokens.to_vec()])?;
        Ok(self.vectors_for(tokens))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dials_default_and_override() {
        assert_eq!(dials(), Dials { keep_confidence: 0.0, min_error_prob: 0.6 }); // no test sets the process-wide dials
        assert_eq!(Dials::from_text("-0.05, 0.5").unwrap(), Dials { keep_confidence: -0.05, min_error_prob: 0.5 });
        assert!(Dials::from_text("0.5").is_err() && Dials::from_text("a,b").is_err());
        // a word at 0.55 against $KEEP 0.40, in a sentence at 0.55: kept by default, tagged with 0.5
        assert!(!Dials::DEFAULT.picks(0.4, 0.55, 0.55));
        assert!(Dials::from_text("0,0.5").unwrap().picks(0.4, 0.55, 0.55));
        // keep confidence: 0.52 against 0.48 passes at 0 and 0.5, not at +0.1; a negative bias lets 0.47 against 0.5 through (min 0.4)
        assert!(Dials::from_text("0,0.5").unwrap().picks(0.48, 0.52, 0.9) && !Dials::from_text("0.1,0.5").unwrap().picks(0.48, 0.52, 0.9));
        assert!(!Dials::from_text("0,0.4").unwrap().picks(0.5, 0.47, 0.9) && Dials::from_text("-0.05,0.4").unwrap().picks(0.5, 0.47, 0.9));
    }

    #[test]
    fn bad_outputs_are_errors() {
        let tensor = |dims: Vec<usize>| {
            let n = dims.iter().product();
            Tensor::from_array((dims, vec![0f32; n])).unwrap().into_dyn()
        };
        assert!(per_piece(None, "logits_d", 1, 4).unwrap_err().contains("no \"logits_d\" output"));
        assert!(per_piece(Some(&tensor(vec![1, 4])), "logits_d", 1, 4).is_err()); // rank 2
        assert!(per_piece(Some(&tensor(vec![2, 4, 3])), "logits_d", 1, 4).is_err()); // another batch size
        let ints = Tensor::from_array((vec![1usize, 4, 3], vec![0i64; 12])).unwrap().into_dyn();
        assert!(per_piece(Some(&ints), "logits_d", 1, 4).is_err()); // not f32
        assert_eq!(per_piece(Some(&tensor(vec![1, 4, 3])), "logits_d", 1, 4).unwrap().0, 3);
    }

    #[test]
    fn max_length_is_honoured() {
        let tokenizer = serde_json::json!({
            "model": {"vocab": {"\u{120}a": 5}, "merges": ["\u{120} a"]},
            "added_tokens": [{"content": "[CLS]", "id": 1}, {"content": "[SEP]", "id": 2}],
        });
        let bpe = Bpe::load(&tokenizer);
        let long = vec!["a".to_string(); 200];
        for max in [80, 128] {
            let (encoded, width, ids, mask) = encode_batch(&bpe, &[&long, &vec!["a".to_string()]], max);
            assert_eq!((width, encoded[0].ids.len(), encoded[1].ids.len()), (max, max, 3));
            assert_eq!(&ids[width..width + 4], &[1, 5, 2, 0]); // the short one, padded with 0
            assert_eq!(mask.iter().sum::<i64>(), max as i64 + 3);
        }
    }
}

/// The graphics card path of `open_session_on`, on the speed test's own graph (a matrix multiply with its
/// operands as inputs), which needs no model files.
#[cfg(test)]
mod gpu_tests {
    use super::*;

    const GRAPH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/bench-matmul.onnx");

    /// The graph's product of two fixed matrices.
    fn product(session: &mut Session) -> Vec<f32> {
        use ort::value::TensorRef;
        let a: Vec<f32> = (0..128 * 768).map(|i| (i % 17) as f32 * 0.01).collect();
        let b: Vec<f32> = (0..768 * 768).map(|i| (i % 13) as f32 * 0.01).collect();
        let inputs = ort::inputs!["a" => TensorRef::from_array_view(([128usize, 768], &a[..])).unwrap(), "b" => TensorRef::from_array_view(([768usize, 768], &b[..])).unwrap()];
        let out = session.run(inputs).unwrap();
        let (_, data) = out[0].try_extract_tensor::<f32>().unwrap();
        data.to_vec()
    }

    #[test]
    fn no_device_is_the_processor_and_runs() {
        let mut s = open_session_on(Path::new(GRAPH), 2, None).unwrap();
        let out = product(&mut s);
        assert_eq!(out.len(), 128 * 768);
        assert!(out[0] > 0.0);
    }

    /// A card that isn't there is an error the caller can fall back from, never a silent run on the processor.
    #[test]
    fn a_card_that_is_not_there_is_an_error_not_a_silent_processor_run() {
        let e = open_session_on(Path::new(GRAPH), 2, Some(99)).err().expect("no card 99");
        assert!(!e.is_empty());
    }

    /// A model that fails while it runs on the card (a removed device, a driver reset) is noted for the app, which puts the grammar models back
    /// on the processor; one that fails on the processor is no card's doing.
    #[test]
    fn an_error_while_running_on_the_card_is_noted_once_and_only_on_the_card() {
        let _ = take_gpu_error();
        note_gpu_error(None, "the processor failed");
        assert_eq!(take_gpu_error(), None);
        note_gpu_error(Some(0), "onnx runtime: DXGI_ERROR_DEVICE_REMOVED");
        note_gpu_error(Some(0), "a second one");
        assert_eq!(take_gpu_error().as_deref(), Some("onnx runtime: DXGI_ERROR_DEVICE_REMOVED"), "the first reason is kept");
        assert_eq!(take_gpu_error(), None, "and it is read once");
    }

    /// The app starts without DirectML.dll (it is delay-loaded), so before any card session the engine looks for the library and the function it
    /// needs, and says so when they aren't there. Stand-ins: a library that is on every Windows, and ones that aren't.
    #[cfg(windows)]
    #[test]
    fn a_missing_directml_is_found_out_before_a_card_session_not_by_a_crash() {
        assert!(library_has("kernel32.dll", "GetTickCount"));
        assert!(!library_has("kernel32.dll", "NoSuchFunction"), "the library is there, the function is not");
        assert!(!library_has("no-such-directml.dll", "DMLCreateDevice1"), "no such library");
        assert!(need_directml(None, || false).is_ok(), "the processor never needs it");
        assert!(need_directml(Some(0), || true).is_ok());
        let e = need_directml(Some(0), || false).unwrap_err();
        assert!(e.contains("DirectML") && e.contains("processor"), "{e}");
    }

    /// The process-wide card starts unset (no test sets it: sessions opened by the other tests stay on the processor).
    #[test]
    fn the_process_wide_card_is_unset_by_default() {
        assert_eq!(gpu(), None);
    }

    /// Needs a DirectML card: `NITPICKY_TEST_DML_DEVICE=<DXGI index>` (an Intel Arc), run with --ignored. The card's product must
    /// agree with the processor's (float order differs on a card, so not bit for bit).
    #[test]
    #[ignore]
    fn the_card_agrees_with_the_processor() {
        let device: u32 = std::env::var("NITPICKY_TEST_DML_DEVICE").ok().and_then(|d| d.parse().ok()).unwrap_or(0);
        let cpu = product(&mut open_session_on(Path::new(GRAPH), 2, None).unwrap());
        let card = product(&mut open_session_on(Path::new(GRAPH), 2, Some(device)).unwrap());
        assert_eq!(cpu.len(), card.len());
        let worst = cpu.iter().zip(&card).map(|(a, b)| (a - b).abs() / a.abs().max(1.0)).fold(0.0f32, f32::max);
        assert!(worst < 1e-2, "worst relative difference {worst}");
    }
}
