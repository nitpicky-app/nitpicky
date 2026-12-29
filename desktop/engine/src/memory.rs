//! What the writer told the app, the Rust side. A personal dictionary (words never flagged or changed, by any layer), the
//! suggestions they turned down (hidden until the words around them change) and their spelling dialect. `Memory` rides in the `RuleSet` every check
//! already takes, so a layer, a route and a cache key see it the way they see the rule toggles. extension/public/memory.js is the JS twin and
//! nitpicky_model/memory_key.py the Python key; shared/fixtures/memory-keys.json holds all three to the same key.
//!
//! The filter runs on a check's final list, after every layer, and never inside a cache: an answer made before a word was added is filtered
//! when it is read, so a change of memory can't leave a stale answer behind.
use crate::edits::{apply_suggestions, diff_edits, Suggestion};
use crate::grammar::Reply;
use crate::spell::words_of;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const NEAR: usize = 3;
pub const MAX_WORDS: usize = 2000;
pub const MAX_IGNORED: usize = 1000;
pub const DIALECTS: [&str; 4] = ["us", "uk", "ca", "au"];

/// One dismissed suggestion as the settings keep it and list it: `key` is what matters, the rest is for the writer's eyes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ignored {
    pub key: String,
    pub original: String,
    pub replacement: String,
    /// The words around it, as the list shows them.
    pub context: String,
    /// Unix milliseconds; 0 for one imported from a file without it.
    pub at: u64,
}

/// The dictionary (lowercase words), the dismissal keys and the dialect ("us", "uk", "ca", "au"), cleaned: see `Memory::new`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    dictionary: BTreeSet<String>,
    ignored: BTreeSet<String>,
    dialect: String,
}

impl Default for Memory {
    fn default() -> Memory {
        Memory { dictionary: BTreeSet::new(), ignored: BTreeSet::new(), dialect: "us".into() }
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{a0}')
}

fn words(s: &str) -> Vec<&str> {
    s.split(is_space).filter(|w| !w.is_empty()).collect()
}

fn norm(s: &str) -> String {
    words(s).join(" ").to_lowercase()
}

/// The dismissal key for the characters `start..end` of `text` becoming `replacement`: SHA-1 hex of the 3 words before, the original words, the
/// replacement and the 3 words after, lowercased with spaces collapsed, joined by U+0001.
pub fn ignore_key(text: &str, start: usize, end: usize, replacement: &str) -> String {
    let (before, original, after) = split(text, start, end);
    let near_before: Vec<&str> = words(&before).into_iter().rev().take(NEAR).rev().collect();
    let near_after: Vec<&str> = words(&after).into_iter().take(NEAR).collect();
    let parts = [norm(&near_before.join(" ")), norm(&original), norm(replacement), norm(&near_after.join(" "))];
    sha1_hex(parts.join("\u{1}").as_bytes())
}

/// The words before, the original and the words after, as the list of ignored suggestions shows them.
pub fn context(text: &str, start: usize, end: usize) -> String {
    let (before, original, after) = split(text, start, end);
    let near_before: Vec<&str> = words(&before).into_iter().rev().take(NEAR).rev().collect();
    let near_after: Vec<&str> = words(&after).into_iter().take(NEAR).collect();
    near_before.into_iter().chain([original.as_str()]).chain(near_after).collect::<Vec<_>>().join(" ").trim().to_string()
}

/// The sentence `start..end` is in, for a report: from after the last . ! ? or line break before it to the next one after it (kept), trimmed.
/// ponytail: no abbreviation list ("Dr. Smith" ends a sentence); the writer sees the text and can edit it before anything is sent.
pub fn sentence(text: &str, start: usize, end: usize) -> String {
    let (before, original, after) = split(text, start, end);
    let ends = |c: char| matches!(c, '.' | '!' | '?' | '\n' | '\r');
    let head = before.rfind(ends).map_or(0, |i| i + 1);
    let tail = after.find(ends).map_or(after.len(), |i| i + 1);
    format!("{}{}{}", &before[head..], original, &after[..tail]).trim().to_string()
}

fn split(text: &str, start: usize, end: usize) -> (String, String, String) {
    let chars: Vec<char> = text.chars().collect();
    let (start, end) = (start.min(chars.len()), end.clamp(start.min(chars.len()), chars.len()));
    (chars[..start].iter().collect(), chars[start..end].iter().collect(), chars[end..].iter().collect())
}

/// SHA-1 (RFC 3174) as 40 lowercase hex digits. The key must equal JavaScript's and Python's, and the engine has no hash crate.
pub fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend((data.len() as u64 * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for t in 16..80 {
            w[t] = (w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (t, wt) in w.iter().enumerate() {
            let (f, k) = match t {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wt);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// One word, as a dictionary entry: lowercase, letters and marks with at most one apostrophe part (spell.rs's WORD); None for anything else.
pub fn clean_word(w: &str) -> Option<String> {
    let w = w.trim().to_lowercase();
    let found = words_of(&w);
    (found.len() == 1 && found[0].1 == 0 && found[0].2 == w.chars().count()).then_some(w)
}

fn is_key(k: &str) -> bool {
    k.len() == 40 && k.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A saved dictionary cleaned: one word each, lowercase, no repeats, the newest `MAX_WORDS`, in the order kept.
pub fn clean_words<S: AsRef<str>>(list: &[S]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let words: Vec<String> = list.iter().filter_map(|w| clean_word(w.as_ref())).filter(|w| seen.insert(w.clone())).collect();
    words[words.len().saturating_sub(MAX_WORDS)..].to_vec()
}

/// The dialect a system language gives (nitpicky_model/dialect.py from_locale): en-GB and en-IE UK, en-CA Canada, en-AU and
/// en-NZ Australia, anything else US. "en-GB", "en_GB" and "EN-gb" are one tag.
pub fn dialect_for_locale(tag: &str) -> &'static str {
    let tag = tag.trim().to_lowercase();
    let mut parts = tag.split(['-', '_']);
    match (parts.next(), parts.next()) {
        (Some("en"), Some("gb" | "ie")) => "uk",
        (Some("en"), Some("ca")) => "ca",
        (Some("en"), Some("au" | "nz")) => "au",
        _ => "us",
    }
}

/// A saved list of dismissals cleaned: only entries with a key of 40 hex digits, once each, the newest `MAX_IGNORED`, in the order kept.
pub fn clean_ignored(list: Vec<Ignored>) -> Vec<Ignored> {
    let mut seen = BTreeSet::new();
    let kept: Vec<Ignored> = list.into_iter().filter(|i| is_key(&i.key) && seen.insert(i.key.clone())).collect();
    let skip = kept.len().saturating_sub(MAX_IGNORED);
    kept.into_iter().skip(skip).collect()
}

/// A saved dialect, or "us" for anything else.
pub fn clean_dialect(d: &str) -> String {
    if DIALECTS.contains(&d) { d.to_string() } else { "us".into() }
}

impl Memory {
    /// Cleaned: words one each, lowercase, no repeats, the newest `MAX_WORDS`; keys of 40 hex digits, the newest `MAX_IGNORED`; a known dialect.
    pub fn new<D: AsRef<str>, K: AsRef<str>>(dictionary: impl IntoIterator<Item = D>, ignored: impl IntoIterator<Item = K>, dialect: &str) -> Memory {
        fn newest(list: Vec<String>, max: usize) -> BTreeSet<String> {
            let mut seen = BTreeSet::new();
            let unique: Vec<String> = list.into_iter().filter(|w| seen.insert(w.clone())).collect();
            unique.into_iter().rev().take(max).collect()
        }
        let words = dictionary.into_iter().filter_map(|w| clean_word(w.as_ref())).collect();
        let keys = ignored.into_iter().map(|k| k.as_ref().to_string()).filter(|k| is_key(k)).collect();
        let dialect = if DIALECTS.contains(&dialect) { dialect } else { "us" };
        Memory { dictionary: newest(words, MAX_WORDS), ignored: newest(keys, MAX_IGNORED), dialect: dialect.into() }
    }

    /// From a request body's fields (the extension's `wire`): anything that isn't a list of strings is nothing.
    pub fn from_request(dictionary: &[String], ignored: &[String], dialect: Option<&str>) -> Memory {
        Memory::new(dictionary, ignored, dialect.unwrap_or("us"))
    }

    pub fn is_empty(&self) -> bool {
        self.dictionary.is_empty() && self.ignored.is_empty() && self.dialect == "us"
    }

    pub fn dictionary(&self) -> &BTreeSet<String> {
        &self.dictionary
    }

    pub fn ignored(&self) -> &BTreeSet<String> {
        &self.ignored
    }

    pub fn dialect(&self) -> &str {
        &self.dialect
    }

    /// A short number for cache keys: 0 when empty. `ignored: false` leaves the dismissals out (for what can't read them).
    pub fn hash(&self, ignored: bool) -> u64 {
        let words: Vec<&str> = self.dictionary.iter().map(String::as_str).collect();
        let keys: Vec<&str> = if ignored { self.ignored.iter().map(String::as_str).collect() } else { vec![] };
        if words.is_empty() && keys.is_empty() && self.dialect == "us" {
            return 0;
        }
        let text = format!("d:{}|i:{}|l:{}", words.join(","), keys.join(","), self.dialect);
        let mut h: u64 = 0xcbf29ce484222325;
        for b in text.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        h | 1
    }

    /// Whether replacing `original` with `replacement` changes a dictionary word: the original has one and the replacement doesn't keep it exactly
    /// (a change of case counts).
    pub fn changes_word(&self, original: &str, replacement: &str) -> bool {
        if self.dictionary.is_empty() {
            return false;
        }
        let kept: Vec<&str> = words_of(replacement).into_iter().map(|(w, _, _)| w).collect();
        words_of(original).into_iter().any(|(w, _, _)| self.dictionary.contains(&w.to_lowercase()) && !kept.contains(&w))
    }

    /// The suggestions left once the dictionary and the dismissals have had their say, on the final list, after every layer. Positions are characters.
    pub fn filter(&self, text: &str, suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
        if self.dictionary.is_empty() && self.ignored.is_empty() {
            return suggestions;
        }
        let chars: Vec<char> = text.chars().collect();
        suggestions
            .into_iter()
            .filter(|s| {
                let (a, b) = (s.start.min(chars.len()), s.end.min(chars.len()));
                let original: String = chars[a..b.max(a)].iter().collect();
                !self.changes_word(&original, &s.replacement) && !(!self.ignored.is_empty() && self.ignored.contains(&ignore_key(text, a, b.max(a), &s.replacement)))
            })
            .collect()
    }

    /// `out` (`src` after some layer's edits) with the edits that change a dictionary word undone, for the routes that answer a sentence or a
    /// merged text, not a list of suggestions. `out` itself when none does. The dismissals need the text around an edit and aren't read here.
    pub fn keep_words(&self, src: &str, out: &str) -> String {
        if self.dictionary.is_empty() || src == out {
            return out.to_string();
        }
        let edits = diff_edits(src, out, true);
        let kept: Vec<Suggestion> = self.filter_words(src, edits.clone());
        if kept.len() == edits.len() {
            out.to_string()
        } else {
            apply_suggestions(src, &kept)
        }
    }

    /// A sentence answer with its dictionary words kept: `content` and the run-on `flagged` text as `keep_words`, and the held edits that would change one dropped.
    pub fn keep_reply(&self, sentence: &str, reply: &mut Reply) {
        if self.dictionary.is_empty() {
            return;
        }
        reply.content = self.keep_words(sentence, &reply.content);
        reply.flagged = reply.flagged.take().map(|f| self.keep_words(sentence, &f));
        let chars: Vec<char> = sentence.chars().collect();
        let keeps = |e: &crate::edit::Edit| {
            let (a, b) = (e.start.min(chars.len()), e.end.min(chars.len()));
            !self.changes_word(&chars[a..b.max(a)].iter().collect::<String>(), &e.replacement)
        };
        reply.optional.retain(keeps);
        reply.maybe.retain(keeps);
    }

    fn filter_words(&self, src: &str, edits: Vec<Suggestion>) -> Vec<Suggestion> {
        Memory { ignored: BTreeSet::new(), ..self.clone() }.filter(src, edits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// shared/fixtures/dialect.json: one row per locale (Python and the JS test read the same file).
    #[test]
    fn the_locale_table_one_row_per_locale() {
        let fx: serde_json::Value = serde_json::from_str(include_str!("../../../shared/fixtures/dialect.json")).unwrap();
        let rows = fx["locales"].as_array().unwrap();
        assert!(rows.len() >= 15);
        for r in rows {
            assert_eq!(dialect_for_locale(r[0].as_str().unwrap()), r[1].as_str().unwrap(), "{r}");
        }
    }

    #[test]
    fn a_report_gets_the_sentence_the_suggestion_is_in() {
        let text = "I saw teh cat. It was big! Then we left? Yes";
        let at = |w: &str| {
            let a = text[..text.find(w).unwrap()].chars().count();
            (a, a + w.chars().count())
        };
        let (a, b) = at("teh");
        assert_eq!(sentence(text, a, b), "I saw teh cat.");
        let (a, b) = at("big");
        assert_eq!(sentence(text, a, b), "It was big!");
        let (a, b) = at("Yes");
        assert_eq!(sentence(text, a, b), "Yes", "the last one has no end mark");
        assert_eq!(sentence("one\ntwo thre\nfour", 4, 7), "two thre");
        assert_eq!(sentence("caf\u{e9} teh. Next.", 5, 8), "caf\u{e9} teh.", "characters, not bytes");
        assert_eq!(sentence("", 0, 0), "");
    }

    fn s(text: &str, word: &str, replacement: &str) -> Suggestion {
        let start = text.find(word).map(|b| text[..b].chars().count()).unwrap();
        Suggestion { start, end: start + word.chars().count(), replacement: replacement.into(), reason: "x".into(), kind: None, rule: None }
    }

    #[test]
    fn sha1_has_the_standard_vectors() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"The quick brown fox jumps over the lazy dog"), "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12");
        assert_eq!(sha1_hex("a".repeat(1000).as_bytes()), "291e9a6c66994949b57ba5e650361e98fc36b1ba");
    }

    /// The same fixture JavaScript and Python are held to (shared/fixtures/memory-keys.json).
    #[test]
    fn the_key_equals_the_fixture() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../../shared/fixtures/memory-keys.json")).unwrap();
        assert!(rows.len() >= 10);
        for r in rows {
            let text = r["text"].as_str().unwrap();
            // the fixture's positions are UTF-16 units; its texts have none past the BMP, so they are characters too
            let (start, end) = (r["start"].as_u64().unwrap() as usize, r["end"].as_u64().unwrap() as usize);
            assert_eq!(ignore_key(text, start, end, r["replacement"].as_str().unwrap()), r["key"].as_str().unwrap(), "{text}");
            assert_eq!(context(text, start, end), r["context"].as_str().unwrap(), "{text}");
        }
    }

    #[test]
    fn the_key_follows_its_context() {
        let key = |t: &str, r: &str| {
            let a = t.find("teh").unwrap();
            ignore_key(t, a, a + 3, r)
        };
        let t = "I saw teh cat on the mat today.";
        assert_ne!(key(t, "the"), key("He saw teh cat on the mat today.", "the"));
        assert_ne!(key(t, "the"), key("I saw teh cat on a mat today.", "the"));
        assert_eq!(key(t, "the"), key("I saw teh cat on the rug today.", "the"));
        assert_eq!(key("oh so then I saw teh cat", "the"), key("and so then I saw teh cat", "the"));
        assert_eq!(key(t, "the"), key("I  SAW\tteh   cat on THE mat today.", "the"));
        assert_ne!(key(t, "the"), key(t, "that"));
    }

    #[test]
    fn a_dictionary_word_is_never_changed_by_any_layer() {
        let text = "I use Kubernetes and teh cat sat, i think.";
        let m = Memory::new(["kubernetes"], [] as [&str; 0], "us");
        // crafted outputs of each layer: spelling, the real-word check, the tagger, the masked-LM, the capital rule, a joined edit
        for (layer, bad) in [("spelling", "Kubernetes's"), ("real words", "Kubernets"), ("tagger", "kubernetes"), ("masked-LM", "Kuberne tes")] {
            let got = m.filter(text, vec![s(text, "Kubernetes", bad), s(text, "teh", "the")]);
            assert_eq!(got.iter().map(|e| e.replacement.as_str()).collect::<Vec<_>>(), ["the"], "{layer}");
        }
        let joined = m.filter(text, vec![s(text, "Kubernetes and", "Kube and"), s(text, "teh", "the")]);
        assert_eq!(joined.len(), 1);
        // kept: the word stays as it is, or isn't touched
        assert_eq!(m.filter(text, vec![s(text, "Kubernetes and", "Kubernetes, and")]).len(), 1);
        assert_eq!(m.filter(text, vec![s(text, "Kubernetes", "the Kubernetes")]).len(), 1);
        assert_eq!(m.filter(text, vec![s(text, "teh", "the"), s(text, "i", "I")]).len(), 2);
        assert_eq!(Memory::new(["TEH "], [] as [&str; 0], "us").filter(text, vec![s(text, "teh", "the")]).len(), 0);
        assert_eq!(Memory::default().filter(text, vec![s(text, "teh", "the")]).len(), 1);
    }

    #[test]
    fn a_dismissed_key_is_hidden_until_its_context_changes() {
        let text = "I use Kubernetes and teh cat sat, i think.";
        let sug = s(text, "teh", "the");
        let m = Memory::new([] as [&str; 0], [ignore_key(text, sug.start, sug.end, "the")], "us");
        assert!(m.filter(text, vec![sug.clone()]).is_empty());
        let moved = "I use Kubernetes and teh dog sat, i think.";
        assert_eq!(m.filter(moved, vec![s(moved, "teh", "the")]).len(), 1, "a neighbouring word changed");
        let elsewhere = "teh cat sat on it.";
        assert_eq!(m.filter(elsewhere, vec![s(elsewhere, "teh", "the")]).len(), 1, "another sentence");
    }

    #[test]
    fn a_sentence_answer_keeps_its_dictionary_words() {
        let m = Memory::new(["kubernetes"], [] as [&str; 0], "us");
        let src = "I use Kubernetes and teh cat.";
        assert_eq!(m.keep_words(src, "I use Kubernetes and the cat."), "I use Kubernetes and the cat.");
        assert_eq!(m.keep_words(src, "I use kubernetes and the cat."), "I use Kubernetes and the cat.", "the case change goes, the other fix stays");
        assert_eq!(Memory::default().keep_words(src, "I use kubernetes and the cat."), "I use kubernetes and the cat.");
    }

    #[test]
    fn cleaning_and_hashes() {
        let m = Memory::new([" Foo", "foo", "", "bar baz", "ok", "3x"], ["ZZ", "short", "a".repeat(40).as_str()], "klingon");
        assert_eq!(m.dictionary().iter().map(String::as_str).collect::<Vec<_>>(), ["foo", "ok"]);
        assert_eq!(m.ignored().len(), 1);
        assert_eq!(m.dialect(), "us");
        assert_eq!(Memory::default().hash(true), 0);
        assert!(Memory::default().is_empty());
        let (a, b) = (Memory::new(["foo"], [] as [&str; 0], "us"), Memory::new(["foo", "bar"], [] as [&str; 0], "us"));
        assert!(a.hash(true) != 0 && a.hash(true) != b.hash(true));
        assert_eq!(b.hash(true), Memory::new(["bar", "foo"], [] as [&str; 0], "us").hash(true));
        let k = Memory::new([] as [&str; 0], ["b".repeat(40)], "us");
        assert!(k.hash(true) != 0 && k.hash(false) == 0, "the sentence route reads no dismissals");
        assert!(Memory::new([] as [&str; 0], [] as [&str; 0], "uk").hash(false) != 0);
    }
}
