//! Opt-in sharing ("Share suggestions to help improve Nitpicky"). Rust only says what happened: when the writer accepts or dismisses a suggestion and sharing
//! is on, the `feedback` event carries the sentence, the words, the suggestion, the rule and the model to the overlay page (ui/feedback.ts), which masks
//! it, sends it and keeps the list "See what's been sent" shows (extension/public/feedback.js is the one place that does both: this app has no HTTP
//! client, and the pages may reach the feedback server only because tauri.conf.json's connect-src names it). The list is a JSON file beside the settings.

use crate::settings::Settings;
use nitpicky_win::session::Item;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The list "See what's been sent" keeps: feedback.js `KEPT`.
const KEPT: usize = 100;

/// What the overlay page gets for one accepted or dismissed suggestion (feedback.js `report` takes these names, and adds `source` and `version`).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Feedback {
    pub sentence: String,
    pub original: String,
    pub suggestion: String,
    pub rule: Option<String>,
    pub outcome: &'static str,
    pub model: &'static str,
    pub version: &'static str,
}

/// The event for `item`, or None: sharing is off (the default), or the suggestion has gone (a recheck replaced it). Insertions (no words to
/// change) are left to feedback.js, which refuses them.
pub fn event(settings: &Settings, item: Option<Item>, outcome: &'static str) -> Option<Feedback> {
    // A model we didn't make isn't ours to learn from, and its license may not allow it.
    if !settings.share_feedback || !settings.grammar_model.made_here() {
        return None;
    }
    let item = item?;
    Some(Feedback { sentence: item.sentence, original: item.original, suggestion: item.replacement, rule: item.rule, outcome, model: settings.grammar_model.id(), version: env!("CARGO_PKG_VERSION") })
}

/// Accepted suggestions whose fix hasn't gone in yet, by item id, with the notice shown when each was accepted; and the last update's notice.
#[derive(Default)]
pub struct Pending(Mutex<(HashMap<u64, (Feedback, Option<String>)>, Option<String>)>);

impl Pending {
    /// `e` is the report for the accept of item `id`; it goes out when the fix is in (`settle`). A second accept of the same item changes nothing.
    pub fn accepted(&self, id: u64, e: Feedback) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let notice = g.1.clone();
        g.0.entry(id).or_insert((e, notice));
    }

    /// An update arrived showing the items `ids` and `notice`. The reports whose item has gone (the fix is in) come back, once. An item still shown
    /// under a new notice is a failed apply (the session keeps the item and says why): dropped. A recheck or a focus change that clears the item
    /// first counts as gone.
    // ponytail: told from the update alone (no Update field, so the session's types stay as they are); an apply that fails with the notice that
    // was already up looks like one still running and stays pending, so it reports when a retry goes in.
    pub fn settle(&self, ids: &[u64], notice: Option<&str>) -> Vec<Feedback> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut done = vec![];
        g.0.retain(|id, (e, was)| {
            if !ids.contains(id) {
                done.push(e.clone());
                false
            } else {
                notice.is_none() || notice == was.as_deref()
            }
        });
        g.1 = notice.map(String::from);
        done
    }
}

/// `feedback-sent.json`, beside the settings file.
pub fn sent_path(settings_file: &Path) -> PathBuf {
    settings_file.with_file_name("feedback-sent.json")
}

/// The list, newest first; a missing or unreadable file is an empty list (it is a record, not something to protect).
pub fn load_sent(path: &Path) -> Vec<Value> {
    fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Vec<Value>>(&t).ok()).unwrap_or_default().into_iter().filter(Value::is_object).take(KEPT).collect()
}

/// Writes the list (objects only, the first 100) to a temp file and renames it over `path`.
pub fn save_sent(path: &Path, list: &[Value]) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("The list couldn't be saved: {e}");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(failed)?;
    }
    let kept: Vec<&Value> = list.iter().filter(|v| v.is_object()).take(KEPT).collect();
    let tmp = path.with_extension("json.tmp");
    let mut file = fs::File::create(&tmp).map_err(failed)?;
    file.write_all(serde_json::to_string(&kept).map_err(|e| e.to_string())?.as_bytes()).map_err(failed)?;
    drop(file);
    fs::rename(&tmp, path).map_err(failed)
}

/// One writer of the list at a time: an add (read, change, write) can't undo a clear, nor another add.
static LIST: Mutex<()> = Mutex::new(());

/// Adds `report` to the front of the list, stamped `at` (`now`, or one past the newest if that isn't later: no two reports share a stamp).
pub fn add_sent(path: &Path, mut report: Value, now: u64) -> Result<(), String> {
    let _one = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let mut list = load_sent(path);
    let at = list.first().and_then(|r| r["at"].as_u64()).map_or(now, |last| now.max(last + 1));
    report["at"] = at.into();
    list.insert(0, report);
    save_sent(path, &list)
}

/// Empties the list.
pub fn clear_sent(path: &Path) -> Result<(), String> {
    let _one = LIST.lock().unwrap_or_else(|e| e.into_inner());
    save_sent(path, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GrammarModel;
    use serde_json::json;

    fn item() -> Item {
        Item {
            id: 7,
            start: 2,
            end: 6,
            original: "seen".into(),
            replacement: "saw".into(),
            reason: "Past tense.".into(),
            careful: false,
            kind: Some("grammar".into()),
            rule: Some("verb-form".into()),
            rects: vec![],
            key: "k".into(),
            context: "c".into(),
            sentence: "I seen 3 dogs.".into(),
        }
    }

    fn on() -> Settings {
        Settings { share_feedback: true, grammar_model: GrammarModel::Light, ..Settings::default() }
    }

    #[test]
    fn nothing_is_shared_unless_it_is_turned_on() {
        assert!(!Settings::default().share_feedback, "off by default");
        assert_eq!(event(&Settings::default(), Some(item()), "accepted"), None);
        assert_eq!(event(&Settings { share_feedback: false, ..on() }, Some(item()), "rejected"), None);
    }

    #[test]
    fn an_accepted_or_dismissed_suggestion_is_one_event_with_the_sentence_the_rule_and_the_model() {
        let e = event(&on(), Some(item()), "accepted").unwrap();
        assert_eq!((e.sentence.as_str(), e.original.as_str(), e.suggestion.as_str(), e.rule.as_deref(), e.outcome, e.model), ("I seen 3 dogs.", "seen", "saw", Some("verb-form"), "accepted", "light"));
        assert_eq!(event(&on(), Some(item()), "rejected").unwrap().outcome, "rejected");
        assert!(e.version.split('.').count() == 3 && e.version.split('.').all(|p| p.parse::<u32>().is_ok()), "a version the server takes: {}", e.version);
    }

    #[test]
    fn a_suggestion_that_has_gone_is_not_shared() {
        assert_eq!(event(&on(), None, "accepted"), None);
    }

    #[test]
    fn the_event_carries_the_names_the_page_reads() {
        let v = serde_json::to_value(event(&on(), Some(item()), "accepted").unwrap()).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["model", "original", "outcome", "rule", "sentence", "suggestion", "version"]);
    }

    /// A person's own model's fixes aren't ours to learn from, and its license may not allow it: never shared.
    #[test]
    fn an_own_models_fixes_are_never_shared() {
        let s = Settings { share_feedback: true, grammar_model: GrammarModel::Own, own_grammar: Some(Default::default()), ..Settings::default() };
        assert_eq!(event(&s, Some(item()), "accepted"), None);
        assert!(event(&Settings { grammar_model: GrammarModel::Standard, ..s }, Some(item()), "accepted").is_some());
    }

    /// Nor are DeBERTa-large's: it isn't our model either.
    #[test]
    fn deberta_larges_fixes_are_never_shared() {
        assert_eq!(event(&Settings { share_feedback: true, grammar_model: GrammarModel::DebertaLarge, ..Settings::default() }, Some(item()), "accepted"), None);
    }

    #[test]
    fn every_model_id_is_one_the_server_takes() {
        for m in GrammarModel::ALL {
            let id = m.id();
            assert!(!id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b)), "{id}");
        }
        assert_eq!(GrammarModel::TwelveB.id(), "12b");
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nitpicky-feedback-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_list_sits_beside_the_settings_and_comes_back_as_it_was_saved() {
        let dir = folder("list");
        let path = sent_path(&dir.join("settings.json"));
        assert_eq!(path, dir.join("feedback-sent.json"));
        assert!(load_sent(&path).is_empty(), "no file: an empty list");
        let list = vec![json!({"sentence": "a", "at": 2}), json!({"sentence": "b", "at": 1})];
        save_sent(&path, &list).unwrap();
        assert_eq!(load_sent(&path), list);
        save_sent(&path, &[]).unwrap();
        assert!(load_sent(&path).is_empty(), "cleared");
        fs::write(&path, "not json").unwrap();
        assert!(load_sent(&path).is_empty(), "a broken file is an empty list");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_list_keeps_the_first_hundred_objects() {
        let dir = folder("cap");
        let path = dir.join("feedback-sent.json");
        let mut list: Vec<Value> = (0..130).map(|i| json!({ "at": i })).collect();
        list.insert(0, json!("not an object"));
        save_sent(&path, &list).unwrap();
        let back = load_sent(&path);
        assert_eq!((back.len(), back[0]["at"].clone(), back[99]["at"].clone()), (100, json!(0), json!(99)));
        let _ = fs::remove_dir_all(&dir);
    }

    fn feedback(original: &str) -> Feedback {
        event(&on(), Some(Item { original: original.into(), ..item() }), "accepted").unwrap()
    }

    #[test]
    fn an_accept_is_reported_once_the_fix_has_gone_in_not_before() {
        let p = Pending::default();
        p.accepted(7, feedback("seen"));
        assert!(p.settle(&[7, 8], None).is_empty(), "the apply is still running: the item is still shown");
        assert_eq!(p.settle(&[8], None), vec![feedback("seen")], "the item went: the fix is in");
        assert!(p.settle(&[8], None).is_empty(), "once");
    }

    #[test]
    fn a_double_accept_is_one_report() {
        let p = Pending::default();
        p.accepted(7, feedback("seen"));
        p.accepted(7, feedback("seen"));
        assert_eq!(p.settle(&[], None).len(), 1);
    }

    #[test]
    fn a_failed_apply_reports_nothing() {
        let p = Pending::default();
        p.settle(&[7], None);
        p.accepted(7, feedback("seen"));
        assert!(p.settle(&[7], Some("The words changed, so nothing was replaced.")).is_empty(), "the item stays, with the failure's notice");
        assert!(p.settle(&[], None).is_empty(), "and it is not reported later either");
    }

    #[test]
    fn a_notice_that_was_already_there_is_not_a_failure() {
        let p = Pending::default();
        p.settle(&[7], Some("The clipboard is busy."));
        p.accepted(7, feedback("seen"));
        assert!(p.settle(&[7], Some("The clipboard is busy.")).is_empty());
        assert_eq!(p.settle(&[], Some("The clipboard is busy.")).len(), 1);
    }

    #[test]
    fn a_report_is_added_at_the_front_with_a_stamp_no_other_report_has() {
        let dir = folder("add");
        let path = dir.join("feedback-sent.json");
        add_sent(&path, json!({"sentence": "a"}), 50).unwrap();
        add_sent(&path, json!({"sentence": "b"}), 50).unwrap();
        add_sent(&path, json!({"sentence": "c"}), 10).unwrap();
        let list = load_sent(&path);
        assert_eq!(list.iter().map(|r| r["sentence"].as_str().unwrap()).collect::<String>(), "cba", "newest first");
        assert_eq!(list.iter().map(|r| r["at"].as_u64().unwrap()).collect::<Vec<_>>(), [52, 51, 50], "one past the newest when the clock gave the same millisecond (or an earlier one)");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_added_at_once_are_all_kept_and_a_clear_after_them_leaves_nothing() {
        let dir = folder("race");
        let path = dir.join("feedback-sent.json");
        let threads: Vec<_> = (0..20).map(|i| {
            let path = path.clone();
            std::thread::spawn(move || add_sent(&path, json!({ "n": i }), 1).unwrap())
        }).collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        assert_eq!(load_sent(&path).len(), 20, "none lost to another's read-then-write");
        clear_sent(&path).unwrap();
        assert!(load_sent(&path).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
