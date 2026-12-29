//! The Rust side of "Customize rules". extension/public/rules.json lists the rules (id, default, ...); a `RuleSet` is
//! the user's overrides only (`{id: bool}`), and a rule's effective value is `overrides[id] ?? default`. An id the file doesn't have (a rule
//! removed or renamed since the setting was stored) is ignored. nitpicky_model/rules.py is the Python reference.
//!
//! `Sw` is every rule's effective value as plain bools, read once per check by the layers (Grammar::set_ruleset hands it down). A layer
//! that finds its switch off sees no input; a guard that is off is not asked. Defaults (no overrides) change nothing.
use crate::memory::Memory;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

const RULES_JSON: &str = include_str!("../../../extension/public/rules.json");

/// rules.json's (id, default), in display order.
static FILE: LazyLock<Vec<(String, bool)>> = LazyLock::new(|| {
    let list: Value = serde_json::from_str(RULES_JSON).unwrap_or_else(|e| panic!("rules.json: {e}"));
    list.as_array().unwrap_or_else(|| panic!("rules.json: not a list")).iter()
        .map(|r| (r["id"].as_str().unwrap_or_else(|| panic!("rules.json: no id")).to_string(), r["default"].as_bool().unwrap_or(true)))
        .collect()
});

macro_rules! switches {
    ($($field:ident = $id:literal),* $(,)?) => {
        /// Every rule id the engine knows, in rules.json's order (a test holds the two equal).
        pub const RULE_IDS: &[&str] = &[$($id),*];

        /// The effective value of every rule.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct Sw { $(pub $field: bool),* }

        impl Sw {
            fn from_fn(get: impl Fn(&str) -> bool) -> Sw {
                Sw { $($field: get($id)),* }
            }
        }
    };
}

switches! {
    grammar_model = "grammar-model", easy_model = "easy-model", soundalike = "soundalike", possessive = "possessive", spelling = "spelling",
    contractions = "contractions", spacing = "spacing", context = "context", channel = "channel", spell_first = "spell-first",
    real_words = "real-words", missing_words = "missing-words", split_stops = "split-stops", run_ons = "run-ons", long_sentences = "long-sentences",
    cap1 = "cap1", capitals = "capitals", bracket = "bracket", title = "title", overreg = "overreg", semi = "semi", contractions_missing_apostrophe = "contractions-missing-apostrophe", phrases = "phrases", name_capitals = "name-capitals", split = "split", too = "too",
    dup = "dup", than = "than", spelling_dialect = "spelling-dialect", stray_quote = "stray-quote", lower_guard = "lower-guard", final_stop = "final-stop", chat_words = "chat-words",
    inline_code = "inline-code", quoted = "quoted", names = "names", foreign = "foreign", affix = "affix", risky = "risky", web_words = "web-words",
    abbreviations = "abbreviations", identifiers = "identifiers", repeated_terms = "repeated-terms", dropped_g = "dropped-g",
    quote_marks = "quote-marks", dialect = "dialect", references = "references", change_limit = "change-limit", ai_words = "ai-words",
    formal_tone = "formal-tone", word_swaps = "word-swaps", gate_cap = "gate-cap", gate_an = "gate-an", gate_repeat = "gate-repeat",
    gate_comma = "gate-comma",
}

impl Default for Sw {
    fn default() -> Sw {
        RuleSet::default().sw()
    }
}

/// The user's overrides: only ids rules.json has, only values that differ from the default (so `{"cap1": true}` is the default set).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSet {
    over: BTreeMap<String, bool>,
    /// The writer's dictionary, dismissals and dialect ride with the rules (every check already takes them). They filter a
    /// check's final list and are in no cache key, so they never leave a stale answer; `hash()` stays the overrides' alone.
    memory: Memory,
}

impl RuleSet {
    /// From `{id: bool}`: unknown ids are ignored, and so is an override equal to the rule's default.
    pub fn new<'a>(overrides: impl IntoIterator<Item = (&'a str, bool)>) -> RuleSet {
        let over = overrides.into_iter()
            .filter(|(id, on)| FILE.iter().any(|(f, default)| f == id && default != on))
            .map(|(id, on)| (id.to_string(), on))
            .collect();
        RuleSet { over, memory: Memory::default() }
    }

    /// From a JSON object `{id: bool}` (anything else, or a value that is no bool, is ignored).
    pub fn from_json(v: &Value) -> RuleSet {
        let pairs: Vec<(&str, bool)> = v.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_bool()?))).collect();
        RuleSet::new(pairs)
    }

    /// `from_json` on text (a bad text is no overrides).
    pub fn from_text(text: &str) -> RuleSet {
        serde_json::from_str(text).map_or_else(|_| RuleSet::default(), |v| RuleSet::from_json(&v))
    }

    /// The rule's effective value; an id rules.json lacks is off.
    pub fn on(&self, id: &str) -> bool {
        self.over.get(id).copied().or_else(|| FILE.iter().find(|(f, _)| f == id).map(|(_, d)| *d)).unwrap_or(false)
    }

    /// The overrides kept: known ids only, each different from its default.
    pub fn overrides(&self) -> &BTreeMap<String, bool> {
        &self.over
    }

    /// These rules with the writer's memory (dictionary, dismissals, dialect).
    pub fn with_memory(mut self, memory: Memory) -> RuleSet {
        self.memory = memory;
        self
    }

    pub fn memory(&self) -> &Memory {
        &self.memory
    }

    pub fn is_default(&self) -> bool {
        self.over.is_empty()
    }

    /// A short number for cache keys: 0 for the defaults, else a hash of the overrides (FNV-1a over the sorted pairs).
    pub fn hash(&self) -> u64 {
        if self.over.is_empty() {
            return 0;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        for (id, on) in &self.over {
            for b in id.bytes().chain([if *on { b'+' } else { b'-' }, b';']) {
                h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
            }
        }
        h | 1
    }

    pub fn sw(&self) -> Sw {
        Sw::from_fn(|id| self.on(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ids_are_rules_jsons_in_order() {
        let file: Vec<&str> = FILE.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(RULE_IDS, &file[..]);
        assert_eq!(RULE_IDS.len(), 55);
    }

    #[test]
    fn defaults_overrides_unknown_ids() {
        let d = RuleSet::default();
        assert!(d.on("cap1") && !d.on("capitals") && d.on("references") && !d.on("no-such-rule"));
        assert_eq!(d.hash(), 0);
        let off = RuleSet::new([("cap1", false), ("capitals", true), ("no-such-rule", true)]);
        assert!(!off.on("cap1") && off.on("capitals") && !off.on("no-such-rule"));
        assert_ne!(off.hash(), 0);
        assert_ne!(off.hash(), RuleSet::new([("cap1", false)]).hash());
        // an override equal to the default is the default set
        assert_eq!(RuleSet::new([("cap1", true), ("capitals", false)]), d);
        assert_eq!(RuleSet::new([("bogus", true)]).hash(), 0, "an unknown id alone changes nothing, not even the cache key");
        assert_eq!(RuleSet::from_text(r#"{"cap1": false, "x": 3, "dup": "no"}"#), RuleSet::new([("cap1", false)]));
        assert_eq!(RuleSet::from_text("not json"), d);
        assert_eq!(RuleSet::from_text("[1]"), d);
        let sw = off.sw();
        assert!(!sw.cap1 && sw.capitals && sw.spelling && Sw::default() == d.sw());
    }
}
