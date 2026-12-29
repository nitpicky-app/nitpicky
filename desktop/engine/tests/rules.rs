//! Every desktop rule's example, on and off, through the Rust engine, against extension/public/rules.json (whose on / off the
//! Python reference wrote: nitpicky_eval/rules_examples.py). Each example is run as the Python reference ran it: the file's `isolate` rules off in
//! both runs, `fed` (a main-model proposal fed in place of the model's own: the careful stage's merge takes it), `tier: "thorough"` (the large
//! model's merge). Needs data/onnx/se2-heads (Standard's folder, not in git); skipped without it. The Thorough rule also needs data/onnx/large-g22.
//!
//! Also: one switch changes the same rule's example only (a rule's other examples hold with it off), and overrides naming unknown ids are ignored.
use nitpicky_engine::edits::{apply_suggestions, suggestions_owned, Suggestion, HELD_REASON};
use nitpicky_engine::{Checker, Grammar, RuleSet};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), PathBuf::from)
}

fn rules_json() -> Vec<Value> {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension/public/rules.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap().as_array().unwrap().clone()
}

fn folder() -> Option<PathBuf> {
    let dir = root().join("data/onnx/se2-heads");
    if dir.join("gap.f16.onnx").exists() {
        Some(dir)
    } else {
        eprintln!("SKIP: {} missing", dir.display());
        None
    }
}

/// Standard's folder with the thorough model in `large/` (hard links), for the rule that only Thorough has. The fp32 model (the reference's): the
/// shipped int8 one (`model.int8-heads.onnx`) does not propose the example's \"doing\" -> \"done\".
fn thorough_folder(dir: &Path) -> Option<PathBuf> {
    let large = root().join("data/onnx/large-g22/model.onnx");
    if !large.exists() {
        eprintln!("SKIP thorough: {} missing", large.display());
        return None;
    }
    let tmp = std::env::temp_dir().join(format!("nitpicky-rules-thorough-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("large")).unwrap();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (from, to) = (entry.path(), tmp.join(entry.file_name()));
        std::fs::hard_link(&from, &to).or_else(|_| std::fs::copy(&from, &to).map(|_| ())).unwrap();
    }
    let to = tmp.join("large/model.onnx");
    std::fs::hard_link(&large, &to).or_else(|_| std::fs::copy(&large, &to).map(|_| ())).unwrap();
    Some(tmp)
}

fn text_of(v: &Value) -> String {
    v.as_str().unwrap().to_string()
}

/// The final text of a check: its suggestions applied, but not the held ones. The run-on flags are applied here (the app shows them quietly and never
/// applies them by itself): rules.json's examples show them applied, as the reference's `sentence_stage` writes them.
fn applied(text: &str, got: &[Suggestion]) -> String {
    let live: Vec<Suggestion> = got.iter().filter(|e| e.reason != HELD_REASON).cloned().collect();
    apply_suggestions(text, &live)
}

/// The overrides of one run: the example's `isolate` rules off, the rule `id` on or off.
fn overrides(rule: &Value, on: bool) -> RuleSet {
    let id = rule["id"].as_str().unwrap();
    let mut pairs: Vec<(&str, bool)> = rule["example"]["isolate"].as_array().into_iter().flatten().map(|j| (j.as_str().unwrap(), false)).collect();
    pairs.push((id, on));
    RuleSet::new(pairs)
}

/// One run of the rule's example. `fed`: the proposal stands in for the model's answer to the (single-sentence) text, as the careful stage's merge reads it.
/// The final text, and the rule ids of what made it (sorted, each once): those of the suggestions, or for a fed proposal (one merge and the text stage,
/// not a check) those of the merge's and the stage's own owners.
fn run(checker: &mut Checker, grammar_for_fed: Option<&mut Grammar>, text: &str, fed: Option<&str>, rules: &RuleSet) -> (String, Vec<String>) {
    let sorted = |mut ids: Vec<String>| {
        ids.sort();
        ids.dedup();
        ids
    };
    match (fed, grammar_for_fed) {
        (Some(fed), Some(grammar)) => {
            grammar.set_ruleset(rules);
            grammar.set_after_stop(false);
            let caps = text.chars().any(char::is_uppercase);
            let merged = grammar.merge_careful_reply(text, fed, &[], caps, text).unwrap();
            let sw = rules.sw();
            let found = suggestions_owned(text, &merged.content, &sw, &merged.owners);
            let once = apply_suggestions(text, &found);
            let (done, _, owners) = grammar.text_stage_traced(text, &once, true);
            let ids = found.iter().filter_map(|e| e.rule.clone()).chain(owners.into_iter().map(|o| o.2)).collect();
            (done, sorted(ids))
        }
        _ => {
            let got = checker.check(text, &[], rules).unwrap().suggestions;
            (applied(text, &got), sorted(got.iter().filter_map(|e| e.rule.clone()).collect()))
        }
    }
}

#[test]
fn every_desktop_rules_example_holds_on_and_off() {
    let Some(dir) = folder() else { return };
    let rules = rules_json();
    let thorough = thorough_folder(&dir);
    let mut standard = Checker::new(Grammar::load(&dir, 2).unwrap());
    let mut fed_grammar = Grammar::load(&dir, 2).unwrap();
    let mut thorough_checker = thorough.as_ref().map(|t| Checker::thorough(Grammar::load(t, 2).unwrap()).unwrap());
    let ids = serde_json::from_str::<Value>(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shared/fixtures/rule-ids.json")).unwrap()).unwrap();
    let (mut passed, mut total, mut failures, mut id_passed, mut id_total) = (0, 0, Vec::new(), 0, 0);
    for rule in rules.iter().filter(|r| r["apps"].as_array().unwrap().iter().any(|a| a == "desktop")) {
        let (id, ex) = (rule["id"].as_str().unwrap(), &rule["example"]);
        let (text, fed) = (text_of(&ex["text"]), ex["fed"].as_str());
        for (on, want) in [(true, text_of(&ex["on"])), (false, text_of(&ex["off"]))] {
            let set = overrides(rule, on);
            let (got, got_ids) = if ex["tier"] == "thorough" {
                let Some(c) = thorough_checker.as_mut() else { continue };
                run(c, None, &text, fed, &set)
            } else {
                run(&mut standard, Some(&mut fed_grammar), &text, fed, &set)
            };
            // The rule ids of the on-run's suggestions are the Python reference's (fixtures/rule-ids.json; the Thorough example has none)
            if on && ex["tier"] != "thorough" {
                let want_ids: Vec<&str> = ids[id]["desk"]["rules"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
                id_total += 1;
                if got_ids == want_ids {
                    id_passed += 1;
                } else {
                    failures.push(format!("{id}: rule ids {got_ids:?}, the reference's {want_ids:?}"));
                }
            }
            total += 1;
            if got == want {
                passed += 1;
            } else {
                failures.push(format!("{id} {}: wanted {want:?}, got {got:?}", if on { "on" } else { "off" }));
            }
        }
    }
    eprintln!("rule examples through Rust: {passed} of {total} pass (on and off); rule ids {id_passed} of {id_total} are the reference's");
    assert!(failures.is_empty(), "{passed} of {total} pass; failing:\n{}", failures.join("\n"));
    if let Some(t) = thorough {
        let _ = std::fs::remove_dir_all(t);
    }
}

/// The same checker, the same text, asked under other overrides, never serves what the others made (its caches key on
/// the rules); and turning back gives the first answer again.
#[test]
fn a_checker_never_serves_an_answer_made_under_other_rules() {
    let Some(dir) = folder() else { return };
    let mut checker = Checker::new(Grammar::load(&dir, 2).unwrap());
    let text = "but also I would like to say sorry. The kid was mischievious.";
    let none = RuleSet::default();
    let cap_off = RuleSet::new([("cap1", false)]);
    let spell_off = RuleSet::new([("spelling", false)]);
    let a = applied(text, &checker.check(text, &[], &none).unwrap().suggestions);
    assert!(a.starts_with("But also") && a.contains("mischievous"), "{a}");
    let b = applied(text, &checker.check(text, &[], &cap_off).unwrap().suggestions);
    assert!(b.starts_with("but also") && b.contains("mischievous"), "{b}");
    let c = applied(text, &checker.check(text, &[], &spell_off).unwrap().suggestions);
    assert!(c.starts_with("But also") && c.contains("mischievious"), "{c}");
    assert_eq!(applied(text, &checker.check(text, &[], &none).unwrap().suggestions), a, "back to the defaults: the first answer");
    // an unknown id, a non-bool, and an override equal to the default are no overrides at all (the same cache key: no model call more)
    let asked = checker.asked();
    let same = RuleSet::new([("no-such-rule", false), ("cap1", true)]);
    assert_eq!(applied(text, &checker.check(text, &[], &same).unwrap().suggestions), a);
    assert_eq!(checker.asked(), asked, "an unknown id changes nothing, not even the cache");
}
