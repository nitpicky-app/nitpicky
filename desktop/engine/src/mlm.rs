//! The masked-LM check: a port of nitpicky_eval/everyday_mlm.py's ADOPTED setting (BF1: RWD1 over MP1 over CHOSEN, `keep` 0.98, the
//! insert pass) read through nitpicky_eval/bm1.py's gates (same outputs, far fewer MLM rows): `free_spans`, `candidates`, `propose`,
//! `mp_blocks` and `apply_decisions`, with distilroberta-base (`mlm.f16.onnx` / `mlm.onnx`) as the language model and the real-word slip
//! detector RWD1 (`detector.f16.onnx` / `detector.onnx`). It runs on the writer's text and the text the sentence stage made of it:
//!
//! - Real-word slips: a free lowercase word (the sentence stage left it; not a handle, link, code or quote) is masked; candidates are
//!   lexicon words one or two edits away (spelling.json's channel lexicon) plus the sound-alike sets. Each candidate is scored as the sum
//!   of its pieces' log-probabilities, the word the same way; with the channel prior it must beat the original by a margin. A dictionary
//!   word is looked at only where the detector says it may be a slip (`rw_gate`) and the main tagger doesn't keep it (`keep`).
//! - Missing words: one mask at each gap between two free words; the likeliest word of a closed list must reach `p_ins` and the
//!   neighbours' masked scores must rise by `d_ins` with it in.
//!
//! Order a port must keep (propose's docstring): each word's candidates are cut to the 20 best by MLM score BEFORE the filters
//! (cand_min, max_d, min_len, dialect_swap), so a candidate ranked 21st never fires even when those above it are filtered out.
//! nitpicky_model/test_mlm_parity.py (--rust) holds it to the Python caches (runs/mc2-mlm.json, runs/mc2-rw.json) and runs/ship.desk.*.mlm.json.
//! Positions are characters. Not ported: the BROWSER knobs (`ins: false`), the gap pass and the insert head (off in ADOPTED).
use crate::rules::Sw;
use crate::bpe::{Bpe, TextPieces};
use crate::diff::matching_blocks;
use crate::spell::{osa_within, risky, Spell};
use crate::tagger::{open_session, ort_err, read_json};
use fancy_regex::Regex;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

const CLOSED: [&str; 19] = ["to", "a", "an", "the", "want", "is", "are", "was", "be", "have", "of", "for", "it", "I", "you", "that", "and", "in", "on"];
const MAX_K: usize = 3; // pieces a candidate may have
const INS_FLOOR: f64 = 0.02; // an insert is looked at (neighbour passes) only from this probability
const WINDOW: usize = 200; // tokens either side of a slot in long texts
const BEST: usize = 20; // candidates kept per word, before the filters
const BATCH: usize = 64;
// Cost bounds. The insert pass costs one MLM row per gap, each as long as the text, and a message is checked
// again at every pause, so the work is bounded by size, not by how the writer's text happens to look:
const SHORT_MAX: usize = 140; // pieces: up to this a message is read whole, as in Python (dev's longest text has 132); longer ones in paragraphs and without inserts
const PASS_WORK: usize = 3_000; // MLM input pieces after which one call stops and says there is `more` (under a second at 4 threads); the next call goes on from there
const UNIT_WORK: usize = 12_000; // what one paragraph may cost (about 3 s); a unit over it (a wall of unknown words) is never read
const UNIT_CHARS: usize = 800; // a longer paragraph is read in pieces of at most this many characters, cut at sentence ends (about SHORT_MAX pieces, the length Python was tuned on)
const WHOLE_WORK: usize = 4_000; // a message read whole may cost this (about 1 s; dev's most is 1,035): over it, no word reads
const PIECE_WORK: usize = 6; // what each piece of a unit costs before any MLM row: the detector pass and the candidate search, measured as 6 MLM pieces
// ponytail: the insert pass is one full-length MLM row per gap plus four per gap above the floor, and Checker::check runs the stage before it returns,
// so a message stalls the app while it runs: 1,500 pieces of gap rows is about 1 s in all (measured 0.5 to 0.9 s on texts missing a third of their small
// words; it is 0.0004 to 0.0006 s a piece with its second stage). A longer message loses the pass. Upgrade: an async desktop stage, then the cap can go up.
const INS_WORK: usize = 1_500; // the insert pass's first rows (one per gap, as long as the text) may cost this many pieces, else it is left out
const CANDS_MAX: usize = 5_000; // words whose candidates are kept (a cache only: about 13 KB a word, so about 65 MB at most in a long-running app)
const MEMO_MAX: usize = 200; // paragraphs whose reads are kept (at least: `memo_cap` keeps every paragraph of the message at hand), so an edit in a long message runs only its own paragraph again
const QUOTES: [char; 6] = ['"', '\'', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}'];
// US/GB spelling rules (everyday_mlm.VARIANTS): two words one rule apart, one of them in only one dialect's list
const VARIANTS: [(&str, &str); 13] = [("our", "or"), ("re", "er"), ("is", "iz"), ("ys", "yz"), ("ll", "l"), ("c", "s"), ("mme", "m"), ("ogue", "og"),
                                      ("ae", "e"), ("oe", "e"), ("ey", "y"), ("y", "i"), ("t", "ed")];

/// everyday_mlm's knobs (DEFAULT over CHOSEN over MP1 over RWD1 over BF1: `ADOPTED`). `starts` (Title-case words) is off, `plural` on.
#[derive(Debug, Clone, Copy)]
pub struct Knobs {
    pub t_real: f64,
    pub t_unknown: f64,
    pub w_ch: f64,
    pub cand_min: f64,
    pub max_d: usize,
    pub min_len: usize,
    pub p_ins: f64,
    pub d_ins: f64,
    pub acronym: usize,
    pub t_risky: f64,
    pub t_d2: f64,
    pub rw_gate: f64,
    pub rw_hi: f64,
    pub rw_t: f64,
    pub keep: f64,
    /// BROWSER's `ins: false`: no insert pass (and none of its model rows).
    pub ins: bool,
}

/// everyday_mlm.ADOPTED = BF1, the desktop's setting (the insert pass on).
pub const ADOPTED: Knobs = Knobs { t_real: 8.0, t_unknown: 5.0, w_ch: 1.0, cand_min: 10.0, max_d: 2, min_len: 2, p_ins: 0.2, d_ins: 15.0, acronym: 3, t_risky: 9.0,
                                   t_d2: 7.0, rw_gate: 0.02, rw_hi: 0.1, rw_t: 2.0, keep: 0.98, ins: true };

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad built-in pattern {pattern}: {e}"))
}
static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{Nl}\p{No}]+(?:'[\p{L}\p{Nl}\p{No}]+)?"));
static QUOTED: LazyLock<Regex> = LazyLock::new(|| re("\"[^\"\\n]*\"|\u{201C}[^\u{201D}\\n]*\u{201D}"));
static URL: LazyLock<Regex> = LazyLock::new(|| re(r"\S*://\S+|www\.\S+|\S+@\S+\.[\p{L}\p{N}_]+"));
static CODE: LazyLock<Regex> = LazyLock::new(|| re(r"`[^`]*`"));
static LOWER: LazyLock<Regex> = LazyLock::new(|| re(r"^[a-z]+(?:'[a-z]+)?$"));

fn found(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

/// A text with its characters, for slicing by character position, and what `skipped` reads of it (inline code and links).
pub(crate) struct Text {
    pub(crate) chars: Vec<char>,
    code: Vec<(usize, usize)>,
    urls: Vec<(usize, usize)>,
    /// Rule toggles: which guards `skipped` applies (the defaults: all of them).
    sw: Sw,
}

/// The character spans of a regex's matches in `text`.
fn spans_of(re: &Regex, text: &str) -> Vec<(usize, usize)> {
    let (mut out, mut byte, mut at) = (Vec::new(), 0, 0);
    for m in re.find_iter(text).map_while(Result::ok) {
        at += text[byte..m.start()].chars().count();
        let n = m.as_str().chars().count();
        out.push((at, at + n));
        at += n;
        byte = m.end();
    }
    out
}

impl Text {
    pub(crate) fn new(text: &str) -> Text {
        Text::with(text, Sw::default())
    }

    pub(crate) fn with(text: &str, sw: Sw) -> Text {
        Text { chars: text.chars().collect(), code: spans_of(&CODE, text), urls: spans_of(&URL, text), sw }
    }

    pub(crate) fn slice(&self, a: usize, b: usize) -> String {
        self.chars[a.min(self.chars.len())..b.min(self.chars.len())].iter().collect()
    }

    fn ascii_digit(c: Option<&char>) -> bool {
        c.is_some_and(char::is_ascii_digit)
    }

    /// everyday_mlm.skipped: handles, tags, paths, links, inline code, quoted words, chat words, digits or identifiers glued on, dialect
    /// apostrophes. (Python's isdigit / isalnum for a neighbour outside ASCII are Unicode's; here ASCII digits and `is_alphanumeric`.)
    fn skipped(&self, skip: &HashSet<String>, s: usize, e: usize) -> bool {
        let w = self.slice(s, e);
        let on = &self.sw; // rule toggles: each guard can be switched off alone (everyday_mlm.skipped)
        if on.chat_words && skip.contains(&w.to_lowercase()) || !w.is_ascii() {
            return true;
        }
        if on.inline_code && self.code.iter().any(|&(a, b)| a <= s && s < b) || on.identifiers && self.urls.iter().any(|&(a, b)| a <= s && s < b) {
            return true;
        }
        if on.quoted && s > 0 && QUOTES.contains(&self.chars[s - 1]) && self.chars.get(e).is_some_and(|c| QUOTES.contains(c)) {
            return true;
        }
        let before = s.checked_sub(1).map(|i| self.chars[i]);
        let (a0, a1) = (self.chars.get(e), self.chars.get(e + 1));
        on.identifiers && (before.is_some_and(|b| "@#/\\.:_-".contains(b) || b.is_ascii_digit()) || Text::ascii_digit(a0) || a0 == Some(&'_')
            || (a0.is_some_and(|a| "@/.-".contains(*a)) && a1.is_some_and(|a| a.is_alphanumeric())))
            || on.dropped_g && a0.is_some_and(|a| *a == '\'' || *a == '\u{2019}')
    }
}

/// everyday_mlm.free_spans: the words of `std` the sentence stage didn't change, as spans in `std`, and the insert slots between two
/// such words, [(left span, right span)]. A slot is ONE space in std and in src (no newlines or space runs), passes `skipped` on both
/// words, and is outside quotes.
pub(crate) fn free_spans(src: &str, std: &str, t: &Text, skip: &HashSet<String>) -> (Vec<(usize, usize)>, Vec<Gap>) {
    let (a, b) = (spans_of(&WORD, src), spans_of(&WORD, std));
    let src_chars: Vec<char> = src.chars().collect();
    let words = |chars: &[char], spans: &[(usize, usize)]| spans.iter().map(|&(s, e)| chars[s..e].iter().collect::<String>()).collect::<Vec<_>>();
    let (aw, bw) = (words(&src_chars, &a), words(&t.chars, &b));
    let blocks = matching_blocks(&aw, &bw);
    let quoted = spans_of(&QUOTED, std);
    let mut free = Vec::new();
    let mut gaps = Vec::new();
    for &(i, j, n) in &blocks {
        free.extend((0..n).map(|k| b[j + k]));
        for k in 0..n.saturating_sub(1) {
            let (sl, l, sr, r) = (a[i + k], b[j + k], a[i + k + 1], b[j + k + 1]);
            let one_space = |c: &[char], x: usize, y: usize| y == x + 1 && c[x] == ' ';
            if one_space(&t.chars, l.1, r.0) && one_space(&src_chars, sl.1, sr.0) && !t.skipped(skip, l.0, l.1) && !t.skipped(skip, r.0, r.1)
                && !quoted.iter().any(|&(q0, q1)| q0 < l.1 && r.0 < q1) {
                gaps.push((l, r));
            }
        }
    }
    (free, gaps)
}

/// What a word is to the check (propose's `cls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Real,
    Unknown,
}

/// A candidate: the word as written in the text's case, its MLM score, edits from the original, channel log-probability and web count
/// (propose's [c, m, d, ch, f]).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cand(pub String, pub f64, pub usize, pub f64, pub f64);

/// One word the check read: its place, class, MLM score, the 20 best candidates that beat it, and the detector's slip probability.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub s: usize,
    pub e: usize,
    pub w: String,
    pub cls: Class,
    pub orig: f64,
    pub cands: Vec<Cand>,
    pub rw: Option<f64>,
}

/// A closed-list word the MLM would put in the slot before the word that starts at `pos`, and the neighbours' score rise with it in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Insert {
    pub pos: usize,
    pub w: String,
    pub lp: f64,
    pub delta: f64,
}

/// What `Mlm::run` did to a text: the text after the MLM's decisions, and the words and slots it read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub text: String,
    pub reads: Vec<Item>,
    pub ins: Vec<Insert>,
    /// What this call's own reads cost, in MLM input pieces (units kept in the memo cost nothing), and how many units are too costly ever to be read.
    pub work: usize,
    pub skipped: usize,
    /// The call stopped at PASS_WORK with units left: call again with the same text for the rest.
    pub more: bool,
}

/// What one unit (a short message, or a paragraph of a long one) came to: its reads and inserts (positions in the unit) and what they
/// cost (PIECE_WORK a piece, plus the MLM input pieces of its word reads). Kept per paragraph in `Mlm::memo`.
#[derive(Debug, Clone)]
struct Unit {
    reads: Vec<Item>,
    ins: Vec<Insert>,
    work: usize,
    /// Too costly to read (over UNIT_WORK): `work` is what it would have cost (the pieces' share, plus the rows once planned), nothing was read.
    unrun: bool,
}

/// How many paragraphs a memo keeps for a message of `paragraphs`: every one of them (and 10 more), at least MEMO_MAX, so a long message
/// checked again reads none of them again.
pub(crate) fn memo_cap(paragraphs: usize) -> usize {
    MEMO_MAX.max(paragraphs + 10)
}

/// A cache of the units' results by key (the paragraph and the free words and slots in it) that keeps the `cap` most recently used.
#[derive(Debug)]
pub(crate) struct Lru<V> {
    map: HashMap<String, (V, u64)>,
    tick: u64,
}

impl<V> Default for Lru<V> {
    fn default() -> Self {
        Lru { map: HashMap::new(), tick: 0 }
    }
}

impl<V: Clone> Lru<V> {
    /// The value for `key`, now the most recently used.
    pub(crate) fn get(&mut self, key: &str) -> Option<V> {
        self.tick += 1;
        let tick = self.tick;
        self.map.get_mut(key).map(|e| {
            e.1 = tick;
            e.0.clone()
        })
    }

    /// Keeps `value` for `key` as the most recently used, and drops the least recently used past `cap`.
    pub(crate) fn insert(&mut self, key: String, value: V, cap: usize) {
        self.tick += 1;
        self.map.insert(key, (value, self.tick));
        while self.map.len() > cap {
            let Some(old) = self.map.iter().min_by_key(|(_, e)| e.1).map(|(k, _)| k.clone()) else { break };
            self.map.remove(&old);
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

/// The check's memo: the units' results, and `Data::candidates` by lowercase word (a lexicon search each; a message's words repeat, and so do
/// its checks), emptied past CANDS_MAX.
#[derive(Default)]
struct Memo {
    units: Lru<Unit>,
    cands: HashMap<String, Vec<(String, usize)>>,
}

/// Lists the check needs beyond spelling.json (mlm.json; nitpicky_model/export_spelling.py --mlm).
pub struct Data {
    pub(crate) skip: HashSet<String>,
    sound: Vec<Vec<String>>,
    us_only: HashSet<String>,
    gb_only: HashSet<String>,
}

impl Data {
    pub fn from_json(v: &Value) -> Result<Data, String> {
        let list = |key: &str| -> Result<Vec<String>, String> {
            v[key].as_array().and_then(|a| a.iter().map(|w| w.as_str().map(String::from)).collect()).ok_or_else(|| format!("mlm.json: \"{key}\" is missing or not a list of strings"))
        };
        let sound = v["sound"].as_array().and_then(|a| a.iter().map(|g| g.as_array()?.iter().map(|w| w.as_str().map(String::from)).collect()).collect())
            .ok_or("mlm.json: \"sound\" is missing or not a list of lists of strings")?;
        Ok(Data { skip: list("skip")?.into_iter().collect(), sound, us_only: list("us_only")?.into_iter().collect(), gb_only: list("gb_only")?.into_iter().collect() })
    }

    /// everyday_mlm.variant: two words one VARIANTS rule apart.
    fn variant(w: &str, c: &str) -> bool {
        VARIANTS.iter().any(|&(a, b)| [(a, b), (b, a)].iter().any(|&(x, y)| w.match_indices(x).any(|(i, _)| format!("{}{}{}", &w[..i], y, &w[i + x.len()..]) == c)))
    }

    /// everyday_mlm.dialect_swap: a dialect-only word changed to anything outside its dialect, or one member of a US/GB variant pair
    /// into the other.
    fn dialect_swap(&self, w: &str, c: &str) -> bool {
        let (w, c) = (w.to_lowercase(), c.to_lowercase());
        let (us, gb) = (&self.us_only, &self.gb_only);
        (gb.contains(&w) && !gb.contains(&c)) || (us.contains(&w) && !us.contains(&c))
            || ((us.contains(&w) || gb.contains(&w) || us.contains(&c) || gb.contains(&c)) && Data::variant(&w, &c))
    }

    /// everyday_mlm.candidates: lexicon words within 2 edits of `w` (OSA), plus w's sound-alikes, with their distance from `w`.
    fn candidates(&self, spell: &Spell, w: &str) -> Vec<(String, usize)> {
        let mut found: Vec<&str> = spell.lexicon_near(&w.replace('\'', ""), 2);
        for group in self.sound.iter().filter(|g| g.iter().any(|x| x == w)) {
            found.extend(group.iter().filter(|c| !c.contains(' ')).map(String::as_str));
        }
        let mut seen = HashSet::new();
        found.retain(|c| *c != w && seen.insert(*c));
        found.into_iter().map(|c| (c.to_string(), osa_within(w.as_bytes(), c.as_bytes(), w.len().max(c.len())))).collect()
    }

    /// everyday_mlm.mp_blocks: the precision blocks on a word's best candidate `c` (margin `gap`, `d` edits).
    fn mp_blocks(item: &Item, gap: f64, c: &str, d: usize, k: &Knobs) -> bool {
        let w = item.w.to_lowercase();
        let c = c.to_lowercase();
        (k.acronym > 0 && item.w.chars().all(|ch| !ch.is_uppercase()) && w.chars().count() <= k.acronym && !w.contains(['a', 'e', 'i', 'o', 'u', 'y']))
            || w == format!("{c}es") || (w == format!("{c}s") && !w.ends_with("ss"))
            || (gap < k.t_risky && risky(&w, &c))
            || (item.cls == Class::Unknown && d >= 2 && gap < k.t_d2)
    }
}

/// everyday_mlm.propose's `sorted(better, key=lambda x: -x[1])[:20]`: stable, so candidates with exactly the same score stay in the order they
/// came in (Python's dict order: the lexicon's, then the sound-alikes'), not in name order.
fn reads_best(better: &mut Vec<Cand>) {
    better.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    better.truncate(BEST);
}

/// everyday_mlm.windowed: `ids` with tokens a..b replaced by `fill`, cut to WINDOW tokens either side in long texts (<s> and </s> kept).
pub(crate) fn windowed(ids: &[i64], a: usize, b: usize, fill: &[i64]) -> Vec<i64> {
    let seq: Vec<i64> = ids[..a].iter().chain(fill).chain(&ids[b..]).copied().collect();
    if seq.len() <= 512 {
        return seq;
    }
    let (lo, hi) = (a.saturating_sub(WINDOW).max(1), (seq.len() - 1).min(a + fill.len() + WINDOW));
    std::iter::once(ids[0]).chain(seq[lo..hi].iter().copied()).chain(std::iter::once(ids[ids.len() - 1])).collect()
}

/// The units a long text is read in, as character ranges: what lies between line breaks (a run of \n and \r), blank ones left out, and a
/// paragraph over UNIT_CHARS in pieces of at most that, cut after a sentence's end (else at a space, else where the limit falls).
pub(crate) fn paragraphs(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in chars.iter().chain(std::iter::once(&'\n')).enumerate() {
        if *c == '\n' || *c == '\r' {
            while i - start > UNIT_CHARS {
                let spaces = || (start + 1..start + UNIT_CHARS).rev().filter(|&j| chars[j] == ' ');
                let cut = spaces().find(|&j| matches!(chars[j - 1], '.' | '!' | '?')).or_else(|| spaces().next()).unwrap_or(start + UNIT_CHARS);
                out.push((start, cut));
                start = cut;
            }
            out.push((start, i));
            start = i + 1;
        }
    }
    out.retain(|&(a, b)| chars[a..b].iter().any(|c| !c.is_whitespace()));
    out
}

/// Whether the insert pass's gap rows (their lengths) cost no more than INS_WORK pieces; else the pass is left out.
fn inserts_fit(rows: impl Iterator<Item = usize>) -> bool {
    rows.sum::<usize>() <= INS_WORK
}

/// The token span (first, one past the last; `ids` has <s> in front) of each word (s, e), for the words the tokens cover exactly. `offsets`:
/// Bpe::encode_text's trimmed character offsets.
pub(crate) fn token_spans(offsets: &[(usize, usize)], words: &[(usize, usize)]) -> HashMap<(usize, usize), (usize, usize)> {
    let mut span = HashMap::new();
    for &(s, e) in words {
        let first = offsets.partition_point(|&(_, b)| b <= s);
        let toks: Vec<usize> = (first..offsets.len()).take_while(|&i| offsets[i].0 < e).filter(|&i| offsets[i].1 > offsets[i].0 && s < offsets[i].1).collect();
        if let (Some(&a), Some(&b)) = (toks.first(), toks.last()) {
            if offsets[a].0 == s && offsets[b].1 == e {
                span.insert((s, e), (a + 1, b + 2));
            }
        }
    }
    span
}

/// One sequence for the MLM and the (mask index, token) log-probabilities wanted from it.
pub(crate) struct Job {
    pub(crate) seq: Vec<i64>,
    pub(crate) want: Vec<(usize, i64)>,
}

/// An insert slot: the position of the word after it, its two neighbours' token spans, and the index of the job asking the closed list.
pub(crate) type GapItem = (usize, (usize, usize), (usize, usize), usize);

/// An insert slot between two free words: (left span, right span), spans as (start, end) in characters.
pub(crate) type Gap = ((usize, usize), (usize, usize));

/// A word propose reads: its span, its class and its candidates (word, edits from the original).
pub(crate) type ReadWord = ((usize, usize), Class, Vec<(String, usize)>);

/// A candidate's plan in propose: (word, edits, its pieces, (job, offset of its wanted values in that job)).
pub(crate) type CandPlan = (String, usize, Vec<i64>, (usize, usize));

pub struct Mlm {
    mlm: Mutex<Session>,
    detector: Mutex<Session>,
    pub(crate) bpe: Bpe,
    pub(crate) mask: i64,
    pad: i64,
    pub(crate) data: Data,
    memo: Mutex<Memo>,
    /// Model runs made so far (the MLM's and the detectors'): what a test reads to see that a check was answered from the memo.
    calls: AtomicUsize,
}

/// A short key for the guards in force (a memoed unit holds only for the same ones).
fn sw_key(sw: Sw) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sw.hash(&mut h);
    h.finish()
}

/// Said once per process (a check at every pause must not repeat it).
static NO_CHANNEL_SAID: AtomicBool = AtomicBool::new(false);

/// Whether the MLM has to stay off because spelling.json carries no channel flag (its lexicon is where the candidates come from: without it
/// every word would be read with no candidates, silently finding nothing). Says so once on `said`.
fn channel_off(spell: &Spell, said: &AtomicBool) -> bool {
    if spell.data_flags().channel {
        return false;
    }
    if !said.swap(true, Ordering::Relaxed) {
        eprintln!("MLM off: spelling.json has no channel lexicon");
    }
    true
}

/// A graph's file in the folder: the fp16 one when there, else the fp32 one.
pub(crate) fn graph(folder: &Path, name: &str) -> Option<std::path::PathBuf> {
    [format!("{name}.f16.onnx"), format!("{name}.onnx")].iter().map(|f| folder.join(f)).find(|p| p.exists())
}

impl Mlm {
    /// The check from a model folder: `mlm.f16.onnx` (or `mlm.onnx`, fp32), `detector.f16.onnx` (or `detector.onnx`), `mlm.json` and
    /// `mlm-tokenizer.json`. Ok(None) when the folder has neither graph (the layer is off); an error when it has one but not
    /// the rest, or one that fails to load. `threads`: ONNX Runtime's intra-op threads per session.
    pub fn load(folder: &Path, threads: usize) -> Result<Option<Mlm>, String> {
        let (m, d) = (graph(folder, "mlm"), graph(folder, "detector"));
        if m.is_none() && d.is_none() {
            return Ok(None);
        }
        let (m, d) = (m.ok_or("detector graph without mlm.f16.onnx / mlm.onnx")?, d.ok_or("mlm graph without detector.f16.onnx / detector.onnx")?);
        let bpe = Bpe::try_load(&read_json(&folder.join("mlm-tokenizer.json"))?)?;
        let data = Data::from_json(&read_json(&folder.join("mlm.json"))?)?;
        let id = |name: &str| bpe.special_id(name).ok_or_else(|| format!("mlm-tokenizer.json has no {name} token"));
        let (mask, pad) = (id("<mask>")?, id("<pad>")?);
        Ok(Some(Mlm { mlm: Mutex::new(open_session(&m, threads)?), detector: Mutex::new(open_session(&d, threads)?), bpe, mask, pad, data, memo: Mutex::default(), calls: AtomicUsize::new(0) }))
    }

    /// The MLM's log-probabilities: per job the values asked of it, in order. Sequences are batched by length, BATCH at a time.
    pub(crate) fn run(&self, jobs: &[Job]) -> Result<Vec<Vec<f32>>, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let mut order: Vec<usize> = (0..jobs.len()).collect();
        order.sort_by_key(|&i| jobs[i].seq.len());
        let mut out = vec![Vec::new(); jobs.len()];
        let mut session = self.mlm.lock().map_err(|_| "the MLM session is poisoned".to_string())?;
        for batch in order.chunks(BATCH) {
            let width = batch.iter().map(|&i| jobs[i].seq.len()).max().unwrap_or(0);
            let (mut ids, mut att) = (vec![self.pad; batch.len() * width], vec![0i64; batch.len() * width]);
            let (mut rows, mut cols, mut first) = (Vec::new(), Vec::new(), Vec::new()); // the masks, row-major; each sequence's first
            for (r, &i) in batch.iter().enumerate() {
                first.push(rows.len());
                for (c, &t) in jobs[i].seq.iter().enumerate() {
                    ids[r * width + c] = t;
                    att[r * width + c] = 1;
                    if t == self.mask {
                        rows.push(r as i64);
                        cols.push(c as i64);
                    }
                }
            }
            let m = rows.len();
            let inputs = ort::inputs![
                "input_ids" => Tensor::from_array(([batch.len(), width], ids)).map_err(ort_err)?,
                "attention_mask" => Tensor::from_array(([batch.len(), width], att)).map_err(ort_err)?,
                "rows" => Tensor::from_array(([m], rows)).map_err(ort_err)?,
                "cols" => Tensor::from_array(([m], cols)).map_err(ort_err)?,
            ];
            let result = session.run(inputs).map_err(ort_err)?;
            let value = result.get("logprobs").ok_or("the MLM graph has no \"logprobs\" output")?;
            let (shape, lp) = value.try_extract_tensor::<f32>().map_err(ort_err)?;
            let vocab = match shape[..] {
                [n, v] if n == m as i64 && v > 0 => v as usize,
                _ => return Err(format!("logprobs: shape {:?}, expected [{m}, vocabulary]", &shape[..])),
            };
            for (r, &i) in batch.iter().enumerate() {
                let masks = first.get(r + 1).copied().unwrap_or(m) - first[r];
                out[i] = jobs[i].want.iter().map(|&(j, t)| {
                    assert!(j < masks, "a job asked for mask {j} of {masks}");
                    lp[(first[r] + j) * vocab + t as usize]
                }).collect();
            }
        }
        Ok(out)
    }

    /// everyday_mlm.rw_probs: the detector's slip probability at each word span's first piece (one forward, 512 pieces at most);
    /// spans past the cut are left out.
    fn detect(&self, text: &str, spans: &[(usize, usize)]) -> Result<HashMap<(usize, usize), f64>, String> {
        self.detect_with(&self.detector, text, spans)
    }

    /// `detect` with another token classifier of the same shape (MC8's gap detector, mc8.rs): the probability at each span's first piece.
    pub(crate) fn detect_with(&self, detector: &Mutex<Session>, text: &str, spans: &[(usize, usize)]) -> Result<HashMap<(usize, usize), f64>, String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let chars: Vec<char> = text.chars().collect();
        let enc = self.bpe.encode_text(text);
        let n = enc.ids.len().min(510);
        let (cls, sep) = self.bpe.cls_sep();
        let ids: Vec<i64> = std::iter::once(cls).chain(enc.ids[..n].iter().copied()).chain(std::iter::once(sep)).collect();
        let mut at: HashMap<usize, usize> = HashMap::new();
        for (i, &(a, _)) in enc.offsets[..n].iter().enumerate().filter(|(_, (a, b))| b > a) {
            at.entry(if chars.get(a) == Some(&' ') { a + 1 } else { a }).or_insert(i + 1);
        }
        let len = ids.len();
        let inputs = ort::inputs![
            "input_ids" => Tensor::from_array(([1, len], ids)).map_err(ort_err)?,
            "attention_mask" => Tensor::from_array(([1, len], vec![1i64; len])).map_err(ort_err)?,
        ];
        let mut session = detector.lock().map_err(|_| "the detector session is poisoned".to_string())?;
        let result = session.run(inputs).map_err(ort_err)?;
        let value = result.get("p").ok_or("the detector graph has no \"p\" output")?;
        let (shape, p) = value.try_extract_tensor::<f32>().map_err(ort_err)?;
        if shape[..] != [1, len as i64] {
            return Err(format!("p: shape {:?}, expected [1, {len}]", &shape[..]));
        }
        Ok(spans.iter().filter_map(|&(s, e)| at.get(&s).map(|&i| ((s, e), (f64::from(p[i]) * 1e5).round() / 1e5))).collect())
    }

    /// How many times a model has run for this check so far (the MLM's graph and the detectors').
    pub fn model_calls(&self) -> usize {
        self.calls.load(Ordering::Relaxed)
    }

    /// `Data::candidates`, from the memo when the word was looked up before.
    fn candidates(&self, spell: &Spell, w: &str) -> Vec<(String, usize)> {
        if let Some(c) = self.memo.lock().ok().and_then(|m| m.cands.get(w).cloned()) {
            return c;
        }
        let c = self.data.candidates(spell, w);
        if let Ok(mut m) = self.memo.lock() {
            if m.cands.len() >= CANDS_MAX {
                m.cands.clear();
            }
            m.cands.insert(w.to_string(), c.clone());
        }
        c
    }

    /// bm1.pre_class: the word's class if the MLM could still change it, judged before the MLM (propose's classes, apply_decisions'
    /// candidate filters and MP1's acronym block), with its candidates; else None.
    fn pre_class(&self, spell: &Spell, t: &Text, s: usize, e: usize) -> Option<(Class, Vec<(String, usize)>)> {
        let k = ADOPTED;
        let w = t.slice(s, e);
        let cls = if found(&LOWER, &w) && spell.known(&w) { Class::Real } else if found(&LOWER, &w) { Class::Unknown } else { return None };
        if w.chars().count() < 2.max(k.min_len) || t.skipped(&self.data.skip, s, e) || spell.term(&w) || spell.irregular(&w) {
            return None;
        }
        if k.acronym > 0 && w.chars().count() <= k.acronym && !w.contains(['a', 'e', 'i', 'o', 'u', 'y']) {
            return None;
        }
        let cands = self.candidates(spell, &w.to_lowercase());
        cands.iter().any(|(c, d)| spell.count(c) >= k.cand_min && *d <= k.max_d && !self.data.dialect_swap(&w, c)).then_some((cls, cands))
    }

    /// everyday_mlm.propose for the words `read` (their classes and candidates from pre_class), and the closed-list inserts at `gaps`.
    // run_unit is its only caller and passes these inputs as they are; a params struct would only move them.
    #[allow(clippy::too_many_arguments)]
    fn propose(&self, spell: &Spell, text: &str, words: &[(usize, usize)], gaps: &[Gap],
               read: &[ReadWord], has_caps: bool, inserts: bool, left: usize) -> Result<Unit, String> {
        let t = Text::new(text);
        let TextPieces { ids: pieces, offsets, lead: leads } = self.bpe.encode_text(text);
        let (cls_id, sep_id) = self.bpe.cls_sep();
        let ids: Vec<i64> = std::iter::once(cls_id).chain(pieces).chain(std::iter::once(sep_id)).collect();
        let lead = |i: usize| (1..=offsets.len()).contains(&i) && leads[i - 1]; // i: a token's index in `ids`
        let span = token_spans(&offsets, words);
        let mut cache: HashMap<String, Vec<i64>> = HashMap::new();
        let mut encode = |s: &str| cache.entry(s.to_string()).or_insert_with(|| self.bpe.encode_plain(s)).clone();
        // a word read: where its original pieces' and each candidate's wanted values sit, as (job, offset into the job's values)
        struct Real {
            s: usize,
            e: usize,
            w: String,
            cls: Class,
            orig: Vec<i64>,
            orig_at: (usize, usize),
            cands: Vec<CandPlan>,
        }
        let mut jobs: Vec<Job> = Vec::new();
        let mut real: Vec<Real> = Vec::new();
        for &((s, e), cls, ref cands) in read {
            let Some(&(a, b)) = span.get(&(s, e)) else { continue };
            let lead_space = if lead(a) { " " } else { "" };
            let mut cs: Vec<CandPlan> = Vec::new();
            for (c, d) in cands {
                let p = encode(&format!("{lead_space}{c}"));
                if p.len() <= MAX_K {
                    cs.push((c.clone(), *d, p, (0, 0)));
                }
            }
            let mut ks: Vec<usize> = std::iter::once(b - a).chain(cs.iter().map(|c| c.2.len())).collect();
            ks.sort_unstable();
            ks.dedup();
            let mut item = Real { s, e, w: t.slice(s, e), cls, orig: ids[a..b].to_vec(), orig_at: (0, 0), cands: cs };
            for k in ks {
                let mut want: Vec<(usize, i64)> = Vec::new();
                if k == b - a {
                    item.orig_at = (jobs.len(), want.len());
                    want.extend(item.orig.iter().enumerate().map(|(j, &t)| (j, t)));
                }
                for c in item.cands.iter_mut().filter(|c| c.2.len() == k) {
                    c.3 = (jobs.len(), want.len());
                    want.extend(c.2.iter().enumerate().map(|(j, &t)| (j, t)));
                }
                jobs.push(Job { seq: windowed(&ids, a, b, &vec![self.mask; k]), want });
            }
            real.push(item);
        }
        let work: usize = jobs.iter().map(|j| j.seq.len()).sum();
        if work > left {
            return Ok(Unit { reads: Vec::new(), ins: Vec::new(), work, unrun: true });
        }
        // the closed list's one-piece words (an "I" only in a text with a capital)
        let closed: Vec<(&str, i64)> = CLOSED.iter().filter_map(|&w| {
            let p = encode(&format!(" {w}"));
            (p.len() == 1 && (w != "I" || has_caps)).then_some((w, p[0]))
        }).collect();
        let mut gap_items: Vec<GapItem> = Vec::new();
        for &(l, r) in gaps.iter().filter(|_| inserts) {
            if let (Some(&sl), Some(&sr)) = (span.get(&l), span.get(&r)) {
                if lead(sr.0) {
                    gap_items.push((r.0, sl, sr, jobs.len()));
                    jobs.push(Job { seq: windowed(&ids, sr.0, sr.0, &[self.mask]), want: closed.iter().map(|&(_, t)| (0, t)).collect() });
                }
            }
        }
        if !inserts_fit(gap_items.iter().map(|&(.., job)| jobs[job].seq.len())) {
            jobs.truncate(jobs.len() - gap_items.len());
            gap_items.clear();
        }
        let got = self.run(&jobs)?;
        let score = |(job, off): (usize, usize), p: &[i64]| -> f64 { got[job][off..off + p.len()].iter().map(|&x| f64::from(x)).sum() };
        let mut reads = Vec::new();
        for item in &real {
            let orig = score(item.orig_at, &item.orig);
            let mut better: Vec<Cand> = Vec::new();
            for (name, d, p, at) in &item.cands {
                let m = score(*at, p);
                if m > orig {
                    better.push(Cand(name.clone(), m, *d, spell.channel_logp(&item.w.to_lowercase(), &name.to_lowercase()), spell.count(&name.to_lowercase())));
                }
            }
            reads_best(&mut better);
            reads.push(Item { s: item.s, e: item.e, w: item.w.clone(), cls: item.cls, orig, cands: better, rw: None });
        }
        let ins = self.choose_inserts(&ids, &gap_items, &closed, &got)?;
        Ok(Unit { reads, ins, work, unrun: false })
    }

    /// The insert pass's second half, shared with mc8.rs: per gap (`items`: the position of the word after the slot, its neighbours' token
    /// spans and the job whose `got` row has the closed list's log-probabilities in `closed`'s order) the best closed-list word, from
    /// INS_FLOOR, and the neighbours' masked scores with and without it (`delta`).
    pub(crate) fn choose_inserts(&self, ids: &[i64], items: &[GapItem], closed: &[(&str, i64)], got: &[Vec<f32>]) -> Result<Vec<Insert>, String> {
        let mut ins: Vec<Insert> = Vec::new();
        let mut jobs2: Vec<Job> = Vec::new();
        let mut at2: Vec<usize> = Vec::new();
        for &(pos, (la, lb), (ra, rb), job) in items {
            let (mut best, mut best_lp) = (None, f64::NEG_INFINITY);
            for (q, &(w, t)) in closed.iter().enumerate() {
                let lp = f64::from(got[job][q]);
                if lp > best_lp {
                    (best, best_lp) = (Some((w, t)), lp);
                }
            }
            let Some((w, t)) = best else { continue };
            if best_lp.exp() < INS_FLOOR {
                continue;
            }
            let with_w: Vec<i64> = ids[..ra].iter().copied().chain(std::iter::once(t)).chain(ids[ra..].iter().copied()).collect();
            at2.push(jobs2.len());
            for (seq, (a, b)) in [(ids, (la, lb)), (ids, (ra, rb)), (&with_w[..], (la, lb)), (&with_w[..], (ra + 1, rb + 1))] {
                jobs2.push(Job { seq: windowed(seq, a, b, &vec![self.mask; b - a]), want: seq[a..b].iter().enumerate().map(|(j, &t)| (j, t)).collect() });
            }
            ins.push(Insert { pos, w: w.to_string(), lp: best_lp, delta: 0.0 });
        }
        let got2 = self.run(&jobs2)?;
        let sum = |k: usize| -> f64 { got2[k].iter().map(|&x| f64::from(x)).sum() };
        for (item, &k) in ins.iter_mut().zip(&at2) {
            item.delta = sum(k + 2) + sum(k + 3) - sum(k) - sum(k + 1);
        }
        Ok(ins)
    }

    /// The check on `merged` (the writer's `original` after the sentence stage). `keep(text, start)`: the main tagger's probability
    /// that the word at `start` of `text` needs no change (spell.keep_prob). With bm1.gate's gates: a word is read only if some
    /// candidate could pass apply_decisions' filters, a dictionary word only if the detector gives it `rw_gate` and the tagger keeps it
    /// under `keep`.
    ///
    /// Cost bounds (Python has none): a message of up to SHORT_MAX pieces is read whole, with the insert pass, exactly as Python reads
    /// it. A longer one gets no insert pass (one MLM row per gap, each as long as the text) and is read paragraph by paragraph (`paragraphs`;
    /// the free words are still those of the whole texts), each on its own (own detector pass and windows), its result kept in `memo` so an
    /// edit runs only the paragraph it is in. One call reads new paragraphs, in text order, until they have cost PASS_WORK MLM input pieces,
    /// then says there is `more`: the caller asks again, and the paragraphs already read cost nothing. A paragraph that alone would cost over
    /// UNIT_WORK (WHOLE_WORK for a message read whole) is left unchanged and remembered as such.
    pub fn run_on(&self, spell: &Spell, original: &str, merged: &str, keep: &mut dyn FnMut(&str, usize) -> Result<f64, String>) -> Result<Run, String> {
        if channel_off(spell, &NO_CHANNEL_SAID) {
            return Ok(Run { text: merged.to_string(), reads: Vec::new(), ins: Vec::new(), work: 0, skipped: 0, more: false });
        }
        let k = Knobs { ins: ADOPTED.ins && spell.sw().missing_words, ..ADOPTED }; // rule "missing-words": off = no insert pass
        let t = Text::with(merged, spell.sw());
        let (words, gaps) = free_spans(original, merged, &t, &self.data.skip);
        let whole = self.bpe.encode_text(merged).ids.len() <= SHORT_MAX;
        let units = if whole { vec![(0, t.chars.len())] } else { paragraphs(&t.chars) };
        let (mut reads, mut ins, mut work, mut skipped, mut more) = (Vec::new(), Vec::new(), 0, 0, false);
        let cap = memo_cap(units.len());
        for (a, b) in units {
            let inside = |&(s, e): &(usize, usize)| a <= s && e <= b;
            let w: Vec<(usize, usize)> = words.iter().filter(|x| inside(x)).map(|&(s, e)| (s - a, e - a)).collect();
            let g: Vec<((usize, usize), (usize, usize))> = gaps.iter().filter(|(l, r)| inside(l) && inside(r))
                .map(|&((ls, le), (rs, re))| ((ls - a, le - a), (rs - a, re - a))).collect();
            let text = t.slice(a, b);
            let key = format!("{text}\u{1}{w:?}\u{1}{g:?}\u{1}{}", sw_key(spell.sw())); // the guards decide which words are read
            let memoed = if whole { None } else { self.memo.lock().map_err(|_| "the paragraph memo is poisoned".to_string())?.units.get(&key) };
            let unit = match memoed {
                Some(u) => u,
                None if work >= PASS_WORK => {
                    more = true;
                    continue; // the kept paragraphs after it still count
                }
                None => {
                    let u = self.run_unit(spell, &text, &w, &g, whole && k.ins, if whole { WHOLE_WORK } else { UNIT_WORK }, keep)?;
                    work += u.work;
                    if !whole {
                        self.remember(key, &u, cap)?;
                    }
                    u
                }
            };
            if unit.unrun {
                skipped += 1;
                continue;
            }
            reads.extend(unit.reads.into_iter().map(|i| Item { s: i.s + a, e: i.e + a, ..i }));
            ins.extend(unit.ins.into_iter().map(|i| Insert { pos: i.pos + a, ..i }));
        }
        let reads: Vec<Item> = if spell.sw().real_words { reads } else { Vec::new() }; // rule "real-words": off = no word is replaced
        let text = self.data.apply_decisions(merged, &reads, &ins, &k);
        Ok(Run { text, reads, ins, work, skipped, more })
    }

    fn remember(&self, key: String, unit: &Unit, cap: usize) -> Result<(), String> {
        self.memo.lock().map_err(|_| "the paragraph memo is poisoned".to_string())?.units.insert(key, unit.clone(), cap);
        Ok(())
    }

    /// One unit's reads and inserts: `text` with the free `words` and `gaps` in it (positions in `text`). An abandoned unit (`unrun`) is
    /// one that would cost more than `left`: known from the pieces' share before anything runs, from the word reads' rows once planned.
    #[allow(clippy::too_many_arguments)]
    fn run_unit(&self, spell: &Spell, text: &str, words: &[(usize, usize)], gaps: &[Gap], inserts: bool, left: usize,
                keep: &mut dyn FnMut(&str, usize) -> Result<f64, String>) -> Result<Unit, String> {
        let k = ADOPTED;
        let fixed = PIECE_WORK * self.bpe.encode_text(text).ids.len();
        if fixed > left {
            return Ok(Unit { reads: Vec::new(), ins: Vec::new(), work: fixed, unrun: true });
        }
        let t = Text::with(text, spell.sw());
        let has_caps = t.chars.iter().any(|c| c.is_uppercase());
        let classed: Vec<ReadWord> =
            words.iter().filter_map(|&(s, e)| self.pre_class(spell, &t, s, e).map(|(cls, cands)| ((s, e), cls, cands))).collect();
        let real: Vec<(usize, usize)> = classed.iter().filter(|c| c.1 == Class::Real).map(|c| c.0).collect();
        let rw = if real.is_empty() { HashMap::new() } else { self.detect(text, &real)? };
        let mut read = Vec::new();
        for (sp, cls, cands) in classed {
            if cls == Class::Real && (rw.get(&sp).copied().unwrap_or(0.0) < k.rw_gate || keep(text, sp.0)? >= k.keep) {
                continue;
            }
            read.push((sp, cls, cands));
        }
        let mut unit = self.propose(spell, text, words, gaps, &read, has_caps, inserts, left - fixed)?;
        unit.work += fixed;
        for item in unit.reads.iter_mut().filter(|i| i.cls == Class::Real) {
            item.rw = Some(rw.get(&(item.s, item.e)).copied().unwrap_or(0.0));
        }
        Ok(unit)
    }

}

impl Data {
    /// everyday_mlm.apply_decisions: per word the best candidate by MLM + w_ch * channel, if it beats the original by t_real
    /// (t_unknown outside the dictionary; RWD1: `rw_t` from `rw_hi`, nothing below `rw_gate`); inserts with p >= p_ins and delta >= d_ins
    /// that don't touch a replaced word. (`keep` was applied before reading, as the gate does.)
    pub fn apply_decisions(&self, text: &str, reads: &[Item], ins: &[Insert], k: &Knobs) -> String {
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for item in reads {
            let mut need = if item.cls == Class::Unknown { k.t_unknown } else { k.t_real };
            if item.cls == Class::Real {
                let rw = item.rw.unwrap_or(0.0);
                if rw < k.rw_gate {
                    continue;
                }
                if rw >= k.rw_hi {
                    need = k.rw_t;
                }
            }
            let best = item.cands.iter()
                .filter(|c| c.4 >= k.cand_min && c.2 <= k.max_d && item.w.chars().count() >= k.min_len && !self.dialect_swap(&item.w, &c.0))
                .map(|c| (c.1 + k.w_ch * c.3 - item.orig, &c.0, c.2))
                .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(b.1)).then_with(|| a.2.cmp(&b.2)));
            if let Some((gap, c, d)) = best {
                if gap >= need && !Data::mp_blocks(item, gap, c, d, k) {
                    edits.push((item.s, item.e, c.clone()));
                }
            }
        }
        // An insert at pos sits between the left word (it ends at pos - 1: slots are one space) and the right word (starts at pos); it
        // is dropped when either was replaced.
        let touched: HashSet<usize> = edits.iter().flat_map(|e| [e.0, e.1]).collect();
        for i in ins.iter().filter(|_| k.ins) {
            if i.lp >= k.p_ins.ln() && i.delta >= k.d_ins && !touched.contains(&i.pos) && !touched.contains(&(i.pos - 1)) {
                edits.push((i.pos, i.pos, format!("{} ", i.w)));
            }
        }
        let curly = text.contains('\u{2019}') && !text.contains('\'');
        let mut chars: Vec<char> = text.chars().collect();
        edits.sort_by(|a, b| b.cmp(a));
        for (s, e, r) in edits {
            let r = if curly { r.replace('\'', "\u{2019}") } else { r };
            chars.splice(s..e, r.chars());
        }
        chars.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Data {
        let list = |w: &[&str]| w.iter().map(|x| x.to_string()).collect::<HashSet<_>>();
        Data { skip: list(&["lol", "idk"]), sound: vec![vec!["its".into(), "it's".into()]], us_only: list(&["color", "organize"]), gb_only: list(&["colour", "organise", "practise"]) }
    }

    fn item(w: &str, cls: Class, orig: f64, rw: Option<f64>, cands: &[(&str, f64, usize, f64, f64)]) -> Item {
        Item { s: 0, e: w.len(), w: w.into(), cls, orig, rw, cands: cands.iter().map(|c| Cand(c.0.into(), c.1, c.2, c.3, c.4)).collect() }
    }

    #[test]
    fn dialects_and_variants() {
        let d = data();
        assert!(d.dialect_swap("colour", "color") && d.dialect_swap("color", "colour") && d.dialect_swap("colour", "cooler") && d.dialect_swap("practise", "practice"));
        assert!(!d.dialect_swap("teh", "the") && !d.dialect_swap("cat", "cot"));
        assert!(Data::variant("tyre", "tire") && Data::variant("practice", "practise") && !Data::variant("cat", "dog"));
    }

    /// everyday_mlm.mp_blocks: the acronym, plural, risky (t_risky 9) and two-edit-on-an-unknown-word (t_d2 7) blocks.
    #[test]
    fn precision_blocks() {
        let blocked = |w: &str, cls, c: &str, gap: f64, d: usize| Data::mp_blocks(&item(w, cls, 0.0, None, &[]), gap, c, d, &ADOPTED);
        assert!(blocked("dlc", Class::Unknown, "dec", 30.0, 1) && blocked("js", Class::Real, "is", 30.0, 1), "a vowelless word of 3 letters or fewer");
        assert!(!blocked("rly", Class::Real, "ray", 30.0, 1) && !blocked("wrds", Class::Unknown, "words", 30.0, 1), "a y is a vowel; 4 letters is no acronym");
        assert!(blocked("animes", Class::Real, "anime", 30.0, 1) && blocked("sausages", Class::Real, "sausage", 30.0, 1) && blocked("boxes", Class::Real, "box", 30.0, 1));
        assert!(!blocked("yess", Class::Unknown, "yes", 30.0, 1), "a word in -ss is no plural");
        assert!(blocked("aprodites", Class::Unknown, "parodies", 8.9, 2) && !blocked("aprodites", Class::Unknown, "parodies", 9.0, 2), "a new first letter needs 9");
        assert!(blocked("wrod", Class::Unknown, "word", 6.9, 2) && !blocked("wrod", Class::Unknown, "word", 7.0, 2), "two edits on an unknown word need 7");
        assert!(!blocked("wrod", Class::Real, "word", 6.9, 2), "t_d2 is for unknown words only");
    }

    /// RWD1 and the rest of apply_decisions: rw_gate 0.02 / rw_hi 0.1 / rw_t 2 against t_real 8, t_unknown 5, cand_min, dialects.
    #[test]
    fn the_rwd1_gate_and_the_decisions() {
        let d = data();
        let decide = |reads: &[Item]| d.apply_decisions("by it", reads, &[], &ADOPTED);
        // "by" (orig -12) -> "buy": MLM -9 + channel -0.5 = a margin of 2.5
        let by = |rw: f64, f: f64| item("by", Class::Real, -12.0, Some(rw), &[("buy", -9.0, 1, -0.5, f)]);
        assert_eq!(decide(&[by(0.5, 1000.0)]), "buy it", "from rw_hi the margin is rw_t 2");
        assert_eq!(decide(&[by(0.05, 1000.0)]), "by it", "between rw_gate and rw_hi it is t_real 8");
        assert_eq!(decide(&[by(0.01, 1000.0)]), "by it", "below rw_gate nothing fires");
        assert_eq!(decide(&[by(0.5, 5.0)]), "by it", "a candidate seen under cand_min times is filtered");
        let unknown = |m: f64| item("by", Class::Unknown, -12.0, None, &[("buy", m, 1, -0.5, 1000.0)]);
        assert_eq!(decide(&[unknown(-6.0)]), "buy it", "an unknown word needs t_unknown 5 (margin 5.5)");
        assert_eq!(decide(&[unknown(-6.6)]), "by it");
        // the best by MLM + channel is the one chosen; a 3-edit best is filtered, and the dialect swap too
        let two = item("by", Class::Unknown, -12.0, None, &[("be", -3.0, 3, 0.0, 1000.0), ("bay", -4.0, 1, 0.0, 1000.0), ("buy", -5.0, 1, 0.0, 1000.0)]);
        assert_eq!(decide(&[two]), "bay it");
        let colour = item("colour", Class::Unknown, -12.0, None, &[("color", -1.0, 1, 0.0, 1000.0)]);
        assert_eq!(d.apply_decisions("colour", &[colour], &[], &ADOPTED), "colour");
    }

    /// The insert pass: p >= 0.2 and a neighbour rise of 15, nothing next to a replaced word, a curly apostrophe kept.
    #[test]
    fn the_insert_pass() {
        let d = data();
        let at = |pos, p: f64, delta| Insert { pos, w: "to".into(), lp: p.ln(), delta };
        let go = |ins: &[Insert], reads: &[Item]| d.apply_decisions("we went home early", reads, ins, &ADOPTED);
        assert_eq!(go(&[at(3, 0.25, 15.0)], &[]), "we to went home early");
        assert_eq!(go(&[at(3, 0.19, 30.0)], &[]), "we went home early", "p_ins 0.2");
        assert_eq!(go(&[at(3, 0.9, 14.9)], &[]), "we went home early", "d_ins 15");
        let mut off = ADOPTED;
        off.ins = false;
        assert_eq!(d.apply_decisions("we went home early", &[], &[at(3, 0.9, 30.0)], &off), "we went home early", "BROWSER's ins: false");
        // "we" (0..2) replaced: the insert at 3 sits right after it (pos - 1 = 2 = its end) and is dropped; one at 8 is kept
        let we = Item { s: 0, e: 2, ..item("we", Class::Unknown, -12.0, None, &[("he", -3.0, 1, 0.0, 1000.0)]) };
        assert_eq!(go(&[at(3, 0.9, 30.0), at(8, 0.9, 30.0)], &[we]), "he went to home early");
        let dont = Item { s: 2, e: 6, ..item("dont", Class::Unknown, -12.0, None, &[("don't", -3.0, 1, 0.0, 1000.0)]) };
        assert_eq!(d.apply_decisions("I dont know\u{2019}", std::slice::from_ref(&dont), &[], &ADOPTED), "I don\u{2019}t know\u{2019}", "a text with curly quotes only");
        assert_eq!(d.apply_decisions("I dont know", &[dont], &[], &ADOPTED), "I don't know");
    }

    #[test]
    fn long_texts_are_windowed() {
        let ids: Vec<i64> = (0..1000).collect();
        assert_eq!(windowed(&ids[..100], 10, 11, &[-1]).len(), 100);
        let w = windowed(&ids, 500, 501, &[-1]);
        assert_eq!((w.len(), w[0], w[1], w[w.len() - 1], w[201]), (403, 0, 300, 999, -1), "200 tokens either side, <s> and </s> kept");
        let near = windowed(&ids, 5, 6, &[-1, -1]);
        assert_eq!((near.len(), near[1], near[5]), (208, 1, -1)); // tokens 1 to 5 + 2 + 200
    }

    fn text(s: &str) -> Text {
        Text::new(s)
    }

    /// Long messages are read paragraph by paragraph: ranges between line breaks, blank lines left out, positions in characters.
    #[test]
    fn paragraphs_split_at_line_breaks() {
        let chars = |t: &str| t.chars().collect::<Vec<_>>();
        assert_eq!(paragraphs(&chars("One two.\n\nThree four.\r\nFive.")), [(0, 8), (10, 21), (23, 28)]);
        assert_eq!(paragraphs(&chars("  \n \r\n\t")), [], "blank lines are no paragraph");
        assert_eq!(paragraphs(&chars("one line, no break")), [(0, 18)]);
        assert_eq!(paragraphs(&chars("")), []);
        // the bounds fit together: a message read whole always has the budget for its own pieces
        const { assert!(PIECE_WORK * SHORT_MAX < WHOLE_WORK) };
    }

    /// The insert pass is left out when its gap rows (one per gap, as long as the text) cost more than INS_WORK pieces.
    #[test]
    fn many_gap_rows_skip_the_insert_pass() {
        let row = 100; // a 100-piece message
        let fits = INS_WORK / row;
        assert!(inserts_fit(std::iter::repeat_n(row, fits)), "gap rows up to the cap are read");
        assert!(!inserts_fit(std::iter::repeat_n(row, fits + 1)), "one gap row more and the pass is left out");
        assert!(inserts_fit(std::iter::empty()), "no gaps, nothing to leave out");
    }

    fn unit(work: usize, unrun: bool) -> Unit {
        Unit { reads: Vec::new(), ins: Vec::new(), work, unrun }
    }

    /// The memo keeps the most recently used units, and room for every paragraph of the message at hand: a 250-paragraph message checked
    /// again finds all 250 (0 new reads), where a flat 200 would have dropped the first 50 and read them again at every check.
    #[test]
    fn the_memo_is_lru_and_holds_the_whole_message() {
        let mut memo: Lru<Unit> = Lru::default();
        let cap = memo_cap(250);
        assert_eq!((memo_cap(3), cap), (MEMO_MAX, 260));
        for i in 0..250 {
            assert!(memo.get(&format!("p{i}")).is_none(), "first check: a read each");
            memo.insert(format!("p{i}"), unit(10, false), cap);
        }
        assert!((0..250).all(|i| memo.get(&format!("p{i}")).is_some()), "second check: 0 new reads");
        // a flat 200 loses the oldest 50: the case this replaces
        let mut flat: Lru<Unit> = Lru::default();
        (0..250).for_each(|i| flat.insert(format!("p{i}"), unit(10, false), MEMO_MAX));
        assert_eq!((flat.len(), flat.get("p0").is_none(), flat.get("p249").is_some()), (200, true, true));
        // least recently used first out: a unit used again outlives older ones
        let mut small: Lru<Unit> = Lru::default();
        small.insert("a".into(), unit(1, false), 2);
        small.insert("b".into(), unit(2, false), 2);
        assert!(small.get("a").is_some());
        small.insert("c".into(), unit(3, false), 2);
        assert!(small.get("a").is_some() && small.get("b").is_none() && small.get("c").is_some());
    }

    /// everyday_mlm's `sorted(better, key=-score)[:20]`: exact ties keep the order they came in (Python's dict order), not name order.
    #[test]
    fn candidates_with_equal_scores_keep_their_order() {
        let c = |w: &str, m: f64| Cand(w.to_string(), m, 1, 0.0, 100.0);
        let mut better = vec![c("zebra", -5.0), c("apple", -5.0), c("mango", -4.0), c("pear", -5.0)];
        reads_best(&mut better);
        assert_eq!(better.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["mango", "zebra", "apple", "pear"]);
        let mut many: Vec<Cand> = (0..30).map(|i| c(&format!("w{i}"), -f64::from(i))).collect();
        reads_best(&mut many);
        assert_eq!(many.len(), BEST);
    }

    /// spelling.json without the channel flag: the MLM stays off, and says so once.
    #[test]
    fn no_channel_lexicon_turns_the_mlm_off_and_says_so_once() {
        let mut doc = serde_json::json!({
            "words": ["the", "cat"], "counts": {"teh": 400.0}, "pairs": {}, "misspellings": ["teh"], "informal": [], "chat": [],
            "settings": {"APOSTROPHE_MIN": 500, "COMMON_RULE": true, "COMMON_MIN_LEN": 5, "COMMON_UNKNOWN": 30, "FIRST_LETTER_RULE": true,
                         "SPLIT_PAIR_MIN": 50, "SOUND_BONUS": 2, "RATIO_MIN": 20, "TWO_EDIT_EXTRA": 2, "TWO_EDIT_MIN_COUNT": 200,
                         "CHOICE_MIN_COUNT": 20, "RISKY_GAP": 3, "FOREIGN_MIN": 3, "FOREIGN_SHARE": 0.25},
        });
        let without = Spell::try_load(&doc).unwrap();
        let said = AtomicBool::new(false);
        assert!(channel_off(&without, &said) && said.load(Ordering::Relaxed), "off, and said");
        said.store(false, Ordering::Relaxed);
        doc["flags"] = serde_json::json!({"channel": false});
        assert!(channel_off(&Spell::try_load(&doc).unwrap(), &said), "an explicit false is the same");
        let on = AtomicBool::new(false);
        assert!(!on.swap(true, Ordering::Relaxed) && channel_off(&without, &on), "said already: still off, and no second line");
    }

    /// A paragraph over UNIT_CHARS is read in pieces cut after a sentence's end; nothing is lost between them, and a text with no space still moves on.
    #[test]
    fn a_long_paragraph_is_cut_at_sentence_ends() {
        let text: Vec<char> = "The cat sat on the mat today. ".repeat(100).trim_end().chars().collect();
        let units = paragraphs(&text);
        assert!(units.len() > 3 && units.iter().all(|(a, b)| b - a <= UNIT_CHARS), "{units:?}");
        assert_eq!((units[0].0, units.last().unwrap().1), (0, text.len()));
        assert!(units.windows(2).all(|w| w[0].1 == w[1].0 && text[w[0].1 - 1] == '.'), "each ends with its sentence, the next begins there");
        let wall = vec!['a'; 2 * UNIT_CHARS + 5];
        assert_eq!(paragraphs(&wall), [(0, UNIT_CHARS), (UNIT_CHARS, 2 * UNIT_CHARS), (2 * UNIT_CHARS, 2 * UNIT_CHARS + 5)]);
        assert_eq!(paragraphs(&vec!['a'; UNIT_CHARS]), [(0, UNIT_CHARS)], "at the limit: whole");
    }

    /// The long-message path on the real graphs (offsets, paragraph memo, passes): about 3,000 words in 50 paragraphs. The first call stops at its
    /// share and says there is more; asked again it goes on, until the last paragraph is read too; one more call is answered from the memo with no
    /// model run and gives the same reads and text. JS and Rust giving identical edits on such a text
    /// is held by nitpicky_model/test_mlm_parity.py --long. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn a_long_message_is_read_to_its_end_pass_by_pass() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/onnx/se2-heads");
        if !dir.join("mlm.f16.onnx").exists() || !dir.join("spelling.json").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let mlm = Mlm::load(&dir, 4).unwrap().expect("the folder has the MLM");
        let spell = Spell::load(&read_json(&dir.join("spelling.json")).unwrap());
        let sentences = ["I recieved teh letter yesterday and it was verry good.", "Their going to the store, but its closed on sundays.", "We was happy about the new job we got.",
                         "She dont know wich one to by for the party.", "He said that he would of come if he had know about it.", "The cat sat on teh mat and looked at me."];
        let text = (0..300).map(|i| sentences[i % sentences.len()]).collect::<Vec<_>>().chunks(6).enumerate().map(|(n, c)| format!("Part {n}. {}", c.join(" "))).collect::<Vec<_>>().join("

");
        assert!(text.split_whitespace().count() > 2_900);
        let mut keep = |_: &str, _: usize| Ok(0.0);
        let first = mlm.run_on(&spell, &text, &text, &mut keep).unwrap();
        assert!(first.more && first.work < PASS_WORK + UNIT_WORK, "one pass's share: {}", first.work);
        assert!(!first.reads.is_empty() && first.text != text, "the first paragraphs are read");
        let mut last = first.clone();
        for _ in 0..200 {
            if !last.more {
                break;
            }
            let next = mlm.run_on(&spell, &text, &text, &mut keep).unwrap();
            assert!(next.work > 0 && next.reads.len() >= last.reads.len(), "every pass gets further");
            last = next;
        }
        assert_eq!((last.more, last.skipped), (false, 0), "nothing is left unread");
        let end = text.chars().count() - text.rsplit("\n\n").next().unwrap().chars().count();
        assert!(last.reads.iter().any(|r| r.s >= end), "the last paragraph is read");
        let calls = mlm.model_calls();
        assert!(calls > 0);
        let again = mlm.run_on(&spell, &text, &text, &mut keep).unwrap();
        assert_eq!(mlm.model_calls(), calls, "checked again: no model call");
        assert_eq!((again.text, again.reads, again.work, again.more), (last.text, last.reads, 0, false));
    }

    /// everyday_mlm.skipped: handles, tags, paths, links, code, quoted words, chat words, glued digits, dialect apostrophes.
    #[test]
    fn skipped_words() {
        let d = data();
        let skipped = |s: &str, w: &str| {
            let t = text(s);
            let at = s.find(w).unwrap();
            t.skipped(&d.skip, at, at + w.len())
        };
        assert!(skipped("ping @dave now", "dave") && skipped("see #tag", "tag") && skipped("a/b path", "b") && skipped("x_y", "y"));
        assert!(skipped("use `npm install` now", "install") && skipped("go to www.site.com now", "site") && skipped("mail me@site.com now", "site"));
        assert!(skipped("the \"cach\" word", "cach") && skipped("lol that", "lol") && skipped("caf\u{e9} is", "caf\u{e9}") && skipped("a2 b", "a") && skipped("livin' it", "livin"));
        assert!(skipped("open file.txt now", "file"), "a file name");
        assert!(!skipped("the cach here", "cach") && !skipped("it is, ok", "it") && !skipped("one. two", "one"));
    }

    /// everyday_mlm.free_spans: the words the sentence stage left, and the one-space slots between two of them.
    #[test]
    fn free_words_and_slots() {
        let d = data();
        let free = |src: &str, std: &str| free_spans(src, std, &text(std), &d.skip);
        let (words, gaps) = free("I want to by a car", "I want to buy a car");
        assert_eq!(words.len(), 5, "the changed word is not free");
        assert_eq!(gaps.iter().map(|g| (g.0 .0, g.1 .0)).collect::<Vec<_>>(), [(0, 2), (2, 7), (14, 16)], "no slot next to the changed word");
        assert_eq!(free("I want  a car", "I want  a car").1.len(), 2, "no slot over a double space");
        assert_eq!(free("He said \"hello there\" ok", "He said \"hello there\" ok").1.iter().map(|g| g.0 .0).collect::<Vec<_>>(), [0], "none inside the quotes or next to them");
        assert_eq!(free("I want to go", "I want to go").1.len(), 3);
        assert_eq!(free("lol I go", "lol I go").1.len(), 1, "a chat word is no neighbour");
    }
}
