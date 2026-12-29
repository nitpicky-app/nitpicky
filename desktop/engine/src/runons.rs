//! The run-on fixer: a port of extension/public/runons.js. A stretch of 25+ words with no , . ; : ! ? is scored; sure marks (full
//! stop or question 0.7+, comma 0.9+) are applied, and any 25+ stretch still left is flagged with the scorer's best spot, for the
//! writer to accept, never applied by itself.
//!
//! The scorer is runons.js's `scorer` contract: words -> per word [p(none), p(comma), p(full stop), p(question)]. Two exist:
//! - the shipped one, heads.rs `PunctHead::scores` over the tagger's hidden vectors (grammar-engine.js passes it with flagMin 0.6);
//! - `RobertaScorer`, runons.js's built-in path (the distilroberta run-on model, data/onnx/runons, with its own BPE), which only
//!   nitpicky_model/test_runons_parity.py uses, to hold this logic to Python's runons.py (`--rust`).
use crate::bpe::Bpe;
use crate::heads::{softmax, upper_first};
use crate::tagger::{open_session, ort_err, per_piece, read_json};
use crate::word_split::js_space;
use fancy_regex::Regex;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

pub const LONG: usize = 25;
const THRESHOLD: f64 = 0.7;
const COMMA_THRESHOLD: f64 = 0.9;
const SIGN: [&str; 4] = ["", ",", ".", "?"];

/// Per word: [p(none), p(comma), p(full stop), p(question)].
pub type Probs = [f64; 4];

/// runons.js's `scorer`: words -> per word `Probs` (or the problem).
pub type Scorer<'a> = dyn FnMut(&[String]) -> Result<Vec<Probs>, String> + 'a;

static TRAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}_]+$").unwrap());
static LOWER_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Ll}").unwrap());

/// A spot to break a leftover long stretch: the character offset in the returned text where `mark` would go.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Flag {
    pub at: usize,
    pub mark: &'static str,
}

/// runons.js fix()'s reply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fixed {
    pub text: String,
    pub flags: Vec<Flag>,
}

/// runons.js `create`'s settings: `flag_min` flags a leftover stretch only if some spot in it has at least this probability of a
/// mark (0 in runons.js and its parity test; 0.6 as grammar-engine.js creates it). The thresholds are runons.js's defaults.
pub struct RunOns {
    pub flag_min: f64,
}

fn plain(w: &str) -> bool {
    let mut c = w.chars();
    c.next().is_some_and(|f| f.is_ascii_alphanumeric()) && c.all(|x| x.is_ascii_alphanumeric() || x == '\'')
}

fn best(p: &Probs) -> usize {
    [2, 3].into_iter().fold(1, |a, c| if p[c] > p[a] { c } else { a })
}

fn lower_start(w: &str) -> bool {
    LOWER_START.is_match(w).unwrap_or(false)
}

impl RunOns {
    pub fn fix(&self, text: &str, scorer: &mut Scorer) -> Result<Fixed, String> {
        self.fix_with(text, scorer, true, true)
    }

    /// `fix` with the rules "run-ons" (`apply`: the sure marks go in) and "long-sentences" (`flag`: leftover stretches are flagged). Off, a
    /// mark is still found (it decides what is flagged) and just not applied; the flags' places are those of the text as returned.
    pub fn fix_with(&self, text: &str, scorer: &mut Scorer, apply: bool, flag: bool) -> Result<Fixed, String> {
        let words: Vec<&str> = text.split(js_space).filter(|w| !w.is_empty()).collect();
        let mut runs = Vec::new();
        let mut start = 0;
        for (k, w) in words.iter().enumerate() {
            if w.contains([',', '.', ';', ':', '!', '?']) {
                runs.push((start, k + 1, true));
                start = k + 1;
            }
        }
        if start < words.len() {
            runs.push((start, words.len(), false));
        }
        let ok: Vec<bool> = (0..words.len()).map(|k| plain(words[k]) && words.get(k + 1).is_none_or(|n| n.starts_with(|c: char| c.is_ascii_alphanumeric()))).collect();
        let (mut marks, mut flagged) = (BTreeMap::new(), BTreeMap::new());
        for &(a, b, closed) in &runs {
            if b - a < LONG {
                continue;
            }
            let last = if closed { b - 1 } else { b };
            let bare: Vec<String> = words[a..b]
                .iter()
                .map(|w| {
                    let s = TRAIL.replace(w, "");
                    if s.is_empty() { w.to_string() } else { s.into_owned() }
                })
                .collect();
            let probs = scorer(&bare)?;
            if probs.len() != bare.len() {
                return Err(format!("run-on scorer: {} scores for {} words", probs.len(), bare.len()));
            }
            for k in a..last {
                let (p, c) = (&probs[k - a], best(&probs[k - a]));
                if ok[k] && p[c] >= (if c == 1 { COMMA_THRESHOLD } else { THRESHOLD }) && 1.0 - p[0] >= THRESHOLD {
                    marks.insert(k, c);
                }
            }
            let mut forced = BTreeMap::new();
            loop {
                // any stretch still 25+ words long: the scorer's best spot
                let inside: BTreeSet<usize> = marks.keys().chain(forced.keys()).copied().filter(|&k| a <= k && k < b - 1).collect();
                let cuts: Vec<isize> = std::iter::once(a as isize - 1).chain(inside.iter().map(|&k| k as isize)).chain([b as isize - 1]).collect();
                let Some(w) = cuts.windows(2).find(|w| w[1] - w[0] >= LONG as isize) else { break };
                let (x, y) = ((w[0] + 1) as usize, w[1] as usize);
                let mut spots: Vec<usize> = (x..y).filter(|&k| ok[k]).collect();
                if spots.is_empty() {
                    spots = (x..y).collect();
                }
                let k = spots.iter().copied().fold(spots[0], |m, s| if 1.0 - probs[s - a][0] > 1.0 - probs[m - a][0] { s } else { m });
                forced.insert(k, best(&probs[k - a]));
            }
            let strongest = probs[..b - 1 - a].iter().fold(0.0, |m: f64, p| m.max(1.0 - p[0]));
            if flag && strongest >= self.flag_min {
                flagged.extend(forced);
            }
        }
        if !apply {
            marks.clear();
        }
        let mut out: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        for (&k, &c) in &marks {
            out[k] += SIGN[c];
            if c > 1 && k + 1 < out.len() && lower_start(&out[k + 1]) {
                out[k + 1] = upper_first(&out[k + 1]);
            }
        }
        if !marks.is_empty() && runs.iter().any(|&(a, b, _)| a == 0 && b - a >= LONG) && lower_start(&out[0]) {
            out[0] = upper_first(&out[0]);
        }
        let mut ends = Vec::with_capacity(out.len());
        let mut pos = 0;
        for (k, w) in out.iter().enumerate() {
            pos += usize::from(k > 0) + w.chars().count();
            ends.push(pos);
        }
        let flags: Vec<Flag> = flagged.iter().map(|(&k, &c)| Flag { at: ends[k], mark: SIGN[c] }).collect();
        let text = if !marks.is_empty() || !flags.is_empty() { out.join(" ") } else { text.to_string() };
        Ok(Fixed { text, flags })
    }
}

/// runons.js's built-in scorer: the run-on model (distilroberta, data/onnx/runons) on its own ONNX Runtime session and BPE.
pub struct RobertaScorer {
    session: Session,
    bpe: Bpe,
}

impl RobertaScorer {
    /// `model_dir` holds the run-on model's tokenizer.json; `onnx` is its export; `threads` ONNX Runtime's intra-op threads.
    pub fn new(model_dir: &Path, onnx: &Path, threads: usize) -> Result<RobertaScorer, String> {
        let bpe = Bpe::try_load(&read_json(&model_dir.join("tokenizer.json"))?)?;
        Ok(RobertaScorer { session: open_session(onnx, threads)?, bpe })
    }

    /// The scorer contract: the softmax at each word's first piece (up to 512 pieces), [1, 0, 0, 0] for a word cut off.
    pub fn scores(&mut self, words: &[String]) -> Result<Vec<Probs>, String> {
        let e = self.bpe.encode_typed(words, 512);
        let n = e.ids.len();
        let inputs = ort::inputs![
            "input_ids" => Tensor::from_array(([1, n], e.ids.clone())).map_err(ort_err)?,
            "attention_mask" => Tensor::from_array(([1, n], vec![1i64; n])).map_err(ort_err)?,
        ];
        let out = self.session.run(inputs).map_err(ort_err)?;
        let (k, logits) = per_piece(out.get("logits"), "logits", 1, n)?;
        if k != 4 {
            return Err(format!("logits: {k} classes, the run-on model has 4"));
        }
        let mut first: Vec<Option<Probs>> = vec![None; words.len()];
        for (j, owner) in e.owners.iter().enumerate() {
            if let Some(w) = *owner {
                if first[w].is_none() {
                    let p = softmax(&logits[j * 4..j * 4 + 4]);
                    first[w] = Some([p[0], p[1], p[2], p[3]]);
                }
            }
        }
        Ok(first.into_iter().map(|p| p.unwrap_or([1.0, 0.0, 0.0, 0.0])).collect())
    }
}
