//! The grammar pipeline: a port of extension/public/grammar-engine.js's `correct` (one sentence in, the corrected sentence out,
//! easy_merge.merge's order). The tagger's edits; the sound-alike head's, then the possessive head's, where nothing else edits; the
//! easy model's kinds; the spelling layer's sure fixes and the contraction list on words still untouched; tidy(); then the run-on
//! fixer's sure marks, its flags as `flagged`. Each layer is on only when its files are in the model folder, as in the JS.
//! nitpicky_model/test_correct_parity.py holds it to grammar-engine.js running in Chrome.
//!
//! The JS's regex rules are kept: `\w`, `\d` and `\b` are ASCII, `\s` is JavaScript's whitespace. Positions are characters (the
//! JS's UTF-16 offsets on each side are only used on that side's own text).
//!
//! Thorough mode (`loadLarge`): the large model in the folder's `large/` subfolder makes the tagger's edits (same tokenizer,
//! labels and verb list, so only its weights are read); the main model still gives the heads their hidden vectors (the ones it has
//! read lately, as `vectorsFor`), the easy model and the run-on fixer run as before. Its voice guard (`voiceHeld`): a verb-form
//! change inside quotes or in a sentence with dialect markers comes back in `optional`, never applied. The large model is read on
//! the first thorough call (as `loadLarge`); without `large/`, or when it fails to load, thorough is an error.
use crate::edit::Edit;
use crate::mc8::{Gap, GapRun};
use crate::rules::{RuleSet, Sw};
use crate::rules_new::{self, Lang, Rules};
use crate::mlm::Mlm;
use crate::provenance::{Owner, Trace};
use crate::heads::{slice, upper_first, Heads, Possessive, PunctHead, SoundAlike, SoundCandidate};
use crate::runons::RunOns;
use crate::spell::{words_of, Context, Spell, Tier};
use crate::tagger::{read_json, Tagger};
use crate::text_stage::{text_stage_traced, TextCtx, CAP_I, LONE_I};
use crate::word_split::{js_space, WordSplit, JS_NOT_SPACE, JS_SPACE_CLASS};
use fancy_regex::{Captures, Regex};
use serde::Serialize;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};

// The word splitter's rules ship with the extension, not the model folder.
const RULES: &str = include_str!("../../../extension/public/tokenizer-rules.json");

const NEGATIVES: [&str; 16] = ["dont", "isnt", "arent", "wasnt", "werent", "doesnt", "didnt", "couldnt", "wouldnt", "shouldnt", "hasnt", "havent",
                               "hadnt", "mustnt", "neednt", "aint"];
const CONTRACTIONS: [(&str, &str); 28] = [("im", "I'm"), ("ive", "I've"), ("youre", "you're"), ("youve", "you've"), ("youll", "you'll"),
    ("youd", "you'd"), ("theyre", "they're"), ("theyve", "they've"), ("theyll", "they'll"), ("theyd", "they'd"), ("weve", "we've"),
    ("hes", "he's"), ("hed", "he'd"), ("shes", "she's"), ("itll", "it'll"), ("itd", "it'd"), ("thats", "that's"), ("thatll", "that'll"),
    ("whats", "what's"), ("whatll", "what'll"), ("whos", "who's"), ("whod", "who'd"), ("theres", "there's"), ("couldve", "could've"),
    ("wouldve", "would've"), ("shouldve", "should've"), ("mightve", "might've"), ("mustve", "must've")];
// easy_merge.SOUND, MODALS, PERFECT, EXPANSIONS: what the easy model may add, and the head's contraction repair.
const SOUND: [&[&str]; 14] = [&["its", "it's"], &["your", "you're"], &["their", "there", "they're"], &["then", "than"], &["to", "too"],
    &["lose", "loose"], &["whose", "who's"], &["lets", "let's"], &["alot", "a lot"], &["would of", "would have"], &["could of", "could have"],
    &["should of", "should have"], &["must of", "must have"], &["were", "we're", "where"]];
const MODALS: [&str; 6] = ["could", "would", "should", "must", "might", "may"];
const PERFECT: [&str; 5] = ["have", "has", "had", "'ve", "having"];
const EXPANSIONS: [(&str, &[&str]); 5] = [("you're", &["you are", "you"]), ("it's", &["it is", "it has", "it"]), ("they're", &["they are", "they"]),
    ("we're", &["we are", "we"]), ("who's", &["who is", "who"])];
const NOT_ENDS: [&str; 24] = ["e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "no", "fig", "approx", "cf", "al", "esp", "incl", "wrt", "cp", "resp", "ca", "viz"];
const NO_LARGE: &str = "thorough mode needs the large model: no large/model.onnx or large/model.int8-heads.onnx in the grammar folder";
const FLAG_MIN: f64 = 0.6; // the run-on fixer's quiet flag, as grammar-engine.js creates it
// easy_merge.merge's flag 10 (SPELL_FIRST "nonword"): a clitic alone is no word, so "dotn" -> "n't" is a model edit that isn't one
const CLITICS: [&str; 7] = ["n't", "'s", "'re", "'ve", "'ll", "'d", "'m"];
// Verbs that agree with their subject, the subjects that take the plural one, and "Where you going": `correct`'s misread()
/// Words whose "to" takes an -ing form ("I look forward to seeing you").
const TO_ING: [&str; 26] = ["forward", "used", "close", "closer", "committed", "dedicated", "addicted", "opposed", "accustomed", "devoted", "objected", "object", "admitted", "resorted",
    "accustom", "similar", "contribute", "contributes", "contributed", "contributing", "closest", "addition", "lead", "leads", "leading", "prior"];
const AGREES: [&str; 10] = ["am", "is", "are", "was", "were", "has", "have", "do", "does", "don't"];
const PLURAL_SUBJECTS: [&str; 4] = ["i", "you", "we", "they"];
static THIRD_S: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^ (?:[a-z]+ ){0,2}[a-z]+sss\b"));
static ASKS_WHERE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^ (?:you|they|we) (?:[a-z]+ing|go|went|live|lived|put|get|got|find|found|work|worked|buy|bought|come|came|eat|ate|stay|stayed|see|saw|keep|kept|park|parked|sleep|slept)\b"));
static PLURAL_OF: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:neither|either|none) of (?:my|the|his|her|our|your|their|these|those) $"));
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// a month and its day: "febuary 3rd"
static DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ \S+ (?:the )?[0-9]{1,2}(?:st|nd|rd|th)?\b").expect("constant pattern"));

/// Light's wide easy gate (with the retrained easy tagger): the easy model may also add a case-only change of one word and a
/// real-word swap (one dictionary word for another, 3+ letters, 1-2 letters apart). On only for a folder whose config.json says "easy_wide": true
/// (Light's); nitpicky_model/easy_wide.py and grammar-engine.js's wideKind give the same answers on fixtures/easy_wide_cases.json.
/// ponytail: `char::is_alphabetic` and Python's `isalpha` / JS's `\p{L}` differ on a few combining marks; the cases pin ASCII and accents.
fn wide_kind(old: &str, neu: &str, known: impl Fn(&str) -> bool) -> bool {
    let (o, n) = (old.trim(), neu.trim());
    if o.is_empty() || n.is_empty() || o == n || !o.chars().all(char::is_alphabetic) || !n.chars().all(char::is_alphabetic) {
        return false;
    }
    let (lo, ln) = (o.to_lowercase(), n.to_lowercase());
    if lo == ln {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (lo.chars().collect(), ln.chars().collect());
    a.len() >= 3 && b.len() >= 3 && (1..=2).contains(&crate::edits::distance(&a, &b)) && known(&lo) && known(&ln)
}

fn easy_wide_of(config: &Value) -> bool {
    config["easy_wide"].as_bool() == Some(true)
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad built-in pattern {pattern}: {e}"))
}
const W: &str = "[A-Za-z0-9_]"; // JavaScript's \w
// a contraction written without its apostrophe: /(?<![\w@#/.'’-])[A-Za-z]+(?![\w'’/@-])/g
static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"(?<![A-Za-z0-9_@#/.'’-])[A-Za-z]+(?![A-Za-z0-9_'’/@-])"));
static LAST_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{N}_']+"));
static NEW_SENTENCE: LazyLock<Regex> = LazyLock::new(|| re(r"[.;!?] [A-Z]"));
// easy_merge.no_new_end: what may follow a text's last word or mark, and an end mark right after a word
static TAIL: LazyLock<Regex> = LazyLock::new(|| re(r"[^\p{L}\p{N}_.?!,;:\x{2026}]*$"));
static WORD_END: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{N}_]$"));
static CLOSER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:please|thanks|thank you)$"));
static NEW_END: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<=[\p{{L}}\p{{N}}_])[{JS_SPACE_CLASS}]?[.?!]+$")));
static MARK: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"({JS_NOT_SPACE}?)([{JS_SPACE_CLASS}]?)[,.;:!?](?=[{JS_SPACE_CLASS}]|$)")));
static SPACE_BEFORE_MARK: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<={W}) ([.,;:!?])(?=[{JS_SPACE_CLASS}]|$)")));
// easy_merge.START (flag 9, rule "capitals"): a sentence start, with the word before the stop (m[2]), an opening mark (m[3]) and the lowercase word (m[4])
static START: LazyLock<Regex> = LazyLock::new(|| re(r#"(^|(\S*?)[.!?]\s+)(["'(]?)([a-z][a-z'’]*)(?=[\s,;!?)"]|[.:](?:\s|$)|$)"#)); // "http://" is no word
// easy_merge.NUMBER_HYPHEN: a hyphen the model puts after a number stands alone in its tokens: "a five - day trip"
static NUMBER_HYPHEN: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?<![A-Za-z0-9])([0-9]+|one|two|three|four|five|six|seven|eight|nine|ten|twelve|fifteen|twenty|thirty|forty|fifty|sixty|ninety|hundred) - ([a-z]+)( - (?=old))?"));
static DOUBLE_STOP: LazyLock<Regex> = LazyLock::new(|| re(r"(?<!\.)\.\.(?!\.)"));
static CHUNK: LazyLock<Regex> = LazyLock::new(|| re(&format!("{JS_NOT_SPACE}+")));
// spacing()'s "not prose" test, /[/@\:_=<>#\d(){}\[\];]|www|\.(?:com|...|html?)\b/i, run on the chunk with ASCII letters lowered
static NOT_PROSE: LazyLock<Regex> = LazyLock::new(|| re(r"[/@:_=<>#0-9(){}\[\];]|www|\.(?:com|org|net|io|js|py|pdf|txt|html?)(?![A-Za-z0-9_])"));
static GLUED: LazyLock<Regex> = LazyLock::new(|| re(r"([A-Za-z]{2,})([.?!,])(?=([A-Za-z]{2,}|I)(?:[^A-Za-z]|$))"));
static COMMA_LATE: LazyLock<Regex> = LazyLock::new(|| re(r"(?<=[A-Za-z]) ,(?=[A-Za-z]{2,})")); // "apples ,bananas"
// capitalAfterNewStop's /(\b[\w.]+)([.!?]) ([a-z]\w*)/g with an ASCII \b
static NEW_STOP: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"((?:(?<={W})(?!{W})|(?<!{W})(?={W}))[A-Za-z0-9_.]+)([.!?]) ([a-z]{W}*)")));
static LOWER_AFTER_SPACE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^([{JS_SPACE_CLASS}]+)(\p{{Ll}})")));
// voiceHeld's DIALECT with an ASCII \b; its /i (without u, ASCII letters only) is the pattern run on the text with ASCII letters lowered
static DIALECT: LazyLock<Regex> = LazyLock::new(|| {
    let b = format!("(?:(?<={W})(?!{W})|(?<!{W})(?={W}))");
    re(&format!(r"{b}(?:ain'?t|y'?all|gonna|wanna|gotta|dunno|innit|nothin'|somethin'|'em)(?![A-Za-z0-9_'])|{b}(?:don't|doesn't|didn't|can't|won't|never|nobody|ain't){b}[^.!?]*{b}(?:no|nothing|nobody|none|never|nowhere){b}"))
});

/// grammar-engine.js correct()'s reply. `flagged`: the sentence with the run-on fixer's suggested breaks filled in; `optional`:
/// thorough mode's held edits (voiceHeld), offered, never applied; `unknown`: the words the dictionary doesn't know (lowercased, first-seen order); `cut`:
/// the sentence ran past the model's 80 pieces, so its tail went unchecked.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Reply {
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flagged: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub optional: Vec<Edit>,
    /// The easy model's edits outside its sure kinds, on words nothing else changes: right about half the time, so offered only when the writer asks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub maybe: Vec<Edit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Which rule made each change from the sentence to `content` (provenance.rs; `[start, end, rule]`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub owners: Vec<Owner>,
    /// A text-stage reply only: paragraphs are left (`stage_more`).
    #[serde(skip)]
    pub more: bool,
}

pub struct Grammar {
    split: WordSplit,
    tagger: Arc<Mutex<Tagger>>, // shared by every Grammar on the same unchanged folder (TAGGERS); lock it for one whole read-then-use
    large: Option<Tagger>,         // the thorough model, read on first use (large())
    large_path: Option<PathBuf>,
    model_dir: PathBuf,
    threads: usize,
    easy: Option<Arc<Mutex<Tagger>>>,
    sound: Option<SoundAlike>,
    head_sets: Vec<HashSet<String>>,
    possessive: Option<Possessive>,
    punct: Option<PunctHead>,
    spell: Option<Spell>,
    mlm: Option<Arc<Mlm>>,  // the masked-LM check, when the folder has its graphs (mlm.rs)
    gap: Option<Arc<Gap>>,  // MC8's gap detector, when the folder has gap.f16.onnx and the MLM that fills the gaps (mc8.rs)
    participles: HashSet<String>,
    verb_bases: HashMap<String, HashSet<String>>,
    inflected: HashSet<String>,
    label2id: HashMap<String, usize>, // the $REPLACE_ labels, for the spelling layer's context (flag 4)
    foreign_memo: Mutex<LastAnswer<bool>>, // "foreign_text": the whole message's answer, kept for its sentences (spell.js foreignText)
    rules: Rules,   // The ten switches (rules_new.rs), all on
    cap1: bool,     // the text stage's CAP1: off for the Light folder (`is_light`)
    easy_wide: bool, // the easy model's wide gate (`wide_kind`): on for the folder whose config.json says so (Light's), else off
    after_stop: bool, // The sentence follows a stop in its text (case_rules' after_stop); the Checker sets it per sentence
    dialect: String, // The writer's spelling dialect (`set_ruleset`, from the rules' memory), for the text rule "spelling-dialect"
    sw: Sw,         // Rule toggles: every rule's effective value (`set_ruleset`); the defaults are today's behaviour
    stage_more: bool, // `stage_more()`
}

/// The Light folder (data/onnx/browser2-heads) is the one with neither a masked-LM graph (`mlm*.onnx`) nor a detector graph
/// (`detector*.onnx`), as the extension's grammar-engine.js decides. CAP1 fails the rule set before scoring on Light's kinds-dev (-0.18), so Light runs the
/// stage without it. A folder whose graphs are there but fail to load stays Standard and keeps CAP1; so does a folder that has them in `large/` only.
fn is_light(dir: &Path) -> bool {
    let has = |prefix: &str| std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let name = e.file_name().to_string_lossy().to_lowercase();
        name.starts_with(prefix) && name.ends_with(".onnx")
    });
    !has("mlm") && !has("detector")
}

/// easy_merge.verb_bases: word -> its base forms from the verb list, plus do, be and have, which it leaves out.
pub(crate) fn bases_of(lines: &[&str]) -> HashMap<String, HashSet<String>> {
    let mut out: HashMap<String, HashSet<String>> = HashMap::new();
    let mut add = |w: &str, b: &str| {
        out.entry(w.to_string()).or_default().insert(b.to_string());
    };
    for line in lines {
        let (pair, tags) = line.split_once(':').unwrap_or((line, ""));
        let (mut p, mut t) = (pair.split('_'), tags.split('_'));
        let (a, b, ta, tb) = (p.next().unwrap_or(""), p.next().unwrap_or(""), t.next().unwrap_or(""), t.next().unwrap_or(""));
        if ta == "VB" {
            add(a, a);
            add(b, a);
        }
        if tb == "VB" {
            add(b, b);
            add(a, b);
        }
    }
    for (base, forms) in [("do", "do does did doing done"), ("be", "be am is are was were been being"), ("have", "have has had having")] {
        for w in forms.split(' ') {
            add(w, base);
        }
    }
    out
}

/// Character positions of a byte range of `text`.
fn chars_at(text: &str, start: usize, end: usize) -> (usize, usize) {
    let a = text[..start].chars().count();
    (a, a + text[start..end].chars().count())
}

/// Contractions written without their apostrophe that are never real words (easy_merge.contraction_edits): span edits on words no
/// `taken` edit touches; capitals ("IM") and handles or links are left alone.
fn contraction_edits(text: &str, taken: &[Edit]) -> Vec<Edit> {
    let mut out = Vec::new();
    for m in WORD.find_iter(text).flatten() {
        let word = m.as_str();
        let low = word.to_lowercase();
        let negative = NEGATIVES.contains(&low.as_str()).then(|| format!("{}n't", &low[..low.len() - 2]));
        let Some(fix) = negative.or_else(|| CONTRACTIONS.iter().find(|(w, _)| *w == low).map(|(_, f)| f.to_string())) else { continue };
        let (start, end) = chars_at(text, m.start(), m.end());
        if (word.len() > 1 && word == word.to_uppercase()) || taken.iter().any(|e| start < e.end && e.start < end) {
            continue;
        }
        let replacement = if !fix.starts_with('I') && word.starts_with(|c: char| c.is_ascii_uppercase()) { upper_first(&fix) } else { fix };
        out.push(Edit { start, end, replacement });
    }
    out
}

/// The edits applied in order of their start (a later one starting inside an earlier one keeps only its replacement, as JS slice).
fn apply(text: &str, edits: &[Edit]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| e.start); // stable, as Array.prototype.sort
    let (mut out, mut at) = (String::new(), 0);
    for e in &sorted {
        out += &slice(&chars, at, e.start);
        out += &e.replacement;
        at = e.end;
    }
    out + &slice(&chars, at, chars.len())
}

fn quote_marks(t: &str) -> usize {
    t.chars().filter(|c| matches!(c, '"' | '\u{201C}' | '\u{201D}')).count()
}

/// As in easy_merge.drops_trailing_quote; grammar-engine.js dropsTrailingQuote: the quote guard's one exception. The edit alone
/// turns `src` into itself without a trailing quote run that follows whitespace after a . ? ! (`she says. "`). `says."` stays guarded.
fn drops_trailing_quote(src: &[char], e: &Edit) -> bool {
    let is_quote = |c: &char| matches!(c, '"' | '\'' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}');
    let quotes = src.iter().rev().take_while(|c| is_quote(c)).count();
    let before = &src[..src.len() - quotes];
    let gap = before.iter().rev().take_while(|&&c| crate::edits::py_space(c)).count();
    let cut = before.len() - gap; // the sentence minus the gap and the quotes
    if quotes == 0 || gap == 0 || !cut.checked_sub(1).is_some_and(|i| matches!(src[i], '.' | '!' | '?')) {
        return false;
    }
    let mut after: Vec<char> = src[..e.start].to_vec();
    after.extend(e.replacement.chars());
    after.extend_from_slice(&src[e.end..]);
    after == src[..cut]
}

fn ascii_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `new RegExp("\\b" + form + "\\b", "i").exec(text)` for an ASCII form that starts and ends with a word character: its byte range.
fn find_form(text: &str, form: &str) -> Option<(usize, usize)> {
    text.char_indices().map(|(i, _)| i).find(|&i| {
        text.get(i..i + form.len()).is_some_and(|s| s.eq_ignore_ascii_case(form))
            && !ascii_word(text[..i].chars().next_back())
            && !ascii_word(text[i + form.len()..].chars().next())
    }).map(|i| (i, i + form.len()))
}

/// easy_merge.unglue: an edit that deleted a comma, semicolon or colon along with the space after it ("combinations, may" ->
/// "combinationsmay", the 12B's slip) gets its space back.
fn unglue(src: &[char], e: Edit) -> Edit {
    let old = slice(src, e.start, e.end);
    let bare = crate::edits::collapse_spaces(&old.chars().map(|c| if ",;:".contains(c) { ' ' } else { c }).collect::<String>());
    let new = crate::edits::collapse_spaces(&e.replacement);
    let words = |s: &str| s.split(' ').filter(|w| !w.is_empty()).count();
    if words(&bare) > words(&new) && bare.replace(' ', "") == new.replace(' ', "") {
        let lead = if old.chars().next().is_some_and(crate::edits::py_space) { " " } else { "" };
        return Edit { replacement: format!("{lead}{bare}"), ..e };
    }
    e
}

/// The head's member, capitalized when the edit's replacement starts with a capital ("Were" and "WERE" give "Were"; "were" gives the member as is).
fn case_member(neu: &str, member: &str) -> String {
    if neu.starts_with(char::is_uppercase) { upper_first(member) } else { member.to_string() }
}

/// The sound-alike head's say on an edit that covers one of its candidates (p 0.5+): its member instead of the edit's choice when
/// the edit replaces just that word, or its contraction in place of an expansion the edit wrote ("it is" -> "it's").
///
/// `agree_case` (`threshold` is Some: the sound-alike head's per-set thresholds): a capitalization-only edit ("were" -> "Were") is
/// no vote that the word is wrong; the head's member replaces it only above the head's own set threshold, not at 0.5 ("were you able"
/// stays, not "where you able").
#[cfg(test)]
fn agree(src: &[char], e: Edit, cands: &[SoundCandidate], threshold: Option<&dyn Fn(usize) -> f64>) -> Edit {
    agree_tagged(src, e, cands, threshold).0
}

/// `agree`, and whether the head's repair was made (the edit is then the soundalike rule's: provenance.rs).
fn agree_tagged(src: &[char], e: Edit, cands: &[SoundCandidate], threshold: Option<&dyn Fn(usize) -> f64>) -> (Edit, bool) {
    for c in cands {
        if !(e.start <= c.start && c.end <= e.end) || c.p < 0.5 {
            continue;
        }
        let (neu, member, old_word) = (&e.replacement, &c.replacement, slice(src, c.start, c.end));
        // A deletion of a contraction with its space (Thorough's " you're") is a vote too; not a repeated
        // word's, and not a deleted "to" (a word the writer didn't need, not a "too")
        let wordy = |ch: &&char| ch.is_alphanumeric() || **ch == '_' || **ch == '\'' || **ch == '’';
        let before: String = src[..c.start].iter().rev().skip_while(|ch| !wordy(ch)).take_while(wordy).collect::<Vec<_>>().into_iter().rev().collect();
        let after: String = src[c.end..].iter().skip_while(|ch| !wordy(ch)).take_while(wordy).collect();
        let repeated = [before, after].iter().any(|w| w.to_lowercase() == old_word.to_lowercase());
        if neu.is_empty() && slice(src, e.start, e.end).trim() == old_word && old_word.contains(['\'', '’']) && !repeated {
            return (Edit { start: c.start, end: c.end, replacement: member.clone() }, true);
        }
        if slice(src, e.start, e.end) == old_word {
            if let Some(threshold) = threshold.filter(|_| neu.to_lowercase() == old_word.to_lowercase()) {
                if c.p < threshold(c.set) {
                    return (e, false);
                }
                return (Edit { replacement: case_member(neu, member), ..e }, true);
            }
            return (Edit { replacement: member.clone(), ..e }, true);
        }
        let forms = EXPANSIONS.iter().find(|(m, _)| *m == member.to_lowercase()).map_or(&[][..], |(_, f)| f);
        for form in forms {
            if let Some((a, b)) = find_form(neu, form) {
                if !neu.to_lowercase().split(js_space).any(|w| w == old_word.to_lowercase()) {
                    let cased = if neu[a..].starts_with(|c: char| c.is_ascii_uppercase()) { upper_first(member) } else { member.clone() };
                    return (Edit { replacement: format!("{}{cased}{}", &neu[..a], &neu[b..]), ..e }, true);
                }
            }
        }
    }
    (e, false)
}

/// easy_merge.merge's `free`: no kept edit overlaps it or starts where it does.
fn free(kept: &[Edit], e: &Edit) -> bool {
    !kept.iter().any(|k| (e.start < k.end && k.start < e.end) || e.start == k.start)
}

/// tokenized(): text in the benchmarks' tokenized form (every mark, and at least two, after a space) keeps its spaces before marks.
fn tokenized(src: &str) -> bool {
    let marks: Vec<bool> = MARK.captures_iter(src).flatten().map(|m| m.get(2).is_some_and(|g| !g.as_str().is_empty())).collect();
    marks.len() >= 2 && marks.iter().all(|&spaced| spaced)
}

/// The last run of Python's [\w'] (Unicode, as there) in the text before an edit ("" if none; easy_merge.merge's `before`).
fn last_word(text: &str) -> String {
    LAST_WORD.find_iter(text).flatten().last().map_or("", |m| m.as_str()).to_string()
}

/// The answer for the last key asked (one message, many sentences: the answer is kept until another message is asked).
#[derive(Default)]
struct LastAnswer<T> {
    last: Option<(String, T)>,
}

impl<T: Clone> LastAnswer<T> {
    fn get(&mut self, key: &str, ask: impl FnOnce() -> T) -> T {
        if let Some((k, v)) = &self.last {
            if k == key {
                return v.clone();
            }
        }
        let v = ask();
        self.last = Some((key.to_string(), v.clone()));
        v
    }
}

fn is_lower_ascii(w: &str) -> bool {
    w.chars().any(|c| c.is_ascii_lowercase()) && !w.chars().any(|c| c.is_ascii_uppercase())
}

/// easy_merge.capital_after_new_stop: a sentence end an edit put in ("twice. he") gets its capital.
/// Whether a text otherwise uses capitals: it starts with one, or has a capital "I" (easy_merge.tidy_caps).
fn tidy_caps(text: &str) -> bool {
    text.trim_start_matches(|c: char| "\"'“‘([*-_ \t\n".contains(c)).starts_with(char::is_uppercase) || CAP_I.is_match(text).unwrap_or(false)
}

/// easy_merge.case_rules' flag 9 (rule "capitals"): in text with capitals, a lone lowercase i (and i'm, i've, i'll, i'd) and a
/// lowercase dictionary word after . ? ! get capitals: inside the sentence, and at its start when a stop comes before it (`after_stop`). A
/// text's first word is left, and so are words after an abbreviation ("e.g. this", "U.S. dollar", "A. Smith", "collab. and").
fn capitals(out: &str, after_stop: bool, tidy: bool, known: &dyn Fn(&str) -> bool, chat: &dyn Fn(&str) -> bool) -> String {
    let fixed = LONE_I.replace_all(out, |m: &Captures<'_, str>| {
        let next = out[m.get(0).unwrap().end()..].trim_start(); // "Supernatural i Fringe"
        if next.starts_with(|c: char| c.is_ascii_uppercase()) && out[m.get(0).unwrap().end()..].starts_with(char::is_whitespace) { "i" } else { "I" }
    });
    if !tidy {
        return fixed.into_owned();
    }
    START.replace_all(&fixed, |m: &Captures<'_, str>| {
        let pre = m.get(1).map_or("", |g| g.as_str());
        let before = m.get(2).map_or("", |g| g.as_str());
        let (quote, word) = (m.get(3).map_or("", |g| g.as_str()), &m[4]);
        let abbreviation = !before.is_empty() && (NOT_ENDS.contains(&before.to_lowercase().as_str()) || before.contains('.') || before.chars().count() == 1
            || (before.chars().all(|c| c.is_ascii_lowercase()) && !chat(before) && !known(before)));
        if (pre.is_empty() && !after_stop) || (!pre.is_empty() && before.is_empty()) || abbreviation || NOT_ENDS.contains(&word) || chat(word) || !known(word) {
            m[0].to_string()
        } else {
            format!("{pre}{quote}{}", upper_first(word))
        }
    }).into_owned()
}

fn capital_after_new_stop(src: &str, out: &str) -> String {
    NEW_STOP.replace_all(out, |c: &Captures<'_, str>| {
        let (word, mark, next) = (&c[1], &c[2], &c[3]);
        if NOT_ENDS.contains(&word.to_lowercase().trim_end_matches('.')) || src.contains(&format!("{word}{mark} {next}")) {
            c[0].to_string()
        } else {
            format!("{word}{mark} {}", upper_first(next))
        }
    }).into_owned()
}

/// easy_merge.lone_stop (EK1, SPLIT_STOPS on by default; grammar-engine.js loneStop): the edit only adds a . ! ? to a word (or turns
/// the comma after it into one) and a capital word follows: "problem I" -> "problem. I". Not an abbreviation ("Mr"), an initial or a
/// small number ("10. Apples"), and not at the end of the text. ponytail: digits are ASCII only; Python's isdigit also takes superscripts.
fn lone_stop(old: &str, neu: &str, before: &str, after: &str) -> bool {
    let Some(stem) = neu.strip_suffix(|c: char| matches!(c, '.' | '!' | '?')) else {
        return false;
    };
    if stem != old.trim_end_matches(',') {
        return false;
    }
    let word = (if stem.is_empty() { before } else { stem }).to_lowercase();
    let mut rest = after.chars();
    let split = matches!((rest.next(), rest.next()), (Some(s), Some(c)) if crate::edits::py_space(s) && c.is_ascii_uppercase()); // Python's \s, not JS's
    split && word.chars().count() > 1 && !NOT_ENDS.contains(&word.as_str()) && !word.chars().all(|c| c.is_ascii_digit())
}

/// grammar-engine.js noNewEnd (spelling.json's final_stop): a sentence that ends without a mark (after trailing emoji,
/// quotes, brackets) gets no . ? ! at its end from any edit; a wrong end mark and stops between sentences are kept. After a stop (`after_stop`: the
/// writer ends the sentence before with one), a sentence that reads as one (not a label or list item) and closes on please or thanks gets a full
/// stop (g10).
pub fn no_new_end(src: &str, out: &str, after_stop: bool) -> String {
    let tail = |t: &str| TAIL.find(t).ok().flatten().map_or(t.len(), |m| m.start());
    if after_stop && crate::rules_new::reads_as_sentence(src) {
        let out = no_new_end(src, out, false);
        let t = tail(&out);
        return if CLOSER.is_match(&out[..t]).unwrap_or(false) { format!("{}.{}", &out[..t], &out[t..]) } else { out };
    }
    if !WORD_END.is_match(&src[..tail(src)]).unwrap_or(false) {
        return out.to_string();
    }
    let t = tail(out);
    format!("{}{}", NEW_END.replace(&out[..t], ""), &out[t..])
}

/// grammar-engine.js voiceHeld: a one-word verb-form change (the words share a base in `bases`) inside quotation marks or in a
/// sentence with dialect markers.
fn voice_held(bases: &HashMap<String, HashSet<String>>, sentence: &str, e: &Edit) -> bool {
    let src: Vec<char> = sentence.chars().collect();
    let lower_words = |t: &str| t.to_lowercase().split(js_space).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let (o, n) = (lower_words(&slice(&src, e.start, e.end)), lower_words(&e.replacement));
    if o.len() != 1 || n.len() != 1 || o[0] == n[0] {
        return false;
    }
    let (Some(a), Some(b)) = (bases.get(&o[0]), bases.get(&n[0])) else { return false };
    if !a.iter().any(|x| b.contains(x)) {
        return false;
    }
    let before = slice(&src, 0, e.start);
    let quoted = before.matches('"').count() % 2 == 1 || before.rfind('\u{201C}') > before.rfind('\u{201D}'); // None < Some: JS's -1
    quoted || DIALECT.is_match(&sentence.to_ascii_lowercase()).unwrap_or(false)
}

/// A sentence of a text with no capitals as the taggers read it: a capital first, "I", a full stop. A tagger makes one edit a word at a time, and spent it on the
/// capital ("its raining" -> "Its raining"). Every character keeps its place.
fn dressed(sentence: &str) -> String {
    static I: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?<![\w'’@#/.-])i(?![\w@#/.-])").unwrap());
    let text = crate::heads::upper_first(&I.replace_all(sentence, "I"));
    if text.ends_with(char::is_alphanumeric) { text + "." } else { text }
}

/// The edits a `dressed` sentence got, on the writer's own `len` characters: in small letters, none on the added full stop.
fn undressed(len: usize, edits: Vec<Edit>) -> Vec<Edit> {
    edits.into_iter().filter(|e| e.start < len).map(|e| {
        let new = e.replacement.to_lowercase();
        let cut = e.end > len;
        Edit { start: e.start, end: e.end.min(len), replacement: if cut { new.trim_end_matches(['.', '!', '?']).to_string() } else { new } }
    }).collect()
}

/// "he is lisening" -> "he listening" took a word the sentence needs: after a pronoun, only the -ing word changes.
fn keeps_be(src: &[char], e: Edit) -> Edit {
    let old = slice(src, e.start, e.end);
    let before = slice(src, 0, e.start).to_lowercase();
    match old.split_once(' ') {
        Some((be, word)) if ["am", "is", "are", "was", "were"].contains(&be) && !word.contains(' ') && !e.replacement.contains(' ') && e.replacement.ends_with("ing")
            && before.split_ascii_whitespace().last().is_some_and(|w| ["i", "he", "she", "it", "we", "you", "they"].contains(&w)) => Edit { start: e.start + be.len() + 1, ..e },
        _ => e,
    }
}

/// The text with each flag's mark at its offset; a new sentence after a full stop or question mark starts with a capital.
fn with_flags(text: &str, flags: &[crate::runons::Flag]) -> String {
    let mut sorted = flags.to_vec();
    sorted.sort_by_key(|f| std::cmp::Reverse(f.at)); // stable, as Array.prototype.sort
    let mut out = text.to_string();
    for f in sorted {
        let chars: Vec<char> = out.chars().collect();
        let mut rest = slice(&chars, f.at, chars.len());
        if f.mark != "," {
            rest = LOWER_AFTER_SPACE.replace(&rest, |c: &Captures<'_, str>| format!("{}{}", &c[1], c[2].to_uppercase())).into_owned();
        }
        out = format!("{}{}{rest}", slice(&chars, 0, f.at), f.mark);
    }
    out
}

/// keep_rerank reads (grammar-engine.js `keep`): the $KEEP probability at the word starting at `start` in each candidate sentence,
/// the main tagger reading the ones not read yet in one batch; `asked` remembers them, for the second spelling pass.
fn keep_reads(tagger: &Mutex<Tagger>, split: &WordSplit, asked: &mut HashMap<(String, usize), f64>, sentences: &[String], start: usize) -> Result<Vec<f64>, String> {
    Ok(keep_batch(tagger, split, asked, &[(sentences.to_vec(), start)], None)?.remove(0))
}

/// `keep_reads` for several words at once (grammar-engine.js `keep.batch`): the sentences not read yet, of all the asks, go to the tagger in
/// ONE batch (a sentence is read once, however many asks hold it); no tagger call when everything was read before.
fn keep_batch(tagger: &Mutex<Tagger>, split: &WordSplit, asked: &mut HashMap<(String, usize), f64>, asks: &[(Vec<String>, usize)], own: Option<&str>) -> Result<Vec<Vec<f64>>, String> {
    let mut todo: Vec<(&String, usize)> = Vec::new();
    for (sentences, start) in asks {
        for s in sentences {
            if !asked.contains_key(&(s.clone(), *start)) && !todo.contains(&(s, *start)) {
                todo.push((s, *start));
            }
        }
    }
    if !todo.is_empty() {
        let words: Vec<Vec<crate::heads::Word>> = todo.iter().map(|(s, _)| {
            // a sentence left open is read with its full stop: the one the tagger wants there would count against the last word ("i lost my wallet")
            if own.is_some() && s.ends_with(char::is_alphanumeric) { split.words(&format!("{s}.")) } else { split.words(s) }
        }).collect();
        let lists: Vec<Vec<String>> = words.iter().map(|w| std::iter::once("$START".to_string()).chain(w.iter().map(|x| x.0.clone())).collect()).collect();
        let mut tagger = lock(tagger); // one read and its answers, with nobody's pass between
        let got = tagger.labels_of(&lists)?;
        for (n, (s, start)) in todo.iter().enumerate() {
            let at = words[n].iter().position(|w| w.1 <= *start && *start < w.2);
            let labels = at.and_then(|i| got[n].get(i)).and_then(|t| t.as_ref());
            // `own`, the writer's sentence: a word that only wants its capital is the right word there ("gmail") and where it opens a sentence ("hello there!")
            let capital = own.is_some_and(|own| own == *s) || own.is_some() && crate::spell::opens_sentence(&s.chars().take(*start).collect::<Vec<char>>());
            let p: f64 = labels.map_or(0.0, |t| t.iter().filter(|(id, _)| *id == tagger.keep_id() || capital && Some(*id) == tagger.capital_id()).map(|x| x.1).sum());
            asked.insert(((*s).clone(), *start), p);
        }
    }
    Ok(asks.iter().map(|(sentences, start)| sentences.iter().map(|s| asked[&(s.clone(), *start)]).collect()).collect())
}

/// What makes two loads the same model: the folder (canonical), the size and mtime of each model file in it, the thread count and
/// which model of the folder (`what`). A file replaced in place changes its mtime or size, so the next load makes a new one.
#[derive(PartialEq, Eq, Hash, Clone)]
struct Key {
    dir: PathBuf,
    files: Vec<(String, u64, Option<std::time::SystemTime>)>,
    threads: usize,
    what: &'static str,
    /// The graphics card (DXGI index) the sessions run on, None for the processor (tagger::gpu).
    gpu: Option<u32>,
}

impl Key {
    fn of(dir: &Path, threads: usize, what: &'static str) -> Key {
        Key::on(dir, threads, what, crate::tagger::gpu())
    }

    fn on(dir: &Path, threads: usize, what: &'static str, gpu: Option<u32>) -> Key {
        let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| ["onnx", "json", "txt", "data"].iter().any(|k| x.eq_ignore_ascii_case(k))))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                m.is_file().then(|| (e.file_name().to_string_lossy().into_owned(), m.len(), m.modified().ok()))
            })
            .collect();
        files.sort();
        Key { dir: dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()), files, threads, what, gpu }
    }
}

type Shared<T> = LazyLock<Mutex<HashMap<Key, Weak<T>>>>;
static MLMS: Shared<Mlm> = LazyLock::new(Default::default);
static GAPS: Shared<Gap> = LazyLock::new(Default::default);
/// The sentence model and the easy model: one session each per folder and thread count. A Grammar locks it for a whole read and its use.
static TAGGERS: Shared<Mutex<Tagger>> = LazyLock::new(Default::default);
/// The easy model's own map: a map is locked while it loads, and the two load side by side.
static EASY: Shared<Mutex<Tagger>> = LazyLock::new(Default::default);

/// A lock that a panic in an earlier holder doesn't poison for good (a request's panic is caught; the tagger's caches are plain data).
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The model of `key`, loaded once per process while some Grammar holds it (the desktop loads up to four Grammars on one folder; the
/// graphs and sessions are most of their memory). Ok(None) from `load` is a layer that is off and is not kept.
fn share<T>(cache: &Shared<T>, key: Key, load: impl FnOnce() -> Result<Option<T>, String>) -> Result<Option<Arc<T>>, String> {
    let mut map = lock(cache); // held through the load: a second Grammar starting at once waits and shares
    if let Some(have) = map.get(&key).and_then(Weak::upgrade) {
        return Ok(Some(have));
    }
    map.retain(|_, w| w.strong_count() > 0);
    let Some(loaded) = load()? else { return Ok(None) };
    let have = Arc::new(loaded);
    map.insert(key, Arc::downgrade(&have));
    Ok(Some(have))
}

/// `share` for the text stage's graphs: an error turns the layer off, logged.
fn shared<T>(cache: &Shared<T>, key: Key, what: &str, load: impl FnOnce() -> Result<Option<T>, String>) -> Option<Arc<T>> {
    share(cache, key, load).unwrap_or_else(|e| {
        eprintln!("the text stage's {what} is off: {e}");
        None
    })
}

fn shared_tagger(cache: &Shared<Mutex<Tagger>>, key: Key, load: impl FnOnce() -> Result<Tagger, String>) -> Result<Arc<Mutex<Tagger>>, String> {
    Ok(share(cache, key, || load().map(|t| Some(Mutex::new(t))))?.expect("a loaded tagger"))
}

impl Grammar {
    /// `model_dir` is laid out like the extension's models/grammar: config.json, tokenizer.json, verb-form-vocab.txt and model.onnx
    /// are needed; head-soundalike.json, head-possessive.json (with spelling.json), head-punct.json, spelling.json and easy.onnx turn
    /// their layers on. A missing optional file leaves its layer off, as in the JS; one that is there but fails to load is an error
    /// (the JS turns that layer off silently, which hid a failing easy.onnx here once), except the text stage's graphs (mlm, detector, gap): those turn off, logged. `threads`: ONNX Runtime's intra-op threads
    /// per model.
    ///
    /// `model_dir` can also be another large model's folder inside a grammar folder: thorough mode then uses that one instead of `large/`.
    /// Thorough mode needs `large/model.onnx` (the main model's name, as the extension's models/grammar-large) or, failing that,
    /// `large/model.int8-heads.onnx` (data/onnx/large-g22's int8 name); model.onnx wins when both are there. Like the JS's
    /// `loadLarge` it is read on the first thorough call, not here: a broken one fails only thorough calls.
    pub fn load(model_dir: &Path, threads: usize) -> Result<Grammar, String> {
        Grammar::load_for(model_dir, threads, Tier::Desktop)
    }

    /// `load` for a tier: spelling.json's SP set (`sp` for the desktop, `sp_browser` for the extension's tier) is the one the spelling
    /// layer and the model-edit filter use; a folder without these keys has both off.
    pub fn load_for(model_dir: &Path, threads: usize, tier: Tier) -> Result<Grammar, String> {
        Grammar::load_with(model_dir, threads, tier, true)
    }

    /// `load` without the text stage's graphs (MLM, detector, gap: about 1 GB), for a caller that only asks the sentence stage, such as
    /// the rewrite thread's error count. `text_stage_with` on it changes nothing.
    pub fn load_sentence_only(model_dir: &Path, threads: usize) -> Result<Grammar, String> {
        Grammar::load_with(model_dir, threads, Tier::Desktop, false)
    }

    /// The switches of the rules in rules_new.rs (all on by default; tests and scoring turn them off one at a time).
    pub fn set_rules(&mut self, rules: Rules) {
        self.rules = rules;
    }

    /// Rule toggles: the rules' effective values for the checks that follow (the Checker and the desktop's routes set them at the start of
    /// each check). Those rules' switches follow their rule ids, and the spelling layer's flags are the data's AND the rule's.
    pub fn set_ruleset(&mut self, rules: &RuleSet) {
        let sw = rules.sw();
        self.sw = sw;
        self.rules = Rules::of(&sw);
        self.dialect = rules.memory().dialect().to_string();
        if let Some(spell) = self.spell.as_mut() {
            spell.set_switches(sw);
        }
    }

    /// Whether the next sentence checked follows a stop in its text (only the rule "capitals" reads it; callers that don't know leave it false).
    pub fn set_after_stop(&mut self, after: bool) {
        self.after_stop = after;
    }

    /// The rules' effective values as last set.
    pub fn sw(&self) -> Sw {
        self.sw
    }

    /// Whether `other` reads with the same tagger session as this one (Grammars on one unchanged folder and thread count share it).
    pub fn shares_tagger(&self, other: &Grammar) -> bool {
        Arc::ptr_eq(&self.tagger, &other.tagger)
    }

    /// CAP1 on or off in the text stage (by default: off for the Light folder only).
    pub fn set_cap1(&mut self, on: bool) {
        self.cap1 = on;
    }

    /// The easy model's wide gate on or off (a folder's own config.json decides by default; scoring and tests override it).
    pub fn set_easy_wide(&mut self, on: bool) {
        self.easy_wide = on;
    }

    /// Whether the text stage's graphs are loaded.
    pub fn has_stage(&self) -> bool {
        self.mlm.is_some()
    }

    fn load_with(model_dir: &Path, threads: usize, tier: Tier, stage: bool) -> Result<Grammar, String> {
        std::thread::spawn(rules_new::warm); // beside the model's own loading
        // A large model's own folder inside a grammar folder (DeBERTa-large): the rest is the grammar folder's.
        let (model_dir, large_dir) = match model_dir.parent() {
            Some(up) if up.join("verb-form-vocab.txt").exists() && !model_dir.join("verb-form-vocab.txt").exists() => (up, model_dir.to_path_buf()),
            _ => (model_dir, model_dir.join("large")),
        };
        let rules: Value = serde_json::from_str(RULES).map_err(|e| format!("tokenizer-rules.json: {e}"))?;
        let verbs_path = model_dir.join("verb-form-vocab.txt");
        let (easy_path, spelling) = (model_dir.join("easy.onnx"), model_dir.join("spelling.json"));
        // Side by side: each is a second or more of reading and optimizing on one core, and the writer waits for the slowest instead of the sum.
        // The stage's graphs are optional, and a half-copied or corrupt set turns them off (logged) instead of failing the whole
        // load: the sentence stage and CAP1 go on working, as the JS falls back to CAP1 alone.
        let stage = stage && spelling.exists();
        let (tagger, easy, spell, mlm, gap) = std::thread::scope(|s| {
            let easy = s.spawn(|| match easy_path.exists() {
                true => shared_tagger(&EASY, Key::of(model_dir, threads, "easy.onnx"), || Tagger::with_rules(model_dir, &easy_path, &verbs_path, &rules, 128, threads)).map(Some),
                false => Ok(None),
            });
            let spell = s.spawn(|| match spelling.exists() {
                true => Spell::try_load_for(&read_json(&spelling)?, tier).map(Some).map_err(|e| format!("{}: {e}", spelling.display())),
                false => Ok(None),
            });
            let mlm = s.spawn(|| if stage { shared(&MLMS, Key::of(model_dir, threads, "mlm"), "masked-LM check", || Mlm::load(model_dir, threads)) } else { None });
            let gap = s.spawn(|| if stage { shared(&GAPS, Key::of(model_dir, threads, "gap"), "gap detector", || Gap::load(model_dir, threads)) } else { None });
            let tagger = shared_tagger(&TAGGERS, Key::of(model_dir, threads, "model.onnx"), || Tagger::with_rules(model_dir, &model_dir.join("model.onnx"), &verbs_path, &rules, 80, threads));
            let died = "a model's loading stopped";
            (tagger, easy.join().map_err(|_| died.to_string()), spell.join().map_err(|_| died.to_string()), mlm.join().unwrap_or(None), gap.join().unwrap_or(None))
        });
        let (tagger, easy, spell) = (tagger?, easy??, spell??);
        let gap = gap.filter(|_| mlm.is_some());
        let large_path = ["model.onnx", "model.int8-heads.onnx"].iter().map(|f| large_dir.join(f)).find(|p| p.exists());
        let verbs = std::fs::read_to_string(&verbs_path).map_err(|e| format!("{}: {e}", verbs_path.display()))?;
        let lines: Vec<&str> = verbs.split(js_space).filter(|l| !l.is_empty()).collect();
        let participles = lines.iter().filter(|l| l.ends_with(":VBD_VBN")).map(|l| l.split(':').next().unwrap_or("").to_string()).collect();
        let inflected = lines.iter().filter(|l| l.contains(":VB_")).filter_map(|l| l.split(':').next()?.split('_').nth(1).map(String::from)).collect();
        let heads = Heads::try_load(model_dir)?;
        let config = read_json(&model_dir.join("config.json"))?;
        let spell = spell.map(|mut s| { s.reread_known = easy_wide_of(&config); s });
        let label2id = config["label2id"].as_object().map_or(HashMap::new(), |o| {
            o.iter().filter(|(k, _)| k.starts_with("$REPLACE_")).filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as usize))).collect()
        });
        // easy_merge.head_sets: each set's members as text ("it 's")
        let head_sets: Vec<HashSet<String>> = heads.sound.as_ref().map_or(Vec::new(), |s| s.sets.iter().map(|set| set.iter().map(|&i| s.members[i].join(" ")).collect()).collect());
        let cap1 = !is_light(model_dir);
        Ok(Grammar {
            split: WordSplit::try_load(&rules)?,
            tagger,
            large: None,
            large_path,
            model_dir: model_dir.to_path_buf(),
            threads,
            easy,
            sound: heads.sound,
            head_sets,
            possessive: if spell.is_some() { heads.possessive } else { None },
            punct: heads.punct,
            spell,
            mlm,
            gap,
            participles,
            verb_bases: bases_of(&lines),
            inflected,
            label2id,
            foreign_memo: Mutex::new(LastAnswer::default()),
            rules: Rules::default(),
            cap1,
            easy_wide: easy_wide_of(&config),
            after_stop: false,
            dialect: "us".into(),
            sw: Sw::default(),
            stage_more: false,
        })
    }

    /// easy_merge.weak_kind: an apostrophe added or removed, a verb's number changed, or a swap inside one of the head's sets.
    fn weak_kind(&self, o: &str, n: &str) -> bool {
        let in_set = |s: &HashSet<String>| s.contains(o) && s.contains(n) && o != n;
        if o == n || o.contains(' ') || n.contains(' ') {
            return self.head_sets.iter().any(in_set);
        }
        if o.replace('\'', "") == n.replace('\'', "") {
            return true;
        }
        let pair = |x: &str, y: &str| (o == x && n == y) || (o == y && n == x);
        if let (Some(a), Some(b)) = (self.verb_bases.get(o), self.verb_bases.get(n)) {
            if a.iter().any(|x| b.contains(x)) && (o.ends_with('s') != n.ends_with('s') || pair("was", "were") || pair("is", "are")) {
                return true;
            }
        }
        self.head_sets.iter().any(in_set)
    }

    /// easy_merge.easy_kind with WEAK_KINDS on: the edits the easy model may add. `before`: the word before the edit; `after`: the rest of the sentence.
    fn easy_kind(&self, old: &str, neu: &str, before: &str, after: &str) -> bool {
        let plain = |t: &str| t.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || *c == '\'' || *c == ' ').collect::<String>().trim_matches(' ').to_string();
        let (o, n, before) = (plain(old), plain(neu), before.to_lowercase());
        let has = |re: &Regex, s: &str| re.is_match(s).unwrap_or(false);
        SOUND.iter().any(|g| g.contains(&o.as_str()) && g.contains(&n.as_str()) && o != n)
            || (o == "of" && n == "have" && MODALS.contains(&before.as_str()))
            || (PERFECT.contains(&before.as_str()) && self.participles.contains(&format!("{o}_{n}")))
            || self.weak_kind(&o, &n)
            || (self.easy_wide && wide_kind(old, neu, |w| self.spell.as_ref().is_some_and(|s| s.known(w))))
            || (self.sw.split_stops && lone_stop(old, neu, &before, after))
            || (has(&NEW_SENTENCE, neu) && !has(&NEW_SENTENCE, old))
    }

    /// easy_merge.spacing(): a missing space after a stop, question mark or comma between two ordinary words ("draft.Can",
    /// "neutral,ground"), never in numbers, addresses, file names, code or abbreviations. Needs the dictionary.
    fn spacing(spell: &Spell, text: &str) -> String {
        CHUNK.replace_all(&COMMA_LATE.replace_all(text, ", "), |chunk: &Captures<'_, str>| {
            let chunk = &chunk[0];
            if NOT_PROSE.is_match(&chunk.to_ascii_lowercase()).unwrap_or(false) {
                return chunk.to_string();
            }
            GLUED.replace_all(chunk, |c: &Captures<'_, str>| {
                let (left, mark, right) = (&c[1], &c[2], &c[3]);
                let capital = right.starts_with(|c: char| c.is_ascii_uppercase()) && is_lower_ascii(&right[1..]);
                if is_lower_ascii(if mark == "," { &left[1..] } else { left }) && spell.known(&left.to_lowercase()) && (right == "I" || (spell.known(&right.to_lowercase()) && (mark == "," || capital))) {
                    format!("{left}{mark} ")
                } else {
                    c[0].to_string()
                }
            }).into_owned()
        }).into_owned()
    }

    /// easy_merge.merge's clean-ups on the merged text.
    /// `trace`: each step says which rule changed the text (provenance.rs), as in easy_merge.merge.
    fn tidy(&self, src: &str, out: &str, trace: &mut Trace) -> String {
        let mut out = out.split(js_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        trace.step(&out, None);
        if !tokenized(src) {
            out = SPACE_BEFORE_MARK.replace_all(&out, "$1").into_owned();
            if !src.contains(" - ") {
                out = NUMBER_HYPHEN.replace_all(&out, |c: &Captures<'_, str>| format!("{}-{}{}", &c[1], &c[2], if c.get(3).is_some() { "-" } else { "" })).into_owned();
            }
            trace.step(&out, None);
            if let (Some(spell), true) = (&self.spell, self.sw.spacing) {
                out = Grammar::spacing(spell, &out);
                trace.step(&out, Some("spacing"));
            }
        }
        if !src.contains("..") {
            out = DOUBLE_STOP.replace_all(&out, ".").into_owned(); // a stop from two edits at the same place
        }
        let out = capital_after_new_stop(src, &out);
        trace.step(&out, None);
        out
    }

    /// The thorough model, read now if not yet (loadLarge); a failed read is an error on this call and tried again on the next.
    fn large(&mut self) -> Result<&mut Tagger, String> {
        let large = match self.large.take() {
            Some(t) => t,
            None => {
                let path = self.large_path.as_ref().ok_or("no large model")?;
                let rules: Value = serde_json::from_str(RULES).map_err(|e| format!("tokenizer-rules.json: {e}"))?;
                let verbs = self.model_dir.join("verb-form-vocab.txt");
                let mut large = Tagger::with_rules(&self.model_dir, path, &verbs, &rules, 80, self.threads).map_err(|e| format!("the thorough model: {e}"))?;
                // Its labels are Standard's, so its own config.json is read only for how sure it must be (DeBERTa-large's; Thorough's says nothing).
                large.min_error_prob = path.parent().and_then(|d| read_json(&d.join("config.json")).ok()).and_then(|c| c["min_error_prob"].as_f64());
                large
            }
        };
        Ok(self.large.insert(large))
    }

    /// Reads the thorough model now, or why it can't (none, or a broken one).
    pub fn load_large(&mut self) -> Result<(), String> {
        if self.large_path.is_none() {
            return Err(NO_LARGE.into());
        }
        self.large().map(|_| ())
    }

    /// grammar-engine.js correct(). `doc`: the document's repeated words in this sentence, (word, ever capitalized).
    /// A blank sentence comes back as it is, with no model call. `thorough`: the large model makes the tagger's edits, its
    /// voice-held ones go to `optional`; an error when the folder has no large model.
    pub fn correct(&mut self, sentence: &str, thorough: bool, doc: &[(String, bool)]) -> Result<Reply, String> {
        self.correct_with(sentence, thorough, doc, true)
    }

    /// The masked-LM check (mlm.rs) on `merged`, the writer's `original` after the sentence stage, with its reads; Ok(None) when the
    /// folder has no MLM graphs or no spelling.json. The main tagger gives the keep probabilities (`keep`).
    pub fn mlm_run(&mut self, original: &str, merged: &str) -> Result<Option<crate::mlm::Run>, String> {
        let (Some(mlm), Some(spell)) = (self.mlm.as_ref(), self.spell.as_ref()) else { return Ok(None) };
        let (tagger, split) = (&*self.tagger, &self.split);
        let mut asked = HashMap::new();
        let mut keep = |text: &str, start: usize| keep_reads(tagger, split, &mut asked, &[text.to_string()], start).map(|p| p[0]);
        mlm.run_on(spell, original, merged, &mut keep).map(Some)
    }

    /// MC8 (mc8.rs) on `text`, the text the MLM and CAP1 made; Ok(None) when the folder has no gap graph (or no MLM to fill the gaps).
    pub fn mc8_run(&self, text: &str) -> Result<Option<GapRun>, String> {
        let (Some(gap), Some(mlm)) = (self.gap.as_ref(), self.mlm.as_ref()) else { return Ok(None) };
        gap.run_on(mlm, text, self.sw).map(Some)
    }

    /// The whole-message text stage (text_stage.rs) on `merged`, the writer's `original` with the sentence stage's edits applied: the
    /// MLM check when the folder has it, then CAP1, then MC8 when the folder has the gap detector; a failing MLM or MC8 leaves the other
    /// layers and its error comes back beside the text. Without
    /// spelling.json the stage has no dictionary and `merged` comes back.
    pub fn text_stage(&mut self, original: &str, merged: &str) -> (String, Option<String>) {
        self.text_stage_with(original, merged, true)
    }

    /// `text_stage`; `mc8` false leaves the gap detector out (Thorough and the 12B: nitpicky_eval/consolidate.py stacks MC8 on Standard only).
    pub fn text_stage_with(&mut self, original: &str, merged: &str, mc8: bool) -> (String, Option<String>) {
        let (out, failed, _) = self.text_stage_traced(original, merged, mc8);
        (out, failed)
    }

    /// Whether the last text stage stopped with paragraphs unread (a long text is read a slice a call): the same call again reads on.
    pub fn stage_more(&self) -> bool {
        self.stage_more
    }

    /// `text_stage_with`, and which rule made each change from `merged` to the text (provenance.rs; the owners in `merged`'s characters).
    pub fn text_stage_traced(&mut self, original: &str, merged: &str, mc8: bool) -> (String, Option<String>, Vec<Owner>) {
        self.stage_more = false;
        let Some(spell) = self.spell.as_ref() else { return (merged.to_string(), None, Vec::new()) };
        let (known, chat) = (|w: &str| spell.known(w), |w: &str| spell.is_chat(w));
        let mlm = self.mlm.as_ref();
        let (gap, gap_on) = (self.gap.as_ref(), mc8 && self.sw.missing_words && self.gap.is_some() && mlm.is_some()); // rule "missing-words": MC8 too
        let sw = self.sw;
        let (tagger, split) = (&*self.tagger, &self.split);
        let more = Cell::new(false);
        let mut asked = HashMap::new();
        let mut run = |o: &str, m: &str| -> Result<String, String> {
            let mut keep = |text: &str, start: usize| keep_reads(tagger, split, &mut asked, &[text.to_string()], start).map(|p| p[0]);
            mlm.map_or_else(|| Ok(m.to_string()), |mlm| mlm.run_on(spell, o, m, &mut keep).map(|r| { more.set(more.get() | r.more); r.text }))
        };
        let mut gap = |t: &str| -> Result<String, String> { gap.zip(mlm).map_or_else(|| Ok(t.to_string()), |(g, m)| g.apply(m, t, sw).map(|(text, rest)| { more.set(more.get() | rest); text })) };
        let mut ctx = TextCtx { known: &known, chat: &chat, mlm: if mlm.is_some() { Some(&mut run) } else { None }, mc8: if gap_on { Some(&mut gap) } else { None }, gate_cap: self.rules.gate_cap, cap1: self.cap1 && self.sw.cap1 };
        let mut trace = Trace::new(merged);
        let (out, failed) = text_stage_traced(original, merged, &mut ctx, &mut trace);
        // The text rules (title, bracket, overreg) are the very last step, after MC8
        let done = rules_new::apply_text_traced(&self.rules, &Lang { spell, bases: &self.verb_bases }, original, &out, &self.dialect, &mut trace);
        let owners = trace.owners();
        self.stage_more = more.get();
        (done, failed, owners)
    }

    /// The spelling layer's dictionary, when the model folder has spelling.json: what the text stage looks words up in.
    pub fn spell(&self) -> Option<&Spell> {
        self.spell.as_ref()
    }

    /// `correct` with `caps`: whether the document has a capital somewhere (check.rs has_caps). With spelling.json's lower_guard, a text with none gets none from any edit.
    pub fn correct_with(&mut self, sentence: &str, thorough: bool, doc: &[(String, bool)], caps: bool) -> Result<Reply, String> {
        self.correct_in(sentence, thorough, doc, caps, sentence)
    }

    /// `correct_with` with the whole message the sentence is in ("foreign_text": a message in another language is left alone).
    pub fn correct_in(&mut self, sentence: &str, thorough: bool, doc: &[(String, bool)], caps: bool, message: &str) -> Result<Reply, String> {
        let Some(low) = self.shouted(sentence) else { return self.merge_in(sentence, thorough, doc, caps, message, None) };
        // A sentence in capitals is read in small letters, and what comes back is put in capitals: the models don't know "HAVE", and made "DOG" "DOGs"
        let up = |s: String| s.to_uppercase();
        let big = |list: Vec<Edit>| list.into_iter().map(|e| Edit { replacement: up(e.replacement), ..e }).collect();
        let r = self.merge_in(&low, thorough, doc, false, &message.to_lowercase(), None)?;
        Ok(Reply { content: up(r.content), flagged: r.flagged.map(up), optional: big(r.optional), maybe: big(r.maybe), unknown: r.unknown.into_iter().map(up).collect(), ..r })
    }

    /// The sentence in small letters when it is typed in capitals: four words or more, most of them words the dictionary has ("NASA FBI CIA DOJ" isn't).
    fn shouted(&self, sentence: &str) -> Option<String> {
        if sentence.chars().any(char::is_lowercase) || !sentence.chars().all(|c| c.to_lowercase().count() == 1 && c.to_lowercase().all(|l| l.to_uppercase().count() == 1)) {
            return None;
        }
        let low = sentence.to_lowercase();
        let words: Vec<&str> = low.split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’')).filter(|w| w.chars().count() > 1).collect();
        let spell = self.spell.as_ref()?;
        (words.len() >= 4 && words.iter().filter(|w| spell.known(w)).count() * 10 >= words.len() * 6).then_some(low)
    }

    /// The 12B's spelling layer (consolidate.setup("12b"): everyday_layers.spelled = easy_merge.merge(sentence, careful, None,
    /// spelling=True, ...)): `careful`, the 12B's answer to `sentence` through the voice filters, takes the tagger's place as the main edits;
    /// then the layers of `correct_in` that don't need a tagger's edits (the quote and affix guards, the writer's terms, the spelling layer's sure fixes,
    /// contractions, tidy, no new final stop, the lower guard). No heads, no easy model, no run-on fixer (merge is called without them).
    /// The main tagger reads the sentence for the spelling layer's label probabilities and keep reads, as in Thorough. The merged sentence.
    pub fn merge_careful(&mut self, sentence: &str, careful: &str, doc: &[(String, bool)], caps: bool, message: &str) -> Result<String, String> {
        Ok(self.merge_careful_reply(sentence, careful, doc, caps, message)?.content)
    }

    /// `merge_careful`, the whole reply: its `owners` say which rule made each change (provenance.rs).
    pub fn merge_careful_reply(&mut self, sentence: &str, careful: &str, doc: &[(String, bool)], caps: bool, message: &str) -> Result<Reply, String> {
        self.merge_in(sentence, false, doc, caps, message, Some(careful))
    }

    /// `correct_in`, or with `given` (the main edits' result text, not a tagger's): `merge_careful`.
    fn merge_in(&mut self, sentence: &str, thorough: bool, doc: &[(String, bool)], caps: bool, message: &str, given: Option<&str>) -> Result<Reply, String> {
        if thorough && self.large_path.is_none() {
            return Err(NO_LARGE.into());
        }
        if sentence.chars().all(js_space) {
            return Ok(Reply { content: sentence.to_string(), ..Reply::default() });
        }
        let sw = self.sw;
        let src: Vec<char> = sentence.chars().collect();
        // The spelling layer's flags; a text with no capitals is read with them, its edits then made small
        let flags = self.spell.as_ref().map(|s| s.flags()).unwrap_or_default();
        let bare = flags.lower_guard && !caps;
        let one = [if bare { dressed(sentence) } else { sentence.to_string() }];
        let undress = |list: Vec<Edit>| if bare { undressed(src.len(), list) } else { list };
        // The large model is this Grammar's own; it reads before the shared tagger is locked.
        let large_edits = if thorough && given.is_none() { Some(undress(self.large()?.correct(&one)?.pop().unwrap_or_default())) } else { None };
        // The shared tagger is locked from its first read to the last use of that read's vectors (the heads), so a pass of another
        // Grammar on the same tagger never comes between; every other use below locks for itself.
        let shared = Arc::clone(&self.tagger);
        let mut main_tagger = lock(&shared);
        let edits = match (given, large_edits) {
            (Some(careful), _) => crate::edits::span_edits(sentence, careful).into_iter().map(|e| Edit { start: e.start, end: e.end, replacement: e.replacement }).collect(),
            (None, Some(edits)) => edits,
            (None, None) => undress(main_tagger.correct(&one)?.pop().unwrap_or_default()),
        };
        // rule "grammar-model": off = the model's own edits are left out (it was still read: the heads and the spelling layer use that read)
        let edits = if sw.grammar_model { edits } else { Vec::new() };
        let tagger_words = self.split.words(&one[0]);
        let tokens: Vec<String> = std::iter::once("$START".to_string()).chain(tagger_words.iter().map(|w| w.0.clone())).collect();
        // Thorough (consolidate.setup("thorough")): the large model only makes the main edits; the heads' vectors, the spelling layer's
        // label probabilities and keep reads are the main tagger's (Standard), as in Python, so it reads the sentence too.
        if thorough || given.is_some() {
            main_tagger.labels_of(std::slice::from_ref(&tokens))?;
        }
        // Flag 4: the spelling layer ranks by the main tagger's label probabilities from the pass it just made.
        let top = if flags.context { main_tagger.labels_for(&tokens) } else { None };
        // Thorough mode's voice guard: its verb-form changes inside quotes or in dialect are offered, not applied.
        let (optional, edits): (Vec<Edit>, Vec<Edit>) = edits.into_iter().partition(|e| thorough && sw.dialect && voice_held(&self.verb_bases, sentence, e));
        // No edit adds or removes a quote mark: in a paragraph, a stray quote at a sentence's edge belongs to the next one.
        // No model edit drops an affix ("affix"); in a sentence in another language ("foreign") none changes a word the
        // dictionary lacks and the spelling layer stays off.
        let mut alien = flags.foreign && self.spell.as_ref().is_some_and(|s| s.foreign(sentence));
        // "foreign_text": the same when the whole message is in another language
        alien = alien || self.spell.as_ref().is_some_and(|s| s.sp().foreign_text && self.foreign_memo.lock().unwrap_or_else(|e| e.into_inner())
            .get(message, || s.foreign_min(message, s.sp_foreign_min())));
        let rules = self.rules;
        let same_quotes = |e: &Edit| {
            let old = slice(&src, e.start, e.end);
            // Gates (b) a/an by sound, (c) repeated words, (d) discourse-marker commas
            !rules_new::edit_gated(&rules, sentence, e)
                && (!sw.quote_marks || quote_marks(&old) == quote_marks(&e.replacement) || (sw.stray_quote && drops_trailing_quote(&src, e)))
                && self.spell.as_ref().is_none_or(|s| (!flags.affix || s.keeps_affix(&old, &e.replacement))
                    && !(alien && !words_of(&old).iter().all(|(w, _, _)| s.known(w)))
                    // No model edit changes a term or abbreviation the writer uses, unless the new text keeps its letters
                    && !(s.sp().any() && words_of(&old).iter().any(|(w, _, _)| s.sp_leave(w) && !s.sp_same(w, &e.replacement))))
        };
        let words = tagger_words;
        let at = if given.is_none() && (self.sound.is_some() || self.possessive.is_some()) { main_tagger.vectors_for(&tokens) } else { None };
        let vector_at = |pos: usize| at.as_ref().and_then(|v| v.at(pos));
        let cands = match (&at, &self.sound) {
            (Some(_), Some(sound)) if sw.soundalike => sound.candidates(&one[0], &words, &vector_at)?,
            _ => Vec::new(),
        };
        let possessive = match (&at, &self.possessive, &self.spell) {
            (Some(_), Some(p), Some(spell)) if sw.possessive => p.edits(&one[0], &p.candidates(&one[0], &words, &vector_at)?, &|w| spell.known(w), &self.inflected),
            _ => Vec::new(),
        };
        drop(main_tagger); // the vectors are not used past here
        // easy_merge.merge reads each model's output as text and takes its span edits (word-level, side-by-side changes as one), so
        // flag 10 and the "nothing else edits" checks see the same spans: "short circut" -> "short-circut" is one edit, not a hyphen.
        let as_spans = |list: &[Edit]| -> Vec<Edit> {
            crate::edits::span_edits(sentence, &apply(sentence, list)).into_iter().map(|e| Edit { start: e.start, end: e.end, replacement: e.replacement }).collect()
        };
        let head_threshold = |set: usize| self.sound.as_ref().map_or(1.01, |s| s.threshold(set));
        let agree_case: Option<&dyn Fn(usize) -> f64> = if self.spell.as_ref().is_some_and(|s| s.bf().agree_case) { Some(&head_threshold) } else { None };
        // provenance.rs: each kept edit's rule, by its span. A model edit that only passes the quote guard through rule "stray-quote"'s exception is that rule's.
        let mut tags: HashMap<(usize, usize), &'static str> = HashMap::new();
        let stray = |e: &Edit| sw.quote_marks && sw.stray_quote && quote_marks(&slice(&src, e.start, e.end)) != quote_marks(&e.replacement);
        let spans = crate::edits::words_apart(&src, as_spans(&edits), &|w| self.spell.as_ref().is_none_or(|s| s.known(w)));
        // The model deleted both copies of a repeated word ("is is" -> ""): it garbled the sentence, so none of its edits is kept
        let garbled = rules.gate_repeat && spans.iter().any(|e| rules_new::drops_pair(sentence, e));
        let mut main: Vec<Edit> = spans
            .into_iter()
            .filter(|_| !garbled)
            .filter(same_quotes)
            .map(|e| {
                let (e, agreed) = agree_tagged(&src, unglue(&src, keeps_be(&src, e)), &cands, agree_case);
                tags.insert((e.start, e.end), if agreed { "soundalike" } else if stray(&e) { "stray-quote" } else { "grammar-model" });
                e
            })
            .collect();
        let context = top.as_ref().map(|top| Context { words: &words, top, label2id: &self.label2id });
        let spell_doc = self.spell.as_ref().map(|s| s.doc_of(sentence, doc));
        // keep_rerank: the tagger reads the best candidates in place (asked: remembered for the second spelling pass)
        let mut asked: HashMap<(String, usize), f64> = HashMap::new();
        let rerank = flags.context && context.is_some() && self.spell.as_ref().is_some_and(|s| s.bf().keep_rerank);
        // Flag 10: on a word missing from the dictionary, the spelling layer's sure fix goes first where the model's own replacement
        // there isn't a word ("dotn" -> "n't"); a model's real word keeps its span.
        let first = match (&self.spell, flags.spell_first && !alien && sw.spelling) {
            (Some(spell), true) => {
                let over = |e: &Edit, f: &Edit| (e.start < f.end && f.start < e.end) || e.start == f.start;
                let word = |w: &str| spell.known(w) && !CLITICS.contains(&w.to_lowercase().as_str());
                let junk = |e: &Edit| {
                    let parts: Vec<&str> = e.replacement.split(|c: char| !(c.is_ascii_alphabetic() || c == '\'')).filter(|p| !p.is_empty()).collect();
                    !(if parts.is_empty() { vec!["-"] } else { parts }).into_iter().all(word)
                };
                let mut ask = |asks: &[(Vec<String>, usize)]| keep_batch(&self.tagger, &self.split, &mut asked, asks, Some(sentence));
                let firsts = spell.edits_batch(sentence, &[], spell_doc.as_ref(), true, context.as_ref(), if rerank { Some(&mut ask) } else { None }, false)?;
                // the layer's fix keeps the typo's ending, or the model has another word for it ("reqquest" -> "ask for")
                let ending = |e: &Edit, f: &Edit| (e.start, e.end) == (f.start, f.end) && { let old = slice(&src, e.start, e.end); spell.own_ending(&old, &e.replacement, &f.replacement) || crate::edits::swaps_words(&old, &e.replacement) };
                firsts.into_iter().filter(|f| !main.iter().any(|e| over(e, f) && !junk(e) && !ending(e, f))).collect()
            }
            _ => Vec::new(),
        };
        let over = |e: &Edit, f: &Edit| (e.start < f.end && f.start < e.end) || e.start == f.start;
        // Sure fixes, before the spelling layer and over the models' edits
        let pre = self.spell.as_ref().map_or(Vec::new(), |spell| rules_new::pre_edits_caps(&self.rules, &Lang { spell, bases: &self.verb_bases }, sentence, caps));
        // The apostrophe fix ("im" -> "I'm") keeps a capital a model (or the spelling layer) gave the same word
        // a contraction fix inside a larger model edit goes into that edit (rules_new.py fold_contractions)
        let mut first = first;
        let pre = rules_new::fold_contractions(sentence, pre, &mut [&mut main, &mut first]);
        let pre = rules_new::keep_model_capital(sentence, pre, &main.iter().chain(first.iter()).cloned().collect::<Vec<Edit>>());
        // The table's fixes, over the models' edits
        let others: Vec<Edit> = main.iter().chain(first.iter()).cloned().collect();
        let phrases = rules_new::phrase_edits(&self.rules, sentence, caps, &others);
        // "a womans hat" is "a woman's hat", not "a women hat"
        let pre: Vec<Edit> = pre.into_iter().filter(|p| !(rules_new::in_irregular_table(&slice(&src, p.start, p.end).to_lowercase()) && phrases.iter().any(|(e, _)| over(p, e)))).collect();
        let phrases: Vec<(Edit, &'static str)> = phrases.into_iter().filter(|(e, _)| !pre.iter().any(|p| over(p, e))).collect();
        tags.extend(phrases.iter().map(|(e, rule)| ((e.start, e.end), *rule)));
        let pre: Vec<Edit> = pre.into_iter().chain(phrases.iter().map(|(e, _)| e.clone())).collect();
        let first: Vec<Edit> = pre.iter().cloned().chain(first.into_iter().filter(|f| !pre.iter().any(|p| over(p, f)))).collect();
        for f in &first {  // "spell-first": the spelling layer's edit took a model edit's place, else it is "spelling"; the pre-edits are "semi" and "split"
            if phrases.iter().any(|(e, _)| e == f) {
                continue; // tagged above
            }
            let tag = if pre.contains(f) { if slice(&src, f.start, f.end).contains(';') { "semi" } else if rules_new::is_contraction_edit(sentence, f) { "contractions-missing-apostrophe" } else if rules_new::in_irregular_table(&slice(&src, f.start, f.end).to_lowercase()) { "overreg" } else if f.replacement == "off" { "too" } else { "split" } } else if main.iter().any(|e| over(e, f)) { "spell-first" } else { "spelling" };
            tags.insert((f.start, f.end), tag);
        }
        // The model read the misspelled word: its "is" for "are" after "Yuo" agrees with nothing once that is "You". And "Where you going?" asks where, not were.
        let misread = |e: &Edit| {
            let (old, new) = (slice(&src, e.start, e.end).to_lowercase(), e.replacement.to_lowercase());
            // "a dentist appointment" is right as it is
            new.strip_suffix("'s") == Some(old.as_str()) && { let next = slice(&src, e.end, src.len()); let next = next.trim_start(); next.starts_with("ap") && next.contains("oint") }
                // "do these words mean", not "word's"
                || old.ends_with('s') && new == format!("{}'s", &old[..old.len() - 1]) 
                    && (slice(&src, e.end, src.len()).starts_with(" them") // "the rules themselves"
                        || PLURAL_OF.is_match(&slice(&src, 0, e.start)).unwrap_or(false) // "neither of my brothers like", not "brother's"
                        || first.iter().any(|f| f.end + 1 == e.start && (f.replacement.ends_with("these") || f.replacement.ends_with("those"))))
                // "thats fine" is "that's fine", not "that fine"
                || matches!(old.as_str(), "thats" | "whats" | "hes" | "shes" | "theres" | "wheres" | "whos" | "heres") && new == old[..old.len() - 1]
                || !new.is_empty() && old.split(' ').any(|w| crate::spell::slang(w) && !new.contains(w))
                // "gave me sum money": no "a" before the table's "some"
                || [" a", " an"].iter().any(|a| new.trim_end() == old.trim_end().to_string() + a) && phrases.iter().any(|(f, _)| f.start == e.start + old.trim_end().chars().count() + 1)
                // "I not know": the table adds the "do"
                || [" do", " did"].iter().any(|a| new.trim_end() == old.trim_end().to_string() + a) && phrases.iter().any(|(f, _)| f.start == e.end || f.start == e.end + 1)
                // "and why did she gave her away": one fix is enough, the table's "give"
                || old.trim() == "did" && new.trim().is_empty() && phrases.iter().any(|(f, _)| f.start >= e.end && f.start <= e.end + 8)
                // "be quite please" and "ask a questions", where the table's fix leaves "please" and "a" right
                || old == "please" && new == "pleased" && phrases.iter().any(|(f, _)| f.end + 1 == e.start)
                || new.trim().is_empty() && matches!(old.trim(), "a" | "an") && phrases.iter().any(|(f, _)| f.start == e.end || f.start == e.end + 1)
                // "move it to thrusday": no "too" before a name
                || old == "on" && new == "on a" && slice(&src, e.end, src.len()).starts_with(" safari")
                || old == "to" && new == "too" && self.spell.as_ref().is_some_and(|s| s.name_next(&slice(&src, e.end, src.len())))
                // "in febuary 1998": "on" is for a day
                || old == "in" && new == "on" && first.iter().any(|f| f.start == e.end + 1 && MONTHS.contains(&f.replacement.as_str())) && !DAY.is_match(&slice(&src, e.end, src.len())).unwrap_or(false)
                // "I want to go to spaen": no "a Spain"
                || [" a", " an", " the"].iter().any(|a| new.trim_end() == old.trim_end().to_string() + a && first.iter().any(|f| f.start == e.start + old.trim_end().chars().count() + 1 && self.spell.as_ref().is_some_and(|s| s.is_name(&f.replacement)) && !(*a == " the" && f.replacement.ends_with('s'))))
                // "uncomfortable to leave": "leaving" would take the "to" away too; it only follows "looking forward to" and the like
                || new.ends_with("ing") && !old.ends_with("ing") && { let before = slice(&src, 0, e.start).to_lowercase(); let mut w = before.split_ascii_whitespace().rev(); w.next() == Some("to") && !w.next().is_some_and(|x| TO_ING.contains(&x)) }
                // "He is lisening": nothing is wrong with "is" once the word after it is "listening"
                || new.trim().is_empty() && AGREES.contains(&old.trim()) && first.iter().any(|f| f.start >= e.end && f.start <= e.end + 1 && f.replacement.ends_with("ing"))
                || AGREES.contains(&old.as_str()) && AGREES.contains(&new.as_str()) && THIRD_S.is_match(&slice(&src, e.end, src.len())).unwrap_or(false) // "your addresss" is one address
                || old == "where" && new == "were" && ASKS_WHERE.is_match(&slice(&src, e.end, src.len())).unwrap_or(false)
                || AGREES.contains(&old.as_str()) && AGREES.contains(&new.as_str()) && first.iter().any(|f| f.end + 1 == e.start && PLURAL_SUBJECTS.contains(&f.replacement.to_lowercase().as_str()))
        };
        // "However their are": the table and the model both add the comma
        let one_comma = |mut e: Edit| {
            if e.replacement.starts_with(',') && first.iter().any(|f| f.end == e.start && f.replacement.ends_with(',')) {
                e.replacement.remove(0);
            }
            e
        };
        let mut kept: Vec<Edit> = first.iter().cloned().chain(main.into_iter().map(one_comma).filter(|e| !misread(e) && !first.iter().any(|f| over(e, f)) && !rules_new::echoes(sentence, e, &phrases))).collect();
        // "Who's car is" -> "Whose car is" (rules_new.py whose_edits), before the head's own
        let whose = if sw.soundalike { rules_new::whose_edits(sentence) } else { Vec::new() };
        let sound: Vec<Edit> = whose.into_iter().chain(self.sound.as_ref().map_or(Vec::new(), |s| undress(s.edits_with(&one[0], &cands, sw.names)))).collect();
        kept = rules_new::mend(sentence, kept);
        let sound: Vec<Edit> = sound.into_iter().filter(|e| !misread(e)).collect();
        for (e, rule) in sound.into_iter().map(|e| (e, "soundalike")).chain(undress(possessive).into_iter().filter(|e| !misread(e)).map(|e| (e, "possessive"))) {
            if free(&kept, &e) {
                tags.insert((e.start, e.end), rule);
                kept.push(e);
            }
        }
        let mut maybe: Vec<Edit> = Vec::new();
        if let (Some(easy), None, true) = (&self.easy, given, sw.easy_model) {
            let easy_edits = undress(lock(easy).correct(&one)?.pop().unwrap_or_default());
            for (e, agreed) in as_spans(&easy_edits).into_iter().filter(same_quotes).map(|e| agree_tagged(&src, unglue(&src, e), &cands, agree_case)) {
                let before = slice(&src, 0, e.start);
                let before = last_word(&before);
                let (old, after) = (slice(&src, e.start, e.end), slice(&src, e.end, src.len()));
                if self.easy_kind(&old, &e.replacement, &before, &after) && !misread(&e) && free(&kept, &e) && !rules_new::echoes(sentence, &e, &phrases) {
                    // a run-on split by a lone stop is rule "split-stops", the easy model's other edits "easy-model"
                    tags.insert((e.start, e.end), if agreed { "soundalike" } else if sw.split_stops && lone_stop(&old, &e.replacement, &before, &after) { "split-stops" } else { "easy-model" });
                    kept.push(e);
                } else if !rules_new::echoes(sentence, &e, &phrases) {
                    maybe.push(e);
                }
            }
        }
        if let (Some(spell), false) = (&self.spell, alien || !sw.spelling) {
            // Document counts + the typo guard
            // an edit that only gives a word its capital doesn't stop the word's fix ("wat" -> "Wat": "What")
            let capital = |e: &Edit| { let old = slice(&src, e.start, e.end); !old.is_empty() && old.bytes().all(|b| b.is_ascii_alphabetic()) && old != e.replacement && old.to_lowercase() == e.replacement.to_lowercase() };
            let (capitals, others): (Vec<Edit>, Vec<Edit>) = std::mem::take(&mut kept).into_iter().partition(capital);
            let read: String = crate::spell::with_edits(&src, &others, 0).0.into_iter().collect();
            let mut ask = |asks: &[(Vec<String>, usize)]| keep_batch(&self.tagger, &self.split, &mut asked, asks, Some(&read));
            let mut fixes = spell.edits_batch(sentence, &others, spell_doc.as_ref(), true, context.as_ref(), if rerank { Some(&mut ask) } else { None }, true)?;
            kept = others;
            for c in capitals {
                match fixes.iter_mut().find(|f| c.start < f.end && f.start < c.end) {
                    Some(f) => f.replacement = crate::heads::upper_first(&f.replacement),
                    None => kept.push(c),
                }
            }
            for f in &fixes {
                tags.insert((f.start, f.end), "spelling");
            }
            kept.extend(fixes);
        }
        if !alien && sw.contractions {
            let contractions = contraction_edits(sentence, &kept);
            for c in &contractions {
                tags.insert((c.start, c.end), "contractions");
            }
            kept.extend(contractions);
        }
        // "how old is you brother": once "you" is "your", nothing asks for "are"
        let your: Vec<usize> = kept.iter().filter(|f| f.replacement.eq_ignore_ascii_case("your") && slice(&src, f.start, f.end).eq_ignore_ascii_case("you")).map(|f| f.start).collect();
        kept.retain(|e| !(your.contains(&(e.end + 1)) && matches!((slice(&src, e.start, e.end).to_lowercase().as_str(), e.replacement.to_lowercase().as_str()), ("is", "are") | ("was", "were"))));
        maybe.retain(|e| free(&kept, e));
        let mut trace = Trace::new(sentence);
        trace.edits(&kept, &tags);
        let mut fixed = self.tidy(sentence, &apply(sentence, &kept), &mut trace);
        // the table again, on the words the other fixes made: "yuor welcome" -> "your welcome" -> "you're welcome"
        if fixed != sentence {
            let again: Vec<Edit> = rules_new::phrase_edits(&self.rules, &fixed, caps, &[]).into_iter().filter(|(_, rule)| *rule == "phrases").map(|(e, _)| e).collect();
            fixed = apply(&fixed, &again);
            trace.step(&fixed, Some("phrases"));
        }
        // the words the dictionary doesn't know: llm-engine.js re-asks only when one of these changes its standing in the document
        let mut unknown: Vec<String> = Vec::new();
        if let Some(spell) = &self.spell {
            for (w, _, _) in words_of(sentence) {
                let w = w.to_lowercase();
                if !spell.known(&w) && !unknown.contains(&w) {
                    unknown.push(w);
                }
            }
        }
        let cut = !lock(&self.tagger).fits(sentence);
        // All-lowercase writing is the writer's style
        let lower = flags.lower_guard && !caps;
        let low = |t: String| if lower { t.to_lowercase() } else { t };
        // After the final stop and the text fixes, before the lower guard (easy_merge.case_rules)
        let cased = |t: String| match (&self.spell, sw.capitals && caps && !alien) {
            (Some(spell), true) if !spell.foreign(&t) => capitals(&t, self.after_stop, tidy_caps(message), &|w| spell.known(w), &|w| spell.is_chat(w)),
            _ => t,
        };
        let optional = optional.into_iter().map(|e| Edit { replacement: low(e.replacement), ..e }).collect();
        // An edit that is only the writer's style is no maybe: a capital in an all-lowercase text, or a last full stop they left out.
        let maybe: Vec<Edit> = maybe.into_iter().map(|e| Edit { replacement: low(e.replacement), ..e }).filter(|e| {
            let out = apply(sentence, std::slice::from_ref(e));
            out != sentence && !(flags.final_stop && no_new_end(sentence, &out, self.after_stop) == sentence)
        }).collect();
        // each step below is told to `tr` (the sentence's Trace; none for the flagged text, which only the flag suggestions read)
        let end = |t: String, tr: Option<&mut Trace>| {
            if !flags.final_stop {
                return t;
            }
            let out = no_new_end(sentence, &t, self.after_stop);
            if let Some(tr) = tr {
                tr.step(&out, Some("final-stop"));
            }
            out
        };
        // The last text step, after the run-on marks and the final stop (easy_merge.merge's order)
        // Then a doubled closed-class word (dup) and "that" -> "than" (than), both on by default
        let too = |t: String, mut tr: Option<&mut Trace>| {
            let mut step = |out: String, rule: &str| {
                if let Some(tr) = tr.as_mut() {
                    tr.step(&out, Some(rule));
                }
                out
            };
            let t = step(self.spell.as_ref().map_or(t.clone(), |spell| rules_new::too_fix(&self.rules, &Lang { spell, bases: &self.verb_bases }, &t)), "too");
            let t = step(rules_new::dup_fix(&self.rules, &t), "dup");
            step(rules_new::than_fix(&self.rules, &t), "than")
        };
        let done = |t: String, tr: Option<&mut Trace>| {
            let out = low(cased(t));
            if let Some(tr) = tr {
                tr.step(&out, Some(if caps { "capitals" } else { "lower-guard" }));
            }
            out
        };
        let punct = if given.is_some() { None } else { self.punct.as_ref() };
        let Some(punct) = punct else {
            let content = done(too(end(fixed, Some(&mut trace)), Some(&mut trace)), Some(&mut trace));
            return Ok(Reply { content, optional, maybe, unknown, cut, owners: trace.owners(), ..Reply::default() });
        };
        // Sure full stops and commas in long run-ons go in; a 25+ word stretch left comes back as `flagged`, its best break filled in.
        let mut tagger = lock(&self.tagger); // the scorer reads vectors from the tagger and uses them at once: the lock holds through the fix
        let fixed = RunOns { flag_min: FLAG_MIN }.fix_with(&fixed, &mut |w| punct.scores(w, &mut *tagger), sw.run_ons, sw.long_sentences)?;
        drop(tagger);
        trace.step(&fixed.text, Some("run-ons"));
        let text = end(fixed.text, Some(&mut trace));
        let flagged = (!fixed.flags.is_empty()).then(|| done(too(with_flags(&text, &fixed.flags), None), None));
        let content = done(too(text, Some(&mut trace)), Some(&mut trace));
        Ok(Reply { content, flagged, optional, maybe, unknown, cut, owners: trace.owners(), more: false })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model loaded for a graphics card is not the one loaded for the processor: the shared-session cache must keep them apart.
    #[test]
    fn a_model_on_a_card_is_not_the_one_on_the_processor() {
        let dir = std::env::temp_dir();
        let (cpu, card, other) = (Key::on(&dir, 4, "model.onnx", None), Key::on(&dir, 4, "model.onnx", Some(0)), Key::on(&dir, 4, "model.onnx", Some(1)));
        assert!(cpu != card && card != other && cpu != other);
        assert!(Key::on(&dir, 4, "model.onnx", Some(0)) == card);
        assert!(Key::of(&dir, 4, "model.onnx") == Key::on(&dir, 4, "model.onnx", crate::tagger::gpu()), "of() is on() with the process-wide card");
    }

    #[test]
    fn helpers_follow_the_js() {
        let e = |start, end, r: &str| Edit { start, end, replacement: r.into() };
        assert_eq!(contraction_edits("Dont go, im sure IM fine; @im x/im", &[]), vec![e(0, 4, "Don't"), e(9, 11, "I'm")]);
        assert_eq!(contraction_edits("dont", &[e(0, 2, "x")]), vec![]);
        assert_eq!(apply("abcdef", &[e(4, 5, "E"), e(0, 2, "X"), e(1, 3, "Y")]), "XYdEf");
        assert!(tokenized("a , b .") && !tokenized("a, b.") && !tokenized("a ."));
        assert_eq!(capital_after_new_stop("x", "twice. he went, e.g. this"), "twice. He went, e.g. this");
        assert_eq!(find_form("So It is here", "it is"), Some((3, 8)));
        assert_eq!(find_form("bit is", "it is"), None);
        let flags = [crate::runons::Flag { at: 3, mark: "." }, crate::runons::Flag { at: 13, mark: "," }];
        assert_eq!(with_flags("one two three four", &flags), "one. Two three, four");
    }

    /// Python's `\s` before a capital (easy_merge.lone_stop), every code point: tab..CR, FS..US, space, NEL, NBSP, Ogham space, the
    /// en/em/thin spaces, line and paragraph separators, narrow NBSP, medium math space, ideographic space. Not U+FEFF or U+180E.
    #[test]
    fn lone_stop_whitespace_is_pythons() {
        let py: Vec<u32> = [0x9..=0xd, 0x1c..=0x20, 0x85..=0x85, 0xa0..=0xa0, 0x1680..=0x1680, 0x2000..=0x200a, 0x2028..=0x2029, 0x202f..=0x202f, 0x205f..=0x205f, 0x3000..=0x3000]
            .into_iter().flatten().collect();
        let wrong: Vec<u32> = (0..=0x10ffff).filter_map(char::from_u32)
            .filter(|&c| lone_stop("problem", "problem.", "same", &format!("{c}I think")) != py.contains(&(c as u32)))
            .map(|c| c as u32).collect();
        assert_eq!(wrong, Vec::<u32>::new());
    }

    /// `before` is the last run of Python's [\w']: Unicode letters and digits count, marks and dashes do not.
    #[test]
    fn last_word_is_pythons() {
        for (text, want) in [("the né", "né"), ("Zoë's ok", "ok"), ("日本語 x", "x"), ("x_1 ", "x_1"), ("a — ", "a"), ("", ""), ("Привет мир", "мир"),
            ("x²", "x²"), ("e\u{301} ", "e"), ("İstanbul ", "İstanbul"), ("abⅧ ", "abⅧ"), ("don't ", "don't")] {
            assert_eq!(last_word(text), want, "{text}");
        }
        // a comma turned into a stop reads its word from `before`: "né" is two letters, so the stop counts
        assert!(lone_stop(",", ".", &last_word("the né"), " I think it works."));
    }

    /// agree_case: a case-only edit takes the head's member with the edit's capital (Title, lower, ALL CAPS, mixed), and is left
    /// as it is below the set's threshold.
    #[test]
    fn agree_case_follows_the_edits_first_letter() {
        assert_eq!(case_member("Were", "were"), "Were"); // Title
        assert_eq!(case_member("were", "were"), "were"); // lower
        assert_eq!(case_member("WERE", "were"), "Were"); // ALL CAPS: the first letter decides
        assert_eq!(case_member("wERE", "were"), "were"); // mixed, lower first
        let src: Vec<char> = "were".chars().collect();
        let cand = SoundCandidate { start: 0, end: 4, replacement: "were".into(), p: 0.9, set: 0 };
        let edit = |neu: &str| Edit { start: 0, end: 4, replacement: neu.into() };
        let low = |_: usize| 0.5;
        let high = |_: usize| 0.95;
        assert_eq!(agree(&src, edit("WERE"), std::slice::from_ref(&cand), Some(&low)).replacement, "Were");
        assert_eq!(agree(&src, edit("WERE"), std::slice::from_ref(&cand), Some(&high)).replacement, "WERE", "below the set threshold the edit stays");
    }

    /// test_rules_new.py's test_agree_takes_a_deletion, case for case.
    #[test]
    fn agree_takes_a_deletion() {
        let src: Vec<char> = "Can you send me you're address?".chars().collect();
        let cand = SoundCandidate { start: 16, end: 22, replacement: "your".into(), p: 0.7, set: 3 };
        let del = |start, end| Edit { start, end, replacement: String::new() };
        let (got, tagged) = agree_tagged(&src, del(15, 22), std::slice::from_ref(&cand), None);
        assert_eq!((got.start, got.end, got.replacement.as_str(), tagged), (16, 22, "your", true));
        let weak = SoundCandidate { p: 0.4, ..cand.clone() };
        assert_eq!(agree(&src, del(15, 22), std::slice::from_ref(&weak), None).replacement, "");
        let src: Vec<char> = "They may end up with to have it.".chars().collect();
        let to = SoundCandidate { start: 21, end: 23, replacement: "too".into(), p: 0.7, set: 0 };
        assert_eq!(agree_tagged(&src, del(20, 23), std::slice::from_ref(&to), None), (del(20, 23), false));
        let src: Vec<char> = "Send me you're you're address.".chars().collect();
        let twice = SoundCandidate { start: 15, end: 21, replacement: "your".into(), p: 0.7, set: 3 };
        assert_eq!(agree_tagged(&src, del(14, 21), std::slice::from_ref(&twice), None), (del(14, 21), false));
    }

    #[test]
    fn capitals_after_a_real_stop() {
        // test_rules_new.py's test_capitals_flag_9
        let known = |w: &str| w != "experim";
        let cap = |s: &str, after: bool, tidy: bool| capitals(s, after, tidy, &known, &|w| w == "lol");
        assert_eq!(cap("I went home. then i slept. and i'm tired", false, true), "I went home. Then I slept. And I'm tired");
        assert_eq!(cap("the branches", true, true), "The branches");
        assert_eq!(cap("my friend Ahmed said i should go. he left", false, false), "my friend Ahmed said I should go. he left");
        for same in ["the branches", "Read this. http://example.com is up", "It is an experim. and more", "All that. etc.", "It is on the site. . . and more", "Is it good? lol yes", "The film Supernatural i Fringe"] {
            assert_eq!(cap(same, false, true), same);
        }
        assert!(tidy_caps("Hello there") && tidy_caps("well, I left") && !tidy_caps("we saw NASA"));
    }

    #[test]
    fn last_answer_asks_once_per_message() {
        let (mut memo, mut asked) = (LastAnswer::<bool>::default(), 0);
        let mut ask = |memo: &mut LastAnswer<bool>, message: &str, answer: bool| {
            memo.get(message, || {
                asked += 1;
                answer
            })
        };
        assert!(ask(&mut memo, "one message", true));
        assert!(ask(&mut memo, "one message", false)); // the second sentence of the message: remembered, not asked again
        assert!(!ask(&mut memo, "another message", false));
        assert!(ask(&mut memo, "one message", true)); // only the last pair is kept, as grammar-engine.js's foreignMemo kept it
        assert_eq!(asked, 3);
    }

    /// As in easy_merge.drops_trailing_quote; grammar-engine.js dropsTrailingQuote: same cases as test-easy-kind.js.
    #[test]
    fn the_quote_guard_lets_a_trailing_quote_go() {
        let gone = |src: &str, start, end, r: &str| drops_trailing_quote(&src.chars().collect::<Vec<_>>(), &Edit { start, end, replacement: r.into() });
        assert!(gone("she says. \"", 9, 11, ""));
        assert!(gone("she says. \"", 8, 11, "."));
        assert!(gone("He said \"go. \"", 12, 14, ""));
        assert!(gone("he left! \u{201D}\u{201D}", 8, 11, ""));
        assert!(gone("caf\u{E9}?\u{A0}'", 5, 7, ""));
        assert!(!gone("she says.\"", 9, 10, ""));
        assert!(!gone("she says. \"", 0, 3, "He"));
        assert!(!gone("He said \"go. no", 7, 8, ""));
        assert!(!gone("she says, \"", 9, 11, ""));
    }

    #[test]
    fn lone_stop_cases() {
        // easy_merge.test_easy_kind's SPLIT_STOPS-on block, same strings
        assert!(lone_stop("problem", "problem.", "same", " I think it works."));
        assert!(lone_stop(",", ".", "before", " Think of all this."));
        assert!(lone_stop("problem,", "problem.", "same", " I think it works."));
        assert!(lone_stop("odd", "odd?", "so", " Why would it."));
        assert!(lone_stop("café", "café.", "same", " I think it works."));
        assert!(!lone_stop("problem", "problem.", "same", ""));
        assert!(!lone_stop("problem", "problem.", "same", " and so on"));
        assert!(!lone_stop("problem", "problem.", "same", " (see below)"));
        assert!(!lone_stop("Mr", "Mr.", "met", " Smith came."));
        assert!(!lone_stop("J", "J.", "Homer", " Smith came."));
        assert!(!lone_stop("10", "10.", "item", " Apples"));
        assert!(!lone_stop("problem", "issue.", "same", " I think it works."));
        assert!(!lone_stop("problem", "problem,", "same", " I think it works."));
        assert!(!lone_stop(",", ".", "", " I"));
    }

    #[test]
    fn voice_held_follows_the_js() {
        let bases = bases_of(&["go_goes:VB_VBZ", "run_ran:VB_VBD"]);
        let held = |s: &str, from: &str, to: &str| {
            let start = s.chars().count() - s[s.find(from).unwrap()..].chars().count();
            voice_held(&bases, s, &Edit { start, end: start + from.chars().count(), replacement: to.into() })
        };
        assert!(held("She said \"he go home\" and left.", "go", "goes"));
        assert!(held("\u{201C}He go home,\u{201D} she said.", "go", "goes"));
        assert!(!held("\u{201C}Fine,\u{201D} he go home.", "go", "goes")); // the quote is closed
        assert!(held("I ain't never seen him go home.", "go", "goes"));
        assert!(held("He DON'T want NO trouble so he go.", "go", "goes")); // /i on ASCII letters
        assert!(held("Y'all go home.", "go", "goes"));
        assert!(!held("He go home.", "go", "goes")); // no quotes, no dialect
        assert!(!held("I ain't sure he go home.", "go", "went")); // no shared base
        assert!(!held("I ain't sure he go home.", "go home", "goes")); // two words
        assert!(!held("I don't know. Nobody go home.", "go", "goes")); // the double negative stops at the full stop
    }

    /// The model folders (data/, not in git): this checkout's, or NITPICKY_DATA_ROOT's (a git worktree has none).
    fn data(rel: &str) -> std::path::PathBuf {
        std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from).join(rel)
    }

    fn link(from: &Path, to: &Path) {
        std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(|_| ())).unwrap();
    }

    // test_correct_parity.py's VOICE: the int8 large model changes "go" in quotes (held) and "was", "go" outside them (applied)
    const VOICE_HELD: &str = "She said \"he go to school every day\" and left.";
    const VOICE_APPLIED: &str = "They was here yesterday and he go home.";

    /// Thorough mode: the large model's verb-form change inside quotes comes back in `optional`, the sentence keeps its word; the same
    /// change outside quotes and dialect is applied. Needs data/onnx/browser2-heads and data/onnx/large-g22; skipped without them.
    #[test]
    fn thorough_holds_a_voice_edit_in_optional() {
        let (dir, large) = (data("data/onnx/browser2-heads"), data("data/onnx/large-g22"));
        if !dir.join("model.int8-heads.onnx").exists() || !large.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {} or {}", dir.display(), large.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-thorough-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("large")).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
            link(&dir.join(from), &tmp.join(to));
        }
        link(&large.join("model.int8-heads.onnx"), &tmp.join("large/model.int8-heads.onnx"));
        let mut g = Grammar::load(&tmp, 2).unwrap();
        let s = VOICE_HELD;
        let reply = g.correct(s, true, &[]).unwrap();
        assert!(!reply.optional.is_empty(), "{reply:?}");
        for e in &reply.optional {
            assert!(voice_held(&g.verb_bases, s, e), "{e:?}");
        }
        assert_eq!(reply.content, s, "held edits are offered, never applied");
        let plain = g.correct(VOICE_APPLIED, true, &[]).unwrap();
        assert!(plain.optional.is_empty() && plain.content != VOICE_APPLIED, "{plain:?}");
        // The checker on it (the desktop's Thorough) offers the held edit; the plain one's answers never come from the large model.
        let held = |c: &crate::Checked| c.suggestions.iter().any(|x| x.reason == crate::edits::HELD_REASON);
        let checked = crate::Checker::thorough(g).unwrap().check(s, &[], &crate::rules::RuleSet::default()).unwrap();
        assert!(held(&checked), "{checked:?}");
        let checked = crate::Checker::new(Grammar::load(&tmp, 2).unwrap()).check(s, &[], &crate::rules::RuleSet::default()).unwrap();
        assert!(!held(&checked), "{checked:?}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Another large model (DeBERTa-large) loads from its own folder inside Standard's: the rest is Standard's, shared, and its config.json can hold it to
    /// a stricter setting that no other model gets. Needs the folders of the test above.
    #[test]
    fn another_large_model_has_its_own_folder_and_strictness() {
        let (dir, large) = (data("data/onnx/browser2-heads"), data("data/onnx/large-g22"));
        if !dir.join("model.int8-heads.onnx").exists() || !large.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {} or {}", dir.display(), large.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-other-large-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
            std::fs::create_dir_all(tmp.join("other")).unwrap();
            link(&dir.join(from), &tmp.join(to));
        }
        std::fs::create_dir_all(tmp.join("large")).unwrap();
        for sub in ["large", "other"] {
            link(&large.join("model.int8-heads.onnx"), &tmp.join(sub).join("model.onnx"));
        }
        let mut standard = Grammar::load(&tmp, 2).unwrap();
        let want = standard.correct(VOICE_APPLIED, true, &[]).unwrap();
        assert_ne!(want.content, VOICE_APPLIED);
        std::fs::write(tmp.join("other/config.json"), "{}").unwrap();
        let mut other = Grammar::load(&tmp.join("other"), 2).unwrap();
        assert!(other.shares_tagger(&standard), "Standard's own models are the same ones");
        assert_eq!(other.correct(VOICE_APPLIED, true, &[]).unwrap(), want);
        std::fs::write(tmp.join("other/config.json"), r#"{"min_error_prob": 1.0}"#).unwrap();
        let mut strict = Grammar::load(&tmp.join("other"), 2).unwrap();
        assert_eq!(strict.correct(VOICE_APPLIED, true, &[]).unwrap().content, VOICE_APPLIED, "nothing is that sure");
        assert_eq!(strict.correct(VOICE_APPLIED, false, &[]).unwrap(), standard.correct(VOICE_APPLIED, false, &[]).unwrap(), "only the large model is stricter");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Needs the model folder (data/onnx/browser2-heads, not in git); skipped without it.
    #[test]
    fn blank_sentences_make_no_model_call_and_thorough_is_an_error() {
        let dir = data("data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return;
        }
        // the int8 export (a quick load) under the name the grammar folder uses, without the optional layers
        let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt")] {
            std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
        }
        let mut g = Grammar::load(&tmp, 1).unwrap();
        assert!(g.easy.is_none() && g.sound.is_none() && g.punct.is_none() && g.spell.is_none());
        for s in ["", "   ", "\u{A0}\n"] {
            assert_eq!(g.correct(s, false, &[]).unwrap(), Reply { content: s.into(), ..Reply::default() });
        }
        assert_eq!(lock(&g.tagger).scored(), 0);
        assert!(g.correct("Its fine.", true, &[]).unwrap_err().contains("needs the large model"));
        assert_eq!(lock(&g.tagger).scored(), 0);
        // a broken large model loads (it is read on the first thorough call) and fails only thorough calls, each time
        std::fs::create_dir_all(tmp.join("large")).unwrap();
        std::fs::write(tmp.join("large/model.onnx"), "not onnx").unwrap();
        let mut g = Grammar::load(&tmp, 1).unwrap();
        assert!(g.correct("Its fine.", false, &[]).is_ok());
        for _ in 0..2 {
            let err = g.correct("Its fine.", true, &[]).unwrap_err();
            assert!(err.starts_with("the thorough model:"), "{err}");
        }
        assert!(g.correct("Its fine.", false, &[]).is_ok());
        // a thorough checker says so at once, not on every check
        assert!(crate::Checker::thorough(g).err().is_some_and(|e| e.starts_with("the thorough model:")));
        std::fs::remove_dir_all(tmp.join("large")).unwrap();
        assert!(crate::Checker::thorough(Grammar::load(&tmp, 1).unwrap()).err().is_some_and(|e| e.contains("needs the large model")));
        // more sessions in the same process (ONNX Runtime's one environment), and a broken optional file is an error, not a layer off
        std::fs::hard_link(dir.join("easy.int8.onnx"), tmp.join("easy.onnx")).or_else(|_| std::fs::copy(dir.join("easy.int8.onnx"), tmp.join("easy.onnx")).map(|_| ())).unwrap();
        assert!(Grammar::load(&tmp, 1).unwrap().easy.is_some());
        std::fs::write(tmp.join("head-punct.json"), "not json").unwrap();
        assert!(Grammar::load(&tmp, 1).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A token list read again after many others gets its hidden vectors back (the heads and the run-on scorer need
    /// them), and the score cache stays bounded. Needs the model folder; skipped without it.
    #[test]
    fn a_list_read_again_after_many_others_keeps_its_vectors() {
        let dir = data("data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return;
        }
        let rules: Value = serde_json::from_str(RULES).unwrap();
        let mut t = crate::tagger::Tagger::with_rules(&dir, &dir.join("model.int8-heads.onnx"), &dir.join("verb-form-vocab.txt"), &rules, 80, 1).unwrap();
        let list = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let first = list(&["$START", "the", "first", "sentence"]);
        assert!(t.read_vectors(&first).unwrap().is_some());
        for i in 0..100 {
            t.read_vectors(&list(&["$START", "other", &i.to_string()])).unwrap();
        }
        assert!(t.read_vectors(&first).unwrap().is_some(), "read again after 100 others: its vectors must come back");
        assert!(t.scored() <= 64, "score cache bounded, got {}", t.scored());
    }

    /// A half-copied or corrupt stage file turns the stage layers off (logged), and the sentence stage and CAP1 keep
    /// working: Standard doesn't stop. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn a_broken_stage_graph_turns_the_stage_off_not_the_grammar() {
        let dir = data("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return;
        }
        const FILES: [&str; 10] = ["config.json", "tokenizer.json", "verb-form-vocab.txt", "spelling.json", "model.onnx", "mlm.json",
                                   "mlm-tokenizer.json", "mlm.f16.onnx", "detector.f16.onnx", "gap.f16.onnx"];
        // (what is wrong with the folder, the files left out, the files written as garbage, whether the MLM is still there)
        let cases: [(&str, &[&str], &[&str], bool); 4] = [
            ("a corrupt mlm graph, no detector", &["mlm.f16.onnx", "detector.f16.onnx"], &["mlm.f16.onnx"], false),
            ("a missing mlm.json", &["mlm.json"], &[], false),
            ("a corrupt detector", &["detector.f16.onnx"], &["detector.f16.onnx"], false),
            ("a corrupt gap graph", &["gap.f16.onnx"], &["gap.f16.onnx"], true),
        ];
        for (n, (what, left_out, garbage, mlm_stays)) in cases.into_iter().enumerate() {
            let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-stage-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).unwrap();
            for f in FILES.iter().filter(|f| !left_out.contains(f)) {
                link(&dir.join(f), &tmp.join(f));
            }
            for f in garbage {
                std::fs::write(tmp.join(f), "not onnx").unwrap();
            }
            let g = Grammar::load(&tmp, 2).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(g.spell.is_some(), "{what}");
            assert_eq!(g.mlm.is_some(), mlm_stays, "{what}");
            assert!(g.gap.is_none(), "{what}");
            let checked = crate::Checker::new(g).check("but they was happy yesterday and teh dog ran. I was tired.", &[], &crate::rules::RuleSet::default()).unwrap();
            let rows: Vec<(&str, &str)> = checked.suggestions.iter().map(|e| (&e.replacement[..], &e.reason[..])).collect();
            assert!(rows.iter().any(|(r, _)| *r == "were") && rows.iter().any(|(r, _)| *r == "the"), "{what}: the sentence stage works: {rows:?}");
            assert!(rows.iter().any(|(r, _)| *r == "But"), "{what}: CAP1 works: {rows:?}");
            let _ = std::fs::remove_dir_all(&tmp);
        }
    }

    /// The text stage's graphs (about 1 GB) are one set per folder in the process, not one per Grammar, and the rewrite
    /// thread's grammar (which only counts errors) loads none. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn stage_graphs_are_shared_and_a_sentence_only_load_has_none() {
        let dir = data("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return;
        }
        let (a, b) = (Grammar::load(&dir, 2).unwrap(), Grammar::load(&dir, 2).unwrap());
        assert!(a.has_stage() && b.has_stage());
        assert!(Arc::ptr_eq(a.mlm.as_ref().unwrap(), b.mlm.as_ref().unwrap()), "one MLM and detector per folder");
        assert!(Arc::ptr_eq(a.gap.as_ref().unwrap(), b.gap.as_ref().unwrap()), "one gap detector per folder");
        let only = Grammar::load_sentence_only(&dir, 2).unwrap();
        assert!(!only.has_stage() && only.mlm.is_none() && only.gap.is_none());
        assert!(a.spell.is_some() && only.spell.is_some(), "the sentence stage's dictionary stays");
        let mut checker = crate::Checker::new(only);
        assert!(checker.count_errors("but they was happy yesterday and teh dog ran.", &crate::rules::RuleSet::default()).unwrap() >= 2);
    }

    /// The text stage reads only what comes before a "References" line, as the sentence stage does: MC8's missing word
    /// in a reference title is not suggested, and the body's edits still come. Needs data/onnx/se2-heads; skipped without it.
    #[test]
    fn the_text_stage_leaves_the_reference_list_alone() {
        let dir = data("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return;
        }
        let title = "Reduce amount of work needed in other components by orchestrating common functionalities.";
        let mut checker = crate::Checker::new(Grammar::load(&dir, 2).unwrap());
        let list = format!("Smith. (2020). {title}");
        let plain = checker.check(&format!("but we went home. I was tired. {list}"), &[], &crate::rules::RuleSet::default()).unwrap();
        assert!(plain.suggestions.iter().any(|e| e.replacement.starts_with("Reduce the")), "the stage does edit a title in prose: {plain:?}");
        let text = format!("but we went home. I was tired.\n\nReferences\n{list}");
        let at = text.chars().position(|c| c == 'R').unwrap();
        let got = checker.check(&text, &[], &crate::rules::RuleSet::default()).unwrap();
        assert!(got.suggestions.iter().any(|e| e.replacement == "But"), "the body's edit stays: {got:?}");
        assert!(got.suggestions.iter().all(|e| e.end <= at), "no edit at or after the heading: {got:?}");
    }

    /// A model folder in the temp dir with the int8 sentence model and the heads (browser2-heads), or None without data. The files are
    /// links, except config.json (a copy, so a test can touch its mtime without touching the data's).
    fn heads_folder(name: &str) -> Option<std::path::PathBuf> {
        let dir = data("data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {}", dir.display());
            return None;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("tokenizer.json", "tokenizer.json"), ("verb-form-vocab.txt", "verb-form-vocab.txt"),
                           ("spelling.json", "spelling.json"), ("head-soundalike.json", "head-soundalike.json"), ("head-possessive.json", "head-possessive.json"),
                           ("head-punct.json", "head-punct.json")] {
            link(&dir.join(from), &tmp.join(to));
        }
        std::fs::copy(dir.join("config.json"), tmp.join("config.json")).unwrap();
        Some(tmp)
    }

    /// Grammars on one unchanged folder share one tagger; a file replaced in place gives a new one.
    #[test]
    fn grammars_on_one_folder_share_a_tagger_until_a_file_changes() {
        let Some(tmp) = heads_folder("share") else { return };
        let (a, b) = (Grammar::load(&tmp, 1).unwrap(), Grammar::load(&tmp, 1).unwrap());
        assert!(Arc::ptr_eq(&a.tagger, &b.tagger), "one tagger for two loads of the same folder");
        let only = Grammar::load_sentence_only(&tmp, 1).unwrap();
        assert!(Arc::ptr_eq(&a.tagger, &only.tagger), "the rewrite thread's sentence-only load shares it too");
        let other_threads = Grammar::load(&tmp, 2).unwrap();
        assert!(!Arc::ptr_eq(&a.tagger, &other_threads.tagger), "another thread count is another session");
        // a model file touched in place: the next load is a new tagger, the live ones keep theirs
        let config = std::fs::OpenOptions::new().write(true).open(tmp.join("config.json")).unwrap();
        config.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        drop(config);
        let fresh = Grammar::load(&tmp, 1).unwrap();
        assert!(!Arc::ptr_eq(&a.tagger, &fresh.tagger), "a touched file gives a new instance");
        assert!(Arc::ptr_eq(&a.tagger, &b.tagger));
        let again = Grammar::load(&tmp, 1).unwrap();
        assert!(Arc::ptr_eq(&fresh.tagger, &again.tagger), "and that one is shared in turn");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A careful merge and a quick check at the same moment, on grammars that share one tagger, both finish with what
    /// they give one after the other.
    #[test]
    fn a_careful_merge_and_a_quick_check_at_once_give_their_separate_answers() {
        let Some(tmp) = heads_folder("two-threads") else { return };
        let texts: [(&str, &str); 6] = [
            ("their going to the store, its fine for me and he dont mind at all", "They're going to the store, it's fine for me and he doesn't mind at all"),
            ("I think we should go to the park today because the weather is nice and the kids want to play outside and then we can eat lunch and then we can go home and rest for the evening", "I think we should go to the park today because the weather is nice and the kids want to play outside, then we can eat lunch and go home to rest."),
            ("She dont like the cats toys.", "She doesn't like the cat's toys."),
            ("Its a good day, isnt it", "It's a good day, isn't it?"),
            ("They was happy yesterday.", "They were happy yesterday."),
            ("Nothing to fix in this one.", "Nothing to fix in this one."),
        ];
        let (mut careful, mut quick) = (Grammar::load(&tmp, 1).unwrap(), Grammar::load(&tmp, 1).unwrap());
        assert!(Arc::ptr_eq(&careful.tagger, &quick.tagger));
        let merge = |g: &mut Grammar| -> Vec<String> { texts.iter().map(|(s, c)| g.merge_careful(s, c, &[], true, s).unwrap()).collect() };
        let check = |g: &mut Grammar| -> Vec<Reply> { texts.iter().map(|(s, _)| g.correct(s, false, &[]).unwrap()).collect() };
        let (want_merged, want_checked) = (merge(&mut careful), check(&mut quick));
        let rounds = 8;
        let (merged, checked) = std::thread::scope(|scope| {
            let m = scope.spawn(|| (0..rounds).map(|_| merge(&mut careful)).collect::<Vec<_>>());
            let c = scope.spawn(|| (0..rounds).map(|_| check(&mut quick)).collect::<Vec<_>>());
            (m.join().unwrap(), c.join().unwrap())
        });
        assert!(merged.iter().all(|m| *m == want_merged), "careful merges at the same time as quick checks: {merged:?} vs {want_merged:?}");
        assert!(checked.iter().all(|c| *c == want_checked), "quick checks at the same time as careful merges");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// As in test_rules_new.test_gate_b_a_an, test_gate_c_repeat, test_gate_d_discourse: `merge(src, hyp, None)`
    /// is `merge_careful(src, hyp)` here (the model's text through the same per-edit filters). Off: as recorded; on: the edit is held back.
    #[test]
    fn the_gates_hold_back_ambiguous_edits() {
        let Some(tmp) = heads_folder("gates") else { return };
        let mut g = Grammar::load(&tmp, 1).unwrap();
        let merge = |g: &mut Grammar, src: &str, hyp: &str| g.merge_careful(src, hyp, &[], true, src).unwrap();
        let cases: [(&str, &str, &str, &str); 14] = [
            // (rule, src, the model's text, what the gate leaves)
            ("gate_an", "He saw a historic event.", "He saw an historic event.", "He saw a historic event."),
            ("gate_an", "He saw a apple fall.", "He saw an apple fall.", "He saw an apple fall."), // sure: kept
            ("gate_an", "He saw an FBI agent.", "He saw a FBI agent.", "He saw an FBI agent."),
            ("gate_an", "He is a honest man.", "He is an honest man.", "He is an honest man."),
            ("gate_an", "He is a good man.", "He is the good man.", "He is the good man."), // not an a/an edit
            ("gate_repeat", "It was the the best day.", "It was the best day.", "It was the best day."),
            ("gate_repeat", "We went to to the shop.", "We went to the shop.", "We went to the shop."),
            ("gate_repeat", "I knew that that was wrong.", "I knew that was wrong.", "I knew that that was wrong."),
            ("gate_repeat", "She had had enough.", "She had enough.", "She had had enough."),
            ("gate_repeat", "It is very very good.", "It is very good.", "It is very very good."),
            ("gate_repeat", "Bob and and Sue left.", "Bob and Sue left.", "Bob and Sue left."),
            ("gate_comma", "However the plan failed.", "However, the plan failed.", "However, the plan failed."),
            ("gate_comma", "However hard he tried it failed.", "However, hard he tried it failed.", "However hard he tried it failed."),
            ("gate_comma", "Besides the cost it was slow.", "Besides, the cost it was slow.", "Besides the cost it was slow."),
        ];
        for (rule, src, hyp, held) in cases {
            g.set_rules(Rules::only(&[]));
            assert_eq!(merge(&mut g, src, hyp), hyp, "off, as recorded: {src}");
            g.set_rules(Rules::only(&[rule]));
            assert_eq!(merge(&mut g, src, hyp), held, "{rule}: {src}");
        }
        for (src, hyp) in [("Nowadays people work from home.", "Nowadays, people work from home."), ("For example the dog barked.", "For example, the dog barked."),
                           ("For example many people work from home now.", "For example, many people work from home now."),
                           ("In fact really few people agreed.", "In fact, really few people agreed."),
                           ("But it failed, however the plan held.", "But it failed, however, the plan held.")] {
            g.set_rules(Rules::only(&["gate_comma"]));
            assert_eq!(merge(&mut g, src, hyp), hyp, "{src}");
        }
        // The model deleted BOTH copies of "is is" (and added "The"): none of its edits of the sentence is kept
        g.set_rules(Rules::only(&[]));
        assert_eq!(merge(&mut g, "Reagent really is is very nice.", "The Reagent really very nice."), "The Reagent really very nice.", "off, as recorded");
        g.set_rules(Rules::only(&["gate_repeat"]));
        assert_eq!(merge(&mut g, "Reagent really is is very nice.", "The Reagent really very nice."), "Reagent really is is very nice.");
        assert_eq!(merge(&mut g, "Reagent really is very nice.", "The Reagent really is very nice."), "The Reagent really is very nice.", "no pair: kept");
        assert_eq!(merge(&mut g, "It was the the best day.", "It was best day."), "It was best day.", "closed-class pair: no veto");
        g.set_rules(Rules::only(&["gate_comma"]));
        assert_eq!(merge(&mut g, "However much he tried it failed.", "However, much he tried it failed."), "However much he tried it failed.");
        assert_eq!(merge(&mut g, "Nowadays quickly the world moves.", "Nowadays, quickly the world moves."), "Nowadays quickly the world moves.");
        assert_eq!(merge(&mut g, "In addition to the cost it was slow.", "In addition, to the cost it was slow."), "In addition to the cost it was slow.");
        assert_eq!(merge(&mut g, "However many people came it rained.", "However, many people came it rained."), "However many people came it rained.");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// semi, split and too inside the sentence merge (test_rules_new.test_semi / test_split / test_too through `one`), and
    /// the pre edits winning over the spelling layer ("shoul dn't": without them the layer makes "shoul" a word first).
    #[test]
    fn semi_split_and_too_run_in_the_merge() {
        let Some(tmp) = heads_folder("pre") else { return };
        let mut g = Grammar::load(&tmp, 1).unwrap();
        let one = |g: &mut Grammar, s: &str| g.merge_careful(s, s, &[], true, s).unwrap();
        g.set_rules(Rules::only(&["semi", "split", "too"]));
        assert_eq!(one(&mut g, "That;s where Harper comes in."), "That's where Harper comes in.");
        assert_eq!(one(&mut g, "You shoul dn't do it."), "You shouldn't do it.");
        assert_eq!(one(&mut g, "Harper can give you a misspel led word."), "Harper can give you a misspelled word.");
        assert_eq!(one(&mut g, "You don't need too worry."), "You don't need to worry.");
        assert_eq!(one(&mut g, "That is too bad."), "That is too bad.");
        g.set_rules(Rules::only(&[]));
        assert_eq!(one(&mut g, "That;s where Harper comes in."), "That;s where Harper comes in.");
        assert_eq!(one(&mut g, "I want too go home."), "I want too go home.");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The Light folder (neither an MLM nor a detector graph) runs without CAP1; a folder with them, Standard's, keeps it. Light's stage then gives the sentence back as it is.
    #[test]
    fn light_gets_no_cap1_and_standard_does() {
        let Some(tmp) = heads_folder("light-cap1") else { return };
        let text = "but I really think this is the right way to go now.";
        let mut light = Grammar::load(&tmp, 1).unwrap();
        assert!(!light.cap1, "browser2-heads is the Light folder");
        assert_eq!(light.text_stage(text, text).0, text, "Light: no message-start capital");
        light.set_cap1(true);
        assert_eq!(light.text_stage(text, text).0, "But I really think this is the right way to go now.", "with CAP1 on, the same text gets its capital");
        let se2 = data("data/onnx/se2-heads");
        if se2.join("spelling.json").exists() {
            let mut standard = Grammar::load_sentence_only(&se2, 1).unwrap();
            assert!(standard.cap1, "Standard (se2-heads) keeps CAP1");
            assert_eq!(standard.text_stage(text, text).0, "But I really think this is the right way to go now.");
        }
        // a folder whose graphs are there but don't load is Standard's, with its CAP1
        std::fs::write(tmp.join("mlm.f16.onnx"), "not onnx").unwrap();
        assert!(Grammar::load(&tmp, 1).unwrap().cap1, "an mlm graph that fails to load is still Standard");
        std::fs::remove_file(tmp.join("mlm.f16.onnx")).unwrap();
        std::fs::write(tmp.join("detector.onnx"), "not onnx").unwrap();
        assert!(Grammar::load(&tmp, 1).unwrap().cap1, "so is a detector graph");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Light's wide easy gate (nitpicky_model/easy_wide.py, grammar-engine.js wideKind): the three languages answer shared/fixtures/easy_wide_cases.json alike.
    #[test]
    fn the_wide_gate_answers_the_shared_cases() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/fixtures/easy_wide_cases.json");
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let known: HashSet<&str> = fixture["known"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
        for c in fixture["cases"].as_array().unwrap() {
            let (old, neu) = (c["old"].as_str().unwrap(), c["new"].as_str().unwrap());
            assert_eq!(wide_kind(old, neu, |w| known.contains(w)), c["want"].as_bool().unwrap(), "{c}");
        }
    }

    /// Only a folder whose config.json says "easy_wide": true (Light's) has the gate; every other folder, and a config without the key, does not.
    #[test]
    fn the_wide_gate_is_on_only_where_the_config_says_so() {
        assert!(easy_wide_of(&serde_json::json!({"easy_wide": true})));
        assert!(!easy_wide_of(&serde_json::json!({"easy_wide": false})));
        assert!(!easy_wide_of(&serde_json::json!({})));
        assert!(!easy_wide_of(&serde_json::json!({"easy_wide": "yes"})), "only the boolean true");
    }

    /// The shipped Light folder (data/onnx/light-lre1-ship) takes the gate and the old Light and Standard folders do not: "paris" -> "Paris" and a
    /// real-word swap are easy-model kinds in the first and not in the others. Skipped without the model folders.
    #[test]
    fn the_wide_gate_applies_to_light_and_not_to_standard_or_the_old_light() {
        let (light, old, standard) = (data("data/onnx/light-lre1-ship"), data("data/onnx/browser2-heads"), data("data/onnx/se2-heads"));
        if !light.join("model.int8-heads.onnx").exists() {
            eprintln!("skipped: no {}", light.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-grammar-wide-{}", std::process::id()));
        let load = |from: &Path, name: &str, files: &[(&str, &str)]| {
            let to = tmp.join(name);
            std::fs::create_dir_all(&to).unwrap();
            for (a, b) in files {
                link(&from.join(b), &to.join(a));
            }
            Grammar::load_sentence_only(&to, 1).unwrap()
        };
        let _ = std::fs::remove_dir_all(&tmp);
        let names = [("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"), ("verb-form-vocab.txt", "verb-form-vocab.txt"), ("spelling.json", "spelling.json")];
        let int8 = [&names[..], &[("model.onnx", "model.int8-heads.onnx"), ("easy.onnx", "easy.int8.onnx")]].concat();
        let grammar = load(&light, "light", &int8);
        assert!(grammar.easy_wide && grammar.easy_kind("paris", "Paris", "in", " is nice."), "Light: capitals only");
        assert!(grammar.easy_kind("form", "from", "the", " is nice."), "Light: a real-word swap");
        assert!(!grammar.easy_kind("problem", "issue", "same", " is nice."), "Light: other changes still need their own kind");
        let mut old = load(&old, "old", &int8);
        assert!(!old.easy_wide && !old.easy_kind("paris", "Paris", "in", " is nice."), "the old Light folder: no gate");
        old.set_easy_wide(true);
        assert!(old.easy_kind("paris", "Paris", "in", " is nice."), "set_easy_wide(true) is the test override");
        if standard.join("model.fp16.onnx").exists() {
            let standard = load(&standard, "standard", &[&names[..], &[("model.onnx", "model.fp16.onnx"), ("easy.onnx", "easy.fp16.onnx")]].concat());
            assert!(!standard.easy_wide && !standard.easy_kind("paris", "Paris", "in", " is nice."), "Standard: no gate");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// easy_merge.unglue (the 12B's "combinations, may" -> "combinationsmay"): a deleted comma gets its space back.
    #[test]
    fn a_deleted_comma_keeps_its_space() {
        let src: Vec<char> = "Other combinations, may work.".chars().collect();
        let glued = Edit { start: 6, end: 24, replacement: "combinationsmay".into() };
        assert_eq!(unglue(&src, glued).replacement, "combinations may");
        let other = Edit { start: 6, end: 24, replacement: "combos may".into() };
        assert_eq!(unglue(&src, other.clone()).replacement, other.replacement, "not the same letters: left alone");
        let same = Edit { start: 6, end: 24, replacement: "combinations may".into() };
        assert_eq!(unglue(&src, same.clone()).replacement, same.replacement, "no words lost: left alone");
    }
}
