//! The whole-message text stage: a port of extension/public/text-stage.js. It runs once the sentence answers are joined, on the writer's
//! whole text and the merged text (the original with the sentence stage's edits applied), and gives the merged text back changed. It
//! holds the layers in Python's order: MLM (mlm.rs, when the model folder has it: `TextCtx::mlm`), CAP1 (easy_merge.cap_starts,
//! `spell.CAP1`: a lowercase first word gets its capital when the writer's text shows normal capitalization), MC8 (mc8.rs, when the model
//! folder has the gap detector: `TextCtx::mc8`, on CAP1's text; desktop only).
use crate::provenance::Trace;
use crate::rules_new::{line_at, reads_as_sentence};
use fancy_regex::Regex;
use std::sync::LazyLock;

/// The masked-LM layer: (writer's text, merged text) to the merged text with its edits.
pub type MlmLayer<'a> = &'a mut dyn FnMut(&str, &str) -> Result<String, String>;

/// The missing-word gap detector: the text so far to the text with its gaps filled.
pub type Mc8Layer<'a> = &'a mut dyn FnMut(&str) -> Result<String, String>;

/// What the layers know of the language: spelling.json's dictionary (`spell.known`) and chat list (`spell.CHAT`).
pub struct TextCtx<'a> {
    pub known: &'a dyn Fn(&str) -> bool,
    pub chat: &'a dyn Fn(&str) -> bool,
    /// The masked-LM layer on (writer's text, merged text), or None when the model folder has no MLM files (grammar.rs builds it).
    pub mlm: Option<MlmLayer<'a>>,
    /// The missing-word gap detector on the text so far (the MLM's and CAP1's result), or None when the folder has no gap graph.
    pub mc8: Option<Mc8Layer<'a>>,
    /// CAP1 adds a capital only to a line that reads as a sentence, not a label or list item (rules_new.rs).
    pub gate_cap: bool,
    /// CAP1 itself. Off for the Light folder (CAP1 fails the rule set before scoring on kinds-dev there; grammar.rs `cap1`).
    pub cap1: bool,
}

/// cap_starts' parts: `i_start` (the text's first word). easy_merge's other part, `stops` (a word after the writer's . ! ?), is CAP2's and
/// not ported.
#[derive(Clone, Copy)]
pub struct CapParts {
    pub i_start: bool,
}

/// spell.CAP1, the adopted set.
pub const CAP1: CapParts = CapParts { i_start: true };

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("bad built-in pattern {pattern}: {e}"))
}

// Python's \w, \b and \s as easy_merge writes them
const W: &str = r"\p{L}\p{N}_";
pub(crate) static LONE_I: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(r"(?<![{W}'’@#/.-])(?<!(?<![{W}])a )(?<!(?<![{W}])the )i(?=['’](?:m|ve|ll|d)(?![{W}])|[\s,;:!?)]|\.(?:\s|$)|$)"))
});
pub(crate) static CAP_I: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?<![{W}'’@#/.-])I(?=['’](?:m|ve|ll|d)(?![{W}])|[\s,;:!?)]|\.(?:\s|$)|$)")));
static CAP_START: LazyLock<Regex> = LazyLock::new(|| re(r"^([a-z][a-z'’]*)(\S*)"));
static TAIL: LazyLock<Regex> = LazyLock::new(|| re(r#"^[,;:!?)"]*\.?$"#));

fn found(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

/// easy_merge.cap_starts with CAP1's parts: `out` (the tier's text) with a lowercase first word capitalized when `src`, the writer's text,
/// shows normal capitalization: a capital standalone "I" and no lowercase one. Only a plain lowercase dictionary word, not a chat word,
/// link, handle, code or file name.
pub fn cap_starts(src: &str, out: &str, parts: CapParts, ctx: &TextCtx) -> String {
    if !parts.i_start {
        return out.to_string();
    }
    let Some(m) = CAP_START.captures(out).ok().flatten() else { return out.to_string() };
    let (word, rest) = (m.get(1).unwrap().as_str(), m.get(2).unwrap().as_str());
    if !found(&TAIL, rest) || !(ctx.known)(word) || (ctx.chat)(word) || !found(&CAP_I, src) || found(&LONE_I, src) {
        return out.to_string();
    }
    if ctx.gate_cap && !reads_as_sentence(line_at(out, 0)) {
        return out.to_string(); // gate (a): a short one-sentence line is a label or list item, no capital
    }
    let mut chars = out.chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    first + chars.as_str()
}

/// The stage: `merged` (the sentence answers applied to `original`) after the text-level layers, in Python's order: MLM, CAP1, MC8. A failing
/// MLM or MC8 (a failed model run) costs the stage only its own layer: the others still run on what there is, and the errors come back
/// beside the text for the caller to log.
pub fn text_stage(original: &str, merged: &str, ctx: &mut TextCtx) -> (String, Option<String>) {
    text_stage_traced(original, merged, ctx, &mut Trace::new(merged))
}

/// `text_stage`, telling `trace` (of `merged`) which rule made each change: the MLM's replacements are "real-words", CAP1 "cap1" and MC8's
/// inserts "missing-words" (provenance.rs).
pub fn text_stage_traced(original: &str, merged: &str, ctx: &mut TextCtx, trace: &mut Trace) -> (String, Option<String>) {
    let (mut out, mut failed) = (merged.to_string(), Vec::new());
    if let Some(mlm) = ctx.mlm.as_mut() {
        match mlm(original, &out) {
            Ok(text) => out = text,
            Err(e) => failed.push(e),
        }
        trace.step(&out, Some("real-words"));
    }
    if ctx.cap1 {
        out = cap_starts(original, &out, CAP1, ctx);
        trace.step(&out, Some("cap1"));
    }
    if let Some(mc8) = ctx.mc8.as_mut() {
        match mc8(&out) {
            Ok(text) => out = text,
            Err(e) => failed.push(e),
        }
        trace.step(&out, Some("missing-words"));
    }
    (out, (!failed.is_empty()).then(|| failed.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "but also I wanted to tell you about the old garden lol i think so hey how are you check out and know the model doesn't \
                         catch it nor does the next one see this one we met there pay here end then more went home was tired rained she go goes";

    fn with_ctx<T>(f: impl FnOnce(&mut TextCtx) -> T) -> T {
        let known = |w: &str| WORDS.split(' ').any(|k| k == w || k.to_lowercase() == w.to_lowercase());
        let chat = |w: &str| ["lol", "thx", "idk"].contains(&w);
        f(&mut TextCtx { known: &known, chat: &chat, mlm: None, mc8: None, gate_cap: true, cap1: true })
    }

    const A: CapParts = CapParts { i_start: true };
    const OFF: CapParts = CapParts { i_start: false };

    /// nitpicky_model/test_cap1.py
    #[test]
    fn test_cap1_cases() {
        with_ctx(|ctx| {
            let cap = |s: &str, p| cap_starts(s, s, p, ctx);
            assert_eq!(cap("but also I wanted to tell you about the old garden.", A), "But also I wanted to tell you about the old garden.");
            for s in ["lol i think so", "hey how are you", "check out www.site.com", "iPhone is what I use.", "lol I think so", "and i think I know",
                      "www.site.com is where I post.", "@dave I can do it", "`npm` is what I run.", "readme.md says I should wait.", "http://x.co I said"] {
                assert_eq!(cap(s, A), s, "{s}");
            }
            assert_eq!(cap("but I think so", OFF), "but I think so", "off: as recorded");
            // CAP1 is the first word only: a lowercase word after the writer's . ! ? stays (easy_merge's "stops" is not ported)
            for s in ["The model doesn't catch it. nor does it catch the next one.", "See e.g. this one.", "We met Dr. smith there.", "the end. then more"] {
                assert_eq!(cap(s, A), s, "{s}");
            }
        });
    }

    /// The evidence is the whole message. The expected texts are what Python's cap_starts gives: shared/fixtures/cap1.json,
    /// written by nitpicky_model/export_cap1_fixture.py (the JS test reads the same file).
    #[test]
    fn the_whole_message_is_the_evidence() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/cap1.json")).unwrap();
        let rows = fixture.as_array().unwrap();
        assert!(rows.len() >= 6);
        with_ctx(|ctx| {
            for row in rows {
                let (original, merged, expected) = (row["original"].as_str().unwrap(), row["merged"].as_str().unwrap(), row["expected"].as_str().unwrap());
                assert_eq!(text_stage(original, merged, ctx).0, expected, "{original}");
            }
        });
    }

    /// Python's order: the MLM first, CAP1 on what it made ("bt" -> "but" is a known word only after the MLM), an MLM error is the stage's.
    #[test]
    fn the_mlm_runs_before_cap1() {
        let known = |w: &str| WORDS.split(' ').any(|k| k == w);
        let chat = |_: &str| false;
        let mut fix = |_: &str, m: &str| Ok(m.replace("bt", "but"));
        let mut ctx = TextCtx { known: &known, chat: &chat, mlm: Some(&mut fix), mc8: None, gate_cap: false, cap1: true }; // the order of the layers, not gate (a): "bt I went home." is a short line
        assert_eq!(text_stage("bt I went home.", "bt I went home.", &mut ctx).0, "But I went home.");
        let mut broken = |_: &str, _: &str| Err("the model failed".to_string());
        let mut ctx = TextCtx { known: &known, chat: &chat, mlm: Some(&mut broken), mc8: None, gate_cap: true, cap1: true };
        // an MLM that fails costs the stage only its own layer: CAP1 still runs and the error comes back beside the text
        let first = "but we went home. I was tired. it rained.";
        assert_eq!(text_stage(first, first, &mut ctx), ("But we went home. I was tired. it rained.".to_string(), Some("the model failed".to_string())));
    }

    /// CAP1 adds a capital only to something that reads as a sentence,
    /// not a short label or list item; switched off, as recorded.
    #[test]
    fn gate_a_a_label_gets_no_capital() {
        let label = "but I think so";
        let sentence = "but I really think this is the right way to go now.";
        let two = "but I think so. and then more";
        let cap = |s: &str, gate_cap: bool, cap1: bool| {
            let known = |w: &str| WORDS.split(' ').any(|k| k == w);
            let chat = |_: &str| false;
            let mut ctx = TextCtx { known: &known, chat: &chat, mlm: None, mc8: None, gate_cap, cap1 };
            text_stage(s, s, &mut ctx).0
        };
        assert_eq!(cap(label, false, true), "But I think so", "gate off: as recorded");
        assert_eq!(cap(label, true, true), label, "a 4-word one-sentence line is a label");
        assert_eq!(cap(sentence, true, true), "But I really think this is the right way to go now.");
        assert_eq!(cap(two, true, true), "But I think so. and then more", "more than one sentence: kept");
        assert_eq!(cap("- but I think so", true, true), "- but I think so", "a list item");
        // The Light folder runs without CAP1
        assert_eq!(cap(sentence, true, false), sentence, "cap1 off: no capital at all");
    }

    /// Python's order: MC8 reads the text after the MLM and CAP1 (a capital CAP1 made is in what MC8 sees), and an MC8 error is the stage's.
    #[test]
    fn mc8_runs_last() {
        let known = |w: &str| WORDS.split(' ').any(|k| k == w);
        let chat = |_: &str| false;
        let seen = std::cell::RefCell::new(String::new());
        let mut mc8 = |t: &str| {
            *seen.borrow_mut() = t.to_string();
            Ok(t.replace("went home", "went to the home"))
        };
        let mut fix = |_: &str, m: &str| Ok(m.replace("bt", "but"));
        let mut ctx = TextCtx { known: &known, chat: &chat, mlm: Some(&mut fix), mc8: Some(&mut mc8), gate_cap: false, cap1: true }; // the order of the layers, not gate (a)
        assert_eq!(text_stage("bt I went home.", "bt I went home.", &mut ctx).0, "But I went to the home.");
        assert_eq!(*seen.borrow(), "But I went home.", "after the MLM (bt -> but) and CAP1 (But)");
        let mut broken = |_: &str| Err("the gap detector failed".to_string());
        let mut ctx = TextCtx { known: &known, chat: &chat, mlm: None, mc8: Some(&mut broken), gate_cap: true, cap1: true };
        let first = "but we went home. I was tired. it rained.";
        assert_eq!(text_stage(first, first, &mut ctx), ("But we went home. I was tired. it rained.".to_string(), Some("the gap detector failed".to_string())));
    }
}
