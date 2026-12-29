//! What is still loading after the app starts, for the popup's Home: each step is settled by the code that did it, so nothing here is a guess.
//! When the last one settles, how long each took (ms since the process began, no text of the writer's) goes to `startup.json` beside
//! settings.json, so a slow start can be looked into.

use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;

pub const GRAMMAR: &str = "Grammar model";
pub const SERVER: &str = "Model server";
pub const REWRITER: &str = "Rewriter";
pub const DICTATION: &str = "Dictation";

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum At {
    Loading,
    Ready,
    Failed,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Step {
    pub name: &'static str,
    pub at: At,
    #[serde(skip)]
    ms: u128,
}

#[derive(Default)]
struct Start {
    dir: PathBuf,
    steps: Vec<Step>,
}

impl Start {
    /// Settles a step once. The whole start's times when that was the last one.
    fn settle(&mut self, name: &str, ok: bool, ms: u128) -> Option<String> {
        let step = self.steps.iter_mut().find(|s| s.name == name && s.at == At::Loading)?;
        (step.at, step.ms) = (if ok { At::Ready } else { At::Failed }, ms);
        if self.steps.iter().any(|s| s.at == At::Loading) {
            return None;
        }
        let took: serde_json::Map<_, _> = self.steps.drain(..).map(|s| (s.name.to_string(), serde_json::json!({ "ms": s.ms as u64, "ok": s.at == At::Ready }))).collect();
        Some(serde_json::Value::from(took).to_string())
    }
}

static START: Mutex<Option<Start>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Start>> {
    START.lock().unwrap_or_else(|e| e.into_inner())
}

/// The steps this start has, all loading.
pub fn begin(dir: PathBuf, names: impl IntoIterator<Item = &'static str>) {
    *lock() = Some(Start { dir, steps: names.into_iter().map(|name| Step { name, at: At::Loading, ms: 0 }).collect() });
}

pub fn settle(name: &str, ok: bool) {
    crate::timing::note(&format!("{name} {}", if ok { "ready" } else { "failed" }));
    let done = lock().as_mut().and_then(|s| s.settle(name, ok, crate::timing::since_start()).map(|text| (s.dir.join("startup.json"), text)));
    if let Some((path, text)) = done {
        let _ = std::fs::write(path, text);
    }
}

/// The steps while any is still loading, then none.
pub fn steps() -> Vec<Step> {
    lock().as_ref().map_or_else(Vec::new, |s| s.steps.clone())
}

pub fn loading(name: &str) -> bool {
    steps().iter().any(|s| s.name == name && s.at == At::Loading)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_settle_once_and_are_gone_with_their_times_after_the_last() {
        let mut s = Start { dir: PathBuf::new(), steps: [GRAMMAR, SERVER].map(|name| Step { name, at: At::Loading, ms: 0 }).into() };
        assert_eq!(s.settle(DICTATION, true, 1), None, "not a step of this start");
        assert_eq!(s.settle(SERVER, false, 900), None, "one still loads");
        assert_eq!(s.settle(SERVER, true, 950), None, "settled once");
        assert_eq!(s.steps.iter().map(|s| s.at).collect::<Vec<_>>(), [At::Loading, At::Failed]);
        assert_eq!(serde_json::to_value(&s.steps).unwrap()[1], serde_json::json!({ "name": "Model server", "at": "failed" }));
        let told: serde_json::Value = serde_json::from_str(&s.settle(GRAMMAR, true, 4200).unwrap()).unwrap();
        assert_eq!(told, serde_json::json!({ "Grammar model": { "ms": 4200, "ok": true }, "Model server": { "ms": 900, "ok": false } }));
        assert!(s.steps.is_empty());
    }
}
