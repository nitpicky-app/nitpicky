//! The rewriter, as extension/public/writing-tools.js runs it: the checks a rewrite must pass (`humanize_problems` and
//! `rewrite_problems`, which nitpicky_model/test_rewrite_parity.py holds to the JS and to nitpicky_eval.rewrite.passes), the
//! passages a long text is cut into, and `rewrite_with_model`, greedy then one sampled retry per passage on llama-server.
//!
//! JavaScript's regex rules are kept as in edits.rs: `\b` and `\d` are ASCII, `\s` and `trim()` are JavaScript's whitespace.
use crate::edits::{distance, js_list, js_space, js_trim, matches, regex, utf16_len, words, JS_SPACE_CLASS, LETTER, TELLS};
use crate::decode::{decode_passage, force_passage, guarded, traits, Bound, Mode, DEFAULT_MODE};
use crate::server::{Server, ServerError};
use fancy_regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::LazyLock;

const NEARLY_UNCHANGED: f64 = 0.1; // under this share of words changed, it didn't really rewrite
const MAX_PASSAGE_WORDS: usize = 90; // the longest text the rewriter was trained on
/// The problem a passage gets when the rewriter answered nothing (the passage stays as it was).
pub const NOTHING_BACK: &str = "The rewriter returned nothing, so this part is unchanged.";
const GRAMMAR_MISTAKE: &str = "It adds a grammar mistake.";

const W: &str = "[A-Za-z0-9_]"; // JavaScript's ASCII \w
// NEGATION and AI_PATTERNS have the JS's non-Unicode `i` flag, where an ASCII letter matches only ASCII letters. They run on the
// text with A-Z lowercased (same byte positions), so they are written in lowercase and carry no (?i), which in Rust would also
// let ſ match s and the Kelvin sign match k.
pub(crate) static NEGATION: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(r"(?<!{W})(?:not|no|never|none|nobody|nothing|neither|nor|without|cannot)(?!{W})|n't(?!{W})"))
});
pub(crate) static AI_PATTERNS: LazyLock<Regex> = LazyLock::new(|| {
    let (l, r) = (format!("(?<!{W})"), format!("(?!{W})"));
    regex(&[
        format!(r"{l}not (?:just|only|merely){r}[^.?!]*{l}but{r}"),
        format!(r"{l}plays? an? (?:key|vital|important|significant|central) role{r}"),
        format!(r"{l}(?:serves?|stands?) as an?{r}"),
        format!(r"{l}a (?:rich|deep|profound) (?:array|sense|understanding){r}"),
        format!(r"{l}in today's{r}"),
        format!(r"{l}ever-(?:changing|evolving){r}"),
        format!(r"{l}landscape of{r}"),
        format!(r"{l}navigat(?:e|es|ing) the{r}"),
        format!(r"{l}sheds? light{r}"),
        format!(r"{l}paves? the way{r}"),
        format!(r"{l}at its core{r}"),
        r"(?:^|(?<=[\n\r\x{2028}\x{2029}]))(?:overall|ultimately),".into(), // the `m` flag's ^
        format!(r", (?:highlighting|emphasizing|reflecting|ensuring|signaling|demonstrating){r}"),
        "—".into(),
    ]
    .join("|"))
});
// The JS's flags here are `giu`: Unicode case folding, which (?i) gives.
pub(crate) static STYLE_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    let mut list: Vec<&String> = Vec::new();
    for w in rewrite_tells().iter().chain(hedges()) {
        if !list.contains(&w) {
            list.push(w);
        }
    }
    list.sort_by_key(|w| std::cmp::Reverse(utf16_len(w))); // stable, as Array.prototype.sort
    let space = format!("(?:[{JS_SPACE_CLASS}]|-)+");
    let alternation: Vec<String> = list.iter().map(|w| fancy_regex::escape(w).replace(' ', &space)).collect();
    regex(&format!(r"(?i)(?<![\p{{L}}\p{{N}}_'-])(?:{})(?![\p{{L}}\p{{N}}_'-])", alternation.join("|")))
});
pub(crate) static ADDED_PUNCT: LazyLock<Regex> = LazyLock::new(|| regex(r";|(?<![0-9]):(?![0-9])")); // a colon between digits is a time or a score
static LINE_BREAK: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r"[ \t]*\n[{JS_SPACE_CLASS}]*")));
static SENTENCE_BREAK: LazyLock<Regex> = LazyLock::new(|| regex(&format!(r#"(?<=[.?!"])[{JS_SPACE_CLASS}]+(?=["A-Z])"#)));
static ABBREVIATION: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"(?<!{W})(?:Mr|Mrs|Ms|Dr|St|Sen|Gov|Rep|Gen|Lt|Col|Jr|Sr|Inc|Co|No|vs|[A-Z])\.$")));

/// What a rewrite may not add (ai-tells.js's NITPICKY_REWRITE_TELLS, read from that file when this crate is built).
pub fn rewrite_tells() -> &'static [String] {
    static LIST: LazyLock<Vec<String>> = LazyLock::new(|| js_list("NITPICKY_REWRITE_TELLS"));
    &LIST
}

/// Hedges a rewrite may not add (ai-tells.js's NITPICKY_HEDGES).
pub fn hedges() -> &'static [String] {
    static LIST: LazyLock<Vec<String>> = LazyLock::new(|| js_list("NITPICKY_HEDGES"));
    &LIST
}

pub fn rewrite_prompt(text: &str) -> String {
    crate::decode::prompt(text, "")
}

/// writing-tools.js's `rewriteRequest`: greedy, or the retry with Qwen's non-thinking settings; `amount`: the "Change:" line
/// of a model trained with one ("" for none).
pub fn rewrite_request(text: &str, retry: bool, amount: &str) -> Value {
    let (prompt, n_predict) = (crate::decode::prompt(text, amount), crate::decode::max_tokens(text));
    if retry {
        json!({"prompt": prompt, "n_predict": n_predict, "stop": ["\n"], "temperature": 0.7, "top_p": 0.8, "top_k": 20, "seed": 14})
    } else {
        json!({"prompt": prompt, "n_predict": n_predict, "stop": ["\n"], "temperature": 0, "top_k": 1, "repeat_penalty": 1.0})
    }
}

/// The JS's `counts`: each match (lowercased, or as it is) with its count, in the order first seen.
pub(crate) fn counts(re: &Regex, text: &str, lower: bool) -> Vec<(String, usize)> {
    let mut found: Vec<(String, usize)> = Vec::new();
    for m in matches(re, text) {
        let key = if lower { m.to_lowercase() } else { m.to_string() };
        match found.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => found.push((key, 1)),
        }
    }
    found
}

/// The JS's `added`: every match `after` has more of than `before`, once per extra.
pub(crate) fn added(before: &[(String, usize)], after: &[(String, usize)]) -> Vec<String> {
    after
        .iter()
        .flat_map(|(k, n)| {
            let had = before.iter().find(|(b, _)| b == k).map_or(0, |(_, m)| *m);
            std::iter::repeat_n(k.clone(), n.saturating_sub(had))
        })
        .collect()
}

fn unique(list: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    list.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

/// Why a rewrite can't be shown as it is; empty means it passes. The messages are the JS's, word for word.
pub fn rewrite_problems(original: &str, rewritten: &str) -> Vec<String> {
    let out = rewritten;
    let mut problems = humanize_problems(original, out);
    let (before, after) = (words(original), words(out));
    if (distance(&before, &after) as f64 / before.len().max(1) as f64) < NEARLY_UNCHANGED {
        problems.push("Barely changed.".into());
    }
    let (lower_original, lower_out) = (original.to_ascii_lowercase(), out.to_ascii_lowercase());
    if matches(&NEGATION, &lower_original).count() != matches(&NEGATION, &lower_out).count() {
        problems.push("A not, no or never changed.".into());
    }
    let tells = added(&counts(&TELLS, original, true), &counts(&TELLS, out, true));
    if !tells.is_empty() {
        problems.push(format!("It adds AI wording: {}.", unique(tells).join(", ")));
    }
    if matches(&AI_PATTERNS, &lower_out).count() > matches(&AI_PATTERNS, &lower_original).count() {
        problems.push("It adds AI phrasing.".into());
    }
    let mut style = added(&counts(&STYLE_WORDS, original, true), &counts(&STYLE_WORDS, out, true));
    style.extend(added(&counts(&ADDED_PUNCT, original, false), &counts(&ADDED_PUNCT, out, false)));
    if !style.is_empty() {
        problems.push(format!("It adds {}.", unique(style).join(", ")));
    }
    problems
}

pub fn rewrite_passes(original: &str, rewritten: &str) -> bool {
    rewrite_problems(original, rewritten).is_empty()
}

/// The retry if it passes, else the first answer.
pub fn rewrite_chosen<'a>(original: &str, first: &'a str, retry: &'a str) -> &'a str {
    if rewrite_passes(original, retry) {
        retry
    } else {
        first
    }
}

/// A text in passages and what came between them: `chunks[i] + seps[i]`, joined, is the text again.
#[derive(Debug, Serialize)]
pub struct Passages {
    pub chunks: Vec<String>,
    pub seps: Vec<String>,
}

/// Line breaks first, kept exactly (the model stops at a newline, so each line or paragraph is its own passage), then sentences,
/// packed up to 90 words (rewrite_set.py's rules).
pub fn rewrite_passages(text: &str) -> Passages {
    let (mut chunks, mut seps) = (Vec::new(), Vec::new());
    let mut start = 0;
    let mut lines = Vec::new();
    for m in LINE_BREAK.find_iter(text).map_while(Result::ok) {
        lines.push((&text[start..m.start()], m.as_str()));
        start = m.end();
    }
    lines.push((&text[start..], ""));
    for (line, sep) in lines {
        let (part_chunks, mut part_seps) = sentence_passages(line);
        chunks.extend(part_chunks);
        part_seps.pop();
        seps.extend(part_seps);
        seps.push(sep.to_string());
    }
    Passages { chunks, seps }
}

fn sentence_passages(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut pieces, mut seps) = (Vec::new(), Vec::new());
    let mut start = 0;
    for m in SENTENCE_BREAK.find_iter(text).map_while(Result::ok) {
        if ABBREVIATION.is_match(&text[start..m.start()]).unwrap_or(false) {
            continue;
        }
        pieces.push(&text[start..m.start()]);
        seps.push(m.as_str());
        start = m.end();
    }
    pieces.push(&text[start..]);
    let (mut chunks, mut chunk_seps) = (Vec::new(), Vec::new());
    let mut current = String::new();
    for (i, piece) in pieces.iter().enumerate() {
        if !current.is_empty() && words(&current).len() + words(piece).len() > MAX_PASSAGE_WORDS {
            chunks.push(std::mem::replace(&mut current, piece.to_string()));
            chunk_seps.push(seps[i - 1].to_string());
        } else if current.is_empty() {
            current = piece.to_string(); // the JS's `current ? ... : piece`: an empty current drops the separator
        } else {
            current = format!("{current}{}{piece}", seps[i - 1]);
        }
    }
    chunks.push(current);
    chunk_seps.push(String::new());
    (chunks, chunk_seps)
}

/// A rewritten text, each passage's problems (empty when it passed) and how many requests it took.
#[derive(Clone, Debug, Serialize)]
pub struct Rewritten {
    pub text: String,
    pub problems: Vec<Vec<String>>,
    pub tries: usize,
    /// Each passage's final text (`text` is these with the separators between), so "Rewrite more" can keep what it doesn't change.
    pub chunks: Vec<String>,
    /// How many passages "Rewrite more" changed (0 for any other mode).
    pub forced: usize,
    /// The rewriter was trained with a Change line, so "Rewrite more" is possible.
    pub can_force: bool,
}

/// How a rewrite is decoded: `mode` (Retry, Best4 or Force) and, for Force, the earlier rewrite's passages that it keeps where it
/// finds nothing (`fallback`, `Rewritten::chunks`). `on_part` is told of each passage as it starts (writing-tools.js's `onPart`).
#[derive(Clone, Debug)]
pub struct Options {
    pub mode: Mode,
    pub fallback: Vec<String>,
    pub on_part: Hook<Tell>,
    /// Told the share of the text written so far (0 to 1, only ever more), as the words come. Not in Force: its number of tries isn't known.
    pub on_share: Hook<dyn Fn(f64) + Send + Sync>,
}

/// A passage a rewrite starts on: `part` of `parts` (from 1), with `share` (0 to 1) of the text already behind it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PartAt {
    pub part: usize,
    pub parts: usize,
    pub share: f64,
    /// The bytes of the passage itself (the rest of the text starts with them).
    pub len: usize,
}

/// Also given: the answer so far (the passages not done yet as they were), and its end that isn't done yet.
pub type Tell = dyn Fn(PartAt, &Rewritten, &str) + Send + Sync;

/// A callback that may not be there.
pub struct Hook<T: ?Sized>(pub Option<std::sync::Arc<T>>);

impl<T: ?Sized> Clone for Hook<T> {
    fn clone(&self) -> Self {
        Hook(self.0.clone())
    }
}

impl<T: ?Sized> Default for Hook<T> {
    fn default() -> Self {
        Hook(None)
    }
}

impl<T: ?Sized> std::fmt::Debug for Hook<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Hook({})", self.0.is_some())
    }
}

/// The share of the text written so far, from the length of the answers as they come: a passage's are as long as the passage, `tries` times.
#[derive(Default)]
struct Pace {
    /// Bytes behind the passage, its own, its answers' so far, and the last share told with when.
    at: std::sync::Mutex<(usize, usize, usize, Option<(f64, std::time::Instant)>)>,
}

impl Pace {
    const EVERY: std::time::Duration = std::time::Duration::from_millis(300);

    fn part(&self, behind: usize, len: usize) {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        (at.0, at.1, at.2) = (behind, len, 0);
    }

    /// `n` more bytes; the share to tell now, if it is time to.
    fn wrote(&self, n: usize, tries: usize, size: usize) -> Option<f64> {
        let mut at = self.at.lock().unwrap_or_else(|e| e.into_inner());
        at.2 += n;
        let share = (at.0 as f64 + at.1 as f64 * (at.2 as f64 / (tries * at.1).max(1) as f64).min(0.95)) / size as f64;
        if at.3.is_some_and(|(told, when)| share <= told || when.elapsed() < Pace::EVERY) {
            return None;
        }
        at.3 = Some((share, std::time::Instant::now()));
        Some(share)
    }
}

impl Default for Options {
    fn default() -> Options {
        Options { mode: DEFAULT_MODE, fallback: Vec::new(), on_part: Hook(None), on_share: Hook(None) }
    }
}

/// The grammar model's edit count for a text: `&mut |t| checker.count_errors(t)` (check.rs, llm-engine.js's checkNow).
pub type CountErrors<'a> = &'a mut dyn FnMut(&str) -> Result<usize, String>;

/// `rewrite_with` with the default mode.
pub fn rewrite_with_model(
    server: &Server,
    text: &str,
    should_stop: &(dyn Fn() -> bool + Sync),
    count_errors: Option<CountErrors>,
) -> Result<Rewritten, ServerError> {
    rewrite_with(server, text, &Options::default(), should_stop, count_errors)
}

/// writing-tools.js's `rewriteWithModel`: passage by passage, decoded as `opts.mode` says (decode.rs); the answer is kept only if it
/// passes the checks. `should_stop` is asked before every request (Err(Cancelled) once it says yes). `count_errors` is the grammar
/// model's edit count for a text: a rewrite with more than its original fails; if it errs, that check is skipped, never a failure.
/// An empty answer keeps the passage; the text's outer whitespace stays.
pub fn rewrite_with(
    server: &Server,
    text: &str,
    opts: &Options,
    should_stop: &(dyn Fn() -> bool + Sync),
    mut count_errors: Option<CountErrors>,
) -> Result<Rewritten, ServerError> {
    let model = server.model("rewriter")?;
    let can = traits(&model);
    let amount = can.amount;
    let mut count = |t: &str| count_errors.as_mut().and_then(|f| f(t).ok());
    let rest = text.trim_start_matches(js_space);
    let core = rest.trim_end_matches(js_space);
    let (lead, trail) = (&text[..text.len() - rest.len()], &rest[core.len()..]);
    let Passages { chunks, seps } = rewrite_passages(core);
    let (mut outs, mut problems, mut tries, mut forced) = (Vec::new(), Vec::new(), 0, 0);
    let (size, mut read) = (chunks.iter().map(String::len).sum::<usize>().max(1), 0);
    let (pace, tries_each) = (Pace::default(), if opts.mode == Mode::Best4 { 4 } else { 1 });
    let wrote = |n: usize| {
        if let (Some(tell), false) = (&opts.on_share.0, opts.mode == Mode::Force) {
            if let Some(share) = pace.wrote(n, tries_each, size) {
                tell(share);
            }
        }
        !should_stop()
    };
    let bound = Bound { server, model, wrote: &wrote };
    let llama = guarded(&bound, should_stop);
    let whole = |outs: Vec<String>, problems: Vec<Vec<String>>, tries: usize, forced: usize| {
        let body: String = outs.iter().zip(&seps).map(|(o, s)| format!("{o}{s}")).collect();
        Rewritten { text: format!("{lead}{body}{trail}"), problems, tries, chunks: outs, forced, can_force: can.can_force }
    };
    for (i, chunk) in chunks.iter().enumerate() {
        if let Some(tell) = &opts.on_part.0 {
            let earlier = |k: usize| opts.fallback.get(k).filter(|_| opts.mode == Mode::Force);
            let left: Vec<String> = (i..chunks.len()).map(|k| earlier(k).unwrap_or(&chunks[k]).clone()).collect();
            let rest: String = left.iter().zip(&seps[i..]).map(|(o, s)| format!("{o}{s}")).collect::<String>() + trail;
            let so_far = whole([outs.clone(), left].concat(), [problems.clone(), vec![Vec::new(); chunks.len() - i]].concat(), tries, forced);
            tell(PartAt { part: i + 1, parts: chunks.len(), share: read as f64 / size as f64, len: chunk.len() }, &so_far, &rest);
        }
        pace.part(read, chunk.len());
        read += chunk.len();
        if js_trim(chunk).is_empty() {
            outs.push(chunk.clone());
            problems.push(Vec::new());
            continue;
        }
        let before = count(chunk);
        let mut adds_mistake = |out: &str| before.is_some_and(|b| count(out).is_some_and(|after| after > b));
        let mut passes = |out: &str| rewrite_passes(chunk, out) && !adds_mistake(out);
        let out = if opts.mode == Mode::Force {
            let (got, n) = force_passage(&llama, chunk, amount, &mut passes)?;
            tries += n;
            forced += usize::from(got.is_some());
            got.unwrap_or_else(|| opts.fallback.get(i).cloned().unwrap_or_else(|| chunk.clone()))
        } else {
            let (out, n) = decode_passage(&llama, chunk, amount, opts.mode, &mut passes)?;
            tries += n;
            out
        };
        let out = js_trim(&out).to_string();
        if out.is_empty() {
            outs.push(chunk.clone()); // never delete text
            problems.push(vec![NOTHING_BACK.to_string()]);
            continue;
        }
        let mut found = rewrite_problems(chunk, &out);
        if adds_mistake(&out) {
            found.push(GRAMMAR_MISTAKE.into());
        }
        outs.push(out);
        problems.push(found);
    }
    Ok(whole(outs, problems, tries, forced))
}

/// Capitalized words after the first in a sentence, which are mostly names.
pub(crate) fn names_in(text: &str) -> Vec<String> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"(?<=[\p{Ll}0-9,;:] )\p{Lu}[\p{L}'’-]+"));
    matches(&NAME, text).map(|n| n.strip_suffix("'s").or_else(|| n.strip_suffix("’s")).unwrap_or(n).to_string()).collect()
}

/// writing-tools.js's `humanizeProblems`: what a machine can spot for certain in a rewrite (numbers, names, quotes, length, layout,
/// alphabet). The messages are the JS's, word for word.
pub fn humanize_problems(original: &str, rewritten: &str) -> Vec<String> {
    static COMMA_IN_NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"(?<=[0-9]),(?=[0-9])"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| regex(r"[0-9]+(?:\.[0-9]+)?"));
    // A quote opens after a space, a bracket or a dash and closes before anything but a letter or digit, so text that starts halfway through
    // a quote (or holds an inch mark) isn't paired up inside out.
    static QUOTE: LazyLock<Regex> =
        LazyLock::new(|| regex(r#"(?<![^\s(\[{—–-])["“]([^\s"“”][^"“”]*[^\s"“”])["”](?![\p{L}\p{N}])"#));
    static LATIN: LazyLock<Regex> = LazyLock::new(|| regex(r"^\p{Script=Latin}$"));
    let numbers_in = |text: &str| {
        let plain = COMMA_IN_NUMBER.replace_all(text, "");
        let mut found: Vec<String> = matches(&NUMBER, &plain).map(String::from).collect();
        found.sort(); // ASCII, so code-unit order is byte order
        found
    };
    let quotes_in = |text: &str| -> Vec<String> {
        QUOTE.captures_iter(text).map_while(Result::ok).map(|c| c[1].to_string()).collect()
    };
    let line_count = |text: &str| js_trim(text).split('\n').filter(|l| !l.is_empty()).count().max(1);
    let script_share = |text: &str| {
        let letters: Vec<&str> = matches(&LETTER, text).collect();
        letters.iter().filter(|c| LATIN.is_match(c).unwrap_or(false)).count() as f64 / letters.len().max(1) as f64
    };
    let out = js_trim(rewritten);
    if out.is_empty() {
        return vec!["The model didn't return any text.".into()];
    }
    let mut problems = Vec::new();
    let mut after = numbers_in(out);
    let lost: Vec<String> = numbers_in(original)
        .into_iter()
        .filter(|n| match after.iter().position(|a| a == n) {
            Some(i) => {
                after.remove(i);
                false
            }
            None => true,
        })
        .collect();
    // A dropped year may become "the following year" when the year before it stays (all or nothing; training/gates.py's YEAR_PHRASE).
    static YEAR_PHRASE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)(?<![A-Za-z0-9_])(?:the following year|the next year|a year later)(?![A-Za-z0-9_])"));
    let (had, kept) = (numbers_in(original), numbers_in(out));
    let before_year = |n: &str| n.parse::<u32>().ok().and_then(|y| y.checked_sub(1)).map(|y| y.to_string()).filter(|_| n.len() == 4);
    let years: Vec<&String> = lost.iter().filter(|n| before_year(n).is_some_and(|p| had.contains(&p) && kept.contains(&p))).collect();
    let lost: Vec<String> = if !years.is_empty() && matches(&YEAR_PHRASE, out).count() >= years.len() {
        let drop: Vec<String> = years.into_iter().cloned().collect();
        lost.into_iter().filter(|n| !drop.contains(n)).collect()
    } else {
        lost
    };
    if !lost.is_empty() {
        problems.push(format!("Numbers changed or missing: {}.", unique(lost).join(", ")));
    }
    if !after.is_empty() {
        problems.push(format!("Numbers added: {}.", unique(after).join(", ")));
    }
    let missing: Vec<String> = unique(names_in(original)).into_iter().filter(|n| !out.contains(n.as_str())).collect();
    if !missing.is_empty() {
        problems.push(format!("Names that may be missing: {}.", missing.join(", ")));
    }
    if quotes_in(original).iter().any(|q| !out.contains(q.as_str())) {
        problems.push("A quotation changed.".into());
    }
    let ratio = utf16_len(out) as f64 / utf16_len(js_trim(original)).max(1) as f64;
    if !(0.7..=1.4).contains(&ratio) {
        // Math.round; the ratio is never negative, where f64::round (halves away from zero) would differ
        problems.push(format!("The length changed a lot ({}% of the original).", (ratio * 100.0).round()));
    }
    if line_count(original) != line_count(out) {
        problems.push("The line or paragraph layout changed.".into());
    }
    if (script_share(original) - script_share(out)).abs() > 0.05 {
        problems.push("Part of it is in a different alphabet.".into());
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_passages() {
        assert_eq!(humanize_problems("It works.", ""), ["The model didn't return any text."]);
        assert_eq!(humanize_problems("He paid 3 dollars.", "He handed over 4 dollars."), ["Numbers changed or missing: 3.", "Numbers added: 4."]);
        assert_eq!(rewrite_problems("It works.", "It works."), ["Barely changed."]);
        assert_eq!(rewrite_problems("He did not go.", "He went there."), ["A not, no or never changed."]);
        // "can't" -> "cannot" is no change; a dropped "not" still is one
        assert!(rewrite_problems("I can't go to the party tonight.", "I cannot go to the party this evening.").is_empty());
        assert_eq!(rewrite_problems("I can't go to the party tonight.", "I can go to the party this evening."), ["A not, no or never changed."]);
        assert!(rewrite_problems("I won't go to the party tonight.", "I will not go to the party this evening.").is_empty());
        // a dropped year may become "the following year" when the year before it stays (all or nothing)
        let club = "He lost in 2006 and won in 2007 for the club.";
        assert!(humanize_problems(club, "He lost in 2006 and won the following year for the club.").is_empty());
        assert!(humanize_problems(club, "He lost in 2006 and won The Next Year for the club.").is_empty());
        assert_eq!(humanize_problems(club, "He lost in 2006 and won later for the club."), ["Numbers changed or missing: 2007."]);
        assert_eq!(humanize_problems("He won the cup in 2007 for the club.", "He won the cup the following year for the club."), ["Numbers changed or missing: 2007."]);
        assert_eq!(
            humanize_problems("In 2006, 2007 and 2008 he won the cup.", "In 2006 he won the cup, the next year too."),
            ["Numbers changed or missing: 2008."] // 2007 is accepted (2006 stays), 2008 is not (2007 is gone)
        );
        let long = "Mr. Smith left. ".repeat(40);
        let parts = rewrite_passages(&format!("{long}\n\nShort line."));
        assert_eq!(parts.chunks.iter().zip(&parts.seps).map(|(c, s)| format!("{c}{s}")).collect::<String>(), format!("{long}\n\nShort line."));
        assert!(parts.chunks.len() >= 3 && parts.chunks.iter().all(|c| words(c).len() <= MAX_PASSAGE_WORDS));
    }
}
