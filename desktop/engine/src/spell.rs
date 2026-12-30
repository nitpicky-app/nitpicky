//! The spelling layer: a port of extension/public/spell.js (itself nitpicky_model/spell.py's candidates() and
//! nitpicky_eval/easy_merge.py's spelling_edits()), with its data and settings from spelling.json. Only sure fixes become edits.
//! nitpicky_model/test_spell_parity.py (with --rust) checks it against the Python. Positions are in characters (the JS gives
//! UTF-16 units, the same outside the astral planes); candidate sets keep the JS insertion order, so ties rank as in the JS.
//! spelling.json's `flags` turn on spell.py's adopted FLAGS, as spell.js does (skip, quoted,
//! channel with context ranking; spell_first and lower_guard are grammar.rs's).
use crate::edit::Edit;
use crate::rules::Sw;
use fancy_regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz";
const LONG_WORD: usize = 20; // letters; longer words get one-letter fixes only (spell.py)

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("constant pattern")
}
static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?"));
static ALPHA: LazyLock<Regex> = LazyLock::new(|| re(r"^\p{L}+$"));
static LL: LazyLock<Regex> = LazyLock::new(|| re(r"\p{Ll}"));
static LU: LazyLock<Regex> = LazyLock::new(|| re(r"\p{Lu}"));
static LU_LT: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{Lu}\p{Lt}]"));
static LU_FIRST: LazyLock<Regex> = LazyLock::new(|| re(r"^\p{Lu}"));
static ND: LazyLock<Regex> = LazyLock::new(|| re(r"^\p{Nd}$"));
static ALNUM: LazyLock<Regex> = LazyLock::new(|| re(r"^[\p{L}\p{N}]$"));
static LINKY: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"{0}*[@#/:]{0}*", crate::word_split::JS_NOT_SPACE)));
// spell.py: productive affixes ("affix" flag)
const PREFIXES: [&str; 15] = ["un", "re", "dis", "pre", "non", "mis", "over", "under", "out", "co", "anti", "de", "sub", "super", "inter"];
const SUFFIXES: [&str; 3] = ["ly", "ish", "ness"];

/// spell.py risky: the fix changes the word's first letter or 3+ letters (apostrophes and spaces aside).
pub(crate) fn risky(w: &str, c: &str) -> bool {
    let (a, b) = (w.replace('\'', ""), c.replace(['\'', ' '], "").to_lowercase());
    // "ehlpful" is "helpful": the first two letters typed the other way round are no new first letter
    a.chars().next() != b.chars().next() && !(a.len() >= 5 && slipped(&a, &b)) || osa_within(a.as_bytes(), b.as_bytes(), 2) > 2
}
static DIGITS: LazyLock<Regex> = LazyLock::new(|| re(r"^([A-Za-z]+)([0-9]+)$|^([0-9]+)([A-Za-z]+)$"));

/// These patterns have no backtracking features, so they cannot fail.
fn is(re: &Regex, s: &str) -> bool {
    re.is_match(s).unwrap_or(false)
}
fn is_char(re: &Regex, c: char) -> bool {
    is(re, c.encode_utf8(&mut [0; 4]))
}
/// Words whose full stop is followed by a name ("Dr. Failey").
const NO_STOP: [&str; 32] = [
    "al", "approx", "capt", "cf", "cmdr", "col", "dr", "e.g", "etc", "fig", "gen", "gov", "hon", "i.e", "jr", "lt",
    "maj", "messrs", "mr", "mrs", "ms", "mx", "ph.d", "pres", "prof", "rep", "rev", "sen", "sgt", "sr", "st", "vs",
];

/// spelling_edits' `start`: no word before it, or a stop, closing marks and a space.
pub(crate) fn opens_sentence(before: &[char]) -> bool {
    let space = before.iter().rev().take_while(|c| c.is_whitespace()).count();
    let mut rest = before[..before.len() - space].iter().rev().skip_while(|c| matches!(c, '"' | '\'' | ')' | ']'));
    !before.iter().any(|&c| c == '_' || is_char(&ALNUM, c)) || space > 0 && rest.next().is_some_and(|c| matches!(c, '.' | '!' | '?')) && !after_title(before)
}
/// spell.py after_title: a title, an abbreviation or an initial and its full stop, so a Capitalized word next is a name ("Dr. Failey").
fn after_title(before: &[char]) -> bool {
    let space = before.iter().rev().take_while(|c| c.is_whitespace()).count();
    let mut rest = before[..before.len() - space].iter().rev().copied().skip_while(|c| matches!(c, '"' | '\'' | ')' | ']'));
    if space == 0 || rest.next() != Some('.') {
        return false;
    }
    let mut word: Vec<char> = rest.take_while(|&c| matches!(c, '.' | '_') || is_char(&ALNUM, c)).collect();
    word.reverse();
    let initials = word.len() % 2 == 1 && word.iter().enumerate().all(|(i, &c)| if i % 2 == 1 { c == '.' } else { is_char(&ALPHA, c) });
    initials || NO_STOP.contains(&word.iter().collect::<String>().to_lowercase().as_str())
}

pub(crate) fn is_lower(w: &str) -> bool {
    is(&LL, w) && !is(&LU_LT, w)
}
fn is_upper(w: &str) -> bool {
    is(&LU, w) && !is(&LL, w)
}

/// The words of a text (WORD matches) with their character positions.
pub(crate) fn words_of(text: &str) -> Vec<(&str, usize, usize)> {
    let (mut out, mut byte, mut at) = (Vec::new(), 0, 0);
    for m in WORD.find_iter(text).flatten() {
        at += text[byte..m.start()].chars().count();
        let n = m.as_str().chars().count();
        out.push((m.as_str(), at, at + n));
        at += n;
        byte = m.end();
    }
    out
}

/// Every string one deletion, swap, replacement or insertion away, in the JS Set's order, without the word itself.
fn one_edit(word: &str) -> Vec<String> {
    let w: Vec<char> = word.chars().collect();
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    let mut add = |s: String| {
        if s != word && seen.insert(s.clone()) {
            out.push(s);
        }
    };
    for i in 0..=w.len() {
        let (a, b) = w.split_at(i);
        let a: String = a.iter().collect();
        let (whole, rest): (String, String) = (b.iter().collect(), b.iter().skip(1).collect());
        if !b.is_empty() {
            add(format!("{a}{rest}"));
        }
        if b.len() > 1 {
            add(format!("{a}{}{}{}", b[1], b[0], String::from_iter(&b[2..])));
        }
        for c in LETTERS.chars() {
            if !b.is_empty() {
                add(format!("{a}{c}{rest}"));
            }
            add(format!("{a}{c}{whole}"));
        }
    }
    out
}

fn same_case(source: &str, word: &str) -> String {
    if is_upper(source) && source.chars().count() > 1 {
        return word.to_uppercase();
    }
    if !is(&LU_FIRST, source) {
        return word.to_string();
    }
    let mut chars = word.chars();
    chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

pub fn sound_key(word: &str) -> String {
    let mut w = word.to_lowercase().replace('\'', "");
    for (a, b) in [("ph", "f"), ("ck", "k"), ("tion", "shn"), ("ssion", "shn"), ("sion", "shn"), ("cion", "shn"), ("th", "0"), ("wh", "w"),
                   ("qu", "kw"), ("x", "ks")] {
        w = w.replace(a, b);
    }
    let c: Vec<char> = w.chars().collect();
    // c before e/i/y -> s, then c -> k, q -> k, z -> s; then runs of one letter -> one.
    let mut key: Vec<char> = c.iter().enumerate().map(|(i, &ch)| match ch {
        'c' if matches!(c.get(i + 1), Some('e' | 'i' | 'y')) => 's',
        'c' | 'q' => 'k',
        'z' => 's',
        ch => ch,
    }).collect();
    key.dedup();
    key.iter().take(1).chain(key.iter().skip(1).filter(|ch| !"aeiouy".contains(**ch))).collect()
}

/// spell.py's adopted FLAGS that spelling.json carries (all off without them).
#[derive(Debug, Clone, Copy, Default)]
pub struct Flags {
    pub lower_guard: bool,
    pub context: bool,
    pub skip: bool,
    pub spell_first: bool,
    pub channel: bool,
    pub quoted: bool,
    // final_stop is grammar.rs's; affix, risky and foreign are read here
    pub final_stop: bool,
    pub affix: bool,
    pub risky: bool,
    pub foreign: bool,
}

/// Which tier's SP set spelling.json's `sp` / `sp_browser` gives: the desktop's (spell.SP1) or the extension's (spell.SP_BROWSER, without "common").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Desktop,
    Browser,
}

/// The parts of the spelling restraint that are on. "derived" and "repeat" were measured, not adopted.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sp {
    pub common: bool,
    pub vowelless: bool,
    pub foreign_text: bool,
    /// A Capitalized listed misspelling is checked like its lowercase form and is no name when repeated. Not a restraint
    /// (`any` leaves it out): it widens what the layer checks.
    pub listed_caps: bool,
    /// As in spell.py SP: "real" checks a word that was seen often when slips more than explain its use ("woud"), "starts" a Capitalized word
    /// that opens a sentence and is a clear slip ("Accordng"), "listed" gives a listed misspelling the list's one correction where the layer isn't
    /// sure, and "used" leaves a word of its own ("submachine" is no "submarine").
    pub real: bool,
    pub starts: bool,
    pub listed: bool,
    pub used: bool,
    /// "terms" leaves a word human editors never correct ("ldap"), the real-words check too; "ending": own_ending.
    pub terms: bool,
    pub ending: bool,
    /// "closer" is own_ending without the ending; "inflect": keep_ending; "irregular" leaves "teached" to the grammar model and rule "overreg".
    pub closer: bool,
    pub inflect: bool,
    pub irregular: bool,
    /// A typo editors always corrected the same way gets that correction (Spell::mined).
    pub mined: bool,
}

/// spell.py uses(): each list is one string with a space around every word, searched as text (a set of 310,000 words would take far more memory).
#[derive(Debug, Default)]
struct Uses {
    slips: String,
    starts: String,
    used: String,
    terms: String,
}

fn in_list(list: &str, w: &str) -> bool {
    list.contains(&format!(" {w} "))
}

impl Sp {
    pub fn any(&self) -> bool {
        self.common || self.vowelless || self.foreign_text
    }
}

/// Keep rerank (spell.py BF and its rerank constants): `k` best candidates are read in place, at weight `w`, logit clamped to +-`clamp`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bf {
    pub agree_case: bool,
    pub keep_rerank: bool,
    pub rerank_order: bool,
    pub k: usize,
    pub w: f64,
    pub clamp: f64,
}

/// keep_rerank asks the main tagger for the $KEEP probability at `start` in each of the sentences (candidates put in place).
pub type Keep<'a> = &'a mut dyn FnMut(&[String], usize) -> Result<Vec<f64>, String>;

/// The same reads for a whole sentence at once: each ask is (candidate sentences, word start), the answers come back in that order. The
/// tagger then reads every unknown word's candidates in one batch (`edits_batch`) instead of one batch per word.
pub type KeepBatch<'a> = &'a mut dyn FnMut(&[(Vec<String>, usize)]) -> Result<Vec<Vec<f64>>, String>;

/// Runs `walk` twice: first with a keep that only records what is asked (and answers 0), then, after `batch` has answered everything in
/// one call, with those answers. Which words a walk asks about does not depend on earlier answers (only on the text and `taken`), so the
/// second run asks the same things in the same order. A walk that asks nothing runs once and `batch` is never called.
fn batched<T>(batch: KeepBatch, mut walk: impl FnMut(Keep) -> Result<T, String>) -> Result<T, String> {
    let mut asks: Vec<(Vec<String>, usize)> = Vec::new();
    let first = walk(&mut |s: &[String], at: usize| {
        asks.push((s.to_vec(), at));
        Ok(vec![0.0; s.len()])
    })?;
    if asks.is_empty() {
        return Ok(first);
    }
    let answers = batch(&asks)?;
    if answers.len() != asks.len() {
        return Err(format!("the tagger answered {} of {} keep reads", answers.len(), asks.len()));
    }
    let mut next = 0;
    walk(&mut |s: &[String], at: usize| {
        let ok = asks.get(next).is_some_and(|(want, a)| want == s && *a == at);
        if !ok {
            return Err("the spelling walk asked a different keep read the second time".to_string());
        }
        next += 1;
        Ok(answers[next - 1].clone())
    })
}

/// Where a word sits for the rerank: the sentence (characters), the word's span, and the tagger's answer.
struct Place<'a, 'b> {
    chars: &'a [char],
    start: usize,
    end: usize,
    /// the models' edits are known: a word they left may be read once more
    last: bool,
    keep: Keep<'b>,
}

/// The second reading (`look_alikes`): a word is compared with words this common, this many times commoner than itself, at most this many;
/// one replaces it when the tagger is unsure of the word (keep logit below LOW) and surer of the other by GAP.
const REREAD_COMMON: f64 = 200.0;
const REREAD_RATIO: f64 = 5.0;
const REREAD_K: usize = 6;
const REREAD_LOW: f64 = 3.5;
const REREAD_GAP: f64 = 4.0;
const REREAD_NEW: f64 = 5.9; // how sure the tagger must be of the other word itself
const PAIR_MIN: f64 = 3.0;
/// How much better the letters alone (`typed`) must explain one word than another: for swapped letters to need no reading, for a candidate to be
/// left out of the reading, and for the layer's word to beat the model's.
const SLIP_LEAD: f64 = 4.0;
const LETTERS_GAP: f64 = 5.0;
const OWN_LEAD: f64 = 3.0;
// channel_pick: a rare word counts when the slip is this rare and long, and its letters lead every other word's by this much
const CLEAR_COUNT: f64 = 2.0;
const CLEAR_LEN: usize = 6;
const CLEAR_TYPED: f64 = -8.0;
const RARE_LEAD: f64 = 2.5;
const RIVAL_TYPED: f64 = -9.0;
/// Letters this far apart are a weak reason for a fix; a word is a part of another from this count
const FAR: f64 = -7.0;
const MADE_COUNT: f64 = 20.0;
/// A capitalised word that opens a sentence is a slip and no name from this length, for a word this common, this near and this far ahead of the rest
const NAME_MIN: usize = 5;
const NAME_FAR: usize = 7;
const NAME_LEN: f64 = 8.0;
const NAME_COUNT: f64 = 20.0;
const NAME_TYPED: f64 = -5.0;
const NAME_LEAD: f64 = 4.0;
const PLAIN_LEN: usize = 7;
// The picker's weights beside the channel's, fitted on real slips and their corrections
const RANK_COUNT: f64 = 0.53;
const RANK_CONTEXT: f64 = 0.67;
const RANK_KEEP: f64 = 1.1;
const DOUBLED: f64 = 2.8;
const SAME_CONSONANTS: f64 = 1.8;
const SAME_LETTERS: f64 = 1.5;
const SAME_END: f64 = 1.3;
const SURE: f64 = -1.39;
const NEW_FIRST: f64 = -3.0;
const POSSESSIVE: f64 = -8.0;
/// ... and the reading the first plain word needs when a bolder one leads
const PLAIN_KEEP: f64 = 0.8;








/// shared/words.json, each a list of words:
///   english          everyday words no neighbouring language writes the same way: they say a message is English (`foreign_with`)
///   other_languages  everyday words of other languages that are no English word: two of them, a quarter of the words, and the text is not English
///   slang            everyday online words the dictionary doesn't have: nobody who types "smol" or "rlly" means "symbol" or "ally" (added to spelling.json's chat list)
///   filtered         words the web text the counts come from was cleaned of: each is taken as seen 400 times, so a slip of one is not turned into another word
///   listed_off       entries of the misspelling list that are words of their own, names, or slips of something else ("eles": "else")
///   after_letter     words one letter stands before in a term ("pvalue", "bschool"): that letter is no slip (first_letter)
///   short_words      the one- and two-letter words a run-together word may hold ("alot"), and not "rd" or "es"
///   names            names everybody writes: days, months, places, languages, holidays and the big apps. The dictionary's other names are never offered as a fix
///   names_follow     a capitalized word after these is one of `names` or like them, rarely a person
#[derive(serde::Deserialize)]
struct Words {
    english: List,
    other_languages: List,
    slang: List,
    filtered: List,
    listed_off: List,
    after_letter: List,
    short_words: List,
    names: List,
    names_follow: List,
}
struct List(Vec<String>, HashSet<String>);
impl<'de> serde::Deserialize<'de> for List {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let words: Vec<String> = String::deserialize(d)?.split(' ').map(String::from).collect();
        let set = words.iter().cloned().collect();
        Ok(List(words, set))
    }
}
impl List {
    /// in small letters or with a capital
    fn has(&self, w: &str) -> bool {
        self.1.contains(&w.to_lowercase())
    }
}
static WORDS: LazyLock<Words> = LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/words.json")).unwrap_or_else(|e| panic!("words.json: {e}")));

/// `w` is a one- or two-letter word a moved space or a run-together word may leave.
pub(crate) fn short_word(w: &str) -> bool {
    WORDS.short_words.has(w)
}

/// `w` is everyday slang.
pub(crate) fn slang(w: &str) -> bool {
    WORDS.slang.has(w)
}

/// The same letters in another order ("ma", "am").
pub(crate) fn swapped(a: &str, b: &str) -> bool {
    let sorted = |s: &str| { let mut v = s.as_bytes().to_vec(); v.sort_unstable(); v };
    sorted(a) == sorted(b)
}

/// Two neighbouring letters of `w` typed the other way round give `x`, apostrophes aside ("donw": "down", "cnat": "can't").
fn slipped(w: &str, x: &str) -> bool {
    let x = x.replace('\'', "");
    w != x && w.len() == x.len() && swapped(w, &x) && osa_within(w.as_bytes(), x.as_bytes(), 1) == 1
}

/// `chars` with `edits` made, and where the character at `start`, outside them, is then.
pub(crate) fn with_edits(chars: &[char], edits: &[Edit], start: usize) -> (Vec<char>, usize) {
    let (mut out, mut at, mut to) = (Vec::with_capacity(chars.len()), 0, start);
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|e| e.start);
    for e in sorted {
        if e.start < at {
            continue;
        }
        out.extend_from_slice(&chars[at..e.start]);
        out.extend(e.replacement.chars());
        at = e.end;
        if e.end <= start {
            to = out.len() + start - e.end;
        }
    }
    out.extend_from_slice(&chars[at..]);
    (out, to)
}

/// spell.py channel_pick's order: the higher rank first, ties in string order (the same candidates always come out the same way).
fn rank_order(a: &(f64, &String), b: &(f64, &String)) -> std::cmp::Ordering {
    b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.1.cmp(b.1))
}

/// Two forms of one irregular verb: "knew" and "know".
fn one_verb(a: &str, b: &str) -> bool {
    static VERBS: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| {
        let data: serde_json::Value = serde_json::from_str(include_str!("../../../shared/irregulars.json")).expect("irregulars.json");
        serde_json::from_value(data["verbs"].clone()).expect("verbs")
    });
    VERBS.iter().any(|v| v.iter().any(|x| x == a) && v.iter().any(|x| x == b))
}

/// spell.py same_word(): the same first letters (3 or more), then an ending each.
fn same_word(a: &str, b: &str) -> bool {
    const ENDINGS: [&str; 18] = ["", "s", "es", "d", "ed", "ing", "r", "er", "ly", "y", "ies", "ied", "e", "n", "'s", "al", "ion", "or"];
    let n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    a != b && n >= 3 && ENDINGS.contains(&&a[n..]) && ENDINGS.contains(&&b[n..])
}

/// The same first five letters: which form of the word it is, only the sentence tells ("romantical": "romantic", "romantically").
fn one_stem(a: &str, b: &str) -> bool {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count() >= 5
}

/// spell.py keep_ending() (SP "inflect"): of two forms of one word, the one with the typo's last two letters goes first ("senarios": "scenarios", not
/// "scenario"), if it is no further from the typo and ranks within 12 of the first.
fn keep_ending<'a>(w: &str, mut ranked: Vec<(f64, &'a String)>, k: usize) -> Vec<(f64, &'a String)> {
    let end = |s: &str| s.as_bytes()[s.len().saturating_sub(2)..].to_vec();
    let away = |c: &str| osa_within(w.replace('\'', "").as_bytes(), c.replace('\'', "").as_bytes(), 3);
    let (top, first) = ranked[0];
    if first.contains(' ') || end(first) == end(w) {
        return ranked;
    }
    let other = ranked.iter().take(k).skip(1).position(|(r, c)| !c.contains(' ') && end(c) == end(w) && same_word(c, first) && away(c) <= away(first) && top - r <= 12.0);
    if let Some(i) = other {
        let it = ranked.remove(i + 1);
        ranked.insert(0, it);
    }
    ranked
}

/// keep_rerank's re-sort: the k best get `w` times the logit of their keep probability (clamped to +-`clamp`) added to their rank,
/// and are sorted again; the rest follow in their order.
fn rerank_top<'a>(ranked: &[(f64, &'a String)], keeps: &[f64], k: usize, w: f64, clamp: f64) -> Vec<(f64, &'a String)> {
    let mut again: Vec<(f64, &String)> = ranked[..k].iter().zip(keeps).map(|(&(r, x), &p)| {
        let p = p.clamp(1e-6, 1.0 - 1e-6);
        (r + w * (p / (1.0 - p)).ln().clamp(-clamp, clamp), x)
    }).collect();
    again.sort_by(rank_order);
    again.extend_from_slice(&ranked[k..]);
    again
}

/// Flag 13's knobs, read only with the channel on.
#[derive(Default)]
struct ChannelSettings {
    lexicon_min: f64,
    long_edits_at: usize,
    common_min_len: f64,
    freq_weight: f64,
    context_floor: f64,
}

/// Flag 13: the error model and the lexicon's keys (words without apostrophes) by length, each with its letter mask.
#[derive(Default)]
struct Channel {
    edits: HashMap<String, f64>,
    chars: HashMap<String, f64>,
    drops: f64,
    lexicon: HashMap<String, Vec<String>>,
    buckets: Vec<Vec<(String, u32)>>,
    names: Vec<(String, String)>, // `names` with their keys
    s: ChannelSettings,
}

/// Flag 4: the main tagger's label probabilities for the sentence, as spell.js contextFor takes them: its words (text, start, end
/// in characters), per word its likeliest labels (None past the model's cut), and the $REPLACE_ labels' ids.
pub struct Context<'a> {
    pub words: &'a [(String, usize, usize)],
    pub top: &'a [Option<Vec<(usize, f64)>>],
    pub label2id: &'a HashMap<String, usize>,
}

impl Context<'_> {
    /// spell.py context_scores(): per option, log of the probability of replacing the word at `start` with its first token.
    fn scores(&self, start: usize, options: &[String], floor: f64) -> Vec<f64> {
        let at = self.words.iter().position(|w| w.1 <= start && start < w.2).and_then(|k| self.top.get(k)).and_then(|t| t.as_ref());
        options.iter().map(|o| {
            let Some(at) = at else { return 0.0 };
            let first = o.split(' ').next().unwrap_or("");
            let token = first.strip_suffix("n't").unwrap_or_else(|| first.split('\'').next().unwrap_or(""));
            let id = self.label2id.get(&format!("$REPLACE_{token}")).or_else(|| self.label2id.get(&format!("$REPLACE_{}", token.to_lowercase())));
            let p = id.and_then(|id| at.iter().find(|(i, _)| i == id)).map_or(0.0, |x| x.1);
            (p + floor).ln()
        }).collect()
    }
}

/// The letters a-z of a word as bits: OSA distance >= the larger count of letters one side has and the other lacks (spell.js).
fn letter_mask(w: &[u8]) -> u32 {
    w.iter().filter(|c| c.is_ascii_lowercase()).fold(0, |m, c| m | 1 << (c - b'a'))
}

/// Optimal string alignment distance if at most `max`, else max + 1, over the band |i - j| <= max (spell.js osaWithin).
pub(crate) fn osa_within(a: &[u8], b: &[u8], max: usize) -> usize {
    const BIG: usize = 1 << 20;
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > max {
        return max + 1;
    }
    let (mut prev2, mut prev, mut cur) = (vec![BIG; m + 2], vec![BIG; m + 2], vec![BIG; m + 2]);
    for (j, v) in prev.iter_mut().enumerate().take(m.min(max) + 1) {
        *v = j;
    }
    let mut prev_min = 0;
    for i in 1..=n {
        let (lo, hi) = (1.max(i.saturating_sub(max)), m.min(i + max));
        cur[lo - 1] = if lo == 1 { i } else { BIG };
        let mut row_min = cur[lo - 1];
        for j in lo..=hi {
            let mut v = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(prev2[j - 2] + 1);
            }
            cur[j] = v;
            row_min = row_min.min(v);
        }
        if hi < m {
            cur[hi + 1] = BIG;
        }
        if row_min > max && prev_min >= max {
            return max + 1;
        }
        prev_min = row_min;
        std::mem::swap(&mut prev2, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[m].min(max + 1)
}

/// spell.py align(): how a typist turned `word` into `typo`, as (op, a, b) edits; "^" is the word's start.
fn align(typo: &[char], word: &[char]) -> Vec<(&'static str, char, char)> {
    let (n, m) = (word.len(), typo.len());
    let w = |i: usize| if i == 0 { '^' } else { word[i - 1] }; // "^" + word, at i
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            if i * j == 0 {
                *v = i + j;
            }
        }
    }
    let swap = |i: usize, j: usize| i > 1 && j > 1 && word[i - 1] == typo[j - 2] && word[i - 2] == typo[j - 1] && word[i - 1] != word[i - 2];
    for i in 1..=n {
        for j in 1..=m {
            let t = if swap(i, j) { d[i - 2][j - 2] + 1 } else { n + m };
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(word[i - 1] != typo[j - 1])).min(t);
        }
    }
    let (mut ops, mut i, mut j) = (Vec::new(), n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && word[i - 1] == typo[j - 1] && d[i][j] == d[i - 1][j - 1] {
            (i, j) = (i - 1, j - 1);
        } else if swap(i, j) && d[i][j] == d[i - 2][j - 2] + 1 {
            ops.push(("trans", word[i - 2], word[i - 1]));
            (i, j) = (i - 2, j - 2);
        } else if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + 1 {
            ops.push(("sub", word[i - 1], typo[j - 1]));
            (i, j) = (i - 1, j - 1);
        } else if i > 0 && d[i][j] == d[i - 1][j] + 1 {
            ops.push(("del", w(i - 1), word[i - 1]));
            i -= 1;
        } else {
            ops.push(("ins", w(i), typo[j - 1]));
            j -= 1;
        }
    }
    ops
}

struct Settings {
    apostrophe_min: f64,
    common_rule: bool,
    common_min_len: f64,
    common_unknown: f64,
    first_letter_rule: bool,
    split_pair_min: f64,
    sound_bonus: f64,
    ratio_min: f64,
    two_edit_extra: f64,
    two_edit_min_count: f64,
    choice_min_count: f64,
    risky_gap: f64,     // Read with the risky flag
    foreign_min: f64,   // Read with the foreign flag
    foreign_share: f64,
}

pub struct Spell {
    words: HashSet<String>,
    lower: HashSet<String>,
    counts: HashMap<String, f64>,
    pairs: HashMap<String, f64>,
    misspellings: HashSet<String>,
    informal: HashSet<String>,
    s: Settings,
    flags: Flags, // the effective flags: the data's, and the rule on (`set_switches`)
    data_flags: Flags,
    data_sp: Sp,
    sw: Sw,
    chat: HashSet<String>,
    channel: Channel,
    sp: Sp,
    sp_common: f64,
    sp_foreign_min: f64,
    uses: Uses,
    start_use: f64,
    listed: HashMap<String, String>,
    mined: HashMap<String, String>,
    bf: Bf,
    pub reread_known: bool, // the second reading (`look_alikes`) takes dictionary words in mid-sentence too: on for Light, which has no masked-LM check for them
}

/// A text's word counts and the words it ever capitalizes (lowercase keys): spell.js documentOf().
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub counts: HashMap<String, usize>,
    pub capitalized: HashSet<String>,
}

/// Up to 3 ranked fixes for a word, and whether the first is sure.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidates {
    pub words: Vec<String>,
    pub sure: bool,
}

impl Spell {
    /// Like `load`, but returns the problem instead of panicking (for input from a file). The desktop's tier.
    pub fn try_load(data: &Value) -> Result<Spell, String> {
        Spell::try_load_for(data, Tier::Desktop)
    }

    /// `try_load` for a tier: it picks spelling.json's `sp` (Desktop) or `sp_browser` (Browser). A file without those keys is SP0
    /// and BF off, as before them.
    pub fn try_load_for(data: &Value, tier: Tier) -> Result<Spell, String> {
        let list = |key: &str| -> Result<Vec<String>, String> {
            data[key].as_array().and_then(|a| a.iter().map(|w| w.as_str().map(String::from)).collect())
                .ok_or_else(|| format!("spelling data: \"{key}\" is missing or not a list of strings"))
        };
        let table = |key: &str| -> Result<HashMap<String, f64>, String> {
            data[key].as_object().and_then(|o| o.iter().map(|(k, v)| v.as_f64().map(|n| (k.clone(), n))).collect())
                .ok_or_else(|| format!("spelling data: \"{key}\" is missing or not an object of numbers"))
        };
        let settings = &data["settings"];
        let num = |key: &str| settings[key].as_f64().ok_or_else(|| format!("spelling data: settings.{key} is missing or not a number"));
        let flag = |key: &str| settings[key].as_bool().ok_or_else(|| format!("spelling data: settings.{key} is missing or not a boolean"));
        let words = list("words")?;
        let on = |key: &str| data["flags"][key].as_bool().unwrap_or(false);
        let flags = Flags { lower_guard: on("lower_guard"), context: on("context"), skip: on("skip"), spell_first: on("spell_first"), channel: on("channel"), quoted: on("quoted"),
                            final_stop: on("final_stop"), affix: on("affix"), risky: on("risky"), foreign: on("foreign") };
        let num_if = |on: bool, key: &str| if on { num(key) } else { Ok(0.0) };
        let chat = if data["chat"].is_null() { Vec::new() } else { list("chat")? };
        let mut spell = Spell {
            lower: words.iter().map(|w| w.to_lowercase()).collect(),
            words: words.into_iter().collect(),
            counts: table("counts")?,
            pairs: table("pairs")?,
            misspellings: list("misspellings")?.into_iter().filter(|w| !WORDS.listed_off.has(w)).collect(),
            informal: list("informal")?.into_iter().collect(),
            s: Settings {
                apostrophe_min: num("APOSTROPHE_MIN")?,
                common_rule: flag("COMMON_RULE")?,
                common_min_len: num("COMMON_MIN_LEN")?,
                common_unknown: num("COMMON_UNKNOWN")?,
                first_letter_rule: flag("FIRST_LETTER_RULE")?,
                split_pair_min: num("SPLIT_PAIR_MIN")?,
                sound_bonus: num("SOUND_BONUS")?,
                ratio_min: num("RATIO_MIN")?,
                two_edit_extra: num("TWO_EDIT_EXTRA")?,
                two_edit_min_count: num("TWO_EDIT_MIN_COUNT")?,
                choice_min_count: num("CHOICE_MIN_COUNT")?,
                risky_gap: num_if(flags.risky, "RISKY_GAP")?,
                foreign_min: num_if(flags.foreign, "FOREIGN_MIN")?,
                foreign_share: num_if(flags.foreign, "FOREIGN_SHARE")?,
            },
            flags,
            data_flags: flags,
            data_sp: Sp::default(),
            sw: Sw::default(),
            chat: chat.into_iter().chain(WORDS.slang.0.iter().cloned()).collect(),
            channel: Channel::default(),
            sp: {
                let parts = &data[if tier == Tier::Desktop { "sp" } else { "sp_browser" }];
                let on = |p: &str| parts[p].as_bool().unwrap_or(false);
                Sp { common: on("common"), vowelless: on("vowelless"), foreign_text: on("foreign_text"), listed_caps: on("listed_caps"),
                     real: on("real"), starts: on("starts"), listed: on("listed"), used: on("used"),
                     terms: on("terms"), ending: on("ending"),
                     closer: on("closer"), inflect: on("inflect"), irregular: on("irregular"), mined: on("mined") }
            },
            uses: {
                let list = |key: &str| format!(" {} ", data["use"][key].as_str().unwrap_or(""));
                Uses { slips: list("slips"), starts: list("starts"), used: list("used"), terms: list("terms") }
            },
            start_use: settings["START_USE"].as_f64().unwrap_or(-4.0),
            listed: data["listed"].as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default(),
            mined: data["mined"].as_object().map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default(),
            sp_common: data["sp_common"].as_f64().unwrap_or(10.0),
            sp_foreign_min: data["sp_foreign_min"].as_f64().unwrap_or(2.0),
            bf: {
                let bf = &data["bf"];
                let on = |p: &str| bf[p].as_bool().unwrap_or(false);
                Bf { agree_case: on("agree_case"), keep_rerank: on("keep_rerank"), rerank_order: on("rerank_order"),
                     k: bf["k"].as_u64().unwrap_or(8) as usize, w: bf["w"].as_f64().unwrap_or(3.0), clamp: bf["clamp"].as_f64().unwrap_or(6.0) }
            },
            reread_known: false,
        };
        spell.data_sp = spell.sp;
        for w in &WORDS.filtered.0 {
            let n = spell.counts.entry(w.clone()).or_default();
            *n = n.max(400.0); // spell.py FILTERED_COUNT
        }
        if flags.channel {
            let table = |key: &str| -> Result<HashMap<String, f64>, String> {
                data["channel"][key].as_object().and_then(|o| o.iter().map(|(k, v)| v.as_f64().map(|n| (k.clone(), n))).collect())
                    .ok_or_else(|| format!("spelling data: \"channel.{key}\" is missing or not an object of numbers"))
            };
            let c = &mut spell.channel;
            (c.edits, c.chars) = (table("edits")?, table("chars")?);
            c.drops = c.edits.iter().filter(|(k, _)| k.starts_with("del|") && k.ends_with("|'")).map(|(_, n)| n).sum();
            c.s = ChannelSettings {
                lexicon_min: num("LEXICON_MIN")?,
                long_edits_at: num("LONG_EDITS_AT")? as usize,
                common_min_len: num("CHANNEL_COMMON_MIN_LEN")?,
                freq_weight: num("FREQ_WEIGHT")?,
                context_floor: num("CONTEXT_FLOOR")?,
            };
            // spell.py lexicon(): dictionary words seen in web text that the dictionary has in lowercase (a name it has only
            // capitalized, "Emma", is never offered), ASCII, under their key without apostrophes
            for w in spell.words.iter().filter(|w| **w == w.to_lowercase()) {
                if spell.counts.get(w).copied().unwrap_or(0.0) >= c.s.lexicon_min && w.is_ascii() {
                    c.lexicon.entry(w.replace('\'', "")).or_default().push(w.clone());
                }
            }
            for name in &WORDS.names.0 {
                let key = name.to_lowercase();
                spell.counts.insert(name.to_string(), spell.counts.get(&key).copied().unwrap_or(0.0));
                c.names.push((key.replace('\'', ""), name.to_string()));
            }
            for key in c.lexicon.keys() {
                if c.buckets.len() <= key.len() {
                    c.buckets.resize_with(key.len() + 1, Vec::new);
                }
                c.buckets[key.len()].push((key.clone(), letter_mask(key.as_bytes())));
            }
        }
        Ok(spell)
    }

    /// The adopted flags spelling.json turns on, and the rule for each is on (Rule toggles: `set_switches`).
    pub fn flags(&self) -> Flags {
        self.flags
    }

    /// The flags as spelling.json has them, whatever the rules say: the channel lexicon the MLM reads is loaded by the data's flag.
    pub fn data_flags(&self) -> Flags {
        self.data_flags
    }

    /// Rule toggles: the rules' effective values. A flag or part is on when the data turns it on AND its rule is on, so a rule switched
    /// on never forces what the folder lacks. Set at the start of each check; the defaults change nothing.
    pub fn set_switches(&mut self, sw: Sw) {
        let d = self.data_flags;
        self.flags = Flags { lower_guard: d.lower_guard && sw.lower_guard, context: d.context && sw.context, skip: d.skip, spell_first: d.spell_first && sw.spell_first,
                             channel: d.channel && sw.channel, quoted: d.quoted && sw.quoted, final_stop: d.final_stop && sw.final_stop, affix: d.affix && sw.affix,
                             risky: d.risky && sw.risky, foreign: d.foreign && sw.foreign };
        self.sp = Sp { common: self.data_sp.common && sw.web_words, vowelless: self.data_sp.vowelless && sw.abbreviations, foreign_text: self.data_sp.foreign_text && sw.foreign,
                       ..self.data_sp };
        self.sw = sw;
    }

    /// The rules' effective values as last set (the MLM reads its guards from them).
    pub fn sw(&self) -> Sw {
        self.sw
    }

    /// spell.py channel_logp(): log P(typo | word) under the error model; a word's apostrophe the typo lacks is one drop.
    pub fn channel_logp(&self, typo: &str, word: &str) -> f64 {
        let c = &self.channel;
        let word = &word.to_lowercase(); // a name
        let get = |m: &HashMap<String, f64>, k: &str| m.get(k).copied().unwrap_or(0.0);
        if word.contains('\'') && !typo.contains('\'') {
            let rate = ((c.drops + 0.5) / (get(&c.chars, "'") + 15.0)).ln();
            return word.matches('\'').count() as f64 * rate + self.channel_logp(typo, &word.replace('\'', ""));
        }
        let (t, w): (Vec<char>, Vec<char>) = (typo.chars().collect(), word.chars().collect());
        let mut sum = 0.0;
        for (op, a, b) in align(&t, &w) {
            let opportunity = if op == "del" || op == "trans" { format!("{a}{b}") } else { a.to_string() };
            sum += ((get(&c.edits, &format!("{op}|{a}|{b}")) + 0.5) / (get(&c.chars, &opportunity) + 15.0)).ln();
        }
        sum
    }

    /// How well `word` explains the letters `typo`, whatever the sentence says.
    fn typed(&self, typo: &str, word: &str) -> f64 {
        self.channel_logp(typo, word) + self.channel.s.freq_weight * (self.count(word.split(' ').next().unwrap_or(word)) + 1.0).ln()
    }

    /// What the letters say beyond the channel's edits: a letter doubled or left single, a vowel swapped, letters in another order and a kept ending
    /// are the usual slips; a new first letter and a possessive are not.
    fn letters(w: &str, x: &str) -> f64 {
        if x.contains(' ') || x.contains('\'') && !x.ends_with("'s") {
            return 0.0; // "my hed hurts": no "he'd"
        }
        let y = x.replace('\'', "").to_lowercase();
        let single = |s: &str| { let mut v: Vec<char> = s.chars().collect(); v.dedup(); v };
        let consonants = |v: &[char]| v.iter().copied().filter(|c| !"aeiouy".contains(*c)).collect::<Vec<_>>();
        let sorted = |s: &str| { let mut v: Vec<char> = s.chars().collect(); v.sort_unstable(); v };
        let end = |s: &str| s.chars().rev().take(2).collect::<Vec<_>>();
        let (a, b, swap) = (single(w), single(&y), slipped(w, &y));
        [(a == b, DOUBLED), (swap || consonants(&a) == consonants(&b), SAME_CONSONANTS), (sorted(w) == sorted(&y), SAME_LETTERS), (swap || end(w) == end(&y), SAME_END),
         (w.chars().next() != y.chars().next(), NEW_FIRST), (x.ends_with("'s"), POSSESSIVE)].iter().filter(|f| f.0).map(|f| f.1).sum()
    }

    /// spell.py plain_slip(): a long word that is a common one but for a letter doubled or left single ("Personaly"), or, longer still, for a vowel or two
    /// letters the other way round ("Definetely"): no name is that near.
    fn plain_slip(&self, w: &str, x: &str) -> bool {
        let single = |s: &str| { let mut v: Vec<char> = s.chars().collect(); v.dedup(); v };
        let end = |s: &str| s.chars().rev().take(3).collect::<Vec<_>>();
        let unseen = self.count(w) <= CLEAR_COUNT.max(self.count(x) / 200.0); // "Watters" and "Wallington" are people
        w.len() >= PLAIN_LEN && self.count(x) >= NAME_COUNT && single(w) == single(x) && (unseen || w.len() < x.len())
            || w.len() >= PLAIN_LEN + 2 && unseen && self.count(x) >= 5.0 * NAME_COUNT && end(w) == end(x) && Self::letters(w, x) >= SAME_CONSONANTS
    }

    /// spell.py rare_use(): slips of the dictionary words in reach more than explain how often w is seen.
    fn rare_use(&self, w: &str, found: &HashSet<String>) -> bool {
        if !in_list(&self.uses.used, w) && found.iter().any(|c| !c.contains(' ') && self.plain_slip(w, c)) {
            return true;
        }
        let best = found.iter().filter(|c| !c.contains(' ')).map(|c| (100.0 * self.count(c).max(1.0)).ln() + self.channel_logp(w, c)).fold(f64::NEG_INFINITY, f64::max);
        best.is_finite() && !in_list(&self.uses.used, w) && !in_list(&self.uses.starts, w) && (4f64.ln() - best < self.start_use || self.no_name(w, found))
    }

    /// `w` is a known word with an ending or a beginning, or two of them ("payings", "untasty", "modlist"), and `x` has nothing of it.
    fn made_of(&self, w: &str, x: &str) -> bool {
        let known = |s: &str, n: usize| s.len() >= n && self.count(s) >= MADE_COUNT && self.known(s);
        ["s", "es", "ed", "al", "er"].iter().any(|e| w.strip_suffix(e).is_some_and(|b| known(b, 5) && !x.starts_with(&b[..b.len() - 1])))
            || ["un", "non", "re", "over", "under"].iter().any(|p| w.strip_prefix(p).is_some_and(|b| known(b, 4) && !x.ends_with(&b[1..])))
            || (3..w.len().saturating_sub(3)).any(|i| known(&w[..i], 3) && known(&w[i..], 4))
    }

    /// spell.py first_letter(): a first letter missing or typed before the word ("articularly", "sbegan"), or a third s at its end ("addresss").
    fn first_letter(&self, w: &str) -> Option<String> {
        if self.count(w) > 2.0 || w.len() < 5 || !w.bytes().all(|c| c.is_ascii_lowercase()) || in_list(&self.uses.used, w) || in_list(&self.uses.terms, w) {
            return None;
        }
        let (b, one_less) = (w.as_bytes(), &w[..w.len() - 1]);
        if w.ends_with("sss") {
            return (w.len() > 5 && self.known(one_less) && self.count(one_less) >= 20.0).then(|| one_less.to_string());
        }
        let near: HashSet<String> = one_edit(w).into_iter().filter(|c| !c.contains('\'') && self.count(c) >= 50.0 && self.known(c)).collect();
        let x = near.iter().next().filter(|_| near.len() == 1)?;
        let sure = if &x[1..] == w { self.count(x) >= if w.len() > 5 { 200.0 } else { 1000.0 } }
            else { *x == w[1..] && w.len() > 5 && !matches!(b[0], b'a' | b'e' | b'i') && self.count(x) >= 200.0 && !WORDS.after_letter.has(x) };
        sure.then(|| x.clone())
    }

    /// Somebody who does it, made of a word ("commenters", "promenaders"), and no slip of "-or" or of a doubled letter ("visiter", "controler").
    fn doer(&self, w: &str) -> bool {
        let Some(base) = w.strip_suffix("ers").or_else(|| w.strip_suffix("er")).filter(|b| b.len() >= 5 && b.bytes().all(|c| c.is_ascii_lowercase()) && !b.ends_with('y')) else { return false };
        [base.to_string(), format!("{base}e")].iter().any(|b| self.count(b) >= MADE_COUNT && self.known(b))
            && !self.known(&format!("{base}or")) && !self.known(&format!("{base}{}er", &base[base.len() - 1..]))
    }

    /// A long word no writer uses, letters away from one word and far from every other: a slip even with a capital ("Luckilly I could").
    fn no_name(&self, w: &str, found: &HashSet<String>) -> bool {
        let typed = |x: &String| self.typed(w, x);
        let Some(top) = found.iter().filter(|x| !x.contains([' ', '\''])).max_by(|a, b| typed(a).total_cmp(&typed(b)).then_with(|| b.cmp(a))) else { return false };
        self.count(w) <= 0.0 && w.len() as f64 >= NAME_LEN && self.count(top) >= NAME_COUNT && !risky(w, top) && typed(top) >= NAME_TYPED
            && found.iter().all(|x| x == top || one_stem(x, top) || typed(top) - typed(x) >= NAME_LEAD)
    }

    /// The everyday name a capitalized word nobody else writes is a slip of ("Wednsday", "Phillipines").
    fn near_name(&self, word: &str, left: &str) -> Option<&String> {
        let w = word.to_lowercase();
        let place = WORDS.names_follow.has(&left.to_lowercase()); // "in Itlay": no person
        if w.len() < if place { NAME_MIN - 1 } else { NAME_MIN } || !w.is_ascii() || self.known(&w) || self.count(&w) > CLEAR_COUNT {
            return None;
        }
        // "Californias" and "Bostoned" are made of the name, "Lindon" and "Caminada" are other people's
        let slip = |key: &str| key.as_bytes()[0] == w.as_bytes()[0] && !w.starts_with(key) && match osa_within(w.as_bytes(), key.as_bytes(), 2) {
            1 if w.len() > key.len() => Self::letters(&w, key) >= SAME_CONSONANTS,
            // ... and so is a name with another last letter ("Virginio")
            1 => place || w.len() >= NAME_FAR && w[..w.len() - 1] != key[..key.len().min(w.len()) - 1] || w.len() != key.len() || slipped(&w, key),
            2 => w.len() > NAME_FAR && Self::letters(&w, key) >= SAME_CONSONANTS,
            _ => false,
        };
        let mut near: Vec<&String> = self.channel.names.iter().filter(|n| !n.1.contains('\'') && slip(&n.0)).map(|n| &n.1).collect();
        near.sort_by(|a, b| self.typed(&w, b).total_cmp(&self.typed(&w, a)));
        near.first().copied()
    }

    /// spell.py channel_pick() (flag 13): every lexicon word within 2 edits (3 from LONG_EDITS_AT letters) or a common two-word
    /// split, ranked by log P(typo | word) + FREQ_WEIGHT log count + CONTEXT_WEIGHT context; CHANNEL_MARGIN 0, so always sure.
    /// `opens`: a Capitalized word that opens a sentence, checked only when slips more than explain its use.
    fn channel_pick(&self, word: &str, w: &str, context: Option<(&Context, usize)>, place: Option<Place>, opens: bool) -> Result<Option<Candidates>, String> {
        let c = &self.channel;
        let wb = w.as_bytes();
        let cut = if wb.len() < c.s.long_edits_at { 2 } else { 3 };
        let mine = letter_mask(wb);
        let mut found: HashSet<String> = HashSet::new();
        for n in 1.max(wb.len().saturating_sub(cut))..=wb.len() + cut {
            for (key, m) in c.buckets.get(n).map_or(&[][..], |b| b.as_slice()) {
                if (m & !mine).count_ones() as usize > cut || (mine & !m).count_ones() as usize > cut || osa_within(wb, key.as_bytes(), cut) > cut {
                    continue;
                }
                found.extend(c.lexicon[key].iter().cloned());
            }
        }
        found.remove(w);
        for (key, name) in c.names.iter().filter(|_| !opens) {
            if osa_within(wb, key.as_bytes(), cut) <= cut {
                found.remove(&name.to_lowercase());
                found.insert(name.clone());
            }
        }
        if self.s.first_letter_rule && wb.get(1) != Some(&wb[0]) {
            found.remove(&w.chars().skip(1).collect::<String>());
        }
        if self.flags.affix {
            found.retain(|c| self.keeps_affix(w, c)); // Affixes, risky fixes and other languages
        }
        // "watchs" is "watches", not "watch's"
        if w.ends_with('s') {
            let plural = |c: &str| c.strip_suffix("'s").is_some_and(|b| [format!("{b}s"), format!("{b}es"), format!("{}ies", b.strip_suffix('y').unwrap_or("-"))].iter().any(|p| found.contains(p) && self.count(p) > self.count(c)));
            let gone: Vec<String> = found.iter().filter(|c| plural(c)).cloned().collect();
            found.retain(|c| !gone.contains(c));
        }
        if let Some(sp) = self.split(w) {
            if sp.contains(' ') && self.pair_count(&sp) >= self.s.split_pair_min {
                found.insert(sp);
            }
        }
        // "doubtedly" isn't "undoubtedly", and a far word is no fix for one made of a word ("payings", "untasty", "modlist") or for a short one
        found.retain(|x| !["un", "in", "dis", "non", "mis"].iter().any(|p| x.strip_prefix(p) == Some(w)) && !(self.typed(w, x) < FAR && (wb.len() <= CLEAR_LEN || !x.contains(' ') && self.made_of(w, x))));
        if found.is_empty() || opens && !self.rare_use(w, &found) {
            return Ok(None);
        }
        let cased = |c: &String| match c.split_once(' ') {
            Some((a, b)) => format!("{} {b}", same_case(word, a)),
            None => same_case(word, c),
        };
        let found: Vec<String> = found.into_iter().collect();
        let options: Vec<String> = found.iter().map(cased).collect();
        let model = context.map(|(ctx, start)| ctx.scores(start, &options, c.s.context_floor));
        let first_count = |x: &str| self.count(x.split(' ').next().unwrap_or(x));
        let mut ranked: Vec<(f64, &String)> = found.iter().enumerate().map(|(k, x)| {
            (self.channel_logp(w, x) + Self::letters(w, x) + RANK_COUNT * (x.split(' ').map(|p| self.count(p)).fold(f64::INFINITY, f64::min) + 1.0).ln() + RANK_CONTEXT * model.as_ref().map_or(0.0, |m| m[k]), x)
        }).collect();
        ranked.sort_by(rank_order);
        let typed: HashMap<&String, f64> = found.iter().map(|x| (x, self.typed(w, x))).collect();
        // A word is common enough to be meant if it is seen RATIO_MIN times as often as the slip ("barkd" is "barked", however rare that is), or if
        // the slip is no word anybody writes and nothing else is near its letters ("hurreidly": "hurriedly")
        let common = |x: &String| first_count(x) >= self.s.ratio_min * self.count(w).max(1.0) || w.strip_suffix('d').is_some_and(|stem| x.strip_suffix("ed") == Some(stem));
        let clear = |x: &String| self.count(w) <= CLEAR_COUNT && w.len() >= CLEAR_LEN && !x.contains(' ') && !x.ends_with(w) && typed[x] >= CLEAR_TYPED && !risky(w, x)
            && found.iter().all(|y| y == x || typed[x] - typed[y] >= if one_stem(x, y) { 0.0 } else { RARE_LEAD });
        let nearest = |rare: bool| ranked.iter().map(|r| r.1).filter(|x| common(x) != rare).max_by(|a, b| typed[a].total_cmp(&typed[b]).then_with(|| b.cmp(a)));
        if let Some(rare) = nearest(true) {
            if clear(rare) {
                let at = ranked.iter().position(|r| r.1 == rare).unwrap_or(0);
                let it = ranked.remove(at);
                ranked.insert(0, it);
            } else if w.len() >= CLEAR_LEN && self.count(w) <= CLEAR_COUNT && nearest(false).is_some_and(|x| typed[x] >= RIVAL_TYPED && typed[rare] - typed[x] < RARE_LEAD) {
                ranked.retain(|r| common(r.1)); // "ghotic" is "gothic", whatever "photic" is
            }
        }
        // spell.py channel_pick's decide(): the first of `list` if it is commoner than the word by RATIO_MIN
        let decide = |list: &[(f64, &String)]| -> Option<Candidates> {
            let top = list[0].1;
            if !common(top) && !clear(top) {
                return None;
            }
            // "risky": a new first letter or 3+ changes must beat a runner-up by RISKY_GAP; otherwise the writer gets a list
            if self.flags.risky && risky(w, top) && !(list.len() > 1 && list[0].0 - list[1].0 >= self.s.risky_gap) {
                let shown: Vec<String> = list.iter().filter(|(_, x)| first_count(x) >= self.s.choice_min_count).take(3).map(|(_, x)| cased(x)).collect();
                return Some(Candidates { words: if shown.is_empty() { vec![cased(top)] } else { shown }, sure: false });
            }
            Some(Candidates { words: vec![cased(top)], sure: true })
        };
        let mut before = decide(&ranked);
        let Some(place) = place.filter(|_| self.bf.keep_rerank) else { return Ok(before) };
        // "tripple": "cripple" is too bold a fix to be sure of, but it doesn't stand in the way of "triple"
        let mut must_read = false;
        if before.as_ref().is_some_and(|b| !b.sure) && w.len() >= CLEAR_LEN && place.last && !self.listed.contains_key(w) {
            let plain: Vec<(f64, &String)> = ranked.iter().copied().filter(|r| !risky(w, r.1) && common(r.1) && !r.1.ends_with(w)).collect();
            if plain.iter().any(|r| typed[r.1] >= CLEAR_TYPED && ranked.iter().all(|x| typed[x.1] - typed[r.1] < LETTERS_GAP)) {
                (ranked, must_read) = (plain, true);
                before = decide(&ranked);
            }
        }
        if self.bf.rerank_order && !before.as_ref().is_some_and(|b| b.sure) {
            return Ok(before); // the reading picks WHICH word, never WHETHER
        }
        // two letters typed the other way round, and nothing else near: no reading beats that ("a wrong trun": turn)
        if let Some(&slip) = ranked.iter().find(|r| slipped(w, r.1)) {
            if ranked.iter().all(|r| r.1 == slip.1 || same_word(r.1, slip.1) || self.typed(w, slip.1) - self.typed(w, r.1) >= SLIP_LEAD) {
                return Ok(decide(&std::iter::once(slip).chain(ranked.iter().copied().filter(|r| r.1 != slip.1)).collect::<Vec<_>>()));
            }
        }
        // the reading picks among words that explain the letters about as well: "brokn" is no "brown", however well that reads
        let best = ranked.iter().map(|r| (self.typed(w, r.1), r.1)).max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.1.cmp(a.1)));
        if let Some((best, top)) = best {
            ranked.retain(|r| best - self.typed(w, r.1) < LETTERS_GAP || one_stem(r.1, top));
        }
        // "keep_rerank": the k best are put in the sentence and the main tagger reads each in place; its keep probability (as a
        // logit clamped to +-clamp) is added at weight w ("motives denigy the": density 0.54, deny 0.999).
        let k = self.bf.k.min(ranked.len());
        let sentences: Vec<String> = ranked[..k].iter().map(|(_, x)| {
            format!("{}{}{}", String::from_iter(&place.chars[..place.start]), cased(x), String::from_iter(&place.chars[place.end..]))
        }).collect();
        let keeps = (place.keep)(&sentences, place.start)?;
        if keeps.len() != k {
            return Err(format!("the tagger gave {} keep probabilities for {k} sentences", keeps.len()));
        }
        let again = rerank_top(&ranked, &keeps, k, RANK_KEEP, self.bf.clamp);
        let again = if self.sp.inflect { keep_ending(w, again, self.bf.k) } else { again };
        if must_read && !ranked[..k].iter().zip(&keeps).any(|(r, &p)| r.1 == again[0].1 && p >= PLAIN_KEEP) {
            return Ok(None);
        }
        // a sure word is no less sure for its rivals being gone ("cetchup")
        let after = decide(&again).filter(|a| {
            // how often such a pick is what the writer meant, fitted on real slips: under SURE the word is left alone
            let at = ranked[..k].iter().position(|r| r.1 == again[0].1);
            let logit = |p: f64| { let p = p.clamp(1e-6, 1.0 - 1e-6); (p / (1.0 - p)).ln().clamp(-self.bf.clamp, self.bf.clamp) };
            let x = again[0].1;
            let context = model.as_ref().and_then(|m| found.iter().position(|f| f == x).map(|i| m[i])).unwrap_or(0.0);
            let score = 0.99 + 0.16 * self.typed(w, x) - 0.46 * (self.count(w) + 1.0).ln() + 0.44 * at.map_or(0.0, |i| logit(keeps[i])) + 0.27 * context
                - if x.as_bytes()[0].to_ascii_lowercase() != wb[0] { 0.57 } else { 0.0 };
            !a.sure || self.listed.contains_key(w) || score >= SURE || x.contains(' ') || w.len() >= CLEAR_LEN && Self::letters(w, x) >= SAME_CONSONANTS
        });
        Ok(match (after, before) { (Some(a), Some(b)) if b.sure && (!a.sure || a.words[0] == b.words[0]) => Some(b), (a, _) => a })
    }

    /// The lexicon words (spell.lexicon(): dictionary words seen in web text, ASCII, lowercase) whose key without apostrophes is within
    /// `cut` OSA edits of `key` (a-z letters only): everyday_mlm.candidates' search (rapidfuzz process.extract, score_cutoff).
    pub fn lexicon_near(&self, key: &str, cut: usize) -> Vec<&str> {
        let (kb, mine) = (key.as_bytes(), letter_mask(key.as_bytes()));
        let mut found = Vec::new();
        for n in 1.max(kb.len().saturating_sub(cut))..=kb.len() + cut {
            for (k, m) in self.channel.buckets.get(n).map_or(&[][..], |b| b.as_slice()) {
                if (m & !mine).count_ones() as usize <= cut && (mine & !m).count_ones() as usize <= cut && osa_within(kb, k.as_bytes(), cut) <= cut {
                    found.extend(self.channel.lexicon[k].iter().map(String::as_str));
                }
            }
        }
        found
    }

    /// spell.py keeps_affix: false when `old` is one unknown word made of a productive prefix or suffix on a lexicon word of
    /// 4+ letters and `new` (one word) drops that affix ("unfollowed" -> "followed").
    pub fn keeps_affix(&self, old: &str, new: &str) -> bool {
        let (w, c) = (old.to_lowercase(), new.to_lowercase());
        if !is(&ALPHA, &w) || !is(&ALPHA, &c) || self.known(&w) {
            return true;
        }
        let stem = |s: &str| s.chars().count() >= 4 && self.channel.lexicon.contains_key(s);
        !(PREFIXES.iter().any(|p| w.strip_prefix(p).is_some_and(stem) && !c.starts_with(p))
            || SUFFIXES.iter().any(|x| w.strip_suffix(x).is_some_and(stem) && !c.ends_with(x)))
    }

    /// spell.py foreign: FOREIGN_MIN+ of the sentence's lowercase words (links, handles, tags left out) missing from the
    /// dictionary, FOREIGN_SHARE of its words or more; chat words and contractions without their apostrophe don't count, words
    /// with letters outside ASCII do.
    pub fn foreign(&self, text: &str) -> bool {
        self.foreign_min(text, self.s.foreign_min)
    }

    /// `foreign` with another minimum (spell.py foreign(text, minimum)): "foreign_text" asks of the whole message with `sp_foreign_min`.
    pub fn foreign_min(&self, text: &str, minimum: f64) -> bool {
        self.foreign_with(text, minimum, self.s.foreign_share)
    }

    /// `foreign` with another share (spell.py foreign(text, None, share)).
    pub fn foreign_share(&self, text: &str, share: f64) -> bool {
        self.foreign_with(text, self.s.foreign_min, share)
    }

    /// `foreign_min` with another share too (spell.py foreign(text, minimum, share)).
    pub fn foreign_with(&self, text: &str, minimum: f64, share: f64) -> bool {
        let text = LINKY.replace_all(text, " ").into_owned();
        let words: Vec<&str> = WORD.find_iter(text.as_str()).flatten().map(|m| m.as_str()).collect();
        let contraction = |w: &str| (1..w.chars().count()).any(|i| {
            let k = w.char_indices().nth(i).map_or(w.len(), |(b, _)| b);
            self.known(&format!("{}'{}", &w[..k], &w[k..]))
        });
        // a well-known typo is English: two of them ("i dont konw waht to do") don't make a message foreign
        let typo = |w: &str| self.misspellings.contains(w) || self.listed.contains_key(w) || in_list(&self.uses.slips, w);
        let odd = |w: &str| !w.is_ascii() || (is_lower(w) && !self.known(w) && !self.chat.contains(w) && !contraction(w) && !typo(w));
        let foreign = |n: usize| n as f64 >= minimum && n as f64 >= share * words.len() as f64;
        let others = words.iter().filter(|w| WORDS.other_languages.has(w)).count();
        if others >= 2 && others as f64 >= share * words.len() as f64 {
            return true;
        }
        let mut unknown: Vec<&str> = words.iter().copied().filter(|w| odd(w)).collect();
        let english = words.iter().filter(|w| WORDS.english.has(w)).count();
        if foreign(unknown.len()) && others == 0 && english > unknown.len() {
            return false; // "can we rescedule to thrusday?"
        }
        if foreign(unknown.len()) && english > 0 {
            // mostly English: a word one letter from a common one is a typo too ("we shoud order pizza tonigt")
            unknown.retain(|w| w.len() < 4 || !w.is_ascii() || !self.lexicon_near(w, 1).iter().any(|x| self.count(x) >= REREAD_COMMON));
        }
        foreign(unknown.len())
    }

    /// The spelling-restraint parts that are on (this tier's set), the rerank's fixes and the foreign_text minimum.
    pub fn sp(&self) -> Sp {
        self.sp
    }

    pub fn bf(&self) -> Bf {
        self.bf
    }

    pub fn sp_foreign_min(&self) -> f64 {
        self.sp_foreign_min
    }

    /// spell.py sp_leave(): a word missing from the dictionary that is the writer's term, name or abbreviation, so no edit may
    /// change it: "common" (3+ letters seen `sp_common`+ times in web text, not a listed misspelling: "gow", "vid"), "vowelless" (a
    /// lowercase word without a, e, i, o, u: "rlly", "pfp"). "repeat" (the whole message) was not adopted, so there is no message arg.
    pub fn sp_leave(&self, word: &str) -> bool {
        let w = word.to_lowercase();
        if !self.sp.any() || w.is_empty() || !w.chars().all(|c| c.is_ascii_lowercase()) || self.known(&w) || self.mined(&w).is_some() {
            return false;
        }
        if self.term(&w) {
            return true;
        }
        if self.sp.common && w.len() >= 3 && self.count(&w) >= self.sp_common && !self.misspellings.contains(&w) && !(self.sp.real && w.len() > 3 && in_list(&self.uses.slips, &w)) {
            return true;
        }
        self.sp.vowelless && word == w && !w.contains(['a', 'e', 'i', 'o', 'u'])
    }

    /// spell.py term(): a technical word or name that human editors never correct ("ldap")
    pub fn term(&self, word: &str) -> bool {
        self.sp.terms && in_list(&self.uses.terms, &word.to_lowercase())
    }

    /// spell.py irregular() (SP "irregular"): "teached" is left to the grammar model and the table of rule "overreg", which runs last.
    pub fn irregular(&self, word: &str) -> bool {
        self.sp.irregular && self.sw.overreg && crate::rules_new::in_irregular_table(&word.to_lowercase()) && !self.known(word)
    }

    /// The next word of `text` is one of `names` or a slip of one ("to thrusday").
    pub fn name_next(&self, text: &str) -> bool {
        let w = words_of(text).first().map_or(String::new(), |f| f.0.to_lowercase());
        w.len() >= NAME_MIN && w.is_ascii() && self.channel.names.iter().any(|n| n.0 == w || n.0.as_bytes()[0] == w.as_bytes()[0] && !self.known(&w) && osa_within(w.as_bytes(), n.0.as_bytes(), 2) <= 2 && Self::letters(&w, &n.0) >= SAME_CONSONANTS)
    }

    /// `word` is one of `names`.
    pub fn is_name(&self, word: &str) -> bool {
        self.channel.names.iter().any(|n| n.1 == word)
    }

    /// The one word people mean by a listed misspelling ("ommited": "omitted", not "committed"), without the entries that mean something else.
    pub(crate) fn listed_fix(&self, w: &str) -> Option<&String> {
        self.listed.get(w).filter(|_| !WORDS.listed_off.has(w))
    }

    /// spell.py mined() (SP "mined"): the correction editors agree on for this typo.
    fn mined(&self, word: &str) -> Option<&String> {
        if self.sp.mined { self.mined.get(&word.to_lowercase()) } else { None }
    }

    /// spell.py own_ending(): the layer's `fix` is one letter from the typed word and keeps its last two letters, the model's word is further away and doesn't
    /// ("frequecies": "frequencies", not "frequently"). SP "closer": the endings don't matter ("belife": "belief", not "believed").
    pub fn own_ending(&self, word: &str, model: &str, fix: &str) -> bool {
        let (w, m, f) = (word.to_lowercase(), model.to_lowercase(), fix.to_lowercase());
        if f.contains(' ') && f.replace(' ', "") == w && m.chars().filter(char::is_ascii_lowercase).collect::<String>() != w {
            return true; // "fastfood" is "fast food", not "fast"
        }
        if m.trim_end_matches(['.', ',', '!', '?']).ends_with("ing") && !f.ends_with("ing") && !w.chars().rev().take(3).collect::<String>().contains("ni") && one_stem(&m, &f) {
            return false; // "without apprecciate": the sentence wants "appreciating"
        }
        if m != f && (self.mined(&w) == Some(&f) || self.listed_fix(&w) == Some(&f) && !same_word(&m, &f) && !one_stem(&m, &f)) {
            return true;
        }
        let m = m.trim_end_matches(['.', ',', '!', '?']);
        let word = |x: &str| !x.is_empty() && x.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'');
        if word(&w) && word(m) && word(&f) && m != f && !self.known(&w) && !same_word(m, &f) && !one_stem(m, &f) && self.typed(&w, &f) - self.typed(&w, m) >= OWN_LEAD {
            return true; // the letters say "down" for "donw", whatever the model's "on" makes of the sentence
        }
        let end = |s: &str| s[s.len().saturating_sub(2)..].to_string();
        [&w, m, &f].iter().all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_lowercase()))
            && (f.starts_with(m) && f.len() - m.len() > 2 || self.sp.closer || self.sp.ending && end(&f) == end(&w) && end(m) != end(&w))
            && osa_within(w.as_bytes(), f.as_bytes(), 1) == 1
            && osa_within(w.as_bytes(), m.as_bytes(), 1) > 1
    }

    /// spell.py NO_PLURAL: nouns that take no -s, so "informations" -> "information" is a fix (not "thats" -> "that")
    const NO_PLURAL: &str = "information feedback advice equipment furniture homework luggage baggage knowledge software research evidence children women men people";

    /// spell.py sp_same(): the word's letters survive in the replacement (an apostrophe, a space or a capital: "thats" -> "That's").
    /// A negative's agreement fix ("dont" -> "doesn't") and a dropped plural s ("informations" -> "information") are fixes too (the meaning guard plan).
    pub fn sp_same(&self, word: &str, replacement: &str) -> bool {
        let (w, new) = (word.to_lowercase().replace('\'', ""), replacement.to_lowercase().replace('’', "'"));
        let letters: String = new.chars().filter(|c| c.is_ascii_lowercase()).collect();
        letters.contains(&w) || self.vowel_slip(&w, &new)
            || (w.ends_with("nt") && new.split(|c: char| !(c.is_ascii_lowercase() || c == '\'')).any(|p| p.ends_with("n't")))
            || (w.ends_with('s') && Self::NO_PLURAL.split(' ').any(|n| n == &w[..w.len() - 1]) && new.split(|c: char| !c.is_ascii_lowercase()).any(|p| p == &w[..w.len() - 1]))
    }

    /// spell.py vowel_slip(): `w` is `x` with one vowel typed as the key beside it ("wprk": "work"): no abbreviation, if nobody writes `w`.
    fn vowel_slip(&self, w: &str, x: &str) -> bool {
        let beside = |vowel: u8| match vowel { b'a' => "qwsz", b'e' => "wrsd", b'i' => "jk", b'o' => "klp", b'u' => "hjy", _ => "" };
        let mut off = w.bytes().zip(x.bytes()).filter(|(a, b)| a != b);
        w.len() == x.len() && w.len() >= 4 && off.next().is_some_and(|(a, b)| beside(b).as_bytes().contains(&a)) && off.next().is_none() && self.count(w) == 0.0 && !self.term(w)
    }

    pub fn load(data: &Value) -> Spell {
        Spell::try_load(data).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn known(&self, w: &str) -> bool {
        self.words.contains(w) || self.lower.contains(&w.to_lowercase())
    }

    /// "HEllo", "THe": shift held too long on an everyday word. The word as it was meant, or None ("PCs" and "PhDs" are right).
    fn two_capitals(&self, word: &str, opens: bool) -> Option<String> {
        let (b, w) = (word.as_bytes(), word.to_lowercase());
        let held = b.len() > 2 && b[..2].iter().all(u8::is_ascii_uppercase) && b[2..].iter().all(u8::is_ascii_lowercase) && !(b.len() == 3 && b[2] == b's');
        (held && self.words.contains(&w) && self.count(&w) >= 200.0).then(|| if opens { format!("{}{}", &word[..1], &w[1..]) } else { w })
    }

    /// The dictionary holds `w` exactly as written (spell.dictionary()[0]): "Johnson" is in it as a name, "johnson" is not.
    pub fn has_exact(&self, w: &str) -> bool {
        self.words.contains(w)
    }

    /// spelling.json's chat list (spell.CHAT): words like "lol" and "idk".
    pub fn is_chat(&self, w: &str) -> bool {
        self.chat.contains(w)
    }

    /// spell.counts().get(w, 0): web-text count.
    pub fn count(&self, w: &str) -> f64 {
        self.counts.get(w).copied().unwrap_or(0.0)
    }

    pub fn pair_count(&self, p: &str) -> f64 {
        self.pairs.get(p).copied().unwrap_or(0.0)
    }

    /// Dictionary words two edits away, in the JS Set's order.
    fn two_edits(&self, word: &str) -> Vec<String> {
        let (mut out, mut seen) = (Vec::new(), HashSet::new());
        for w1 in one_edit(word) {
            for w2 in one_edit(&w1) {
                if w2 != word && self.lower.contains(&w2) && seen.insert(w2.clone()) {
                    out.push(w2);
                }
            }
        }
        out
    }

    /// A run-together word as "a b" (the split whose rarer half is most common), or a letters+digits word split in two.
    fn split(&self, word: &str) -> Option<String> {
        if self.known(word) {
            return None;
        }
        if let Ok(Some(c)) = DIGITS.captures(word) {
            let parts: Vec<&str> = (1..=4).filter_map(|i| c.get(i)).map(|m| m.as_str()).filter(|s| !s.is_empty()).collect();
            let (a, b) = (parts[0], parts[1]);
            return (self.known(a) || self.known(b)).then(|| format!("{a} {b}"));
        }
        if !is(&ALPHA, word) {
            return None;
        }
        let w: Vec<char> = word.chars().collect();
        let key = |a: &str, b: &str| self.count(&a.to_lowercase()).min(self.count(&b.to_lowercase()));
        let mut best: Option<(String, String)> = None;
        for i in 1..w.len() {
            let (a, b): (String, String) = (w[..i].iter().collect(), w[i..].iter().collect());
            let half = |s: &str| self.known(s) && (s.len() > 2 || short_word(s));
            if !(half(&a) && half(&b)) {
                continue;
            }
            // Python: max by (the rarer half's count, the pair itself): ties go to the later pair in string order.
            let better = best.as_ref().is_none_or(|(ma, mb)| {
                let (ko, km) = (key(&a, &b), key(ma, mb));
                ko > km || (ko == km && format!("{a},{b}") > format!("{ma},{mb}"))
            });
            if better {
                best = Some((a, b));
            }
        }
        best.map(|(a, b)| format!("{a} {b}"))
    }

    /// spell.py with_small_word: a small word and a common one run together ("lecturerof", "hisdistrict"), where the two are seen side by side and no word
    /// is a letter away.
    fn with_small_word(&self, w: &str) -> Option<String> {
        const FIRST: &[&str] = &["the", "his", "her", "their", "our", "your", "this", "that", "these", "those", "with", "from", "was", "were", "has", "have", "been", "and", "for", "are",
                                 "into", "very", "would", "could", "should", "will", "can", "not"];
        const LAST: &[&str] = &["of", "and", "the", "for", "with", "from", "that", "was", "were", "has", "have", "are", "will", "is", "to", "in", "on", "at"];
        if w.len() < 7 || self.count(w) > 1.0 {
            return None;
        }
        let first = FIRST.iter().filter_map(|p| w.strip_prefix(p).map(|rest| (rest, format!("{p} {rest}"))));
        let last = LAST.iter().filter_map(|p| w.strip_suffix(p).map(|rest| (rest, format!("{rest} {p}"))));
        let two = first.chain(last).find(|(rest, s)| rest.len() > 3 && self.count(rest) >= 100.0 && self.known(rest) && self.pair_count(s) >= PAIR_MIN)?.1;
        (!self.lexicon_near(w, 1).iter().any(|x| *x != w)).then_some(two)
    }

    /// spell.py run_together: two common words nobody writes as one ("diningroom", "theirown"), where they often stand side by side and no usual
    /// word is a letter away ("importand" is "important").
    fn run_together(&self, w: &str) -> Option<String> {
        if let Some(two) = self.with_small_word(w) {
            return Some(two);
        }
        if w.len() < 7 || self.count(w) > 3.0 {
            return None;
        }
        let s = self.split(w).filter(|s| s.split(' ').count() == 2 && s.split(' ').all(|x| x.len() > 2) && self.pair_count(s) >= self.s.split_pair_min)?;
        (!self.lexicon_near(w, 1).iter().any(|x| *x != w && self.count(x) >= 20.0)).then_some(s)
    }

    /// nitpicky_model/spell.py candidates(): up to 3 ranked fixes and whether the first is sure; None if it isn't a misspelling.
    /// `context`: flag 4's label probabilities and the word's start in the sentence.
    pub fn candidates(&self, word: &str, left: &str, right: &str, context: Option<(&Context, usize)>) -> Option<Candidates> {
        self.candidates_in(word, left, right, context, None, false).unwrap_or(None) // no rerank, so no tagger to fail
    }

    /// `candidates` with keep_rerank: `place` is the word in its sentence, with the tagger to ask (only used with context).
    fn candidates_in(&self, word: &str, left: &str, right: &str, context: Option<(&Context, usize)>, place: Option<Place>, start: bool) -> Result<Option<Candidates>, String> {
        const K: usize = 3;
        const MARGIN: f64 = 2.0;
        let s = &self.s;
        // rule "names": off = a Capitalized word is checked too (spell.py's `title`), as a sentence start is
        let capital = word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && word.len() > 1 && is_lower(&word[1..]);
        // SP "listed_caps": a listed misspelling is no name, even Capitalized ("Nowdays" opening a sentence); only the listed words
        let title = capital && (!self.sw.names || self.sp.listed_caps && self.misspellings.contains(&word.to_lowercase()));
        let opens = capital && !title && start && self.sp.starts && word.len() > 3;
        if self.irregular(word) {
            return Ok(None);
        }
        if let Some(name) = self.near_name(word, left).filter(|_| capital) {
            return Ok(Some(Candidates { words: vec![name.clone()], sure: true }));
        }
        if !is(&ALPHA, word) || self.known(word) || word.chars().count() < 3 || !(is_lower(word) || title || opens) || self.informal.contains(word) {
            return Ok(None);
        }
        let tail: Vec<char> = word.chars().rev().take(3).collect();
        if self.flags.skip && self.sw.chat_words && (self.chat.contains(&word.to_lowercase())
            || (tail.len() == 3 && tail[0] == tail[1] && tail[1] == tail[2] && self.first_letter(word).is_none())) {
            return Ok(None); // "yasss", "sooo": drawn out on purpose
        }
        // "partys", "bodys", "marryed": a y after a consonant
        for (end, right) in [("ys", "ies"), ("yed", "ied")] {
            if let Some(stem) = word.strip_suffix(end).filter(|s| s.len() > 1 && !s.ends_with(['a', 'e', 'i', 'o', 'u'])) {
                let fix = format!("{stem}{right}");
                if self.lower.contains(&fix.to_lowercase()) && self.lower.contains(&format!("{stem}y").to_lowercase()) {
                    return Ok(Some(Candidates { words: vec![fix], sure: true }));
                }
            }
        }
        if let Some(two) = Some(word).filter(|w| is_lower(w)).and_then(|w| self.run_together(w)) {
            return Ok(Some(Candidates { words: vec![two], sure: true }));
        }
        if let Some(c) = self.mined(word) {
            return Ok(Some(Candidates { words: vec![same_case(word, c)], sure: true }));
        }
        let (w, left, right) = (word.to_lowercase(), left.to_lowercase(), right.to_lowercase());
        let wc: Vec<char> = w.chars().collect();
        let mut apostrophe: Option<String> = None;
        for i in 1..wc.len() {
            let c = format!("{}'{}", String::from_iter(&wc[..i]), String::from_iter(&wc[i..]));
            if self.lower.contains(&c) && self.count(&c) >= s.apostrophe_min && apostrophe.as_ref().is_none_or(|m| self.count(&c) > self.count(m)) {
                apostrophe = Some(c);
            }
        }
        if let Some(c) = apostrophe {
            return Ok(Some(Candidates { words: vec![same_case(word, &c)], sure: true }));
        }
        let min_len = if self.flags.channel { self.channel.s.common_min_len } else { s.common_min_len };
        if s.common_rule && wc.len() as f64 >= min_len && self.count(&w) >= s.common_unknown && !self.misspellings.contains(&w) && !(self.sp.real && in_list(&self.uses.slips, &w)) {
            return Ok(None);
        }
        if self.sp.listed && !opens {
            if let Some(c) = self.listed_fix(&w) {
                return Ok(Some(Candidates { words: vec![same_case(word, c)], sure: true }));
            }
        }
        if WORDS.other_languages.has(&w) || self.doer(&w) {
            return Ok(None); // "muy" is no "may"
        }
        if let Some(x) = self.first_letter(&w).filter(|_| word == w) {
            return Ok(Some(Candidates { words: vec![x], sure: true }));
        }
        if self.flags.channel {
            let picked = self.channel_pick(word, &w, if self.flags.context { context } else { None }, if self.flags.context && context.is_some() { place } else { None }, opens)?;
            let name = |c: &str| !capital && self.is_name(c); // "wednsday" is in the writers' list too
            return Ok(picked.filter(|c| !self.sp.used || name(&c.words[0]) || self.misspellings.contains(&w) || self.sp_same(word, &c.words[0]) || !in_list(&self.uses.used, &w)));
        }
        let key = sound_key(&w);
        // A Map in insertion order: setting a key again changes its value, not its place.
        let mut found: Vec<(String, u8)> = Vec::new();
        let mut set = |c: String, v: u8| match found.iter_mut().find(|(x, _)| *x == c) {
            Some(e) => e.1 = v,
            None => found.push((c, v)),
        };
        // Two-letter edits grow with the square of the length: skipped above LONG_WORD letters (spell.py), so a keysmash can't stall.
        if wc.len() <= LONG_WORD {
            for c in self.two_edits(&w) {
                if sound_key(&c) == key {
                    set(c, 2);
                }
            }
        }
        let tail: String = wc[1..].iter().collect();
        for c in one_edit(&w) {
            if self.lower.contains(&c) && !(s.first_letter_rule && c == tail && wc[0] != wc[1]) {
                set(c, 1);
            }
        }
        if let Some(sp) = self.split(&w) {
            if sp.contains(' ') && self.pair_count(&sp) >= s.split_pair_min {
                set(sp, 1);
            }
        }
        if found.is_empty() {
            return Ok(None);
        }
        let ln = |x: f64| (x + 1.0).ln();
        let score = |c: &str, edits: u8| {
            let parts: Vec<&str> = c.split(' ').collect();
            let (first, last) = (parts[0], parts[parts.len() - 1]);
            let mut v = ln(self.count(first)) + 2.0 * ln(self.pair_count(&format!("{left} {first}"))) + 2.0 * ln(self.pair_count(&format!("{last} {right}")));
            if parts.len() == 2 {
                v = v.min(ln(self.count(last)) + 2.0 * ln(self.pair_count(&format!("{first} {last}"))) + 2.0 * ln(self.pair_count(&format!("{last} {right}"))));
            }
            v - 2.0 * (edits as f64 - 1.0) + if sound_key(&c.replace(' ', "")) == key { s.sound_bonus } else { 0.0 }
        };
        let mut ranked: Vec<(String, u8, f64)> = found.into_iter().map(|(c, e)| { let v = score(&c, e); (c, e, v) }).collect();
        ranked.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)); // stable, as Array.sort
        let first_count = |c: &str| self.count(c.split(' ').next().unwrap_or(c));
        let (top, top_edits, top_score) = (&ranked[0].0, ranked[0].1, ranked[0].2);
        if first_count(top) < s.ratio_min * self.count(&w).max(1.0) {
            return Ok(None);
        }
        let need = MARGIN + if top_edits == 2 { s.two_edit_extra } else { 0.0 };
        let sure = (ranked.len() == 1 || top_score - ranked[1].2 >= need) && !(top_edits == 2 && first_count(top) < s.two_edit_min_count);
        let cased = |c: &String| match c.split_once(' ') {
            Some((a, b)) => format!("{} {b}", same_case(word, a)),
            None => same_case(word, c),
        };
        let shown: Vec<String> = ranked.iter().filter(|r| first_count(&r.0) >= s.choice_min_count).take(K).map(|r| cased(&r.0)).collect();
        let words = if sure || shown.is_empty() { vec![cased(top)] } else { shown };
        Ok(Some(Candidates { words, sure }))
    }

    /// easy_merge.py document(): a text's word counts and the words it ever capitalizes.
    pub fn document_of(&self, text: &str) -> Doc {
        let mut doc = Doc::default();
        for (word, _, _) in words_of(text) {
            let w = word.to_lowercase();
            if word != w {
                doc.capitalized.insert(w.clone());
            }
            *doc.counts.entry(w).or_insert(0) += 1;
        }
        doc
    }

    /// grammar-engine.js docOf(): the sentence's own counts, raised to "repeated" for the document's repeated words
    /// ([word, ever capitalized]), as document_of() would give for the whole document.
    pub fn doc_of(&self, sentence: &str, doc: &[(String, bool)]) -> Doc {
        let mut own = self.document_of(sentence);
        for (w, capitalized) in doc {
            let n = own.counts.entry(w.clone()).or_insert(0);
            *n = (*n).max(2);
            if *capitalized {
                own.capitalized.insert(w.clone());
            }
        }
        own
    }

    /// easy_merge.py spelling_edits(): sure fixes on words no `taken` edit touches. doc: document_of(the whole text), so a word
    /// repeated anywhere counts as repeated (a name or term); default: this sentence alone. guard: a repeated word is still fixed
    /// when the fix is sure and the word is never capitalized in the document (learners repeat their typos; names are capitalized).
    /// `context`: flag 4's label probabilities for the sentence.
    pub fn edits(&self, sentence: &str, taken: &[Edit], doc: Option<&Doc>, guard: bool, context: Option<&Context>) -> Vec<Edit> {
        self.edits_keep(sentence, taken, doc, guard, context, None, true).unwrap_or_default() // no rerank, so no tagger to fail
    }

    /// `edits_keep` with the tagger reads of all the sentence's unknown words made in one batch (`batch`: see `batched`).
    pub fn edits_batch(&self, sentence: &str, taken: &[Edit], doc: Option<&Doc>, guard: bool, context: Option<&Context>,
                       batch: Option<KeepBatch>, last: bool) -> Result<Vec<Edit>, String> {
        match batch {
            Some(batch) => batched(batch, |keep| self.edits_keep(sentence, taken, doc, guard, context, Some(keep), last)),
            None => self.edits_keep(sentence, taken, doc, guard, context, None, last),
        }
    }

    /// Whether chars[start..end] is part of a lowercase hyphenated compound whose other parts are dictionary words ("anti-sattelite"): prose,
    /// unless it sits in a path or an address (easy_merge.spelling_edits, flag 14).
    fn in_compound(&self, chars: &[char], start: usize, end: usize) -> bool {
        let part = |c: char| c.is_ascii_alphabetic() || c == '-' || c == '/';
        let a = start - chars[..start].iter().rev().take_while(|&&c| part(c)).count();
        let b = end + chars[end..].iter().take_while(|&&c| part(c)).count();
        let (all, word): (String, String) = (chars[a..b].iter().collect(), chars[start..end].iter().collect());
        let wordy = |c: char| c.is_alphanumeric() || c == '_';
        all.contains(['-', '/']) && all.matches('/').count() <= usize::from(end - start > 5) && !all.contains(|c: char| c.is_ascii_uppercase()) && all.split(['-', '/']).all(|p| !p.is_empty() && (p == word || self.known(p)))
            && !a.checked_sub(1).is_some_and(|i| wordy(chars[i]) || "@#/\\.:".contains(chars[i]))
            && !chars.get(b).is_some_and(|&c| wordy(c) || "@/".contains(c) || (c == '.' && chars.get(b + 1).is_some_and(|&d| wordy(d))))
    }

    /// `edits` with keep_rerank: `keep` answers the main tagger's $KEEP probability at a word in each of the candidate sentences
    /// (needs `context`; without `keep` no rerank happens). `last`: the models' edits are in `taken`, so the second reading may add its own. A sure fix of a term or abbreviation the writer uses is left.
    pub fn edits_keep(&self, sentence: &str, taken: &[Edit], doc: Option<&Doc>, guard: bool, context: Option<&Context>,
                      mut keep: Option<Keep>, last: bool) -> Result<Vec<Edit>, String> {
        let chars: Vec<char> = sentence.chars().collect();
        // Inline code (`...`) is the writer's
        let mut code = Vec::new();
        if self.flags.skip && self.sw.inline_code {
            let mut at = 0;
            while let Some(a) = chars[at..].iter().position(|&c| c == '`').map(|k| at + k) {
                let Some(b) = chars[a + 1..].iter().position(|&c| c == '`').map(|k| a + 1 + k) else { break };
                code.push((a, b + 1));
                at = b + 1;
            }
        }
        const QUOTES: [char; 6] = ['"', '\'', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}'];
        // "my freind's": the word is "freind"
        let found: Vec<(&str, usize, usize)> = words_of(sentence).into_iter().map(|(word, start, end)| match word.strip_suffix("'s") {
            Some(stem) if stem.is_ascii() && !self.known(word) => (stem, start, end - 2),
            _ => (word, start, end),
        }).collect();
        let own;
        let doc = match doc {
            Some(d) => d,
            None => {
                own = self.document_of(sentence);
                &own
            }
        };
        let mut out = Vec::new();
        let mut prose = Vec::new(); // the words no rule above leaves to the writer
        for (k, &(word, start, end)) in found.iter().enumerate() {
            if code.iter().any(|&(a, b)| a <= start && start < b) {
                continue;
            }
            // flag 15: a word alone inside quotes is a mention (nor "cach")
            if self.flags.quoted && start > 0 && QUOTES.contains(&chars[start - 1]) && chars.get(end).is_some_and(|c| QUOTES.contains(c)) {
                continue;
            }
            let before = start.checked_sub(1).map(|i| chars[i]);
            let (a0, a1) = (chars.get(end).copied(), chars.get(end + 1).copied());
            // Part of a name, path or identifier ("conda-forge", "yii2", "@user"): not prose, so left alone.
            if self.sw.identifiers && !self.in_compound(&chars, start, end) && (before.is_some_and(|b| "@#/\\.:_-".contains(b) || is_char(&ND, b)) || a0.is_some_and(|a| is_char(&ND, a)) || a0 == Some('_')
                || (a0.is_some_and(|a| "@/.-".contains(a)) && a1.is_some_and(|a| is_char(&ALNUM, a)))) {
                continue;
            }
            if taken.iter().any(|e| start < e.end && e.start < end) || !word.is_ascii() {
                continue;
            }
            let owns = a1 == Some('s') && !chars.get(end + 2).is_some_and(|&c| is_char(&ALNUM, c)); // "my freind's"
            if self.sw.dropped_g && (matches!(a0, Some('\'' | '\u{2019}')) && !owns && !(word.len() > 4 && word.ends_with('s')) || word.len() > 4 && word.ends_with("in") && !self.known(word) && self.known(&format!("{word}g"))
                && self.listed_fix(&word.to_lowercase()).is_none_or(|c| *c == format!("{word}g"))) {
                continue; // dialect: "livin'", "talkin" is the writer's spelling
            }
            if self.sw.names && word.starts_with(|c: char| c.is_ascii_uppercase()) && after_title(&chars[..start]) {
                continue;
            }
            if let Some(replacement) = self.two_capitals(word, opens_sentence(&chars[..start])) {
                out.push(Edit { start, end, replacement });
                continue;
            }
            let w = word.to_lowercase();
            // SP listed_caps: a listed misspelling is no name, so a Capitalized copy of it elsewhere doesn't make it a term
            let name = doc.capitalized.contains(&w) && !(self.sp.listed_caps && self.misspellings.contains(&w));
            if self.sw.repeated_terms && doc.counts.get(&w).copied().unwrap_or(0) > 1 && !(guard && !name) {
                continue;
            }
            prose.push(found[k]);
            let left = if k > 0 { found[k - 1].0 } else { "" };
            let right = found.get(k + 1).map_or("", |f| f.0);
            let place = keep.as_mut().map(|keep| Place { chars: &chars, start, end, last, keep: &mut **keep });
            if let Some(c) = self.candidates_in(word, left, right, context.map(|c| (c, start)), place, opens_sentence(&chars[..start]))?.filter(|c| c.sure) {
                // A term or abbreviation the writer uses is left, unless the fix keeps its letters ("thats" -> "that's")
                if self.sp.any() && !self.sp_same(word, &c.words[0]) && self.sp_leave(word) {
                    continue;
                }
                let named = self.channel.names.iter().find(|n| n.0 == c.words[0]).map(|n| &n.1); // "febuary": "February"
                out.push(Edit { start, end, replacement: named.unwrap_or(&c.words[0]).clone() });
            }
        }
        if let Some(keep) = keep.filter(|_| last) {
            for (word, start, end) in prose {
                let opens = opens_sentence(&chars[..start]);
                let right = found.iter().find(|f| f.1 >= end).map_or("", |f| f.0); // the word after it
                let options = self.look_alikes(word, &right.to_lowercase(), opens);
                if options.is_empty() {
                    continue;
                }
                let (read, at) = with_edits(&chars, taken, start); // the sentence with its other fixes made: "hapened to your cra" says little about "cra"
                let sentences: Vec<String> = std::iter::once(word).chain(options.iter().map(String::as_str))
                    .map(|x| format!("{}{x}{}", String::from_iter(&read[..at]), String::from_iter(&read[at + end - start..]))).collect();
                let p = keep(&sentences, at)?;
                // asked whether or not the word has its fix by now: `batched` wants the same asks whatever the answers
                let done = out.iter().any(|e: &Edit| start < e.end && e.start < end);
                if let Some(best) = self.reread_pick(word, &options, &p).filter(|_| !done) {
                    out.push(Edit { start, end, replacement: best.clone() });
                }
            }
            out.sort_by_key(|e| e.start);
        }
        Ok(out)
    }

    /// The far commoner words one letter away from `word` that the tagger should compare it with in place ("how are you dong": "doing"),
    /// at most REREAD_K. Only words the layer above leaves alone: dictionary words, short ones and the ones it takes for the writer's.
    fn look_alikes(&self, word: &str, right: &str, opens: bool) -> Vec<String> {
        let w = word.to_lowercase();
        let capital = word != w;
        let left = capital || self.known(word) || w.len() < 4 || self.sp_leave(word) || self.count(&w) >= self.s.common_unknown;
        if !(2..=9).contains(&w.len()) || !w.bytes().all(|c| c.is_ascii_lowercase()) || capital && !(opens && is_lower(&word[1..])) || !left || !capital && !self.reread_known && self.known(word)
            || w.ends_with("in") && self.known(&format!("{w}g")) // "doin", "goin": the writer's
            || self.informal.contains(&w) || self.chat.contains(&w) || self.term(&w) {
            return Vec::new();
        }
        let (own, known) = (self.count(&w).max(1.0), self.known(&w));
        if w == "its" || !known && (1..w.len()).any(|i| self.lower.contains(&format!("{}'{}", &w[..i], &w[i..]))) {
            return Vec::new(); // "im", "dont", "its": the apostrophe rules' words
        }
        // "add me", "tow truck": a word seen with the next one more than the other word is, for how common each is, is the one meant
        let beside = self.pair_count(&format!("{w} {right}"));
        let goes = |x: &str| known && beside >= PAIR_MIN && beside / own >= self.pair_count(&format!("{x} {right}")) / self.count(x);
        let mut near: Vec<&str> = self.lexicon_near(&w, 1).into_iter()
            .filter(|x| *x != w && x.len() > 1 && x.bytes().all(|c| c.is_ascii_lowercase()) && self.count(x) >= REREAD_COMMON.max(REREAD_RATIO * own) && !(known && (same_word(&w, x) || one_verb(&w, x) || x.as_bytes()[0] != w.as_bytes()[0] && !swapped(&w, x))) && !goes(x)).collect();
        near.sort_by(|a, b| self.count(b).total_cmp(&self.count(a)).then_with(|| a.cmp(b)));
        near.truncate(REREAD_K);
        near.into_iter().map(|x| same_case(word, x)).collect()
    }

    /// The look-alike that fits where `word` doesn't: `p` holds the tagger's keep probability of the word itself, then of each option.
    fn reread_pick<'a>(&self, word: &str, options: &'a [String], p: &[f64]) -> Option<&'a String> {
        let logit = |p: f64| { let p = p.clamp(1e-6, 1.0 - 1e-6); (p / (1.0 - p)).ln() };
        let own = logit(*p.first()?);
        let rank = |i: usize| { let x = options[i].to_lowercase(); logit(p[i + 1]) + 0.5 * self.count(&x).ln() + self.channel_logp(&word.to_lowercase(), &x) };
        let best = (0..options.len().min(p.len() - 1)).max_by(|&a, &b| rank(a).total_cmp(&rank(b)).then(b.cmp(&a)))?;
        (own < REREAD_LOW && logit(p[best + 1]) >= REREAD_NEW && logit(p[best + 1]) - own >= REREAD_GAP).then(|| &options[best])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny dictionary, no data files: the same one extension/tests/engine/test-spell-sp.js uses.
    fn tiny(tier: Tier, sp: bool) -> Spell {
        tiny_with(tier, sp, false)
    }

    /// "terms" and "ending", the same cases as test-spell-sp.js.
    #[test]
    fn terms_and_endings() {
        let mut s = tiny(Tier::Desktop, true);
        assert!(!s.term("ldap") && !s.sp_leave("ldap") && !s.own_ending("frequecies", "frequently", "frequencies"));
        (s.sp.terms, s.sp.ending, s.uses.terms) = (true, true, " ldap logit ".into());
        assert!(s.term("ldap") && s.term("LDAP") && s.sp_leave("logit") && !s.term("dap"));
        for (w, model, fix, want) in [("frequecies", "frequently", "frequencies", true), ("therrefore", "there", "therefore", true), ("celcius", "calcium", "celsius", true), ("recieve", "received", "receive", true),
            ("choosed", "chose", "choose", true), ("thier", "there", "their", true), ("crached", "cached", "crashed", false), ("dont", "doesn't", "don't", true), ("parrent", "parents", "parent", true), ("apprecciate", "appreciating", "appreciate", false)] {
            assert_eq!(s.own_ending(w, model, fix), want, "{w}");
        }
    }

    /// "closer", "inflect" (keep_ending) and "irregular", the same cases as spell.py's own check and test-spell-sp.js.
    #[test]
    fn closer_inflect_irregular() {
        let mut s = tiny(Tier::Desktop, true);
        s.sw.overreg = true;
        assert!(!s.irregular("teached") && !s.own_ending("belife", "believed", "belief"));
        (s.sp.closer, s.sp.inflect, s.sp.irregular) = (true, true, true);
        for (w, model, fix, want) in [("belife", "believed", "belief", true), ("workd", "workers", "world", true), ("thier", "there", "their", true),
            ("swould", "would", "should", false), ("dont", "doesn't", "don't", true)] {
            assert_eq!(s.own_ending(w, model, fix), want, "{w} closer");
        }
        for (w, first, second, gap, want) in [("senarios", "scenario", "scenarios", 8.0, "scenarios"), ("miror", "mirrors", "mirror", 8.0, "mirror"), ("drawed", "drew", "drowned", 8.0, "drew"),
            ("wonderfull", "wonderful", "wonderfully", 8.0, "wonderful"), ("senarios", "scenario", "scenarios", 13.0, "scenario")] {
            let (a, b) = (first.to_string(), second.to_string());
            assert_eq!(keep_ending(w, vec![(0.0, &a), (-gap, &b)], 8)[0].1, want, "{w}");
        }
        assert!(s.irregular("teached") && s.irregular("Thinked") && !s.irregular("walkd"));
        s.mined.insert("personel".into(), "personnel".into());
        assert!(!s.own_ending("personel", "personal", "personnel") && s.candidates("personel", "", "", None).map(|c| c.words) != Some(vec!["personnel".to_string()]));
        s.sp.mined = true;
        assert!(s.own_ending("personel", "personal", "personnel") && !s.own_ending("personel", "personnel", "personnel") && !s.sp_leave("personel"));
        assert_eq!(s.candidates("personel", "", "", None).unwrap().words, ["personnel"]);
    }

    /// Two common words run together ("diningroom"), the same cases as test-spell-sp.js.
    #[test]
    fn words_run_together() {
        let mut s = tiny(Tier::Desktop, true);
        for w in ["dining", "room"] {
            s.lower.insert(w.into());
            s.counts.insert(w.into(), 900.0);
        }
        s.pairs.insert("dining room".into(), 500.0);
        assert_eq!(s.run_together("diningroom").as_deref(), Some("dining room"));
        assert_eq!(s.run_together("roomdining"), None);
        // a small word and a common one, from far fewer sightings
        for w in ["lecturer", "personally", "waters"] {
            s.lower.insert(w.into());
            s.counts.insert(w.into(), 1600.0);
        }
        s.pairs.insert("lecturer of".into(), 5.0);
        assert_eq!(s.run_together("lecturerof").as_deref(), Some("lecturer of"));
        s.counts.extend([("personaly".to_string(), 4.0), ("watters".to_string(), 15.0)]);
        assert!(s.plain_slip("personaly", "personally") && !s.plain_slip("watters", "waters"));
        assert!(s.own_ending("diningroom", "dining", "dining room") && !s.own_ending("diningroom", "dining room", "dining room"));
    }

    /// `caps`: SP's "listed_caps" part, on in both tiers' sets.
    fn tiny_with(tier: Tier, sp: bool, caps: bool) -> Spell {
        let mut doc = serde_json::json!({
            "words": ["the", "cat", "sat", "on", "mat", "and", "grow", "accurate", "because", "a", "I", "do", "not", "want", "this", "to", "go"],
            "counts": {"gow": 50.0, "vid": 12.0, "rlly": 3.0, "becuase": 40.0, "acurate": 2.0, "teh": 400.0, "because": 90000.0},
            "pairs": {}, "misspellings": ["becuase", "teh"], "informal": [], "chat": ["idk"], "flags": {"foreign": true},
            "settings": {"APOSTROPHE_MIN": 500, "COMMON_RULE": true, "COMMON_MIN_LEN": 5, "COMMON_UNKNOWN": 30, "FIRST_LETTER_RULE": true,
                         "SPLIT_PAIR_MIN": 50, "SOUND_BONUS": 2, "RATIO_MIN": 20, "TWO_EDIT_EXTRA": 2, "TWO_EDIT_MIN_COUNT": 200,
                         "CHOICE_MIN_COUNT": 20, "RISKY_GAP": 3, "FOREIGN_MIN": 3, "FOREIGN_SHARE": 0.25},
        });
        if sp {
            doc["sp"] = serde_json::json!({"common": true, "vowelless": true, "foreign_text": true, "listed_caps": caps});
            doc["sp_browser"] = serde_json::json!({"common": false, "vowelless": true, "foreign_text": true, "listed_caps": caps});
            doc["sp_common"] = 10.into();
            doc["sp_foreign_min"] = 2.into();
            doc["bf"] = serde_json::json!({"agree_case": true, "keep_rerank": true, "rerank_order": true, "k": 8, "w": 3.0, "clamp": 6.0});
        }
        Spell::try_load_for(&doc, tier).unwrap()
    }

    /// One tagger batch per sentence: three unknown words ask three times, `batch` is called once, and the answers are the per-word ones.
    #[test]
    fn batched_reads_make_one_batch_and_the_same_answers() {
        let walk = |keep: Keep| -> Result<Vec<Vec<f64>>, String> {
            Ok(vec![keep(&["a1".into(), "a2".into()], 0)?, keep(&["b1".into()], 5)?, keep(&["c1".into(), "c2".into(), "c3".into()], 9)?])
        };
        let mut calls = 0;
        let mut batch = |asks: &[(Vec<String>, usize)]| -> Result<Vec<Vec<f64>>, String> {
            calls += 1;
            Ok(asks.iter().map(|(s, at)| s.iter().map(|x| x.len() as f64 + *at as f64 / 10.0).collect()).collect())
        };
        let got = batched(&mut batch, walk).unwrap();
        assert_eq!(calls, 1, "one batch for the sentence");
        let mut one = |s: &[String], at: usize| -> Result<Vec<f64>, String> { Ok(s.iter().map(|x| x.len() as f64 + at as f64 / 10.0).collect()) };
        assert_eq!(got, walk(&mut one).unwrap(), "the outputs are the per-word ones");
        // nothing to ask: the walk runs once and the tagger is not called
        let mut never = |_: &[(Vec<String>, usize)]| -> Result<Vec<Vec<f64>>, String> { panic!("no reads wanted") };
        assert_eq!(batched(&mut never, |_| Ok(7)).unwrap(), 7);
        // a short answer is an error, not a silent misread
        let mut short = |_: &[(Vec<String>, usize)]| -> Result<Vec<Vec<f64>>, String> { Ok(vec![]) };
        assert!(batched(&mut short, walk).is_err());
    }

    fn names(v: &[(f64, &String)]) -> Vec<String> {
        v.iter().map(|x| x.1.clone()).collect()
    }

    /// keep_rerank's re-sort: ties keep string order, a keep logit lifts a candidate (clamped), the rest follow in their order.
    #[test]
    fn rerank_top_orders_ties_lifts_and_keeps_the_rest() {
        let (aa, bb, cc, dd) = (String::from("aa"), String::from("bb"), String::from("cc"), String::from("dd"));
        // equal ranks and keeps at 0.5 (logit 0): string order; dd is outside the k best and stays last
        assert_eq!(names(&rerank_top(&[(1.0, &bb), (1.0, &aa), (0.5, &dd)], &[0.5, 0.5], 2, 3.0, 6.0)), vec!["aa", "bb", "dd"]);
        // keep 0.999 (logit 13.8, clamped to 6) lifts cc to 0.9 + 18, past bb at 1.0 + 3 * logit(0.1) = -5.6
        assert_eq!(names(&rerank_top(&[(1.0, &bb), (0.9, &cc)], &[0.1, 0.999], 2, 3.0, 6.0)), vec!["cc", "bb"]);
        // k of 0 (no candidates to rerank): the list is as it was
        assert_eq!(names(&rerank_top(&[(1.0, &bb)], &[], 0, 3.0, 6.0)), vec!["bb"]);
        assert!(rerank_top(&[], &[], 0, 3.0, 6.0).is_empty());
    }

    /// spell.py's sp_leave / sp_same / foreign(text, SP_FOREIGN_MIN) checks.
    #[test]
    fn sp1_leaves_the_writers_terms() {
        let s = tiny(Tier::Desktop, true);
        for w in ["gow", "vid", "Gow", "rlly", "pfp"] {
            assert!(s.sp_leave(w), "{w}");
        }
        for w in ["becuase", "acurate", "the", "RLLY", "g\u{f6}", "go"] {
            assert!(!s.sp_leave(w), "{w}"); // a listed misspelling, rare, known, capitals, non-ASCII
        }
        assert!(s.sp_same("thats", "That's") && s.sp_same("infront", "in front") && !s.sp_same("gow", "grow") && s.sp_same("Gow", "gow"));
        // an agreement fix of a negative ("dont" -> "doesn't") and a dropped plural s ("informations" -> "information") are fixes, not respellings
        assert!(s.sp_same("dont", "doesn't") && s.sp_same("informations", "information is") && s.sp_same("childrens", "children") && !s.sp_same("mins", "minutes"));
        // only a noun that takes no -s: "thats" -> "that" and "someones" -> "someone" stay blocked
        assert!(!s.sp_same("thats", "that") && !s.sp_same("someones", "someone") && s.sp_same("feedbacks", "feedback"));
        // a vowel typed as the key beside it is no abbreviation, and two letters swapped at the start are no new first letter
        assert!(s.sp_same("wprk", "work") && s.sp_same("wlrks", "works") && !s.sp_same("wnts", "wants") && !s.sp_same("pfp", "pop"));
        assert!(!risky("ehlpful", "helpful") && risky("hwo", "who") && risky("websocket", "socket") && risky("ehlpful", "shelfful"));
        assert!(s.foreign_min("Da domani a Padova va in scena Flormart", s.sp_foreign_min()) && !s.foreign_min("I do not want this to go", 2.0));
        assert!(s.sp().foreign_text && s.sp_foreign_min() == 2.0);
        let b = tiny(Tier::Browser, true); // SP_BROWSER: SP1 minus "common"
        assert!(!b.sp_leave("gow") && !b.sp_leave("vid") && b.sp_leave("rlly"));
        let old = tiny(Tier::Desktop, false); // a folder without these settings: nothing is left, no fix is on
        assert!(!old.sp_leave("gow") && !old.sp_leave("rlly") && !old.bf().agree_case && !old.bf().keep_rerank);
        assert!(s.bf().agree_case && s.bf().keep_rerank && s.bf().k == 8);
    }

    /// With SP "listed_caps" a Capitalized word whose lowercase is a listed misspelling ("Becuase",
    /// "Nowdays" at a sentence start) is fixed as the lowercase one is, also when the text has it Capitalized elsewhere; every other
    /// Capitalized word is still a name. Without the part nothing changes. (extension/tests/engine/test-spell-sp.js and test_spell_layer.py)
    #[test]
    fn a_capitalized_listed_misspelling_is_fixed_with_the_listed_caps_part() {
        for tier in [Tier::Desktop, Tier::Browser] {
            let off = tiny_with(tier, true, false);
            assert_eq!(off.candidates("Becuase", "", "I", None), None, "part off: a name");
            let d = tiny_with(tier, true, true);
            assert_eq!(d.candidates("becuase", "", "I", None).map(|c| c.words), Some(vec!["because".to_string()]), "the lowercase one is as before");
            assert_eq!(d.candidates("Becuase", "", "I", None), Some(Candidates { words: vec!["Because".into()], sure: true }));
            assert_eq!(d.edits("Becuase I said so.", &[], None, true, None), vec![Edit { start: 0, end: 7, replacement: "Because".into() }]);
            // The writer also wrote it Capitalized elsewhere (a note about the word): still a listed misspelling, not a term.
            let doc = d.document_of("Why is \"Becuase\" not flagged? Becuase I said so.");
            assert_eq!(d.edits("Becuase I said so.", &[], Some(&doc), true, None), vec![Edit { start: 0, end: 7, replacement: "Because".into() }]);
            let name = d.document_of("Gow is here. Gow is there.");
            assert!(d.edits("Gow is there.", &[], Some(&name), true, None).is_empty(), "a repeated capitalized name stays a term");
            assert_eq!(d.candidates("Gow", "", "I", None), None, "a capitalized word that is no listed misspelling is a name");
        }
    }

    /// The banded, early-stopping OSA scan gives the plain DP's distance (capped at max + 1) on every short string pair over "abc".
    #[test]
    fn banded_osa_is_the_full_dp() {
        let full = |a: &[u8], b: &[u8]| {
            let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
            for i in 0..=a.len() {
                for j in 0..=b.len() {
                    d[i][j] = if i * j == 0 { i + j } else {
                        let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
                        if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                            v = v.min(d[i - 2][j - 2] + 1);
                        }
                        v
                    };
                }
            }
            d[a.len()][b.len()]
        };
        let words: Vec<Vec<u8>> = (0..=5).flat_map(|n| (0..3usize.pow(n)).map(move |k| (0..n).map(|i| b"abc"[k / 3usize.pow(i) % 3]).collect())).collect();
        for a in &words {
            for b in &words {
                for max in [2, 3] {
                    assert_eq!(osa_within(a, b, max), full(a, b).min(max + 1), "{a:?} {b:?} {max}");
                }
            }
        }
    }

    /// Two-letter edits grow with the square of a word's length, so a keysmash in a chat app stalled the engine for
    /// seconds on every pause. Needs data/onnx/browser2-heads/spelling.json (not in git); skipped without it.
    #[test]
    fn a_long_keysmash_is_quick() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/onnx/browser2-heads/spelling.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            eprintln!("skipped: no {}", path.display());
            return;
        };
        let spell = Spell::load(&serde_json::from_str(&text).unwrap());
        let keysmash: String = "asdfghjklqwertyuiopzxcvbnm".repeat(4).chars().take(81).collect();
        let t0 = std::time::Instant::now();
        spell.candidates(&keysmash, "", "", None);
        assert!(t0.elapsed().as_secs_f64() < 0.5, "an 81-letter keysmash took {:.2} s", t0.elapsed().as_secs_f64());
    }
}
