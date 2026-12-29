//! How the rewriter decodes, ported from extension/public/writing-tools.js (which ports nitpicky_eval/rv.py): the "Change:"
//! prompt, the Antislop banlist client, best of 4 by MBR and FORCE's "Rewrite more". nitpicky_model/test_rewrite_parity.py
//! holds chrF, the MBR choice, the banlist's violations and the prompt to Python (and to the JS), and the unit tests here mirror
//! extension/tests/engine/test-rewrite-decode.js case for case.
//!
//! Everything speaks to llama-server through `Llama::post(route, body)`, so the tests can stand in a fake without a socket.
use crate::edits::{distance, words};
use crate::rewrite::{added, counts, ADDED_PUNCT, AI_PATTERNS, STYLE_WORDS};
use crate::edits::{matches, TELLS};
use crate::server::{Server, ServerError};
use serde_json::{json, Value};
use fancy_regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// A llama-server: `post("/completion" | "/tokenize" | "/detokenize", body)` -> the reply's JSON.
pub trait Llama: Sync {
    fn post(&self, route: &str, body: Value) -> Result<Value, ServerError>;
}

/// The rewriter model on a `Server` (the model's name goes into every request, as a router needs it).
pub struct Bound<'a> {
    pub server: &'a Server,
    pub model: String,
    /// Told how many bytes of an answer just came; false stops it.
    pub wrote: &'a (dyn Fn(usize) -> bool + Sync),
}

impl Llama for Bound<'_> {
    fn post(&self, route: &str, body: Value) -> Result<Value, ServerError> {
        self.server.post(route, body, &self.model, self.wrote)
    }
}

/// `inner`, but a request is refused (Cancelled) once `stop` says so: nothing starts after a closed card.
struct Guard<'a> {
    inner: &'a dyn Llama,
    stop: &'a (dyn Fn() -> bool + Sync),
}

impl Llama for Guard<'_> {
    fn post(&self, route: &str, body: Value) -> Result<Value, ServerError> {
        if (self.stop)() {
            return Err(ServerError::Cancelled);
        }
        self.inner.post(route, body)
    }
}

/// The default system's modes: `Retry` = the banlist's greedy try, then one plain sample (seed 14) kept only if it passes;
/// `Best4` = the greedy try and seeds 14, 15, 16 at once, the MBR pick among those that pass; `Force` = "Rewrite more".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Retry,
    Best4,
    Force,
}

/// What a rewrite uses unless a mode is asked for.
pub const DEFAULT_MODE: Mode = Mode::Retry;

const GREEDY: &str = r#"{"temperature":0,"top_k":1,"repeat_penalty":1.0}"#;
const FORCE_SEEDS: [u64; 6] = [14, 15, 16, 17, 18, 19];
const BEST_SEEDS: [u64; 3] = [14, 15, 16];
/// FORCE: a forced rewrite changes at least this share of the words.
pub const MIN_FORCED_CHANGE: f64 = 0.15;

fn greedy() -> Value {
    serde_json::from_str(GREEDY).unwrap_or_default()
}

fn retry_sample(seed: u64) -> Value {
    json!({"temperature": 0.7, "top_p": 0.8, "top_k": 20, "seed": seed})
}

fn force_sample(seed: u64) -> Value {
    json!({"temperature": 0.9, "top_p": 0.95, "top_k": 40, "seed": seed})
}

/// training/run_state.py's prompt for the rewriter: the "Change:" line first, when the model has one (`amount` not empty).
pub fn prompt(text: &str, amount: &str) -> String {
    let line = if amount.is_empty() { String::new() } else { format!("Change: {amount}\n") };
    format!("{line}Rewrite this text so it reads more clearly, in the writer's own voice: {text}\nRewritten:")
}

/// The "Change:" line's place for a person's own model (`traits`): no line, the ask goes through the model's own chat format (`prompt_for`).
pub const OWN: &str = "own";
/// What an own rewriter is asked, before the text (writing-tools.js has the same).
pub const OWN_REWRITE: &str = "Rewrite this text so it reads more clearly. Keep the writer's voice, facts, names and numbers. Reply with the rewrite only.\n\n";

/// `ask` in the loaded model's own chat format (llama-server's /apply-template, through `post`), without its thinking. None: the file has no format,
/// or the server can't say.
pub fn chat_prompt(ask: &str, post: impl FnOnce(Value) -> Result<Value, ServerError>) -> Result<Option<String>, ServerError> {
    match post(json!({"messages": [{"role": "user", "content": ask}], "chat_template_kwargs": {"enable_thinking": false}})) {
        Ok(reply) => Ok(reply["prompt"].as_str().filter(|p| !p.is_empty()).map(String::from)),
        Err(e @ (ServerError::Cancelled | ServerError::Missing(_))) => Err(e),
        Err(_) => Ok(None),
    }
}

/// `prompt`, or for an own model the ask in its chat format (the plain prompt when it has none).
pub fn prompt_for(llama: &dyn Llama, text: &str, amount: &str) -> Result<String, ServerError> {
    if amount != OWN {
        return Ok(prompt(text, amount));
    }
    Ok(chat_prompt(&format!("{OWN_REWRITE}{text}"), |body| llama.post("/apply-template", body))?.unwrap_or_else(|| prompt(text, "")))
}

/// An own model's answer without what a chatty one wraps around it: "Sure! Here is the corrected sentence:", quotes or bold the text doesn't have.
/// Empty when it is thinking out loud (writing-tools.js `ownAnswer`).
pub fn own_answer(src: &str, answer: &str) -> String {
    static LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:(?:sure|certainly|of course|okay|ok|absolutely)\b[^:\n]{0,80}|here(?:['’]s| is| are)\b[^:\n]{0,80}):\s*").expect("a fixed pattern"));
    if answer.contains("<think") {
        return String::new();
    }
    let (src, mut out) = (src.trim(), answer.trim());
    if !LEAD.is_match(src).unwrap_or(false) {
        out = LEAD.find(out).ok().flatten().map_or(out, |m| out[m.end()..].trim());
    }
    for (open, close) in [("**", "**"), ("\"", "\""), ("\u{201c}", "\u{201d}")] {
        if out.len() > open.len() + close.len() && out.starts_with(open) && out.ends_with(close) && !src.starts_with(open) {
            out = out[open.len()..out.len() - close.len()].trim();
        }
    }
    out.to_string()
}

/// The most tokens an answer may take: the longer of 64 and the text's characters.
pub fn max_tokens(text: &str) -> usize {
    text.chars().count().max(64)
}

/// Which "Change:" line a rewriter takes, from its model id; only our 2B and 4B were trained
/// with one, so only they can "Rewrite more".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Traits {
    pub amount: &'static str,
    pub can_force: bool,
}

pub fn traits(model_id: &str) -> Traits {
    let id = model_id.to_ascii_lowercase();
    if id.contains("nitpicky-rewriter-own") {
        return Traits { amount: OWN, can_force: false };
    }
    if id.contains("nitpicky-rewriter-2b") || id.contains("nitpicky-rewriter-4b-rs4d") {
        Traits { amount: "mid", can_force: true }
    } else {
        Traits { amount: "", can_force: false }
    }
}

/// rv.ai_tone: any AI tone the rewrite adds beyond the writer's: tell words, sentence habits, hedges, semicolons and colons.
pub fn ai_tone_added(src: &str, out: &str) -> bool {
    let (lower_src, lower_out) = (src.to_ascii_lowercase(), out.to_ascii_lowercase());
    !added(&counts(&TELLS, src, true), &counts(&TELLS, out, true)).is_empty()
        || matches(&AI_PATTERNS, &lower_out).count() > matches(&AI_PATTERNS, &lower_src).count()
        || !added(&counts(&STYLE_WORDS, src, true), &counts(&STYLE_WORDS, out, true)).is_empty()
        || !added(&counts(&ADDED_PUNCT, src, false), &counts(&ADDED_PUNCT, out, false)).is_empty()
}

fn take_chars(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

/// rv.first_violation: (start, end) in characters of the first piece of added AI tone: the earliest end at which the text so far
/// already fails `ai_tone_added`, and the start of the word, phrase or mark that ends there. Counts only rise as the prefix grows,
/// so it bisects.
pub fn first_violation(src: &str, out: &str) -> Option<(usize, usize)> {
    if !ai_tone_added(src, out) {
        return None;
    }
    let (mut lo, mut hi) = (1, out.chars().count());
    while lo < hi {
        let mid = (lo + hi) / 2;
        if !ai_tone_added(src, take_chars(out, mid)) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let (end, mut start) = (lo, lo - 1);
    let prefix = take_chars(out, end);
    let lower = prefix.to_ascii_lowercase(); // the patterns that run on lowercase text, same byte positions
    let chars_before = |byte: usize| prefix[..byte].chars().count();
    for (re, text) in [(&*TELLS, prefix), (&*STYLE_WORDS, prefix), (&*AI_PATTERNS, lower.as_str()), (&*ADDED_PUNCT, prefix)] {
        for m in re.find_iter(text).map_while(Result::ok) {
            if m.end() == text.len() {
                start = start.min(chars_before(m.start()));
            }
        }
    }
    Some((start, end))
}

fn tokens_of(v: &Value) -> Option<Vec<i64>> {
    v["tokens"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect())
}

fn merge(sample: &Value, extra: Value) -> Value {
    let mut body = sample.clone();
    if let (Some(b), Value::Object(e)) = (body.as_object_mut(), extra) {
        b.extend(e);
    }
    body
}

/// rv.ask_banned, Antislop-style: decode, and when the answer adds AI tone, back up to the token that began it, forbid that token
/// at that one position (a one-token step with logit_bias false), then decode on freely, up to `max_backtracks` times. A server that
/// can't tokenize (an old gate, another build) just decodes plainly. `sample`: FORCE's sampler instead of greedy.
/// Returns the answer and how often it backed up.
pub fn ask_banned(llama: &dyn Llama, text: &str, amount: &str, sample: Option<&Value>, max_backtracks: usize) -> Result<(String, usize), ServerError> {
    let (prompt, budget) = (prompt_for(llama, text, amount)?, max_tokens(text));
    let samp = merge(sample.unwrap_or(&greedy()), json!({"stop": ["\n"]}));
    // ours (Qwen) has no start mark; another model's may, and a prompt sent as tokens gets none by itself
    let as_tokens = |content: String| if amount == OWN { json!({"content": content, "add_special": true}) } else { json!({"content": content}) };
    let tidy = |out: &str| if amount == OWN { own_answer(text, out) } else { out.trim().to_string() };
    let prompt_tokens = match llama.post("/tokenize", as_tokens(prompt.clone())) {
        Ok(v) => tokens_of(&v),
        Err(e @ (ServerError::Cancelled | ServerError::Missing(_))) => return Err(e),
        Err(_) => None,
    };
    let Some(prompt_tokens) = prompt_tokens else {
        let reply = llama.post("/completion", merge(&samp, json!({"prompt": prompt, "n_predict": budget})))?;
        return Ok((tidy(reply["content"].as_str().unwrap_or_default()), 0));
    };
    let mut bans: HashMap<usize, Vec<i64>> = HashMap::new(); // position after the prompt -> tokens forbidden there
    let (mut prefix, mut backtracks, mut out): (Vec<i64>, usize, Option<String>) = (Vec::new(), 0, None);
    let with_prompt = |prefix: &[i64]| -> Vec<i64> { prompt_tokens.iter().chain(prefix).copied().collect() };
    loop {
        let step = (|| -> Result<bool, ServerError> {
            if let Some(banned) = bans.get(&prefix.len()).filter(|b| !b.is_empty()) {
                let bias: Vec<Value> = banned.iter().map(|t| json!([t, false])).collect();
                let reply = llama.post("/completion", merge(&samp, json!({"return_tokens": true, "prompt": with_prompt(&prefix), "n_predict": 1, "logit_bias": bias})))?;
                match tokens_of(&reply).filter(|t| !t.is_empty()) {
                    Some(t) => prefix.extend(t),
                    None => return Ok(false),
                }
            }
            let reply = llama.post("/completion", merge(&samp, json!({"return_tokens": true, "prompt": with_prompt(&prefix), "n_predict": budget.saturating_sub(prefix.len()).max(1)})))?;
            let tokens: Vec<i64> = prefix.iter().copied().chain(tokens_of(&reply).unwrap_or_default()).collect();
            // the text from the reply's content, not by detokenizing every token: that would spell out the end-of-turn token
            let head = if prefix.is_empty() { String::new() } else { llama.post("/detokenize", json!({"tokens": prefix}))?["content"].as_str().unwrap_or_default().to_string() };
            let text_out = format!("{head}{}", reply["content"].as_str().unwrap_or_default());
            let hit = first_violation(text, text_out.trim());
            out = Some(text_out.clone());
            let Some(hit) = hit.filter(|_| backtracks < max_backtracks) else { return Ok(false) };
            let lead = text_out.chars().count() - text_out.trim_start().chars().count();
            let keep = take_chars(&text_out, hit.0 + lead).trim_end().to_string(); // the text before the offending word
            let mine = tokens_of(&llama.post("/tokenize", as_tokens(format!("{prompt}{keep}")))?).unwrap_or_default();
            let full = with_prompt(&tokens);
            let k = full.iter().zip(&mine).take_while(|(a, b)| a == b).count();
            if k < prompt_tokens.len() || k >= full.len() {
                return Ok(false); // the offending text can't be isolated as a token after the prompt
            }
            let pos = k - prompt_tokens.len();
            bans.entry(pos).or_default().push(tokens[pos]);
            prefix = tokens[..pos].to_vec();
            backtracks += 1;
            Ok(true)
        })();
        match step {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) if out.is_none() || e == ServerError::Cancelled => return Err(e), // a later step failing leaves the answer so far
            Err(_) => break,
        }
    }
    Ok((tidy(&out.unwrap_or_default()), backtracks))
}

/// chrF (Popovic 2015): character n-gram F-beta, n = 1..6, spaces removed (rv.chrf).
pub fn chrf(hyp: &str, reference: &str) -> f64 {
    let (n, beta) = (6, 2.0_f64);
    let h: Vec<char> = hyp.chars().filter(|c| *c != ' ').collect();
    let r: Vec<char> = reference.chars().filter(|c| *c != ' ').collect();
    let grams = |a: &[char], k: usize| -> HashMap<String, usize> {
        let mut found = HashMap::new();
        for w in a.windows(k) {
            *found.entry(w.iter().collect::<String>()).or_insert(0) += 1;
        }
        found
    };
    let (mut prec, mut rec) = (Vec::new(), Vec::new());
    for k in 1..=n {
        let (hc, rc) = (grams(&h, k), grams(&r, k));
        if hc.is_empty() || rc.is_empty() {
            continue;
        }
        let hit: usize = hc.iter().map(|(g, c)| (*c).min(rc.get(g).copied().unwrap_or(0))).sum();
        prec.push(hit as f64 / hc.values().sum::<usize>() as f64);
        rec.push(hit as f64 / rc.values().sum::<usize>() as f64);
    }
    if prec.is_empty() {
        return 0.0;
    }
    let (p, q) = (prec.iter().sum::<f64>() / prec.len() as f64, rec.iter().sum::<f64>() / rec.len() as f64);
    if p + q > 0.0 {
        (1.0 + beta * beta) * p * q / (beta * beta * p + q)
    } else {
        0.0
    }
}

/// rv.mbr_pick: among the candidates that pass (`oks[i]`), the one most like the others and the source (chrF consensus).
/// None pass: the first candidate (the greedy try), as the one-retry product does. Those with no slip flag go first; all flagged, all compete.
pub fn mbr_pick(src: &str, cands: &[String], oks: &[bool]) -> String {
    let passing: Vec<&String> = cands.iter().zip(oks).filter(|(_, ok)| **ok).map(|(c, _)| c).collect();
    let clean: Vec<&String> = passing.iter().copied().filter(|c| crate::slip::flags(src, c).is_empty()).collect();
    let ok = if clean.is_empty() { passing } else { clean };
    match ok.len() {
        0 => cands.first().cloned().unwrap_or_default(),
        1 => ok[0].clone(),
        n => {
            let score = |i: usize| -> f64 {
                let others: f64 = ok.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| chrf(ok[i], o)).sum();
                others / (n - 1) as f64 + chrf(ok[i], src)
            };
            let (mut best, mut best_score) = (0, f64::NEG_INFINITY);
            for i in 0..n {
                let s = score(i);
                if s > best_score {
                    (best, best_score) = (i, s);
                }
            }
            ok[best].clone()
        }
    }
}

/// The share of `src`'s words a rewrite changes (rv.changed).
pub fn changed_share(src: &str, out: &str) -> f64 {
    distance(&words(src), &words(out)) as f64 / words(src).len().max(1) as f64
}

/// One passage's answer in `Retry` or `Best4`: (the answer to show, requests made). `passes` is the gate: the checks plus the grammar count.
pub fn decode_passage(llama: &dyn Llama, chunk: &str, amount: &str, mode: Mode, passes: &mut dyn FnMut(&str) -> bool) -> Result<(String, usize), ServerError> {
    let sampled = |seed: u64| -> Result<String, ServerError> {
        let body = merge(&retry_sample(seed), json!({"prompt": prompt_for(llama, chunk, amount)?, "n_predict": max_tokens(chunk), "stop": ["\n"]}));
        let reply = llama.post("/completion", body)?;
        let out = reply["content"].as_str().unwrap_or_default();
        Ok(if amount == OWN { own_answer(chunk, out) } else { out.trim().to_string() })
    };
    let first = || ask_banned(llama, chunk, amount, None, 4).map(|(out, _)| out);
    if mode == Mode::Best4 {
        let results: Vec<Result<String, ServerError>> = std::thread::scope(|s| {
            let jobs: Vec<_> = std::iter::once(None).chain(BEST_SEEDS.iter().map(|x| Some(*x))).map(|seed| s.spawn(move || if let Some(seed) = seed { sampled(seed) } else { first() })).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(ServerError::Bad("a decoding thread panicked".into())))).collect()
        });
        let tries = results.len();
        if results.iter().any(|r| matches!(r, Err(ServerError::Cancelled))) {
            return Err(ServerError::Cancelled);
        }
        let mut outs = Vec::new();
        let mut first_error = None;
        for r in results {
            match r {
                Ok(o) => outs.push(o), // a request that failed just doesn't compete
                Err(e) => first_error = first_error.or(Some(e)),
            }
        }
        if outs.is_empty() {
            return Err(first_error.unwrap_or(ServerError::Missing("rewriter")));
        }
        let oks: Vec<bool> = outs.iter().map(|o| passes(o)).collect();
        return Ok((mbr_pick(chunk, &outs, &oks), tries));
    }
    let mut out = first()?;
    let mut tries = 1;
    if !passes(&out) {
        let again = sampled(BEST_SEEDS[0])?;
        tries += 1;
        if passes(&again) {
            out = again; // as rewrite_chosen, with the grammar check
        }
    }
    Ok((out, tries))
}

/// FORCE: `Change: high`, sampled with the banlist, seeds 14..19 in order; the first that passes and changes >= 15% of the words.
/// (None when none did, requests made.) Needs a rewriter with a Change line (`amount` not empty).
pub fn force_passage(llama: &dyn Llama, chunk: &str, amount: &str, passes: &mut dyn FnMut(&str) -> bool) -> Result<(Option<String>, usize), ServerError> {
    if amount.is_empty() || amount == OWN {
        return Err(ServerError::Bad("Rewrite more needs a rewriter trained with a Change line".into()));
    }
    let mut tries = 0;
    for seed in FORCE_SEEDS {
        let (out, _) = ask_banned(llama, chunk, "high", Some(&force_sample(seed)), 4)?;
        tries += 1;
        if !out.trim().is_empty() && changed_share(chunk, &out) >= MIN_FORCED_CHANGE && passes(&out) {
            return Ok((Some(out), tries));
        }
    }
    Ok((None, tries))
}

/// `llama` that refuses a request once `stop` says so.
pub fn guarded<'a>(llama: &'a dyn Llama, stop: &'a (dyn Fn() -> bool + Sync)) -> impl Llama + 'a {
    Guard { inner: llama, stop }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rewrite::rewrite_passes;
    use std::collections::HashSet;
    use std::sync::Mutex;

    const SRC: &str = "The meeting starts in the evening, so we can drive there after work and still be on time.";
    const GOOD: &str = "The meeting begins in the evening, which means we can drive over after work and still arrive on time.";
    const TELL: &str = "Notably, the meeting begins in the evening, so we can drive over after work and still be on time.";

    /// The model of a fake: (prompt text, text so far after "Rewritten:", pieces banned at the first new position, the request) -> the
    /// continuation (what the model would write after the text so far).
    type Model = Box<dyn Fn(&str, &str, &HashSet<String>, &Value) -> String + Send + Sync>;
    type FailOn = Box<dyn Fn(&str, &Value) -> bool + Send + Sync>;

    /// test-rewrite-decode.js's fake: tokens are words with their leading space, or one other character each.
    struct Fake {
        model: Model,
        no_tokenize: bool,
        fail_on: FailOn,
        vocab: Mutex<Vec<String>>,
        calls: Mutex<Vec<(String, Value)>>,
    }

    fn pieces(text: &str) -> Vec<String> {
        let (chars, mut out, mut i) = (text.chars().collect::<Vec<_>>(), Vec::new(), 0);
        let word = |c: char| c.is_ascii_alphabetic() || c == '\'';
        while i < chars.len() {
            let start = i;
            if chars[i] == ' ' && chars.get(i + 1).is_some_and(|c| word(*c)) {
                i += 1;
            }
            if word(chars[i]) {
                while i < chars.len() && word(chars[i]) {
                    i += 1;
                }
            } else {
                i += 1;
            }
            out.push(chars[start..i].iter().collect());
        }
        out
    }

    impl Fake {
        fn new(model: impl Fn(&str, &str, &HashSet<String>, &Value) -> String + Send + Sync + 'static) -> Fake {
            Fake { model: Box::new(model), no_tokenize: false, fail_on: Box::new(|_, _| false), vocab: Mutex::new(Vec::new()), calls: Mutex::new(Vec::new()) }
        }
        fn id(&self, piece: &str) -> i64 {
            let mut v = self.vocab.lock().unwrap();
            v.iter().position(|p| p == piece).unwrap_or_else(|| {
                v.push(piece.to_string());
                v.len() - 1
            }) as i64
        }
        fn piece(&self, id: i64) -> String {
            self.vocab.lock().unwrap()[id as usize].clone()
        }
        fn calls(&self, route: &str) -> Vec<Value> {
            self.calls.lock().unwrap().iter().filter(|(r, _)| r == route).map(|(_, b)| b.clone()).collect()
        }
    }

    impl Llama for Fake {
        fn post(&self, route: &str, body: Value) -> Result<Value, ServerError> {
            self.calls.lock().unwrap().push((route.to_string(), body.clone()));
            if (self.fail_on)(route, &body) {
                return Err(ServerError::Down("boom".into()));
            }
            match route {
                "/tokenize" if self.no_tokenize => Err(ServerError::Http(404, "".into())),
                "/tokenize" => Ok(json!({"tokens": pieces(body["content"].as_str().unwrap()).iter().map(|p| self.id(p)).collect::<Vec<_>>()})),
                "/apply-template" => Ok(json!({"prompt": format!("<user>{}</user>\nRewritten:", body["messages"][0]["content"].as_str().unwrap())})),
                "/detokenize" => Ok(json!({"content": body["tokens"].as_array().unwrap().iter().map(|t| self.piece(t.as_i64().unwrap())).collect::<String>()})),
                _ => {
                    let given = match &body["prompt"] {
                        Value::Array(t) => t.iter().map(|t| self.piece(t.as_i64().unwrap())).collect::<String>(),
                        other => other.as_str().unwrap().to_string(),
                    };
                    let cut = given.rfind("\nRewritten:").unwrap() + "\nRewritten:".len();
                    let banned: HashSet<String> = body["logit_bias"].as_array().map(|b| b.iter().filter(|e| e[1] == false).map(|e| self.piece(e[0].as_i64().unwrap())).collect()).unwrap_or_default();
                    let full = (self.model)(&given[..cut], &given[cut..], &banned, &body);
                    let all = pieces(&full);
                    let take = body["n_predict"].as_u64().map_or(all.len(), |n| all.len().min(n as usize));
                    let mut reply = json!({"content": all[..take].concat()});
                    if body["return_tokens"] == true {
                        reply["tokens"] = all[..take].iter().map(|p| self.id(p)).collect::<Vec<_>>().into();
                    }
                    Ok(reply)
                }
            }
        }
    }

    fn passes(src: &'static str) -> impl FnMut(&str) -> bool {
        move |out| rewrite_passes(src, out)
    }

    #[test]
    fn prompt_has_the_change_line_only_for_a_model_trained_with_it() {
        assert_eq!(prompt("x", ""), "Rewrite this text so it reads more clearly, in the writer's own voice: x\nRewritten:");
        assert_eq!(prompt("x", "mid"), "Change: mid\nRewrite this text so it reads more clearly, in the writer's own voice: x\nRewritten:");
        assert_eq!(traits("nitpicky-rewriter-2b.Q8_0"), Traits { amount: "mid", can_force: true });
        assert_eq!(traits("nitpicky-rewriter-1.7b.Q8_0.gguf"), Traits { amount: "", can_force: false });
        assert!(!traits("nitpicky-rewriter-4b.Q4_K_M.gguf").can_force);
        // The 4B was trained like the 2B, with the same "Change: mid" line, so it can Rewrite more too.
        assert_eq!(traits("nitpicky-rewriter-4b-rs4d.Q8_0"), Traits { amount: "mid", can_force: true });
        assert_eq!(traits("nitpicky-rewriter-4b-rs4d.Q8_0.gguf"), Traits { amount: "mid", can_force: true });
    }

    /// A person's own model (`OWN`): the ask goes through its own chat format, thinking off, and the tokens get the model's start mark.
    #[test]
    fn an_own_model_is_asked_in_its_own_chat_format() {
        assert_eq!(traits("nitpicky-rewriter-own"), Traits { amount: OWN, can_force: false });
        let f = Fake::new(|prompt, _, _, _| {
            assert!(prompt.starts_with("<user>Rewrite this text"), "{prompt}");
            format!(" {GOOD}")
        });
        assert_eq!(ask_banned(&f, SRC, OWN, None, 4).unwrap(), (GOOD.to_string(), 0));
        assert_eq!(f.calls("/apply-template"), [json!({"messages": [{"role": "user", "content": format!("{OWN_REWRITE}{SRC}")}], "chat_template_kwargs": {"enable_thinking": false}})]);
        assert!(f.calls("/tokenize").iter().all(|b| b["add_special"] == true), "{:?}", f.calls("/tokenize"));
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        assert_eq!(decode_passage(&f, SRC, OWN, Mode::Best4, &mut passes(SRC)).unwrap(), (GOOD.to_string(), 4));
        assert!(f.calls("/completion").iter().filter_map(|b| b["prompt"].as_str()).all(|p| p.starts_with("<user>")), "the samples too");
        assert!(force_passage(&f, SRC, OWN, &mut passes(SRC)).is_err(), "only ours were trained for Rewrite more");
    }

    /// A file with no chat format (llama-server refuses the template): today's plain prompt. Ours never ask for one.
    #[test]
    fn without_a_chat_format_the_plain_prompt_is_used() {
        let mut f = Fake::new(|prompt, _, _, _| { assert_eq!(prompt, super::prompt(SRC, "")); GOOD.into() });
        f.fail_on = Box::new(|route, _| route == "/apply-template");
        assert_eq!(ask_banned(&f, SRC, OWN, None, 4).unwrap().0, GOOD);
        let f = Fake::new(|_, _, _, _| GOOD.into());
        ask_banned(&f, SRC, "mid", None, 4).unwrap();
        assert!(f.calls("/apply-template").is_empty() && f.calls("/tokenize").iter().all(|b| b.get("add_special").is_none()));
    }

    /// What a chatty model wraps around its answer isn't part of it.
    #[test]
    fn an_own_answer_loses_its_wrapping() {
        for (answer, want) in [
            ("Sure! Here is the corrected sentence:", ""),
            ("Here's the rewrite: He goes to school.", "He goes to school."),
            ("Certainly, here is a clearer version: He goes to school.", "He goes to school."),
            ("\"He goes to school.\"", "He goes to school."),
            ("\u{201c}He goes to school.\u{201d}", "He goes to school."),
            ("<think>He needs goes.", ""),
            ("**He goes to school.**", "He goes to school."),
            ("He goes to school.", "He goes to school."),
            ("Sure, he goes to school.", "Sure, he goes to school."),
        ] {
            assert_eq!(own_answer("He go to school.", answer), want, "{answer}");
        }
        assert_eq!(own_answer("\"He go to school.\"", "\"He goes to school.\""), "\"He goes to school.\"", "the writer's own quotes stay");
        assert_eq!(own_answer("Here is the plan: we leaves.", "Here is the plan: we leave."), "Here is the plan: we leave.", "so do their own words");
    }

    #[test]
    fn chrf_and_the_mbr_choice() {
        assert_eq!(chrf("the cat sat", "the cat sat"), 1.0);
        assert_eq!(chrf("abc", "xyz"), 0.0);
        let near = "He walked to the shop and bought some bread.".to_string();
        let near2 = "He walked to the shop and bought bread.".to_string();
        let odd = "A man purchased loaves at a store.".to_string();
        let cands = vec![odd.clone(), near.clone(), near2];
        assert_eq!(mbr_pick("He went to the shop and got some bread.", &cands, &[true, true, true]), near);
        assert_eq!(mbr_pick("src", &cands, &[true, false, false]), odd, "one passing candidate is shown");
        assert_eq!(mbr_pick("src", &cands, &[false, false, false]), odd, "none passing: the greedy one");
    }

    #[test]
    fn a_try_with_no_slip_flag_wins_first() {
        let src = "Ana thinks it might rain on ten of the days.";
        let cands = ["Ana thinks it will rain on ten of the days.", "Ana thinks it will rain for ten of the days.", "Ana believes it might rain on 10 of those days."].map(String::from);
        assert_eq!(crate::slip::flags(src, &cands[0]), ["certainty"]);
        assert!(crate::slip::flags(src, &cands[2]).is_empty(), "ten and 10 are the same number");
        assert_eq!(mbr_pick(src, &cands, &[true, true, true]), cands[2]);
        assert_eq!(mbr_pick(src, &cands, &[true, true, false]), mbr_pick(src, &cands[..2], &[true, true]), "all flagged: as before");
    }

    #[test]
    fn the_first_violation_is_the_tell_or_the_mark() {
        assert_eq!(first_violation(SRC, GOOD), None);
        let (s, e) = first_violation(SRC, TELL).unwrap();
        assert_eq!(TELL.chars().skip(s).take(e - s).collect::<String>(), "Notably");
        let semi = "The meeting starts in the evening; we can drive there after work.";
        let (s, e) = first_violation(SRC, semi).unwrap();
        assert!(semi.chars().skip(s).take(e - s).collect::<String>().ends_with(';'));
    }

    #[test]
    fn a_clean_answer_is_one_tokenize_and_one_completion() {
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        let (out, backtracks) = ask_banned(&f, SRC, "mid", None, 4).unwrap();
        assert_eq!((out.as_str(), backtracks), (GOOD, 0));
        assert_eq!(f.calls("/tokenize")[0]["content"], prompt(SRC, "mid"));
        let c = &f.calls("/completion")[0];
        assert_eq!((&c["return_tokens"], &c["temperature"], &c["top_k"], &c["stop"][0]), (&true.into(), &0.into(), &1.into(), &"\n".into()));
    }

    #[test]
    fn a_tell_is_banned_at_its_first_token_and_the_answer_goes_on() {
        let after = " the meeting begins in the evening, so we can drive over after work and still be on time.";
        let f = Fake::new(move |_, prefix, banned, _| if !prefix.is_empty() { after.into() } else if banned.contains(" Notably") { " So".into() } else { format!(" {TELL}") });
        let (out, backtracks) = ask_banned(&f, SRC, "mid", None, 4).unwrap();
        assert!(!out.to_lowercase().contains("notably") && backtracks == 1, "{out}");
        let step = f.calls("/completion").into_iter().find(|b| b["n_predict"] == 1).unwrap();
        assert_eq!((step["logit_bias"].as_array().unwrap().len(), &step["logit_bias"][0][1]), (1, &false.into()));
    }

    #[test]
    fn backtracking_stops_at_the_limit() {
        let f = Fake::new(|_, prefix, _, _| if prefix.is_empty() { format!(" Notably, {GOOD}") } else { String::new() });
        assert_eq!(ask_banned(&f, SRC, "mid", None, 2).unwrap().1, 2);
    }

    #[test]
    fn a_server_without_tokenize_still_answers() {
        let mut f = Fake::new(|_, _, _, _| format!(" {TELL}"));
        f.no_tokenize = true;
        let (out, backtracks) = ask_banned(&f, SRC, "mid", None, 4).unwrap();
        assert_eq!((out.as_str(), backtracks, f.calls("/completion")[0]["prompt"].is_string()), (TELL, 0, true));
    }

    #[test]
    fn a_sampler_goes_into_every_request() {
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        ask_banned(&f, SRC, "high", Some(&force_sample(17)), 4).unwrap();
        let c = &f.calls("/completion")[0];
        assert_eq!((&c["temperature"], &c["seed"], &c["top_k"]), (&0.9.into(), &17.into(), &40.into()));
    }

    fn seeds(f: &Fake) -> Vec<Option<u64>> {
        f.calls("/completion").iter().map(|b| b["seed"].as_u64()).collect()
    }

    #[test]
    fn one_retry_asks_a_sample_only_when_the_greedy_try_fails() {
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        let (out, tries) = decode_passage(&f, SRC, "mid", Mode::Retry, &mut passes(SRC)).unwrap();
        assert_eq!((out.as_str(), tries, seeds(&f)), (GOOD, 1, vec![None]));
        let f = Fake::new(|_, _, _, body| if body["temperature"] == 0 { format!(" {SRC}") } else { format!(" {GOOD}") });
        let (out, tries) = decode_passage(&f, SRC, "mid", Mode::Retry, &mut passes(SRC)).unwrap();
        assert_eq!((out.as_str(), tries, seeds(&f)), (GOOD, 2, vec![None, Some(14)]));
        let f = Fake::new(|_, _, _, _| format!(" {SRC}"));
        let (out, _) = decode_passage(&f, SRC, "", Mode::Retry, &mut passes(SRC)).unwrap();
        assert_eq!(out, SRC, "a retry that fails is not kept");
        assert!(!f.calls("/tokenize")[0]["content"].as_str().unwrap().starts_with("Change:"));
    }

    #[test]
    fn best_of_4_picks_by_consensus_among_those_that_pass() {
        let a = "The meeting begins in the evening, so we can drive over after work and still be on time.";
        let b = "The meeting begins in the evening, so we can drive there after work and still arrive on time.";
        let c = "Tonight's meeting is in the evening and a drive after work will get us there on time.";
        let f = Fake::new(move |_, _, _, body| format!(" {}", match body["seed"].as_u64() { Some(14) => a, Some(15) => b, Some(16) => c, _ => SRC }));
        let (out, tries) = decode_passage(&f, SRC, "mid", Mode::Best4, &mut passes(SRC)).unwrap();
        let mut got = seeds(&f);
        got.sort();
        assert_eq!((got, tries), (vec![None, Some(14), Some(15), Some(16)], 4));
        assert!(out == a || out == b, "{out}");
        // none passes: the greedy try
        let f = Fake::new(|_, _, _, _| format!(" {SRC}"));
        assert_eq!(decode_passage(&f, SRC, "mid", Mode::Best4, &mut passes(SRC)).unwrap().0, SRC);
        // one failing: the others decide; all failing: an error
        let mut f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        f.fail_on = Box::new(|route, body| route == "/completion" && body["seed"] == 15);
        assert_eq!(decode_passage(&f, SRC, "mid", Mode::Best4, &mut passes(SRC)).unwrap().0, GOOD);
        let mut f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        f.fail_on = Box::new(|route, _| route == "/completion");
        assert!(matches!(decode_passage(&f, SRC, "mid", Mode::Best4, &mut passes(SRC)), Err(ServerError::Down(_))));
        // the grammar check counts: a candidate that adds a mistake is not chosen
        let f = Fake::new(move |_, _, _, body| format!(" {}", match body["seed"].as_u64() { Some(14) => a.to_string(), Some(15) => a.replace("we can", "we can drives"), None => SRC.to_string(), _ => b.to_string() }));
        let mut gate = |o: &str| rewrite_passes(SRC, o) && !o.contains("can drives");
        assert!(!decode_passage(&f, SRC, "mid", Mode::Best4, &mut gate).unwrap().0.contains("drives"));
    }

    #[test]
    fn a_closed_card_starts_no_request() {
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        let stop = || true;
        let guard = guarded(&f, &stop);
        assert_eq!(decode_passage(&guard, SRC, "mid", Mode::Best4, &mut passes(SRC)), Err(ServerError::Cancelled));
        assert!(f.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn stopping_while_the_four_tries_start_lets_only_the_first_request_go() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let f = Fake::new(|_, _, _, _| format!(" {GOOD}"));
        let asked = AtomicUsize::new(0);
        let stop = || asked.fetch_add(1, Ordering::SeqCst) >= 1; // the first request is let through, every other is refused
        let guard = guarded(&f, &stop);
        assert_eq!(decode_passage(&guard, SRC, "mid", Mode::Best4, &mut passes(SRC)), Err(ServerError::Cancelled));
        assert_eq!(f.calls.lock().unwrap().len(), 1, "{:?}", f.calls.lock().unwrap());
    }

    #[test]
    fn rewrite_more_takes_the_first_sample_that_passes_and_changes_enough() {
        let slight = SRC.replace("starts", "begins"); // under 15%
        let big = "Tonight the meeting kicks off in the evening and a drive after work gets us there with time to spare.";
        let slight2 = slight.clone();
        let f = Fake::new(move |_, _, _, body| format!(" {}", match body["seed"].as_u64() { Some(14) => slight2.as_str(), Some(16) => big, Some(17) => GOOD, _ => SRC }));
        let (out, tries) = force_passage(&f, SRC, "mid", &mut passes(SRC)).unwrap();
        assert_eq!((out.as_deref(), tries, seeds(&f)), (Some(big), 3, vec![Some(14), Some(15), Some(16)]));
        assert!(f.calls("/tokenize")[0]["content"].as_str().unwrap().starts_with("Change: high\n"));
        let c = &f.calls("/completion")[0];
        assert_eq!((&c["temperature"], &c["top_p"], &c["top_k"]), (&0.9.into(), &0.95.into(), &40.into()));
        // none in six
        let f = Fake::new(move |_, _, _, _| format!(" {slight}"));
        let (out, tries) = force_passage(&f, SRC, "mid", &mut passes(SRC)).unwrap();
        assert_eq!((out, tries, seeds(&f).len()), (None, 6, 6));
        // a model with no Change line can't be forced
        assert!(matches!(force_passage(&f, SRC, "", &mut passes(SRC)), Err(ServerError::Bad(_))));
    }
}
