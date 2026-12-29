//! The tagger's pure logic: a port of extension/public/tagger-core.js. Applies GECToR labels to words and maps the result back
//! onto the writer's own text as span edits. nitpicky_model/test_tagger_parity.py (with --rust) holds it to nitpicky_model/tagger.py.
//! Positions are in characters (Unicode scalar values), as Python's are.
use crate::diff::changed_ranges;
use crate::word_split::js_space;
use std::collections::HashMap;

pub use crate::edit::Edit;

/// `^(?:[.,!?;:%)\]}]|'s|'re|'ve|'ll|'d|'m|n't)$` with JS's /i, which folds ASCII only.
fn no_space_before(t: &str) -> bool {
    matches!(t, "." | "," | "!" | "?" | ";" | ":" | "%" | ")" | "]" | "}")
        || ["'s", "'re", "'ve", "'ll", "'d", "'m", "n't"].iter().any(|c| t.eq_ignore_ascii_case(c))
}

fn no_space_after(t: &str) -> bool {
    matches!(t, "(" | "[" | "{" | "$")
}

/// Tokens back into text, attaching punctuation and contractions the way people type them.
pub fn join(tokens: &[String]) -> String {
    let mut out = String::new();
    for t in tokens {
        if !out.is_empty() && !no_space_before(t) && !no_space_after(out.rsplit(' ').next().unwrap_or("")) {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

/// Python's str.capitalize as the JS writes it: first character upper, the rest lower ("iPhone" -> "Iphone").
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars.as_str().to_lowercase().chars()).collect(),
        None => String::new(),
    }
}

/// gector's load_verb_dict: lines "go_went:VB_VBD"; the first line for each word and form pair wins.
pub struct VerbDecoder {
    decode: HashMap<String, String>,
}

impl VerbDecoder {
    /// gector's verb-form-vocab.txt; a malformed line (where the JS throws) is an error.
    pub fn try_from_text(text: &str) -> Result<VerbDecoder, String> {
        let mut decode = HashMap::new();
        for (n, line) in text.split('\n').enumerate() {
            if line.trim_matches(js_space).is_empty() {
                continue;
            }
            let bad = || format!("verb forms line {}: {line:?} is not word_form:TAG_TAG", n + 1);
            let mut parts = line.split(':');
            let words = parts.next().unwrap_or("");
            let tags = parts.next().ok_or_else(bad)?;
            let mut w = words.split('_');
            let (word1, word2) = (w.next().unwrap_or(""), w.next().unwrap_or("")); // a missing form decodes to nothing, as JS undefined
            let mut t = tags.split('_');
            let (tag1, tag2) = (t.next().unwrap_or(""), t.next().ok_or_else(bad)?);
            decode.entry(format!("{word1}_{tag1}_{}", tag2.trim_matches(js_space))).or_insert_with(|| word2.to_string());
        }
        Ok(VerbDecoder { decode })
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.decode.get(key).map(String::as_str)
    }
}

/// gector's g_transform_processer. None (or an empty word) means the token stays as it is.
pub fn transform(token: &str, label: &str, decode: &VerbDecoder) -> Option<String> {
    Some(match label {
        "$TRANSFORM_CASE_LOWER" => token.to_lowercase(),
        "$TRANSFORM_CASE_UPPER" => token.to_uppercase(),
        "$TRANSFORM_CASE_CAPITAL" => capitalize(token),
        "$TRANSFORM_CASE_CAPITAL_1" => match token.chars().next() {
            Some(first) if token.chars().nth(1).is_some() => format!("{first}{}", capitalize(&token[first.len_utf8()..])),
            _ => token.to_string(),
        },
        "$TRANSFORM_AGREEMENT_PLURAL" => format!("{token}s"),
        "$TRANSFORM_AGREEMENT_SINGULAR" => {
            let mut s = token.chars();
            s.next_back();
            s.as_str().to_string()
        }
        "$TRANSFORM_SPLIT_HYPHEN" => token.replace('-', " "),
        _ => {
            let form: String = label.chars().skip("$TRANSFORM_VERB_".len()).collect();
            return decode.get(&format!("{token}_{form}")).map(String::from);
        }
    })
}

/// One pass of labels over (text, origin) tokens. $SPELL and $SPLIT (a dictionary label the shipped model doesn't have) keep the word.
pub fn apply_labels(tokens: &[(String, Option<usize>)], labels: &[String], decode: &VerbDecoder) -> Vec<(String, Option<usize>)> {
    let mut out = Vec::new();
    let mut skip = false;
    for (k, (text, origin)) in tokens.iter().enumerate() {
        if skip {
            skip = false;
            continue;
        }
        let label = labels.get(k).map_or("$KEEP", String::as_str);
        let keep = matches!(label, "$KEEP" | "<PAD>" | "<OOV>" | "$SPELL" | "$SPLIT");
        if keep || (text == "$START" && !label.starts_with("$APPEND_")) {
            out.push((text.clone(), *origin));
        } else if let Some(added) = label.strip_prefix("$APPEND_") {
            out.push((text.clone(), *origin));
            out.push((added.to_string(), None));
        } else if let Some(word) = label.strip_prefix("$REPLACE_") {
            // "rely the parents": the model adds "on" and also turns "the" into "on"; the added one is enough
            let twice = out.last().is_some_and(|(w, o): &(String, Option<usize>)| w == word && o.is_none());
            out.push((if twice { text.clone() } else { word.to_string() }, *origin));
        } else if label == "$DELETE" {
            // dropped
        } else if label.starts_with("$TRANSFORM_") {
            let new = transform(text, label, decode).filter(|s| !s.is_empty()).unwrap_or_else(|| text.clone());
            out.push((new, *origin));
        } else if (label == "$MERGE_SPACE" || label == "$MERGE_HYPHEN") && k + 1 < tokens.len() {
            let hyphen = if label == "$MERGE_HYPHEN" { "-" } else { "" };
            out.push((format!("{text}{hyphen}{}", tokens[k + 1].0), *origin));
            skip = true;
        } else {
            out.push((text.clone(), *origin));
        }
    }
    out
}

/// Span edits on `source` that turn its words into `final_tokens`. `words` are (text, start, end) with character positions in source.
pub fn edits_between(source: &str, words: &[(String, usize, usize)], final_tokens: &[String]) -> Vec<Edit> {
    let src: Vec<char> = source.chars().collect();
    let space_at = |i: usize| src.get(i) == Some(&' ');
    let a: Vec<&str> = words.iter().map(|w| w.0.as_str()).collect();
    let b: Vec<&str> = final_tokens.iter().map(String::as_str).collect();
    let mut edits = Vec::new();
    for (i1, i2, j1, j2) in changed_ranges(&a, &b) {
        let mut replacement = join(&final_tokens[j1..j2]);
        if i1 == i2 && j2 - j1 == 1 && b[j1] == "-" && i1 > 0 && i1 < a.len() {
            // a compound's hyphen: "long term" -> "long-term"
            edits.push(Edit { start: words[i1 - 1].2, end: words[i1].1, replacement: "-".into() });
            continue;
        }
        let (mut start, mut end);
        if i1 < i2 {
            start = words[i1].1;
            end = words[i2 - 1].2;
            // "we" -> ". We" when a run-on is split: take the space before, so it reads "idea. We".
            if !replacement.is_empty() && no_space_before(b[j1]) && start > 0 && space_at(start - 1) {
                start -= 1;
            // one that starts on an attached token ("'s", "n't", a comma) and opens with a spaced word keeps the space: not "childrenwere"
            } else if !replacement.is_empty() && no_space_before(a[i1]) && !no_space_before(b[j1]) && start > 0 && !space_at(start - 1) {
                replacement.insert(0, ' ');
            }
        } else {
            start = if i1 > 0 { words[i1 - 1].2 } else { words.first().map_or(0, |w| w.1) };
            end = start;
            // A plural possessive's apostrophe joins its word ("students" -> "students'"), not "students '" (tagger.py).
            let possessive = i1 > 0 && b[j1] == "'" && a[i1 - 1].ends_with(['s', 'S']);
            if i1 > 0 && !replacement.is_empty() && !no_space_before(b[j1]) && !possessive {
                replacement.insert(0, ' ');
            } else if i1 == 0 && !replacement.is_empty() {
                replacement.push(' ');
            }
        }
        if i1 < i2 && replacement.is_empty() {
            // a deletion: also take the space before it, so no double space is left
            if start > 0 && space_at(start - 1) {
                start -= 1;
            // The space after goes only at the very start: deleting an attached comma ("remember, that") keeps the space after it.
            } else if start == 0 && end < src.len() && space_at(end) {
                end += 1;
            }
        }
        edits.push(Edit { start, end, replacement });
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(source: &str) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        let mut at = 0;
        for w in source.split(' ') {
            let n = w.chars().count();
            out.push((w.to_string(), at, at + n));
            at += n + 1;
        }
        out
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn labels_and_verbs() {
        let decode = VerbDecoder::try_from_text("go_went:VB_VBD\ngo_gone:VB_VBD\r\n\n  \nbe:VB_VBZ\n").unwrap();
        let tokens: Vec<_> = ["$START", "i", "go", "long", "term", "ok", "x"].iter().enumerate().map(|(k, t)| (t.to_string(), Some(k))).collect();
        let labels = strs(&["$DELETE", "$TRANSFORM_CASE_UPPER", "$TRANSFORM_VERB_VB_VBD", "$MERGE_HYPHEN", "$APPEND_,", "$TRANSFORM_AGREEMENT_SINGULAR"]);
        let got: Vec<_> = apply_labels(&tokens, &labels, &decode).into_iter().map(|(t, _)| t).collect();
        assert_eq!(got, strs(&["$START", "I", "went", "long-term", "o", "x"]));
        // A missing verb form, an empty result and a merge at the end all keep the word.
        let one: Vec<_> = ["be", "a", "z"].iter().map(|t| (t.to_string(), None)).collect();
        let labels = strs(&["$TRANSFORM_VERB_VB_VBZ", "$TRANSFORM_AGREEMENT_SINGULAR", "$MERGE_SPACE"]);
        let got: Vec<_> = apply_labels(&one, &labels, &decode).into_iter().map(|(t, _)| t).collect();
        assert_eq!(got, strs(&["be", "a", "z"]));
        // A word just added is not written a second time over the next one: "rely on the", never "rely on on".
        let one: Vec<_> = ["rely", "the", "parents"].iter().enumerate().map(|(k, t)| (t.to_string(), Some(k))).collect();
        let got: Vec<_> = apply_labels(&one, &strs(&["$APPEND_on", "$REPLACE_on"]), &decode).into_iter().map(|(t, _)| t).collect();
        assert_eq!(got, strs(&["rely", "on", "the", "parents"]));
        assert!(VerbDecoder::try_from_text("go_went\n").is_err());
        assert_eq!(transform("iPhone", "$TRANSFORM_CASE_CAPITAL_1", &decode).unwrap(), "iPhone");
        assert_eq!(transform("éCOLE", "$TRANSFORM_CASE_CAPITAL", &decode).unwrap(), "École");
    }

    #[test]
    fn edits_on_the_source() {
        let e = |s: usize, n: usize, r: &str| Edit { start: s, end: n, replacement: r.into() };
        let src = "we had a idea we left";
        let got = edits_between(src, &words(src), &strs(&["We", "had", "an", "idea", ".", "We", "left"]));
        assert_eq!(got, vec![e(0, 2, "We"), e(7, 8, "an"), e(13, 16, ". We")]);
        let src = "the students books , long term";
        let got = edits_between(src, &words(src), &strs(&["the", "students", "'", "books", "long", "-", "term"]));
        assert_eq!(got, vec![e(12, 12, "'"), e(18, 20, ""), e(25, 26, "-")]);
        let src = "é so ok";
        assert_eq!(edits_between(src, &words(src), &strs(&["so", "ok"])), vec![e(0, 2, "")]);
        // a change that starts on an attached token keeps the space a spaced word needs: not "childrenwere"
        let w = |list: &[(&str, usize, usize)]| list.iter().map(|&(t, a, b)| (t.to_string(), a, b)).collect::<Vec<_>>();
        let got = edits_between("The children's are here", &w(&[("The", 0, 3), ("children", 4, 12), ("'s", 12, 14), ("are", 15, 18), ("here", 19, 23)]),
            &strs(&["The", "children", "were", "here"]));
        assert_eq!(got, vec![e(12, 18, " were")]);
        assert_eq!(edits_between("they's", &w(&[("they", 0, 4), ("'s", 4, 6)]), &strs(&["they", "'re"])), vec![e(4, 6, "'re")]);
    }
}
