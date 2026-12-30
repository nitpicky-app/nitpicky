//! The new rules of nitpicky_model/rules_new.py (Python is the source of truth; extension/public is the JS port),
//! each behind its own switch (`Rules`, all ten on by default):
//!   text step (`apply_text`, the very last step on the final text, after MC8): title, bracket, overreg
//!   in the sentence merge (grammar.rs): semi and split (`pre_edits`, before the spelling layer), the gates (b) a/an, (c) repeated words,
//!     (d) discourse-marker commas (`edit_gated`, on every model edit), and too (`too_fix`, a text step on the merged sentence)
//!   in the text stage (text_stage.rs): gate (a), a capital only on something that reads as a sentence (`reads_as_sentence`)
//!   in the spelling layer (spell.rs): capitals, after a full stop and for a lone i
//!
//! Credit: the ideas for the over-regularized forms, the sentence test, the a/an sound test, the repeated-word homograph test and the
//! discourse-marker part-of-speech test follow how Harper (Automattic, harper-core, Apache License 2.0, https://github.com/Automattic/harper)
//! decides. No Harper code or data is copied: the lists below are written here (the irregular verbs and nouns are shared/irregulars.json,
//! embedded).
//!
//! Regexes follow Python's: `\w` is `[\p{L}\p{N}_]`, positions in the edits are characters. A text is masked (inline code, links, paths,
//! addresses become NULs of the same length) before a rule reads it. Python's `\S+$` can end at a final newline (`$` matches before it);
//! bracket spacing keeps that quirk, as the JS does ("word\n(two words)" gets a space before the bracket); the other
//! end-anchored patterns here read the same either way.
use crate::edit::Edit;
use crate::provenance::Trace;
use crate::spell::Spell;
use fancy_regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{LazyLock, OnceLock};

/// The ten switches (rules_new.RULES). Flag 9 (capitals) is not one of them: it stays off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    pub bracket: bool,
    pub title: bool,
    pub overreg: bool,
    pub gate_cap: bool,
    pub gate_an: bool,
    pub gate_repeat: bool,
    pub gate_comma: bool,
    pub semi: bool,
    pub split: bool,
    pub too: bool,
    /// "im" -> "I'm", "dont" -> "don't" ... (rule id "contractions-missing-apostrophe"), a pre edit
    pub contractions_missing_apostrophe: bool,
    /// The table phrases.json, one switch per list
    pub phrases: bool,
    pub name_capitals: bool,
    /// A doubled closed-class word is dropped (on by default)
    pub dup: bool,
    /// "that" -> "than" after a comparative (on by default)
    pub than: bool,
    /// The spelling-dialect fix (dialect_fix), the last text step. On by default; the writer can turn it off.
    pub spelling_dialect: bool,
    /// The comma before the last "and" of a list (oxford): always, or never. Both off by default; the writer picks one in Settings.
    pub oxford_comma: bool,
    pub no_oxford_comma: bool,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { dup: DUP_DEFAULT, than: THAN_DEFAULT, ..Rules::all(true) }
    }
}

/// The defaults of dup and than, as in rules_new.RULES.
const DUP_DEFAULT: bool = true;
const THAN_DEFAULT: bool = true;

impl Rules {
    /// The switches the rule toggles give (rules.json's ids: bracket, title, overreg, gate-cap, gate-an, gate-repeat, gate-comma, semi, split, too, dup, than).
    pub fn of(sw: &crate::rules::Sw) -> Rules {
        Rules { bracket: sw.bracket, title: sw.title, overreg: sw.overreg, gate_cap: sw.gate_cap, gate_an: sw.gate_an, gate_repeat: sw.gate_repeat,
                gate_comma: sw.gate_comma, semi: sw.semi, split: sw.split, too: sw.too, contractions_missing_apostrophe: sw.contractions_missing_apostrophe && sw.contractions, // the older toggle "contractions" is its parent
                dup: sw.dup, than: sw.than, phrases: sw.phrases, name_capitals: sw.name_capitals,
                spelling_dialect: sw.spelling_dialect, oxford_comma: sw.oxford_comma, no_oxford_comma: sw.no_oxford_comma }
    }

    pub fn all(on: bool) -> Rules {
        Rules { bracket: on, title: on, overreg: on, gate_cap: on, gate_an: on, gate_repeat: on, gate_comma: on, semi: on, split: on, too: on, contractions_missing_apostrophe: on, dup: on, than: on, phrases: on, name_capitals: on, spelling_dialect: on, oxford_comma: false, no_oxford_comma: false }
    }

    /// rules_new.only: exactly these on (tests and scoring).
    pub fn only(names: &[&str]) -> Rules {
        let mut r = Rules::all(false);
        for n in names {
            match *n {
                "bracket" => r.bracket = true,
                "title" => r.title = true,
                "overreg" => r.overreg = true,
                "gate_cap" => r.gate_cap = true,
                "gate_an" => r.gate_an = true,
                "gate_repeat" => r.gate_repeat = true,
                "gate_comma" => r.gate_comma = true,
                "semi" => r.semi = true,
                "split" => r.split = true,
                "too" => r.too = true,
                "contractions_missing_apostrophe" => r.contractions_missing_apostrophe = true,
                "phrases" => r.phrases = true,
                "name_capitals" => r.name_capitals = true,
                "dup" => r.dup = true,
                "than" => r.than = true,
                "spelling_dialect" => r.spelling_dialect = true,
                "oxford_comma" => r.oxford_comma = true,
                "no_oxford_comma" => r.no_oxford_comma = true,
                other => panic!("no such rule: {other}"),
            }
        }
        r
    }
}

/// What the rules know of the language: the dictionary and web counts (spelling.json) and the verb list's word -> base forms.
pub struct Lang<'a> {
    pub spell: &'a Spell,
    pub bases: &'a HashMap<String, HashSet<String>>,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad built-in pattern {pattern}: {e}"))
}

/// Byte offset -> character index, for a text the regexes read.
struct Idx(Vec<usize>);

impl Idx {
    fn new(t: &str) -> Idx {
        let mut v = vec![0; t.len() + 1];
        for (n, (b, c)) in t.char_indices().enumerate() {
            v[b..b + c.len_utf8()].fill(n);
        }
        v[t.len()] = t.chars().count();
        Idx(v)
    }
    fn at(&self, byte: usize) -> usize {
        self.0[byte]
    }
}

fn chars_str(c: &[char]) -> String {
    c.iter().collect()
}

const WC: &str = r"\p{L}\p{N}_"; // Python's \w
static CODE_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)\(\)|(?<![=!<>])=(?![=>])|;[ \t]*$")); // two of these: the text is code
static MASK: LazyLock<Regex> = LazyLock::new(|| re(r"`[^`\n]*`|\S*(?:://|www\.|/|@)\S*")); // inline code, URLs, paths, emails

/// How many code-like tokens ("()", "=", ";" at a line's end) the text holds.
fn code_tokens(text: &str) -> usize {
    CODE_TOKEN.find_iter(text).flatten().count()
}

/// The text with inline code, links, paths and addresses turned into NULs, one per character (so positions are the text's).
fn masked(text: &str) -> String {
    MASK.replace_all(text, |c: &fancy_regex::Captures<'_, str>| "\0".repeat(c[0].chars().count())).into_owned()
}

// ---------------------------------------------------------------------------------------------- bracket spacing
static PAIR: LazyLock<Regex> = LazyLock::new(|| re(r"\(([^()\n]*)\)"));
static GLUED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[{WC}.]*[{WC}]$"))); // the word touching "(": "obj.method", "my_func", "foo"
const CODE_WORDS: [&str; 7] = ["foo", "bar", "baz", "print", "println", "printf", "echo"]; // code-looking heads: print("hello world"), foo(bar baz)
const QUOTES: [char; 6] = ['"', '\'', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}'];
static HEAD_WORD: LazyLock<Regex> =LazyLock::new(|| re(r"^\p{L}+(?:['’-]\p{L}+)*$"));
static SENTENCE_END_INSIDE: LazyLock<Regex> = LazyLock::new(|| re(r"[.!?](?:\s|$)"));

/// A space before "(" when a letter comes right before it, and after ")" when a letter follows, for a bracket that holds a phrase of
/// 2 or more words (at least two of 2+ letters) and closes in the same sentence. Not `word(s)`, `f(x)`, `(s)he`, `:)`, `1)`, URLs,
/// inline code, [x] / {x}, nor text with 2 or more code-like tokens.
pub fn bracket_space(text: &str) -> String {
    if code_tokens(text) >= 2 || !text.contains('(') {
        return text.to_string();
    }
    let m = masked(text);
    let (idx, mchars) = (Idx::new(&m), m.chars().collect::<Vec<_>>());
    let mut adds = Vec::new();
    for c in PAIR.captures_iter(&m).flatten() {
        let (whole, inner) = (c.get(0).unwrap(), c.get(1).unwrap().as_str());
        let words = inner.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count(); // "XML-like" is one word
        let long_runs = inner.split(|ch: char| !ch.is_alphabetic()).filter(|r| r.chars().count() >= 2).count();
        if words < 2 || long_runs < 2 || SENTENCE_END_INSIDE.is_match(inner).unwrap_or(false)
            || inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) { // "( u might know)": the writer's own bracket style
            continue;
        }
        let (s, e) = (idx.at(whole.start()), idx.at(whole.end()));
        let glued = GLUED.find(&chars_str(&mchars[..s])).ok().flatten().map(|g| g.as_str().to_string());
        if inner.starts_with(QUOTES) || glued.is_some_and(|g| g.contains(['.', '_']) || g.as_bytes().windows(2).any(|p| p[0].is_ascii_lowercase() && p[1].is_ascii_uppercase()) || CODE_WORDS.contains(&g.to_lowercase().as_str())) {
            continue; // pasted code: print("a b"), obj.f(a b)
        }
        // Python's `\S+$` (as the JS keeps it): `$` also matches before one final newline, so "word\n(two words)" reads "word"
        let head = if s > 0 && mchars[s - 1] == '\n' { &mchars[..s - 1] } else { &mchars[..s] };
        let mut before: Vec<char> = head.iter().rev().take_while(|ch| !ch.is_whitespace()).copied().collect();
        before.reverse();
        if !before.is_empty() && HEAD_WORD.is_match(&chars_str(&before)).unwrap_or(false) {
            adds.push(s);
        }
        if e < mchars.len() && mchars[e].is_alphabetic() {
            adds.push(e);
        }
    }
    let mut chars: Vec<char> = text.chars().collect();
    adds.sort_unstable_by(|a, b| b.cmp(a));
    for p in adds {
        chars.insert(p, ' ');
    }
    chars_str(&chars)
}

// ---------------------------------------------------------------------------------------------- title abbreviations
static TITLE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}.'’@#/-])(dr|mr|mrs|ms)(\.?)(?=[ \t]+(\p{{L}}[{WC}'’-]*))")));
const BEFORE_NOT: [&str; 23] = ["the", "a", "an", "my", "your", "his", "her", "our", "their", "this", "that", "each", "every", "some", "any", "no", "few",
    "several", "many", "couple", "of", "per", "than"]; // "the dr said", "a few ms longer"
const MS_PRODUCTS: [&str; 14] = ["word", "teams", "excel", "powerpoint", "paint", "office", "edge", "outlook", "access", "project", "visio", "onenote", "store",
    "defender"]; // "ms Word" is Microsoft Word
const FUNCTION: &str ="a an the and or but so if of in on at to for with from by as is are was were be been am do does did have has had will would \
    can could should may might must not no yes this that these those it its i you he she we they me him her us them my your his our their who \
    what when where why how which then than there here just also very too more most much many some any all one two three";

fn capitalize(w: &str) -> String {
    let mut c = w.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect())
}

fn listed(list: &str, n: &str) -> bool {
    list.split(' ').any(|w| w == n)
}

/// The word after a title: a capitalized word, or a lowercase one the dictionary knows only as a name or not at all ("johnson").
fn name_like(lang: &Lang, w: &str) -> bool {
    if w.starts_with(char::is_uppercase) {
        return true;
    }
    let lw = w.to_lowercase();
    if w.is_empty() || !w.chars().all(char::is_alphabetic) || listed(FUNCTION, &lw) || lang.bases.contains_key(&lw) {
        return false;
    }
    !lang.spell.known(&lw) || lang.spell.has_exact(&capitalize(w))
}

/// dr / mr / mrs / ms -> Dr. / Mr. / Mrs. / Ms. before a name-like word, in text where the writer used capitals (`src`: lower_guard keeps an
/// all-lowercase text as it is). Not after "the", "my", "a few", a number; not before a verb or a function word. The name's own capital is
/// not added here.
pub fn title_abbrev(lang: &Lang, src: &str, text: &str) -> String {
    if !src.chars().any(char::is_uppercase) {
        return text.to_string();
    }
    let (mut out, mut at) = (String::new(), 0);
    for c in TITLE.captures_iter(text).flatten() {
        let whole = c.get(0).unwrap();
        let prev = text[..whole.start()].split_whitespace().last().unwrap_or("").trim_matches(&['.', ',', ';', ':', '!', '?', '"', '\'', '(', ')'][..]).to_lowercase();
        let (title, name) = (c.get(1).unwrap().as_str(), c.get(3).unwrap().as_str());
        if BEFORE_NOT.contains(&prev.as_str()) || prev.chars().any(char::is_numeric) || !name_like(lang, name)
            || title.eq_ignore_ascii_case("ms") && MS_PRODUCTS.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        out += &text[at..whole.start()];
        out += &capitalize(c.get(1).unwrap().as_str());
        out += ".";
        at = whole.end();
    }
    out + &text[at..]
}

// ---------------------------------------------------------------------------------------------- over-regularized forms
const AUX: [&str; 19] = ["have", "has", "had", "having", "been", "be", "being", "is", "are", "was", "were", "am", "get", "gets", "got", "'ve", "'d", "ve", "d"];
static WORD_BARE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}@#/\\.'’:=<>`$\&+\~-])([A-Za-z]+)(?![{WC}'’@/\\-])")));
static PREV_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[{WC}']+")));
static AFTER_WORD: LazyLock<Regex> = LazyLock::new(|| re(r#"[^.!?"'(\s]\s*$"#));
static TABLE: LazyLock<HashMap<String, (String, String, String)>> = LazyLock::new(irregular_table);

/// The word (lowercase) is an irregular verb or noun with a regular ending: spell.py irregular().
pub fn in_irregular_table(w: &str) -> bool {
    TABLE.contains_key(w)
}

/// The wrong -ed forms a learner writes for an irregular verb: "layed", "runned", "teached", "taked".
fn regular_forms(base: &str) -> HashSet<String> {
    let mut forms = HashSet::from([format!("{base}ed")]);
    let c: Vec<char> = base.chars().collect();
    let n = c.len();
    if let Some(stem) = base.strip_suffix('e') {
        forms.insert(format!("{base}d"));
        forms.insert(format!("{stem}ed"));
    }
    if n >= 2 && c[n - 1] == 'y' && !"aeiou".contains(c[n - 2]) {
        forms.insert(format!("{}ied", &base[..base.len() - 1]));
    }
    if n >= 3 && !"aeiou".contains(c[n - 3]) && "aeiou".contains(c[n - 2]) && !"aeiouwxy".contains(c[n - 1]) {
        forms.insert(format!("{base}{}ed", c[n - 1]));
    }
    forms
}

/// {wrong form: (right past, right participle, base)} for verbs, {wrong: the right plural three times} for nouns, from irregulars.json.
fn irregular_table() -> HashMap<String, (String, String, String)> {
    let data: serde_json::Value = serde_json::from_str(include_str!("../../../shared/irregulars.json")).expect("irregulars.json");
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let mut table = HashMap::new();
    for row in data["verbs"].as_array().into_iter().flatten() {
        let (base, past, pp) = (text(&row[0]), text(&row[1]), text(&row[2]));
        if base == "be" {
            continue;
        }
        for wrong in regular_forms(&base) {
            table.entry(wrong).or_insert((past.clone(), pp.clone(), base.clone()));
        }
    }
    for row in data["nouns"].as_array().into_iter().flatten() {
        let (sg, pl) = (text(&row[0]), text(&row[1]));
        for wrong in [format!("{sg}s"), format!("{sg}es")] {
            table.entry(wrong).or_insert((pl.clone(), pl.clone(), pl.clone()));
        }
    }
    table
}

fn keep_case(word: &str, right: &str) -> String {
    if word.chars().count() > 1 && word.chars().all(|c| !c.is_lowercase()) {
        right.to_uppercase()
    } else if word.starts_with(char::is_uppercase) {
        capitalize(right)
    } else {
        right.to_string()
    }
}

// As in rules_new.py verb_forms: "he/she/it don't" -> "doesn't" (the pronoun right before it; the
// writer's capitals and apostrophe kept: "dont" -> "doesnt"), and "I/you/we/they/he/she seen" -> "saw" unless have, has, had, having or a be form
// comes before the pronoun ("Have you seen", "Was he seen"); "the man I seen" -> "the man I saw". Not inside backticks.
static DONT: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?i)(?<![{WC}'’])(?:he|she|it)[ \t]+(don(['’]?)t)(?![{WC}'’])")));
static SEEN: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?i)(?<![{WC}'’])(?:i|you|we|they|he|she)[ \t]+(seen)(?![{WC}'’])")));
static ANY_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[{WC}'’]+")));
const SEEN_NOT: [&str; 12] = ["have", "has", "had", "having", "am", "is", "are", "was", "were", "be", "been", "being"];

/// rules_new.py verb_forms (see above).
fn verb_forms(text: &str) -> String {
    let swap = |t: &str, c: &fancy_regex::Captures<'_, str>, right: &str| -> String {
        let (all, word) = (c.get(0).unwrap(), c.get(1).unwrap());
        if t[..all.start()].matches('`').count() % 2 == 1 {
            all.as_str().to_string()
        } else {
            format!("{}{}", &t[all.start()..word.start()], keep_case(word.as_str(), right))
        }
    };
    let replace = |t: &str, pattern: &Regex, f: &dyn Fn(&fancy_regex::Captures<'_, str>) -> String| -> String {
        let (mut out, mut at) = (String::new(), 0);
        for c in pattern.captures_iter(t).flatten() {
            let m = c.get(0).unwrap();
            out += &t[at..m.start()];
            out += &f(&c);
            at = m.end();
        }
        out + &t[at..]
    };
    let out = replace(text, &DONT, &|c| swap(text, c, &format!("doesn{}t", &c[2])));
    replace(&out, &SEEN, &|c| {
        let before = &out[..c.get(0).unwrap().start()];
        let prev = ANY_WORD.find_iter(before).flatten().last().map_or(String::new(), |p| p.as_str().to_lowercase());
        if SEEN_NOT.contains(&prev.as_str()) || ["'ve", "’ve", "'d", "’d"].iter().any(|x| prev.ends_with(x)) { c[0].to_string() } else { swap(&out, c, "saw") }
    })
}

// The words irregular_form looks past ("have you ever finded") and the ones a base form follows ("did he goed", "will taked")
const PASSED: [&str; 14] = ["never", "ever", "already", "just", "always", "not", "also", "even", "only", "really", "still", "often", "almost", "all"];
const SUBJECTS: [&str; 7] = ["i", "you", "he", "she", "it", "we", "they"];
const BASE_AFTER: [&str; 24] = ["do", "does", "did", "don't", "doesn't", "didn't", "dont", "doesnt", "didnt", "can", "could", "will", "would", "shall", "should", "must", "may", "might",
    "can't", "won't", "cannot", "couldn't", "wouldn't", "shouldn't"];

/// The form of an irregular verb (past, participle, base) that fits after `before`: the participle after have / be / get, the base form after do / did, a modal
/// or "to", else the past. rules_new.py irregular_form.
fn irregular_form<'a>(before: &str, (past, pp, base): &'a (String, String, String)) -> &'a str {
    let clause = before.rsplit(['.', ',', ';', ':', '!', '?', '(', ')', '"', '\n']).next().unwrap_or("").to_lowercase().replace('’', "'");
    let mut subject = false;
    for w in PREV_WORD.find_iter(&clause).flatten().map(|m| m.as_str()).collect::<Vec<_>>().into_iter().rev().take(4) {
        let tail = w.rsplit_once('\'').map(|(_, t)| t);
        if BASE_AFTER.contains(&w) || !subject && (w == "to" || w == "let's" || tail == Some("ll")) {
            return base;
        }
        if AUX.contains(&w) || matches!(tail, Some("ve" | "d" | "s" | "re" | "m")) {
            return if !subject || ["have", "has", "had"].contains(&w) { pp } else { past };
        }
        if SUBJECTS.contains(&w) && !subject {
            subject = true;
        } else if !PASSED.contains(&w) {
            break;
        }
    }
    past
}

/// The words of `src` in the table of irregular forms, fixed before the models' and the spelling layer's edits ("catched" -> "caught", not "cached").
fn irregular_edits(lang: &Lang, m: &str, idx: &Idx) -> Vec<Edit> {
    WORD_BARE.find_iter(m).flatten().filter_map(|w| {
        let fixed = over_regular_word(lang, m, w.start(), w.as_str())?;
        TABLE.contains_key(&w.as_str().to_lowercase()).then(|| Edit { start: idx.at(w.start()), end: idx.at(w.end()), replacement: fixed })
    }).collect()
}

/// An over-regularized irregular form -> the right form, only when the word is not in the dictionary and the right form is. Verbs with
/// different past and participle: the participle after have / be / get, else the past. Also the productive plural: consonant + "ys" -> "ies".
pub fn over_regular(lang: &Lang, text: &str) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for m in WORD_BARE.find_iter(text).flatten() {
        if let Some(right) = over_regular_word(lang, text, m.start(), m.as_str()) {
            out += &text[at..m.start()];
            out += &right;
            at = m.end();
        }
    }
    verb_forms(&(out + &text[at..]))
}

/// over_regular for the word `w` at byte `start` of `text`: its right form, if it is an over-regularized one.
fn over_regular_word(lang: &Lang, text: &str, start: usize, w: &str) -> Option<String> {
    let lw = w.to_lowercase();
    let title = w.starts_with(|c: char| c.is_ascii_uppercase()) && w[1..].chars().all(|c| c.is_ascii_lowercase());
    let lower = w.chars().all(|c| c.is_ascii_lowercase());
    let before = &text[..start];
    if !(lower || title) || lang.spell.known(&lw) || before.matches('`').count() % 2 == 1 {
        return None;
    }
    if title && AFTER_WORD.is_match(before).unwrap_or(false) { // a name in mid-sentence ("Sayd")
        return None;
    }
    let right = if let Some(forms) = TABLE.get(&lw) {
        irregular_form(before, forms).to_string()
    } else if lower && lw.len() > 3 && lw.ends_with("ys") && !"aeiouy".contains(&lw[lw.len() - 3..lw.len() - 2]) && lang.spell.known(&lw[..lw.len() - 1]) {
        format!("{}ies", &lw[..lw.len() - 2])
    } else {
        return None;
    };
    lang.spell.known(&right).then(|| keep_case(w, &right))
}

/// The text rules (title, bracket, overreg: the order Python runs them in, then the spelling dialect) on the final text `out` of the writer's text `src`.
/// `dialect`: the writer's spelling dialect ("us", "uk", "ca", "au").
pub fn apply_text(rules: &Rules, lang: &Lang, src: &str, out: &str, dialect: &str) -> String {
    apply_text_traced(rules, lang, src, out, dialect, &mut Trace::new(out))
}

/// `apply_text`, each rule's change a step of `trace` (of `out`) under the rule's id (provenance.rs).
pub fn apply_text_traced(rules: &Rules, lang: &Lang, src: &str, out: &str, dialect: &str, trace: &mut Trace) -> String {
    let mut out = out.to_string();
    if rules.title {
        out = title_abbrev(lang, src, &out);
        trace.step(&out, Some("title"));
    }
    if rules.bracket {
        out = bracket_space(&out);
        trace.step(&out, Some("bracket"));
    }
    if rules.overreg {
        out = over_regular(lang, &out);
        trace.step(&out, Some("overreg"));
    }
    if rules.gate_an && code_tokens(&out) < 2 {
        out = articles(lang, &out);
        trace.step(&out, Some("gate-an"));
    }
    for (on, always, id) in [(rules.oxford_comma, true, "oxford-comma"), (rules.no_oxford_comma, false, "no-oxford-comma")] {
        if on && code_tokens(&out) < 2 {
            out = oxford(&out, always);
            trace.step(&out, Some(id));
        }
    }
    if rules.spelling_dialect {
        out = dialect_fix(rules, &out, dialect);
        trace.step(&out, Some("spelling-dialect"));
    }
    out
}

/// nitpicky_model/oxford.py fix: the comma before the last "and" or "or" of a list (always), or none. The word lists are "oxford" in phrases.json.
pub fn oxford(text: &str, always: bool) -> String {
    let (mut out, mut last) = (String::new(), 0);
    for c in OXFORD_CONJ.captures_iter(text).flatten() {
        let (Some(m), Some(comma)) = (c.get(0), c.get(1)) else { continue };
        if comma.as_str().is_empty() != always || !in_list(text, m.start(), m.end(), always) {
            continue;
        }
        out += &text[last..m.start()];
        out += if always { "," } else { "" };
        last = comma.end();
    }
    out + &text[last..]
}

static OXFORD: LazyLock<HashMap<String, HashSet<String>>> = LazyLock::new(|| {
    lists().oxford.into_iter().map(|(k, v)| { let sep = if k == "pairs" { ',' } else { ' ' }; let set = v.split(sep).map(str::to_string).collect(); (k, set) }).collect()
});
static OXFORD_CONJ: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(,?) (?:and|or) (?=[{WC}])")));
static LIST_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{N}]+(?:['.-][\p{L}\p{N}]+)*"));
const LIST_STOPS: &str = ".;:!?()[]{}\"“”\n—–/|*`";

/// oxford.py in_list: whether text[start..end], " and " or " or " with or without its comma, stands before the last of three or more short items.
fn in_list(text: &str, start: usize, end: usize, always: bool) -> bool {
    let has = |w: &str, sets: &[&str]| sets.iter().any(|s| OXFORD[*s].contains(w));
    let any = |ws: &[String], sets: &[&str]| ws.iter().any(|w| has(w, sets));
    let words = |s: &str| -> Vec<String> { LIST_WORD.find_iter(&s.replace('’', "'")).flatten().map(|m| m.as_str().to_string()).collect() };
    let low = |s: &str| -> Vec<String> { words(s).iter().map(|w| w.to_lowercase()).collect() };
    let upper = |w: &str| w.chars().next().is_some_and(char::is_uppercase);
    let digit = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
    let stops = |c: char| LIST_STOPS.contains(c);
    let from = text[..start].char_indices().rev().nth(399).map_or(0, |(i, _)| i);
    let before = &text[from..start];
    let Some(comma) = before.rfind(',') else { return false };
    let Some(said) = before[comma + 1..].strip_prefix(' ') else { return false };
    if said.is_empty() || said.contains(stops) || said.trim() != said || said.split(' ').count() > 4 {
        return false;
    }
    // Up to eight words after it, and the comma that may follow
    let after = &text[end..];
    let (mut at, mut n) = (0, 0);
    while n < 8 {
        let len = after[at..].find(|c: char| c.is_whitespace() || c == ',' || stops(c)).unwrap_or(after.len() - at);
        if len == 0 {
            break;
        }
        at += len;
        n += 1;
        if !after[at..].starts_with(' ') {
            break;
        }
        at += 1;
    }
    let (tail, tail_comma) = (&after[..at], after[at..].starts_with(','));
    let head = &before[..comma];
    let head = head.rfind(stops).map_or(head, |i| &head[i + head[i..].chars().next().map_or(0, char::len_utf8)..]);
    let parts: Vec<&str> = head.split(", ").collect();
    let near = parts[parts.len() - 1];
    let (item, prev, last, first) = (words(said), words(near), words(tail), low(parts[0]));
    if item.is_empty() || prev.is_empty() || last.is_empty() || first.is_empty() || item.len() > 4 {
        return false;
    }
    let middle: Vec<Vec<String>> = parts[1..].iter().map(|p| low(p)).collect();
    let (li, lp, ll) = (low(said), low(near), low(tail));
    let many = parts.len() > 1 && middle.iter().all(|p| p.len() <= 4); // four items or more: surely a list
    let (a, b, second) = (li[0].as_str(), ll[0].as_str(), ll.get(1).map_or("", String::as_str));
    let (end1, prev1, prev_up) = (li[li.len() - 1].as_str(), lp[lp.len() - 1].as_str(), upper(&prev[prev.len() - 1]));
    let and_or = |ws: &[String]| ws.iter().any(|w| w == "and" || w == "or");
    let lp_has = |w: &str| lp.iter().any(|x| x == w);
    // What follows is a clause, or the list goes on
    if has(b, &["subject", "links", "finite"]) && !(b == "i" && upper(&item[0]) && prev_up) { // "Tom, Mary and I"
        return false;
    }
    if has(b, &["preps"]) && a != b || has(b, &["goes_on"]) || b == "so" && !(many && matches!(second, "on" | "forth")) {
        return false;
    }
    if second == "that" || !many && has(second, &["finite", "subject"]) && !has(second, &["plural_verbs"]) {
        return false;
    }
    let upto = ll.len().min(if many { 2 } else { 4 });
    if and_or(&ll[1.min(upto)..upto]) || and_or(&li) || and_or(&lp[lp.len().saturating_sub(3)..]) || tail_comma && ll.len() <= 4 {
        return false;
    }
    // The item before it is no item: a clause, an opening word, a phrase, half of a pair ("bread and butter"), a date
    if has(a, &["subject", "links", "finite"]) || any(&li, &["clause"]) {
        return false;
    }
    if has(a, &["preps", "openers"]) && a != b && !lp_has(a) || has(&format!("{end1} {b}"), &["pairs"]) || matches!(end1, "go" | "come" | "try" | "sure") {
        return false;
    }
    if said.contains(|c: char| c.is_ascii_digit()) && (digit(a) || digit(prev1) || has(prev1, &["months"]) || any(&li, &["months"])) {
        return false;
    }
    if has(end1, &["months"]) && !has(prev1, &["months"]) {
        return false;
    }
    if middle.iter().any(|p| p.len() == 2 && p[0] == "of" && p[1] == "course" || p.len() == 1 && (has(&p[0], &["openers"]) || p[0].ends_with("ly"))) { // "what, exactly, ham and eggs"
        return false;
    }
    if any(&li, &["objects"]) && !any(&lp, &["objects"]) {
        return false;
    }
    // The items don't match each other
    if (has(a, &["numbers"]) || has(b, &["numbers"])) && !(many || has(a, &["numbers"]) && has(&lp[0], &["numbers"])) {
        return false;
    }
    if !many {
        if matches!(b, "his" | "her" | "their" | "its") && !has(a, &["dets"]) || matches!(a, "never" | "not" | "very") || a != b && has(&lp[0], &["preps"]) && parts.len() > 1 {
            return false;
        }
        if any(&li[1..], &["preps"]) || has(a, &["dets"]) && !(has(b, &["dets"]) && any(&lp, &["dets"])) {
            return false;
        }
        if any(&lp[lp.len().saturating_sub(5)..], &["few"]) || matches!(a, "a" | "an" | "my") && prev1.ends_with('s') && !lp_has(a) { // "two pets, a cat and a dog"
            return false;
        }
    }
    if matches!(b, "more" | "less" | "most") && !lp.iter().any(|w| matches!(w.as_str(), "more" | "less" | "most") || w.ends_with("er")) {
        return false;
    }
    if ["ing", "ly"].iter().any(|e| a.ends_with(e) && a.chars().count() > 4 && !lp.iter().any(|w| w.ends_with(e))) { // "He smiled, laughing and waving"
        return false;
    }
    // Names after a common noun explain it ("my sisters, Anna and Beth"); a name and its verb ("a day later, Tom closed the shop and left")
    if upper(&item[0]) && !prev_up && (upper(&last[0]) || item.len() > 1 && !upper(&item[1])) {
        return false;
    }
    if !always && upper(&last[0]) && !upper(&item[0]) {
        return false;
    }
    // An opening phrase before the list ("On Monday, John and Mary"), unless it has its own subject ("At the store we bought eggs, milk and bread")
    if parts.len() == 1 {
        let f = first[0].as_str();
        let opens = has(f, &["openers", "preps", "links", "months"]) || f.ends_with("ly") || f.ends_with("ing") && f != "bring" && !a.ends_with("ing");
        if opens && (has(f, &["conditions"]) || !any(&first[1..], &["subject"])) || first.len() == 1 && f == "please" {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------- spelling dialect
/// shared/dialect.json: {dialect: {a spelling the dialect doesn't use: its own form}} (built from SCOWL by dialect_build.py).
// dialect.json is made from the spelling variants of the SCOWL database (Copyright 2000-2026 by Kevin Atkinson; permission to use, copy,
// modify, distribute and sell it, or word lists made from it, is granted provided the copyright notice stays with it). The notice is
// extension/public/NOTICE-SCOWL.txt, which the extension build and the desktop setup (desktop/setup/scripts/build-setup.mjs) carry.
static DIALECT_TABLE: LazyLock<HashMap<String, HashMap<String, String>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../shared/dialect.json")).unwrap_or_else(|e| panic!("dialect.json: {e}")));
static DIALECT_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}@#/.\\-])[a-z]+(?:['’]s)?(?![{WC}@/\\-]|['’][{WC}]|\.[{WC}])")));

/// nitpicky_model/dialect.py fix: every lowercase word the dialect doesn't use gets the dialect's own form (not in inline code, links, paths or
/// e-mails, nor in hyphenated words); nothing for a dialect with no table (e.g. "any"), or with the switch off.
pub fn dialect_fix(rules: &Rules, text: &str, dialect: &str) -> String {
    let Some(table) = DIALECT_TABLE.get(dialect).filter(|_| rules.spelling_dialect && code_tokens(text) < 2) else { return text.to_string() };
    let m = masked(text);
    let idx = Idx::new(&m);
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut last) = (String::new(), 0);
    for c in DIALECT_TOKEN.find_iter(&m).flatten() {
        let Some(new) = table.get(&c.as_str().replace('’', "'")) else { continue };
        let (a, b) = (idx.at(c.start()), idx.at(c.end()));
        out.extend(&chars[last..a]);
        out += &if c.as_str().contains('’') { new.replace('\'', "’") } else { new.clone() };
        last = b;
    }
    out.extend(&chars[last..]);
    out
}

// ---------------------------------------------------------------------------------------------- gate (a): full sentence
static LIST_ITEM: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:[-*•–]|\d+[.)])\s"));
static MORE_THAN_ONE: LazyLock<Regex> = LazyLock::new(|| re(r#"[.!?]["')\]]*\s+\S"#));
static CHUNK_SPLIT: LazyLock<Regex> = LazyLock::new(|| re(r"[,;:–—]|\s-\s"));

/// The line of `text` that holds byte position `pos`.
pub fn line_at(text: &str, pos: usize) -> &str {
    let a = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    let b = text[pos..].find('\n').map_or(text.len(), |i| pos + i);
    &text[a..b]
}

/// Harper's paragraph test: a line of one sentence in which no comma-separated chunk is longer than 5 words is a label or list item.
pub fn reads_as_sentence(line: &str) -> bool {
    if LIST_ITEM.is_match(line).unwrap_or(false) {
        return false;
    }
    let body = line.trim();
    if MORE_THAN_ONE.is_match(body).unwrap_or(false) { // more than one sentence
        return true;
    }
    let long = |chunk: &str| chunk.split_whitespace().count() > 5;
    let mut at = 0;
    for m in CHUNK_SPLIT.find_iter(body).flatten() {
        if long(&body[at..m.start()]) {
            return true;
        }
        at = m.end();
    }
    long(&body[at..])
}

// ---------------------------------------------------------------------------------------------- gate (b): a / an by sound
const H_EITHER: [&str; 8] = ["histor", "hotel", "herb", "homage", "habitual", "heroic", "hysteri", "hereditary"]; // pronounced or not
const H_SILENT: [&str; 5] = ["hour", "honest", "honor", "honour", "heir"];
const YOO: [&str; 32] = ["uni", "unanim", "use", "usa", "usu", "uti", "ute", "uk", "ubiq", "ura", "uri", "uro", "usi", "uta", "eu", "ew", "one", "once", "uto", "ouij", "oaxa", "usb", "usc", "usd", "usp", "uss", "utc", "ufo", "uhf", "ucl", "url", "uv"]; // a "y" or "w" sound
const NOT_YOO: [&str; 7] = ["unin", "unim", "unid", "uniro", "onero", "euler", "ewok"];
const SPELLED: [&str; 9] = ["SUV", "HIV", "LED", "SOS", "SEO", "NYC", "MIT", "HOA", "FAA"]; // said letter by letter, though they could be words
const ONSETS: [&str; 14] = ["FL", "FR", "RH", "SC", "SH", "SK", "SL", "SM", "SN", "SP", "SQ", "SR", "ST", "SW"];

/// an 8, an 11, an 18 and an 18,000 ("18" is cut at the comma); 1100 and 1800 are said both ways.
fn number_a_an(digits: &str) -> Option<&'static str> {
    let teen = digits.starts_with("11") || digits.starts_with("18");
    if digits.starts_with('8') || digits.len() != 4 && digits.len() % 3 == 2 && teen {
        return Some("an");
    }
    if digits.len() == 4 && teen { None } else { Some("a") }
}

/// By the name of the first letter ("an FBI agent", "a US company"); None when the letters could be read as a word ("SAT", "NATO").
fn acronym_a_an(t: &str) -> Option<&'static str> {
    let first = t.chars().next()?;
    if "AEIO".contains(first) {
        return if t.len() > 2 && YOO.iter().any(|p| t.to_lowercase().starts_with(p)) { None } else { Some("an") };
    }
    if first == 'U' {
        return if t.len() < 6 { Some("a") } else { None };
    }
    if !"FHLMNRSX".contains(first) {
        return Some("a");
    }
    let vowel = |c: char| "AEIOUY".contains(c);
    let spelled = t.len() == 1 || SPELLED.contains(&t) || t != "SQL" && !t.contains(vowel) || !t[1..].starts_with(vowel) && !ONSETS.iter().any(|p| t.starts_with(p));
    if spelled { Some("an") } else { None }
}
static ALNUM_RUN: LazyLock<Regex> = LazyLock::new(|| re(r"^[A-Za-z0-9]+"));

/// "a" or "an" by the first sound of `word` (cut at the first non-alphanumeric character), or None when it is ambiguous: an acronym
/// (all capitals), a number, a single letter, or a word like "historic" / "herb" that people say both ways.
pub fn a_an(word: &str) -> Option<&'static str> {
    let tok = ALNUM_RUN.find(word).ok().flatten()?.as_str();
    if tok.starts_with(|c: char| c.is_ascii_digit()) {
        return number_a_an(&tok[..tok.find(|c: char| !c.is_ascii_digit()).unwrap_or(tok.len())]);
    }
    let caps = tok.find(|c: char| c.is_ascii_lowercase()).unwrap_or(tok.len());
    if tok.len() == 1 || caps == tok.len() || caps > 1 && tok.as_bytes()[1].is_ascii_uppercase() {
        return acronym_a_an(if tok.len() == 1 { tok.to_uppercase() } else { tok[..caps].to_string() }.as_str()); // "MRI", "MRIs", "MSc"
    }
    let b = tok.as_bytes();
    if b[0].is_ascii_lowercase() && !b[1].is_ascii_lowercase() { // "iPhone", "mRNA", "f1"
        return acronym_a_an(&tok[..1].to_uppercase());
    }
    let w = tok.to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| w.starts_with(p));
    let vowel = |c: char| "aeiouy".contains(c);
    if w.starts_with('x') && !w[1..].starts_with(vowel) { // "xbox"
        Some("an")
    } else if starts(&H_EITHER) || !w.chars().take_while(char::is_ascii_lowercase).any(vowel) { // "nth", "mr", "ssDNA"
        None
    } else if starts(&H_SILENT) {
        Some("an")
    } else if starts(&YOO) && !starts(&NOT_YOO) {
        Some("a")
    } else if "aeiou".contains(w.chars().next()?) {
        Some("an")
    } else {
        Some("a")
    }
}

static ARTICLE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r#"(?<![{WC}'’@\#/.*(\[$<&+=–—-])([Aa]n?) ["“'‘]?([A-Za-z0-9]+)(?=(.?))"#)));
static ARTICLE_WORDS: LazyLock<HashMap<String, HashSet<String>>> =
    LazyLock::new(|| lists().a_an.into_iter().map(|(k, v)| (k, v.split(' ').map(str::to_string).collect())).collect());

/// rules_new.py articles(): "a hour" -> "an hour", "an unique" -> "a unique" in the final text, where the sound is sure. Silent where the "a" may be a letter or a
/// slip for "and" ("a and b", "option a", "cats an dogs"), before a word the dictionary lacks, and in a line of another language.
pub fn articles(lang: &Lang, text: &str) -> String {
    let masked = MASK.replace_all(text, |c: &fancy_regex::Captures<'_, str>| "\0".repeat(c[0].len())).into_owned(); // as many bytes: the places are the text's own
    let has = |list: &str, w: &str| ARTICLE_WORDS[list].contains(w);
    let (mut out, mut last) = (String::new(), 0);
    for c in ARTICLE.captures_iter(&masked).flatten() {
        let (Some(art), Some(tok)) = (c.get(1), c.get(2)) else { continue };
        let (at, art, tok) = (art.start(), art.as_str(), tok.as_str());
        let (low, dash, before) = (tok.to_lowercase(), c.get(3).is_some_and(|m| m.as_str() == "-"), masked[..at].trim_end_matches(' '));
        let Some(want) = a_an(tok).filter(|w| *w != art.to_lowercase()) else { continue };
        let roman = low.trim_end_matches(|c: char| c.is_ascii_digit());
        if !roman.is_empty() && roman.chars().all(|c| "ivx".contains(c)) || has("either", &low) || !dash && (tok.len() == 1 || has("before", &low)) {
            continue;
        }
        let prev = before[before.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len()..].to_lowercase();
        if has("after", &prev) || art == "an" && has("slip", &prev) {
            continue;
        }
        let upper = |c: Option<char>| c.is_some_and(|c| c.is_ascii_uppercase());
        if art.starts_with('A') && (!before.is_empty() && !before.ends_with(['.', '!', '?', ':', '\n', '"', '“']) || upper(tok.chars().next()) && !upper(tok.chars().last())) {
            continue;
        }
        if tok.len() > 1 && tok[1..].bytes().all(|b| b.is_ascii_lowercase()) && tok.as_bytes()[0].is_ascii_alphabetic()
            && (!lang.spell.known(tok) || tok.len() > 3 && low.ends_with('s') && lang.spell.known(&low[..low.len() - 1])) { // a name nobody knows; "an dogs"
            continue;
        }
        let line = &text[text[..at].rfind('\n').map_or(0, |i| i + 1)..];
        if lang.spell.foreign_share(line.split('\n').next().unwrap_or(""), APOS_FOREIGN_SHARE) {
            continue;
        }
        out += &text[last..at];
        out += &art[..1];
        out += &want[1..];
        last = at + art.len();
    }
    out + &text[last..]
}

// ---------------------------------------------------------------------------------------------- gate (c): repeated words
/// determiners, prepositions, coordinating conjunctions, subject pronouns; never "that", "had", "so", "very"
pub const CLOSED_CLASS: [&str; 36] = ["the", "a", "an", "this", "these", "those", "my", "your", "his", "her", "our", "their", "its", "to", "of", "in", "on", "at",
    "for", "with", "from", "by", "as", "into", "about", "than", "and", "or", "but", "i", "you", "he", "she", "it", "we", "they"];
static WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}\p{N}]+(?:['’][\p{L}\p{N}]+)*"));

/// The lowercase word of an adjacent pair of equal words in `src` that the span [start, end] (characters) touches, else None.
pub fn repeated_dup(src: &str, start: usize, end: usize) -> Option<String> {
    let idx = Idx::new(src);
    let words: Vec<_> = WORDS.find_iter(src).flatten().collect();
    words.windows(2).find_map(|p| {
        let (a, b) = (&p[0], &p[1]);
        (a.as_str().to_lowercase() == b.as_str().to_lowercase() && idx.at(a.start()) <= end && start <= idx.at(b.end()) && src[a.end()..b.start()].trim().is_empty())
            .then(|| a.as_str().to_lowercase())
    })
}

/// Gate (c)'s veto: the edit removes BOTH copies of a repeated word that gate (c) holds back ("is is" -> ""): the model garbled the sentence.
pub fn drops_pair(src: &str, e: &Edit) -> bool {
    let Some(dup) = repeated_dup(src, e.start, e.end) else { return false };
    if CLOSED_CLASS.contains(&dup.as_str()) {
        return false;
    }
    let chars: Vec<char> = src.chars().collect();
    let (s, t) = (e.start.min(chars.len()), e.end.min(chars.len()));
    let low = |x: &str| WORDS.find_iter(x).flatten().map(|m| m.as_str().to_lowercase()).collect::<Vec<_>>();
    low(&chars_str(&chars[s..t])).iter().filter(|w| **w == dup).count() >= 2 && !low(&e.replacement).contains(&dup)
}

// ---------------------------------------------------------------------------------------------- gate (d): discourse markers
const MARKER_WORDS: &str = "however therefore moreover furthermore nevertheless nonetheless consequently meanwhile otherwise instead indeed additionally \
    similarly likewise nowadays besides notwithstanding finally firstly secondly thirdly lastly overall accordingly thus hence";
const MARKER_PHRASES: [&str; 18] = ["for example", "for instance", "in addition", "on the other hand", "that said", "in fact", "as a result", "of course",
    "in conclusion", "in contrast", "in short", "in summary", "by contrast", "above all", "after all", "at the same time", "in other words", "to sum up"];
static DISCOURSE: LazyLock<Regex> = LazyLock::new(|| {
    let mut markers: Vec<&str> = MARKER_WORDS.split(' ').chain(MARKER_PHRASES).collect();
    markers.sort_by_key(|m| std::cmp::Reverse(m.chars().count())); // stable, as Python's sorted
    let alt = markers.iter().map(|m| m.replace(' ', r"\s+")).collect::<Vec<_>>().join("|");
    re(&format!(r#"(?i)(?:^|[.!?]["')\]]*\s+)({alt}),(\s*)([A-Za-z']+)?"#))
});
const DETERMINERS: [&str; 25] = ["the", "a", "an", "his", "her", "this", "that", "these", "those", "my", "your", "our", "their", "its", "all", "some", "any",
    "no", "such", "what", "which", "each", "every", "both", "most"];
const PREPOSITIONS: &str = "in on at of for with by from to into over under about after before between through during without within among against across \
    since until upon off onto toward towards beside beyond despite per via";
const CONJUNCTIONS: [&str; 11] = ["and", "but", "or", "so", "yet", "nor", "if", "while", "although", "because", "whether"];
const ADJ_ADV: &str = "hard long big small little good bad well far often soon quickly slowly always never sometimes usually still even just only also \
    not very too so much many more less few better worse best worst high low old young new great";
const FINITE_VERBS: &str = "is are was were be been am has have had do does did can could will would should may might must shall seems seem remains \
    remain becomes become looks look gets get goes go comes come makes make takes take says say"; // a closed list: verb_bases() holds "people", "plan", "dog"
const LY_NOUNS: [&str; 13] = ["family", "july", "italy", "supply", "reply", "assembly", "butterfly", "anomaly", "monopoly", "ally", "belly", "jelly", "bully"];

/// Harper's part-of-speech test after a discourse marker: no comma when the next word is an adjective, adverb, adposition, coordinating
/// conjunction or verb ("However hard he tried"). "Besides" and "notwithstanding" before a determiner are prepositions.
pub fn comma_bad_after(marker: &str, next: Option<&str>) -> bool {
    let n = next.unwrap_or("").to_lowercase();
    let n = n.as_str();
    if n.is_empty() {
        return false;
    }
    if matches!(marker.to_lowercase().as_str(), "besides" | "notwithstanding") && DETERMINERS.contains(&n) {
        return true;
    }
    if DETERMINERS.contains(&n) {
        return false;
    }
    if marker.trim().contains(' ') {
        // a multi-word marker ("For example, many people") is a whole phrase: it never modifies the next word, so the adjective/adverb and -ly tests do not apply
        return listed(PREPOSITIONS, n) || CONJUNCTIONS.contains(&n) || listed(FINITE_VERBS, n);
    }
    listed(PREPOSITIONS, n) || CONJUNCTIONS.contains(&n) || listed(ADJ_ADV, n) || listed(FINITE_VERBS, n)
        || (n.ends_with("ly") && n.chars().count() > 4 && !LY_NOUNS.contains(&n))
}

// ---------------------------------------------------------------------------------------------- the edit gate
static NEXT_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*([A-Za-z0-9]\S*)"));

fn a_or_an(t: &str) -> bool {
    matches!(t.trim().to_lowercase().as_str(), "a" | "an")
}

/// True when one of the gates (b) (c) (d) says this edit (characters) of the sentence `src` is held back.
pub fn edit_gated(rules: &Rules, src: &str, e: &Edit) -> bool {
    let chars: Vec<char> = src.chars().collect();
    let (s, t) = (e.start.min(chars.len()), e.end.min(chars.len()));
    let (old, new) = (chars_str(&chars[s..t]), e.replacement.as_str());
    if rules.gate_an && a_or_an(&old) && a_or_an(new) && old.trim().to_lowercase() != new.trim().to_lowercase() {
        if let Some(c) = NEXT_WORD.captures(&chars_str(&chars[t..])).ok().flatten() {
            if a_an(c.get(1).unwrap().as_str()) != Some(new.trim().to_lowercase().as_str()) {
                return true;
            }
        }
    }
    if rules.gate_repeat && WORDS.find_iter(new).count() < WORDS.find_iter(&old).count() {
        if let Some(dup) = repeated_dup(src, e.start, e.end) {
            if !CLOSED_CLASS.contains(&dup.as_str()) {
                return true;
            }
        }
    }
    if rules.gate_comma && new.matches(',').count() > old.matches(',').count() {
        let full = format!("{}{new}{}", chars_str(&chars[..s]), chars_str(&chars[t..]));
        let idx = Idx::new(&full);
        for c in DISCOURSE.captures_iter(&full).flatten() {
            let marker = c.get(1).unwrap();
            let pos = idx.at(marker.end());
            let collapsed = marker.as_str().split_whitespace().collect::<Vec<_>>().join(" ");
            if e.start <= pos && pos < e.start + new.chars().count().max(1) && comma_bad_after(&collapsed, c.get(3).map(|m| m.as_str())) {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------- semi, split, too (edits inside merge)
static SEMI: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?i)(?<![{WC}'’@#/.-])([A-Za-z]+);(s|t|m|re|ve|ll|d)(?![{WC};'’@/-])")));
static SPLIT_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’@#/.-])[A-Za-z]+(?:['’][A-Za-z]+)?(?![{WC}'’@/-])")));
/// web count above which an unknown piece of a split word is taken as a real word
const SPLIT_WEB_MAX: f64 = 5.0;
const INFORMAL_PIECES: [&str; 13] = ["gon", "wan", "na", "ta", "ca", "wo", "ai", "lem", "gim", "dunno", "kinda", "sorta", "y'all"];

// Rule "contractions-missing-apostrophe" (rules_new.py contraction_edits): the apostrophe is the fix for "im" -> "Im", so it
// is a pre edit. Sure forms need no context; cant / wont / id / ill are also real words and need theirs (else silent).
const SURE_CONTRACTIONS: [(&str, &str); 31] = [("im", "I'm"), ("ive", "I've"), ("dont", "don't"), ("doesnt", "doesn't"), ("didnt", "didn't"), ("isnt", "isn't"),
    ("wasnt", "wasn't"), ("arent", "aren't"), ("werent", "weren't"), ("couldnt", "couldn't"), ("shouldnt", "shouldn't"), ("wouldnt", "wouldn't"),
    ("havent", "haven't"), ("hasnt", "hasn't"), ("hadnt", "hadn't"), ("youre", "you're"), ("theyre", "they're"), ("thats", "that's"), ("whats", "what's"),
    ("youve", "you've"), ("weve", "we've"), ("theyve", "they've"),
    // Misspelled negatives become the negative (Thorough made "dosent" "does")
    ("dosent", "doesn't"), ("dosnt", "doesn't"), ("doesent", "doesn't"), ("didint", "didn't"), ("dident", "didn't"), ("havnt", "haven't"), ("arnt", "aren't"),
    ("wernt", "weren't"), ("dnt", "don't")];
const CONTEXT_CONTRACTIONS: [(&str, &str); 4] = [("cant", "can't"), ("wont", "won't"), ("id", "I'd"), ("ill", "I'll")];
const APOS_FOREIGN_SHARE: f64 = 0.4; // stricter than the layers' quarter, so slang with a few unknown words keeps its fix
static CONTRACTION_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}@#/\\.'’-])[A-Za-z]+(?![{WC}'’/\\@-])"))); // not a piece of a path (/ or \)
static TITLE_BEFORE: LazyLock<Regex> = LazyLock::new(|| re(r"(?<![A-Za-z])(?:Mr|Mrs|Ms|Dr|Prof)\.?[ \t]+$")); // "Mr. Im", "Dr Ive": a name
static WORD_BEFORE: LazyLock<Regex> = LazyLock::new(|| re(r"([A-Za-z][A-Za-z']*)[ \t]+$"));
static PY_LETTERS: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z']+"));
const BE_FORMS: &str = "is was are were be been being am";
const NOT_BEFORE_CANT_MORE: &str = "as such what political religious empty pious mere sheer pure pompous hypocritical sanctimonious moral cant wont"; // "the cant of", "his wont"
const CANT_NEXT_EXTRA: &str = "even i you he she it we they"; // "I cant even", "why cant you"
const CLAUSE_BEFORE: &str = "and but so because if when then or yet while though although since cause cuz well yeah ok okay oh honestly anyway also now maybe perhaps \
    think hope guess bet say said sure suppose promise reckon thought"; // "I think ill go", "ok. id rather stay"
const NEXT_ID: &str = "like love rather better prefer hate appreciate suggest recommend say argue guess imagine bet have be never always probably definitely want need \
    go think assume expect hope ask";
const NEXT_ILL: &str = "be go see do have get take try let make tell call send give show find check say come meet just never always probably definitely also still wait \
    bring need keep think look ask text pay buy answer help stop leave write read remember handle fix pick grab order manage start share add post update miss \
    lose win sleep";

/// A Capitalized word that follows `before` is part of a name: `before` ends in a title (Mr, Mrs, Ms, Dr, Prof), or in a Capitalized word (not "I") that
/// is mid-sentence ("Anna Ive") or no dictionary word at a sentence start ("Jony Ive"). After a lowercase word ("yeah Im"), a stop or a dictionary word
/// at a sentence start ("Thanks Im done", "Hi Im Bob") it is not.
fn is_name_after(lang: &Lang, before: &str) -> bool {
    if TITLE_BEFORE.is_match(before).unwrap_or(false) {
        return true;
    }
    let Ok(Some(c)) = WORD_BEFORE.captures(before) else { return false };
    let Some(w) = c.get(1) else { return false };
    let rest = &w.as_str()[1..];
    if !w.as_str().starts_with(|c: char| c.is_ascii_uppercase()) || rest.chars().any(|c| c.is_ascii_uppercase()) || !rest.chars().any(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let head = &before[..w.start()];
    let trimmed = head.trim_end();
    let t = trimmed.trim_end_matches(['"', '\'', '“', '‘', '(']);
    let start = t.is_empty() || head[trimmed.len()..].contains('\n') || t.ends_with(['.', '!', '?']);
    !start || !lang.spell.known(w.as_str())
}

/// Edits for the switch contractions_missing_apostrophe over the masked sentence `m`. The first letter keeps its case; "I" is always a capital here
/// (an all-lowercase text is lowercased as a whole by the lower guard at the end of the merge).
fn contraction_edits(lang: &Lang, m: &str, idx: &Idx) -> Vec<Edit> {
    let mut out = Vec::new();
    for w in CONTRACTION_WORD.find_iter(m).flatten() {
        let word = w.as_str();
        let lw = word.to_lowercase();
        let sure = SURE_CONTRACTIONS.iter().find(|(k, _)| *k == lw);
        let context = CONTEXT_CONTRACTIONS.iter().find(|(k, _)| *k == lw);
        let Some(&(_, fixed)) = sure.or(context) else { continue };
        let after = &m[w.end()..];
        let mut rest = after.chars();
        if word.chars().count() > 1 && word.chars().all(|c| c.is_ascii_uppercase()) || (rest.next() == Some('.') && rest.next().is_some_and(|c| c.is_ascii_alphabetic())) {
            continue;
        }
        let before = &m[..w.start()];
        let spaced = after.trim_start_matches([' ', '\t']);
        let nw: String = if spaced.len() < after.len() { spaced.chars().take_while(|c| c.is_ascii_alphabetic() || *c == '\'').collect() } else { String::new() };
        let upper = |s: &str| s.starts_with(|c: char| c.is_ascii_uppercase());
        if upper(word) && sure.is_some() && is_name_after(lang, before) { // "Mr. Im", "Jony Ive"; casual "yeah Im" is not
            continue;
        }
        if lw == "im" && (after.trim_start().starts_with(['=', '(', '[']) || (upper(&nw) && nw != "I")) { // "im = Image.open(x)", "Im Wald"
            continue;
        }
        if context.is_some() {
            let trimmed = before.trim_end();
            let t = trimmed.trim_end_matches(['"', '\'', '“', '‘', '(']);
            let start = t.is_empty() || before[trimmed.len()..].contains('\n') || t.ends_with(['.', '!', '?']);
            let prev = if start { String::new() } else { PY_LETTERS.find_iter(before).flatten().last().map_or(String::new(), |p| p.as_str().to_lowercase()) };
            if upper(word) && !start { // a name in mid-sentence ("Ill Bethencourt")
                continue;
            }
            let n = nw.to_lowercase();
            let ok = if lw == "cant" || lw == "wont" {
                let barred = DETERMINERS.contains(&prev.as_str()) || listed(PREPOSITIONS, &prev) || listed(BE_FORMS, &prev) || listed(NOT_BEFORE_CANT_MORE, &prev);
                (start || !barred) && (lang.bases.get(&n).is_some_and(|b| b.contains(&n)) || listed(CANT_NEXT_EXTRA, &n))
            } else {
                (start || listed(CLAUSE_BEFORE, &prev)) && listed(if lw == "id" { NEXT_ID } else { NEXT_ILL }, &n)
            };
            if !ok {
                continue;
            }
        }
        let mut fixed = fixed.to_string();
        if !fixed.starts_with('I') && upper(word) {
            fixed = fixed[..1].to_uppercase() + &fixed[1..];
        }
        out.push(Edit { start: idx.at(w.start()), end: idx.at(w.end()), replacement: fixed });
    }
    out
}

// As in rules_new.py negative_edits: a misspelled negative ("did'nt", "doens't", "didnot"; edits::misspelled_negative). Models read it as its
// verb ("did"), so it is a pre edit.
static NEGATIVE_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}@#/\\.'’-])(?<![HhCcWw]oul )[A-Za-z]+(?:['’][A-Za-z]+)*['’]?(?![{WC}'’/\\@-]|\.[{WC}])")));
static OPEN_QUOTE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}])['‘](?=[{WC}])")));
static ENDS_NEGATIVE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?:n['’]t|\bnot|cannot)$"));

/// Edits for misspelled negatives over the masked sentence. A mark at the word's end is a closing quote when one is open before it. Also in all-lowercase
/// text: a slip is no style.
fn negative_edits(m: &str, idx: &Idx) -> Vec<Edit> {
    let mut out = Vec::new();
    for w in NEGATIVE_WORD.find_iter(m).flatten() {
        let word = w.as_str();
        let Some(fix) = crate::edits::misspelled_negative(word) else { continue };
        if word.ends_with(['\'', '’']) && OPEN_QUOTE.is_match(&m[..w.start()]).unwrap_or(false) {
            continue;
        }
        let fix = if !word.contains(|c: char| c.is_ascii_lowercase()) { fix.to_uppercase() } else if word.starts_with(|c: char| c.is_ascii_uppercase()) { fix[..1].to_uppercase() + &fix[1..] } else { fix };
        out.push(Edit { start: idx.at(w.start()), end: idx.at(w.end()), replacement: if word.contains('’') { fix.replace('\'', "’") } else { fix } });
    }
    out
}

// As in rules_new.py phrase_edits: the table phrases.json, {rule: [[wrong, right, conditions]]}. Conditions, each a list of words: next / prev (one of
// them must stand there), not_next / not_prev, never (nowhere in the sentence). A mark between the words stands for the neighbour; "^" is the
// sentence's start, "$" its end.
struct Phrase {
    wrong: Vec<String>,
    right: String,
    cond: HashMap<String, HashSet<String>>,
    rule: &'static str,
}

#[derive(serde::Deserialize)]
struct Lists {
    phrases: Vec<(String, String, HashMap<String, String>)>,
    #[serde(rename = "name-capitals")]
    name_capitals: Vec<(String, String, HashMap<String, String>)>,
    names: String,
    recase: String,
    patterns: PatternRows,
    oxford: HashMap<String, String>,
    #[serde(rename = "a-an")]
    a_an: HashMap<String, String>,
}
#[derive(serde::Deserialize)]
struct PatternRows {
    words: HashMap<String, String>,
    keep: Vec<String>,
    be: String,
    #[serde(rename = "be-before")]
    be_before: String,
    rows: Vec<[String; 4]>,
}

fn lists() -> Lists {
    serde_json::from_str(include_str!("../../../shared/phrases.json")).unwrap_or_else(|e| panic!("phrases.json: {e}"))
}

static PHRASES: LazyLock<HashMap<String, Vec<Phrase>>> = LazyLock::new(|| {
    let mut table: HashMap<String, Vec<Phrase>> = HashMap::new();
    let lists = lists();
    for (rule, rows) in [("phrases", lists.phrases), ("name-capitals", lists.name_capitals)] {
        for (wrong, right, cond) in rows {
            let wrong: Vec<String> = wrong.split(' ').map(str::to_string).collect();
            let cond = cond.into_iter().map(|(k, v)| (k, v.split(' ').map(str::to_string).collect())).collect();
            table.entry(wrong[0].clone()).or_default().push(Phrase { wrong, right, cond, rule });
        }
    }
    for name in lists.names.split(", ") {
        let wrong: Vec<String> = name.to_lowercase().split(' ').map(str::to_string).collect();
        table.entry(wrong[0].clone()).or_default().push(Phrase { wrong, right: name.to_string(), cond: HashMap::new(), rule: "phrases" });
    }
    for name in lists.recase.split(", ") {
        table.entry(name.to_lowercase()).or_default().push(Phrase { wrong: vec![name.to_lowercase()], right: name.to_string(), cond: HashMap::new(), rule: "recase" });
    }
    for rows in table.values_mut() {
        rows.sort_by_key(|p| std::cmp::Reverse(p.wrong.len())); // "visual studio code" before "visual studio"
    }
    table
});
static PHRASE_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}@#/\\.'’-])[A-Za-z0-9]+(?:['’][A-Za-z]+)*(?![{WC}'’/\\@-]|\.[{WC}])")));
static SMALL_I: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’@#/.-])i(?![{WC}@#/.-])")));

/// Edits, each with its rule's id, for the switches phrases and name_capitals over the sentence `src`. A phrase keeps its first letter's capital, or takes the one an edit of
/// `others` gives the same place. A row that only gives capitals ("new zealand") is for text that uses them (`caps`) and has no small "i".
pub fn phrase_edits(rules: &Rules, src: &str, caps: bool, others: &[Edit]) -> Vec<(Edit, &'static str)> {
    if !(rules.phrases || rules.name_capitals) || code_tokens(src) >= 2 {
        return Vec::new();
    }
    let m = masked(src);
    let idx = Idx::new(&m);
    let capitals = caps && !SMALL_I.is_match(&m).unwrap_or(false);
    let words: Vec<(String, usize, usize)> = PHRASE_WORD.find_iter(&m).flatten().map(|w| (w.as_str().to_lowercase().replace('’', "'"), w.start(), w.end())).collect();
    let mut out = Vec::new();
    let mut end = 0;
    for (i, (w, s, _)) in words.iter().enumerate() {
        let s = *s;
        if s < end {
            continue;
        }
        for p in PHRASES.get(w).map_or(&[][..], Vec::as_slice) {
            let n = p.wrong.len();
            if !(if p.rule == "name-capitals" { rules.name_capitals } else { rules.phrases }) || p.rule != "recase" && !capitals && p.right.to_lowercase() == p.wrong.join(" ") || i + n > words.len() || !words[i..i + n].iter().zip(&p.wrong).all(|(a, b)| a.0 == *b)
                || words[i..i + n].windows(2).any(|g| !m[g[0].2..g[1].1].chars().all(|c| c == ' ' || c == '\t')) {
                continue;
            }
            let e = words[i + n - 1].2;
            let after = words.get(i + n);
            let old = &m[s..e];
            let (upper, lower) = (old.contains(|c: char| c.is_ascii_uppercase()), old.contains(|c: char| c.is_ascii_lowercase()));
            if if p.rule == "name-capitals" { upper } else { upper && !lower && old.len() > 1 || p.rule == "recase" && (!upper || p.right == p.right.to_uppercase() && old[1..].contains(|c: char| c.is_ascii_uppercase())) } {
                continue;
            }
            let gap = m[if i > 0 { words[i - 1].2 } else { 0 }..s].trim();
            let prev = gap.chars().last().map(String::from).unwrap_or_else(|| if i > 0 { words[i - 1].0.clone() } else { "^".into() });
            let inside = old.as_bytes().windows(2).any(|w| w[0].is_ascii_lowercase() && w[1].is_ascii_uppercase());
            if p.rule == "phrases" && n == 1 && !p.right.starts_with(char::is_uppercase) && (i > 0 && gap.is_empty() && old.starts_with(|c: char| c.is_ascii_uppercase()) || inside) {
                continue; // a capital after another word or inside it: a name ("a Trane furnace", "inFront")
            }
            if n == 2 && p.right == p.wrong.concat() && m[words[i + 1].1..].starts_with(|c: char| c.is_ascii_uppercase()) {
                continue; // "Watch Dogs", "Mail Boxes Etc": a name, not a word in two pieces
            }
            let gap = m[e..after.map_or(m.len(), |a| a.1)].trim();
            let next = gap.chars().next().map(String::from).unwrap_or_else(|| after.map_or("$".into(), |a| a.0.clone()));
            let has = |k: &str, w: &str| p.cond.get(k).map(|list| list.contains(w));
            if has("next", &next) == Some(false) || has("prev", &prev) == Some(false) || has("not_next", &next) == Some(true) || has("not_prev", &prev) == Some(true)
                || words.iter().any(|x| has("never", &x.0) == Some(true)) {
                continue;
            }
            let start = idx.at(s);
            let cap = old.starts_with(|c: char| c.is_ascii_uppercase()) || others.iter().any(|o| o.start == start && o.replacement.starts_with(char::is_uppercase));
            // in all-lowercase text the writer's "i" stays
            let small = !caps && p.right.starts_with('I') && p.wrong[0].starts_with('i');
            let own = p.right.trim_start_matches(|c: char| c.is_ascii_lowercase()); // "iPhone" and "macOS" stay so at the start of a sentence
            let replacement = if p.rule == "recase" || own.len() < p.right.len() && own.starts_with(|c: char| c.is_ascii_uppercase()) { p.right.clone() } else if cap { p.right[..1].to_uppercase() + &p.right[1..] } else if small { format!("i{}", &p.right[1..]) } else { p.right.clone() };
            let replacement = if old.contains('’') { replacement.replace('\'', "’") } else { replacement };
            if replacement == old {
                continue; // "on Hugging Face" has its capitals
            }
            let stop = idx.at(e);
            if replacement.to_lowercase() == old.to_lowercase() && others.iter().any(|o| o.start <= start && stop <= o.end && o.end - o.start > stop - start && o.replacement.contains(&replacement)) {
                continue; // "contributor of netflix" -> "to Netflix": that edit has the capitals too
            }
            out.push((Edit { start, end: stop, replacement }, if p.rule == "recase" { "phrases" } else { p.rule })); // recase: "Iphone", "Pdf"
            end = e;
            break;
        }
    }
    if rules.phrases {
        let more: Vec<_> = pattern_edits(&m, src).into_iter().filter(|e| !out.iter().any(|(o, _): &(Edit, _)| e.start < o.end && o.start < e.end)).collect();
        out.extend(more.into_iter().map(|e| (e, "phrases")));
        out.sort_by_key(|(e, _)| e.start);
    }
    out
}

/// One row of phrases.json's "patterns" (see rules_new.py patterns): the pattern without its look-arounds and the pattern itself, both built the first
/// time they are needed, and its fix.
struct Row {
    pattern: String,
    quick: OnceLock<regex::Regex>,
    full: OnceLock<Regex>,
    right: String,
}

struct Patterns {
    rows: Vec<Row>,
    by_word: HashMap<String, Vec<usize>>, // the rows a word calls for (key_words)
    always: Vec<usize>,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    let table = lists().patterns;
    let mut out = Patterns { rows: Vec::new(), by_word: HashMap::new(), always: Vec::new() };
    for (i, [pattern, right, ..]) in table.rows.into_iter().enumerate() {
        let pattern = table.words.iter().fold(pattern, |p, (name, words)| p.replace(&format!("{{{name}}}"), words));
        match key_words(&pattern) {
            Some(keys) => for w in keys.into_iter().collect::<HashSet<_>>() {
                out.by_word.entry(w).or_default().push(i);
            },
            None => out.always.push(i),
        }
        out.rows.push(Row { pattern, quick: OnceLock::new(), full: OnceLock::new(), right });
    }
    out
});

/// rules_new.py key_words(): words of which one stands in every sentence the pattern fits (the rarest-looking part), or None.
fn key_words(pattern: &str) -> Option<Vec<String>> {
    let p: Vec<char> = pattern.chars().collect();
    let cost = |ws: &[String]| ws.iter().map(|w| [0, 40, 40, 12, 4].get(w.len()).copied().unwrap_or(1)).sum::<usize>();
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '\'' || c == '-';
    let starts = |i: usize, s: &str| s.chars().enumerate().all(|(k, c)| p.get(i + k) == Some(&c));
    let space = |i: usize| p.get(i) == Some(&' ') && !matches!(p.get(i + 1), Some('?' | '*' | '{')); // a space that must be there
    let set_end = |i: usize| i + p[i..].iter().position(|&c| c == ']').expect("a closed set") + 1;
    let (mut best, mut edge, mut i): (Option<Vec<String>>, bool, usize) = (None, false, 0);
    while i < p.len() {
        let mut j = i;
        let ws: Option<Vec<String>>;
        if p[i] == '(' {
            let mut depth = 0;
            loop {
                match p[j] { '(' => depth += 1, ')' => depth -= 1, _ => {} }
                j = if p[j] == '[' { set_end(j) } else { j + 1 };
                if depth == 0 {
                    break;
                }
            }
            if ["(?=", "(?!", "(?<=", "(?<!"].iter().any(|look| starts(i, look)) {
                edge |= p[i..j].iter().collect::<String>() == "(?<=^)";
                i = j;
                continue;
            }
            let inside: String = p[i + if starts(i, "(?:") { 3 } else { 1 }..j - 1].iter().collect();
            let list: Vec<String> = inside.split('|').map(String::from).collect();
            // each a word, or words after one another
            let words = |w: &String| {
                let (first, rest) = w.split_once(' ').map_or((w.as_str(), None), |(a, b)| (a, Some(b)));
                !first.is_empty() && first.chars().all(plain) && rest.is_none_or(|r| !r.is_empty() && r.chars().all(|c| plain(c) || c == ' '))
            };
            ws = list.iter().all(words).then_some(list);
        } else if plain(p[i]) {
            while j < p.len() && plain(p[j]) {
                j += 1;
            }
            ws = Some(vec![p[i..j].iter().collect()]);
        } else if p[i] == '|' {
            return None;
        } else if p[i] == '[' {
            edge = false;
            i = set_end(i);
            continue;
        } else {
            edge = p[i] == '~' || p[i] == '^' || space(i);
            i += 1;
            continue;
        }
        if let Some(ws) = ws.filter(|_| edge && (p.get(j) == Some(&'~') || space(j) || starts(j, "(?= *[."))) {
            let ws: Vec<String> = ws.iter().map(|w| w.split(' ').next().unwrap_or("").to_lowercase()).collect();
            if best.as_ref().is_none_or(|b| cost(&ws) < cost(b)) {
                best = Some(ws);
            }
        }
        edge = false;
        i = j;
    }
    best
}

static WORDISH: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(&format!("[{WC}'-]+")).expect("WORDISH"));

fn pattern_edge() -> String {
    format!("(?-i:(?<![{WC}'-])(?=[{WC}'-])|(?<=[{WC}'-])(?![{WC}'-]))") // -i: case changes nothing here, and folding every letter is slow to build
}

static KEEP: LazyLock<Vec<Regex>> = LazyLock::new(|| lists().patterns.keep.iter().map(|p| re(&format!("(?i){}", p.replace('~', &pattern_edge())))).collect());
static BE: LazyLock<[Regex; 2]> = LazyLock::new(|| [lists().patterns.be, lists().patterns.be_before].map(|p| re(&format!("(?i){}", p.replace('~', &pattern_edge())))));
static BE_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:is|are|was|were|am|be|been)\b|'(?:s|re|m)\b"));
static MARK_OPENS: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"\s[.!?][{WC}]")));
static MARK_JOINED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?:^|\S)[.!?][{WC}]")));

/// rules_new.py held(): no edit (characters) changes what a "keep" pattern finds (its group 1, if it has one: "iff", "effect change"), nor joins a word to a
/// mark that opens the next one ("in .NET" -> "in.NET"), nor leaves a sentence without its "is" ("My feet are cold" -> "My feet cold"), nor takes
/// the capital from its first word.
pub fn held(src: &str, start: usize, end: usize, replacement: &str) -> bool {
    let text = src.replace('’', "'");
    let idx = Idx::new(&text);
    let kept = |p: &Regex| p.captures_iter(&text).flatten().any(|c| c.get(c.len() - 1).is_some_and(|m| start < idx.at(m.end()) && idx.at(m.start()) < end));
    if KEEP.iter().any(kept) {
        return true;
    }
    let old: String = text.chars().skip(start).take(end - start).collect();
    if start == 0 && end > 1 && old.starts_with(char::is_uppercase) && replacement == src.chars().take(end).collect::<String>().to_lowercase() {
        return true;
    }
    if replacement.split_whitespace().count() < old.split_whitespace().count() && !BE_WORD.is_match(&replacement.replace('’', "'")).unwrap_or(false) && BE[0].captures_iter(&text).flatten().any(|c| {
            let m = c.get(1).unwrap();
            let to = idx.at(m.end());
            start <= idx.at(m.start()) && to <= end && end <= to + 1 && !BE[1].is_match(&text[..m.start()]).unwrap_or(false)
        }) {
        return true;
    }
    let chars: Vec<char> = src.chars().collect();
    let part = |a: usize, b: usize| chars_str(&chars[a.min(chars.len())..b.min(chars.len())]);
    let after = part(end, end + 2);
    let before = if start > 0 { part(start - 1, start) } else { " ".into() };
    MARK_OPENS.is_match(&(part(start, end) + &after)).unwrap_or(false) && MARK_JOINED.is_match(&(before + replacement + &after)).unwrap_or(false)
}

/// A pattern without its look-arounds and word edges: it matches wherever the pattern does, and is far quicker to build.
fn without_looks(pattern: &str) -> String {
    let (mut out, mut rest) = (String::new(), pattern);
    while let Some(c) = rest.chars().next() {
        if ["(?=", "(?!", "(?<=", "(?<!"].iter().any(|look| rest.starts_with(look)) {
            let mut depth = 0;
            let end = rest.find(|c| {
                depth += match c { '(' => 1, ')' => -1, _ => 0 };
                depth == 0
            });
            rest = &rest[end.expect("a closed group") + 1..];
        } else {
            if c != '~' {
                out.push(c);
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Builds the patterns now, so the first check doesn't wait for them.
pub fn warm() {
    LazyLock::force(&PATTERNS);
    LazyLock::force(&KEEP);
}

/// The table's patterns over the sentence `src` (`masked` is its masked text): each edit without the words it leaves as they are. The first pattern
/// that fits a place has it.
fn pattern_edits(masked: &str, src: &str) -> Vec<Edit> {
    let text = masked.replace('’', "'");
    let chars: Vec<char> = src.chars().collect();
    let idx = Idx::new(&text);
    let slice = |g: fancy_regex::Match| chars[idx.at(g.start())..idx.at(g.end())].iter().collect::<String>();
    let mut out: Vec<Edit> = Vec::new();
    let table = &*PATTERNS;
    let low = text.to_lowercase();
    let tries: BTreeSet<usize> = table.always.iter().chain(WORDISH.find_iter(&low).filter_map(|w| table.by_word.get(w.as_str())).flatten()).copied().collect();
    for Row { pattern, quick, full, right } in tries.into_iter().map(|i| &table.rows[i]) {
        if !quick.get_or_init(|| regex::RegexBuilder::new(&without_looks(pattern)).case_insensitive(true).build().expect("a pattern without its look-arounds")).is_match(&text) {
            continue;
        }
        let pattern = full.get_or_init(|| re(&format!("(?i){}", pattern.replace('~', &pattern_edge()))));
        for m in pattern.captures_iter(&text).flatten() {
            let whole = m.get(0).unwrap();
            let old = slice(whole);
            if whole.as_str().contains('\0') || old.chars().count() > 1 && old.chars().any(char::is_uppercase) && !old.chars().any(char::is_lowercase) {
                continue;
            }
            // one pass, so that a "$5" the writer's own "50" makes ("$50") is not read as a group
            let (mut new, mut rest) = (String::new(), right.chars().peekable());
            while let Some(c) = rest.next() {
                match rest.peek().and_then(|d| d.to_digit(10)).filter(|_| c == '$') {
                    Some(g) => {
                        rest.next();
                        new += &m.get(g as usize).map(slice).unwrap_or_default();
                    }
                    None => new.push(c),
                }
            }
            if old.starts_with(char::is_uppercase) {
                new = new[..1].to_uppercase() + &new[1..];
            }
            if old.contains('’') {
                new = new.replace('\'', "’");
            }
            let (mut a, mut b): (&[&str], &[&str]) = (&old.split(' ').collect::<Vec<_>>(), &new.split(' ').collect::<Vec<_>>());
            let mut start = idx.at(whole.start());
            while a.len() > 1 && b.len() > 1 && a[0] == b[0] {
                start += a[0].chars().count() + 1;
                (a, b) = (&a[1..], &b[1..]);
            }
            while a.len() > 1 && b.len() > 1 && a[a.len() - 1] == b[b.len() - 1] {
                (a, b) = (&a[..a.len() - 1], &b[..b.len() - 1]);
            }
            let e = Edit { start, end: start + a.join(" ").chars().count(), replacement: b.join(" ") };
            if a != b && !out.iter().any(|o| e.start < o.end && o.start < e.end) {
                out.push(e);
            }
        }
    }
    out
}

/// A pre edit of contractions_missing_apostrophe is one over a single word (no space, no semicolon): the semi and split edits are not, nor is the
/// too switch's "of" -> "off".
pub fn is_contraction_edit(src: &str, e: &Edit) -> bool {
    let old: String = src.chars().skip(e.start).take(e.end - e.start).collect();
    // "of" -> "off" is the too switch's (of_off_edits), "runned" -> "ran" is overreg's
    !old.contains([' ', ';']) && e.replacement != "off" && !in_irregular_table(&old.to_lowercase())
}

/// rules_new.py echoes(): a model's edit beside a table fix that only adds the fix's own words ("receipt incase" -> "receipt in" + "in case") or only takes the "has" or "is"
/// before it away ("has broke" -> "" + "broken")
pub fn echoes(src: &str, e: &Edit, fixes: &[(Edit, &'static str)]) -> bool {
    static NEXT_BE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:always|often|never|usually|sometimes|rarely|still|also|really|just|already|both|all) (?:is|are|was|were)\b").unwrap());
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase().split(|c: char| !(c.is_ascii_lowercase() || c == '\'')).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let old: String = src.chars().skip(e.start).take(e.end - e.start).collect();
    let mut added = words(&e.replacement);
    for w in words(&old) {
        if let Some(i) = added.iter().position(|x| *x == w) {
            added.remove(i);
        }
    }
    let beside = |a: usize, b: usize| b >= a && b - a <= 1;
    if e.replacement.trim().is_empty() && matches!(old.trim().to_lowercase().as_str(), "has" | "have" | "had" | "am" | "is" | "are" | "was" | "were")
        && fixes.iter().any(|(f, _)| e.end <= f.start && src.chars().skip(e.end).take(f.start - e.end).collect::<String>().split_whitespace().count() <= 1)
    {
        return true;
    }
    if added.len() == 1 && words(&e.replacement).len() == words(&old).len() + 1 {
        let rest: String = src.chars().skip(e.end).collect();
        if matches!(added[0].as_str(), "is" | "are" | "was" | "were") && NEXT_BE.is_match(&rest).unwrap_or(false) {
            return true;
        }
        let mut near = fixes.iter().map(|(f, _)| f).filter(|f| f.start >= e.end && src.chars().skip(e.end).take(f.start - e.end).collect::<String>().split_whitespace().count() <= 1);
        if match added[0].as_str() {
            "a" | "an" => near.any(|f| f.replacement.ends_with('s')),
            "it" => near.any(|f| f.start - e.end <= 1),
            _ => false,
        } {
            return true;
        }
    }
    !added.is_empty()
        && fixes.iter().any(|(f, _)| {
            let own = words(&f.replacement);
            (beside(e.end, f.start) || beside(f.end, e.start)) && added.iter().all(|w| own.contains(w))
        })
}

/// Before the pre edits win over the models' edits: a contraction fix inside a LARGER edit of a model or the spelling layer ("disappeared thats" ->
/// "disappeared. Thats", a stop and a capital) goes into that edit's replacement instead of throwing the edit away. Returns the pre edits that
/// remain. A fix over exactly the same span stays a pre edit (it wins); an edit that rewrote the word keeps its replacement and the fix is dropped.
pub fn fold_contractions(src: &str, pre: Vec<Edit>, lists: &mut [&mut Vec<Edit>]) -> Vec<Edit> {
    let chars_of = |a: usize, b: usize| -> String { src.chars().skip(a).take(b - a).collect() };
    // a model that reads "wouldnot" as no word adds one of its own beside it ("did but wouldnot"): such an edit, touching the slip, goes
    let slips: Vec<&Edit> = pre.iter().filter(|p| is_contraction_edit(src, p) && crate::edits::misspelled_negative(&chars_of(p.start, p.end)).is_some()).collect();
    let near = |a: usize, b: usize| a == b || a + 1 == b; // b starts where a ends, or after one space
    let beside = |e: &Edit, p: &Edit| (near(e.end, p.start) || near(p.end, e.start)) && e.replacement.split_whitespace().count() > chars_of(e.start, e.end).split_whitespace().count();
    for l in lists.iter_mut() {
        l.retain(|e| !slips.iter().any(|p| beside(e, p)));
    }
    let mut keep = Vec::new();
    for p in pre {
        if !is_contraction_edit(src, &p) {
            keep.push(p);
            continue;
        }
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for (li, l) in lists.iter().enumerate() {
            for (i, e) in l.iter().enumerate() {
                if (e.start < p.end && p.start < e.end) || e.start == p.start {
                    hits.push((li, i));
                }
            }
        }
        let same: Vec<&Edit> = hits.iter().map(|&(l, i)| &lists[l][i]).filter(|e| e.start == p.start && e.end == p.end).collect();
        if !same.is_empty() { // the model restored the apostrophe itself ("dont" -> "doesn't"): its edit stays
            static ONE_NEGATIVE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^[A-Za-z]+n['’]t$"));
            if !(ENDS_NEGATIVE.is_match(&p.replacement).unwrap_or(false) && same.iter().any(|e| ONE_NEGATIVE.is_match(&e.replacement).unwrap_or(false))) {
                keep.push(p);
            }
            continue;
        }
        if hits.is_empty() || hits.len() > 1 || !hits.iter().all(|&(l, i)| lists[l][i].start <= p.start && p.end <= lists[l][i].end) {
            keep.push(p);
            continue;
        }
        let (l, i) = hits[0];
        // the meaning guard: the edit dropped the negation the fix restores ("still dosent" -> "still does"), the fix wins
        static NEGATED: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)n['’]t\b|\b(?:can)?not\b"));
        if ENDS_NEGATIVE.is_match(&p.replacement).unwrap_or(false) && !NEGATED.is_match(&lists[l][i].replacement).unwrap_or(false) {
            keep.push(p);
            continue;
        }
        let e = lists[l][i].clone();
        let word = re(&format!("(?i)(?<![{WC}'’]){}(?![{WC}'’])", chars_of(p.start, p.end)));
        let span = chars_of(e.start, e.end);
        if word.find_iter(&span).flatten().count() == 1 && word.find_iter(&e.replacement).flatten().count() == 1 {
            if let Ok(Some(m)) = word.find(&e.replacement) {
                let fixed = &p.replacement;
                let right = if fixed.starts_with('I') || !m.as_str().starts_with(|c: char| c.is_uppercase()) { fixed.clone() } else { fixed[..1].to_uppercase() + &fixed[1..] };
                lists[l][i].replacement = format!("{}{}{}", &e.replacement[..m.start()], right, &e.replacement[m.end()..]);
            }
        }
        // else: the edit already has the contraction, or rewrote the word: its replacement stays, the fix is dropped
    }
    keep
}

/// The pre edits' contraction fixes each take a capital a model edit (or the spelling layer) of exactly the same word gave it ("dont" -> "Dont" at a
/// sentence start gives "Don't"): the apostrophe edit wins, the capital stays.
pub fn keep_model_capital(src: &str, pre: Vec<Edit>, others: &[Edit]) -> Vec<Edit> {
    pre.into_iter().map(|mut p| {
        if is_contraction_edit(src, &p) && p.replacement.starts_with(|c: char| c.is_ascii_lowercase()) {
            let old: String = src.chars().skip(p.start).take(p.end - p.start).collect();
            if others.iter().any(|o| o.start == p.start && o.end == p.end && o.replacement.starts_with(|c: char| c.is_ascii_uppercase()) && o.replacement.to_lowercase() == old.to_lowercase()) {
                p.replacement = p.replacement[..1].to_uppercase() + &p.replacement[1..];
            }
        }
        p
    }).collect()
}

/// Edits for the switches semi, split and contractions_missing_apostrophe, over the sentence `src` (merge puts them before the spelling layer, over the models' edits):
/// "That;s" -> "That's" (a semicolon typed for the apostrophe of a contraction), "shoul dn't" -> "shouldn't" (a word split by a stray space).
pub fn pre_edits(rules: &Rules, lang: &Lang, src: &str) -> Vec<Edit> {
    pre_edits_caps(rules, lang, src, true)
}

static SPACE_TOKEN: LazyLock<Regex> = LazyLock::new(|| re(&format!("[{WC}'’@#/.-]+")));
/// "thats how", "wont he": the apostrophe rules' words
const NO_APOSTROPHE: &str = "thats whats hes shes lets wheres theres whos heres hows dont cant wont didnt doesnt isnt arent wasnt werent havent hasnt hadnt couldnt wouldnt shouldnt aint im ive id youre youve youll youd theyre theyve theyll theyd weve";
/// web count up to which a dictionary word beside a moved space counts as a slip ("eon", "orts")
const SPACE_RARE: f64 = 20.0;
/// ... and how much oftener two words are seen together for a wrong letter to be likelier than a moved space, after a word and after a lone letter ("i nevery")
const SPACE_SLIP: [f64; 2] = [0.2, 20.0];

/// A space typed one letter early or late ("th eworld", "lookf or", "o fmy"): two words the dictionary has, seen together, where the typed ones aren't.
fn space_edits(lang: &Lang, m: &str, idx: &Idx) -> Vec<Edit> {
    let (sp, one) = (lang.spell, |list: &str, w: &str| list.split_ascii_whitespace().any(|x| x == w));
    let toks: Vec<(&str, usize, usize)> = SPACE_TOKEN.find_iter(m).flatten().map(|t| (t.as_str(), t.start(), t.end())).collect();
    let pair = |a: &str, b: &str| sp.pair_count(&format!("{a} {b}"));
    let half = |w: &str| sp.known(w) && (w.len() > 2 || crate::spell::short_word(w));
    let (mut out, mut last) = (Vec::new(), 0);
    for (k, t) in toks.windows(2).enumerate() {
        let ((a, start, end), (b, next, _)) = (t[0], t[1]);
        let b = b.trim_end_matches('.');
        let bi = if b.len() == 2 && b.ends_with('I') { b.to_lowercase() } else { b.to_string() }; // "an dI"
        let b = bi.as_str();
        if start < last || &m[end..next] != " " || b.is_empty() || !a.bytes().all(|c| c.is_ascii_alphabetic()) || !b.bytes().all(|c| c.is_ascii_lowercase()) || a[1..].bytes().any(|c| c.is_ascii_uppercase()) {
            continue;
        }
        let (stop, la) = (next + b.len(), a.to_lowercase());
        let before = if k > 0 && &m[toks[k - 1].2..start] == " " { toks[k - 1].0.to_lowercase() } else { String::new() };
        let after = match toks.get(k + 2) { Some(t) if &m[stop..t.1] == " " => t.0.to_lowercase().trim_end_matches('.').to_string(), _ => String::new() };
        let beside = |p: &str, q: &str| (pair(&before, p) + 1.0).ln() + (pair(q, &after) + 1.0).ln();
        let old = pair(&la, b);
        let mut best: Option<(f64, String, String, f64, f64)> = None;
        for (x, y) in [(la[..la.len() - 1].to_string(), format!("{}{b}", &la[la.len() - 1..])), (format!("{la}{}", &b[..1]), b[1..].to_string())] {
            if x.is_empty() || y.is_empty() || !half(&x) || !half(&y) {
                continue;
            }
            let (n, context) = (pair(&x, &y), beside(&x, &y) - beside(&la, b));
            let v = (n + 1.0).ln() + context;
            if best.as_ref().is_none_or(|q| v > q.0) {
                best = Some((v, x, y, n, context));
            }
        }
        let Some((_, x, y, n, context)) = best else { continue };
        let two = [la.as_str(), b];
        let junk: Vec<&str> = two.into_iter().filter(|w| !half(w) || sp.count(w) <= SPACE_RARE).collect();
        let low = sp.count(&x).min(sp.count(&y));
        // a commoner word than the two is meant as it stands ("choosen one"), unless they are often seen together
        let enough = if junk.iter().any(|w| sp.count(w) <= 0.0) { 10.0 } else { 30.0 };
        let meant = n < enough && two.iter().any(|w| w.len() > 1 && sp.known(w) && sp.count(w) > low);
        // "what time si it": two letters the other way round
        let turned = [(la.as_str(), b), (b, la.as_str())].iter().any(|(w, other)| w.len() == 2 && !half(w) && half(other) && crate::spell::short_word(&w.chars().rev().collect::<String>()));
        // "Ther are" is "There are", not "The rare": one letter mends the word better
        let near = |w: &str| sp.lexicon_near(w, 1).into_iter().filter(|x| x.as_bytes()[0] == w.as_bytes()[0]).collect::<Vec<_>>();
        let slip = SPACE_SLIP[usize::from(la.len() == 1)] * n < match (sp.known(&la), sp.known(b)) {
            (false, true) if sp.listed_fix(&la).is_some() => f64::INFINITY,
            (true, false) if sp.listed_fix(b).is_some() => f64::INFINITY,
            (false, true) => near(&la).iter().map(|w| pair(w, b)).fold(0.0, f64::max),
            (true, false) => near(b).iter().map(|w| pair(&la, w)).fold(0.0, f64::max),
            _ => 0.0,
        };
        let moved = if la == b || meant || turned || slip || two.iter().any(|w| one(NO_APOSTROPHE, w)) {
            false
        } else if la == "i" { // "I tought" is no "It ought"
            n >= 200.0 && old <= 0.0
        } else if la == "a" {
            n >= 100.0 && old <= 0.0
        } else if !junk.is_empty() {
            (n >= 3.0 || junk.len() == 2 && low >= 20.0 || low >= 500.0 && context >= 0.0) && (n >= 20.0 || junk.iter().all(|w| w.len() < 3 || sp.count(w) * 20.0 <= low)) && n >= old && (n >= 30.0 || context >= -3.0)
        } else {
            n >= 100.0 && old * 50.0 <= n && context >= 5.0
        };
        if moved {
            let i = |w: &str| if w == "i" { "I".to_string() } else { w.to_string() };
            let x = if a.starts_with(|c: char| c.is_ascii_uppercase()) { crate::heads::upper_first(&x) } else { i(&x) };
            out.push(Edit { start: idx.at(start), end: idx.at(stop), replacement: format!("{x} {}", i(&y)) });
            last = stop;
        }
    }
    out
}

/// `pre_edits` with `caps`: the text has a capital letter somewhere (the lower guard's test). The apostrophe rule is silent in all-lowercase text:
/// that is the writer's style.
pub fn pre_edits_caps(rules: &Rules, lang: &Lang, src: &str, caps: bool) -> Vec<Edit> {
    // another language ("Wir sehen uns im nächsten Jahr"), or a word with letters outside ASCII that the dictionary lacks ("Ich bin im schönen Garten"): silent
    // (rules_new.py APOS_FOREIGN_SHARE)
    let foreign_looking = || lang.spell.foreign_share(src, APOS_FOREIGN_SHARE)
        || src.split(|c: char| !c.is_alphabetic()).any(|w| !w.is_ascii() && !lang.spell.known(w));
    let apostrophe = rules.contractions_missing_apostrophe && caps && !foreign_looking();
    if !(rules.semi || rules.split || rules.too || rules.contractions_missing_apostrophe || rules.overreg) || code_tokens(src) >= 2 {
        return Vec::new();
    }
    let m = masked(src);
    let idx = Idx::new(&m);
    let mchars: Vec<char> = m.chars().collect();
    let mut out: Vec<Edit> = Vec::new();
    if rules.semi && src.contains(';') {
        for c in SEMI.captures_iter(m.as_str()).flatten() {
            let whole = c.get(0).unwrap();
            let fixed = format!("{}'{}", &c[1], &c[2]);
            if lang.spell.known(&fixed) {
                out.push(Edit { start: idx.at(whole.start()), end: idx.at(whole.end()), replacement: fixed });
            }
        }
    }
    if rules.split {
        if !foreign_looking() {
            out.extend(space_edits(lang, &m, &idx));
        }
        let toks: Vec<_> = SPLIT_WORD.find_iter(&m).flatten().collect();
        for p in toks.windows(2) {
            let (x, y) = (&p[0], &p[1]);
            if &m[x.end()..y.start()] != " " {
                continue;
            }
            let (a, b) = (x.as_str(), y.as_str());
            let (start, end) = (idx.at(x.start()), idx.at(y.end()));
            let joined = format!("{a}{b}").replace('’', "'");
            let known = |w: &str| lang.spell.known(w);
            if known(a) && known(b) || !known(&joined) || b.starts_with(|c: char| c.is_ascii_uppercase()) {
                continue;
            }
            // tuning: one-letter pieces ("a video" -> "avid"), informal splits ("gon na"), and an unknown piece the web uses ("tik tok",
            // "Ima go") are the writer's own words; only a piece the web almost never writes ("shoul", "tiful") is a typo
            let (la, lb) = (a.to_lowercase(), b.to_lowercase());
            if a.chars().count() < 2 || b.chars().count() < 2 || INFORMAL_PIECES.contains(&la.as_str()) || INFORMAL_PIECES.contains(&lb.as_str())
                || [a, b].iter().any(|w| !known(w) && lang.spell.count(&w.to_lowercase()) > SPLIT_WEB_MAX) {
                continue;
            }
            if a.starts_with(|c: char| c.is_ascii_uppercase()) && AFTER_WORD.is_match(&chars_str(&mchars[..start])).unwrap_or(false) { // a name mid-sentence ("Mc Donald")
                continue;
            }
            if out.iter().any(|o| o.start < end && start < o.end) {
                continue;
            }
            out.push(Edit { start, end, replacement: joined });
        }
    }
    if rules.contractions_missing_apostrophe {
        let more: Vec<Edit> = negative_edits(&m, &idx).into_iter().filter(|c| !out.iter().any(|o| o.start < c.end && c.start < o.end)).collect();
        out.extend(more);
    }
    if apostrophe { // last, so a piece of a split word ("expens ive") is the split's
        let more: Vec<Edit> = contraction_edits(lang, &m, &idx).into_iter().filter(|c| !out.iter().any(|o| o.start < c.end && c.start < o.end)).collect();
        out.extend(more);
    }
    if rules.too {
        let more: Vec<Edit> = of_off_edits(&m, &idx).into_iter().filter(|c| !out.iter().any(|o| o.start < c.end && c.start < o.end)).collect();
        out.extend(more);
    }
    if rules.overreg {
        let more: Vec<Edit> = irregular_edits(lang, &m, &idx).into_iter().filter(|c| !out.iter().any(|o| o.start < c.end && c.start < o.end)).collect();
        out.extend(more);
    }
    out.sort_by_key(|e| e.start);
    out
}

// As in rules_new.py of_off_edits: "of" for "off" after a verb that takes "off" ("kill of another" -> "kill off another").
// A base form needs a subject, an auxiliary, "to" or "please" before it, or starts the sentence; a past or third-person form only needs no determiner
// before it ("the call of"); "take" only before a possessive; the word after "of" opens a noun phrase.
const OFF_BASE: &str = "kill turn switch pay show call cut shut put kick finish cool doze nod wipe ward fend brush shake rip tear peel seal run get fall jump lay drop set log take";
const OFF_INFLECTED: &str = "kills killed turns turned switches switched pays paid shows showed calls called cuts shuts puts kicks kicked finishes finished cools \
    cooled dozes dozed nods nodded wipes wiped wards warded fends fended brushes brushed shakes shook rips ripped tears tore peels peeled \
    seals sealed runs ran gets got falls fell jumps jumped lays laid drops dropped sets logs logged";
const OFF_BEFORE: &str = "i you he she we they it do does did don't doesn't didn't dont will would can could shall should may might must won't can't couldn't \
    wouldn't shouldn't i'll you'll we'll they'll he'll she'll to please and then just never always not";
const OFF_NEXT: &str = "the a an my your his her its our their this that these those another some all it them him me us everything everyone";
static OF_OFF: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’-])([A-Za-z]+)[ \t]+(of)(?=[ \t]+([A-Za-z]+)(?![{WC}'’-]))")));
static LAST_LETTERS: LazyLock<Regex> = LazyLock::new(|| re(r"[A-Za-z']+"));

// Switch soundalike (merge adds it where nothing else edits): "who's" before a word and a be verb is
// "whose" ("Who's car is this?": "who is car is" is no sentence). Not before a word that follows "who's" itself ("there", "ready", "been", an -ing,
// -ed or -ly word).
static WHOSE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’])([Ww])ho['’]s[ \t]+([a-z]+)[ \t]+(?:is|was|are|were)(?![{WC}'’])")));
const WHOSE_NOT: &str = "there here next that this it in out up down on off ready right wrong not never also still really just always even only been being \
    the a an to so very too now then back home first last online inside outside over away around all";

/// Two slips of the models, mended (rules_new.py mend): "am living" -> "have living" lacks its "been", and "Its realy good" -> "It's was really good"
/// ("It's was really good") has a verb too many.
pub fn mend(src: &str, edits: Vec<Edit>) -> Vec<Edit> {
    let chars: Vec<char> = src.chars().collect();
    let text = |a: usize, b: usize| chars_str(&chars[a..b]);
    let ing = |s: &str| s.split_whitespace().next().is_some_and(|w| w.len() > 4 && w.ends_with("ing"));
    let next_ing: Vec<bool> = edits.iter().map(|e| {
        let after = text(e.end, chars.len());
        let gap = after.len() - after.trim_start_matches(' ').len();
        gap == 1 && ing(edits.iter().find(|f| f.start == e.end + 1).map_or(&after[1..], |f| f.replacement.as_str()))
    }).collect();
    edits.into_iter().zip(next_ing).map(|(mut e, ing)| {
        let old = text(e.start, e.end).to_lowercase();
        if ing && ["am", "is", "are", "'m", "'re"].contains(&old.as_str()) && ["have", "has", "'ve"].contains(&e.replacement.as_str()) {
            e.replacement += " been";
        }
        for (clitic, verb) in [("'s", "was"), ("'s", "is"), ("'re", "are"), ("'re", "were")] {
            if !old.split(' ').any(|w| w == verb) {
                e.replacement = e.replacement.replace(&format!("{clitic} {verb} "), &format!("{clitic} "));
            }
        }
        e
    }).collect()
}

/// rules_new.py whose_edits: edits for "who's" -> "whose" in `src` (see above).
pub fn whose_edits(src: &str) -> Vec<Edit> {
    let idx = Idx::new(src);
    WHOSE.captures_iter(src).flatten()
        .filter(|c| !WHOSE_NOT.split_whitespace().any(|x| x == &c[2]) && !(c[2].len() > 4 && ["ing", "ed", "ly"].iter().any(|x| c[2].ends_with(x))))
        .map(|c| {
            let at = idx.at(c.get(0).unwrap().start());
            Edit { start: at, end: at + 5, replacement: format!("{}hose", &c[1]) }
        })
        .collect()
}

/// Edits for "of" -> "off" over the masked sentence `m` (see above); `idx` turns its byte offsets into characters.
fn of_off_edits(m: &str, idx: &Idx) -> Vec<Edit> {
    let has = |list: &str, w: &str| list.split_whitespace().any(|x| x == w);
    let mut out = Vec::new();
    for c in OF_OFF.captures_iter(m).flatten() {
        let (verb, next) = (c[1].to_lowercase(), c[3].to_lowercase());
        if !has(OFF_NEXT, &next) || (verb == "take" && !["my", "your", "his", "her", "our", "their"].contains(&next.as_str())) {
            continue;
        }
        let before = &m[..c.get(0).unwrap().start()];
        let prev = LAST_LETTERS.find_iter(before).flatten().last().map_or(String::new(), |x| x.as_str().to_lowercase());
        let start = !before.chars().any(|ch| ch.is_ascii_alphanumeric()) || before.trim_end().ends_with(['.', '!', '?']);
        if (has(OFF_BASE, &verb) && (start || has(OFF_BEFORE, &prev))) || (has(OFF_INFLECTED, &verb) && !start && !DETERMINERS.contains(&prev.as_str())) {
            let of = c.get(2).unwrap();
            out.push(Edit { start: idx.at(of.start()), end: idx.at(of.end()), replacement: "off".into() });
        }
    }
    out
}

// "too" for "to": after a word that takes an infinitive, before a base-form verb that cannot be an adjective ("too close", "too fast": silent)
const INFINITIVE_AFTER: &str = "want wants wanted need needs needed have has had going try tries tried trying like likes liked love loved hate hated wish \
    wished hope hoped plan planned decide decided begin began start started forget forgot remember able ought how used supposed allowed ready afraid \
    ask asked tell told wait waiting chance time way";
const ADJECTIVE_VERBS: &str = "close fast hard late slow cheap free clean clear dry wet open empty safe sure warm cool near right wrong fair thin tight rough \
    smooth calm quiet sharp mean fine fit pure rare ripe poor rich steep tame still even last back long short bare blind bland blue dull faint firm \
    flat grey green ill loose mild neat pale plain prime proud tough weak strong light heavy dark bright cold hot sweet sour fresh full ugly pretty \
    busy easy happy angry crazy lazy lonely odd real fake dear nice kind cute";
static TOO: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’@#/.-])([{WC}]+) (too) ([a-z]+)(?![{WC}'’@/-])")));

/// The switch too: "too" -> "to" in the merged sentence `out` (after the other edits, so "ned too worry" is read as "need too worry").
pub fn too_fix(rules: &Rules, lang: &Lang, out: &str) -> String {
    if !rules.too || !out.contains(" too ") || code_tokens(out) >= 2 {
        return out.to_string();
    }
    let m = masked(out);
    let idx = Idx::new(&m);
    let mut chars: Vec<char> = out.chars().collect();
    let found: Vec<_> = TOO.captures_iter(&m).flatten().collect();
    for c in found.iter().rev() {
        let (before, verb) = (c.get(1).unwrap().as_str().to_lowercase(), c.get(3).unwrap().as_str());
        if listed(INFINITIVE_AFTER, &before) && lang.bases.get(verb).is_some_and(|b| b.contains(verb)) && !listed(ADJECTIVE_VERBS, verb) {
            let w = c.get(2).unwrap();
            chars.splice(idx.at(w.start())..idx.at(w.end()), "to".chars());
        }
    }
    chars_str(&chars)
}

// ---------------------------------------------------------------------------------------------- dup, than (text steps on the merged sentence)
static DUP: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?i)(?<![{WC}'’@#/.-])([{WC}]+)((?: \1)+)(?![{WC}'’@/-])")));
/// never doubled on purpose ("see how how many"); not "when" ("say when when ready") or "who" ("Doctor Who who")
const DUP_ALSO: &[&str] = &["how", "why", "where", "which", "whose", "whom", "been", "are", "have", "be", "would", "not", "what", "was", "were", "has", "can", "could", "should", "will", "might", "must", "does", "other", "who", "if", "being", "just", "because", "before", "any", "get", "both", "after", "through", "given", "most", "since", "whether", "without", "behind", "while", "every", "also", "during", "it's", "each", "until", "around", "against", "one", "some", "them", "between", "like", "make", "said", "knows", "thing", "people", "under", "against", "another", "barely", "hardly", "nearly", "almost", "already", "maybe", "perhaps", "even", "usually", "sometimes", "finally", "suddenly", "eventually", "recently", "actually", "probably", "definitely"];
/// Before one of these (up to five words back) a doubled "in" or "on" may be right: "turn it on on Monday".
const PARTICLE_VERBS: &str = "log logs logged logging sign signs signed signing turn turns turned turning switch switches switched switching hand hands handed handing come comes came coming go goes went going look looks looked looking take takes took taken taking stand stands stood standing check checks checked checking fill fills filled filling bring brings brought bringing move moves moved moving get gets got getting gotten let lets letting break breaks broke broken breaking give gives gave given giving call calls called calling stop stops stopped stopping drop drops dropped dropping put puts putting keep keeps kept keeping stay stays stayed staying hold holds held holding hang hangs hung hanging pull pulls pulled pulling plug plugs plugged plugging tune tunes tuned kick kicks kicked kicking set sets setting fit fits fitted sleep sleeps slept sleeping live lives lived living join joins joined joining cash type types typed typing step steps stepped stepping walk walks walked walking run runs ran running drive drives drove driving fly flies flew flying settle settles settled settling zoom zooms zoomed zooming tap taps tapped tapping dive dives dived diving press pressed push pushed lock locks locked locking pass passes passed passing carry carries carried start started creep creeps lay lays laid load loads loaded try tries tried trying build built sit sits sat sitting bed breakfast";

/// Whether the doubled word `w` is a slip; `before`: the text up to it, `rest`: its copies (rules_new.py dup_word).
fn dup_word(w: &str, before: &str, rest: &str) -> bool {
    if w == "in" || w == "on" {
        let low = before.to_lowercase();
        let last: Vec<&str> = low.split(|c: char| !(c.is_ascii_lowercase() || c == '\'')).filter(|v| !v.is_empty()).collect();
        return !rest.contains(char::is_uppercase) && !last.iter().rev().take(5).any(|v| PARTICLE_VERBS.split(' ').any(|p| p == *v));
    }
    if w == "is" {
        // not "What he needs is is", "the way it is is fine", "Is is a word?"
        const ASKED: [&str; 10] = ["what", "whatever", "how", "who", "whoever", "where", "why", "when", "all", "which"];
        let low = before.to_lowercase();
        let near: Vec<&str> = low.rsplit(['.', '!', '?']).next().unwrap_or("").split(|c: char| !(c.is_ascii_lowercase() || c == '\'')).filter(|v| !v.is_empty()).collect();
        return !rest.contains(char::is_uppercase) && near.last().is_some_and(|v| !["it", "this", "that", "he", "she", "there"].contains(v)) && !near.iter().any(|v| ASKED.contains(v));
    }
    (CLOSED_CLASS.contains(&w) || DUP_ALSO.contains(&w)) && !DUP_SKIP.contains(&w) && (w == "i" || !rest.split_whitespace().any(|t| t.starts_with(char::is_uppercase)))
}
const DUP_SKIP: [&str; 9] = ["her", "my", "in", "on", "off", "up", "out", "over", "by"]; // "give her her book", "my my!"; particles after a verb: "turn it on on Monday"

/// The switch dup: a doubled closed-class word is dropped ("the the" -> "the"), same CLOSED_CLASS as gate (c). One plain space between the
/// two (a line break, a comma or a dash keeps them), the second not capitalized ("The The" is a name), never "had had", "that that".
pub fn dup_fix(rules: &Rules, out: &str) -> String {
    if !rules.dup || code_tokens(out) >= 2 {
        return out.to_string();
    }
    let m = masked(out);
    let idx = Idx::new(&m);
    let mut chars: Vec<char> = out.chars().collect();
    let found: Vec<_> = DUP.captures_iter(&m).flatten().collect();
    for c in found.iter().rev() {
        let (first, rest) = (c.get(1).unwrap(), c.get(2).unwrap());
        let before = &m[..first.start()];
        let name = first.as_str().starts_with(char::is_uppercase) && first.as_str() != "I" && before.ends_with(char::is_whitespace)
            && before.trim_end().chars().last().is_some_and(|c| !".?!\"'(".contains(c)); // "the Will will", "Doctor Who who"
        if !name && dup_word(&first.as_str().to_lowercase(), before, rest.as_str()) {
            chars.drain(idx.at(first.end())..idx.at(rest.end()));
        }
    }
    chars_str(&chars)
}

const COMPARATIVES: &str = "more less fewer greater faster quicker slower bigger smaller larger better worse higher lower longer shorter easier harder stronger weaker \
    cheaper older younger newer taller deeper wider thinner thicker heavier lighter cleaner safer smarter happier richer poorer louder quieter simpler \
    cheaper faster nicer finer tighter looser wiser busier closer cooler warmer colder hotter cleverer sooner";
const BEFORE_COMPARATIVE: &str = "the one once no any"; // "the more that I think", "no more that 10": left
const NOT_A_NAME: &str = "i i'm i'll i've i'd the this that these those he she it we they you there here what when where who why how which if as and but or so then \
    also just not all my our your his her its their in on at for to of with a an is are was were be do does did can will would should could one some any no";
const AFTER_THAN: &str = "before ever usual expected anticipated previously normal ours mine yours hers theirs";
static THAT: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{WC}'’@#/.-])([{WC}]+) (that) (?=\S)")));
static NEXT_TOKENS: LazyLock<Regex> = LazyLock::new(|| re(r"^(\S+)(?: +(\S+))?"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"^[$£€]?\p{Nd}[\p{Nd},.]*%?$"));
static NAME: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[A-Z][{WC}'’-]*$")));
static STOPS: LazyLock<Regex> = LazyLock::new(|| re(r"[,.;:!?]"));
static BEFORE_WORD: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[{WC}'’]+")));

/// The switch than: "that" -> "than" after a comparative when what follows reads as a comparison object: a number ("more that 10"), a name
/// ("faster that Grammarly") or one of a few words ("better that before"). The object must end its clause (a stop, a comma, the end, "and" /
/// "or" / "but"), so a clause ("faster that Bob left") is left; numbers need no end, except after "better" / "worse".
pub fn than_fix(rules: &Rules, out: &str) -> String {
    if !rules.than || !out.contains(" that ") || code_tokens(out) >= 2 {
        return out.to_string();
    }
    let m = masked(out);
    let idx = Idx::new(&m);
    let mut chars: Vec<char> = out.chars().collect();
    let found: Vec<_> = THAT.captures_iter(&m).flatten().collect();
    for c in found.iter().rev() {
        let (comp, that) = (c.get(1).unwrap(), c.get(2).unwrap());
        if !listed(COMPARATIVES, &comp.as_str().to_lowercase()) {
            continue;
        }
        let before = BEFORE_WORD.find_iter(&m[..comp.start()]).flatten().last().map(|w| w.as_str().to_lowercase());
        if before.is_some_and(|w| listed(BEFORE_COMPARATIVE, &w)) {
            continue;
        }
        let Some(nxt) = NEXT_TOKENS.captures(&m[that.end() + 1..]).ok().flatten() else { continue };
        let x = nxt.get(1).unwrap().as_str();
        let y = nxt.get(2).map(|y| y.as_str().to_lowercase());
        let word = x.trim_end_matches([',', '.', ';', ':', '!', '?', ')', '"', '\'', '”', '’']);
        if word.is_empty() || x.starts_with(['"', '\'', '“', '‘', '(', '[']) {
            continue;
        }
        let ends = STOPS.is_match(&x[word.len()..]).unwrap_or(false) || y.as_deref().is_none_or(|y| ["and", "or", "but", "nor"].contains(&y));
        let ok = if NUMBER.is_match(word).unwrap_or(false) {
            ends || !matches!(comp.as_str().to_lowercase().as_str(), "better" | "worse")
        } else if NAME.is_match(word).unwrap_or(false) && !listed(NOT_A_NAME, &word.to_lowercase()) {
            ends
        } else {
            ends && listed(AFTER_THAN, &word.to_lowercase())
        };
        if ok {
            chars.splice(idx.at(that.start())..idx.at(that.end()), "than".chars());
        }
    }
    chars_str(&chars)
}

/// The edit only restores the letters of a mangled word ("That;s" -> "That's", "shoul dn't" -> "shouldn't"): the voice filters in
/// edits.rs `suggestions` leave it alone. Only while semi or split is on; an apostrophe is never lost ("I'm" -> "Im" is not this).
pub fn respelled(rules: &Rules, old: &str, new: &str) -> bool {
    if !(rules.semi || rules.split) {
        return false;
    }
    let letters = |t: &str| t.to_lowercase().chars().filter(char::is_ascii_lowercase).collect::<String>();
    let (had, has) = (old.matches(' ').count(), new.matches(' ').count());
    let joined = rules.split && (had > has || had == has && had > 0 && old.to_lowercase() != new.to_lowercase()); // or moved ("th eworld"), never a space ADDED ("everyday" -> "every day")
    let semi = rules.semi && old.contains(';') && !new.contains(';');
    (joined || semi) && letters(old) == letters(new) && new.matches('\'').count() >= old.matches('\'').count() && !letters(new).is_empty()
}

#[cfg(test)]
mod tests {
    //! nitpicky_model/test_rules_new.py, case for case. The dictionary and verb list are the Light folder's (data/onnx/browser2-heads,
    //! not in git; NITPICKY_DATA_ROOT names another checkout): without them the tests that need a dictionary are skipped.
    use super::*;
    use std::path::Path;
    use std::sync::LazyLock;

    pub(crate) struct Fx {
        pub spell: Spell,
        pub bases: HashMap<String, HashSet<String>>,
    }

    pub(crate) static FX: LazyLock<Option<Fx>> = LazyLock::new(|| {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let dir = root.join("data/onnx/browser2-heads");
        if !dir.join("spelling.json").exists() {
            eprintln!("skipped: no {}", dir.display());
            return None;
        }
        let spell = Spell::load(&crate::tagger::read_json(&dir.join("spelling.json")).unwrap());
        let verbs = std::fs::read_to_string(dir.join("verb-form-vocab.txt")).unwrap();
        let lines: Vec<&str> = verbs.split_whitespace().collect();
        Some(Fx { spell, bases: crate::grammar::bases_of(&lines) })
    });

    fn with_lang(f: impl FnOnce(&Lang)) {
        if let Some(fx) = &*FX {
            f(&Lang { spell: &fx.spell, bases: &fx.bases });
        }
    }

    fn apply(text: &str, edits: &[Edit]) -> String {
        let chars: Vec<char> = text.chars().collect();
        let (mut out, mut at) = (String::new(), 0);
        for e in edits {
            out.extend(&chars[at..e.start]);
            out += &e.replacement;
            at = e.end;
        }
        out.extend(&chars[at..]);
        out
    }

    /// test_rules_new.one: merge with the models silent, only the rules' own edits (the sentence stage's pre edits, then too_fix).
    fn one(rules: &Rules, lang: &Lang, src: &str) -> String {
        let fixed = apply(src, &pre_edits(rules, lang, src)).split_whitespace().collect::<Vec<_>>().join(" ");
        too_fix(rules, lang, &fixed)
    }

    #[test]
    fn bracket() {
        let fix = [("dr johnson(who is x and y)tried to fix the car.", "dr johnson (who is x and y) tried to fix the car."),
            ("He left(and never came back)yesterday.", "He left (and never came back) yesterday."),
            ("We went home(it was late)and slept.", "We went home (it was late) and slept."),
            ("Mixed(a very odd case) ok.", "Mixed (a very odd case) ok."),
            ("It ended (who knew why)and then began.", "It ended (who knew why) and then began."),
            ("He left(and never came back) yesterday.", "He left (and never came back) yesterday.")];
        for (s, want) in fix {
            assert_eq!(bracket_space(s), want, "{s}");
        }
        let keep = ["word(s)", "Send the file(s) to me.", "f(x)", "print(x)", "a(1)", "Thanks :)", "1) first item\n2) second item", "(s)he said so",
            "see en.wikipedia.org/wiki/A_(b)", "See https://en.wikipedia.org/wiki/Foo_(bar baz) for more.", "Use `foo(bar baz)tried` here.",
            "The [x] box and {x} stay.", "He left (and never came back) yesterday.", "x = foo(a b);\ny = bar(c d);", "call run(a, b) now",
            "He said (who is x. y)tried it.", "It's (really) fine", "build CMS in React JSX(XML-like) for Firebase", "in kelantan( u might may not know) ok",
            "end(of the line", "line)of text", "", "()ok", "a)b c(d",
            "print(\"hello world\")", "foo(bar baz)", "obj.method(first second)", "my_func(first second)", "echo('two words')", "call(\u{201c}one two\u{201d})"];
        for s in keep {
            assert_eq!(bracket_space(s), s, "{s}");
        }
        // non-ASCII text before the bracket keeps the positions right
        assert_eq!(bracket_space("Café(and more)olé."), "Café (and more) olé.");
    }

    #[test]
    fn title() {
        with_lang(|l| {
            let fix = [("I met dr johnson today.", "I met Dr. johnson today."), ("Please ask mrs Jones about it.", "Please ask Mrs. Jones about it."),
                ("I think mr smith knows. He said so.", "I think Mr. smith knows. He said so."), ("Then ms lee left.", "Then Ms. lee left."),
                ("Call dr. Patel now.", "Call Dr. Patel now.")];
            for (s, want) in fix {
                assert_eq!(title_abbrev(l, s, s), want, "{s}");
            }
            let keep = ["I called the dr said so.", "My dr said I should rest.", "I saw 50 ms later.", "It took a few ms longer. I waited.",
                "dr johnson came and left.", // all lowercase: the writer's style (lower_guard)
                "I met Dr. Johnson today.", "I met Dr Johnson today.", "I wonder what dr said.", "Then we ate.", "I like ms-dos.",
                "I use ms Word daily.", "Our ms Teams call ran long.", "Open ms Excel now.", "Try ms PowerPoint today.", "Is ms Edge fast?"];
            for s in keep {
                assert_eq!(title_abbrev(l, s, s), s, "{s}");
            }
            // the capitals check reads the writer's text: a lowercase src keeps the style even when the output has a capital
            assert_eq!(title_abbrev(l, "then dr johnson came", "Then dr johnson came"), "Then dr johnson came");
        });
    }

    #[test]
    fn verb_forms() {
        // The cases of test_rules_new.py's test_verb_forms
        with_lang(|l| {
            for (s, want) in [("He don't know.", "He doesn't know."), ("He don't know the answer.", "He doesn't know the answer."), ("He don't want to go.", "He doesn't want to go."), ("She dont like it.", "She doesnt like it."), ("it don’t matter", "it doesn’t matter"), ("SHE DON'T CARE", "SHE DOESN'T CARE"), ("I seen it yesterday.", "I saw it yesterday."), ("I seen that movie twice.", "I saw that movie twice."), ("They seen it twice.", "They saw it twice."), ("the man I seen", "the man I saw"), ("i seen u", "i saw u")] {
                assert_eq!(over_regular(l, s), want, "{s}");
            }
            for s in ["He doesn't know.", "Don't he know?", "They don't know.", "I don't know.", "Have you seen it?", "Had they seen it", "I've seen it.", "I have never seen it.", "the things I've seen", "Has she seen it?", "Was he seen leaving?", "They'd seen it.", "Having they seen it", "see `he don't` in the code", "The hedont file", "Seen it."] {
                assert_eq!(over_regular(l, s), s, "{s}");
            }
        });
    }

    #[test]
    fn over_regularized_edits_are_their_own_rule() {
        let edit = |old: &str, new: &str| is_contraction_edit(old, &Edit { start: 0, end: old.len(), replacement: new.into() });
        assert!(edit("dont", "don't") && !edit("runned", "ran") && !edit("Catched", "Caught"));
    }

    #[test]
    fn over_regularized() {
        with_lang(|l| {
            let fix = [("The company grew and many companys came.", "The company grew and many companies came."),
                ("She layed it down.", "She laid it down."), ("He runned home fast.", "He ran home fast."),
                ("They have runned a lot.", "They have run a lot."), ("I goed there.", "I went there."), ("She teached me.", "She taught me."),
                ("Two childs played.", "Two children played."), ("Teached by wifes.", "Taught by wives."), ("Layed out.", "Laid out."),
                ("We buyed bread.", "We bought bread."), ("I have eated.", "I have eaten.")];
            for (s, want) in fix {
                assert_eq!(over_regular(l, s), want, "{s}");
            }
            let keep = ["She learned fast.", "He hanged the picture.", "The knifes were sharp.", // real words (dictionary)
                "see `runned` in the code", "http://x.co/runned", "@runned went", "#layed", "word_layed", "The children laid it down.", "Companies",
                "He wanna go.", "Mans world", "Then Sayd offers help.", "He runs with Layed Jones."];
            for s in keep {
                assert_eq!(over_regular(l, s), s, "{s}");
            }
            // the fix must be a dictionary word, the word must not be one
            assert_eq!(over_regular(l, "zzzed"), "zzzed");
            assert_eq!(over_regular(l, "a thesises text"), "a theses text");
        });
    }

    #[test]
    fn text_rules_and_switches() {
        with_lang(|l| {
            let s = "I met dr johnson(who is x and y)tried and layed it.";
            let run = |rules: &Rules| apply_text(rules, l, s, s, "us");
            assert_eq!(Rules::default(), Rules::all(true), "every rule is on by default (the spelling dialect too)");
            assert_eq!(run(&Rules::default()), "I met Dr. johnson (who is x and y) tried and laid it.");
            assert_eq!(run(&Rules::only(&["bracket"])), "I met dr johnson (who is x and y) tried and layed it.");
            assert_eq!(run(&Rules::only(&["title"])), "I met Dr. johnson(who is x and y)tried and layed it.");
            assert_eq!(run(&Rules::only(&["overreg"])), "I met dr johnson(who is x and y)tried and laid it.");
            assert_eq!(run(&Rules::only(&["bracket", "title", "overreg"])), "I met Dr. johnson (who is x and y) tried and laid it.");
            assert_eq!(run(&Rules::only(&[])), s, "all off: no change");
        });
    }

    #[test]
    fn gate_a_full_sentence() {
        assert!(reads_as_sentence("The quick brown fox jumps over it.") && !reads_as_sentence("Tips for better sleep"));
        assert!(!reads_as_sentence("- apples and pears") && reads_as_sentence("one two three four five six seven"));
        assert!(!reads_as_sentence("but I think so") && reads_as_sentence("but I think so. and then more"));
        assert!(!reads_as_sentence("3) pears") && !reads_as_sentence("  * item one"));
        assert_eq!(line_at("first line\nsecond line", 0), "first line");
        assert_eq!(line_at("first line\nsecond line", 12), "second line");
    }

    #[test]
    fn gate_b_a_an() {
        let sure = [("apple", "an"), ("umbrella", "an"), ("hour", "an"), ("honest", "an"), ("car", "a"), ("university", "a"), ("user", "a"), ("one-time", "a"),
            ("egg", "an"), ("European", "a"), ("house", "a"),
            ("unanswered", "an"), ("unanimous", "a"), ("usable", "a"), ("FBI", "an"), ("MRIs", "an"), ("MSc", "an"), ("US", "a"), ("UFO", "a"), ("EU", "an"), ("SUV", "an"), ("A", "an"), ("B", "a"), ("8", "an"), ("11th", "an"), ("18,000", "an"), ("1st", "a"), ("100", "a"), ("80s", "an"), ("110", "a"), ("NBA", "an"), ("BBC", "a"), ("MP3", "an")];
        for (w, a) in sure {
            assert_eq!(a_an(w), Some(a), "{w}");
        }
        for w in ["historic", "historical", "SAT", "NATO", "SQL", "1800s", "1100", "herb", "hotel", "habitual", "heroic"] {
            assert_eq!(a_an(w), None, "{w}");
        }
    }

    #[test]
    fn gate_c_repeat() {
        assert_eq!(repeated_dup("It was the the best day.", 7, 14).as_deref(), Some("the"));
        assert_eq!(repeated_dup("I knew that that was wrong.", 7, 16).as_deref(), Some("that"));
        assert_eq!(repeated_dup("It was fine.", 0, 4), None);
        assert_eq!(repeated_dup("Café café ok", 0, 4).as_deref(), Some("café"));
        assert!(CLOSED_CLASS.contains(&"the") && CLOSED_CLASS.contains(&"to") && CLOSED_CLASS.contains(&"of") && CLOSED_CLASS.contains(&"and"));
        assert!(!CLOSED_CLASS.contains(&"that") && !CLOSED_CLASS.contains(&"had"));
    }

    #[test]
    fn gate_d_discourse_words() {
        assert!(comma_bad_after("However", Some("hard")) && comma_bad_after("However", Some("much")));
        assert!(comma_bad_after("Besides", Some("the")) && comma_bad_after("Nowadays", Some("quickly")));
        assert!(!comma_bad_after("However", Some("the")) && !comma_bad_after("Nowadays", Some("people")) && !comma_bad_after("However", None));
        assert!(!comma_bad_after("Nowadays", Some("family")) && !comma_bad_after("However", Some("he")));
        // A multi-word marker never modifies the next word; the preposition test stays
        assert!(!comma_bad_after("For example", Some("many")) && !comma_bad_after("In fact", Some("really")) && comma_bad_after("In addition", Some("to")));
        assert!(comma_bad_after("However", Some("many")));
    }

    #[test]
    fn semi() {
        with_lang(|l| {
            let fix = [("That;s where Harper comes in.", "That's where Harper comes in."), ("I do not know, don;t ask.", "I do not know, don't ask."),
                ("I;m here.", "I'm here."), ("Then we;re done.", "Then we're done."), ("They;ve left and you;ll see.", "They've left and you'll see."),
                ("She;d go.", "She'd go.")];
            let keep = ["a;b", "x;y", "Wait; next thing.", "one;two", "see `don;t` here", "it was fine ;s", "http://x.co/a;s", "Use;this now", "I said;t", "cats;s"];
            let off = Rules::only(&[]);
            for s in fix.iter().map(|f| f.0).chain(keep) {
                assert_eq!(one(&off, l, s), s, "off: nothing changes: {s}");
            }
            let on = Rules::only(&["semi"]);
            for (s, want) in fix {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            for s in keep {
                assert_eq!(one(&on, l, s), s, "{s}");
            }
            assert!(pre_edits(&on, l, "x = foo;s\ny = bar;t\nz = 1;\nw = 2;").is_empty(), "code-like text is left alone");
        });
    }

    /// The same cases as test_rules_new.py's test_contractions_missing_apostrophe ("im" must not become "Im").
    /// As in test_rules_new.py's test_contractions_names_paths_foreign_and_toggle: no fix in another language, in a name or in a path;
    /// tied to the older toggle "contractions".
    #[test]
    fn contractions_names_paths_foreign_and_toggle() {
        with_lang(|l| {
            let keep = ["Wir sehen uns im nächsten Jahr bei meiner Schwester.", "Ich bin im schönen Garten.", "Jony Ive designed the iPhone.", "Mr. Im said hello to me.",
                "Mr Im said hello to me.", "Dr. Im said hello to me.", "Prof Im said hello to me.", "Open C:\\Users\\im\\docs.", "Open /home/im/docs now.", "Open ~/im\\docs now."];
            let on = Rules::only(&["contractions_missing_apostrophe"]);
            for s in keep {
                assert_eq!(one(&on, l, s), s, "{s}");
            }
            for (s, want) in [("Yeah Im fine.", "Yeah I'm fine."), ("yeah Im fine.", "yeah I'm fine."), ("Thanks Im done.", "Thanks I'm done."), ("So yeah Im fine.", "So yeah I'm fine."),
                ("Thank you. Dont go.", "Thank you. Don't go."), ("Hello there, im making a bot.", "Hello there, I'm making a bot.")] {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            // parity with test_rules_new.py's test_contractions_guard_counts_letters_only: a number sign or a unit (No: ½, km²) is not a letter, so it never makes a sentence look foreign
            for (s, want) in [("I walked 12 km² today and im tired.", "I walked 12 km² today and I'm tired."), ("I ate ½ of it and im full.", "I ate ½ of it and I'm full."),
                ("It was 5 m³ in total and ive checked.", "It was 5 m³ in total and I've checked.")] {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            // slang with a few unknown words is still English
            let slang = "I wish grogu looked cooler. I dont fw his beskar.";
            assert!(!l.spell.foreign(slang), "slang is no other language");
            assert_eq!(one(&on, l, slang), "I wish grogu looked cooler. I don't fw his beskar.", "slang");
            // tied to the toggle "contractions" (the older rule): off there, off here
            use crate::rules::Sw;
            let src = "Hello there, im making a bot.";
            assert!(pre_edits(&Rules::of(&Sw::default()), l, src).len() == 1);
            assert!(pre_edits(&Rules::of(&Sw { contractions: false, ..Sw::default() }), l, src).is_empty(), "contractions off: this rule is off");
            assert!(pre_edits(&Rules::of(&Sw { contractions_missing_apostrophe: false, ..Sw::default() }), l, src).is_empty());
        });
    }

    #[test]
    fn contractions_missing_apostrophe() {
        with_lang(|l| {
            let fix = [("Hello there, im making a bot.", "Hello there, I'm making a bot."), ("Im sure.", "I'm sure."), ("I think ive seen it.", "I think I've seen it."),
                ("Dont go.", "Don't go."), ("We dont know.", "We don't know."), ("She doesnt care, and he didnt either.", "She doesn't care, and he didn't either."),
                ("It isnt fine and it wasnt fine.", "It isn't fine and it wasn't fine."), ("They arent here and werent there.", "They aren't here and weren't there."),
                ("You couldnt, shouldnt, wouldnt.", "You couldn't, shouldn't, wouldn't."), ("We havent, she hasnt, he hadnt.", "We haven't, she hasn't, he hadn't."),
                ("Youre right, theyre late, thats odd, whats up?", "You're right, they're late, that's odd, what's up?"),
                ("Weve seen it, youve seen it, theyve seen it.", "We've seen it, you've seen it, they've seen it."),
                ("I cant go home.", "I can't go home."), ("She cant stand it.", "She can't stand it."), ("Cant wait!", "Can't wait!"), ("Why cant you come?", "Why can't you come?"),
                ("It wont work.", "It won't work."), ("The app wont start.", "The app won't start."), ("She said she wont go.", "She said she won't go."),
                ("Id like a coffee.", "I'd like a coffee."), ("Ok. id rather stay.", "Ok. I'd rather stay."), ("Ill be there.", "I'll be there."),
                ("Fine. ill see you.", "Fine. I'll see you."), ("Yes and ill call you.", "Yes and I'll call you."),
                ("Thats it. Im done and dont ask.", "That's it. I'm done and don't ask."), ("Hello, Im here. I really dont mind.", "Hello, I'm here. I really don't mind."),
                ("It still dosent work, it dosnt help and it doesent matter.", "It still doesn't work, it doesn't help and it doesn't matter."),
                ("We didint go, I dident see it, I havnt been, they arnt here, we wernt there and I dnt know.",
                 "We didn't go, I didn't see it, I haven't been, they aren't here, we weren't there and I don't know.")];
            let keep = ["The cant of politicians is tiresome.", "His hypocritical cant went on and on.", "It was his wont to wake early.", "As was her wont, she left.",
                "He was wont to leave.", "They were wont to sing.", "Show your id at the door.", "The id and the ego.", "She felt ill today.", "An ill wind blew.",
                "Ill health followed.", "Ill people need rest.", "He was ill and tired.", "IM me later.", "DONT SHOUT.", "I cant.", "The id of the user is 5.",
                "see @dont or example.com/thats", "Use `dont` here.", "Well, we were there.", "The shell is hell, its fine.", "im.py is a file.", "im = Image.open(x)",
                "Im Wald steht ein Baum.", "A wont of habit.", "Their cant is odd.", "Political cant go on.", "See http://x.co/dont now.",
                "Ill, Bob and Eve.", "Id Software made it."];
            let off = Rules::only(&[]);
            for s in fix.iter().map(|f| f.0).chain(keep) {
                assert_eq!(one(&off, l, s), s, "off: nothing changes: {s}");
            }
            let on = Rules::only(&["contractions_missing_apostrophe"]);
            for (s, want) in fix {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            for s in keep {
                assert_eq!(one(&on, l, s), s, "{s}");
            }
            assert!(pre_edits_caps(&on, l, "i think im late", false).is_empty() && !pre_edits_caps(&on, l, "i think im late", true).is_empty(), "all-lowercase text: silent");
            assert!(pre_edits(&on, l, "x = im;\ny = dont;\nz = 1;\nw = 2;").is_empty(), "code-like text is left alone");
            // a model's capital on the same word stays ("Thank you. dont go." with the model's "Dont")
            let src = "Thank you. dont go.";
            let model = [Edit { start: 11, end: 15, replacement: "Dont".into() }];
            let kept = keep_model_capital(src, pre_edits(&on, l, src), &model);
            assert_eq!(apply(src, &kept), "Thank you. Don't go.");
            // a model that restored the apostrophe and fixed more ("dont" -> "doesn't") keeps its edit
            let dont = "He dont like coffee.";
            let model = [Edit { start: 3, end: 7, replacement: "doesn't".into() }];
            let kept = fold_contractions(dont, pre_edits(&on, l, dont), &mut [&mut model.to_vec(), &mut Vec::new()]);
            assert!(kept.is_empty(), "the model's doesn't stays");
            let ill = "I think ill go.";
            let kept = fold_contractions(ill, pre_edits(&on, l, ill), &mut [&mut vec![Edit { start: 8, end: 11, replacement: "you'll".into() }], &mut Vec::new()]);
            assert_eq!(kept.len(), 1, "another contraction over the same word does not hold the fix back");
            // a fix inside a larger model edit goes into that edit (the model's stop and capital stay)
            let src = "Yes it disappeared thats how it works.";
            let fold = |model: Edit| {
                let mut main = vec![model];
                let mut first: Vec<Edit> = Vec::new();
                let pre = fold_contractions(src, pre_edits(&on, l, src), &mut [&mut main, &mut first]);
                let pre = keep_model_capital(src, pre, &main);
                let kept: Vec<Edit> = pre.iter().cloned().chain(main.into_iter().filter(|e| !pre.iter().any(|p| e.start < p.end && p.start < e.end || e.start == p.start))).collect();
                let mut kept = kept;
                kept.sort_by_key(|e| e.start);
                apply(src, &kept)
            };
            assert_eq!(fold(Edit { start: 7, end: 24, replacement: "disappeared. Thats".into() }), "Yes it disappeared. That's how it works.", "folded");
            assert_eq!(fold(Edit { start: 7, end: 24, replacement: "disappeared. That's".into() }), "Yes it disappeared. That's how it works.", "already there");
            let src2 = "Well, I think im late, ok.";
            let mut main = vec![Edit { start: 8, end: 16, replacement: "thought we are".into() }];
            let pre = fold_contractions(src2, pre_edits(&on, l, src2), &mut [&mut main, &mut Vec::new()]);
            assert!(pre.is_empty() && main[0].replacement == "thought we are", "a larger edit that rewrote the word keeps its edit");
            // the meaning guard: a larger edit that drops the negation the fix restores loses to the fix
            let src3 = "The place still dosent feel like home.";
            let mut main = vec![Edit { start: 10, end: 22, replacement: "still does".into() }];
            let pre = fold_contractions(src3, pre_edits(&on, l, src3), &mut [&mut main, &mut Vec::new()]);
            assert_eq!(pre.len(), 1, "a negation dropped: the fix wins");
            assert_eq!(apply("Hello there, im making a bot.", &keep_model_capital("Hello there, im making a bot.", pre_edits(&on, l, "Hello there, im making a bot."),
                &[Edit { start: 13, end: 15, replacement: "Im".into() }])), "Hello there, I'm making a bot.", "wins over im -> Im");
        });
    }

    #[test]
    fn split() {
        with_lang(|l| {
            let fix = [("You shoul dn't do it.", "You shouldn't do it."), ("A misspel led word.", "A misspelled word."), ("What a beau tiful day.", "What a beautiful day.")];
            let keep = ["We have a lot to do.", "Go in to the room.", "Every one of us.", "Then Mc Donald left.", "see `shoul d` here", "He said it to me.",
                "Hello Mr. Smith.", "the tv set", "They went to Bea Tiful Street", "we all love it so much", "e mail me", "I'd like a to go",
                "it's not tik tok but the users", "plus there's a time limit", "Ima go paint my nails", "I saw a video on yt.", "I'm gon na be there.",
                "dumb as a bag of hammers", "wait for a bus"];
            let on = Rules::only(&["split"]);
            for (s, want) in fix {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            for s in keep {
                assert!(one(&on, l, s) == s || s == "e mail me", "{s}: {}", one(&on, l, s));
            }
            let off = Rules::only(&[]);
            assert!(fix.iter().all(|(s, _)| one(&off, l, s) == *s), "off: as recorded");
        });
    }

    #[test]
    fn too() {
        with_lang(|l| {
            let fix = [("You don't need too worry.", "You don't need to worry."), ("I want too go home.", "I want to go home."), ("She tried too help us.", "She tried to help us.")];
            let keep = ["That is too bad.", "It costs too much.", "Me too.", "It is too long.", "I like it, too, you know.", "I like it too.", "It is too close.",
                "It is too fast.", "I want too close the door.", "She is too tired to go.", "I have too many.", "They need too, I think.", "I want too Go."];
            let on = Rules::only(&["too"]);
            for (s, want) in fix {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            for s in keep {
                assert_eq!(one(&on, l, s), s, "{s}");
            }
            let off = Rules::only(&[]);
            assert!(fix.iter().all(|(s, _)| one(&off, l, s) == *s), "off: as recorded");
        });
    }

    /// The cases of test_rules_new.py's test_of_off.
    #[test]
    fn of_off() {
        with_lang(|l| {
            let fix = [("If they kill of the main character I'm done.", "If they kill off the main character I'm done."), ("Please take of your shoes.", "Please take off your shoes."),
                ("Can you turn of the lights?", "Can you turn off the lights?"), ("We need to pay of the loan.", "We need to pay off the loan."),
                ("He likes to show of his car.", "He likes to show off his car."), ("They called of the wedding.", "They called off the wedding."),
                ("Remember to switch of the oven.", "Remember to switch off the oven."), ("Turn of the TV.", "Turn off the TV."), ("I fell of my bike.", "I fell off my bike.")];
            let keep = ["I would like a cup of tea.", "That was the end of the road.", "The kill of the season was great.", "She took care of the kids.",
                "We ran out of milk.", "It was kind of a long day.", "He showed some of the photos.", "The photos he took of the kids are lovely.",
                "At the turn of the century.", "A show of hands, please.", "The call of the wild.", "A set of the old keys.", "The fall of the empire.",
                "After the killing of the king.", "We need a drop of the oil.", "The pay of the workers rose."];
            let off = Rules::only(&[]);
            assert!(fix.iter().all(|(s, _)| one(&off, l, s) == *s), "off: nothing changes");
            let on = Rules::only(&["too"]);
            for (s, want) in fix {
                assert_eq!(one(&on, l, s), want, "{s}");
            }
            for s in keep {
                assert_eq!(one(&on, l, s), s, "{s}");
            }
            // a model that deletes " of" doesn't swallow the fix: it is no contraction to fold into the model's edit (fold_contractions)
            let src = "If they kill of the main character I'm done.";
            let mut model = vec![Edit { start: 12, end: 15, replacement: String::new() }];
            let pre = fold_contractions(src, vec![Edit { start: 13, end: 15, replacement: "off".into() }], &mut [&mut model]);
            assert_eq!(pre.len(), 1, "the of -> off fix stays a pre edit, so it wins over the deletion");
        });
    }

    /// The cases of test_rules_new.py's test_whose.
    #[test]
    fn whose() {
        let fix = [("Who's car is parked outside?", "Whose car is parked outside?"), ("Who's car is this?", "Whose car is this?"), ("Who's turn is it?", "Whose turn is it?"),
            ("I don't know who's bag was left here.", "I don't know whose bag was left here."), ("Who’s idea was this?", "Whose idea was this?"),
            ("Who's need is greater?", "Whose need is greater?")];
        for (s, want) in fix {
            assert_eq!(apply(s, &whose_edits(s)), want, "{s}");
        }
        for s in ["Who's there is a mystery.", "Who's going is up to you.", "Who's coming?", "Who's in charge here?", "Who's the new guy?", "Who's ready is welcome.",
            "Whose car is this?", "Who's been here?", "Who's really there?", "Who's that is unclear.", "Who's asked is not the point.", "Who is car is that?"] {
            assert!(whose_edits(s).is_empty(), "{s}");
        }
    }

    /// The cases of test_rules_new.py's test_dup and test_than.
    #[test]
    fn dup() {
        let fix = [("There are cases where the the standard checkers fail.", "There are cases where the standard checkers fail."),
            ("I want to to go home.", "I want to go home."), ("She bought a a car.", "She bought a car."), ("It is the end of of the road.", "It is the end of the road."),
            ("The the cat sat.", "The cat sat."), ("Write the the, and then stop.", "Write the, and then stop."),
            ("Lets see how how many it catches.", "Lets see how many it catches."), ("Why why did you go?", "Why did you go?"),
            ("They are are ready.", "They are ready."), ("It was in in the Middle East.", "It was in the Middle East."), ("It is not not related.", "It is not related."), ("He knows knows it.", "He knows it."), ("Who who said that?", "Who said that?"), ("A good teacher is is also critical.", "A good teacher is also critical."), ("It is a thing thing that broke.", "It is a thing that broke.")];
        let keep = ["She had had enough.", "I know that that is true.", "What it is is clear.", "The way it is is fine.", "All I want is is love.", "The The are a band.", "Is is a word?", "Paris Paris is nice.",
            "the
the", "I like the
the", "see `the the` here", "http://x.co/the the", "very very good", "no no no", "so so", "Hello, hello.", "the, the",
            "the - the", "the  the", "to-to", "that that", "Bye bye.", "of Of", "Then we saw the The Who show.", "Turn it on on Monday.", "I logged in in Chrome yesterday.", "Come in in five minutes.", "Switch it off off the main.", "Hand it in in person.", "Look it up up there.", "Take it out out front.", "Go over over the hill.", "Stand by by the door.",
            "Turn the lights on on Monday.", "The Will will tell us.", "Say when when you're ready.", "Doctor Who who?", "How, how could you?"];
        let on = Rules::only(&["dup"]);
        for (s, want) in fix {
            assert_eq!(dup_fix(&on, s), want, "{s}");
        }
        for s in keep {
            assert_eq!(dup_fix(&on, s), s, "{s}");
        }
        assert!(fix.iter().all(|(s, _)| dup_fix(&Rules::only(&[]), s) == *s), "off: nothing changes");
        assert_eq!(Rules::default().dup, DUP_DEFAULT);
    }

    #[test]
    fn than() {
        let fix = [("It is faster that Grammarly.", "It is faster than Grammarly."), ("It costs more that 10 dollars.", "It costs more than 10 dollars."),
            ("It works better that before.", "It works better than before."), ("She is taller that Bob, and happier.", "She is taller than Bob, and happier."),
            ("We need less that 5 minutes.", "We need less than 5 minutes."), ("It is bigger that expected.", "It is bigger than expected."),
            ("That is much cheaper that ever.", "That is much cheaper than ever."), ("It saves more that 30%.", "It saves more than 30%."),
            ("It is slower that Python and Ruby.", "It is slower than Python and Ruby.")];
        let keep = ["It is faster that way.", "I do more that I think about it.", "Do it so that you win.", "Such that it works.", "Now that we know, go.",
            "The more that I think, the less I know.", "It is better that you go.", "It is better that Bob left early.", "Later that day we left.",
            "Earlier that year it rained.", "We want more that is good.", "He is bigger that night.", "Is it faster that you can?", "It is more that I can say.",
            "No more that 10 people came.", "Once more that Bob left.", "faster that", "see `faster that Grammarly`", "It is smaller that Anna said.",
            "The more that 10 people say so, the worse.", "It is higher that the old one is.", "Rather that Grammarly is wrong.", "Faster that Grammarly is hard.",
            "He ran faster that his brother left.", "It is better that 10 of them left.", "She is more that I know of."];
        let on = Rules::only(&["than"]);
        for (s, want) in fix {
            assert_eq!(than_fix(&on, s), want, "{s}");
        }
        for s in keep {
            assert_eq!(than_fix(&on, s), s, "{s}");
        }
        assert!(fix.iter().all(|(s, _)| than_fix(&Rules::only(&[]), s) == *s), "off: nothing changes");
        assert_eq!(Rules::default().than, THAN_DEFAULT);
    }

    /// shared/fixtures/dialect.json: what nitpicky_model/dialect.py gives (the JS test reads the same file); the rule is on as shipped.
    /// Every row of oxford.json; NITPICKY_OXFORD_ROWS names another file of the same shape (a run over many texts).
    #[test]
    fn the_list_comma_gives_the_fixture() {
        let text = std::env::var("NITPICKY_OXFORD_ROWS").map_or(include_str!("../../../shared/fixtures/oxford.json").to_string(), |p| std::fs::read_to_string(p).unwrap());
        let fx: serde_json::Value = serde_json::from_str(&text).unwrap();
        for r in fx["rows"].as_array().unwrap() {
            let [t, with, without] = [0, 1, 2].map(|i| r[i].as_str().unwrap());
            assert_eq!((oxford(t, true).as_str(), oxford(t, false).as_str()), (with, without), "{t:?}");
        }
        let rules = |n: &str| Rules::only(&[n]);
        with_lang(|lang| {
            assert_eq!(apply_text(&rules("oxford_comma"), lang, "a", "We had eggs, milk and bread.", "us"), "We had eggs, milk, and bread.");
            assert_eq!(apply_text(&rules("no_oxford_comma"), lang, "a", "We had eggs, milk, and bread.", "us"), "We had eggs, milk and bread.");
        });
        assert!(!Rules::default().oxford_comma && !Rules::default().no_oxford_comma, "off as shipped");
    }

    #[test]
    fn the_dialect_fix_gives_the_fixture() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/dialect.json")).unwrap();
        let on = Rules::only(&["spelling_dialect"]);
        for c in fx["cases"].as_array().unwrap() {
            let (text, want, d) = (c["text"].as_str().unwrap(), c["out"].as_str().unwrap(), c["dialect"].as_str().unwrap());
            assert_eq!(dialect_fix(&on, text, d), want, "{c}");
            assert_eq!(dialect_fix(&Rules::default(), text, d), want, "on as shipped: {c}");
        }
        assert_eq!(dialect_fix(&on, "naïve colour", "us"), "naïve color", "positions with a multi-byte letter before the word");
        let table: serde_json::Value = serde_json::from_str(include_str!("../../../shared/dialect.json")).unwrap();
        assert!(table["us"]["colour"] == "color" && table["uk"]["color"] == "colour");
    }

    /// The same on real texts: NITPICKY_DIALECT_REAL="<folder with ship.desk.<set>.json>;<folder with dialect.desk.<set>.<dialect>.json>" (the extension's
    /// test-dialect-real.js reads the same files: nitpicky_eval/dialect_score.py writes the second). Skipped when the variable is not set.
    #[test]
    fn the_dialect_fix_agrees_with_python_on_real_texts() {
        let Ok(var) = std::env::var("NITPICKY_DIALECT_REAL") else { return };
        let (base, expected) = var.split_once(';').unwrap();
        let on = Rules::only(&["spelling_dialect"]);
        let read = |f: String| -> Vec<String> { serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap() };
        let (mut texts, mut changed) = (0, 0);
        for set in ["dev", "casual-real-dev", "kinds-dev", "conll14", "bea19-dev"] {
            let finals = read(format!("{base}/ship.desk.{set}.json"));
            for d in ["us", "uk", "ca", "au"] {
                let want = read(format!("{expected}/dialect.desk.{set}.{d}.json"));
                assert_eq!(want.len(), finals.len());
                for (i, (t, w)) in finals.iter().zip(&want).enumerate() {
                    let got = dialect_fix(&on, t, d);
                    assert_eq!(&got, w, "{set} {d} #{i}: {t:?}");
                    texts += 1;
                    changed += usize::from(&got != t);
                }
            }
        }
        eprintln!("{texts} texts, {changed} changed, 0 differ from Python");
    }

    /// shared/fixtures/rules-new.json: what the Python rules gave on dev texts (written by nitpicky_model/export_rules_new_fixture.py,
    /// asserted by the JS test too): every function, every row. BMP texts only, so the characters are Python's code points.
    #[test]
    fn python_s_rows() {
        let Some(fx) = &*FX else { return };
        let lang = Lang { spell: &fx.spell, bases: &fx.bases };
        let rows: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/rules-new.json")).unwrap();
        // The fixture was made with the spelling-dialect fix off, which is now on by default
        let all = Rules { spelling_dialect: false, ..Rules::default() };
        let text = |v: &serde_json::Value, k: &str| v[k].as_str().unwrap().to_string();
        let mut seen = 0;
        for r in rows["text"].as_array().unwrap() {
            let (src, out) = (text(r, "src"), text(r, "out"));
            assert_eq!(apply_text(&all, &lang, &src, &out, "us"), text(r, "expected"), "text: {src:?} / {out:?}");
            seen += 1;
        }
        for (w, fix) in rows["negative"].as_object().unwrap() {
            assert_eq!(crate::edits::misspelled_negative(w).as_deref(), fix.as_str(), "negative: {w:?}");
        }
        let (src, table) = ("Keep the receipt incase you need it.", [(Edit { start: 17, end: 23, replacement: "in case".into() }, "phrases")]);
        for (start, end, new, want) in [(9, 16, "receipt in", true), (9, 16, "receipt,", false), (9, 16, "receipts in", false), (9, 16, "receipt and", false), (24, 27, "case you", true), (28, 32, "in need", false)] {
            assert_eq!(echoes(src, &Edit { start, end, replacement: new.into() }, &table), want, "{new}");
        }
        for r in rows["phrases"].as_array().unwrap() {
            let src = text(r, "src");
            let got: Vec<serde_json::Value> = phrase_edits(&all, &src, r["caps"].as_bool().unwrap(), &[]).into_iter()
                .map(|(e, rule)| serde_json::json!({"start": e.start, "end": e.end, "replacement": e.replacement, "rule": rule})).collect();
            assert_eq!(serde_json::Value::from(got), r["expected"], "phrases: {src:?}");
            seen += 1;
        }
        for r in rows["pre"].as_array().unwrap() {
            let src = text(r, "src");
            let want: Vec<Edit> = serde_json::from_value(r["expected"].clone()).unwrap();
            assert_eq!(pre_edits(&all, &lang, &src), want, "pre: {src:?}");
            seen += 1;
        }
        for r in rows["mend"].as_array().unwrap() {
            let (src, e): (String, Edit) = (text(r, "src"), serde_json::from_value(r["edit"].clone()).unwrap());
            assert_eq!(mend(&src, vec![e])[0].replacement, text(r, "expected"), "mend: {r}");
            seen += 1;
        }
        for r in rows["held"].as_array().unwrap() {
            let (src, e): (String, Edit) = (text(r, "src"), serde_json::from_value(r["edit"].clone()).unwrap());
            assert_eq!(held(&src, e.start, e.end, &e.replacement), r["expected"].as_bool().unwrap(), "held: {r}");
            seen += 1;
        }
        for r in rows["too"].as_array().unwrap() {
            let src = text(r, "src");
            assert_eq!(too_fix(&all, &lang, &src), text(r, "expected"), "too: {src:?}");
            seen += 1;
        }
        for r in rows["dup"].as_array().unwrap() {
            let src = text(r, "src");
            assert_eq!(dup_fix(&Rules::only(&["dup"]), &src), text(r, "expected"), "dup: {src:?}");
            seen += 1;
        }
        for r in rows["than"].as_array().unwrap() {
            let src = text(r, "src");
            assert_eq!(than_fix(&Rules::only(&["than"]), &src), text(r, "expected"), "than: {src:?}");
            seen += 1;
        }
        for r in rows["gate"].as_array().unwrap() {
            let (src, e): (String, Edit) = (text(r, "src"), serde_json::from_value(r["edit"].clone()).unwrap());
            assert_eq!(edit_gated(&all, &src, &e), r["expected"].as_bool().unwrap(), "gate: {src:?} {e:?}");
            seen += 1;
        }
        for r in rows["respelled"].as_array().unwrap() {
            let rules = r["only"].as_str().map_or(all, |name| Rules::only(&[name])); // a row names the one switch that is on, or none: all
            assert_eq!(respelled(&rules, &text(r, "old"), &text(r, "neu")), r["expected"].as_bool().unwrap(), "respelled: {r}");
            seen += 1;
        }
        for r in rows["sentence"].as_array().unwrap() {
            assert_eq!(reads_as_sentence(&text(r, "line")), r["expected"].as_bool().unwrap(), "sentence: {r}");
            seen += 1;
        }
        for r in rows["articles"].as_array().unwrap() {
            let src = text(r, "src");
            assert_eq!(apply_text(&all, &lang, &src, &src, "us"), text(r, "expected"), "articles: {src:?}");
        }
        for r in rows["an"].as_array().unwrap() {
            assert_eq!(a_an(&text(r, "word")), r["expected"].as_str(), "an: {r}");
            seen += 1;
        }
        assert!(seen > 2000, "{seen} rows");
    }

    #[test]
    fn respelling_passes_the_voice_filters() {
        let on = Rules::only(&["semi", "split"]);
        assert!(respelled(&on, "That;s", "That's") && respelled(&on, "shoul dn't", "shouldn't"));
        assert!(!respelled(&on, "I'm", "Im"), "an apostrophe is never lost");
        assert!(!respelled(&on, "everyday", "every day"), "a space added is not a respelling");
        assert!(!respelled(&Rules::only(&[]), "That;s", "That's"), "off");
        assert!(respelled(&Rules::only(&["semi"]), "That;s", "That's") && !respelled(&Rules::only(&["semi"]), "shoul dn't", "shouldn't"));
    }
}
