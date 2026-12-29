//! Splits text into words as the tagger's spaCy tokenizer does: a port of extension/public/word-split.js, which keeps spaCy's
//! documented algorithm and reads its rules from extension/public/tokenizer-rules.json. nitpicky_model/test_wordsplit_parity.py
//! (with --rust) checks it against spaCy itself.
use fancy_regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::collections::HashMap;

/// JavaScript's `\S` (not `\s`): Rust's `\S` differs on U+0085 and U+FEFF, and the url rule uses `\S`.
pub(crate) const JS_NOT_SPACE: &str = "[^\\t\\n\\x0B\\f\\r \\u{A0}\\u{1680}\\u{2000}-\\u{200A}\\u{2028}\\u{2029}\\u{202F}\\u{205F}\\u{3000}\\u{FEFF}]";
/// The inside of JavaScript's `\s` as a class body (shared with bpe.rs).
pub(crate) const JS_SPACE_CLASS: &str = "\\t\\n\\x0B\\f\\r \\u{A0}\\u{1680}\\u{2000}-\\u{200A}\\u{2028}\\u{2029}\\u{202F}\\u{205F}\\u{3000}\\u{FEFF}";

/// JavaScript's `\s`, which splits the text into chunks before the rules apply (and what JS `trim` removes).
pub(crate) fn js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}'
        | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

pub struct WordSplit {
    rules: HashMap<String, Vec<String>>,
    prefix: Regex,
    suffix: Regex,
    infix: Regex,
    url: Regex,
}

impl WordSplit {
    /// Like `load`, but returns the problem instead of panicking (for input from a file).
    pub fn try_load(rules: &Value) -> Result<WordSplit, String> {
        let text = |key: &str| rules[key].as_str().ok_or_else(|| format!("tokenizer rules: \"{key}\" is missing or not a string"));
        let re = |key: &str, src: &str| {
            // The backtracking limit is raised because the rules are long; a pattern that still hits it counts as no match.
            RegexBuilder::new(src).backtrack_limit(100_000_000).build().map_err(|e| format!("tokenizer rules: bad \"{key}\" pattern: {e}"))
        };
        let special = rules["rules"].as_object().ok_or("tokenizer rules: \"rules\" is missing or not an object")?;
        let mut table = HashMap::new();
        for (k, v) in special {
            let pieces = v.as_array().and_then(|a| a.iter().map(|p| p.as_str().map(String::from)).collect::<Option<Vec<_>>>());
            table.insert(k.clone(), pieces.ok_or_else(|| format!("tokenizer rules: special case {k:?} is not a list of strings"))?);
        }
        Ok(WordSplit {
            rules: table,
            prefix: re("prefix", text("prefix")?)?,
            suffix: re("suffix", text("suffix")?)?,
            infix: re("infix", text("infix")?)?,
            url: re("url", &text("url")?.replace("\\S", JS_NOT_SPACE))?,
        })
    }

    pub fn load(rules: &Value) -> WordSplit {
        WordSplit::try_load(rules).unwrap_or_else(|e| panic!("{e}"))
    }

    /// First match of an anchored-by-pattern regex; an error (backtracking limit) counts as no match.
    fn find<'a>(re: &Regex, s: &'a str) -> Option<(usize, &'a str)> {
        re.find(s).ok().flatten().map(|m| (m.start(), m.as_str()))
    }

    /// One whitespace-free chunk into its pieces, as spaCy's tokenizer pseudo-code does.
    pub fn split_chunk(&self, chunk: &str) -> Vec<String> {
        let mut tokens: Vec<String> = Vec::new();
        let mut suffixes: Vec<String> = Vec::new();
        let special = |s: &str| self.rules.get(s);
        let mut sub = chunk;
        // A block, not the JS's `while`: that loop never runs twice (every path breaks or empties the string).
        'chunk: {
            if sub.is_empty() {
                break 'chunk;
            }
            if let Some(r) = special(sub) {
                tokens.extend(r.iter().cloned());
                break 'chunk;
            }
            let mut stop = false;
            loop {
                let p = Self::find(&self.prefix, sub);
                if p.is_none() && Self::find(&self.suffix, sub).is_none() {
                    break;
                }
                if let Some(r) = special(sub) {
                    tokens.extend(r.iter().cloned());
                    sub = "";
                    stop = true;
                    break;
                }
                if let Some((at, m)) = p {
                    let split = at + m.len();
                    tokens.push(sub[..split].to_string());
                    sub = &sub[split..];
                    if special(sub).is_some() {
                        continue;
                    }
                }
                if let Some((at, _)) = Self::find(&self.suffix, sub) {
                    suffixes.push(sub[at..].to_string());
                    sub = &sub[..at];
                }
            }
            if stop || sub.is_empty() {
                break 'chunk;
            }
            if Self::find(&self.url, sub).is_some() {
                tokens.push(sub.to_string());
            } else if let Some(r) = special(sub) {
                tokens.extend(r.iter().cloned());
            } else {
                let mut offset = 0;
                let mut any = false;
                for m in self.infix.find_iter(sub).filter_map(Result::ok) {
                    any = true;
                    if offset == 0 && m.start() == 0 {
                        continue;
                    }
                    tokens.push(sub[offset..m.start()].to_string());
                    tokens.push(m.as_str().to_string());
                    offset = m.end();
                }
                if !any {
                    tokens.push(sub.to_string());
                } else if offset < sub.len() {
                    tokens.push(sub[offset..].to_string());
                }
            }
        }
        suffixes.reverse();
        tokens.extend(suffixes);
        tokens.retain(|t| !t.is_empty());
        self.rejoin(tokens)
    }

    /// spaCy's last step: a special case that affix splitting broke apart (":)" from "time:)", "St." from "Minneapolis/St.", "''")
    /// is put back together, longest first.
    fn rejoin(&self, tokens: Vec<String>) -> Vec<String> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            let mut matched = false;
            for j in (i + 2..=tokens.len().min(i + 6)).rev() {
                if let Some(r) = self.rules.get(&tokens[i..j].concat()) {
                    out.extend(r.iter().cloned());
                    i = j;
                    matched = true;
                    break;
                }
            }
            if !matched {
                out.push(tokens[i].clone());
                i += 1;
            }
        }
        out
    }

    /// Words with their positions in the text, in characters: (word, start, end), like Tagger.words in nitpicky_model/tagger.py.
    pub fn words(&self, text: &str) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        // (byte, char) of the last position converted; positions only move forward, so each character is counted once.
        let mut seen = (0usize, 0usize);
        let mut chars_at = |byte: usize| {
            seen.1 += text[seen.0..byte].chars().count();
            seen.0 = byte;
            seen.1
        };
        let mut chunk_start = None;
        let ends = text.char_indices().map(|(i, c)| (i, js_space(c))).chain(std::iter::once((text.len(), true)));
        for (i, space) in ends {
            match (chunk_start, space) {
                (None, false) => chunk_start = Some(i),
                (Some(s), true) => {
                    chunk_start = None;
                    let mut at = s;
                    for piece in self.split_chunk(&text[s..i]) {
                        // A piece not found (never seen in the tests) is placed at the cursor rather than at -1 as the JS does.
                        let start = text[at..].find(&piece).map_or(at, |k| at + k);
                        at = start + piece.len();
                        let from = chars_at(start);
                        out.push((piece, from, chars_at(at)));
                    }
                }
                _ => {}
            }
        }
        out
    }
}
