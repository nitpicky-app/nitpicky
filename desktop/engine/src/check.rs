//! The checking flow: a port of extension/public/llm-engine.js's check() and checkNow() and the answer cache they share. A text's
//! sentences (the "References" cut, too-long ones skipped), each asked of the grammar pipeline with the document's repeated words it
//! contains, the answers turned into described suggestions and run-on flags, cached per sentence, and placed in the whole
//! text. Positions are characters. nitpicky_model/test_check_parity.py holds it to llm-engine.js running in Chrome. check_careful is
//! the desktop's 12B stage over the same sentences (no JS counterpart; test_voice12b_parity.py holds its filters to max.py).
//!
//! Not ported: the field's queue (pump, the retry timer, onChange): check() here is synchronous and answers every sentence before it
//! returns, so it gives what the JS shows once its queue has drained. The JS's "checking" is the time inside the call; its "offline"
//! is an Err (the answers already in the cache stay, so the next call asks only the rest).
use crate::edits::{apply_suggestions, changes_too_much_with, describe, diff_edits, flag_suggestions_with, sentences_of, suggestions_owned, suggestions_with, voice_12b_edits_with, voice_12b_too_much_with, voice_12b_with, Part, Suggestion, HELD_REASON, MAYBE_REASON};
use crate::grammar::Grammar;
use crate::provenance::rule_of;
use crate::rules::RuleSet;
use crate::server::{Server, ServerError};
use crate::spell::{is_lower, words_of};
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};

const MAX_CACHED: usize = 4_000;
/// How many texts' text-stage results are kept (llm-engine.js MAX_STAGED).
const MAX_STAGED: usize = 20;
/// How many distinct text-stage errors are remembered as logged (past it the list starts over).
const MAX_LOGGED: usize = 50;
/// How much of a text goes to the grammar model as the message a sentence is in (llm-engine.js TEXT_MAX).
const TEXT_MAX: usize = 15_000;

/// check()'s answer: the suggestions at their places in the whole text, and whether part of the text went unchecked (a sentence too
/// long to check, one cut at the model's 80 pieces, or one the model wanted to change too much to suggest safely) — the status
/// "partial", so the interface never calls such a text good. `more`: the text is long and its later paragraphs haven't had the text stage
/// yet; the same call again reads on (what is read already costs nothing), so a caller repeats it until this is false.
///
/// `maybe`: what the engine is not sure of (grammar.rs `Reply::maybe`), type "maybe", on words no suggestion touches. Shown only when the writer asks,
/// and never accepted with the rest.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Checked {
    pub suggestions: Vec<Suggestion>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub maybe: Vec<Suggestion>,
    pub partial: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// One sentence's cached answer: its suggestions (positions in the sentence), and each unknown word it depended on with that word's
/// standing in the document when it was asked.
struct Answer {
    found: Vec<Suggestion>,
    maybe: Vec<Suggestion>,
    deps: Vec<(String, u8)>,
    caps: Option<bool>, // for a sentence with no capital of its own: the document's has_caps when it was asked
}

/// A word somewhere that isn't all lowercase.
fn has_caps(text: &str) -> bool {
    words_of(text).iter().any(|(w, _, _)| !is_lower(w))
}

pub struct Checker {
    grammar: Grammar,
    thorough: bool, // the large model makes the edits (Checker::thorough)
    cache: HashMap<String, Answer>,
    order: VecDeque<String>, // the cache's sentences, oldest first (the JS Map's insertion order)
    unknown: HashSet<String>, // the words the dictionary lacks, of every answer so far: the cards say so (edits.rs explain)
    unsure: HashSet<String>, // the JS's `unsafe`: sentences changed too much, or cut, so part of them isn't covered
    asked: usize,
    staged: HashMap<String, (String, bool, Vec<Suggestion>, bool)>, // the text stage's edits per whole text, with the merged text they were made from, whether MC8 was on and whether there is more to read
    staged_order: VecDeque<String>,                     // its texts, oldest first
    staged_runs: usize,
    logged: HashSet<String>, // the text-stage errors written to the log already, each once
    careful: HashMap<String, CarefulAnswer>, // the 12B's answer per sentence (check_careful), with its suggestions
    careful_order: VecDeque<String>,           // its sentences, oldest first
}

/// Whether `message` is new to `seen` (and now in it), for logging an error once.
pub fn first_time(seen: &mut HashSet<String>, message: &str) -> bool {
    if seen.len() >= MAX_LOGGED {
        seen.clear();
    }
    seen.insert(message.to_string())
}

/// The words a text uses more than once (lowercase), and whether it ever capitalizes each (spell.js's WORD).
fn repeated_words(text: &str) -> HashMap<String, bool> {
    let mut count: HashMap<String, (usize, bool)> = HashMap::new();
    for (w, _, _) in words_of(text) {
        let low = w.to_lowercase();
        let capitalized = w != low;
        let seen = count.entry(low).or_default();
        seen.0 += 1;
        seen.1 |= capitalized;
    }
    count.into_iter().filter(|(_, (n, _))| *n > 1).map(|(w, (_, caps))| (w, caps)).collect()
}

/// A word's standing in the document: 0 once, 1 repeated, 2 repeated and capitalized somewhere (what the spelling guard reads).
fn standing(repeats: &HashMap<String, bool>, w: &str) -> u8 {
    match repeats.get(w) {
        Some(true) => 2,
        Some(false) => 1,
        None => 0,
    }
}

/// A sentence's `doc`: the document's repeated words in it, in order, as (word, ever capitalized).
fn request(sentence: &str, repeats: &HashMap<String, bool>) -> Vec<(String, bool)> {
    let mut doc: Vec<(String, bool)> = Vec::new();
    for (w, _, _) in words_of(sentence) {
        let w = w.to_lowercase();
        if let Some(&caps) = repeats.get(&w) {
            if !doc.iter().any(|(d, _)| *d == w) {
                doc.push((w, caps));
            }
        }
    }
    doc
}

/// A text's sentences to check: from a line that is just "References" on is a reference list, never read. A reference list isn't
/// prose, and "fixing" someone's title or name would be wrong. (The JS's /^references$/i.)
fn checked_parts(text: &str, breaks: &[usize], references: bool) -> Vec<Part> {
    let mut all = sentences_of(text, breaks);
    if !references {
        return all;
    }
    if let Some(end) = all.iter().position(|p| p.text.eq_ignore_ascii_case("references")) {
        all.truncate(end);
    }
    all
}

/// What the text stage reads: `text` up to the "References" line `checked_parts` cuts at, so the stage doesn't edit a reference list
/// either (llm-engine.js's `body`). A prefix, so positions don't move.
fn stage_text<'a>(text: &'a str, breaks: &[usize], references: bool) -> &'a str {
    if !references {
        return text;
    }
    match sentences_of(text, breaks).iter().find(|p| p.text.eq_ignore_ascii_case("references")) {
        Some(p) => text.char_indices().nth(p.start).map_or(text, |(i, _)| &text[..i]),
        None => text,
    }
}

/// Rule toggles: a cache key. The sentence under the rules in force (their hash: 0 for the defaults) and whether a stop comes before it, where a rule
/// reads that: "capitals", and "final-stop" for a sentence that ends without a mark (grammar::no_new_end's test). So an answer made under other
/// overrides is never served, and a sentence that only moved after a stop is not asked again.
fn key_of(rules: &RuleSet, after_stop: bool, sentence: &str) -> String {
    static UNENDED: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| fancy_regex::Regex::new(r"[\p{L}\p{N}_][^\p{L}\p{N}_.?!,;:\x{2026}]*$").unwrap());
    let small = sentence.trim_start_matches(['"', '\'', '(']).starts_with(|c: char| c.is_ascii_lowercase());
    let reads = (rules.on("capitals") && small) || UNENDED.is_match(sentence).unwrap_or(false);
    format!("{:x}\u{1}{}\u{1}{sentence}", rules.hash(), u8::from(after_stop && reads))
}

/// Whether the text before character `start` ends in . ? or ! and a space: case_rules' `after_stop` (easy_merge STOP).
fn follows_stop(text: &str, start: usize) -> bool {
    static STOP: std::sync::LazyLock<fancy_regex::Regex> = std::sync::LazyLock::new(|| fancy_regex::Regex::new(r"[.!?]\s+$").unwrap());
    let before: String = text.chars().take(start).collect();
    STOP.is_match(&before).unwrap_or(false)
}

/// The text up to the "References" line, or all of it when the rule "references" is off (nothing is a reference list then).
fn joined(parts: &[Part]) -> String {
    parts.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")
}

impl Checker {
    pub fn new(grammar: Grammar) -> Checker {
        Checker { grammar, thorough: false, cache: HashMap::new(), order: VecDeque::new(), unknown: HashSet::new(), unsure: HashSet::new(), asked: 0, staged: HashMap::new(), staged_order: VecDeque::new(), staged_runs: 0, logged: HashSet::new(), careful: HashMap::new(), careful_order: VecDeque::new() }
    }

    /// A checker on the thorough model, read here: a missing or broken one is this error, not every check's, and the first
    /// check doesn't wait for it.
    pub fn thorough(mut grammar: Grammar) -> Result<Checker, String> {
        grammar.load_large()?;
        Ok(Checker { thorough: true, ..Checker::new(grammar) })
    }

    /// How many sentences have gone to the grammar model so far.
    pub fn asked(&self) -> usize {
        self.asked
    }

    /// How many times the text stage has run so far (a text it has run on, with the same sentence answers, doesn't run again).
    pub fn staged_runs(&self) -> usize {
        self.staged_runs
    }

    /// llm-engine.js withStage(): the text stage on the whole message `text`, its edits layered on the sentence suggestions `found`.
    /// The stage's result is cached by the whole text, with the merged text it was made from, so a changed sentence runs it again.
    /// Without spelling.json the stage has no dictionary and `found` is what there is. A model layer of the stage (the masked-LM, the gap detector) that fails (its model run) costs the
    /// stage only that layer: CAP1's edits still come, the result is cached like any other (so a text that fails isn't run again at every
    /// check), and the error is logged (stderr, as the app's other errors) once per distinct message.
    ///
    /// `mc8`: the gap detector is the last layer (Standard's stack only: consolidate.py stacks it on "std", so Thorough and the 12B run MLM + CAP1).
    /// It is part of what a cached result was made from. The flag: `Checked::more` (such a result is not final, so it runs again).
    fn with_stage(&mut self, text: &str, found: Vec<Suggestion>, mc8: bool, rules: &RuleSet) -> (Vec<Suggestion>, bool) {
        if self.grammar.spell().is_none() || text.trim().is_empty() {
            return (found, false);
        }
        self.grammar.set_ruleset(rules);
        let live: Vec<Suggestion> = found.iter().filter(|e| e.reason != HELD_REASON).cloned().collect();
        let merged = apply_suggestions(text, &live);
        // the stage's result is made under these rules, and under the writer's dialect when the spelling-dialect rule reads it
        let staged_key = format!("{}\u{1}{}", key_of(rules, false, text), if rules.on("spelling-dialect") { rules.memory().dialect() } else { "" });
        if !self.staged.get(&staged_key).is_some_and(|(m, with_mc8, _, more)| *m == merged && *with_mc8 == mc8 && !more) {
            self.staged_runs += 1;
            let (out, failed, owners) = self.grammar.text_stage_traced(text, &merged, mc8);
            if let Some(e) = failed.filter(|e| first_time(&mut self.logged, e)) {
                eprintln!("the text stage's model check failed: {e}");
            }
            // each stage edit carries the rule of the layer that made it (provenance.rs; the diff and the owners are of the same texts)
            let edits: Vec<Suggestion> = if out == merged { Vec::new() } else {
                diff_edits(&merged, &out, true).into_iter().map(|e| Suggestion { rule: Some(rule_of(&owners, e.start, e.end).to_string()), ..e }).collect()
            };
            self.staged_order.retain(|t| *t != staged_key); // re-inserted, so it counts as newest
            self.staged_order.push_back(staged_key.clone());
            self.staged.insert(staged_key.clone(), (merged.clone(), mc8, edits, self.grammar.stage_more()));
            if self.staged.len() > MAX_STAGED {
                if let Some(oldest) = self.staged_order.pop_front() {
                    self.staged.remove(&oldest);
                }
            }
        }
        match self.staged.get(&staged_key) {
            Some((_, _, edits, more)) if !edits.is_empty() => (stage_layer(&merged, found, edits, &self.unknown), *more),
            hit => (found, hit.is_some_and(|h| h.3)),
        }
    }

    /// A cached answer still holds while each unknown word it depended on keeps its standing, and, for a sentence with no capital
    /// of its own, while the document keeps having one or not.
    fn fresh(&self, key: &str, repeats: &HashMap<String, bool>, caps: bool) -> bool {
        self.cache.get(key).is_some_and(|a| a.deps.iter().all(|(w, s)| standing(repeats, w) == *s) && a.caps.is_none_or(|c| c == caps))
    }

    /// The sentence's suggestions, asked of the model first unless a fresh answer is cached.
    #[allow(clippy::too_many_arguments)] // the cache key and the checks it keys on, one caller
    fn found(&mut self, key: &str, sentence: &str, repeats: &HashMap<String, bool>, caps: bool, text: &str, after_stop: bool, rules: &RuleSet) -> Result<&[Suggestion], String> {
        if !self.fresh(key, repeats, caps) {
            self.answer(key, sentence, repeats, caps, text, after_stop, rules)?;
        }
        Ok(self.cache.get(key).map_or(&[][..], |a| &a.found))
    }

    /// One sentence's answer from the model, into the cache.
    /// `text`: the whole text the sentence is in, whose first TEXT_MAX characters are the model's message (the foreign check).
    #[allow(clippy::too_many_arguments)]
    fn answer(&mut self, key: &str, sentence: &str, repeats: &HashMap<String, bool>, caps: bool, text: &str, after_stop: bool, rules: &RuleSet) -> Result<(), String> {
        self.asked += 1;
        let message: String = text.chars().take(TEXT_MAX).collect();
        self.grammar.set_ruleset(rules);
        self.grammar.set_after_stop(after_stop);
        let reply = self.grammar.correct_in(sentence, self.thorough, &request(sentence, repeats), caps, &message)?;
        let sw = rules.sw();
        self.unknown.extend(reply.unknown.iter().cloned());
        let mut found: Vec<Suggestion> = suggestions_owned(sentence, &reply.content, &sw, &reply.owners).into_iter().map(|e| describe(sentence, e, &self.unknown)).collect();
        if let Some(flagged) = &reply.flagged {
            let flags = flag_suggestions_with(sentence, &found, flagged, &sw);
            found.extend(flags);
        }
        for e in &reply.optional {
            // the thorough mode's held edits: offered, never applied
            if !found.iter().any(|f| e.start < f.end && f.start < e.end) {
                let held = Suggestion { start: e.start, end: e.end, replacement: e.replacement.clone(), reason: HELD_REASON.into(), kind: Some("grammar".into()), rule: Some("dialect".into()) };
                found.push(held);
            }
        }
        found.sort_by_key(|e| e.start); // stable, as Array.prototype.sort
        let deps = reply.unknown.iter().map(|w| (w.clone(), standing(repeats, w))).collect();
        self.order.retain(|s| s != key); // re-inserted, so a refreshed answer counts as newest
        self.order.push_back(key.to_string());
        let maybe = reply.maybe.into_iter().map(|e| Suggestion { start: e.start, end: e.end, replacement: e.replacement, reason: MAYBE_REASON.into(), kind: Some("maybe".into()), rule: Some("easy-model".into()) }).collect();
        self.cache.insert(key.to_string(), Answer { found, maybe, deps, caps: (!has_caps(sentence)).then_some(caps) });
        if changes_too_much_with(sentence, &reply.content, &sw) || reply.cut {
            self.unsure.insert(key.to_string());
        } else {
            self.unsure.remove(key);
        }
        if self.cache.len() > MAX_CACHED {
            if let Some(oldest) = self.order.pop_front() {
                self.cache.remove(&oldest);
                self.unsure.remove(&oldest);
            }
        }
        Ok(())
    }

    /// llm-engine.js's check(), once its queue has drained: the suggestions for `text`, positioned in it (characters), and the
    /// partial status. `breaks`: character offsets where a rich editor starts a new block. Sentences from a line that is just
    /// "References" on are a reference list and are never read. An empty or whitespace-only text makes no model call.
    pub fn check(&mut self, text: &str, breaks: &[usize], rules: &RuleSet) -> Result<Checked, String> {
        let references = rules.on("references");
        let all = checked_parts(text, breaks, references);
        let text_all = joined(&all);
        let (repeats, caps) = (repeated_words(&text_all), has_caps(&text_all));
        let mut partial = all.iter().any(|p| p.too_long);
        let (mut out, mut maybe) = (Vec::new(), Vec::new());
        // ponytail: each sentence's suggestions are read right after its answer; past MAX_CACHED sentences in one text the JS would keep
        // re-asking the evicted ones, here the call still returns them all (and the next call asks again).
        for p in all.iter().filter(|p| !p.too_long) {
            let after_stop = follows_stop(text, p.start);
            let key = key_of(rules, after_stop, &p.text);
            let found = self.found(&key, &p.text, &repeats, caps, &text_all, after_stop, rules)?;
            let placed = |e: &Suggestion| Suggestion { start: e.start + p.start, end: e.end + p.start, ..e.clone() };
            out.extend(found.iter().map(placed));
            maybe.extend(self.cache.get(&key).into_iter().flat_map(|a| a.maybe.iter().map(placed)));
            partial |= self.unsure.contains(&key);
        }
        let mc8 = !self.thorough; // Thorough: MLM + CAP1 only, as consolidate.setup("thorough")
        let (found, more) = self.with_stage(stage_text(text, breaks, references), out, mc8, rules);
        // The writer's dictionary and dismissals, on the final list, after every layer (and outside every cache)
        maybe.retain(|m| !found.iter().any(|f| m.start <= f.end && f.start <= m.end));
        Ok(Checked { suggestions: rules.memory().filter(text, found), maybe: rules.memory().filter(text, maybe), partial, more })
    }

    /// The careful stage: check()'s sentences (the References cut, too-long ones skipped) asked of the 12B on `server`, as
    /// the 12B's filters (`voice_12b_edits`: the writer's spacing is never changed), described as check()'s are, at
    /// their places in the whole text. Each sentence's answer is cached apart from the tagger's (MAX_CACHED, oldest out).
    /// `should_stop` is asked before each request and each sentence's spelling merge (a stop there skips the merge and marks the answer `partial`). `partial`: a sentence too long, one the 12B changed too much to offer
    /// (`voice_12b_too_much`), or one answered with an HTTP error (not cached, so asked again next time). Other errors end the
    /// call. A first use waits for llama-server to load the 12B (tens of seconds), so give `server` a longer timeout than the
    /// rewriter's; an error leaves check()'s answers as they were.
    pub fn check_careful(&mut self, server: &Server, text: &str, breaks: &[usize], should_stop: &dyn Fn() -> bool, rules: &RuleSet) -> Result<Checked, ServerError> {
        // Python's 12b tier (consolidate.setup("12b")): each sentence's answer through the voice filters, then Standard's spelling layer
        // (everyday_layers.spelled), then the text stage on the whole message: MLM + CAP1, without MC8.
        let grammar = &mut self.grammar;
        let mut merge = |s: &str, voice: &str, doc: &[(String, bool)], caps: bool, message: &str, rules: &RuleSet| {
            grammar.set_ruleset(rules);
            grammar.set_after_stop(false);
            grammar.merge_careful(s, voice, doc, caps, message)
        };
        let checked = careful_check(&mut self.careful, &mut self.careful_order, server, text, breaks, should_stop, Some(&mut merge), rules)?;
        let (found, more) = self.with_stage(stage_text(text, breaks, rules.on("references")), checked.suggestions, false, rules);
        Ok(Checked { suggestions: rules.memory().filter(text, found), more, ..checked })
    }

    /// llm-engine.js's checkNow(): how many suggestions the whole of `text` gets (no References cut, too-long sentences skipped),
    /// the grammar check rewrite_with_model asks of a rewrite and of its original. Shares check()'s cache.
    pub fn count_errors(&mut self, text: &str, rules: &RuleSet) -> Result<usize, String> {
        let parts: Vec<Part> = sentences_of(text, &[]).into_iter().filter(|p| !p.too_long).collect();
        let text_all = joined(&parts);
        let (repeats, caps) = (repeated_words(&text_all), has_caps(&text_all));
        let mut edits = 0;
        for p in &parts {
            let after_stop = follows_stop(text, p.start);
            let key = key_of(rules, after_stop, &p.text);
            edits += self.found(&key, &p.text, &repeats, caps, &text_all, after_stop, rules)?.len();
        }
        Ok(edits)
    }
}

/// The careful stage on its own, without a grammar model: for a caller that only asks the 12B (the desktop app's
/// /nitpicky/careful). Its cache is its own, as Checker's is.
#[derive(Default)]
pub struct Careful {
    cache: HashMap<String, CarefulAnswer>,
    order: VecDeque<String>,
}

impl Careful {
    /// `Checker::check_careful` without the spelling layer (no grammar model here).
    pub fn check(&mut self, server: &Server, text: &str, breaks: &[usize], should_stop: &dyn Fn() -> bool, rules: &RuleSet) -> Result<Checked, ServerError> {
        let checked = careful_check(&mut self.cache, &mut self.order, server, text, breaks, should_stop, None, rules)?;
        Ok(Checked { suggestions: rules.memory().filter(text, checked.suggestions), ..checked })
    }

    /// `Checker::check_careful`'s sentence stage: `merge(sentence, the answer through the voice filters, doc, caps, message)` is the spelling layer on
    /// it (Grammar::merge_careful, which the caller owns); one that fails leaves that sentence's voice text, asked again at the next call.
    pub fn check_with(&mut self, server: &Server, text: &str, breaks: &[usize], should_stop: &dyn Fn() -> bool, merge: Merge, rules: &RuleSet) -> Result<Checked, ServerError> {
        let checked = careful_check(&mut self.cache, &mut self.order, server, text, breaks, should_stop, Some(merge), rules)?;
        Ok(Checked { suggestions: rules.memory().filter(text, checked.suggestions), ..checked })
    }
}

// Rule ids on the careful stage's suggestions: the 12B is the main model, so they are "grammar-model", the spelling layer's merge on
// them too (the merge hands back its text only: its owners are not carried across the careful thread).
/// One sentence's 12B answer (the model's line, kept: it is the expensive part) and what it became.
struct CarefulAnswer {
    answer: String, // the 12B's line, whatever the rules (its filters are applied per call)
    found: Vec<Suggestion>,
    /// What `found` was made for: the document's repeated words in the sentence and whether it has capitals (the spelling layer reads
    /// them); None with no spelling layer, or when it failed, so the next call merges again.
    context: Option<String>,
}

pub type Merge<'a> = &'a mut dyn FnMut(&str, &str, &[(String, bool)], bool, &str, &RuleSet) -> Result<String, String>;

/// `Checker::check_careful` over a cache of the 12B's answers (`order`: its sentences, oldest first). `merge`: the spelling layer.
#[allow(clippy::too_many_arguments)]
fn careful_check(cache: &mut HashMap<String, CarefulAnswer>, order: &mut VecDeque<String>, server: &Server, text: &str, breaks: &[usize], should_stop: &dyn Fn() -> bool, mut merge: Option<Merge>,
                 rules: &RuleSet) -> Result<Checked, ServerError> {
    let sw = rules.sw();
    let all = checked_parts(text, breaks, sw.references);
    let text_all = joined(&all);
    let (repeats, caps) = (repeated_words(&text_all), has_caps(&text_all));
    let message: String = text_all.chars().take(TEXT_MAX).collect();
    let mut partial = all.iter().any(|p| p.too_long);
    let (mut out, mut warned) = (Vec::new(), false);
    for p in all.iter().filter(|p| !p.too_long) {
        if !cache.contains_key(&p.text) {
            if should_stop() {
                return Err(ServerError::Cancelled);
            }
            let answer = match server.grammar(&p.text, &[]) {
                Ok(answer) => answer,
                // The whole model's failure ends the call: the router answers 500 "failed to load" and
                // respawns a load for every request; the gate answers 502 once llama-server is gone.
                Err(ServerError::Http(code, body)) if code == 502 || (code == 500 && body.contains("failed to load")) => {
                    return Err(ServerError::Http(code, body));
                }
                Err(ServerError::Http(..)) => {
                    partial = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            cache.insert(p.text.clone(), CarefulAnswer { answer, found: Vec::new(), context: None });
            order.push_back(p.text.clone());
            // ponytail: past MAX_CACHED sentences in one text an evicted one is asked again next call, as check()'s cache
            if cache.len() > MAX_CACHED {
                if let Some(oldest) = order.pop_front() {
                    cache.remove(&oldest);
                }
            }
        }
        let Some(a) = cache.get_mut(&p.text) else { continue };
        // the spelling layer, once per (sentence, document context); the 12B's answer is never asked again for it
        let doc = request(&p.text, &repeats);
        let context = merge.as_ref().map(|_| format!("{doc:?} {caps} {:x}", rules.hash())); // what `found` was made for, the rules included
        let too_much = voice_12b_too_much_with(&p.text, &a.answer, &sw);
        let no_words = HashSet::new(); // the 12B has no dictionary to ask: a misspelling's card keeps the plain sentence
        if context.is_none() || a.context != context {
            // a stop skips the merge (each can wait on the grammar thread): what is merged stays, the rest comes at the next call; the next
            // sentence the 12B hasn't answered ends the call as Cancelled
            if merge.is_some() && should_stop() {
                partial = true;
                continue;
            }
            let merged = merge.as_mut().and_then(|m| m(&p.text, &voice_12b_with(&p.text, &a.answer, &sw), &doc, caps, &message, rules).map_err(|e| if !std::mem::replace(&mut warned, true) { eprintln!("the 12B's spelling layer failed: {e}") }).ok());
            // a failed merge leaves this sentence voice-only (not cached): partial, so the extension asks again
            partial |= merge.is_some() && merged.is_none();
            (a.found, a.context) = match merged {
                Some(merged) => (suggestions_with(&p.text, &merged, &sw).into_iter().map(|e| describe(&p.text, e, &no_words)).collect(), context),
                None => (voice_12b_edits_with(&p.text, &a.answer, &sw).into_iter().map(|e| describe(&p.text, Suggestion { rule: Some("grammar-model".into()), ..e }, &no_words)).collect(), None),
            };
        }
        out.extend(a.found.iter().map(|e| Suggestion { start: e.start + p.start, end: e.end + p.start, ..e.clone() }));
        partial |= too_much;
    }
    Ok(Checked { suggestions: out, partial, ..Checked::default() })
}

/// llm-engine.js stageLayer(): the text stage's edits (positions in `merged`) on the sentence suggestions `found` (positions in the
/// original): a stage edit that touches a sentence suggestion joins it (one suggestion over the union, keeping the sentence stage's
/// reason); the rest are new suggestions. Held edits pass through.
fn stage_layer(merged: &str, found: Vec<Suggestion>, edits: &[Suggestion], unknown: &HashSet<String>) -> Vec<Suggestion> {
    let chars: Vec<char> = merged.chars().collect();
    let (mut out, live): (Vec<Suggestion>, Vec<Suggestion>) = found.into_iter().partition(|e| e.reason == HELD_REASON);
    let gain = |e: &Suggestion| e.replacement.chars().count() as isize - (e.end - e.start) as isize;
    let mut spans = Vec::new(); // each live suggestion with its place in the merged text
    let mut shift = 0isize;
    for e in live {
        let start = (e.start as isize + shift) as usize;
        shift += gain(&e);
        let end = start + e.replacement.chars().count();
        spans.push((e, start, end));
    }
    let (mut i, mut j, mut shift) = (0, 0, 0isize);
    while i < spans.len() || j < edits.len() {
        let from = spans.get(i).map_or(usize::MAX, |s| s.1).min(edits.get(j).map_or(usize::MAX, |e| e.start));
        let (mut to, mut mine, mut sent) = (from, Vec::new(), Vec::new());
        loop {
            if i < spans.len() && spans[i].1 <= to {
                to = to.max(spans[i].2);
                sent.push(&spans[i].0);
                i += 1;
            } else if j < edits.len() && edits[j].start <= to {
                to = to.max(edits[j].end);
                mine.push(&edits[j]);
                j += 1;
            } else {
                break;
            }
        }
        let change: isize = sent.iter().map(|e| gain(e)).sum();
        if mine.is_empty() {
            out.extend(sent.into_iter().cloned());
        } else {
            let part: String = chars[from..to].iter().collect();
            let inner: Vec<Suggestion> = mine.iter().map(|e| Suggestion { start: e.start - from, end: e.end - from, ..(*e).clone() }).collect();
            let (start, end) = ((from as isize - shift) as usize, (to as isize - shift - change) as usize);
            let replacement = apply_suggestions(&part, &inner);
            out.push(match sent.first() {
                Some(first) => Suggestion { start, end, replacement, ..(*first).clone() },
                None => Suggestion { start, end, ..describe(merged, Suggestion { start: from, end: to, replacement, reason: mine[0].reason.clone(), kind: None, rule: mine[0].rule.clone() }, unknown) },
            });
        }
        shift += change;
    }
    out.sort_by_key(|e| e.start); // stable, as Array.prototype.sort
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    #[test]
    fn an_error_is_logged_once() {
        let mut seen = HashSet::new();
        assert!(first_time(&mut seen, "the model failed"));
        assert!(!first_time(&mut seen, "the model failed"));
        assert!(first_time(&mut seen, "another error"));
        for i in 0..MAX_LOGGED {
            first_time(&mut seen, &format!("error {i}"));
        }
        assert!(seen.len() <= MAX_LOGGED, "the list is bounded");
    }

    #[test]
    fn the_text_stage_reads_only_what_comes_before_the_references() {
        assert_eq!(stage_text("Café open. I was here.\n\nReferences\nSmith. teh title.", &[], true), "Café open. I was here.\n\n");
        assert_eq!(stage_text("Café open.\n\nreferences\nSmith.", &[], true), "Café open.\n\n");
        for whole in ["No list here. References are good.", "A.\n\nReferences and more\nB."] {
            assert_eq!(stage_text(whole, &[], true), whole);
        }
    }

    #[test]
    fn document_words() {
        let repeats = repeated_words("We met Zorblatt. Then zorblatt left, and we left too.");
        let mut got: Vec<_> = repeats.iter().map(|(w, c)| (w.as_str(), *c)).collect();
        got.sort();
        assert_eq!(got, [("left", false), ("we", true), ("zorblatt", true)]);
        assert_eq!((standing(&repeats, "zorblatt"), standing(&repeats, "left"), standing(&repeats, "then")), (2, 1, 0));
        let doc = request("Zorblatt left and left, we said.", &repeats);
        assert_eq!(doc, [("zorblatt".to_string(), true), ("left".to_string(), false), ("we".to_string(), true)]);
        assert!(has_caps("ok then. We go") && has_caps("ok 漢字") && !has_caps("ok then, i go 3 times!"));
    }

    fn suggestion(start: usize, end: usize, replacement: &str, reason: &str) -> Suggestion {
        Suggestion { start, end, replacement: replacement.into(), reason: reason.into(), kind: Some("grammar".into()), rule: None }
    }

    /// llm-engine.js stageLayer() (test-text-stage.js has the same cases): the text stage's edits on the sentence suggestions.
    #[test]
    fn stage_edits_join_the_sentence_suggestions() {
        let layered = |text: &str, found: Vec<Suggestion>, staged: &str| {
            let merged = apply_suggestions(text, &found.iter().filter(|e| e.reason != HELD_REASON).cloned().collect::<Vec<_>>());
            stage_layer(&merged, found, &diff_edits(&merged, staged, true), &HashSet::new())
        };
        // separate places stay two suggestions, in text order, the new one described as a capitalization
        let got = layered("but she go home. I was tired.", vec![suggestion(8, 10, "goes", "S")], "But she goes home. I was tired.");
        let want = [("But", 0, 3, "A sentence starts with a capital letter."), ("goes", 8, 10, "S")];
        assert_eq!(got.iter().map(|e| (e.replacement.as_str(), e.start, e.end, e.reason.as_str())).collect::<Vec<_>>(), want);
        // a fix on the very word the capital goes on is one suggestion over the word, with the sentence stage's reason
        let got = layered("buut I go home.", vec![suggestion(0, 4, "but", "S")], "But I go home.");
        assert_eq!(got, [suggestion(0, 4, "But", "S")]);
        // earlier edits move the text stage's places back to the writer's text; held edits pass through, unapplied
        let held = suggestion(2, 3, "x", HELD_REASON);
        let got = layered("a  bb. but I go.", vec![held.clone(), suggestion(2, 3, "", "S")], "a bb. But I go.");
        assert_eq!(got.iter().map(|e| (e.start, e.end, e.replacement.as_str())).collect::<Vec<_>>(), [(2, 3, "x"), (2, 3, ""), (7, 10, "But")]);
        // nothing from the stage: the suggestions as they were
        let found = vec![suggestion(8, 10, "goes", "S")];
        assert_eq!(stage_layer("but she goes home.", found.clone(), &[], &HashSet::new()), found);
    }

    /// An edit to one sentence of three runs the text stage again on the whole message (not a stale answer),
    /// the same text and sentence answers never twice. Needs data/onnx/browser2-heads (not in git); skipped without it.
    #[test]
    fn the_text_stage_runs_again_when_a_sentence_changes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/onnx/browser2-heads");
        if !dir.join("model.int8-heads.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let tmp = std::env::temp_dir().join(format!("nitpicky-check-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                           ("verb-form-vocab.txt", "verb-form-vocab.txt"), ("spelling.json", "spelling.json")] {
            std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
        }
        let mut light = Grammar::load(&tmp, 1).unwrap(); // browser2-heads is the Light folder, which runs without CAP1: Standard's stage here
        light.set_cap1(true);
        let mut checker = Checker::new(light);
        let first = "but we went home. I was tired. it rained.";
        let got = checker.check(first, &[], &crate::rules::RuleSet::default()).unwrap().suggestions;
        let capital = |text: &str, got: &[Suggestion]| got.iter().any(|e| e.replacement == "But" && text[e.start..e.end] == *"but");
        assert!(capital(first, &got), "{got:?}");
        assert_eq!(checker.staged_runs(), 1);
        checker.check(first, &[], &crate::rules::RuleSet::default()).unwrap();
        assert_eq!(checker.staged_runs(), 1, "the same message: cached by its text");
        let edited = "but we went home. I was very tired. it rained.";
        let got = checker.check(edited, &[], &crate::rules::RuleSet::default()).unwrap().suggestions;
        assert_eq!(checker.staged_runs(), 2, "sentence 2 changed: the stage ran on the new message");
        assert!(capital(edited, &got), "{got:?}");
        let no_evidence = "but we went home. it was tired. it rained.";
        assert!(!checker.check(no_evidence, &[], &crate::rules::RuleSet::default()).unwrap().suggestions.iter().any(|e| e.replacement == "But"), "no capital I left: no CAP1");
        assert_eq!(checker.staged_runs(), 3);
        // The same text staged with and without MC8 (Standard vs Thorough / the 12B) is two results, not one
        checker.with_stage(first, Vec::new(), false, &crate::rules::RuleSet::default());
        let runs = checker.staged_runs();
        checker.with_stage(first, Vec::new(), false, &RuleSet::default());
        assert_eq!(checker.staged_runs(), runs, "MC8 off again: cached");
        checker.with_stage(first, Vec::new(), true, &RuleSet::default());
        assert_eq!(checker.staged_runs(), runs + 1, "MC8 on: the other flag is another result");
        checker.with_stage(first, Vec::new(), true, &crate::rules::RuleSet::default());
        assert_eq!(checker.staged_runs(), runs + 1);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The demo text (shared/fixtures/demo_text.json, asserted by the Python tests and the
    /// extension's) through `Checker::check` on Standard's folder (the desk tier): the ten fixes (the the, That;s, an language, misspellled,
    /// shoul dn't, an lifesaver, ned, too worry, abuot, faster that) and none of Harper's style changes. The run-on flags (quiet, never
    /// applied) are left out of what is applied. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn the_harper_demo_text_gives_the_fixture_on_the_desk_tier() {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let dir = root.join("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/demo_text.json")).unwrap();
        let (text, expected) = (fx["text"].as_str().unwrap(), fx["expected"].as_str().unwrap());
        let mut checker = Checker::new(Grammar::load(&dir, 2).unwrap());
        let got = checker.check(text, &[], &crate::rules::RuleSet::default()).unwrap();
        let applied: Vec<Suggestion> = got.suggestions.iter().filter(|e| e.reason != crate::edits::RUNON_REASON && e.reason != HELD_REASON).cloned().collect();
        assert_eq!(apply_suggestions(text, &applied), expected, "{:#?}", got.suggestions);
    }

    /// "Show unsure fixes": what the easy model would change outside its sure kinds is offered beside the suggestions, never among them, never on a
    /// word one of them touches, and the writer's dismissals and style hold for it. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn what_the_engine_is_not_sure_of_is_kept_apart() {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let dir = root.join("data/onnx/se2-heads");
        if !dir.join("easy.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let mut checker = Checker::new(Grammar::load(&dir, 2).unwrap());
        let plain = RuleSet::default();
        let text = "We are searching for a flat to live for the whole summer. She recieved it.";
        let got = checker.check(text, &[], &plain).unwrap();
        assert!(got.maybe.iter().any(|m| apply_suggestions(text, std::slice::from_ref(m)).contains("a flat to live in for")), "{got:?}");
        for m in &got.maybe {
            assert_eq!((m.kind.as_deref(), m.rule.as_deref(), m.reason.as_str()), (Some("maybe"), Some("easy-model"), MAYBE_REASON));
            assert!(!got.suggestions.iter().any(|s| m.start <= s.end && s.start <= m.end), "{got:?}");
        }
        assert!(got.suggestions.iter().any(|s| s.replacement == "received") && got.suggestions.iter().all(|s| s.kind.as_deref() != Some("maybe")));
        let m = &got.maybe[0];
        let hidden = plain.clone().with_memory(Memory::new([] as [&str; 0], [crate::memory::ignore_key(text, m.start, m.end, &m.replacement)], "us"));
        assert!(!checker.check(text, &[], &hidden).unwrap().maybe.contains(m), "a dismissed one stays away");
        // the writer's style is no mistake: no last full stop, no capitals
        assert_eq!(checker.check("It's just a helper", &[], &plain).unwrap().maybe, []);
        assert_eq!(checker.check("how much does it cost to join", &[], &plain).unwrap().maybe, []);
    }

    /// On the real layers (the desk tier): a dictionary word is not changed by the spelling layer ("misspellled") nor the text stage
    /// (CAP1's capital on "but"), a dismissed key hides its suggestion, and the same checker gives them back once the memory is empty again: the
    /// answers it cached were never filtered, so none is stale. Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn the_writers_memory_filters_every_layer_and_leaves_no_stale_answer() {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let dir = root.join("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let text = "but we went home. I was tired and it was a misspellled day.";
        let mut checker = Checker::new(Grammar::load(&dir, 2).unwrap());
        let plain = RuleSet::default();
        let replaced = |text: &str, got: &Checked, word: &str| got.suggestions.iter().any(|e| text.chars().skip(e.start).take(e.end - e.start).collect::<String>().eq_ignore_ascii_case(word));
        let got = checker.check(text, &[], &plain).unwrap();
        assert!(replaced(text, &got, "but") && replaced(text, &got, "misspellled"), "{:?}", got.suggestions);
        let asked = checker.asked();
        for (word, other) in [("but", "misspellled"), ("misspellled", "but")] {
            let rules = RuleSet::default().with_memory(Memory::new([word], [] as [&str; 0], "us"));
            let got = checker.check(text, &[], &rules).unwrap();
            assert!(!replaced(text, &got, word) && replaced(text, &got, other), "{word} in the dictionary: {:?}", got.suggestions);
        }
        // a dismissal: the key of the first suggestion, then nothing of it
        let first = checker.check(text, &[], &plain).unwrap().suggestions.into_iter().find(|e| e.replacement == "misspelled").unwrap();
        let key = crate::memory::ignore_key(text, first.start, first.end, &first.replacement);
        let hidden = RuleSet::default().with_memory(Memory::new([] as [&str; 0], [key], "us"));
        assert!(!replaced(text, &checker.check(text, &[], &hidden).unwrap(), "misspellled"));
        let changed = text.replace("a misspellled", "the misspellled");
        assert!(replaced(&changed, &checker.check(&changed, &[], &hidden).unwrap(), "misspellled"), "the words around it changed: shown again");
        // no stale answer: with the memory empty again the same checker gives everything back, without asking the model again
        let again = checker.check(text, &[], &plain).unwrap();
        assert!(replaced(text, &again, "but") && replaced(text, &again, "misspellled"));
        assert_eq!(checker.asked(), asked + 1, "only the edited text's new sentence went to the model: a memory change asks nothing");
    }

    /// The spelling-dialect rule through the whole checker (the text stage's last step, with the dialect from the rules' memory). On as
    /// shipped; a US writer gets colour -> color, a UK writer color -> colour, a UK writer's colour is left, and switched off nothing changes.
    /// Needs data/onnx/se2-heads (not in git); skipped without it.
    #[test]
    fn the_spelling_dialect_rule_changes_the_other_dialects_spellings_only_when_it_is_on() {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let dir = root.join("data/onnx/se2-heads");
        if !dir.join("gap.f16.onnx").exists() {
            eprintln!("SKIP: {} missing", dir.display());
            return;
        }
        let mut checker = Checker::new(Grammar::load(&dir, 2).unwrap());
        let mut seen = |text: &str, rules: &RuleSet| -> Vec<(String, String)> {
            let got = checker.check(text, &[], rules).unwrap();
            got.suggestions.iter().map(|e| (text.chars().skip(e.start).take(e.end - e.start).collect(), e.replacement.clone())).collect()
        };
        let on = |d: &str| RuleSet::new([("spelling-dialect", true)]).with_memory(Memory::new([] as [&str; 0], [] as [&str; 0], d));
        let (uk_text, us_text) = ("I like the colour of the sky.", "I like the color of the sky.");
        assert_eq!(seen(uk_text, &RuleSet::default()), vec![("colour".to_string(), "color".to_string())], "on as shipped, and the default dialect is US");
        assert!(seen(uk_text, &RuleSet::new([("spelling-dialect", false)])).is_empty(), "switched off: nothing");
        assert_eq!(seen(uk_text, &on("us")), vec![("colour".to_string(), "color".to_string())]);
        assert_eq!(seen(us_text, &on("uk")), vec![("color".to_string(), "colour".to_string())]);
        let (a, b) = (seen(uk_text, &on("uk")), seen(us_text, &on("us")));
        assert!(a.is_empty() && b.is_empty(), "a writer's own spelling is left: {a:?} {b:?}");
        let dictionary = RuleSet::new([("spelling-dialect", true)]).with_memory(Memory::new(["colour"], [] as [&str; 0], "us"));
        assert!(seen(uk_text, &dictionary).is_empty(), "a word in the dictionary is never changed");
    }

    /// The same demo text through Light's folders (data/onnx/browser2-heads, and data/onnx/light2 when it exists; int8 graphs, no
    /// masked-LM, so no CAP1): the fixture's `expected`, with the two fixes (the the, faster that) in it while their rules are on. Light's model
    /// never proposes them, so they come from `dup` and `than`; skipped for a folder that is not there.
    #[test]
    fn the_harper_demo_text_gives_the_fixture_on_the_light_folders() {
        let root = std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), std::path::PathBuf::from);
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/demo_text.json")).unwrap();
        let (text, mut expected) = (fx["text"].as_str().unwrap(), fx["expected"].as_str().unwrap().to_string());
        let rules = crate::rules_new::Rules::default();
        if !rules.dup {
            expected = expected.replace("where the standard", "where the the standard");
        }
        if !rules.than {
            expected = expected.replace("faster than Grammarly", "faster that Grammarly");
        }
        for name in ["browser2-heads", "light2"] {
            let dir = root.join("data/onnx").join(name);
            if !dir.join("model.int8-heads.onnx").exists() {
                eprintln!("SKIP: {} missing", dir.display());
                continue;
            }
            let tmp = std::env::temp_dir().join(format!("nitpicky-check-light-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).unwrap();
            for (to, from) in [("model.onnx", "model.int8-heads.onnx"), ("easy.onnx", "easy.int8.onnx"), ("config.json", "config.json"), ("tokenizer.json", "tokenizer.json"),
                               ("verb-form-vocab.txt", "verb-form-vocab.txt"), ("spelling.json", "spelling.json"), ("head-soundalike.json", "head-soundalike.json"),
                               ("head-possessive.json", "head-possessive.json"), ("head-punct.json", "head-punct.json")] {
                if dir.join(from).exists() {
                    std::fs::hard_link(dir.join(from), tmp.join(to)).or_else(|_| std::fs::copy(dir.join(from), tmp.join(to)).map(|_| ())).unwrap();
                }
            }
            let grammar = Grammar::load(&tmp, 2).unwrap();
            let got = Checker::new(grammar).check(text, &[], &crate::rules::RuleSet::default()).unwrap();
            let applied: Vec<Suggestion> = got.suggestions.iter().filter(|e| e.reason != crate::edits::RUNON_REASON && e.reason != HELD_REASON).cloned().collect();
            assert_eq!(apply_suggestions(text, &applied), expected, "{name}: {:#?}", got.suggestions);
            let _ = std::fs::remove_dir_all(&tmp);
        }
    }

    /// A careful merge asks `should_stop` before each sentence's spelling layer, as the 12B's own asks do: a stop
    /// ends the merge there, with what was merged so far, marked partial (the later sentences are merged at the next call).
    #[test]
    fn a_stop_ends_a_long_careful_merge_early_and_marks_it_partial() {
        let sentences = ["One is here.", "Two is here.", "Three is here.", "Four is here.", "Five is here."];
        let text = sentences.join(" ");
        let (mut cache, mut order) = (HashMap::new(), VecDeque::new());
        for s in sentences {
            cache.insert(s.to_string(), CarefulAnswer { answer: s.to_string(), found: Vec::new(), context: None });
            order.push_back(s.to_string());
        }
        let server = Server::new("http://127.0.0.1:9", std::time::Duration::from_secs(1)); // never asked: every sentence's answer is cached
        let merges = std::cell::Cell::new(0);
        let mut merge = |s: &str, _: &str, _: &[(String, bool)], _: bool, _: &str, _: &RuleSet| -> Result<String, String> {
            merges.set(merges.get() + 1);
            Ok(s.replace(" is ", " is, ")) // a punctuation edit: a tense-only one ("is" to "was") is held back by the meaning guard
        };
        let stop = || merges.get() >= 2;
        let got = careful_check(&mut cache, &mut order, &server, &text, &[], &stop, Some(&mut merge), &crate::rules::RuleSet::default()).unwrap();
        assert_eq!(merges.get(), 2, "no merge after the stop");
        assert!(got.partial, "ended early: partial");
        assert_eq!(got.suggestions.len(), 2, "the two merged sentences' suggestions are there: {:?}", got.suggestions);
        // without a stop every sentence merges, and the first two are not merged again
        let all = careful_check(&mut cache, &mut order, &server, &text, &[], &|| false, Some(&mut merge), &crate::rules::RuleSet::default()).unwrap();
        assert_eq!(merges.get(), 5, "the first two stay merged");
        assert!(!all.partial);
        assert_eq!(all.suggestions.len(), 5);
    }

    /// The 12B's route (`Careful`) filters its final list too, with the request's dictionary and dismissals, and its cached answers
    /// are unfiltered, so a memory change in either direction is seen at once.
    #[test]
    fn the_careful_route_filters_its_final_list_and_keeps_no_stale_answer() {
        let text = "I has a cat. We was here.";
        let mut careful = Careful::default();
        for (s, a) in [("I has a cat.", "I have a cat."), ("We was here.", "We were here.")] {
            careful.cache.insert(s.to_string(), CarefulAnswer { answer: a.to_string(), found: Vec::new(), context: None });
            careful.order.push_back(s.to_string());
        }
        let server = Server::new("http://127.0.0.1:9", std::time::Duration::from_secs(1)); // never asked
        let mut merge = |_: &str, voice: &str, _: &[(String, bool)], _: bool, _: &str, _: &RuleSet| -> Result<String, String> { Ok(voice.to_string()) };
        let mut run = |rules: &RuleSet| careful.check_with(&server, text, &[], &|| false, &mut merge, rules).unwrap().suggestions;
        let replacements = |got: &[Suggestion]| got.iter().map(|e| e.replacement.clone()).collect::<Vec<_>>();
        let plain = run(&RuleSet::default());
        assert_eq!(plain.len(), 2, "{plain:?}");
        let has = RuleSet::default().with_memory(Memory::new(["has"], [] as [&str; 0], "us"));
        assert_eq!(replacements(&run(&has)), ["were"], "a dictionary word is not changed");
        let first = plain.iter().find(|e| e.replacement == "were").unwrap();
        let key = crate::memory::ignore_key(text, first.start, first.end, &first.replacement);
        let dismissed = RuleSet::default().with_memory(Memory::new([] as [&str; 0], [key], "us"));
        assert_eq!(replacements(&run(&dismissed)), ["have"], "a dismissed key stays hidden");
        assert_eq!(run(&RuleSet::default()), plain, "with an empty memory again: both are back");
    }
}
