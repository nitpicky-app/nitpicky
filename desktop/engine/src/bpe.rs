//! The browser model's tokenizer: a port of extension/public/bpe.js (DeBERTa's GPT-2 byte-level BPE for words already split by
//! word_split). Each word gets a leading space, GPT-2's pattern splits it, and its bytes are merged by rank. A plain instance, so
//! the run-on model's RoBERTa vocabulary can be a second one. nitpicky_model/test_bpe_parity.py (with --rust) checks it against
//! Hugging Face.
use crate::word_split::{JS_NOT_SPACE, JS_SPACE_CLASS};
use fancy_regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Model input: ids, and each piece's word index (None for [CLS]/[SEP]).
#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub ids: Vec<i64>,
    pub owners: Vec<Option<usize>>,
}

/// A text's pieces as Hugging Face's RoBERTa tokenizer gives them (no special tokens, `trim_offsets`): the ids, each piece's span in
/// characters (a leading space is outside it), and whether the piece starts a word with a space ("Ġword").
#[derive(Debug, Clone, PartialEq)]
pub struct TextPieces {
    pub ids: Vec<i64>,
    pub offsets: Vec<(usize, usize)>,
    pub lead: Vec<bool>,
}

pub struct Bpe {
    vocab: HashMap<String, i64>,
    ranks: HashMap<String, usize>,
    special: HashMap<String, i64>,
    byte_char: Vec<char>,
    piece: Regex,
    text_piece: Regex, // the same pattern with Unicode \s, as Hugging Face's byte-level pre-tokenizer has it (encode_text)
    unk: Option<i64>,
    cls: i64,
    sep: i64,
}

/// GPT-2's map from each byte to a printable character.
fn byte_chars() -> Vec<char> {
    let mut bs: Vec<u32> = (33..=126).chain(161..=172).chain(174..=255).collect();
    let mut cs = bs.clone();
    let mut n = 0;
    for b in 0..256 {
        if !bs.contains(&b) {
            bs.push(b);
            cs.push(256 + n);
            n += 1;
        }
    }
    let mut map = vec!['\0'; 256];
    for (b, c) in bs.iter().zip(&cs) {
        map[*b as usize] = char::from_u32(*c).unwrap();
    }
    map
}

impl Bpe {
    /// Like `load`, but returns the problem instead of panicking (for input from a file). `tokenizer` is a tokenizer.json.
    pub fn try_load(tokenizer: &Value) -> Result<Bpe, String> {
        let bad = |what: &str| format!("tokenizer: {what}");
        let vocab = tokenizer["model"]["vocab"].as_object().ok_or_else(|| bad("\"model.vocab\" is missing or not an object"))?;
        let vocab = vocab
            .iter()
            .map(|(k, v)| v.as_i64().map(|id| (k.clone(), id)).ok_or_else(|| bad(&format!("vocab id of {k:?} is not an integer"))))
            .collect::<Result<HashMap<_, _>, _>>()?;
        let merges = tokenizer["model"]["merges"].as_array().ok_or_else(|| bad("\"model.merges\" is missing or not a list"))?;
        let mut ranks = HashMap::new();
        for (i, m) in merges.iter().enumerate() {
            // An entry is either "a b" or ["a", "b"]; a later duplicate wins, as in the JS Map.
            let key = match m {
                Value::String(s) => s.clone(),
                Value::Array(a) => a.iter().map(|p| p.as_str()).collect::<Option<Vec<_>>>().ok_or_else(|| bad(&format!("merge {i} is not strings")))?.join(" "),
                _ => return Err(bad(&format!("merge {i} is neither a string nor a list"))),
            };
            ranks.insert(key, i);
        }
        let added = tokenizer["added_tokens"].as_array().ok_or_else(|| bad("\"added_tokens\" is missing or not a list"))?;
        let mut special = HashMap::new();
        for t in added {
            let (content, id) = (t["content"].as_str(), t["id"].as_i64());
            special.insert(content.ok_or_else(|| bad("an added token has no \"content\""))?.to_string(), id.ok_or_else(|| bad("an added token has no integer \"id\""))?);
        }
        // RoBERTa's vocabulary calls them <s> and </s>, <unk>.
        let pick = |a: &str, b: &str| special.get(a).or_else(|| special.get(b)).copied();
        let cls = pick("[CLS]", "<s>").ok_or_else(|| bad("no [CLS] or <s> token"))?;
        let sep = pick("[SEP]", "</s>").ok_or_else(|| bad("no [SEP] or </s> token"))?;
        let unk = pick("[UNK]", "<unk>");
        // GPT-2's pre-tokenizer pattern (Hugging Face's ByteLevel with use_regex), with JavaScript's \s and \S as word_split has them.
        let s = JS_SPACE_CLASS;
        let pattern = format!("'s|'t|'re|'ve|'m|'ll|'d| ?\\p{{L}}+| ?\\p{{N}}+| ?[^{s}\\p{{L}}\\p{{N}}]+|[{s}]+(?!{JS_NOT_SPACE})|[{s}]+");
        let piece = Regex::new(&pattern).map_err(|e| bad(&format!("bad piece pattern: {e}")))?;
        let text_piece = Regex::new(r"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+").map_err(|e| bad(&format!("bad piece pattern: {e}")))?;
        Ok(Bpe { vocab, ranks, special, byte_char: byte_chars(), piece, text_piece, unk, cls, sep })
    }

    pub fn load(tokenizer: &Value) -> Bpe {
        Bpe::try_load(tokenizer).unwrap_or_else(|e| panic!("{e}"))
    }

    /// One pre-tokenized piece (as byte characters) merged by rank into ids.
    // ponytail: no per-piece cache (the JS has one); add a RefCell<HashMap> if encoding speed matters.
    fn bpe(&self, piece: &str) -> Vec<i64> {
        // A piece the vocabulary lacks becomes the unknown token (none at all, which the JS would turn into null, is left out).
        self.merged(piece).iter().filter_map(|p| self.vocab.get(p).copied().or(self.unk)).collect()
    }

    /// The pieces of one pre-tokenized piece (byte characters) after the merges.
    fn merged(&self, piece: &str) -> Vec<String> {
        let mut parts: Vec<String> = piece.chars().map(String::from).collect();
        while parts.len() > 1 {
            let mut best = None;
            let mut best_rank = usize::MAX;
            for i in 0..parts.len() - 1 {
                if let Some(&r) = self.ranks.get(&format!("{} {}", parts[i], parts[i + 1])) {
                    if r < best_rank {
                        best_rank = r;
                        best = Some(i);
                    }
                }
            }
            let Some(best) = best else { break };
            let (a, b) = (parts[best].clone(), parts[best + 1].clone());
            let mut merged = Vec::with_capacity(parts.len());
            let mut i = 0;
            while i < parts.len() {
                // Merge every occurrence of the pair, left to right.
                if i + 1 < parts.len() && parts[i] == a && parts[i + 1] == b {
                    merged.push(format!("{a}{b}"));
                    i += 2;
                } else {
                    merged.push(std::mem::take(&mut parts[i]));
                    i += 1;
                }
            }
            parts = merged;
        }
        parts
    }

    /// The ids of one word: a special word ("$START") as itself, any other by BPE.
    pub fn word_ids(&self, word: &str) -> Vec<i64> {
        if let Some(&id) = self.special.get(word) {
            return vec![id];
        }
        let mut ids = Vec::new();
        // An error from the regex (never seen) ends the word.
        for m in self.piece.find_iter(&format!(" {word}")).map_while(Result::ok) {
            let mapped: String = m.as_str().bytes().map(|b| self.byte_char[b as usize]).collect();
            ids.extend(self.bpe(&mapped));
        }
        ids
    }

    /// A whole text as Hugging Face's RoBERTa tokenizer cuts it (add_prefix_space off, trim_offsets on, no special tokens): the
    /// byte-level pre-tokenizer on the text itself, each piece merged by rank, offsets in characters. A token inside a multi-byte
    /// character spans the whole character. (A literal "<mask>" in the text is plain text here, not the special token.)
    pub fn encode_text(&self, text: &str) -> TextPieces {
        const SPACE: char = '\u{120}'; // GPT-2's character for the byte 0x20
        let char_of: Vec<usize> = text.chars().enumerate().flat_map(|(c, ch)| std::iter::repeat_n(c, ch.len_utf8())).collect();
        let mut out = TextPieces { ids: Vec::new(), offsets: Vec::new(), lead: Vec::new() };
        for m in self.text_piece.find_iter(text).map_while(Result::ok) {
            let mapped: String = m.as_str().bytes().map(|b| self.byte_char[b as usize]).collect();
            let mut at = m.start(); // the byte of `text` the next token starts at
            for part in self.merged(&mapped) {
                let n = part.chars().count(); // one character per byte
                let (mut start, mut end) = (char_of[at], char_of[at + n - 1] + 1);
                let (before, after) = (part.chars().take_while(|&c| c == SPACE).count(), part.chars().rev().take_while(|&c| c == SPACE).count());
                start = (start + before).min(end);
                if after > 0 && end >= after {
                    end = (end - after).max(start);
                }
                out.ids.push(self.vocab.get(&part).copied().or(self.unk).unwrap_or(0));
                out.offsets.push((start, end));
                out.lead.push(part.starts_with(SPACE));
                at += n;
            }
        }
        out
    }

    /// The ids of a string cut as `encode_text` does (Hugging Face's `encode(add_special_tokens=False)`).
    pub fn encode_plain(&self, text: &str) -> Vec<i64> {
        self.encode_text(text).ids
    }

    /// An added token's id ("<mask>", "<pad>").
    pub fn special_id(&self, content: &str) -> Option<i64> {
        self.special.get(content).copied()
    }

    /// The ids of [CLS] / <s> and [SEP] / </s>.
    pub fn cls_sep(&self) -> (i64, i64) {
        (self.cls, self.sep)
    }

    /// Words to model input: [CLS] pieces [SEP], cut to `max_pieces` pieces in all.
    pub fn encode_typed(&self, words: &[String], max_pieces: usize) -> Encoded {
        let mut ids = vec![self.cls];
        let mut owners = vec![None];
        for (k, w) in words.iter().enumerate() {
            for id in self.word_ids(w) {
                ids.push(id);
                owners.push(Some(k));
            }
        }
        // The JS cuts to maxLength - 1 (which can drop [CLS] when maxLength is 1); a limit of 0 is an error there and acts as 1 here.
        let keep = max_pieces.saturating_sub(1);
        ids.truncate(keep);
        owners.truncate(keep);
        ids.push(self.sep);
        owners.push(None);
        Encoded { ids, owners }
    }

    /// `encode_typed` as the JSON bpe.js returns: {"ids": [...], "owners": [...]}, null owners for [CLS]/[SEP].
    pub fn encode(&self, words: &[String], max_pieces: usize) -> Value {
        let e = self.encode_typed(words, max_pieces);
        json!({"ids": e.ids, "owners": e.owners})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A byte-level vocabulary: every byte as itself, "Ġb" and "Ġa" merged; <s> </s> <mask> <pad> added.
    fn tiny() -> Bpe {
        let mut vocab: serde_json::Map<String, Value> = byte_chars().into_iter().enumerate().map(|(i, c)| (c.to_string(), json!(i))).collect();
        vocab.insert("\u{120}a".into(), json!(300));
        vocab.insert("\u{120}b".into(), json!(301));
        let added: Vec<Value> = ["<s>", "</s>", "<mask>", "<pad>"].iter().enumerate().map(|(i, c)| json!({"content": c, "id": 400 + i})).collect();
        Bpe::load(&json!({"model": {"vocab": vocab, "merges": ["\u{120} a", "\u{120} b"]}, "added_tokens": added}))
    }

    /// Hugging Face's RoBERTa offsets (trim_offsets): a word's leading space is outside it, an empty space token is (n, n), a token
    /// inside a multi-byte character spans the character.
    #[test]
    fn text_offsets_are_trimmed_like_roberta() {
        let bpe = tiny();
        let got = bpe.encode_text("a  b\n\u{e9}a");
        // "a", " " (the first of two spaces), " b" (merged), "\n", "é" (two bytes), "a"
        let spans: Vec<(usize, usize)> = got.offsets.clone();
        assert_eq!(spans, [(0, 1), (2, 2), (3, 4), (4, 5), (5, 6), (5, 6), (6, 7)]);
        assert_eq!(got.lead, [false, true, true, false, false, false, false]);
        assert_eq!(got.ids[2], 301, "\"Ġb\" is one piece");
        assert_eq!(bpe.encode_plain(" a"), [300]);
        assert_eq!(bpe.special_id("<mask>"), Some(402));
    }
}
