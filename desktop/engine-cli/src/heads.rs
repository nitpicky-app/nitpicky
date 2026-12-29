//! `heads <cases.json> <out.json>`: test_heads_parity.py's cases through the Rust heads, written as its Node script writes them.
use crate::{fail, read_json, write};
use nitpicky_engine::heads::{self, PossessiveCandidate, SoundCandidate, Word};
use nitpicky_engine::{Heads, ReadVectors, RunOns, Vectors};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The test's stand-in for tagger-engine.js's read: word k of a window (token k + 1) gets pool[(vecOf[word] + k + tokens) % pool],
/// no vector when the word is not in vecOf, and nothing at all when `unread`.
struct Stub<'a> {
    pool: &'a [Vec<f32>],
    vec_of: HashMap<String, usize>,
    unread: bool,
    data: Vec<f32>,
    owners: Vec<Option<usize>>,
}

impl ReadVectors for Stub<'_> {
    fn read(&mut self, tokens: &[String]) -> Result<Option<Vectors<'_>>, String> {
        if self.unread {
            return Ok(None);
        }
        let dim = self.pool[0].len();
        self.data.clear();
        self.owners.clear();
        for (k, word) in tokens.iter().skip(1).enumerate() {
            if let Some(&i) = self.vec_of.get(word) {
                self.owners.push(Some(k + 1));
                self.data.extend(&self.pool[(i + k + tokens.len()) % self.pool.len()]);
            }
        }
        Ok(Some(Vectors::new(&self.data, &self.owners, dim)))
    }
}

fn take<T: DeserializeOwned>(cases: &mut Value, key: &str) -> T {
    serde_json::from_value(cases.get_mut(key).map(Value::take).unwrap_or_default()).unwrap_or_else(|e| fail(&format!("cases: {key}: {e}")))
}

fn f64s(v: &[f32]) -> Vec<f64> {
    v.iter().map(|&x| x as f64).collect()
}

#[derive(serde::Deserialize)]
struct TextCase {
    text: String,
    words: Vec<Word>,
    vecs: Vec<Option<usize>>,
}

#[derive(serde::Deserialize)]
struct EditCase<C> {
    text: String,
    cands: Vec<C>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadCase {
    #[serde(default)]
    words: Vec<String>,
    #[serde(default)]
    text: String,
    vec_of: HashMap<String, usize>,
    unread: bool,
}

pub fn run(cases_path: &str, out_path: &str) {
    let mut cases = read_json(cases_path);
    let model_dir: String = take(&mut cases, "modelDir");
    let pool: Vec<Vec<f32>> = take(&mut cases, "pool");
    let loaded = Heads::try_load(Path::new(&model_dir)).unwrap_or_else(|e| fail(&e));
    let (Some(sound), Some(poss), Some(punct)) = (&loaded.sound, &loaded.possessive, &loaded.punct) else { fail("a head file is missing") };
    let (mut floats, mut network, mut softmax) = (json!({}), json!({}), json!({}));
    for name in ["soundalike", "possessive", "punct"] {
        let path = Path::new(&model_dir).join(format!("head-{name}.json"));
        let doc = read_json(path.to_str().unwrap_or_else(|| fail("model folder path is not UTF-8")));
        let mut f = json!({});
        for k in ["w1", "b1", "w2", "b2"] {
            f[k] = json!(f64s(&heads::floats(doc[k].as_str().unwrap_or_default()).unwrap_or_else(|e| fail(&e))));
        }
        floats[name] = f;
        let net = heads::Network::from_doc(&doc).unwrap_or_else(|e| fail(&e));
        let logits: Vec<Vec<f32>> = pool.iter().map(|v| net.run(v).unwrap_or_else(|e| fail(&e))).collect();
        softmax[name] = json!(logits.iter().map(|l| heads::softmax(l)).collect::<Vec<_>>());
        network[name] = json!(logits.iter().map(|l| f64s(l)).collect::<Vec<_>>());
    }
    let extra: Vec<String> = take(&mut cases, "floats");
    floats["extra"] = json!(extra.iter().map(|s| f64s(&heads::floats(s).unwrap_or_else(|e| fail(&e)))).collect::<Vec<_>>());

    let at = |c: &TextCase| {
        let pool = &pool;
        let vecs = c.vecs.clone();
        move |pos: usize| vecs.get(pos).copied().flatten().map(|i| pool[i].as_slice())
    };
    let sound_cases: Vec<TextCase> = take(&mut cases, "sound");
    let find: Vec<_> = sound_cases.iter().map(|c| sound.find(&c.words.iter().map(|w| w.0.clone()).collect::<Vec<_>>())).collect();
    let sound_out: Vec<_> = sound_cases
        .iter()
        .map(|c| {
            let cands = sound.candidates(&c.text, &c.words, &at(c)).unwrap_or_else(|e| fail(&e));
            json!({"cands": cands, "edits": sound.edits(&c.text, &cands)})
        })
        .collect();
    let sound_edits: Vec<EditCase<SoundCandidate>> = take(&mut cases, "soundEdits");
    let sound_edits: Vec<_> = sound_edits.iter().map(|c| sound.edits(&c.text, &c.cands)).collect();

    let known: HashSet<String> = take(&mut cases, "known");
    let inflected: HashSet<String> = take(&mut cases, "inflected");
    let known = |w: &str| known.contains(w);
    let poss_cases: Vec<TextCase> = take(&mut cases, "possessive");
    let poss_out: Vec<_> = poss_cases
        .iter()
        .map(|c| {
            let cands = poss.candidates(&c.text, &c.words, &at(c)).unwrap_or_else(|e| fail(&e));
            json!({"cands": cands, "edits": poss.edits(&c.text, &cands, &known, &inflected)})
        })
        .collect();
    let poss_edits: Vec<EditCase<PossessiveCandidate>> = take(&mut cases, "possEdits");
    let poss_edits: Vec<_> = poss_edits.iter().map(|c| poss.edits(&c.text, &c.cands, &known, &inflected)).collect();

    let stub = |c: ReadCase| Stub { pool: &pool, vec_of: c.vec_of, unread: c.unread, data: Vec::new(), owners: Vec::new() };
    let punct_cases: Vec<ReadCase> = take(&mut cases, "punct");
    let punct_out: Vec<_> = punct_cases
        .into_iter()
        .map(|c| {
            let words = c.words.clone();
            punct.scores(&words, &mut stub(c)).unwrap_or_else(|e| fail(&e))
        })
        .collect();
    let runon_cases: Vec<ReadCase> = take(&mut cases, "runons");
    let fixer = RunOns { flag_min: 0.6 }; // as grammar-engine.js creates it
    let runons: Vec<_> = runon_cases
        .into_iter()
        .map(|c| {
            let text = c.text.clone();
            let mut reader = stub(c);
            fixer.fix(&text, &mut |w| punct.scores(w, &mut reader)).unwrap_or_else(|e| fail(&e))
        })
        .collect();

    let out = json!({"floats": floats, "network": network, "softmax": softmax, "find": find, "sound": sound_out, "soundEdits": sound_edits,
                     "possessive": poss_out, "possEdits": poss_edits, "punct": punct_out, "runons": runons});
    write(out_path, &out.to_string());
}
