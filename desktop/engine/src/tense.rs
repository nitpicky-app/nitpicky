//! Does an edit move a verb to another tense? No fix may. A copy of nitpicky_model/tense.py `moves_tense` with timed=True, line
//! for line (llm-engine.js movesTense is the other one): the shared cases of shared/fixtures/meaning_guard_cases.json and test_parity hold them equal.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use fancy_regex::Regex;

type Set = HashSet<&'static str>;
fn set(words: &'static str) -> Set {
    words.split_whitespace().collect()
}

static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+(?:'[\p{L}\p{N}]+)*").unwrap());
static BE: LazyLock<Set> = LazyLock::new(|| set("am is are was were be been being"));
const FINITE: [(&str, &str, char); 18] = [
    ("am", "be", 'p'), ("is", "be", 'p'), ("are", "be", 'p'), ("was", "be", 'd'), ("were", "be", 'd'), ("have", "have", 'p'), ("has", "have", 'p'), ("had", "have", 'd'),
    ("do", "do", 'p'), ("does", "do", 'p'), ("did", "do", 'd'), ("will", "will", 'p'), ("would", "will", 'd'), ("can", "can", 'p'), ("could", "can", 'd'),
    ("shall", "shall", 'p'), ("should", "shall", 'd'), ("may", "may", 'p')];
const MIGHT: (&str, &str, char) = ("might", "may", 'd');
static FUTURE: LazyLock<Set> = LazyLock::new(|| set("will shall would"));
static FORM_BEFORE: LazyLock<Set> = LazyLock::new(|| {
    set("am is are was were be been being do does did will would can could shall should may might must cannot to not never have has had having dont doesnt didnt")
});
static ADVERBS: LazyLock<Set> = LazyLock::new(|| set("not never now then totally finally also just already ever always often still only even usually sometimes"));
static SUBJECTS: LazyLock<Set> = LazyLock::new(|| set("i you he she it we they there"));
static ADJECTIVE_BEFORE: LazyLock<Set> = LazyLock::new(|| set("the a an my your his its our their"));
static MODALS: LazyLock<Set> = LazyLock::new(|| set("will would can could shall should may might must"));
static BARE_BEFORE: LazyLock<Set> = LazyLock::new(|| set("help helps helped helping let lets letting make makes made making"));
static NOT_PAST: LazyLock<Set> = LazyLock::new(|| set("hundred sacred naked"));
static JOINS: LazyLock<Set> = LazyLock::new(|| set("and but so then or"));
static WISHES: LazyLock<Set> = LazyLock::new(|| set("want wants need needs hope hopes wish wishes")); // still true after a past verb: "I received the wrong size and want to exchange it"
static PAST_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:yesterday|ago|last\s+(?:night|week|weekend|month|year|summer|winter|spring|autumn|fall|time|monday|tuesday|wednesday|thursday|friday|saturday|sunday)|in\s+the\s+past|ancient|(?:at|during)\s+th(?:at|ose)\s+times?|back\s+then|in\s+those\s+days)\b").unwrap()
});
static PRESENT_TIME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:tomorrow|next|nowadays|currently)\b").unwrap());

fn third(base: &str) -> String {
    let c: Vec<char> = base.chars().collect();
    if c.last() == Some(&'y') && !(c.len() > 1 && "aeiou".contains(c[c.len() - 2])) {
        return c[..c.len() - 1].iter().collect::<String>() + "ies";
    }
    base.to_string() + if ["s", "sh", "ch", "x", "z", "o"].iter().any(|e| base.ends_with(e)) { "es" } else { "s" }
}

/// word -> the (verb, tense) pairs it can be, and the irregular verbs' participles.
static VERBS: LazyLock<(HashMap<String, Vec<(String, char)>>, HashSet<String>)> = LazyLock::new(|| {
    let mut forms: HashMap<String, Vec<(String, char)>> = HashMap::new();
    for (w, verb, t) in FINITE.iter().chain([&MIGHT]) {
        forms.insert(w.to_string(), vec![(verb.to_string(), *t)]);
    }
    let data: serde_json::Value = serde_json::from_str(include_str!("../../../shared/irregulars.json")).expect("irregulars.json");
    let mut participles = HashSet::new();
    for row in data["verbs"].as_array().into_iter().flatten() {
        let text = |i: usize| row[i].as_str().unwrap_or("").to_string();
        let (base, past) = (text(0), text(1));
        participles.insert(text(2));
        if past != base && base != "be" {
            for (w, t) in [(base.clone(), 'p'), (third(&base), 'p'), (past, 'd')] {
                let list = forms.entry(w).or_default();
                if !list.contains(&(base.clone(), t)) {
                    list.push((base.clone(), t));
                }
            }
        }
    }
    (forms, participles)
});
pub(crate) fn forms(w: &str) -> &'static [(String, char)] {
    VERBS.0.get(w).map_or(&[], Vec::as_slice)
}

/// a is a present form (base or third person) and b its regular -ed past.
fn regular_pair(a: &str, b: &str) -> bool {
    let c: Vec<char> = b.chars().collect();
    let n = c.len();
    if !b.ends_with("ed") || n < 4 || (!forms(a).is_empty() && forms(a).iter().all(|f| f.1 == 'd')) {
        return false;
    }
    let cut = |k: usize| c[..n - k].iter().collect::<String>();
    let mut stems = vec![cut(2), cut(1)];
    if c[n - 3] == c[n - 4] {
        stems.push(cut(3));
    }
    if b.ends_with("ied") {
        stems.push(cut(3) + "y");
    }
    stems.iter().any(|s| s.chars().count() > 1 && (a == s || a == third(s)))
}

/// The tense ('p' present, 'd' past) o -> n moves a verb to when that is all it changes (is -> was, go -> went, walk -> walked).
fn tense_shift(o: &str, n: &str) -> Option<char> {
    if o == n {
        return None;
    }
    for (verb, t) in forms(n) {
        if forms(o).iter().any(|(v, u)| v == verb && u != t) {
            return Some(*t);
        }
    }
    if regular_pair(o, n) { Some('d') } else if regular_pair(n, o) { Some('p') } else { None }
}

/// Lower-case words, contractions opened: "doesn't" -> does not, "it's" -> it is, "they'd" -> they would.
fn words(text: &str) -> Vec<String> {
    let text = text.to_lowercase().replace('’', "'");
    let raw: Vec<&str> = WORDS.find_iter(&text).flatten().map(|m| m.as_str()).collect();
    let mut out: Vec<String> = Vec::new();
    for (i, w) in raw.iter().enumerate() {
        let following = raw.get(i + 1).copied().unwrap_or("");
        let (stem, end) = w.split_once('\'').unwrap_or((w, ""));
        let pair: (&str, &str) = if let Some(s) = w.strip_suffix("n't") {
            (match s { "ca" => "can", "wo" => "will", "sha" => "shall", s => s }, "not")
        } else if let Some(full) = match end { "re" => Some("are"), "ve" => Some("have"), "ll" => Some("will"), "m" => Some("am"), _ => None } {
            (stem, full)
        } else if end == "s" && (SUBJECTS.contains(stem) || ["that", "what", "who", "here", "where"].contains(&stem)) {
            (stem, if ["been", "got"].contains(&following) { "has" } else { "is" })
        } else if end == "d" && SUBJECTS.contains(stem) {
            (stem, if VERBS.1.contains(following) || following == "better" { "had" } else { "would" })
        } else {
            out.push(w.to_string());
            continue;
        };
        out.extend([pair.0.to_string(), pair.1.to_string()]);
    }
    out
}

fn has(set: &Set, w: &str) -> bool {
    set.contains(w)
}
fn plain<'a>(ctx: &'a [String]) -> Vec<&'a str> {
    ctx.iter().map(String::as_str).filter(|w| !has(&ADVERBS, w) && !w.ends_with("ly")).collect()
}

/// The verb after the words ctx is a form they ask for (or an adjective), so it says no tense of its own.
fn is_form(ctx: &[String], after: &[String], shift: Option<char>) -> bool {
    let all = plain(ctx);
    let back = &all[all.len().saturating_sub(2)..];
    let (last, prev) = (back.last().copied().unwrap_or(""), ctx.last().map_or("", String::as_str));
    has(&FORM_BEFORE, prev) || has(&FORM_BEFORE, last)
        || (has(&SUBJECTS, last) && back.len() > 1 && back[0] != "to" && has(&FORM_BEFORE, back[0]))
        || has(&ADJECTIVE_BEFORE, prev) || prev.ends_with("'s")
        || (shift == Some('p') && ctx[ctx.len().saturating_sub(2)..].iter().any(|w| has(&BARE_BEFORE, w)))
        || (shift != Some('p') && after.first().is_some_and(|w| w == "by"))
}

fn past(w: &str) -> bool {
    forms(w).iter().any(|f| f.1 == 'd') || (w.chars().count() > 4 && w.ends_with("ed") && !w.ends_with("eed") && !has(&NOT_PAST, w))
}

/// (present, past): the tenses the finite verbs among `words` are in, as far as their form says it.
fn tenses(before: &[String], words: &[String], after: &[String]) -> (bool, bool) {
    let (mut p, mut d) = (false, false);
    for (i, w) in words.iter().enumerate() {
        let follow = [&words[i + 1..], after].concat();
        if !is_form(&[before, &words[..i]].concat(), &follow, None) {
            let f = forms(w);
            p |= f.iter().any(|f| f.1 == 'p');
            d |= f.iter().any(|f| f.1 == 'd') || (f.is_empty() && past(w));
        }
    }
    (p, d)
}

/// How many have/has + participle.
fn perfects(words: &[String]) -> usize {
    words.iter().enumerate().filter(|(_, w)| *w == "have" || *w == "has").filter(|(i, _)| {
        let next = words[i + 1..].iter().take(4).find(|x| !has(&ADVERBS, x) && !has(&SUBJECTS, x) && !x.ends_with("ly"));
        next.is_some_and(|x| VERBS.1.contains(x) || x == "been" || (x.chars().count() > 4 && x.ends_with("ed")))
    }).count()
}

/// The words of a that b has fewer of, as often as they are missing, in a's order.
fn minus(a: &[String], b: &[String]) -> Vec<String> {
    let count = |l: &[String], w: &String| l.iter().filter(|x| *x == w).count();
    a.iter().enumerate().filter(|(i, w)| !a[..*i].contains(w)).flat_map(|(_, w)| vec![w.clone(); count(a, w).saturating_sub(count(b, w))]).collect()
}

/// The "have" that b adds stands after a modal which already had "of" (a misheard have) or a past form after it: "could of asked", "could asked".
fn heard_have(before: &[String], a: &[String], b: &[String], after: &[String]) -> bool {
    let Some(at) = b.iter().position(|w| w == "have") else { return false };
    let (left, right) = ([before, &a[..at.min(a.len())]].concat(), [&a[at.min(a.len())..], after].concat());
    plain(&left).last().is_some_and(|w| has(&MODALS, w)) && plain(&right).first().is_some_and(|w| *w == "of" || past(w))
}

/// The verb o after the words `before` is joined to another one ("survived and grow") and every other verb of the sentence is in the tense it moves
/// to. Never be, have, do or a modal ("We stayed, but the walls are thin").
fn joined(o: &str, n: &str, shift: char, before: &[String], after: &[String]) -> bool {
    let finite = |w: &str| FINITE.iter().chain([&MIGHT]).any(|f| f.0 == w);
    let near = plain(before);
    if finite(o) || finite(n) || has(&WISHES, o) || !near[near.len().saturating_sub(3)..].iter().any(|w| has(&JOINS, w)) {
        return false;
    }
    let (p, d) = tenses(&[], before, &[]);
    let (q, e) = tenses(&[before, &[o.to_string()]].concat(), after, &[]);
    (p || q, d || e) == (shift == 'p', shift == 'd')
}

/// The edit old -> new, between the texts `head` and `tail` of `src`, moves a verb between present, past, future and present perfect. A change to the
/// tense that the sentence itself asks for, by a time word ("I go there yesterday") or a verb it is joined to ("She got up and look around"), is let through.
pub(crate) fn moves_tense(src: &str, head: &str, old: &str, new: &str, tail: &str) -> bool {
    let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    if letters(old) == letters(new) {
        return false;
    }
    let (a, b, before, after) = (words(old), words(new), words(head), words(tail));
    let (gone, added) = (minus(&a, &b), minus(&b, &a));
    let at = |l: &[String], w: &String| l.iter().position(|x| x == w).unwrap();
    for o in &gone {
        for n in &added {
            let Some(shift) = tense_shift(o, n) else { continue };
            let (i, j) = (at(&a, o), at(&b, n));
            let (left, right) = ([&before[..], &a[..i]].concat(), [&a[i + 1..], &after[..]].concat());
            if is_form(&left, &right, Some(shift)) || is_form(&[&before[..], &b[..j]].concat(), &[&b[j + 1..], &after[..]].concat(), Some(shift)) {
                continue;
            }
            if (o == "use" || o == "suppose") && right.first().is_some_and(|w| w == "to") {
                continue;
            }
            return !(if shift == 'd' { &PAST_TIME } else { &PRESENT_TIME }.is_match(src).unwrap_or(false) || joined(o, n, shift, &left, &right));
        }
    }
    // will and would come or go, unless it is only their spelling ("wil" -> "will")
    for (mine, others) in [(&gone, &added), (&added, &gone)] {
        if mine.iter().any(|w| has(&FUTURE, w) && !others.iter().any(|x| has(&FUTURE, x) || (forms(x).is_empty() && crate::edits::similarity(w, x) >= 0.75))) {
            return true;
        }
    }
    let haves = |l: &[String]| l.iter().filter(|w| *w == "have" || *w == "has").count() as isize;
    let whole = |m: &[String]| perfects(&[&before[..], m, &after[..]].concat()) as isize;
    let (have, perfect) = (haves(&b) - haves(&a), whole(&b) - whole(&a));
    if have < 0 && perfect < 0 {
        return true;
    }
    let spelled = added.iter().filter(|w| *w == "have" || *w == "has").any(|w| gone.iter().any(|x| forms(x).is_empty() && crate::edits::similarity(w, x) >= 0.75)); // "hvae" -> "have"
    if have > 0 && perfect > 0 && !spelled && !heard_have(&before, &a, &b, &after) {
        let next = || [&b[at(&b, &added[0]) + 1..], &after[..]].concat().first().is_some_and(|w| past(w));
        if tenses(&before, &a, &after) != (false, false) || (added.len() == 1 && next()) {
            return true;
        }
    }
    if gone.iter().chain(&added).all(|w| has(&BE, w)) {
        return false; // a be that comes or goes: "It called football" -> "is called"
    }
    let (x, y) = (tenses(&before, &a, &after), tenses(&before, &b, &after));
    (x.0 != x.1) && (y.0 != y.1) && x != y
}
