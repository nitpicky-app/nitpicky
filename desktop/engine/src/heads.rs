//! The heads on the fixed encoder: a port of extension/public/heads.js. Small two-layer networks (768 -> 256 -> k, GELU) that read the
//! grammar model's last hidden layer (tagger.rs `Vectors`), from head-<name>.json next to the model: the sound-alike head, the
//! possessive head, and the punctuation head as the run-on scorer (runons.rs). nitpicky_model/test_heads_parity.py holds every
//! function here to heads.js, floats exactly; the float operations below keep the JS order for that reason.
use crate::edit::Edit;
use crate::tagger::{read_json, Tagger, Vectors};
use crate::word_split::{js_space, JS_SPACE_CLASS};
use fancy_regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

/// A word as word_split gives it: (text, start, end), positions in characters.
pub type Word = (String, usize, usize);

/// Base64 (atob's alphabet, `=` padding) to little-endian float32s, as heads.js `floats`.
pub fn floats(b64: &str) -> Result<Vec<f32>, String> {
    let (mut bits, mut n, mut bytes, mut padding) = (0u32, 0, Vec::with_capacity(b64.len() / 4 * 3), 0);
    for c in b64.bytes() {
        let v = match c {
            b'=' => {
                padding += 1;
                continue;
            }
            _ if padding > 0 => return Err("base64: data after the padding".into()),
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("base64: unexpected character {:?}", c as char)),
        };
        bits = (bits << 6 | v as u32) & 0xFFFF;
        n += 6;
        if n >= 8 {
            n -= 8;
            bytes.push((bits >> n) as u8);
        }
    }
    if bytes.len() % 4 != 0 {
        return Err(format!("base64: {} bytes is not a whole number of float32s", bytes.len()));
    }
    Ok(bytes.as_chunks::<4>().0.iter().map(|&b| f32::from_le_bytes(b)).collect())
}

/// erf by Abramowitz and Stegun 7.1.26, as heads.js (Math.sign keeps 0, -0 and NaN as they are).
fn erf(x: f64) -> f64 {
    let s = if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x };
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * (-a * a).exp();
    s * y
}

fn gelu(x: f64) -> f64 {
    0.5 * x * (1.0 + erf(x / std::f64::consts::SQRT_2))
}

/// Softmax in f64 over f32 values (heads.js `softmax`, and the tagger's and run-on model's): max, exp(v - max), sum left to right.
pub fn softmax(values: &[f32]) -> Vec<f64> {
    let max = values.iter().fold(f64::NEG_INFINITY, |m, &x| m.max(x as f64));
    let exp: Vec<f64> = values.iter().map(|&x| (x as f64 - max).exp()).collect();
    let sum = exp.iter().fold(0.0, |a, b| a + b);
    exp.into_iter().map(|e| e / sum).collect()
}

/// A head's network (heads.js `network`): logits for one hidden vector.
pub struct Network {
    d: usize,
    h: usize,
    k: usize,
    w1: Vec<f32>,
    b1: Vec<f32>,
    w2: Vec<f32>,
    b2: Vec<f32>,
}

impl Network {
    pub fn from_doc(doc: &Value) -> Result<Network, String> {
        let shape: Vec<usize> = doc["shape"].as_array().and_then(|a| a.iter().map(|v| v.as_u64().map(|n| n as usize)).collect()).unwrap_or_default();
        let [d, h, k] = shape[..] else { return Err("head: \"shape\" is not [d, h, k]".into()) };
        let get = |name: &str, len: usize| {
            let v = floats(doc[name].as_str().ok_or_else(|| format!("head: \"{name}\" is missing"))?).map_err(|e| format!("head: {name}: {e}"))?;
            if v.len() == len { Ok(v) } else { Err(format!("head: {name} has {} values, the shape needs {len}", v.len())) }
        };
        Ok(Network { d, h, k, w1: get("w1", d * h)?, b1: get("b1", h)?, w2: get("w2", h * k)?, b2: get("b2", k)? })
    }

    /// The number of logits.
    pub fn outputs(&self) -> usize {
        self.k
    }

    /// Hidden layer rounded to f32 (heads.js's Float32Array), sums in f64 from the bias up, logits rounded to f32.
    pub fn run(&self, vec: &[f32]) -> Result<Vec<f32>, String> {
        let (d, h) = (self.d, self.h);
        if vec.len() < d {
            return Err(format!("head: a hidden vector has {} values, the head reads {d}", vec.len()));
        }
        let mid: Vec<f32> = (0..h)
            .map(|i| {
                let mut s = self.b1[i] as f64;
                for (&w, &x) in self.w1[i * d..(i + 1) * d].iter().zip(vec) {
                    s += w as f64 * x as f64;
                }
                gelu(s) as f32
            })
            .collect();
        Ok((0..self.k)
            .map(|i| {
                let mut s = self.b2[i] as f64;
                for (&w, &m) in self.w2[i * h..(i + 1) * h].iter().zip(&mid) {
                    s += w as f64 * m as f64;
                }
                s as f32
            })
            .collect())
    }
}

static LETTERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}+$").unwrap());
static UPPER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Lu}").unwrap());
static LOWER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Ll}").unwrap());
static NEXT_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("^[{JS_SPACE_CLASS}]+([A-Za-z][A-Za-z'-]*)")).unwrap());

fn has(re: &Regex, s: &str) -> bool {
    re.is_match(s).unwrap_or(false)
}

/// JavaScript's `s[0].toUpperCase() + s.slice(1)`: the first UTF-16 unit uppercased, so an astral first character stays as it is.
pub(crate) fn upper_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.len_utf16() == 1 => c.to_uppercase().chain(chars).collect(),
        _ => s.to_string(),
    }
}

/// `text.slice(a, b)` on characters (clamped, as JS slice).
pub(crate) fn slice(chars: &[char], a: usize, b: usize) -> String {
    let (a, b) = (a.min(chars.len()), b.min(chars.len()));
    chars[a..b.max(a)].iter().collect()
}

fn starts_upper_ascii(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// `text[c.start - 1] === "-" || text[c.end] === "-"`: inside a hyphen-joined word.
fn hyphen_joined(chars: &[char], start: usize, end: usize) -> bool {
    (start > 0 && chars.get(start - 1) == Some(&'-')) || chars.get(end) == Some(&'-')
}

fn strings(v: &Value, what: &str) -> Result<Vec<String>, String> {
    let list = v.as_array().ok_or_else(|| format!("head: \"{what}\" is not a list"))?;
    list.iter().map(|s| s.as_str().map(String::from).ok_or_else(|| format!("head: \"{what}\" has a non-string"))).collect()
}

/// A sound-alike candidate (heads.js's object, same JSON keys).
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct SoundCandidate {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub p: f64,
    pub set: usize,
}

/// The sound-alike head (heads.js `soundalike`).
pub struct SoundAlike {
    net: Network,
    /// Each confusion-set member as tokens (["it", "'s"]).
    pub members: Vec<Vec<String>>,
    /// The sets, as member indices.
    pub sets: Vec<Vec<usize>>,
    set_of: Vec<usize>,
    by_length: Vec<usize>,
    thresholds: HashMap<usize, f64>,
}

impl SoundAlike {
    pub fn from_doc(doc: &Value) -> Result<SoundAlike, String> {
        let net = Network::from_doc(doc)?;
        let members = doc["members"].as_array().ok_or("head: \"members\" is not a list")?;
        let members = members.iter().map(|m| strings(m, "members")).collect::<Result<Vec<_>, _>>()?;
        if members.iter().any(Vec::is_empty) {
            return Err("head: an empty member".into());
        }
        let sets = doc["sets"].as_array().ok_or("head: \"sets\" is not a list")?;
        let sets = sets
            .iter()
            .map(|s| s.as_array().and_then(|a| a.iter().map(|i| i.as_u64().map(|i| i as usize).filter(|&i| i < members.len() && i < net.k)).collect()))
            .collect::<Option<Vec<Vec<usize>>>>()
            .ok_or("head: \"sets\" is not lists of member indices")?;
        // A member in two sets belongs to the later one, as the JS Map.
        let mut set_of = vec![None; members.len()];
        for (k, s) in sets.iter().enumerate() {
            for &m in s {
                set_of[m] = Some(k);
            }
        }
        let set_of = set_of.into_iter().collect::<Option<Vec<usize>>>().ok_or("head: a member in no set")?;
        let mut by_length: Vec<usize> = (0..members.len()).collect();
        by_length.sort_by(|&a, &b| members[b].len().cmp(&members[a].len())); // stable, as JS sort
        let mut thresholds = HashMap::new();
        if let Some(t) = doc["thresholds"].as_object() {
            for (k, v) in t {
                let v = v.as_f64().ok_or_else(|| format!("head: threshold {k:?} is not a number"))?;
                if let Ok(k) = k.parse() {
                    thresholds.insert(k, v);
                }
            }
        }
        Ok(SoundAlike { net, members, sets, set_of, by_length, thresholds })
    }

    /// A set's threshold (1.01: never), for agree_case.
    pub fn threshold(&self, set: usize) -> f64 {
        self.thresholds.get(&set).copied().unwrap_or(1.01)
    }

    /// Every confusion-set word (longest member first): (token position, member).
    pub fn find(&self, tokens: &[String]) -> Vec<(usize, usize)> {
        let low: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
        let mut out = Vec::new();
        let mut k = 0;
        while k < tokens.len() {
            for &id in &self.by_length {
                let m = &self.members[id];
                if m.iter().enumerate().all(|(i, t)| low.get(k + i) == Some(t)) {
                    out.push((k, id));
                    k += m.len() - 1;
                    break;
                }
            }
            k += 1;
        }
        out
    }

    /// The found words where the head prefers another member of the set. `vector_at(pos)`: the hidden vector at word pos's first
    /// piece, or None.
    pub fn candidates<'v>(&self, text: &str, words: &[Word], vector_at: &dyn Fn(usize) -> Option<&'v [f32]>) -> Result<Vec<SoundCandidate>, String> {
        let chars: Vec<char> = text.chars().collect();
        let tokens: Vec<String> = words.iter().map(|w| w.0.clone()).collect();
        let mut found = Vec::new();
        for (pos, shown) in self.find(&tokens) {
            let Some(vec) = vector_at(pos) else { continue };
            let k = self.set_of[shown];
            let allowed = &self.sets[k];
            let logits = self.net.run(vec)?;
            let probs = softmax(&allowed.iter().map(|&m| logits[m]).collect::<Vec<_>>());
            let mut best_at = 0;
            for (i, &p) in probs.iter().enumerate() {
                if p > probs[best_at] {
                    best_at = i;
                }
            }
            let best = allowed[best_at];
            if best == shown {
                continue;
            }
            let (start, end) = (words[pos].1, words[pos + self.members[shown].len() - 1].2);
            let mut replacement: String =
                self.members[best].iter().enumerate().map(|(n, t)| if t.starts_with('\'') || n == 0 { t.clone() } else { format!(" {t}") }).collect();
            if starts_upper_ascii(&slice(&chars, start, end)) {
                replacement = upper_first(&replacement);
            }
            found.push(SoundCandidate { start, end, replacement, p: probs[best_at], set: k });
        }
        Ok(found)
    }

    /// Candidates above their set's threshold that are safe to apply (easy_merge.sound_ok), as span edits.
    pub fn edits(&self, text: &str, cands: &[SoundCandidate]) -> Vec<Edit> {
        self.edits_with(text, cands, true)
    }

    /// `edits`; `names`: the rule "names" (a capitalized word in mid-sentence is left alone) is on.
    pub fn edits_with(&self, text: &str, cands: &[SoundCandidate], names: bool) -> Vec<Edit> {
        let chars: Vec<char> = text.chars().collect();
        cands
            .iter()
            .filter(|c| {
                if c.p < self.thresholds.get(&c.set).copied().unwrap_or(1.01) || hyphen_joined(&chars, c.start, c.end) {
                    return false;
                }
                let before = slice(&chars, 0, c.start);
                let before = before.trim_end_matches(js_space);
                let mid = before.chars().next_back().is_some_and(|last| !".!?:\"'\u{201C}\u{2018}(".contains(last)) && !before.ends_with("...");
                !(names && starts_upper_ascii(&slice(&chars, c.start, c.end)) && mid)
            })
            .map(|c| Edit { start: c.start, end: c.end, replacement: c.replacement.clone() })
            .collect()
    }
}

/// A possessive candidate (heads.js's object, same JSON keys).
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct PossessiveCandidate {
    pub start: usize,
    pub end: usize,
    pub word: String,
    #[serde(rename = "pKeep")]
    pub p_keep: f64,
    #[serde(rename = "pS")]
    pub p_s: f64,
    #[serde(rename = "pSp")]
    pub p_sp: f64,
}

/// The possessive head (heads.js `possessive`): keep / 's / s' for each -s word. Its guards need the spelling dictionary's
/// `known` and the inflected verb forms, which `edits` takes (grammar-engine.js turns this head on only with spelling.json).
pub struct Possessive {
    net: Network,
    stop: HashSet<String>,
    function: HashSet<String>,
    threshold: f64,
}

impl Possessive {
    pub fn from_doc(doc: &Value) -> Result<Possessive, String> {
        let net = Network::from_doc(doc)?;
        if net.k < 3 {
            return Err("head: the possessive head needs 3 outputs".into());
        }
        let threshold = match &doc["threshold"] {
            Value::Null => 1.01,
            v => v.as_f64().ok_or("head: \"threshold\" is not a number")?,
        };
        Ok(Possessive { net, stop: strings(&doc["stop"], "stop")?.into_iter().collect(), function: strings(&doc["function"], "function")?.into_iter().collect(), threshold })
    }

    fn candidate(&self, w: &str) -> bool {
        let low = w.to_lowercase();
        has(&LETTERS, w) && w.encode_utf16().count() >= 3 && low.ends_with('s') && !self.stop.contains(&low) && !(has(&UPPER, w) && !has(&LOWER, w))
    }

    pub fn candidates<'v>(&self, text: &str, words: &[Word], vector_at: &dyn Fn(usize) -> Option<&'v [f32]>) -> Result<Vec<PossessiveCandidate>, String> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        for (pos, (word, start, end)) in words.iter().enumerate() {
            if !self.candidate(word) || matches!(chars.get(*end), Some('\'' | '\u{2019}')) {
                continue;
            }
            let Some(vec) = vector_at(pos) else { continue };
            let p = softmax(&self.net.run(vec)?);
            out.push(PossessiveCandidate { start: *start, end: *end, word: word.clone(), p_keep: p[0], p_s: p[1], p_sp: p[2] });
        }
        Ok(out)
    }

    fn plausible(&self, chars: &[char], c: &PossessiveCandidate, best: u8, known: &dyn Fn(&str) -> bool, inflected: &HashSet<String>) -> bool {
        if !known(&c.word) || (best == 1 && !known(&drop_last(&c.word))) {
            return false;
        }
        let rest = slice(chars, c.end, chars.len());
        let Some(next) = NEXT_WORD.captures(&rest).ok().flatten().and_then(|c| c.get(1).map(|m| m.as_str().to_lowercase())) else { return false };
        !self.function.contains(&next) && !inflected.contains(&next)
    }

    /// The sure candidates that pass the guards, as span edits. `known`: the spelling dictionary's known(); `inflected`: verb forms
    /// other than the base, from verb-form-vocab.txt.
    pub fn edits(&self, text: &str, cands: &[PossessiveCandidate], known: &dyn Fn(&str) -> bool, inflected: &HashSet<String>) -> Vec<Edit> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        for c in cands {
            if has(&UPPER, &c.word) {
                continue; // a capital anywhere: heads.js tests word.slice(1) and the first letter
            }
            let best = if c.p_s >= c.p_sp { 1 } else { 2 };
            if c.p_s.max(c.p_sp) < self.threshold || !self.plausible(&chars, c, best, known, inflected) || hyphen_joined(&chars, c.start, c.end) {
                continue;
            }
            let replacement = if best == 1 { format!("{}'s", drop_last(&c.word)) } else { format!("{}'", c.word) };
            out.push(Edit { start: c.start, end: c.end, replacement });
        }
        out
    }
}

/// `w.slice(0, -1)` for a word ending in s.
fn drop_last(w: &str) -> String {
    let mut chars = w.chars();
    chars.next_back();
    chars.as_str().to_string()
}

/// tagger-engine.js's `read`, the punctuation head's input: the hidden vectors of a token list ("$START" first), or None.
pub trait ReadVectors {
    fn read(&mut self, tokens: &[String]) -> Result<Option<Vectors<'_>>, String>;
}

impl ReadVectors for Tagger {
    fn read(&mut self, tokens: &[String]) -> Result<Option<Vectors<'_>>, String> {
        self.read_vectors(tokens)
    }
}

/// The punctuation head as the run-on scorer (heads.js `punctScorer`, nitpicky_model/punct_head.py).
pub struct PunctHead {
    net: Network,
}

const WINDOW: usize = 60;
const OVERLAP: usize = 15;

impl PunctHead {
    pub fn from_doc(doc: &Value) -> Result<PunctHead, String> {
        let net = Network::from_doc(doc)?;
        if net.k != 4 {
            return Err("head: the punctuation head needs 4 outputs".into());
        }
        Ok(PunctHead { net })
    }

    fn probs(&self, words: &[String], reader: &mut dyn ReadVectors) -> Result<Vec<[f64; 4]>, String> {
        let tokens: Vec<String> = std::iter::once("$START".to_string()).chain(words.iter().cloned()).collect();
        let at = reader.read(&tokens)?;
        (0..words.len())
            .map(|k| match at.as_ref().and_then(|v| v.at(k)) {
                Some(v) => {
                    let p = softmax(&self.net.run(v)?);
                    Ok([p[0], p[1], p[2], p[3]])
                }
                None => Ok([1.0, 0.0, 0.0, 0.0]),
            })
            .collect()
    }

    /// The run-on scorer's contract (runons.rs): per word [p(none), p(comma), p(full stop), p(question)], read in overlapping
    /// windows of 60 words, each word scored in the window where it sits furthest from an edge.
    pub fn scores(&self, words: &[String], reader: &mut dyn ReadVectors) -> Result<Vec<[f64; 4]>, String> {
        if words.len() <= WINDOW {
            return self.probs(words, reader);
        }
        let mut out: Vec<Option<[f64; 4]>> = vec![None; words.len()];
        let mut start = 0;
        while start < words.len() {
            let part = self.probs(&words[start..(start + WINDOW).min(words.len())], reader)?;
            for (k, p) in part.into_iter().enumerate() {
                if out[start + k].is_none() || k >= OVERLAP / 2 {
                    out[start + k] = Some(p);
                }
            }
            if start + WINDOW >= words.len() {
                break;
            }
            start += WINDOW - OVERLAP;
        }
        Ok(out.into_iter().map(|p| p.expect("the windows cover every word")).collect())
    }
}

/// The heads in a model folder (grammar-engine.js's head-*.json files), each None when its file is absent.
pub struct Heads {
    pub sound: Option<SoundAlike>,
    pub possessive: Option<Possessive>,
    pub punct: Option<PunctHead>,
}

fn head<T>(dir: &Path, name: &str, make: fn(&Value) -> Result<T, String>) -> Result<Option<T>, String> {
    let path = dir.join(format!("head-{name}.json"));
    if !path.exists() {
        return Ok(None);
    }
    make(&read_json(&path)?).map(Some).map_err(|e| format!("{}: {e}", path.display()))
}

impl Heads {
    /// Absent files are None; a file that is there but unreadable or malformed is an error.
    pub fn try_load(model_dir: &Path) -> Result<Heads, String> {
        Ok(Heads {
            sound: head(model_dir, "soundalike", SoundAlike::from_doc)?,
            possessive: head(model_dir, "possessive", Possessive::from_doc)?,
            punct: head(model_dir, "punct", PunctHead::from_doc)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_heads_are_none_and_bad_base64_is_an_error() {
        let heads = Heads::try_load(Path::new("no-such-folder")).unwrap();
        assert!(heads.sound.is_none() && heads.possessive.is_none() && heads.punct.is_none());
        assert_eq!(floats("AACAPwAAAMA=").unwrap(), vec![1.0, -2.0]);
        assert!(floats("AAAA").is_err()); // 3 bytes
        assert!(floats("AA=A").is_err());
    }
}
