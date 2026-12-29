//! Each picked speech model, in Rust, says what the bake-off's own Python run of it says, on 20 LibriSpeech clips (10 test-clean, 10
//! test-other): the same words after the bake-off's normalization (lowercase, punctuation out) on at least 19 of 20. Also the two together on a long recording.
//! Needs data/onnx/speech/<model>/ and data/dictation-clips/bakeoff20/ (python -m nitpicky_eval.make_speech_fixture; neither is in git): skipped without.
use nitpicky_engine::speech::{Speech, RATE};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    std::env::var("NITPICKY_DATA_ROOT").map_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), PathBuf::from)
}

/// The bake-off's `_words`.
fn words(text: &str) -> Vec<String> {
    let t: String = text.to_lowercase().replace('\u{2019}', "'").chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '\'' || c == ' ' { c } else { ' ' }).collect();
    t.split_whitespace().map(String::from).collect()
}

/// 16-bit mono 16 kHz WAV (what make_speech_fixture writes) as samples in -1..1.
fn wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap();
    let at = bytes.windows(4).position(|w| w == b"data").expect("no data chunk") + 8;
    bytes[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

fn clips() -> Option<(PathBuf, Value)> {
    let dir = root().join("data/dictation-clips/bakeoff20");
    if !dir.join("references.json").exists() {
        eprintln!("SKIP: {} missing (python -m nitpicky_eval.make_speech_fixture)", dir.display());
        return None;
    }
    let refs = serde_json::from_str(&std::fs::read_to_string(dir.join("references.json")).unwrap()).unwrap();
    Some((dir, refs))
}

fn check(model: &str) {
    let Some((clips, refs)) = clips() else { return };
    let folder = root().join("data/onnx/speech").join(model);
    let expected = clips.join(format!("expected-{model}.json"));
    if !folder.is_dir() || !expected.exists() {
        eprintln!("SKIP: {} or {} missing", folder.display(), expected.display());
        return;
    }
    let expected: Value = serde_json::from_str(&std::fs::read_to_string(expected).unwrap()).unwrap();
    let speech = Speech::load(&folder, 4).unwrap_or_else(|e| panic!("{model}: {e}"));
    let (mut same, mut told) = (0, vec![]);
    for id in refs.as_object().unwrap().keys() {
        let got = speech.transcribe(&wav(&clips.join(format!("{id}.wav")))).unwrap_or_else(|e| panic!("{model} {id}: {e}"));
        let want = expected[id].as_str().unwrap();
        if words(&got) == words(want) {
            same += 1;
        } else {
            told.push(format!("{id}: rust {got:?} / python {want:?}"));
        }
    }
    assert!(same >= 19, "{model}: {same} of 20 clips match the Python run:\n{}", told.join("\n"));
    eprintln!("{model}: {same} of 20 identical to the Python run{}", if told.is_empty() { String::new() } else { format!("; {}", told.join("; ")) });
}

#[test]
fn each_picked_model_matches_the_python_bakeoff() {
    check("cohere-nano");
    check("parakeet-tdt-v3");
}

/// Recordings of any length: three clips with a second of quiet between them, as one 70-odd second recording, give the three texts joined.
#[test]
fn a_long_recording_is_the_clips_texts_joined() {
    let Some((clips, refs)) = clips() else { return };
    let folder = root().join("data/onnx/speech/cohere-nano");
    if !folder.is_dir() {
        return;
    }
    let speech = Speech::load(&folder, 4).unwrap();
    let ids: Vec<&String> = refs.as_object().unwrap().keys().take(8).collect();
    let (mut pcm, mut alone) = (vec![], vec![]);
    for id in &ids {
        let w = wav(&clips.join(format!("{id}.wav")));
        alone.extend(words(&speech.transcribe(&w).unwrap()));
        pcm.extend(w);
        pcm.extend(vec![0.0; RATE]);
    }
    let joined = words(&speech.transcribe_long(&pcm).unwrap());
    let wrong = joined.iter().zip(&alone).filter(|(a, b)| a != b).count() + joined.len().abs_diff(alone.len());
    assert!(wrong * 20 <= alone.len(), "{} clips ({:.0} s): {wrong} of {} words differ\njoined: {}\nalone:  {}", ids.len(), pcm.len() as f32 / RATE as f32, alone.len(), joined.join(" "), alone.join(" "));
}

/// The e2e200 clips (nitpicky_eval/make_dictation_clips.py, a synthetic voice) that must not change, in manifest order, as (text, samples) with the quiet at both
/// ends of each clip cut off.
fn spoken(from: usize, to: usize) -> Option<Vec<(String, Vec<f32>)>> {
    let dir = root().join("data/dictation-clips/e2e200");
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).ok()?).ok()?;
    let rows: Vec<&Value> = manifest.as_array()?.iter().filter(|m| m["kind"] == "unchanged").collect();
    rows[from..to]
        .iter()
        .map(|m| {
            let pcm = wav(&dir.join(m["wav"].as_str()?));
            let loud = |f: &[f32]| f.iter().any(|x| x.abs() > 600.0 / 32768.0);
            let frames: Vec<&[f32]> = pcm.chunks(480).collect();
            let (a, b) = (frames.iter().position(|f| loud(f))?, frames.iter().rposition(|f| loud(f))?);
            Some((m["text"].as_str()?.to_string(), pcm[a * 480..((b + 1) * 480).min(pcm.len())].to_vec()))
        })
        .collect()
}

/// Dictation minor 10: 25 sentences said one after the other with no pause (42 s: nothing to cut at, so a cut falls inside a sentence) read as one dictation. The
/// stops are the ones the clips give each said alone: none appears where a cut fell ("The kids. Love the new park" was the case), and the words are the same.
#[test]
fn a_long_dictation_with_no_pause_has_no_stray_stop_at_its_cut() {
    let Some(clips) = spoken(20, 45) else {
        eprintln!("SKIP: data/dictation-clips/e2e200 missing (python -m nitpicky_eval.make_dictation_clips)");
        return;
    };
    for model in ["cohere-nano", "parakeet-tdt-v3"] {
        let folder = root().join("data/onnx/speech").join(model);
        if !folder.is_dir() {
            eprintln!("SKIP: {} missing", folder.display());
            continue;
        }
        let speech = Speech::load(&folder, 4).unwrap();
        let (mut all, mut alone) = (vec![], vec![]);
        for (_, pcm) in &clips {
            alone.push(speech.transcribe(pcm).unwrap());
            all.extend(pcm);
        }
        let long = speech.transcribe_long(&all).unwrap();
        assert!(all.len() > 40 * RATE, "{} s: long enough that a cut falls in the speech", all.len() / RATE);
        let stops = |t: &str| t.split_whitespace().filter(|w| w.ends_with(['.', '?', '!'])).count();
        let joined = alone.join(" ");
        assert_eq!(words(&long), words(&joined), "{model}: the same words\nlong:  {long}\nalone: {joined}");
        assert!(!long.contains("kids. Love") && !long.contains("kids Love"), "{model}: a stray stop or capital at the cut: {long}");
        // Not more stops than the clips alone, and not a sentence lost: the stops of a long dictation may differ by the speech model's own habit of one (a
        // comma it writes as a stop), never by the cut.
        let (got, want) = (stops(&long), stops(&joined));
        assert!(got.abs_diff(want) <= 1, "{model}: {got} stops against {want} said alone\nlong:  {long}\nalone: {joined}");
    }
}
