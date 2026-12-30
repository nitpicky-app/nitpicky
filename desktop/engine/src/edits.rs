//! Model output to suggestions, as extension/public/llm-engine.js does it: span edits by diffing, the voice filters, run-on flags and
//! the sentence splitter. Positions are characters (Unicode scalar values).
//!
//! JavaScript's regex rules are kept: `\b`, `\w` and `\d` are ASCII; `\s` and `trim()` use JavaScript's whitespace (`js_space`);
//! lengths the JS reads with `.length` are counted in UTF-16 units.
use crate::Edit;
use crate::diff::{changed_ranges, matching_blocks};
use crate::rules::Sw;
use crate::rules_new::{respelled, Rules};
use fancy_regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

const MAX_SHARE: f64 = 0.3; // in characters, so three typos in six words don't count as a rewrite
const MIN_ALLOWED: f64 = 6.0;
const MAX_SENTENCE_CHARS: usize = 1200;
const RESPELLED_TELL: f64 = 0.8; // an AI-tell this like a word of the writer's is that word, misspelled
const SAME_WORD: f64 = 0.6; // at least this similar, it's another form or spelling of a word: "go" and "goes"
pub const RUNON_REASON: &str = "This sentence runs long. A break could go here.";
/// The card of a `maybe` (grammar.rs `Reply::maybe`), type "maybe".
pub const MAYBE_REASON: &str = "Nitpicky isn't sure about this one. Read it before you accept.";
pub const HELD_REASON: &str = "This may be on purpose (dialogue or dialect). Change it only if it isn't.";

// Words a grammar fix may freely add, drop or swap: function words, and irregular verbs, whose forms don't look alike.
const GRAMMAR_LIST: &str = "a about above across after against all along also although am among an and another any are around as at ate be \
because been before began begun behind being below beside between beyond both bought bring brought build built \
but buy by came can can't catch caught choose chose chosen come could couldn't did didn't do does doesn't \
doing don't done down drank draw drawn drew drink drive driven drove drunk during each eat eaten either every \
except fall fallen feel fell felt few find flew flown fly for found from gave get give given go gone got \
gotten grew grow grown had hadn't has hasn't have haven't having he hear heard held her here hers herself him \
himself his hold how i if in inside into is isn't it it's its itself just keep kept knew know known lead leave \
led left less like little lose lost made make many may me meet met might mine more most much must my myself \
near neither no nor not of off on once one ones onto or other our ours ourselves out outside over paid past \
pay ran run said sang saw say see seen sell send sent shall she should shouldn't since sing sit sleep slept so \
sold some speak spend spent spoke spoken stand stood such sung swam swim swum take taken taught teach tell \
than that the their theirs them themselves then there these they think this those though thought through \
throughout till to told too took toward towards under understand understood unless until up upon us was wasn't \
we wear went were weren't what when where whereas whether which while who whom whose why will win with within \
without won won't wore would wouldn't write written wrote yet you your yours yourself";

const DESCRIPTIONS: [(&str, &str, &str); 7] = [
    ("Capitalization", "This capitalization looks off.", "grammar"),
    ("Punctuation", "This punctuation looks off.", "punctuation"),
    ("Missing word", "A word looks missing here.", "grammar"),
    ("Word order", "These words go in another order.", "grammar"),
    ("Extra word", "This word looks extra.", "grammar"),
    ("Spelling or word form", "The spelling or form of this word looks off.", "grammar"),
    ("Word choice", "A different word may fit better here.", "grammar"),
];

/// One suggestion: characters `start..end` of the sentence become `replacement`. `type` is set by `describe` and the flags.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub reason: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The rules.json id of the layer that made it (provenance.rs); None on a suggestion no check made (the careful stage's own, tests).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
}

/// One sentence of a text: its trimmed text, where it starts (characters), and whether it's too long to check.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Part {
    pub text: String,
    pub start: usize,
    #[serde(rename = "tooLong")]
    pub too_long: bool,
}

pub(crate) use crate::word_split::{js_space, JS_SPACE_CLASS};

pub(crate) fn js_trim(s: &str) -> &str {
    s.trim_matches(js_space)
}

pub(crate) fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub(crate) fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad built-in pattern {pattern}: {e}"))
}

/// `\b(?:words)\b` with JavaScript's ASCII `\b` and its non-Unicode `i` flag (ASCII letters only: no ſ for s, no Kelvin sign for k).
fn ascii_words(words: &[&str]) -> Regex {
    let fold = |w: &str| -> String {
        w.chars()
            .map(|c| if c.is_ascii_alphabetic() { format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase()) } else { fancy_regex::escape(&c.to_string()).into() })
            .collect()
    };
    let alternation: Vec<String> = words.iter().map(|w| fold(w)).collect();
    regex(&format!("(?<![A-Za-z0-9_])(?:{})(?![A-Za-z0-9_])", alternation.join("|")))
}

/// Python's `\b(?:words)\b` with `re.I`: Unicode word characters and case folding.
fn unicode_words(words: &[&str]) -> Regex {
    let alternation: Vec<String> = words.iter().map(|w| fancy_regex::escape(w).into()).collect();
    regex(&format!("(?i)(?<!{PY_WORD_CHAR})(?:{})(?!{PY_WORD_CHAR})", alternation.join("|")))
}

static TOKEN: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"(?s)[{JS_SPACE_CLASS}]+|[\p{{L}}\p{{N}}_]+(?:['’-][\p{{L}}\p{{N}}_]+)*|.")));
static WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"[\p{L}\p{N}_]+(?:['’-][\p{L}\p{N}_]+)*"));
// The JS's /\b\w+(?:n['’]t|['’](?:ll|re|ve|d|m))\b/gi, without look-arounds (a look-ahead after \w+ is quadratic on a long word):
// the leading \b can't change a match, as \w+ reaches back to the word's start, and the closing \b becomes the next character
// consumed (no contraction starts with it). The contraction is group 1.
static CONTRACTION: LazyLock<Regex> =
    LazyLock::new(|| regex(r"([A-Za-z0-9_]+(?:[nN]['’][tT]|['’](?:[lL][lL]|[rR][eE]|[vV][eE]|[dD]|[mM])))(?:[^A-Za-z0-9_]|$)"));
static CASUAL: LazyLock<Regex> = LazyLock::new(|| {
    ascii_words(&["gonna", "wanna", "gotta", "kinda", "sorta", "lemme", "gimme", "yeah", "yep", "nope", "ok", "okay", "hey", "stuff", "guys", "ur"])
});
pub(crate) static TELLS: LazyLock<Regex> = LazyLock::new(|| {
    let mut words: Vec<&str> = tells().iter().map(String::as_str).collect();
    words.sort_by_key(|w| std::cmp::Reverse(utf16_len(w))); // stable, as Array.prototype.sort
    ascii_words(&words)
});
// The same three with Python's Unicode `\b` and `re.I` (edits.py, nitpicky_eval/voice.py), for the 12B's voice version (max.py).
const PY_WORD_CHAR: &str = r"[\p{L}\p{N}_]";
static PY_CONTRACTION: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"([\p{L}\p{N}_]+(?:[nN]['’][tT]|['’](?:[lL][lL]|[rR][eE]|[vV][eE]|[dD]|[mM])))(?:[^\p{L}\p{N}_]|$)")
});
static PY_CASUAL: LazyLock<Regex> = LazyLock::new(|| {
    unicode_words(&["gonna", "wanna", "gotta", "kinda", "sorta", "lemme", "gimme", "yeah", "yep", "nope", "ok", "okay", "hey", "stuff", "guys", "ur"])
});
static PY_TELLS: LazyLock<Regex> = LazyLock::new(|| {
    let mut words: Vec<&str> = tells().iter().map(String::as_str).collect();
    words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    unicode_words(&words)
});
static GRAMMAR_WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| GRAMMAR_LIST.split(' ').collect());
/// A mark that opens the next word ends no sentence: "in .NET", "the .env file", "put !important after it".
static MARK_BEFORE: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"(?:^|[{JS_SPACE_CLASS}])[.!?]$")));
static MARK_OPENS: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:\p{Lu}{2}|[\p{Ll}\d])"));
static ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?<![A-Za-z0-9_])(?:Mr|Mrs|Ms|Dr|Prof|St|Jr|Sr|vs|e\.g|i\.e)\.[ \t]*$"));
// A period right against a capital ends a sentence too, even if the space is missing: "gone.I went". The JS's
// /(?<=\p{Ll}[.!?])(?=\p{Lu})/u as the three characters around each cut (two such windows can't overlap).
static MISSING_SPACE: LazyLock<Regex> = LazyLock::new(|| regex(r"\p{Ll}[.!?]\p{Lu}"));
pub(crate) static LETTER: LazyLock<Regex> = LazyLock::new(|| regex(r"\p{L}"));
static NOT_WORD_CHAR: LazyLock<Regex> = LazyLock::new(|| regex(r"[^\p{L}\p{N}_]"));

/// The AI-tell words (extension/public/ai-tells.js's NITPICKY_TELLS, read from that file when this crate is built).
pub fn tells() -> &'static [String] {
    static TELL_LIST: LazyLock<Vec<String>> = LazyLock::new(|| js_list("NITPICKY_TELLS"));
    &TELL_LIST
}

/// A `globalThis.NAME = [...];` line of ai-tells.js, parsed as JSON.
pub(crate) fn js_list<T: serde::de::DeserializeOwned>(name: &str) -> Vec<T> {
    let source = include_str!("../../../extension/public/ai-tells.js");
    let prefix = format!("globalThis.{name} = ");
    let line = source.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap_or_else(|| panic!("ai-tells.js has no {name}"));
    serde_json::from_str(line.trim_end_matches(';')).unwrap_or_else(|e| panic!("ai-tells.js {name}: {e}"))
}

/// GRAMMAR_WORDS in the JS Set's order.
pub fn grammar_words() -> Vec<&'static str> {
    let mut seen = HashSet::new();
    GRAMMAR_LIST.split(' ').filter(|w| seen.insert(*w)).collect()
}

/// Every match of `re` in `text` (built-in patterns never hit the backtrack limit; one that did would end the list there).
pub(crate) fn matches<'t>(re: &'t Regex, text: &'t str) -> impl Iterator<Item = &'t str> + 't {
    re.find_iter(text).map_while(Result::ok).map(|m| m.as_str())
}

/// Characters `start..end` of `s`.
fn slice(s: &str, start: usize, end: usize) -> String {
    s.chars().skip(start).take(end.saturating_sub(start)).collect()
}

pub(crate) fn similarity(a: &str, b: &str) -> f64 {
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let total = x.len() + y.len();
    if total == 0 {
        return 1.0;
    }
    2.0 * matching_blocks(&x, &y).iter().map(|&(_, _, k)| k).sum::<usize>() as f64 / total as f64
}

pub(crate) fn words(s: &str) -> Vec<&str> {
    s.split(js_space).filter(|w| !w.is_empty()).collect()
}

fn reason(old: &str, next: &str) -> &'static str {
    let (o, n) = (js_trim(old), js_trim(next));
    let (lo, ln) = (o.to_lowercase(), n.to_lowercase());
    if o != n && lo == ln {
        return "Capitalization"; // a space added or dropped by a comma isn't capitalization
    }
    let letters = |s: &str| NOT_WORD_CHAR.replace_all(s, "").to_lowercase(); // dropped before lowercasing, as the JS ("İ")
    if letters(o) == letters(n) {
        // one word or two ("alot") with no mark in either: spelling
        let mark = |s: &str| s.chars().any(|c| !js_space(c) && NOT_WORD_CHAR.is_match(c.encode_utf8(&mut [0; 4])).unwrap_or(false));
        return if mark(o) || mark(n) || words(o).len() == words(n).len() { "Punctuation" } else { "Spelling or word form" };
    }
    let (ow, nw) = (words(&lo), words(&ln));
    let starts = |list: &[&str], part: &[&str]| list.starts_with(part);
    let ends = |list: &[&str], part: &[&str]| list.ends_with(part);
    if ow.len() < nw.len() && (starts(&nw, &ow) || ends(&nw, &ow)) {
        return "Missing word";
    }
    if nw.len() < ow.len() && (starts(&ow, &nw) || ends(&ow, &nw)) {
        return "Extra word";
    }
    let (mut a, mut b) = (ow.clone(), nw.clone());
    a.sort_unstable();
    b.sort_unstable();
    if a == b {
        return "Word order";
    }
    if similarity(&lo, &ln) >= 0.6 { "Spelling or word form" } else { "Word choice" }
}

/// TOKEN's matches as character ranges.
pub(crate) fn tokens(text: &str) -> Vec<(usize, usize)> {
    let (mut out, mut byte, mut char_at) = (Vec::new(), 0, 0);
    let mut to_char = |b: usize| {
        char_at += text[byte..b].chars().count();
        byte = b;
        char_at
    };
    for m in TOKEN.find_iter(text).map_while(Result::ok) {
        let start = to_char(m.start());
        out.push((start, to_char(m.end())));
    }
    out
}

/// An edit of several words, as many as before, with a word that only gets a capital or one the dictionary doesn't have (`known`), in parts: each such
/// word alone, so the spelling layer has its say on it ("i cnat" -> "I could", "raning outsid" -> "running outside").
pub fn words_apart(src: &[char], edits: Vec<Edit>, known: &dyn Fn(&str) -> bool) -> Vec<Edit> {
    let mut out = Vec::new();
    for e in edits {
        let old: String = src[e.start..e.end].iter().collect();
        let (a, b): (Vec<&str>, Vec<&str>) = (old.split(' ').collect(), e.replacement.split(' ').collect());
        let same = |i: usize| a[i].to_lowercase() == b[i].to_lowercase() || a[i].bytes().all(|c| c.is_ascii_lowercase()) && !known(a[i]);
        if a.len() != b.len() || a.len() < 2 || !(0..a.len()).any(same) || a.iter().chain(&b).any(|w| w.is_empty()) {
            out.push(e);
            continue;
        }
        let (mut at, mut i) = (e.start, 0);
        while i < a.len() {
            let mut j = i + 1;
            while j < a.len() && !same(i) && !same(j) {
                j += 1;
            }
            let end = at + a[i..j].iter().map(|w| w.chars().count() + 1).sum::<usize>() - 1;
            if a[i..j] != b[i..j] {
                out.push(Edit { start: at, end, replacement: b[i..j].join(" ") });
            }
            (at, i) = (end + 1, j);
        }
    }
    out
}

/// The model's output `hyp` as edits to `src`, side-by-side changes merged, pure insertions widened over a neighbouring word.
pub fn span_edits(src: &str, hyp: &str) -> Vec<Suggestion> {
    diff_edits(src, hyp, false)
}

/// `span_edits`; `keep_spacing`: a run of whitespace matches any other (a tab, two spaces, an NBSP, a line break), so the writer's
/// spacing is never an edit and a fix next to it keeps it; only adding or dropping a space is.
pub(crate) fn diff_edits(src: &str, hyp: &str, keep_spacing: bool) -> Vec<Suggestion> {
    let (s, h): (Vec<char>, Vec<char>) = (src.chars().collect(), hyp.chars().collect());
    let (a, b) = (tokens(src), tokens(hyp));
    let a_off = |i: usize| if i < a.len() { a[i].0 } else { s.len() };
    let b_off = |j: usize| if j < b.len() { b[j].0 } else { h.len() };
    let text = |v: &[char], x: usize, y: usize| v[x..y].iter().collect::<String>();
    let key = |t: String| if keep_spacing && js_trim(&t).is_empty() { " ".to_string() } else { t };
    let a_tokens: Vec<String> = a.iter().map(|&(x, y)| key(text(&s, x, y))).collect();
    let b_tokens: Vec<String> = b.iter().map(|&(x, y)| key(text(&h, x, y))).collect();
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    for (i1, i2, j1, j2) in changed_ranges(&a_tokens, &b_tokens) {
        let added = text(&h, b_off(j1), b_off(j2));
        // Words changed side by side are one suggestion to accept or reject.
        if let Some(last) = spans.last_mut() {
            let gap = text(&s, a_off(last.1), a_off(i1));
            if js_trim(&gap).is_empty() {
                last.2 += &(gap + &added);
                last.1 = i2;
                continue;
            }
        }
        spans.push((i1, i2, added));
    }
    let mut edits: Vec<Suggestion> = Vec::new();
    for (i1, i2, added) in spans {
        let (mut start, mut end, mut replacement) = (a_off(i1), a_off(i2), added);
        if start == end && !a.is_empty() {
            // a pure insertion: widen it over the neighboring word, so it can be underlined
            let blank = |i: usize| js_trim(&text(&s, a_off(i), a_off(i + 1))).is_empty();
            let skip = usize::from(i1 > 0 && blank(i1 - 1));
            if i1 > skip {
                let left = i1 - 1 - skip;
                replacement = text(&s, a_off(left), start) + &replacement;
                start = a_off(left);
            } else {
                let right = i2 + usize::from(i2 + 1 < a.len() && blank(i2));
                replacement += &text(&s, start, a_off(right + 1));
                end = a_off(right + 1);
            }
        }
        if let Some(last) = edits.last().filter(|l| start < l.end) {
            // widened over the word the edit before was widened over (both copy it): one edit
            replacement = last.replacement.clone() + &replacement.chars().skip(last.end - start).collect::<String>();
            start = last.start;
            edits.pop();
        }
        let why = reason(&text(&s, start, end), &replacement);
        edits.push(Suggestion { start, end, replacement, reason: why.to_string(), kind: None, rule: None });
    }
    edits
}

/// Edit distance between two sequences.
pub(crate) fn distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (1..=b.len()).collect();
    for (i, item) in a.iter().enumerate() {
        let (mut diagonal, mut left) = (i, i + 1);
        for (up, other) in row.iter_mut().zip(b) {
            left = (*up + 1).min(left + 1).min(diagonal + usize::from(item != other));
            diagonal = *up;
            *up = left;
        }
    }
    row.last().copied().unwrap_or(a.len())
}

fn count_matches(re: &Regex, text: &str) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for m in matches(re, text) {
        *counts.entry(m.to_lowercase()).or_insert(0) += 1;
    }
    counts
}

/// `py`: Python's word boundaries (max.py's voice version) instead of the JS's.
fn adds_tell(old: &str, next: &str, py: bool) -> bool {
    let tells = if py { &*PY_TELLS } else { &*TELLS };
    let before = count_matches(tells, old);
    // "crutial" -> "crucial", "faciliate" -> "facilitate": the writer's own word, spelled right
    let own = word_list(old);
    let respelled = |tell: &str| own.iter().any(|w| similarity(w, tell) >= RESPELLED_TELL);
    count_matches(tells, next).iter().any(|(word, n)| *n > before.get(word).copied().unwrap_or(0) && !respelled(word))
}

fn less_of(re: &Regex, old: &str, next: &str) -> bool {
    matches(re, next).count() < matches(re, old).count()
}

fn formalizes(old: &str, next: &str, py: bool) -> bool {
    let (casual, contraction) = if py { (&*PY_CASUAL, &*PY_CONTRACTION) } else { (&*CASUAL, &*CONTRACTION) };
    if less_of(casual, old, next) || (matches(&WORD, old).any(|w| w == "ok") && matches(&WORD, next).any(|w| w == "OK")) {
        return true; // "ok" is the writer's spelling of it
    }
    // the other form of an agreement pair keeps the contraction ("don't" -> "doesn't"); "don't" -> "didn't" still goes
    let agree = |w: String| match w.as_str() {
        "doesn't" => "don't".to_string(),
        "aren't" => "isn't".to_string(),
        "weren't" => "wasn't".to_string(),
        "haven't" => "hasn't".to_string(),
        _ => w,
    };
    let norm = |c: &str| agree(c.to_lowercase().replace('’', "'"));
    let contractions = |text| contraction.captures_iter(text).map_while(Result::ok).map(|c| norm(&c[1])).collect::<Vec<_>>();
    let mut gone = contractions(old);
    for c in contractions(next) {
        if let Some(at) = gone.iter().position(|g| *g == c) {
            gone.remove(at);
        }
    }
    // A contraction that is really a misspelled sound-alike ("bring you're umbrella"): fixing it isn't formalizing.
    let sound_alike = |c: &str| -> &[&str] {
        match c {
            "you're" => &["your"],
            "they're" => &["their", "there"],
            "we're" => &["were"],
            _ => &[],
        }
    };
    let words: Vec<String> = matches(&WORD, next).map(str::to_lowercase).collect();
    gone.iter().any(|c| !sound_alike(c).iter().any(|s| words.iter().any(|w| w == s)))
}

// True if an edit brings in or takes away a word of its own, which is rewording the writer rather than fixing them.
pub(crate) fn swaps_words(old: &str, next: &str) -> bool {
    // A compound's hyphen joins the same words, so "pet friendly" to "pet-friendly" isn't a new word.
    let split = |s: &str| matches(&WORD, &s.to_lowercase().replace('-', " ")).map(String::from).collect::<Vec<_>>();
    let (a, b) = (split(old), split(next));
    let gone: Vec<&String> = a.iter().filter(|w| !b.contains(w)).collect();
    let added: Vec<&String> = b.iter().filter(|w| !a.contains(w)).collect();
    let alone = |list: &[&String], others: &[&String]| {
        list.iter().any(|w| !GRAMMAR_WORDS.contains(w.as_str()) && !others.iter().any(|o| similarity(w, o) >= SAME_WORD || crate::spell::swapped(w, o)))
    };
    alone(&gone, &added) || alone(&added, &gone)
}

// The meaning guard (edits.py keeps_meaning, llm-engine.js keepsMeaning): a fix may not add or
// drop a negation.
const NEGATIONS: &str = "not no never nobody nothing nowhere none nor neither cannot no-one noone dont doesnt didnt isnt arent wasnt werent cant wont couldnt \
wouldnt shouldnt hasnt havent hadnt mustnt neednt aint dosent dosnt doesent didint dident havnt arnt wernt dnt nt";
// The words n't makes negative ("can't" is ca + n't): a word that only ends in n't, as "mean't", is a misspelling, not a negation.
const NT_STEMS: &str = "do does did is are was were has have had ca wo could would should must might need ai sha may dare ought";
// Verbs n't attaches to: a gone one is no respelling of the negative ("does" -> "doesn't" adds a negation).
const VERBS: &str = "do does did don't doesn't didn't dont doesnt didnt will would can could shall should may might must won't wouldn't can't couldn't \
shouldn't mustn't cannot to not never am is are was were be been being have has had having";
static NEGATION_SET: LazyLock<HashSet<&str>> = LazyLock::new(|| NEGATIONS.split(' ').collect());
static NT_SET: LazyLock<HashSet<&str>> = LazyLock::new(|| NT_STEMS.split(' ').collect());
static VERB_SET: LazyLock<HashSet<&str>> = LazyLock::new(|| VERBS.split(' ').collect());

fn word_list(s: &str) -> Vec<String> {
    matches(&WORD, s).map(|w| w.to_lowercase().replace('’', "'")).collect()
}

// Misspelled negatives (edits.py NEGATIVE_SLIPS, APOSTROPHE_SLIPS): (the word they mean, the letters people type). rules_new fixes them, the guard counts them.
const NEGATIVE_SLIPS: [(&str, &str); 27] = [
    ("doesn't", "doenst doent donest donst doesnnt doesntt doestn deosnt"), ("don't", "dontt donnt dotn dnot"),
    ("didn't", "didnnt ddint dindt didtn dinnt"), ("isn't", "isint isnnt isntt"), ("wasn't", "wasent wasnnt wansnt wasntt"),
    ("wouldn't", "woudnt woudlnt wouldent woulnt woulndt wouldnnt wudnt wuldnt wouldt woudent"), ("couldn't", "coudnt coudlnt couldent coulnt coulndt couldnnt cudnt culdnt couldt coudent"),
    ("shouldn't", "shoudnt shoudlnt shouldent shoulnt shoulndt shouldnnt shudnt shuldnt shouldt shoudent"), ("haven't", "havennt havet"), ("hasn't", "hasent hasnnt"),
    ("aren't", "arennt"), ("can't", "cannt"), ("cannot", "canot cannnot cannont cannott"), ("do not", "donot donnot"),
    ("does not", "doesnot dosenot"), ("did not", "didnot"), ("is not", "isnot"), ("are not", "arenot"), ("was not", "wasnot"),
    ("were not", "werenot"), ("could not", "couldnot"), ("would not", "wouldnot"), ("should not", "shouldnot"), ("must not", "mustnot"),
    ("has not", "hasnot"), ("have not", "havenot"), ("had not", "hadnot")];
/// only with an apostrophe in them: without it they are words or names, or the apostrophe rule's own ("dont"); so are NT_STEMS + "nt"
const APOSTROPHE_SLIPS: [(&str, &str); 9] = [
    ("isn't", "inst"), ("didn't", "dint didint dident"), ("can't", "cantt"), ("won't", "wontt"), ("doesn't", "dosent dosnt doesent"),
    ("haven't", "havnt"), ("aren't", "arnt"), ("weren't", "wernt"), ("don't", "dnt")];
static NEGATIVE_SLIP: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| NEGATIVE_SLIPS.iter().flat_map(|(fix, slips)| slips.split(' ').map(move |s| (s, *fix))).collect());
static APOSTROPHE_SLIP: LazyLock<HashMap<String, String>> = LazyLock::new(|| APOSTROPHE_SLIPS.iter().flat_map(|(fix, slips)| slips.split(' ').map(move |s| (s.to_string(), fix.to_string())))
    .chain(NT_STEMS.split(' ').map(|s| (format!("{s}nt"), format!("{s}n't")))).collect());

/// "did'nt", "dont'" -> "didn't", "don't"; "doens't" -> "doesn't"; "didnot" -> "did not"; None if `word` is no misspelled negative.
pub(crate) fn misspelled_negative(word: &str) -> Option<String> {
    let w = word.to_lowercase().replace('’', "'");
    if !w.contains('\'') {
        return NEGATIVE_SLIP.get(w.as_str()).map(|f| f.to_string());
    }
    let letters = w.replace('\'', "");
    let fix = NEGATIVE_SLIP.get(letters.as_str()).map(|f| f.to_string()).or_else(|| APOSTROPHE_SLIP.get(&letters).cloned())?;
    (w.trim_matches('\'') != fix && !w.starts_with('\'')).then_some(fix)
}

/// How many negation words `text` has (n't counts, and the negative contractions written without the apostrophe or misspelled).
fn negations(text: &str) -> usize {
    word_list(text).iter().filter(|w| NEGATION_SET.contains(w.as_str()) || w.strip_suffix("n't").is_some_and(|s| NT_SET.contains(s)) || misspelled_negative(w).is_some()).count()
}

/// How many of the negations b adds respell a word of a that is no verb on its own ("dotn" -> "don't", "wasent" -> "wasn't"): a negative contraction
/// whose letters are all in the gone words ("shoul dn't" too). "does" -> "doesn't" is no respelling: the gone word is a verb that n't makes negative.
fn respelled_negatives(a: &[String], b: &[String]) -> usize {
    let letters: String = a.iter().filter(|w| !b.contains(w) && !VERB_SET.contains(w.as_str())).map(String::as_str).collect();
    b.iter()
        .filter(|w| !a.contains(w) && negations(w) > 0)
        .filter(|w| if w.ends_with("n't") || w.as_str() == "cannot" { w.chars().all(|c| c == '\'' || letters.contains(c)) } else { a.iter().any(|x| !b.contains(x) && near_negative(x, w)) })
        .count()
}

/// "nobdy" is a slip of "nobody", "nevr" of "never", "nto" of "not": the same n, one letter off (two swapped count as one). Not "ever", nor "now" -> "no".
fn near_negative(x: &str, word: &str) -> bool {
    x.starts_with('n') && word.starts_with('n') && (crate::spell::swapped(x, word) || x.len() >= 4 && word.len() >= 4 && crate::spell::osa_within(x.as_bytes(), word.as_bytes(), 1) == 1)
}

/// The meaning guard on one edit of `src` at character `start` (old -> new): no negation added or taken away. Kept: a respelled negative ("dosent" ->
/// "doesn't"), an edit that only moves spaces or marks ("nolonger" -> "no longer"), no -> know, "than never before" -> "than ever before", and a
/// repeated negation word that goes ("no severe no consequences").
fn keeps_meaning(src: &str, start: usize, old: &str, new: &str) -> bool {
    let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if letters(old) == letters(new) {
        return true;
    }
    let (a, b) = (word_list(old), word_list(new));
    let before = word_list(&slice(src, 0, start));
    // "stayed late" -> "stayed up late" says something else (other particles are fixes: "pick me from" -> "pick me up from")
    if let Some(i) = b.iter().position(|w| w == "up").filter(|_| !a.iter().any(|w| w == "up")) {
        let near = [&before[before.len().saturating_sub(3)..], &b[..i]].concat();
        if near.iter().rev().take(3).any(|w| ["stay", "stays", "stayed", "staying"].contains(&w.as_str())) {
            return false;
        }
    }
    let count = |list: &[String], w: &str| list.iter().filter(|x| *x == w).count() as isize;
    let lost = negations(old) as isize - negations(new) as isize;
    let than_never = || {
        let i = a.iter().position(|w| w == "never");
        i.is_some_and(|i| b.iter().any(|w| w == "ever") && before.iter().chain(a[..i].iter()).last().is_some_and(|w| w == "than"))
    };
    lost == 0
        || (lost < 0 && -lost == respelled_negatives(&a, &b) as isize)
        || (a.iter().any(|w| w == "no") && b.iter().any(|w| w == "know") && lost == count(&a, "no") - count(&b, "no"))
        || (lost == 1 && than_never())
        // "didn't do nothing" -> "didn't do anything"
        || (lost == 1 && a.iter().any(|w| w == "nothing") && b.iter().any(|w| w == "anything") && before.iter().chain(&a).rev().skip(1).take(4).any(|w| negations(w) > 0))
        || (lost > 0 && b.is_empty() && a.iter().all(|w| negations(w) == 0 || before.iter().rev().take(3).any(|x| x == w)))
}

/// True if `hyp` (trimmed) is too far from `src` to offer as fixes: more than 30% of its characters, and more than 6.
pub fn changes_too_much(src: &str, hyp: &str) -> bool {
    changes_too_much_with(src, hyp, &Sw::default())
}

/// `changes_too_much` with the rule "change-limit": off, nothing is too much.
pub fn changes_too_much_with(src: &str, hyp: &str, sw: &Sw) -> bool {
    sw.change_limit && too_much(src, js_trim(hyp), js_space)
}

/// The edit distance in characters (Unicode scalar values, as rapidfuzz's Levenshtein on a Python str), on `hyp` as it is, with
/// each run of `space` as one space (as diff_edits' keep_spacing sees it), so a tab-separated row's tabs aren't changes.
fn too_much(src: &str, hyp: &str, space: fn(char) -> bool) -> bool {
    let squeeze = |s: &str| -> Vec<char> {
        let mut out = Vec::new();
        let mut in_run = false;
        for c in s.chars() {
            if !space(c) || !in_run {
                out.push(if space(c) { ' ' } else { c });
            }
            in_run = space(c);
        }
        out
    };
    let (src_chars, hyp_chars) = (squeeze(src), squeeze(hyp));
    distance(&src_chars, &hyp_chars) as f64 > MIN_ALLOWED.max(MAX_SHARE * src_chars.len() as f64)
}

/// Span edits that pass the voice filters. An output that changes too much is dropped entirely.
pub fn suggestions(src: &str, hyp: &str) -> Vec<Suggestion> {
    suggestions_with(src, hyp, &Sw::default())
}

/// `suggestions` with the voice rules' effective values (change-limit, ai-words, formal-tone, word-swaps; and semi / split for the respelling exemption).
pub fn suggestions_with(src: &str, hyp: &str, sw: &Sw) -> Vec<Suggestion> {
    suggestions_owned(src, hyp, sw, &[])
}

/// `suggestions_with`, each carrying `rule`: `owners` is provenance::Trace::owners() of the steps from `src` to `hyp` (none: the grammar model's).
pub fn suggestions_owned(src: &str, hyp: &str, sw: &Sw, owners: &[crate::provenance::Owner]) -> Vec<Suggestion> {
    filtered(src, js_trim(hyp), false, sw, owners)
}

/// `suggestions_owned` on a trimmed `hyp`, with the JS's word boundaries or (`py`) Python's.
fn filtered(src: &str, out: &str, py: bool, sw: &Sw, owners: &[crate::provenance::Owner]) -> Vec<Suggestion> {
    // too much of the sentence changed: only the table's own fixes stand ("explain me this")
    let too_much = sw.change_limit && too_much(src, out, if py { py_space } else { js_space });
    if too_much && !owners.iter().any(|o| o.2 == "phrases") {
        return Vec::new();
    }
    let rules = Rules { semi: sw.semi, split: sw.split, ..Rules::default() };
    // the spelling layer's "diningroom" -> "dining room" swaps nothing
    let run_apart = |e: &Suggestion, old: &str| matches!(e.rule.as_deref(), Some("spelling" | "spell-first")) && e.replacement.replace(' ', "").eq_ignore_ascii_case(old);
    let ruled = |e: Suggestion| Suggestion { rule: Some(crate::provenance::rule_of(owners, e.start, e.end).to_string()), ..e };
    let passes = |e: &Suggestion| {
            if too_much && e.rule.as_deref() != Some("phrases") || crate::rules_new::held(src, e.start, e.end, &e.replacement) {
                return false;
            }
            let old = slice(src, e.start, e.end);
            // A respelling of a mangled word ("That;s" -> "That's") is no formalizing or swap (rules_new::respelled)
            !(sw.ai_words && adds_tell(&old, &e.replacement, py))
                && (matches!(e.rule.as_deref(), Some("phrases" | "name-capitals" | "contractions-missing-apostrophe" | "overreg" | "dup")) // rules_new's closed tables of fixes: no word of them is the model's own idea
                    || respelled(&rules, &old, &e.replacement) || (!(sw.formal_tone && formalizes(&old, &e.replacement, py)) && !(sw.word_swaps && swaps_words(&old, &e.replacement) && !run_apart(e, &old))))
                // the meaning guard holds every edit, whatever the switches (a meaning change is never the writer's style)
                && (e.rule.as_deref() == Some("phrases") || keeps_meaning(src, e.start, &old, &e.replacement)) // the table's "duznt" is "doesn't"
                && (matches!(e.rule.as_deref(), Some("spelling" | "dialect" | "overreg" | "phrases")) // they only respell a word: no tense ("rendere" -> "rendered", "teached" -> "taught")
                    || !crate::tense::moves_tense(src, &slice(src, 0, e.start), &old, &e.replacement, &slice(src, e.end, usize::MAX)))
    };
    // side-by-side fixes that don't pass together are judged one by one: one risky word doesn't cost the typos beside it their fixes
    let edits = joined(src, diff_edits(src, out, true).into_iter().map(ruled), moved);
    joined(src, edits.into_iter().flat_map(|e| if passes(&e) { vec![e] } else { word_by_word(src, &e).into_iter().map(ruled).filter(passes).collect() }), swapped)
}

/// A word the table moved ("explain me this" -> "explain this to me") is one fix, not one half that takes it away and one that puts it back.
fn moved(src: &str, last: &Suggestion, e: &Suggestion) -> bool {
    let phrase = |e: &Suggestion| e.rule.as_deref() == Some("phrases");
    let has = |e: &Suggestion, words: &str| format!(" {} ", e.replacement.to_lowercase()).contains(&format!(" {} ", words.to_lowercase()));
    let gone = |e: &Suggestion| (e.replacement.trim().is_empty() && e.end > e.start).then(|| slice(src, e.start, e.end).trim().to_string());
    phrase(last) && phrase(e) && (gone(e).is_some_and(|w| has(last, &w)) || gone(last).is_some_and(|w| has(e, &w)))
}

/// So are two words that changed places ("Me and Priya" -> "Priya and I", "where is he" -> "where he is"): either half alone says one of them twice.
fn swapped(src: &str, last: &Suggestion, e: &Suggestion) -> bool {
    let words = |text: &str| -> Vec<String> {
        let subject = |w: &str| match w { "me" => "i", "him" => "he", "her" => "she", "us" => "we", "them" => "they", w => w }.to_string();
        text.to_lowercase().split_whitespace().map(subject).collect()
    };
    let old = |e: &Suggestion| words(&slice(src, e.start, e.end));
    let crossed = |a: &Suggestion, b: &Suggestion| words(&a.replacement).iter().any(|w| old(b).contains(w) && !words(&b.replacement).contains(w) && !old(a).contains(w));
    let sound = |e: &Suggestion| e.rule.as_deref() == Some("soundalike");
    !sound(last) && !sound(e) && slice(src, last.end, e.start).split_whitespace().count() <= 2 && (crossed(last, e) || crossed(e, last))
}

/// `edits` with each one that is `together` with the one before it made one edit.
fn joined(src: &str, edits: impl IntoIterator<Item = Suggestion>, together: fn(&str, &Suggestion, &Suggestion) -> bool) -> Vec<Suggestion> {
    let mut out: Vec<Suggestion> = Vec::new();
    for e in edits {
        match out.last_mut() {
            Some(last) if together(src, last, &e) => {
                last.replacement += &(slice(src, last.end, e.start) + &e.replacement);
                last.end = e.end;
                if last.replacement.ends_with(' ') && slice(src, last.end - 1, last.end) == " " {
                    last.replacement.pop();
                    last.end -= 1;
                }
                last.reason = reason(&slice(src, last.start, last.end), &last.replacement).into();
            }
            _ => out.push(e),
        }
    }
    out
}

/// The words of an edit beside their replacements ("recieves everyday" -> "receives every day": a word may split in two, or two may join); none if they don't pair up.
fn paired(a: &[&str], b: &[&str]) -> Option<Vec<(String, String)>> {
    let joins = |two: &[&str], one: &str| two.len() == 2 && two.concat().to_lowercase() == one.to_lowercase();
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        let (m, n) = if joins(&b[j..b.len().min(j + 2)], a[i]) { (1, 2) } else if joins(&a[i..a.len().min(i + 2)], b[j]) { (2, 1) } else { (1, 1) };
        out.push((a[i..i + m].join(" "), b[j..j + n].join(" ")));
        i += m;
        j += n;
    }
    (i == a.len() && j == b.len()).then_some(out)
}

/// An edit of several words as one edit per changed word; none if the words don't pair up.
fn word_by_word(src: &str, e: &Suggestion) -> Vec<Suggestion> {
    let old = slice(src, e.start, e.end);
    let (a, b): (Vec<&str>, Vec<&str>) = (old.split(' ').collect(), e.replacement.split(' ').collect());
    // "shoul dn't" is one word
    if a.len() < 2 || a.iter().chain(&b).any(|w| w.is_empty()) || a.iter().any(|w| w.to_lowercase().replace('’', "'") == "dn't") {
        return Vec::new();
    }
    let mut at = e.start;
    paired(&a, &b).unwrap_or_default().into_iter().filter_map(|(x, y)| {
        let start = at;
        at += x.chars().count() + 1;
        (x != y).then(|| Suggestion { start, end: at - 1, replacement: y, ..e.clone() })
    }).collect()
}

/// `src` with `edits` (in order, not overlapping, positions in characters) applied: edits.py's apply_edits.
pub fn apply_suggestions(src: &str, edits: &[Suggestion]) -> String {
    let chars: Vec<char> = src.chars().collect();
    let (mut out, mut cursor) = (String::new(), 0);
    for e in edits {
        out.extend(&chars[cursor..e.start]);
        out += &e.replacement;
        cursor = e.end;
    }
    out.extend(&chars[cursor..]);
    out
}

/// Python's whitespace (`str.isspace`, what `str.split()` and `strip()` cut on): Unicode White_Space plus U+001C..U+001F.
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1C}'..='\u{1F}').contains(&c)
}

/// `" ".join(s.split())`: Python's whitespace runs as one space, none at the ends. max.py collapses the 12B's answer line this way.
pub fn collapse_spaces(s: &str) -> String {
    s.split(py_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// edits.py's without_hyphen_joins: `hyp` with every edit dropped whose only change turns the spaces inside the original span into
/// hyphens ("wood pigeon" -> "wood-pigeon", the 12B's habit, often the writer's style), whitespace normalized.
pub fn without_hyphen_joins(src: &str, hyp: &str) -> String {
    let join = |old: &str, new: &str| old.trim_matches(py_space).contains(' ') && old.replace(' ', "-") == new;
    let kept: Vec<Suggestion> = span_edits(src, hyp).into_iter().filter(|e| !join(&slice(src, e.start, e.end), &e.replacement)).collect();
    collapse_spaces(&apply_suggestions(src, &kept))
}

/// max.py's voice version of the 12B: its `answer` (the cleaned answer line) through the voice filter, with Python's word boundaries
/// as edits.py has them, then the hyphen-join filter.
pub fn voice_12b(src: &str, answer: &str) -> String {
    voice_12b_with(src, answer, &Sw::default())
}

/// `voice_12b` with the voice rules' effective values.
pub fn voice_12b_with(src: &str, answer: &str, sw: &Sw) -> String {
    without_hyphen_joins(src, &apply_suggestions(src, &filtered(src, answer.trim_matches(py_space), true, sw, &[])))
}

/// True if the 12B's `answer` changes too much of `src` for any of it to be offered (voice_12b's threshold: the edit distance in
/// characters over 30% of the sentence and over 6), so the sentence goes unchecked.
pub fn voice_12b_too_much(src: &str, answer: &str) -> bool {
    voice_12b_too_much_with(src, answer, &Sw::default())
}

pub fn voice_12b_too_much_with(src: &str, answer: &str, sw: &Sw) -> bool {
    sw.change_limit && too_much(src, answer.trim_matches(py_space), py_space)
}

/// The careful stage's edits to `src`: span edits to `voice_12b`'s text, without its whitespace normalization. An edit that only
/// changes spacing (an NBSP, a double space, a tab) is dropped, and a fix keeps the writer's spacing on either side of it.
pub fn voice_12b_edits(src: &str, answer: &str) -> Vec<Suggestion> {
    voice_12b_edits_with(src, answer, &Sw::default())
}

pub fn voice_12b_edits_with(src: &str, answer: &str, sw: &Sw) -> Vec<Suggestion> {
    let lead = |s: &str| s.chars().take_while(|&c| py_space(c)).count();
    let trail = |s: &str| s.chars().rev().take_while(|&c| py_space(c)).count();
    let mut out = Vec::new();
    for mut e in span_edits(src, &voice_12b_with(src, answer, sw)) {
        let old = slice(src, e.start, e.end);
        if collapse_spaces(&old) == collapse_spaces(&e.replacement) {
            continue;
        }
        // ponytail: only the edges; spacing changed inside a multi-word fix ("a  big" -> "an big") still goes with it
        let (len, new_len) = (old.chars().count(), e.replacement.chars().count());
        let (lo, ln) = (lead(&old), lead(&e.replacement));
        if lo > 0 && ln > 0 && lo < len && ln < new_len {
            e.start += lo;
            e.replacement = e.replacement.chars().skip(ln).collect();
        }
        let old = slice(src, e.start, e.end);
        let (len, new_len) = (old.chars().count(), e.replacement.chars().count());
        let (to, tn) = (trail(&old), trail(&e.replacement));
        if to > 0 && tn > 0 && to < len && tn < new_len {
            e.end -= to;
            e.replacement = e.replacement.chars().take(new_len - tn).collect();
        }
        out.push(e);
    }
    out
}

/// What the right one of two words people mix up is for ("their" to "there"), from ai-tells.js's NITPICKY_MIXED_UP.
fn mixed_up(old: &str, new: &str) -> Option<&'static str> {
    static GROUPS: LazyLock<Vec<HashMap<String, String>>> = LazyLock::new(|| js_list("NITPICKY_MIXED_UP"));
    let plain = |s: &str| s.to_lowercase().replace('’', "'");
    let (old, new) = (plain(old), plain(new));
    if old == new {
        return None; // a capital on "then" isn't a mix-up
    }
    GROUPS.iter().find(|g| g.contains_key(&old) && g.contains_key(&new)).map(|g| g[&new].as_str()).filter(|s| !s.is_empty())
}

/// What a card says, by kind of fix (ai-tells.js's NITPICKY_REASONS).
static REASONS: LazyLock<HashMap<String, String>> = LazyLock::new(|| js_list::<(String, String)>("NITPICKY_REASONS").into_iter().collect());

/// a and b are forms of one word: the same verb ("go", "went"), or one stem with an ending ("city", "cities").
fn same_word(a: &str, b: &str) -> bool {
    if crate::tense::forms(a).iter().any(|f| crate::tense::forms(b).iter().any(|g| g.0 == f.0)) {
        return true;
    }
    let k = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let rest = |s: &str| s.chars().skip(k).collect::<String>();
    let doubled = a.chars().take(k).last();
    let listed = |s: &str| ["s", "es", "ed", "d", "ing", "ies", "ied", "ly", "er", "est"].contains(&s);
    let ending = |s: &str| listed(s) || doubled.and_then(|c| s.strip_prefix(c)).is_some_and(listed); // "preferred" doubles its r
    let fits = |s: &str| ending(s) || ["", "e", "y"].contains(&s);
    let (p, q) = (rest(a), rest(b));
    k >= 3 && fits(&p) && fits(&q) && (ending(&p) || ending(&q))
}

/// llm-engine.js explain(): the REASONS key for the fix `src[start..end]` to `next`, or None for the plain sentence of its short reason. It says only
/// what the fix itself and the dictionary show: the rule's name alone isn't proof (rule "real-words" also mends "totaly", which is no word).
/// `unknown`: words the dictionary lacks, lowercase.
fn explain(src: &str, start: usize, end: usize, next: &str, short: &str, rule: Option<&str>, unknown: &HashSet<String>) -> Option<&'static str> {
    static OPENS: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r#"(?:^|[.!?\n]["'”’)\]]*[{JS_SPACE_CLASS}]*)$"#)));
    static STOP: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"\.(?=[{JS_SPACE_CLASS}]|\z)")));
    static STOP_INSIDE: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"\.[{JS_SPACE_CLASS}]")));
    static SHORTENED: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:n't|'(?:ll|re|ve|m|d))\z"));
    static UPPER: LazyLock<Regex> = LazyLock::new(|| regex(r"\p{Lu}"));
    static ONE: LazyLock<Regex> = LazyLock::new(|| regex(r"\A[\p{L}\p{M}']+\z"));
    let plain = |s: &str| js_trim(&s.to_lowercase().replace('’', "'")).to_string();
    let old = slice(src, start, end);
    let (o, n) = (plain(&old), plain(next));
    let has = |re: &Regex, s: &str| re.is_match(s).unwrap_or(false);
    let count = |s: &str, c: char| s.matches(c).count();
    match rule {
        Some("spelling-dialect") => return Some("dialect"),
        Some("oxford-comma") => return Some("oxford"),
        Some("no-oxford-comma") => return Some("nooxford"),
        Some("title") => return Some("title"),
        _ => {}
    }
    if n.is_empty() && !o.is_empty() {
        let (before, after) = (slice(src, 0, start).to_lowercase(), src.chars().skip(end).collect::<String>().to_lowercase());
        let next_word = after.trim_start_matches(js_space).split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’')).next();
        if before.trim_end_matches(js_space).rsplit(js_space).next() == Some(&o) || next_word == Some(&o) {
            return Some("twice");
        }
    }
    if short == "Capitalization" {
        let (was, now) = (js_trim(&old), js_trim(next));
        let opens_upper = |s: &str| s.chars().next().is_some_and(|c| has(&UPPER, c.encode_utf8(&mut [0; 4])));
        if matches(&UPPER, now).count() < matches(&UPPER, was).count() {
            return Some("lower");
        }
        if now == "I" {
            return Some("i");
        }
        return Some(if opens_upper(now) && !opens_upper(was) && has(&OPENS, &slice(src, 0, start)) { "start" } else { "name" });
    }
    if short == "Punctuation" {
        let marks = count(&n, '\'').cmp(&count(&o, '\''));
        if marks.is_lt() {
            return Some("noapostrophe");
        }
        if marks.is_gt() {
            return Some(if rule == Some("possessive") { "owns" } else if has(&SHORTENED, &n) { "short" } else { "apostrophe" });
        }
        if matches(&STOP, &n).count() > matches(&STOP, &o).count() {
            let after = src.chars().skip(end).any(char::is_alphanumeric);
            return Some(if after || has(&STOP_INSIDE, &n) { "split" } else { "stop" });
        }
        if count(&n, '?') > count(&o, '?') {
            return Some("question");
        }
        let bare = |s: &str| s.chars().filter(|&c| c != ',' && !js_space(c)).collect::<String>();
        if bare(&o) != bare(&n) {
            return None;
        }
        let spaced = |s: &str| s.chars().any(js_space);
        return match count(&n, ',').cmp(&count(&o, ',')) {
            std::cmp::Ordering::Greater => Some("comma"),
            std::cmp::Ordering::Less => Some("nocomma"),
            std::cmp::Ordering::Equal => (spaced(next) && !spaced(&old)).then_some("space"),
        };
    }
    if short != "Spelling or word form" && short != "Word choice" {
        return None;
    }
    if NOT_WORD_CHAR.replace_all(&o, "") == NOT_WORD_CHAR.replace_all(&n, "") {
        return Some(if words(&n).len() > words(&o).len() { "apart" } else { "together" });
    }
    if !has(&ONE, &o) {
        return None;
    }
    if unknown.contains(&o) {
        return Some("unknown");
    }
    if has(&ONE, &n) && same_word(&o, &n) {
        return Some("form");
    }
    match rule {
        Some("soundalike") => Some("sounds"),
        Some("real-words") => Some("real"),
        _ => None,
    }
}

/// A span edit's short reason as the message the writer sees, and its type. `text`: what its characters count in (the sentence, or the merged
/// text for the text stage's); `unknown`: the words the dictionary lacks.
pub fn describe(text: &str, e: Suggestion, unknown: &HashSet<String>) -> Suggestion {
    match DESCRIPTIONS.iter().find(|(key, ..)| *key == e.reason) {
        Some(&(_, message, kind)) => {
            let known = || explain(text, e.start, e.end, &e.replacement, &e.reason, e.rule.as_deref(), unknown).map(|key| REASONS[key].as_str());
            let reason = mixed_up(&slice(text, e.start, e.end), &e.replacement).or_else(known).unwrap_or(message).to_string();
            Suggestion { reason, kind: Some(kind.into()), ..e }
        }
        None => e,
    }
}

/// Run-on flags from the grammar tagger: `flagged` is its output with the suggested breaks filled in. Each break not already among
/// the fixes becomes an optional clarity suggestion, never applied by itself.
pub fn flag_suggestions(src: &str, fixes: &[Suggestion], flagged: &str) -> Vec<Suggestion> {
    flag_suggestions_with(src, fixes, flagged, &Sw::default())
}

pub fn flag_suggestions_with(src: &str, fixes: &[Suggestion], flagged: &str, sw: &Sw) -> Vec<Suggestion> {
    let same = |a: &Suggestion, b: &Suggestion| a.start == b.start && a.end == b.end && a.replacement == b.replacement;
    suggestions_with(src, flagged, sw)
        .into_iter()
        .filter(|e| !fixes.iter().any(|f| same(e, f) || (e.start < f.end && f.start < e.end)))
        .map(|mut e| {
            if e.replacement.starts_with(['.', ',', '?']) {
                // "and -> . And" reads as "home and -> home. And": the JS's /(\S+)(\s*)$/ on the text before
                let before = slice(src, 0, e.start);
                let word_end = before.trim_end_matches(js_space).len();
                let word_start = before[..word_end].rfind(js_space).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
                if word_start < word_end {
                    e.start -= before[word_start..].chars().count();
                    e.replacement = before[word_start..word_end].to_string() + &e.replacement;
                }
            }
            Suggestion { reason: RUNON_REASON.into(), kind: Some("clarity".into()), rule: Some("long-sentences".into()), ..e }
        })
        .collect()
}

/// The sentences of `text`, trimmed, with their start (characters). `breaks` are character offsets where a rich editor starts a
/// new block, which its plain text can't show. ICU's sentence breaks in the JS, UAX #29's (unicode-segmentation) here.
pub fn sentences_of(text: &str, breaks: &[usize]) -> Vec<Part> {
    let chars: Vec<char> = text.chars().collect();
    let mut cuts = vec![0];
    cuts.extend_from_slice(breaks);
    cuts.push(chars.len());
    let mut parts = Vec::new();
    for cut in cuts.windows(2) {
        let (from, end) = (cut[0], cut[1].min(chars.len()));
        if from >= end {
            continue; // String.prototype.slice gives "" here
        }
        let first = parts.len(); // this block's first part, which a quote must not reach back past
        let block: String = chars[from..end].iter().collect();
        let mut segments: Vec<(String, usize)> = Vec::new(); // (segment, its index in characters)
        let (mut byte, mut index) = (0, 0);
        for (b, segment) in block.split_sentence_bound_indices() {
            index += block[byte..b].chars().count();
            byte = b;
            match segments.last_mut() {
                Some(last) if ABBREVIATION.is_match(&last.0).unwrap_or(false) // "Mr. Smith" is one sentence
                    || MARK_BEFORE.is_match(&last.0).unwrap_or(false) && MARK_OPENS.is_match(segment).unwrap_or(false) => last.0 += segment,
                _ => segments.push((segment.to_string(), index)),
            }
        }
        for (segment, index) in segments {
            let seg: Vec<char> = segment.chars().collect();
            let mut line_start = 0;
            // a line break always ends a sentence, as in a list
            for line in seg.split(|&c| c == '\n') {
                let mut offset = from + index + line_start;
                line_start += line.len() + 1;
                let line: String = line.iter().collect();
                for piece in split_missing_space(&line) {
                    let core = js_trim(piece);
                    if !core.is_empty() && LETTER.is_match(core).unwrap_or(false) {
                        let lead = piece.chars().take_while(|&c| js_space(c)).count();
                        parts.push(Part { text: core.to_string(), start: offset + lead, too_long: utf16_len(core) > MAX_SENTENCE_CHARS });
                    } else if parts.len() > first && !core.is_empty() && core.chars().all(|c| matches!(c, '"' | '\'' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}')) {
                        // A piece of nothing but quote marks is the end of the sentence before,
                        // when only spaces, tabs or NBSP lie between them and they are in the same block
                        let at = offset + piece.chars().take_while(|&c| js_space(c)).count();
                        let last = parts.last_mut().expect("parts.len() > first");
                        if chars[last.start + last.text.chars().count()..at].iter().all(|&c| matches!(c, ' ' | '\t' | '\u{A0}')) {
                            last.text = chars[last.start..at + core.chars().count()].iter().collect();
                            last.too_long = utf16_len(&last.text) > MAX_SENTENCE_CHARS;
                        }
                    }
                    offset += piece.chars().count();
                }
            }
        }
    }
    parts
}

/// `line.split(MISSING_SPACE)`: cut after each lowercase letter and stop that a capital follows.
fn split_missing_space(line: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut from = 0;
    for m in MISSING_SPACE.find_iter(line).map_while(Result::ok) {
        let cut = m.end() - m.as_str().chars().last().map_or(0, char::len_utf8);
        pieces.push(&line[from..cut]);
        from = cut;
    }
    pieces.push(&line[from..]);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertions_widened_over_one_word_are_one_edit() {
        // REALEC dev: "In " before the first word widens right, "," after it widens left; two edits on 0..4 made provenance.rs panic
        let got: Vec<(usize, usize, String)> = span_edits("2012 mobile usage", "In 2012, mobile usage").into_iter().map(|e| (e.start, e.end, e.replacement)).collect();
        assert_eq!(got, vec![(0, 4, "In 2012,".to_string())]);
    }

    #[test]
    fn tells_load_from_the_extension() {
        assert!(tells().iter().any(|t| t == "delve") && tells().iter().any(|t| t == "it is important to note"));
        assert!(adds_tell("We use it.", "We leverage it.", false) && !adds_tell("We leverage it.", "We leverage it.", false));
        assert!(adds_tell("We use ÏÏÏÏÏÏleverage.", "We use leverage.", true) && !adds_tell("We use ÏÏÏÏÏÏleverage.", "We use leverage.", false));
        assert!(!adds_tell("We leverge it.", "We leverage it.", false), "the writer's own word, spelled right");
    }

    #[test]
    fn filters_and_messages() {
        let kept = suggestions("I saw cat.", "I saw the cat.");
        assert_eq!(kept.len(), 1);
        assert_eq!(describe("", kept[0].clone(), &HashSet::new()).kind.as_deref(), Some("grammar"));
        assert!(suggestions("I'm gonna go.", "I'm going to go.").is_empty()); // formalizes
        // an agreement fix keeps the contraction ("don't" -> "doesn't" is still one): not formalizing
        let kept = suggestions("She don't like the new office.", "She doesn't like the new office.");
        assert_eq!(kept.iter().map(|e| e.replacement.as_str()).collect::<Vec<_>>(), ["doesn't"]);
        assert!(suggestions("He don't know the answer.", "He didn't know the answer.").is_empty()); // a tense change is no agreement fix
        assert!(suggestions("Hello there.", "  ").is_empty());
    }

    /// A respelling of a mangled word passes the voice filters, which would drop it as
    /// formalizing ("That;s" -> "That's" loses nothing but looks like a swap) or as swapping words ("shoul dn't" -> "shouldn't").
    #[test]
    fn a_respelling_passes_the_voice_filters() {
        let edited = |src: &str, hyp: &str| apply_suggestions(src, &suggestions(src, hyp));
        assert_eq!(edited("That;s where it is.", "That's where it is."), "That's where it is.");
        assert_eq!(edited("Like you shoul dn't do it.", "Like you shouldn't do it."), "Like you shouldn't do it.");
        assert_eq!(edited("I'm sure.", "Im sure."), "I'm sure.", "an apostrophe is never lost");
        assert_eq!(edited("Me everyday I play.", "Me every day I play."), "Me everyday I play.", "a space added is not a respelling");
    }

    /// The meaning guard (edits.py keeps_meaning, llm-engine.js keepsMeaning): the shared cases of shared/fixtures/meaning_guard_cases.json,
    /// with the JS's word rules and with Python's (the 12B's voice version).
    #[test]
    fn the_meaning_guard_answers_the_shared_cases() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/fixtures/meaning_guard_cases.json");
        let fixture: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for c in fixture["cases"].as_array().unwrap() {
            let (src, hyp, want) = (c["src"].as_str().unwrap(), c["hyp"].as_str().unwrap(), c["want"].as_str().unwrap());
            for py in [false, true] {
                let owners: Vec<crate::provenance::Owner> = c["owners"].as_array().into_iter().flatten()
                    .map(|o| crate::provenance::Owner(o[0].as_u64().unwrap() as usize, o[1].as_u64().unwrap() as usize, o[2].as_str().unwrap().to_string()))
                    .collect();
                assert_eq!(apply_suggestions(src, &filtered(src, hyp, py, &Sw::default(), &owners)), want, "{c} (py {py})");
            }
        }
    }

    #[test]
    fn run_on_flags_take_the_word_before() {
        let src = "We went home and we slept.";
        let flags = flag_suggestions(src, &[], "We went home. We slept.");
        assert_eq!(flags.len(), 1);
        assert_eq!((flags[0].start, flags[0].reason.as_str(), flags[0].kind.as_deref()), (8, RUNON_REASON, Some("clarity")));
        assert_eq!(slice(src, flags[0].start, flags[0].end), "home and we");
        assert_eq!(flags[0].replacement, "home. We");
    }

    #[test]
    fn spacing_is_never_a_suggestion() {
        // the tagger rejoins words with single spaces: tabs, space runs, NBSPs and line breaks stay the writer's
        for src in ["2\tGitHub Typo Corpus\tLarge collection", "She  went home.", "She went\u{a0}home.", "She went \t home.", "She went\nhome."] {
            assert!(suggestions(src, &words(src).join(" ")).is_empty(), "{src:?}");
        }
        let view = |src: &str, hyp: &str| -> Vec<(String, String)> {
            suggestions(src, hyp).into_iter().map(|e| (slice(src, e.start, e.end), e.replacement)).collect()
        };
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(view("2\tGithub\tlarge collection", "2 GitHub Large collection"), [pair("Github\tlarge", "GitHub\tLarge")]);
        assert_eq!(view("She  go\thome.", "She goes home."), [pair("go", "goes")]);
        assert_eq!(view("I saw\tcat.", "I saw the cat."), [pair("saw\t", "saw\tthe ")]);
        // the change cap counts the words' changes, not the writer's spacing; words past the cap are still dropped
        let row = "1\t2\t3\t4\t5\t6\t7\t8\tShe go home.";
        assert!(!changes_too_much(row, "1 2 3 4 5 6 7 8 She goes home."));
        assert_eq!(view(row, "1 2 3 4 5 6 7 8 She goes home."), [pair("go", "goes")]);
        for sep in [" ", "\t"] {
            let typos = "Teh kat sitt onn teh matt".split(' ').collect::<Vec<_>>().join(sep);
            assert!(changes_too_much(&typos, "The cat sat on the mat") && suggestions(&typos, "The cat sat on the mat").is_empty(), "{sep:?}");
        }
        assert!(!voice_12b_too_much(row, "1 2 3 4 5 6 7 8 She goes home."));
        let dropped = suggestions("Hello , world.", "Hello, world.");
        assert_eq!(dropped.iter().map(|e| e.reason.as_str()).collect::<Vec<_>>(), ["Punctuation"]); // never "capitalization"
        // so is a space added after a comma, or moved around it; a real case change stays capitalization
        let reasons = |src: &str, hyp: &str| suggestions(src, hyp).into_iter().map(|e| e.reason).collect::<Vec<_>>();
        assert_eq!(reasons("Hello,world.", "Hello, world."), ["Punctuation"]);
        assert_eq!(reasons("Thanks alot.", "Thanks a lot."), ["Spelling or word form"]); // one word or two: not punctuation
        assert_eq!(reasons("x\t,y", "x, y"), ["Punctuation"]);
        assert_eq!(reasons("Then i went.", "Then I went."), ["Capitalization"]);
    }

    /// Two words people mix up: the card says what the right one is for. The same cases in test-llm.js.
    #[test]
    fn two_words_that_changed_places_are_one_fix() {
        let of = |src: &str, hyp: &str, end: usize| -> Vec<(usize, usize, String)> {
            suggestions_owned(src, hyp, &Sw::default(), &[crate::provenance::Owner(0, end, "phrases".into())]).into_iter().map(|e| (e.start, e.end, e.replacement)).collect()
        };
        assert_eq!(of("Me and Priya has been late.", "Priya and I have been late.", 16), [(0, 16, "Priya and I have".to_string())]);
        assert_eq!(of("Me and him went out.", "He and I went out.", 10), [(0, 10, "He and I".to_string())]);
        assert_eq!(of("Him and me was late.", "He and I were late.", 14).len(), 2);
        let one = suggestions("I don't know where is he.", "I don't know where he is.");
        assert_eq!(one.iter().map(|e| (e.start, e.end, e.replacement.as_str(), e.reason.as_str())).collect::<Vec<_>>(), [(13, 24, "where he is", "Word order")]);
    }

    #[test]
    fn a_mixed_up_word_is_explained() {
        let told = |src: &str, hyp: &str| suggestions(src, hyp).into_iter().map(|e| describe(src, e, &HashSet::new())).map(|e| (e.reason, e.kind.unwrap())).collect::<Vec<_>>();
        let one = |reason: &str, kind: &str| vec![(reason.to_string(), kind.to_string())];
        assert_eq!(told("But their is a problem.", "But there is a problem."), one("“There” is for a place, or to say that something exists.", "grammar"));
        assert_eq!(told("Its raining a lot today.", "It’s raining a lot today."), one("“It’s” is short for “it is” or “it has”.", "punctuation"));
        assert_eq!(told("I could of asked them.", "I could have asked them."), one("After could, would or should it’s “have”. It only sounds like “of”.", "grammar"));
        assert_eq!(told("I recieved the book today.", "I received the book today."), one("The spelling or form of this word looks off.", "grammar"));
    }

    /// Why a fix is offered: test-llm.js runs the same cases.
    #[test]
    fn a_reason_says_only_what_the_fix_and_the_dictionary_show() {
        #[derive(serde::Deserialize)]
        struct Case {
            text: String,
            start: usize,
            end: usize,
            new: String,
            rule: String,
            unknown: HashSet<String>,
            want: String,
        }
        let cases: Vec<Case> = serde_json::from_str(include_str!("../../../shared/fixtures/reasons.json")).unwrap();
        assert!(cases.len() > 40);
        for c in cases {
            let short = reason(&slice(&c.text, c.start, c.end), &c.new).to_string();
            let e = Suggestion { start: c.start, end: c.end, replacement: c.new.clone(), reason: short, kind: None, rule: Some(c.rule.clone()) };
            let want = REASONS.get(&c.want).cloned().unwrap_or(c.want.clone());
            assert_eq!(describe(&c.text, e, &c.unknown).reason, want, "{} {} {}", c.text, c.new, c.rule);
        }
    }

    /// A lone quote mark after a sentence's end belongs to that sentence (llm-engine.js sentencesOf; test_parity's
    /// QUOTE_CASES and test-llm.js's cases), in the same block and with only space, tab or NBSP between.
    #[test]
    fn a_lone_quote_stays_with_its_sentence() {
        let cut = |text: &str, breaks: &[usize]| sentences_of(text, breaks).into_iter().map(|p| (p.text, p.start)).collect::<Vec<_>>();
        let one = |t: &str| vec![(t.to_string(), 0)];
        assert_eq!(cut("He said \"go. \"", &[]), one("He said \"go. \""));
        assert_eq!(cut("\"We left,\" she says. \"", &[]), one("\"We left,\" she says. \""));
        assert_eq!(cut("She left. \"Go home,\" he said. \"", &[]), [("She left.".to_string(), 0), ("\"Go home,\" he said. \"".to_string(), 10)]);
        assert_eq!(cut("He left. '", &[]), one("He left. '"));
        assert_eq!(cut("He left.\u{A0}\u{201D}", &[]), one("He left.\u{A0}\u{201D}"));
        assert_eq!(cut("Did you?Did you not?", &[]), [("Did you?".to_string(), 0), ("Did you not?".to_string(), 8)]);
        assert_eq!(cut("Fine.\n\"", &[]), one("Fine."));
        assert!(cut("\"", &[]).is_empty());
        assert_eq!(cut("Hi. \"", &[4]), one("Hi."));
        assert_eq!(cut("Caf\u{E9} \u{1F600} na\u{EF}ve. \"", &[]), one("Caf\u{E9} \u{1F600} na\u{EF}ve. \""));
        for one in ["I want to build my app in .NET MAUI.", "Put it in !important now.", "Copy the .env file."] {
            assert_eq!(cut(one, &[]).len(), 1, "{one}");
        }
        assert_eq!(cut("I like it .You do too.", &[]).len(), 2);
    }

    #[test]
    fn empty_text_has_no_sentences() {
        assert!(sentences_of("", &[]).is_empty() && sentences_of("   \n ", &[]).is_empty());
    }
}
