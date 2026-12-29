//! Clean-up B in the desktop engine, and the voice-command and email-layout layer after it. The same steps, word for word, as
//! nitpicky_model/dictation.py (the reference; read its header for the rules); nitpicky_model/test_dictation_parity.py holds Python, JS and this equal on
//! shared/fixtures/dictation-cleanup.jsonl and shared/fixtures/dictation-commands.jsonl.
//! Suggestion offsets are characters (not bytes), as everywhere in the engine.
use crate::edits::Suggestion;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    A,
    B,
}

pub const GRAMMAR_KINDS: [&str; 5] = ["spelling", "spacing", "capitals", "grammar-model", "overreg"];

use fancy_regex::{Captures, Regex};
use std::sync::LazyLock;

const FUNC: &str = "a an the this that these those my your his her its our their to of in on at for with by from about into around after before over \
under between through until till since during near off up down out like than and or but so if as because when while what which who where how why is are \
was were be been am will would can could should may might must have has had do does did not no yes yeah okay ok well maybe i you he she it we they me \
him us them there here then now please thanks also just only really very much more most too again still even all any some let's";
const DISCOURSE: &str = "okay ok well yes yeah no"; // function words a comma may stay after: "Okay, let's go"
const DET: &str = "the a an my your his her our their this that these those";
const NUM: &str = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen \
twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million";
const UNITS: &str = "am pm o'clock percent";
const DAYS: &str = "monday tuesday wednesday thursday friday saturday sunday today tomorrow yesterday tonight";
const DAYPART: &str = "morning afternoon evening night";
const MONTHS: &str = "january february march april may june july august september october november december";
const TOKEN: &str = r"[A-Za-z0-9][A-Za-z0-9'’:\-]*";

fn re(p: &str) -> Regex {
    Regex::new(p).expect("a constant pattern that compiles (the test every_pattern_compiles forces them all)")
}
static FILL: LazyLock<Regex> = LazyLock::new(|| re(r#"(?i)(^|[.!?]["')\]]*\s+)?(,\s*)?\b(um|uh|erm|er|hmm|mm)\b(\s*,)?"#));
static LIVE_FILL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(,\s*)?\b(?:um|uh|erm|er|hmm|mm)\b(\s*,)?"));
static LAST_WORD: LazyLock<Regex> = LazyLock::new(|| re(r"([A-Za-z0-9'’]+)$"));
static SCRATCH: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bscratch that\b[\s,.!?]*"));
/// Said before "scratch that": not words it takes with it.
static LEAD_WORDS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^[\s\x01]*(?:(?:actually|okay|ok|please|nitpicky)\b[\s,]*)+"));
static SEGMENT: LazyLock<Regex> = LazyLock::new(|| re(r"[^.!?]*[.!?]+\s*|[^.!?]+"));
// A repeated word, with a comma between the two too for I, the, a, an, of, and, we (not to, it: "had to, to keep"; not before "mean"; never you, is, in:
// "I told you you were right", "What it is is a mess", "Come in in a minute"); "a" in lower case only ("Plan A, a cheaper one")
static REPEAT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(I|the|a|an|of|and|we)(?:\s+\1\b|,\s+\1\b(?!\s+mean\b))+|\b(to|it)(?:\s+\2\b)+"));
static MARK: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)([,.])\s*(?:(no|sorry)\b(,?)|I mean,?)\s+"));
static CLAUSE_END: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:[.!?]|$)"));
static TOKEN_ALL: LazyLock<Regex> = LazyLock::new(|| re(&format!("^{TOKEN}$")));
static TOKEN_AT: LazyLock<Regex> = LazyLock::new(|| re(&format!("^[ \\t]*({TOKEN})")));
static TIDY_CAP: LazyLock<Regex> = LazyLock::new(|| re(r"\x01\s*([a-z])"));
static TIDY_BLANKS: LazyLock<Regex> = LazyLock::new(|| re(r"[ \t]+"));
static TIDY_BEFORE_MARK: LazyLock<Regex> = LazyLock::new(|| re(r"\s+([,.!?;:])"));
static FIRST_LETTER: LazyLock<Regex> = LazyLock::new(|| re(r"^([^A-Za-z0-9]*)([a-z])"));
// A stop that is not the end of a sentence: after a title, e.g. / i.e. / vs, in a number or an address. Kept as \x04 while the text is read, put back after.
static ABBR: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:Mr|Mrs|Ms|Dr|Prof)\.(?=\s+[A-Za-z])|\bSt\.(?=\s+[A-Z])|\be\.g\.|\bi\.e\.|\bvs\.|\betc\.(?=\s+[a-z0-9])|\.(?=[A-Za-z0-9])"));
static TITLE: LazyLock<Regex> = LazyLock::new(|| re(r"\b(Mr|Mrs|Ms|Dr|Prof|St)(\.?)(?=\s+[A-Z])"));
static LEAD: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:(?:actually|okay|ok|please|nitpicky)\b[\s,]*)+"));
static TRAIL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?:,?\s*please)?[\s.!?,]*$"));
static C_NEW: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^new (line|paragraph)$"));
static C_UNDO: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^undo(?: that)?$"));
static C_THAT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:delete|scratch) that$"));
static C_LAST: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^delete (?:the )?last (word|sentence)$"));
static C_AFTER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^delete (?:everything |all |the rest |what i said )?(?:after (.+?)(?:,? and)?(?: onwards?| on)?|from (.+?)(?:,? and)? (?:onwards?|on))$"));
static C_REPLACE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:replace|change) (.+?) (?:with|to) (.+)$"));
static C_DELETE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^delete (?:the word )?(.+)$"));
static GREET: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:Dear|Hi|Hello|Hey|Good (?:morning|afternoon|evening))\s+"));
static SIGN: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(Best regards|Kind regards|Warm wishes|Yours sincerely|Yours truly|All the best|Many thanks|Thank you|Thanks|Regards|Sincerely|Cheers|Best)(?:,?\s+(.+?))?[.!]*$"));
static NON_SPACE: LazyLock<Regex> = LazyLock::new(|| re(r"\S+"));

fn has(set: &str, w: &str) -> bool {
    set.split(' ').any(|x| x == w)
}
fn is_lower(w: &str) -> bool {
    w.chars().any(char::is_lowercase) && !w.chars().any(char::is_uppercase) // Python's str.islower
}
fn is_func(w: &str) -> bool {
    let adverb = w.chars().next().is_some_and(char::is_lowercase) && w.ends_with("ly"); // a name like Emily is not one
    let l = w.to_lowercase();
    has(FUNC, &l) || adverb || l.ends_with("n't") || ["'ll", "'re", "'ve", "'d", "'m"].iter().any(|s| l.ends_with(s))
}
fn is_num(w: &str) -> bool {
    let l = w.to_lowercase();
    let digits = w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == ':');
    has(NUM, &l) || digits || l.split('-').all(|p| has(NUM, p))
}
fn all_digits(w: &str) -> bool {
    !w.is_empty() && w.chars().all(|c| c.is_ascii_digit())
}
fn last_char_is(s: &str, marks: &str) -> bool {
    s.chars().last().is_some_and(|c| marks.contains(c))
}

/// The regex engine can give up on a hostile text (its backtrack limit): every step here passes that on, and `clean` / `live_tidy` then leave the text as said.
type R<T> = Result<T, fancy_regex::Error>;

/// `Regex::replace_all` that hands the error back instead of panicking.
fn replace_all(re: &Regex, text: &str, with: impl Fn(&Captures<'_, str>) -> String) -> R<String> {
    let (mut out, mut at) = (String::new(), 0);
    for c in re.captures_iter(text) {
        let c = c?;
        let m = c.get(0).expect("group 0 always matches");
        out.push_str(&text[at..m.start()]);
        out.push_str(&with(&c));
        at = m.end();
    }
    out.push_str(&text[at..]);
    Ok(out)
}

fn fillers(text: &str) -> R<String> {
    let (mut out, mut at) = (String::new(), 0);
    for c in FILL.captures_iter(text) {
        let c = c?;
        let m = c.get(0).unwrap();
        out.push_str(&text[at..m.start()]);
        at = m.end();
        if let Some(start) = c.get(1) {
            out.push_str(start.as_str());
            out.push('\x01'); // the word after it starts a sentence: capitalised in the tidy
        } else if c.get(2).is_some() {
            let follows = text[m.end()..].trim_start().chars().next();
            let last = LAST_WORD.captures(&text[..m.start()])?.map(|l| l[1].to_string());
            if let (Some(f), Some(last)) = (follows, last) {
                if !".!?,;:".contains(f) && (!is_func(&last) || has(DISCOURSE, &last.to_lowercase())) {
                    out.push(',');
                }
            }
        }
    }
    out.push_str(&text[at..]);
    Ok(out)
}

/// A word right before "scratch that" that makes "scratch" the verb of an ordinary clause ("we should scratch that plan", "I'd scratch that off the list").
const VERB_BEFORE: &[&str] = &["to", "should", "would", "will", "can", "could", "must", "may", "might", "shall", "you", "i", "we", "they", "he", "she", "it", "not", "never", "just", "also", "then", "gonna", "let's"];

fn lower_words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '\'' {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether this "scratch that" (`m`, found in `seg`) is the command: its own sentence, or opening a sentence or clause (see `_scratch_command` in dictation.py).
fn scratch_command(seg: &str, m: &fancy_regex::Match<'_>, prev: &str) -> R<bool> {
    let before = replace_all(&LEAD_WORDS, &seg[..m.start()], |_| String::new())?;
    let after = &seg[m.end()..];
    let start = before.chars().all(|c| c.is_whitespace() || "\x01,.;:!?-".contains(c));
    let words = lower_words(&before);
    if let (false, Some(last)) = (start, words.last()) {
        if VERB_BEFORE.contains(&last.as_str()) || ["n't", "'d", "'ll", "'ve", "'re"].iter().any(|e| last.ends_with(e)) {
            return Ok(false);
        }
    }
    if m.as_str().contains([',', '.', '!', '?']) || after.trim().is_empty() {
        return Ok(true);
    }
    let next: String = after.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '\'').collect::<String>().to_lowercase();
    let pool = if start { lower_words(prev) } else { words };
    Ok(!next.is_empty() && pool.contains(&next))
}

fn scratch(text: &str) -> R<String> {
    let mut out: Vec<String> = vec![];
    let mut queue = SEGMENT.find_iter(text).map(|m| m.map(|m| m.as_str().to_string())).collect::<R<Vec<_>>>()?;
    queue.reverse();
    while let Some(seg) = queue.pop() {
        let prev = out.last().cloned().unwrap_or_default();
        let mut found = None;
        for m in SCRATCH.find_iter(&seg) {
            let m = m?;
            if scratch_command(&seg, &m, &prev)? {
                found = Some((m.start(), m.end()));
                break;
            }
        }
        let Some((m_start, m_end)) = found else {
            out.push(seg);
            continue;
        };
        let before = replace_all(&LEAD_WORDS, &seg[..m_start], |_| String::new())?;
        if before.chars().all(|c| c.is_whitespace() || "\x01,.;:!?-".contains(c)) {
            if out.pop().is_none() {
                out.push("Scratch that. ".to_string()); // nothing before it in the dictation: the command layer removes the previous dictation
            }
        }
        let after = &seg[m_end..];
        if !after.trim().is_empty() {
            queue.push(after.to_string());
        }
    }
    Ok(out.concat())
}

/// The kind of a 1 to 3 word phrase. prev_ok: a word comes before it in its sentence (a name at the start of a sentence is not one).
fn cls(toks: &[&str], prev_ok: bool) -> Option<&'static str> {
    let t0 = toks[0].to_lowercase();
    let first_upper = toks[0].chars().next().is_some_and(char::is_uppercase);
    if is_num(toks[0]) {
        let mut rest = &toks[1..];
        while let Some(last) = rest.last() {
            if is_num(last) || has(UNITS, &last.to_lowercase()) || !is_lower(last) || is_func(last) {
                break;
            }
            rest = &rest[..rest.len() - 1]; // the counted words at the end: "four tickets", "ten minutes late"
        }
        return rest.iter().all(|w| is_num(w) || has(UNITS, &w.to_lowercase())).then_some("number");
    }
    if has(DAYS, &t0) {
        return toks[1..].iter().all(|w| has(DAYPART, &w.to_lowercase())).then_some("day");
    }
    if has(MONTHS, &t0) {
        return toks[1..].iter().all(|w| all_digits(w)).then_some("month");
    }
    let named = |w: &str| has(DAYS, w) || has(MONTHS, w) || has(NUM, w);
    if first_upper {
        let ok = toks.iter().all(|w| w.chars().next().is_some_and(char::is_uppercase) && !is_func(w) && !named(&w.to_lowercase()));
        return (ok && prev_ok).then_some("name");
    }
    let words = if has(DET, &t0) && toks.len() > 1 { &toks[1..] } else { toks };
    words.iter().all(|w| is_lower(w) && !is_func(w) && !named(w) && !w.chars().any(|c| c.is_ascii_digit())).then_some("noun")
}

/// The stricter forms of a self-correction: Y ends its sentence, and after a bare "no"/"sorry" Y is a day, month, number, name or a noun after a determiner.
fn speech_form_ok(right: &str, y: &[(usize, &str)], kind: Option<&str>, bare: bool) -> R<bool> {
    let last = y[y.len() - 1];
    if !CLAUSE_END.is_match(&right[last.0 + last.1.len()..])? {
        return Ok(false);
    }
    Ok(!bare || kind != Some("noun") || has(DET, &y[0].1.to_lowercase()))
}

fn repeated(c: &Captures<'_, str>) -> String {
    let (all, word) = (c.get(0).map_or("", |m| m.as_str()), c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str()));
    // "a" is matched in lower case only: "Plan A, a cheaper one" is the writer's
    if c.get(1).is_some_and(|m| m.as_str().eq_ignore_ascii_case("a")) && !all.split(|ch: char| ch == ',' || ch.is_whitespace()).filter(|w| !w.is_empty()).all(|w| w == "a") {
        return all.to_string();
    }
    word.to_string()
}

fn selfcorrect(mut text: String) -> R<String> {
    let mut pos = 0;
    loop {
        let Some(c) = MARK.captures_from_pos(&text, pos)? else { return Ok(text) };
        let m = c.get(0).unwrap();
        let (left, right) = (&text[..m.start()], &text[m.end()..]);
        // the spec's own forms; the rest (a stop before, or no comma after no/sorry) are stricter
        let after = c.get(3).map_or("", |g| g.as_str());
        let loose = c.get(1).unwrap().as_str() == "," && (c.get(2).is_none() || after == ",");
        let bare = c.get(2).is_some() && after.is_empty();
        if bare && c.get(1).is_some_and(|g| g.as_str() == ".") {
            pos = m.start() + 1; // after a stop a bare no/sorry is a new sentence, not a correction ("Thanks, Anna. Sorry Ben.")
            continue;
        }
        let words: Vec<(usize, &str)> = left.split_whitespace().map(|w| (w.as_ptr() as usize - left.as_ptr() as usize, w)).collect();
        let mut xs: Vec<(usize, &str)> = vec![];
        for &(s, w) in words.iter().rev().take(3) {
            if !TOKEN_ALL.is_match(w)? {
                break;
            }
            xs.insert(0, (s, w));
        }
        let (mut ys, mut p): (Vec<(usize, &str)>, usize) = (vec![], 0);
        while ys.len() < 3 {
            let Some(t) = TOKEN_AT.captures(&right[p..])? else { break };
            let g = t.get(1).unwrap();
            ys.push((p + g.start(), g.as_str()));
            p += t.get(0).unwrap().end();
            if !right[p..].starts_with([' ', '\t']) {
                break;
            }
        }
        let mut next = None;
        for n in [3, 2, 1] {
            if xs.len() < n || ys.len() < n {
                continue;
            }
            let (x, y) = (&xs[xs.len() - n..], &ys[..n]);
            let i = words.len() - n;
            let prev_ok = i > 0 && !last_char_is(words[i - 1].1, ".!?") && !words[i - 1].1.contains('\x01');
            let cx = cls(&x.iter().map(|a| a.1).collect::<Vec<_>>(), prev_ok);
            let cy = cls(&y.iter().map(|a| a.1).collect::<Vec<_>>(), true);
            if cx.is_some() && cx == cy && (loose || speech_form_ok(right, y, cy, bare)?) {
                next = Some(format!("{}{}", &left[..x[0].0], &right[y[0].0..]));
                break;
            }
        }
        match next {
            Some(t) => (text, pos) = (t, 0),
            None => pos = m.start() + 1,
        }
    }
}

fn tidy(text: &str) -> R<String> {
    let t = replace_all(&TIDY_CAP, text, |c| c[1].to_uppercase())?.replace('\x01', "");
    let t = replace_all(&TIDY_BLANKS, &t, |_| " ".into())?;
    Ok(replace_all(&TIDY_BEFORE_MARK, &t, |c| c[1].to_string())?.trim().to_string())
}

fn apply_grammar(text: &str, grammar: &dyn Fn(&str) -> Vec<Suggestion>) -> String {
    let mut keep: Vec<Suggestion> = grammar(text).into_iter().filter(|s| s.rule.as_deref().is_some_and(|r| GRAMMAR_KINDS.contains(&r))).collect();
    keep.sort_by_key(|s| (s.start, s.end));
    let bytes: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect(); // character offset -> byte offset
    let (mut end, mut chosen) = (0, vec![]);
    for s in &keep {
        if s.start >= end && s.start <= s.end && s.end < bytes.len() {
            // overlapping or out of range: skipped
            chosen.push(s);
            end = s.end;
        }
    }
    let mut out = text.to_string();
    for s in chosen.iter().rev() {
        out.replace_range(bytes[s.start]..bytes[s.end], &s.replacement);
    }
    out
}

pub fn clean(text: &str, level: Level, grammar: Option<&dyn Fn(&str) -> Vec<Suggestion>>) -> String {
    clean_with(text, level, grammar, "us")
}

/// `clean` with the writer's dialect: "us" and "ca" write "Mr.", "uk" and "au" write "Mr".
pub fn clean_with(text: &str, level: Level, grammar: Option<&dyn Fn(&str) -> Vec<Suggestion>>, dialect: &str) -> String {
    if level == Level::A {
        return text.to_string();
    }
    // the regex engine gave up on this text: it is left as said
    let Ok(t) = clean_b(text, dialect) else { return text.to_string() };
    match grammar {
        Some(g) => apply_grammar(&t, g),
        None => t,
    }
}

fn protect(text: &str) -> R<String> {
    replace_all(&ABBR, text, |c| c[0].replace('.', "\x04"))
}

fn titles(text: &str, dialect: &str) -> R<String> {
    let dot = if matches!(dialect, "us" | "ca") { "." } else { "" };
    replace_all(&TITLE, text, |c| format!("{}{dot}", &c[1]))
}

fn clean_b(text: &str, dialect: &str) -> R<String> {
    let base = protect(&titles(text, dialect)?)?;
    let t = replace_all(&REPEAT, &scratch(&fillers(&base)?)?, repeated)?;
    let mut t = if t != base { tidy(&t)? } else { t };
    t = selfcorrect(t)?;
    if t != base {
        t = replace_all(&FIRST_LETTER, &tidy(&t)?, |c| format!("{}{}", &c[1], c[2].to_uppercase()))?;
    }
    Ok(t.replace('\x04', "."))
}

/// The words typed while speaking ("Type them into the app"): fillers and the listed repeated words only, spaces tidied. No capital, no
/// self-corrections, no grammar: those wait for the release. Same as nitpicky_model/dictation.py's live_tidy.
pub fn live_tidy(text: &str) -> String {
    let tidied = || -> R<String> {
        let t = replace_all(&LIVE_FILL, text, |c| if c.get(1).is_some() && c.get(2).is_some() { ",".into() } else { String::new() })?;
        tidy(&replace_all(&REPEAT, &t, repeated)?)
    };
    tidied().unwrap_or_else(|_| text.to_string())
}

// ------------------------------------------------------------------------------------------------------ voice commands and email layout (phase 2)
// The same steps as nitpicky_model/dictation.py (read its header). Offsets here are byte offsets of the string they belong to; nothing crosses to another engine.

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Undone {
    pub text: String,
    pub prev: String,
}

/// What one dictation does: the text to type, the previous dictation's new text, the notes for the bar, whether "undo" was said with nothing of this dictation
/// to undo, and the dictation as it would be without its last changing command (what Undo puts back).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Outcome {
    pub text: String,
    pub prev: String,
    pub notes: Vec<String>,
    pub undo: bool,
    pub undone: Option<Undone>,
}

fn unchanged(text: &str, prev: &str) -> Outcome {
    Outcome { text: text.into(), prev: prev.into(), notes: vec![], undo: false, undone: None }
}

/// The words of `s` as (start, end, lower-cased text): letters and digits, with an apostrophe between two of them.
fn tokens(s: &str) -> Vec<(usize, usize, String)> {
    let cs: Vec<(usize, char)> = s.char_indices().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < cs.len() {
        if cs[i].1.is_alphanumeric() {
            let mut j = i + 1;
            while j < cs.len() && (cs[j].1.is_alphanumeric() || (matches!(cs[j].1, '\'' | '’') && j + 1 < cs.len() && cs[j + 1].1.is_alphanumeric())) {
                j += 1;
            }
            let end = if j < cs.len() { cs[j].0 } else { s.len() };
            out.push((cs[i].0, end, s[cs[i].0..end].to_lowercase().replace('’', "'")));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn last_match(s: &str, x: &[String]) -> Option<(usize, usize)> {
    let toks = tokens(s);
    let n = x.len();
    (0..=toks.len().checked_sub(n)?).rev().find(|&k| (0..n).all(|i| toks[k + i].2 == x[i])).map(|k| (toks[k].0, toks[k + n - 1].1))
}

/// The sentences of `text` (each with the spaces after it), titles and numbers kept whole.
fn segments(text: &str) -> R<Vec<String>> {
    let (mut out, mut at) = (vec![], 0);
    for m in SEGMENT.find_iter(&protect(text)?) {
        let len = m?.as_str().len();
        out.push(text[at..at + len].to_string());
        at += len;
    }
    Ok(out)
}

fn words_of(s: &str) -> Vec<String> {
    tokens(s).into_iter().map(|t| t.2).collect()
}

fn clip(s: &str) -> String {
    let s = s.trim().trim_start_matches([',', ';', ':', ' ']).trim_end_matches(['.', '!', '?', ' ']);
    if s.chars().count() <= 27 { s.to_string() } else { format!("{}…", s.chars().take(27).collect::<String>().trim_end()) }
}

fn cap(s: &str) -> String {
    let mut cs = s.chars();
    match cs.next() {
        Some(c) if c.is_ascii_lowercase() => format!("{}{}", c.to_ascii_uppercase(), cs.as_str()),
        _ => s.to_string(),
    }
}

fn starts_sentence(left: &str) -> bool {
    let t = left.trim_end_matches([' ', '\t']);
    t.is_empty() || t.ends_with(['.', '!', '?', '\n'])
}

/// `s` without s[i..j]: the spaces closed up, and a capital where a sentence now starts.
fn cut(s: &str, i: usize, j: usize) -> String {
    let (mut left, mut right) = (s[..i].to_string(), s[j..].to_string());
    if right.starts_with([',', '.', ';', ':', '!', '?']) {
        left = left.trim_end_matches([' ', '\t']).to_string();
    } else if left.ends_with([' ', '\t']) && right.starts_with([' ', '\t']) {
        right = right.trim_start_matches([' ', '\t']).to_string();
    }
    if left.trim_matches([' ', '\t']).is_empty() {
        right = right.trim_start_matches([' ', '\t']).to_string();
    }
    if starts_sentence(&left) { left + &cap(&right) } else { left + &right }
}

/// (s without its last sentence, that sentence), or None when `s` has none.
fn drop_last_sentence(s: &str) -> R<Option<(String, String)>> {
    let mut segs = segments(s)?;
    while segs.last().is_some_and(|g| g.trim().is_empty()) {
        segs.pop();
    }
    let Some(last) = segs.pop() else { return Ok(None) };
    Ok(Some((s[..segs.concat().len()].to_string(), last.trim().to_string())))
}

enum Cmd {
    Line,
    Paragraph,
    Undo,
    That,
    Last(bool), // true: the sentence, false: the word
    After(Vec<String>, String),
    Replace(Vec<String>, String, String),
    Delete(Vec<String>, String),
}

enum Item {
    Text(String),
    Cmd(Cmd, String),
}

/// The command a whole sentence is.
fn parse(seg: &str) -> R<Option<Cmd>> {
    let s = LEAD.replace(seg.trim(), "").to_string();
    let s = TRAIL.replace(&s, "").trim().to_string();
    if s.is_empty() {
        return Ok(None);
    }
    if let Some(m) = C_NEW.captures(s.as_str())? {
        return Ok(Some(if m[1].eq_ignore_ascii_case("line") { Cmd::Line } else { Cmd::Paragraph }));
    }
    if C_UNDO.is_match(s.as_str())? {
        return Ok(Some(Cmd::Undo));
    }
    if C_THAT.is_match(s.as_str())? {
        return Ok(Some(Cmd::That));
    }
    if let Some(m) = C_LAST.captures(s.as_str())? {
        return Ok(Some(Cmd::Last(m[1].eq_ignore_ascii_case("sentence"))));
    }
    if let Some(m) = C_AFTER.captures(s.as_str())? {
        let word = m.get(1).or_else(|| m.get(2)).map_or("", |g| g.as_str());
        let x = words_of(word);
        return Ok((1..=3).contains(&x.len()).then(|| Cmd::After(x, word.trim().to_string())));
    }
    if let Some(m) = C_REPLACE.captures(s.as_str())? {
        let (x, y) = (words_of(&m[1]), words_of(&m[2]));
        return Ok(((1..=3).contains(&x.len()) && (1..=6).contains(&y.len())).then(|| Cmd::Replace(x, m[1].trim().to_string(), m[2].trim().to_string())));
    }
    if let Some(m) = C_DELETE.captures(s.as_str())? {
        let x = words_of(&m[1]);
        return Ok((1..=3).contains(&x.len()).then(|| Cmd::Delete(x, m[1].trim().to_string())));
    }
    Ok(None)
}

fn pad(cur: String) -> String {
    if !cur.is_empty() && !cur.ends_with([' ', '\t', '\n']) { cur + " " } else { cur }
}

fn rtrim(s: &str) -> String {
    s.trim_end_matches([' ', '\t']).to_string()
}

struct Step {
    cur: String,
    prev: String,
    note: String,
    changed: bool,
    plain: bool,
}

/// Runs one command on this dictation so far (`cur`) and the previous one (`prev`). `plain`: it was not a command here (its words stay as typed).
fn run1(cmd: &Cmd, cur: String, prev: String) -> R<Step> {
    let done = |cur: String, prev: String, note: String| Step { cur, prev, note, changed: true, plain: false };
    let nothing = |cur: String, prev: String| Step { cur, prev, note: "Nothing to delete".into(), changed: false, plain: false };
    match cmd {
        Cmd::Line | Cmd::Paragraph => {
            let line = matches!(cmd, Cmd::Line);
            Ok(done(rtrim(&cur) + if line { "\n" } else { "\n\n" }, prev, if line { "New line" } else { "New paragraph" }.into()))
        }
        Cmd::That | Cmd::Last(true) => {
            for in_cur in [true, false] {
                let Some(mut c) = drop_last_sentence(if in_cur { &cur } else { &prev })? else { continue };
                if matches!(cmd, Cmd::That) && !in_cur {
                    c = (String::new(), prev.trim().to_string()); // said alone: the whole previous dictation goes
                }
                let note = format!("Deleted '{}'", clip(&c.1));
                return Ok(if in_cur { done(if c.0.trim().is_empty() { String::new() } else { pad(c.0) }, prev, note) } else { done(cur, rtrim(&c.0), note) });
            }
            Ok(nothing(cur, prev))
        }
        Cmd::Last(false) => {
            for in_cur in [true, false] {
                let s = if in_cur { &cur } else { &prev };
                let Some(&(i, j, _)) = tokens(s).last() else { continue };
                let (next, note) = (cut(s, i, j), format!("Deleted '{}'", clip(&s[i..j])));
                return Ok(if in_cur { done(pad(next), prev, note) } else { done(cur, rtrim(&next), note) });
            }
            Ok(nothing(cur, prev))
        }
        Cmd::After(x, said) | Cmd::Replace(x, said, _) | Cmd::Delete(x, said) => {
            let found = [true, false].into_iter().find_map(|in_cur| last_match(if in_cur { &cur } else { &prev }, x).map(|span| (in_cur, span)));
            let Some((in_cur, (i, j))) = found else {
                return Ok(if matches!(cmd, Cmd::After(..)) {
                    Step { cur, prev, note: format!("Couldn't find '{}'", clip(said)), changed: false, plain: false }
                } else {
                    Step { cur, prev, note: String::new(), changed: false, plain: true } // "replace", "change" and "delete X" are ordinary sentences when X isn't there
                });
            };
            let s = if in_cur { cur.clone() } else { prev.clone() };
            let (next, note) = match cmd {
                Cmd::After(..) => {
                    let tail = &s[j..];
                    let mark = tail.trim_end().chars().last().filter(|c| ".!?".contains(*c)).map(String::from).unwrap_or_default();
                    if tail.trim_matches(['.', '!', '?', ' ', '\t']).is_empty() {
                        return Ok(nothing(cur, prev));
                    }
                    (format!("{}{mark}", &s[..j]), format!("Deleted '{}'", clip(tail)))
                }
                Cmd::Delete(..) => (cut(&s, i, j), format!("Deleted '{}'", clip(&s[i..j]))),
                Cmd::Replace(_, _, y) => {
                    let y2 = if s[i..].chars().next().is_some_and(char::is_uppercase) && starts_sentence(&s[..i]) { cap(y) } else { y.clone() };
                    (format!("{}{y2}{}", &s[..i], &s[j..]), format!("Replaced '{}' with '{}'", clip(&s[i..j]), clip(y)))
                }
                _ => unreachable!(),
            };
            Ok(if in_cur { done(pad(next), prev, note) } else { done(cur, rtrim(&next), note) })
        }
        Cmd::Undo => Ok(Step { cur, prev, note: String::new(), changed: false, plain: false }),
    }
}

fn run_items(items: &[Item], mut prev: String, skip: &[usize]) -> R<(String, String, Vec<String>, Vec<usize>)> {
    let (mut cur, mut notes, mut changed) = (String::new(), vec![], vec![]);
    for (i, it) in items.iter().enumerate() {
        match it {
            Item::Text(seg) => cur += &if cur.ends_with('\n') { cap(seg) } else { seg.clone() },
            Item::Cmd(cmd, said) => {
                if skip.contains(&i) {
                    continue;
                }
                let step = run1(cmd, std::mem::take(&mut cur), std::mem::take(&mut prev))?;
                (cur, prev) = (step.cur, step.prev);
                if step.plain {
                    cur += said;
                    continue;
                }
                notes.push(step.note);
                if step.changed {
                    changed.push(i);
                }
            }
        }
    }
    Ok((rtrim(&cur), prev, notes, changed))
}

fn commands_r(text: &str, prev: &str) -> R<Outcome> {
    let mut items = vec![];
    for seg in segments(text)? {
        items.push(match parse(&seg)? {
            Some(c) => Item::Cmd(c, seg),
            None => Item::Text(seg),
        });
    }
    if !items.iter().any(|it| matches!(it, Item::Cmd(..))) {
        return Ok(unchanged(text, prev));
    }
    let (mut skip, mut stack, mut undo) = (vec![], vec![], false);
    for (i, it) in items.iter().enumerate() {
        match it {
            Item::Cmd(Cmd::Undo, _) => {
                skip.push(i);
                match stack.pop() {
                    Some(k) => skip.push(k),
                    None => undo = true,
                }
            }
            Item::Cmd(..) => stack.push(i),
            Item::Text(_) => {}
        }
    }
    let (out, new_prev, notes, changed) = run_items(&items, prev.to_string(), &skip)?;
    let undone = match changed.last() {
        Some(&last) => {
            let (back, back_prev, _, _) = run_items(&items, prev.to_string(), &[skip.clone(), vec![last]].concat())?;
            Some(Undone { text: back, prev: back_prev })
        }
        None => None,
    };
    Ok(Outcome { text: out, prev: new_prev, notes, undo, undone })
}

/// Whole-sentence voice commands on the dictated text (`text`), acting on it and on the previous dictation (`prev`, passed only while it is still in the field).
pub fn commands(text: &str, prev: &str) -> Outcome {
    commands_r(text, prev).unwrap_or_else(|_| unchanged(text, prev)) // the regex engine gave up on this text: left as said
}

fn is_name(w: &str) -> bool {
    let w = w.trim_matches([',', '.', '!', '?', ';', ':']);
    w.chars().next().is_some_and(char::is_uppercase) && !is_func(w)
}

fn greeting(text: &str, before: &str) -> R<String> {
    let m = if before.trim().is_empty() { GREET.find(text)? } else { None };
    let Some(m) = m else { return Ok(text.to_string()) };
    let base = m.end();
    let mut toks = vec![];
    for t in NON_SPACE.find_iter(&text[base..]).take(4) {
        let t = t?;
        toks.push((base + t.start(), base + t.end(), t.as_str().to_string()));
    }
    let mut group: Option<usize> = None; // how many tokens the greeting takes
    for (k, t) in toks.iter().enumerate() {
        if t.2.ends_with(',') {
            let ok = k < 2 || toks[..=k].iter().all(|t| is_name(t.2.trim_matches(',')) || matches!(t.2.trim_matches(',').to_lowercase().as_str(), "or" | "and" | "of"));
            if ok {
                group = Some(k + 1);
            }
            break;
        }
    }
    if group.is_none() {
        let mut n = 0;
        for t in &toks {
            if !is_name(&t.2) {
                break;
            }
            n += 1;
            if t.2.ends_with(['.', '!', '?']) {
                break;
            }
        }
        group = (n > 0).then_some(n);
    }
    let Some(n) = group else { return Ok(text.to_string()) };
    let end = toks[n - 1].1;
    let rest = text[end..].trim_start();
    let mut head = text[..end].to_string();
    if head.ends_with(['.', ',']) {
        head.pop();
    }
    let comma = if head.ends_with(['!', '?']) { "" } else { "," };
    Ok(format!("{head}{comma}\n\n{}", cap(rest)))
}

fn sign_off(text: &str, before: &str) -> R<String> {
    let mut segs = segments(text)?;
    while segs.last().is_some_and(|g| g.trim().is_empty()) {
        segs.pop();
    }
    let Some(last) = segs.pop() else { return Ok(text.to_string()) };
    let Some(m) = SIGN.captures(last.trim())? else { return Ok(text.to_string()) };
    let phrase = m[1].to_string();
    let name = m.get(2).map_or("", |g| g.as_str()).trim().trim_end_matches(',').trim().to_string();
    let names: Vec<&str> = name.split_whitespace().collect();
    if !names.is_empty() && !(names.len() <= 3 && names.iter().all(|w| is_name(w))) {
        return Ok(text.to_string());
    }
    if names.is_empty() && matches!(phrase.to_lowercase().as_str(), "best" | "thanks" | "thank you" | "cheers") {
        return Ok(text.to_string());
    }
    let head = rtrim(&text[..segs.concat().len()]);
    if head.trim().is_empty() && before.trim().is_empty() {
        return Ok(text.to_string());
    }
    let trailing = |s: &str| s.len() - s.trim_end_matches('\n').len();
    let have = if head.trim().is_empty() { trailing(before) } else { trailing(&head) };
    let lower = phrase.to_lowercase();
    let canon = format!("{}{}", lower[..1].to_uppercase(), &lower[1..]);
    Ok(format!("{head}{}{canon},\n{}", "\n".repeat(2usize.saturating_sub(have)), names.join(" ")))
}

/// The text laid out as an email when `on`: a greeting (only with nothing before the caret, `before`) and a sign-off. The notes are what the bar says.
pub fn layout(text: &str, before: &str, on: bool) -> (String, Vec<String>) {
    if !on || text.trim().is_empty() {
        return (text.to_string(), vec![]);
    }
    let laid = || -> R<String> { Ok(sign_off(&greeting(&protect(text)?, before)?, before)?.replace('\x04', ".")) };
    match laid() {
        Ok(t) if t != text => (t, vec!["Laid out as an email".to_string()]),
        _ => (text.to_string(), vec![]),
    }
}

/// The command layer then the layout; nothing at level A. What an app does at delivery.
pub fn finish(text: &str, level: Level, prev: &str, before: &str, layout_on: bool) -> Outcome {
    if level == Level::A {
        return unchanged(text, prev);
    }
    let c = commands(text, prev);
    let (laid, lay_notes) = layout(&c.text, before, layout_on);
    let undone = match &c.undone {
        Some(u) => Some(Undone { text: layout(&u.text, before, layout_on).0, prev: u.prev.clone() }),
        None if !lay_notes.is_empty() => Some(Undone { text: c.text.clone(), prev: c.prev.clone() }),
        None => None,
    };
    Outcome { text: laid, prev: c.prev, notes: [c.notes, lay_notes].concat(), undo: c.undo, undone }
}

/// Clean-up then the command layer: what an app does with one dictation.
pub fn dictate(heard: &str, level: Level, prev: &str, before: &str, layout_on: bool, dialect: &str, grammar: Option<&dyn Fn(&str) -> Vec<Suggestion>>) -> Outcome {
    finish(&clean_with(heard, level, grammar, dialect), level, prev, before, layout_on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn b(t: &str) -> String {
        clean(t, Level::B, None)
    }

    fn sug(start: usize, end: usize, replacement: &str, rule: Option<&str>) -> Suggestion {
        Suggestion { start, end, replacement: replacement.into(), reason: String::new(), kind: None, rule: rule.map(Into::into) }
    }

    fn load() -> Vec<serde_json::Value> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/fixtures/dictation-cleanup.jsonl");
        std::fs::read_to_string(path).unwrap().lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    /// The patterns are constants: they compile or the first test run says so. Forcing every one here means a bad pattern can never first fail in the field.
    #[test]
    fn every_pattern_compiles() {
        for r in [&FILL, &LIVE_FILL, &LAST_WORD, &SCRATCH, &LEAD_WORDS, &SEGMENT, &REPEAT, &MARK, &CLAUSE_END, &TOKEN_ALL, &TOKEN_AT, &TIDY_CAP, &TIDY_BLANKS, &TIDY_BEFORE_MARK, &FIRST_LETTER,
            &ABBR, &TITLE, &LEAD, &TRAIL, &C_NEW, &C_UNDO, &C_THAT, &C_LAST, &C_AFTER, &C_REPLACE, &C_DELETE, &GREET, &SIGN, &NON_SPACE] {
            LazyLock::force(r);
        }
    }

    /// A text the regex engine gives up on (its backtrack limit) is returned as said, never a panic.
    #[test]
    fn a_text_the_regex_engine_gives_up_on_is_left_as_said() {
        let hostile = format!("I{}x", " ".repeat(3_000_000));
        assert!(replace_all(&REPEAT, &hostile, repeated).is_err(), "the premise: the engine gives up on this one");
        assert_eq!(b(&hostile), hostile);
        assert_eq!(live_tidy(&hostile), hostile);
    }

    #[test]
    fn the_rules() {
        assert_eq!(b("um so I think uh we should go"), "So I think we should go");
        assert_eq!(b("I I think the the plan works"), "I think the plan works");
        assert_eq!(b("that that is fine"), "that that is fine");
        assert_eq!(b("very very good"), "very very good");
        assert_eq!(b("meet on Tuesday, no, Wednesday"), "Meet on Wednesday");
        assert_eq!(b("call me at five, I mean six"), "Call me at six");
        assert_eq!(b("I said no, Tuesday works"), "I said no, Tuesday works");
        assert_eq!(b("This is wrong. Scratch that. This is right."), "This is right.");
    }

    // Speech-model punctuation (Speech-punct): commas inside a stutter, commas or a stop around "no", "sorry", "I mean". Same forms as test_dictation.py.
    #[test]
    fn speech_punctuation_is_read() {
        for (text, want) in [
            ("I, I think we should go", "I think we should go"),
            ("Please put the, the keys in the drawer.", "Please put the keys in the drawer."),
            ("I, I, I really need a break.", "I really need a break."),
            ("I need a, a pencil.", "I need a pencil."),
            ("Meet on Tuesday, no Wednesday.", "Meet on Wednesday."),
            ("Meet on Tuesday, no, Wednesday.", "Meet on Wednesday."),
            ("The deadline is in March, sorry April.", "The deadline is in April."),
            ("I'll take the train, no the bus.", "I'll take the bus."),
            ("Please book the room for Monday. Sorry, Wednesday.", "Please book the room for Wednesday."),
            ("The package is under the desk. No, the table.", "The package is under the table."),
            ("I'll see you tomorrow. I mean Friday.", "I'll see you Friday."),
            ("I, I will send it to John. No, Michael.", "I will send it to Michael."),
            ("This is wrong, scratch that, this is right.", "This is right."),
        ] {
            assert_eq!(b(text), want, "{text}");
        }
        assert_eq!(live_tidy("I, I think we should go"), "I think we should go");
        assert_eq!(live_tidy("put the, the keys in the drawer"), "put the keys in the drawer");
    }

    #[test]
    fn speech_punctuation_that_stays() {
        for text in [
            "Can you, you hear me?",
            "Thank you, you were great.",
            "I like it, it works.",
            "She was too weary to do more than she just had to, to keep living.",
            "That, that's fine.",
            "What it is, is a mess.",
            "I, I mean, it's fine.",
            "You and I, I mean it.",
            "No, I mean it.",
            "I like dogs, no cats.",
            "Tell Mark no, Peter will do it.",
            "Buy milk no oats.",
            "Pick Tuesday, no Wednesday works for me.",
            "The answer is no. Wednesday doesn't work either.",
            "I spoke with Anna. Sorry, Peter, I can't help.",
            "Take the report. No, the summary is fine.",
            // Cases found in review
            "I told you you were right.",
            "Did I tell you you look great?",
            "What it is is a mess.",
            "Come in in a minute.",
            "Come in, in a minute.",
            "Log in, in the top right corner.",
            "Thanks, Anna. Sorry Ben.",
            "I can't make dinner with Lisa. Sorry Tom.",
            "The party starts at eight. No one.",
            "Plan A, a cheaper one.",
        ] {
            assert_eq!(b(text), text, "{text}");
            assert_eq!(live_tidy(text), text, "{text}");
        }
    }

    #[test]
    fn live_tidy_drops_only_fillers_and_listed_repeats() {
        assert_eq!(live_tidy("um so I think uh we should go"), "so I think we should go");
        assert_eq!(live_tidy("I I think the the plan works"), "I think the plan works");
        assert_eq!(live_tidy("I think, um, we should"), "I think, we should");
        assert_eq!(live_tidy("that that is fine"), "that that is fine");
        assert_eq!(live_tidy("very very good"), "very very good");
        assert_eq!(live_tidy("meet on Tuesday, no, Wednesday"), "meet on Tuesday, no, Wednesday");
        assert_eq!(live_tidy("scratch that"), "scratch that");
        assert_eq!(live_tidy("so I think um"), "so I think");
    }

    #[test]
    fn non_ascii_text_keeps_its_places() {
        assert_eq!(b("um meet José on Tuesday, no, Wednesday"), "Meet José on Wednesday");
        assert_eq!(b("Meet José on Tuesday, no, Wednesday"), "Meet José on Wednesday");
        assert_eq!(b("José said uh I I agree"), "José said I agree");
    }

    #[test]
    fn level_a_returns_the_input() {
        for t in ["um so I I think uh we should go", "meet on Tuesday, no, Wednesday", "lower case stays"] {
            assert_eq!(clean(t, Level::A, None), t);
        }
    }

    #[test]
    fn the_set_bars() {
        let rows = load();
        let (mut ok, mut changed, mut kept, mut same) = (0, 0, 0, 0);
        let mut missed = vec![];
        for r in &rows {
            let (text, expected) = (r["text"].as_str().unwrap(), r["expected"].as_str().unwrap());
            let out = b(text);
            if r["kind"] == "unchanged" {
                same += 1;
                kept += (out == text) as usize;
            } else {
                changed += 1;
                ok += (out == expected) as usize;
                if out != expected {
                    missed.push((text.to_string(), out));
                }
            }
        }
        println!("expected exact {ok}/{changed}, unchanged {kept}/{same}");
        assert_eq!((changed, same), (150, 50));
        assert!(ok >= 135, "{missed:?}");
        assert_eq!(kept, 50);
    }

    #[test]
    fn grammar_kinds_are_real_rule_ids() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension/public/rules.json");
        let rules: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let ids: Vec<&str> = rules.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert!(GRAMMAR_KINDS.iter().all(|k| ids.contains(k)));
        for never in ["cap1", "run-ons", "split-stops", "long-sentences", "formal-tone", "ai-words", "word-swaps"] {
            assert!(!GRAMMAR_KINDS.contains(&never));
        }
    }

    #[test]
    fn grammar_applies_only_accepted_kinds() {
        let seen = std::cell::RefCell::new(vec![]);
        let grammar = |text: &str| {
            seen.borrow_mut().push(text.to_string());
            let at = |w: &str| text.chars().count() - text.split(w).nth(1).unwrap().chars().count() - w.chars().count();
            let (teh, big, also) = (at("Teh"), at("big"), at("also"));
            vec![
                sug(teh, teh + 3, "The", Some("spelling")),
                sug(big, big + 3, "substantial", Some("word-swaps")),
                sug(also, also + 4, "furthermore", Some("ai-words")),
                sug(0, 1, "X", None),
            ]
        };
        assert_eq!(clean("um teh big plan is also fine", Level::B, Some(&grammar)), "The big plan is also fine");
        assert_eq!(*seen.borrow(), ["Teh big plan is also fine"]); // it reads the cleaned text
        assert_eq!(clean("um teh big plan", Level::A, Some(&grammar)), "um teh big plan"); // level a never calls it
        assert_eq!(seen.borrow().len(), 1);
    }

    #[test]
    fn grammar_offsets_are_characters_and_overlaps_are_skipped() {
        let grammar = |_: &str| vec![sug(6, 10, "café", Some("spelling")), sug(8, 9, "Z", Some("spelling")), sug(30, 31, "Q", Some("spelling"))];
        assert_eq!(clean("um José, kafe is open", Level::B, Some(&grammar)), "José, café is open");
    }

    #[test]
    fn grammar_none_means_no_grammar() {
        assert_eq!(b("teh plan"), "teh plan"); // nothing to clean: left exactly as said
        assert_eq!(b("teh plan um"), "Teh plan");
    }

    // Voice commands and email layout (Layer 1): the same rules as nitpicky_model/test_dictation_commands.py.
    fn cmds(text: &str, prev: &str) -> Outcome {
        commands(text, prev)
    }

    #[test]
    fn titles_never_end_a_sentence_and_follow_the_dialect() {
        let c = |t: &str, level: Level, d: &str| clean_with(t, level, None, d);
        assert_eq!(c("I saw Mr Smith yesterday.", Level::B, "us"), "I saw Mr. Smith yesterday.");
        assert_eq!(c("I saw Mr. Smith yesterday.", Level::B, "uk"), "I saw Mr Smith yesterday.");
        assert_eq!(c("I saw Dr Smith yesterday.", Level::B, "au"), "I saw Dr Smith yesterday.");
        assert_eq!(c("I saw Dr Smith yesterday.", Level::B, "ca"), "I saw Dr. Smith yesterday.");
        assert_eq!(b("Mr. um smith will join."), "Mr. smith will join.");
        assert_eq!(c("I saw Mr Smith yesterday.", Level::A, "us"), "I saw Mr Smith yesterday.");
        assert_eq!(b("Scratch that. Let's meet at one."), "Scratch that. Let's meet at one.");
    }

    #[test]
    fn a_command_is_a_whole_sentence() {
        for t in ["Tell him to delete that file.", "I started a new paragraph.", "Can you delete that?", "Delete the old file."] {
            let r = cmds(t, "Earlier text.");
            assert_eq!((r.text.as_str(), r.prev.as_str(), r.notes.len(), r.undo), (t, "Earlier text.", 0, false), "{t}");
        }
    }

    #[test]
    fn commands_act_on_this_dictation_first_then_the_previous_one() {
        let r = cmds("I love you all. Delete everything after love. See you soon.", "");
        assert_eq!((r.text.as_str(), r.notes.clone()), ("I love. See you soon.", vec!["Deleted 'you all'".to_string()]));
        assert_eq!(r.undone, Some(Undone { text: "I love you all. See you soon.".into(), prev: String::new() }));
        let r = cmds("Delete everything after love.", "I love you all.");
        assert_eq!((r.text.as_str(), r.prev.as_str()), ("", "I love."));
        assert_eq!(cmds("Delete tomorrow.", "Meet me tomorrow. Bring a pen tomorrow.").prev, "Meet me tomorrow. Bring a pen.");
        let r = cmds("I love it. Delete everything after love.", "We love you all. Love is great.");
        assert_eq!((r.text.as_str(), r.prev.as_str()), ("I love.", "We love you all. Love is great."));
    }

    #[test]
    fn a_missing_word_changes_nothing_and_says_so() {
        let r = cmds("Delete everything after love.", "Nothing here.");
        assert_eq!((r.text.as_str(), r.prev.as_str(), r.notes.clone(), r.undone), ("", "Nothing here.", vec!["Couldn't find 'love'".to_string()], None));
        let r = cmds("I like cats. Replace birds with fish.", "");
        assert_eq!((r.text.as_str(), r.notes.len()), ("I like cats. Replace birds with fish.", 0)); // the plain-text ruling
    }

    #[test]
    fn quotes_are_cut_at_27_characters_and_undo_cancels_the_last_command() {
        assert_eq!(cmds("Delete that.", "This is a very long sentence that goes on and on.").notes, vec!["Deleted 'This is a very long sentenc…'".to_string()]);
        assert_eq!(cmds("I love you all. Delete that. Undo.", "").text, "I love you all.");
        assert_eq!(cmds("A. B. Delete that. Delete that. Undo that.", "").text, "A.");
        let r = cmds("Undo.", "Hello.");
        assert_eq!((r.undo, r.text.as_str(), r.prev.as_str()), (true, "", "Hello."));
        let r = cmds("Delete that.", "Hello there.");
        assert_eq!((r.prev.as_str(), r.undone), ("", Some(Undone { text: String::new(), prev: "Hello there.".into() })));
        assert_eq!(cmds("Just a sentence.", "Hello.").undone, None);
    }

    #[test]
    fn level_a_has_no_commands_and_no_layout() {
        let r = finish("Delete that.", Level::A, "Hello.", "", true);
        assert_eq!((r.text.as_str(), r.prev.as_str(), r.notes.len(), r.undone), ("Delete that.", "Hello.", 0, None));
        assert_eq!(finish("Hi John how are you", Level::A, "", "", true).text, "Hi John how are you");
    }

    #[test]
    fn layout_lays_out_a_greeting_and_a_sign_off() {
        let l = |t: &str, before: &str, on: bool| layout(t, before, on);
        assert_eq!(l("Hi John how are you", "", true).0, "Hi John,\n\nHow are you");
        assert_eq!(l("Hi John how are you", "Subject", true).0, "Hi John how are you");
        assert_eq!(l("Hi John how are you", "", false).0, "Hi John how are you");
        assert_eq!(l("Hi John how are you", "", true).1, vec!["Laid out as an email".to_string()]);
        assert_eq!(l("See you then. Thanks, Anna.", "x", true).0, "See you then.\n\nThanks,\nAnna");
        assert_eq!(l("See you then. Thanks for the help.", "x", true).0, "See you then. Thanks for the help.");
        assert_eq!(l("Thanks Anna.", "", true).0, "Thanks Anna.");
        assert_eq!(l("Looking forward to it. Best.", "x", true).0, "Looking forward to it. Best.");
        let r = finish("Hi John how are you", Level::B, "", "", true);
        assert_eq!((r.notes, r.undone), (vec!["Laid out as an email".to_string()], Some(Undone { text: "Hi John how are you".into(), prev: String::new() })));
    }

    #[test]
    fn a_command_shaped_sentence_is_found_without_a_field() {
    }

    #[test]
    fn the_command_set_bars() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/fixtures/dictation-commands.jsonl");
        let rows: Vec<serde_json::Value> = std::fs::read_to_string(path).unwrap().lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect();
        let s = |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or("").to_string();
        let (mut same, mut kept, mut changed, mut exact) = (0, 0, 0, 0);
        let mut wrong = vec![];
        for r in &rows {
            let got = dictate(&s(r, "text"), Level::B, &s(r, "prev"), &s(r, "before"), r["layout"].as_bool().unwrap_or(false), r["dialect"].as_str().unwrap_or("us"), None);
            let want_prev = r["expected_prev"].as_str().map(String::from).unwrap_or_else(|| s(r, "prev"));
            let notes_ok = r["notes"].as_array().is_none_or(|n| n.iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>() == got.notes);
            let ok = got.text == s(r, "expected") && got.prev == want_prev && got.undo == r["undo"].as_bool().unwrap_or(false) && notes_ok;
            if r["kind"] == "nocommand" {
                same += 1;
                kept += (ok && got.notes.is_empty() && got.undone.is_none()) as usize;
            } else {
                changed += 1;
                exact += ok as usize;
            }
            if !ok {
                wrong.push((s(r, "id"), s(r, "text"), got.text, got.prev, got.notes));
            }
        }
        println!("commands exact {exact}/{changed}, must-not-trigger unchanged {kept}/{same}");
        assert!(rows.len() >= 120 && same >= 40 && kept == same && exact * 100 >= 95 * changed, "{wrong:?}");
    }
}
