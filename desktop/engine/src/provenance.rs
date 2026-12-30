//! Which rule (rules.json id) made a suggestion. A port of nitpicky_model/provenance.py and the `Trace` of
//! extension/public/llm-engine.js; the three agree on the examples (shared/fixtures/rule-ids.json).
//!
//! A check is a chain of text steps. A `Trace` follows the original text through the chain and keeps, for every region some step changed,
//! the rule of the FIRST step that changed it (`marks`: start, end, rule, in the current text, in characters); a later step that touches a
//! marked region joins it. A change no step claims is the grammar model's (`DEFAULT`).
use crate::diff::changed_ranges;
use crate::edit::Edit;
use std::collections::HashMap;

pub const DEFAULT: &str = "grammar-model";

/// (a, b, c, d): `src[a..b]` became `hyp[c..d]` (characters; whitespace exact, changes side by side one group, nothing widened).
pub type Group = (usize, usize, usize, usize);

pub fn diff_groups(src: &str, hyp: &str) -> Vec<Group> {
    let tokens = |text: &str| -> (Vec<(usize, usize)>, Vec<String>) {
        let chars: Vec<char> = text.chars().collect();
        let spans = crate::edits::tokens(text);
        let words = spans.iter().map(|&(x, y)| chars[x..y].iter().collect::<String>()).collect();
        (spans, words)
    };
    let ((a, aw), (b, bw)) = (tokens(src), tokens(hyp));
    let (alen, blen) = (src.chars().count(), hyp.chars().count());
    let a_off = |i: usize| if i < a.len() { a[i].0 } else { alen };
    let b_off = |j: usize| if j < b.len() { b[j].0 } else { blen };
    let mut out: Vec<Group> = Vec::new();
    for (i1, i2, j1, j2) in changed_ranges(&aw, &bw) {
        let g = (a_off(i1), a_off(i2), b_off(j1), b_off(j2));
        match out.last_mut() {
            Some(last) if last.1 == g.0 => {
                last.1 = g.1;
                last.3 = g.3;
            }
            _ => out.push(g),
        }
    }
    out
}

/// A Trace of one text through the steps that change it.
pub struct Trace {
    src: String,
    text: String,
    marks: Vec<(usize, usize, String)>,
}

impl Trace {
    pub fn new(text: &str) -> Trace {
        Trace { src: text.to_string(), text: text.to_string(), marks: Vec::new() }
    }

    fn shift(&mut self, next: &str, groups: Vec<(Group, String)>) {
        // items: (start, end, rule, the group if it is one); sorted by (start, end), as the Python's
        let mut items: Vec<(usize, usize, String, Option<Group>)> = self.marks.iter().map(|(s, e, r)| (*s, *e, r.clone(), None)).collect();
        items.extend(groups.into_iter().map(|(g, r)| (g.0, g.1, r, Some(g))));
        items.sort_by_key(|i| (i.0, i.1));
        let mut clusters: Vec<(usize, usize, Vec<usize>)> = Vec::new();
        for (n, it) in items.iter().enumerate() {
            match clusters.last_mut() {
                Some(last) if it.0 <= last.1 => {
                    last.1 = last.1.max(it.1);
                    last.2.push(n);
                }
                _ => clusters.push((it.0, it.1, vec![n])),
            }
        }
        let (mut out, mut delta) = (Vec::new(), 0isize);
        for (a, b, members) in clusters {
            let grown: isize = members.iter().filter_map(|&n| items[n].3).map(|g| (g.3 as isize - g.2 as isize) - (g.1 as isize - g.0 as isize)).sum();
            let rule = members.iter().find(|&&n| items[n].3.is_none()).unwrap_or(&members[0]);
            out.push(((a as isize + delta) as usize, (b as isize + delta + grown) as usize, items[*rule].2.clone()));
            delta += grown;
        }
        self.marks = out;
        self.text = next.to_string();
    }

    /// The text became `next`, by this rule (None: no rule claims it).
    pub fn step(&mut self, next: &str, rule: Option<&str>) {
        if next != self.text {
            let groups = diff_groups(&self.text, next).into_iter().map(|g| (g, rule.unwrap_or(DEFAULT).to_string())).collect();
            self.shift(next, groups);
        }
    }

    /// `edits` on the current text, applied together, each with its rule (by its (start, end) in `rules`; else the grammar model's).
    pub fn edits(&mut self, edits: &[Edit], rules: &HashMap<(usize, usize), &str>) {
        let mut sorted: Vec<&Edit> = edits.iter().collect();
        sorted.sort_by_key(|e| e.start);
        let chars: Vec<char> = self.text.chars().collect();
        let (mut out, mut at, mut delta, mut groups) = (String::new(), 0usize, 0isize, Vec::new());
        for e in sorted {
            out.extend(&chars[at..e.start]);
            out.push_str(&e.replacement);
            let c = (e.start as isize + delta) as usize;
            groups.push(((e.start, e.end, c, c + e.replacement.chars().count()), rules.get(&(e.start, e.end)).copied().unwrap_or(DEFAULT).to_string()));
            delta += e.replacement.chars().count() as isize - (e.end - e.start) as isize;
            at = e.end;
        }
        out.extend(&chars[at..]);
        self.shift(&out, groups);
    }

    /// (start, end, rule): each change from the first text to the current one, with its rule.
    pub fn owners(&self) -> Vec<Owner> {
        diff_groups(&self.src, &self.text)
            .into_iter()
            .map(|(a, b, c, d)| {
                // a word that goes leaves a space, which may be on the mark's other side
                let near = usize::from(c == d);
                // a word the table took away beside another fix ("reevrt back" -> "revert back" -> "revert"): one change, the table's
                let gone = self.marks.iter().find(|(s, e, r)| r == "phrases" && s == e && c <= *s && *s <= d + 1);
                let rule = gone.or_else(|| self.marks.iter().find(|(s, e, _)| *s <= d && c <= *e)).or_else(|| self.marks.iter().find(|(s, e, _)| *s <= d + near && c <= *e + near)).map_or(DEFAULT, |m| m.2.as_str());
                Owner(a, b, rule.to_string())
            })
            .collect()
    }
}

/// One owner: the change at characters `0..1` of the first text, and the rule that made it. Serialized as `[start, end, rule]`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Owner(pub usize, pub usize, pub String);

/// The rule of the first owner inside `start..end` (else of the first it overlaps: a word that goes takes the space before it or the one after): how a
/// suggestion (a widened diff of the same texts) finds its rule.
pub fn rule_of(owners: &[Owner], start: usize, end: usize) -> &str {
    owners.iter().find(|o| start <= o.0 && o.1 <= end).or_else(|| owners.iter().find(|o| start < o.1 && o.0 < end)).map_or(DEFAULT, |o| o.2.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trace_keeps_the_first_rule_of_a_region() {
        let mut t = Trace::new("teh cat sat on mat");
        t.step("the cat sat on mat", Some("spelling"));
        t.step("The cat sat on mat", Some("capitals")); // touches the spelling mark: it keeps its rule
        t.step("The cat sat on the mat", Some("missing-words"));
        assert_eq!(t.owners(), vec![Owner(0, 3, "spelling".into()), Owner(15, 15, "missing-words".into())]);
    }

    #[test]
    fn a_table_fix_that_takes_in_a_spelling_fix_is_the_tables() {
        let mut t = Trace::new("Please reevrt back to me");
        t.step("Please revert back to me", Some("spelling"));
        t.step("Please revert to me", Some("phrases"));
        assert_eq!(t.owners(), vec![Owner(7, 18, "phrases".into())]);
    }

    #[test]
    fn edits_made_together_and_a_change_nobody_claims() {
        let mut t = Trace::new("I dont know hes here  now");
        let edits = [Edit { start: 2, end: 6, replacement: "don't".into() }, Edit { start: 12, end: 15, replacement: "he's".into() }];
        let rules = HashMap::from([((2, 6), "contractions"), ((12, 15), "contractions")]);
        t.edits(&edits, &rules);
        t.step("I don't know he's here now", None); // the doubled space goes: nobody's rule
        let owners = t.owners();
        assert_eq!(owners.iter().map(|o| o.2.as_str()).collect::<Vec<_>>(), ["contractions", "contractions", "grammar-model"]);
        assert_eq!(owners.iter().map(|o| (o.0, o.1)).collect::<Vec<_>>(), [(2, 6), (12, 15), (20, 22)]);
        assert_eq!(rule_of(&owners, 0, 6), "contractions");
        assert_eq!(rule_of(&owners, 19, 23), DEFAULT);
    }
}
