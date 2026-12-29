//! The small words that carry the meaning (numbers, not / never, might / will, some / all, said / claimed, is / was, names) and differ between a
//! text and its rewrite: writing-tools.js `slipFlags`, nitpicky_eval/rv.py `slip_flags`. A flag isn't a fault, so it only orders the rewriter's tries
//! (decode::mbr_pick). nitpicky_model/test_rewrite_parity.py holds all three to each other.
use crate::edits::{matches, regex};
use crate::rewrite::names_in;
use fancy_regex::Regex;
use std::sync::LazyLock;

const CALENDAR: &str = "January February March April May June July August September October November December Monday Tuesday Wednesday Thursday Friday Saturday Sunday";
const NEGATION: &str = "not no never without";
const CERTAINTY: &str = "may might must will would can could should likely probably reportedly allegedly apparently seem seems seemed appear appears appeared";
const QUANTIFIERS: &str = "all most some many few every each both none only also even just";
const ATTRIBUTION: &str = "say says said report reports reported claim claims claimed";
const UNITS: &str = "zero one two three four five six seven eight nine ten eleven twelve";
const TENS: &str = "twenty thirty forty fifty sixty seventy eighty ninety";
const ORDINALS: &str = "first second third fourth fifth sixth seventh eighth ninth tenth";

const L: &str = "(?<![A-Za-z0-9_])"; // an ASCII \b before a letter, as JavaScript has it
const R: &str = "(?![A-Za-z0-9_])";
static CONTRACTIONS: LazyLock<[(Regex, &str); 5]> = LazyLock::new(|| {
    [
        (regex(&format!("{L}([Ww])on't{R}")), "${1}ill not"),
        (regex(&format!("{L}([Cc])an(?:'t|not){R}")), "${1}an not"),
        (regex(&format!("{L}([Ss])han't{R}")), "${1}hall not"),
        (regex(&format!("n't{R}")), " not"),
        (regex(&format!("'ll{R}")), " will"),
    ]
});
static PAST: LazyLock<Regex> = LazyLock::new(|| regex(&format!("{L}(?i:was|were|had|did){R}")));
static PRESENT: LazyLock<Regex> = LazyLock::new(|| regex(&format!("{L}(?i:is|are|am|has|have|does|do){R}")));
static ACCORDING: LazyLock<Regex> = LazyLock::new(|| regex(&format!("{L}(?i:according to){R}")));
static WORD: LazyLock<Regex> = LazyLock::new(|| regex("[A-Za-z]+"));
static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| regex("(?<=[0-9]),(?=[0-9])"));
static NUMBER_OR_WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"[0-9]+(?:\.[0-9]+)?%?|[A-Za-z]+"));

fn index(list: &str, w: &str) -> Option<usize> {
    list.split(' ').position(|x| x == w)
}

fn tokens(text: &str) -> Vec<String> {
    let mut t = text.replace('’', "'");
    for (re, to) in CONTRACTIONS.iter() {
        t = re.replace_all(&t, *to).into_owned();
    }
    matches(&WORD, &t).map(String::from).collect()
}

/// The text's words that are in `list`, forms of one verb as one word ("says", "said" -> "say").
fn kept(tokens: &[String], list: &str) -> Vec<String> {
    let base = |w: String| match w.as_str() {
        "seems" | "seemed" => "seem".into(),
        "appears" | "appeared" => "appear".into(),
        "says" | "said" => "say".into(),
        "reports" | "reported" => "report".into(),
        "claims" | "claimed" => "claim".into(),
        _ => w,
    };
    let mut out: Vec<String> = tokens.iter().filter(|w| !(list == CERTAINTY && *w == "May")).map(|w| w.to_ascii_lowercase()).filter(|w| index(list, w).is_some()).map(base).collect();
    out.sort();
    out
}

/// Numbers, years and dates as values: ten = 10, a dozen = 12, 50% = half, "the following year" after 2006 = 2007.
fn number_values(text: &str) -> Vec<String> {
    let text = THOUSANDS.replace_all(text, "");
    let toks: Vec<&str> = matches(&NUMBER_OR_WORD, &text).collect();
    let low: Vec<String> = toks.iter().map(|t| t.to_ascii_lowercase()).collect();
    let at = |i: usize| low.get(i).map_or("", String::as_str);
    let mult = |w: &str| match w { "hundred" => Some(100.0), "thousand" => Some(1000.0), "million" => Some(1e6), "billion" => Some(1e9), "dozen" => Some(12.0), _ => None };
    let special = |w: &str| match w { "decade" | "decades" => Some(10.0), "century" => Some(100.0), "couple" | "twice" => Some(2.0), "half" => Some(0.5), "fortnight" => Some(14.0), _ => None };
    let (mut found, mut year, mut i) = (Vec::new(), 0.0, 0);
    while i < toks.len() {
        let (t, w) = (toks[i], at(i));
        let digit = t.starts_with(|c: char| c.is_ascii_digit());
        let rel = match (w, at(i + 1), at(i + 2)) {
            ("the", "following" | "next", "year") => 1.0,
            ("the", "previous", "year") | ("the", "year", "before") => -1.0,
            _ => 0.0,
        };
        if rel != 0.0 {
            if year != 0.0 {
                year += rel;
                found.push(year.to_string());
            } else {
                found.push(format!("rel{rel}"));
            }
            i += 3;
            continue;
        }
        let mut v = None;
        if digit {
            let n: f64 = t.trim_end_matches('%').parse().unwrap_or(0.0);
            if matches!(at(i + 1), "st" | "nd" | "rd" | "th") {
                found.push(format!("ord{}", n.trunc()));
                i += 2;
                continue;
            }
            let skip = if t.ends_with('%') { Some(0) } else if at(i + 1) == "percent" { Some(1) } else if at(i + 1) == "per" && at(i + 2) == "cent" { Some(2) } else { None };
            v = Some(if skip.is_some() { n / 100.0 } else { n });
            i += skip.unwrap_or(0);
        } else if let Some(n) = index(UNITS, w) {
            v = Some(n as f64);
        } else if let Some(n) = index(TENS, w) {
            let unit = index(UNITS, at(i + 1)).filter(|u| (1..10).contains(u));
            v = Some((10 * (n + 2) + unit.unwrap_or(0)) as f64);
            i += usize::from(unit.is_some());
        } else if let (true, Some(n)) = (w == "a" || w == "an", mult(at(i + 1))) {
            v = Some(n);
            i += 1;
        } else if let Some(n) = mult(w).or_else(|| special(w)) {
            v = Some(n);
        } else if let Some(n) = index(ORDINALS, w) {
            found.push(format!("ord{}", n + 1));
        } else if index(CALENDAR, t).is_some() {
            found.push(t.to_string());
        }
        if let Some(mut n) = v {
            if let Some(m) = mult(at(i + 1)) {
                n *= m;
                i += 1;
            }
            if digit && n.fract() == 0.0 && (1000.0..=2100.0).contains(&n) {
                year = n;
            }
            found.push(((n * 1e6).round() / 1e6).to_string());
        }
        i += 1;
    }
    found.sort();
    found
}

/// The guards that fire on this rewrite; empty = clean.
pub fn flags(src: &str, out: &str) -> Vec<&'static str> {
    let (a, b) = (tokens(src), tokens(out));
    let differ = |list: &str| kept(&a, list) != kept(&b, list);
    let names = |t: &str| {
        let mut n = names_in(t);
        n.sort();
        n
    };
    let more = |re: &Regex| matches(re, out).count() as i64 - matches(re, src).count() as i64;
    let mut found = Vec::new();
    for (name, hit) in [
        ("numbers", number_values(src) != number_values(out)),
        ("negation", differ(NEGATION)),
        ("certainty", differ(CERTAINTY)),
        ("tense", more(&PAST) * more(&PRESENT) < 0),
        ("quantifiers", differ(QUANTIFIERS)),
        ("attribution", differ(ATTRIBUTION) || more(&ACCORDING) != 0),
        ("names", names(src) != names(out)),
    ] {
        if hit {
            found.push(name);
        }
    }
    found
}
