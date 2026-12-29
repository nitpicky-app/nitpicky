//! The speech models (`Speech`), the live words (`Live`) and the cutting of speech at pauses (`pieces`, `transcribe_long`).
//!
//! Two architectures, the ones the bake-off (runs/dictation-bakeoff.json) picked, each from the files in its folder under data/onnx/speech/, their
//! sessions opened through the engine's `open_session`:
//! - Cohere Transcribe 2 Nano (Apache 2.0, int8 ONNX by joeleaver): the encoder takes the raw waveform, no mel front end; a greedy decoder loop with a
//!   key/value cache; token pieces from vocab.txt. The loop is nitpicky_eval/dictation_bakeoff.py's `_cohere_nano`, step for step.
//! - Parakeet TDT 0.6B v3 (CC-BY 4.0, istupakov's int8 ONNX): nemo128.onnx makes the log-mel features, then the encoder and a token-and-duration
//!   transducer loop (onnx-asr's, which the bake-off scored it with).
//! A longer recording goes through `pieces` (cut at pauses, at most 26 s) and `Speech::transcribe_long`.
use crate::tagger::{open_session_on, ort_err};
use ort::session::Session;
use ort::value::{DynValue, Tensor};
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;

pub const RATE: usize = 16_000;
const FRAME: usize = RATE * 30 / 1000; // 30 ms
const PAUSE_FRAMES: usize = 10; // 300 ms of quiet is a pause
const MAX_PIECE: usize = 26 * RATE; // a forced cut's window, with its overlaps, is about 30 s: the most a model reads

fn rms(frame: &[f32]) -> f32 {
    (frame.iter().map(|x| x * x).sum::<f32>() / frame.len().max(1) as f32).sqrt()
}

/// Which 30 ms frames carry sound: louder than a tenth of the loudest frame within 5 s of it, and never below a floor (room noise, a quiet mic). The
/// loudest frame is looked for nearby, not in the whole recording: a quiet remark after a loud one is still speech.
fn loud(pcm: &[f32]) -> Vec<bool> {
    const NEAR: usize = 5 * RATE / FRAME;
    let levels: Vec<f32> = pcm.chunks(FRAME).map(rms).collect();
    (0..levels.len())
        .map(|i| {
            let top = levels[i.saturating_sub(NEAR)..(i + NEAR + 1).min(levels.len())].iter().cloned().fold(0.0, f32::max);
            levels[i] >= (top * 0.1).max(0.003)
        })
        .collect()
}

/// The speech cut at pauses (an energy threshold over 30 ms frames, a pause of at least 300 ms) into pieces of at most 26 s, as sample ranges. A piece with no
/// pause in 26 s is cut at its quietest frame in the last 5 s. Silence gives no piece. Each piece keeps one quiet frame on both sides.
pub fn pieces(pcm: &[f32]) -> Vec<Range<usize>> {
    let loud = loud(pcm);
    let frames = loud.len();
    let (mut out, mut i) = (vec![], 0);
    while i < frames {
        if !loud[i] {
            i += 1;
            continue;
        }
        // a run of sound, joined across quiet stretches shorter than a pause
        let (start, mut end, mut quiet) = (i, i, 0);
        while i < frames && quiet < PAUSE_FRAMES {
            if loud[i] {
                end = i;
                quiet = 0;
            } else {
                quiet += 1;
            }
            i += 1;
        }
        let (a, b) = ((start.saturating_sub(1)) * FRAME, ((end + 2) * FRAME).min(pcm.len()));
        let mut from = a;
        while b - from > MAX_PIECE {
            // the quietest frame in the last 5 s before the limit
            let lo = from + MAX_PIECE - 5 * RATE;
            let cut = (lo..from + MAX_PIECE - FRAME).step_by(FRAME).min_by(|x, y| rms(&pcm[*x..*x + FRAME]).total_cmp(&rms(&pcm[*y..*y + FRAME]))).unwrap_or(from + MAX_PIECE);
            out.push(from..cut);
            from = cut;
        }
        out.push(from..b);
    }
    out
}

/// The longest stretch the model reads at once, and the silence that always cuts: a model reads a whole stretch better than fragments cut at every
/// comma's pause (they lose their context), so `transcribe_long` joins neighbouring pieces while they fit.
const MAX_READ: usize = 26 * RATE;
const LONG_SILENCE: usize = 3 * RATE / 2;
/// Where a cut falls inside unbroken speech, each side's window runs this far past it, so the words around the cut are heard whole by one window or the other.
const OVERLAP: usize = 2 * RATE;

/// The longest live piece: past it, the piece ends at its next pause (each live pass reads the whole piece again).
pub const LIVE_MAX: usize = 12 * RATE;

/// Where the live words' current piece ends, if it has: its pieces (`pieces`) joined as `transcribe_long` joins them, ended by a silence of 1.5 s (after it,
/// or before the next speech) or by reaching `LIVE_MAX` at a pause. None while the speaker may still be going on. A piece cut at every short pause was read
/// alone and came out as "So. hello. good morning.".
pub fn live_cut(pcm: &[f32]) -> Option<Range<usize>> {
    let ps = pieces(pcm);
    let first = ps.first()?;
    let (start, mut end) = (first.start, first.end);
    for p in &ps[1..] {
        if p.start - end >= LONG_SILENCE || p.end - start > LIVE_MAX {
            return Some(start..end);
        }
        end = p.end;
    }
    (pcm.len() - end >= LONG_SILENCE).then_some(start..end)
}

/// Two windows of the same speech, `left` then `right`, which overlap by about `OVERLAP` on each side of a cut, joined where their words agree (the longest run
/// of at least two words, found in the end of `left` and the start of `right`, cut in its middle: `left`'s punctuation before, `right`'s after). A model puts a stop
/// at the end of its audio and a capital at the start of it whatever the sentence is doing, and both fall outside the middle. Words that agree nowhere (a window
/// the model misread): joined with a space.
fn merge_overlap(left: &str, right: &str) -> String {
    let (l, r): (Vec<&str>, Vec<&str>) = (left.split_whitespace().collect(), right.split_whitespace().collect());
    let key = |w: &&str| w.chars().filter(|c| c.is_alphanumeric() || *c == '\'').flat_map(char::to_lowercase).collect::<String>();
    let (lk, rk): (Vec<String>, Vec<String>) = (l.iter().map(key).collect(), r.iter().map(key).collect());
    const SPAN: usize = 30;
    let mut best: Option<(usize, usize, usize)> = None; // (start in left, start in right, run)
    for i in l.len().saturating_sub(SPAN)..l.len() {
        for j in 0..r.len().min(SPAN) {
            let run = lk[i..].iter().zip(&rk[j..]).take_while(|(a, b)| a == b && !a.is_empty()).count();
            if run >= 2 && best.is_none_or(|(_, _, k)| run >= k) {
                best = Some((i, j, run));
            }
        }
    }
    match best {
        Some((i, j, run)) => [&l[..i + run / 2], &r[j + run / 2..]].concat().join(" "),
        None => [l, r].concat().join(" "),
    }
}

/// The speech in `pcm` through `transcribe` and joined with one space: cut at pauses (`pieces`), neighbours joined back while the gap is under 1.5 s and
/// the stretch under 26 s; no word lost or said twice at a cut. A cut inside speech (the speaker went on: no silence of 1.5 s) is read with overlapping windows and
/// joined by `merge_overlap`, so it leaves no stray stop or capital.
pub fn transcribe_long(pcm: &[f32], transcribe: impl Fn(&[f32]) -> Result<String, String>) -> Result<String, String> {
    // (the samples, and whether it follows the one before with less than a long silence between: a cut inside speech, not a pause the speaker made between thoughts)
    let mut stretches: Vec<(Range<usize>, bool)> = vec![];
    for r in pieces(pcm) {
        match stretches.last_mut() {
            Some((last, _)) if r.start - last.end < LONG_SILENCE && r.end - last.start <= MAX_READ => last.end = r.end,
            _ => {
                let continues = stretches.last().is_some_and(|(last, _)| r.start - last.end < LONG_SILENCE);
                stretches.push((r, continues));
            }
        }
    }
    let mut text = String::new();
    for (n, (r, continues)) in stretches.iter().enumerate() {
        let from = if *continues { r.start.saturating_sub(OVERLAP) } else { r.start };
        let to = if stretches.get(n + 1).is_some_and(|(_, c)| *c) { (r.end + OVERLAP).min(pcm.len()) } else { r.end };
        let t = transcribe(&pcm[from..to])?;
        let t = t.trim();
        if t.is_empty() {
            continue;
        }
        text = if text.is_empty() { t.to_string() } else if *continues { merge_overlap(&text, t) } else { format!("{text} {t}") };
    }
    Ok(text)
}

/// Live words while speaking. The model re-reads the current piece again and again; a word is settled when two passes in a row agree on it
/// and on every word before it. Settled words never change or shrink. The rest of the latest pass is the guess, shown lighter.
#[derive(Default)]
pub struct Live {
    done: Vec<String>,    // settled words of the pieces already cut off
    settled: Vec<String>, // settled words of the current piece
    prev: Vec<String>,    // the words of the previous pass over the current piece
}

fn same(a: &str, b: &str) -> bool {
    let key = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    key(a) == key(b) // a comma or a capital that comes and goes between passes is not a disagreement
}

impl Live {
    pub fn new() -> Live {
        Live::default()
    }

    /// One pass over the current piece: (settled so far in the whole dictation, guessing).
    pub fn update(&mut self, pass: &str) -> (String, String) {
        let words: Vec<String> = pass.split_whitespace().map(String::from).collect();
        let agreed = words.iter().zip(&self.prev).take_while(|(a, b)| same(a, b)).count();
        for w in words.iter().take(agreed).skip(self.settled.len()) {
            self.settled.push(w.clone());
        }
        self.prev = words;
        self.view()
    }

    /// A pause cut ends the piece. Its last pass is final (the audio is over), so it all counts as settled, and the next piece starts fresh.
    pub fn cut(&mut self, last_pass: &str) -> (String, String) {
        let words: Vec<String> = last_pass.split_whitespace().map(String::from).collect();
        // the settled words stay exactly as they were (they may be typed already); only the words beyond them are new
        self.settled.extend(words.into_iter().skip(self.settled.len()));
        self.done.append(&mut self.settled);
        self.prev.clear();
        self.view()
    }

    fn view(&self) -> (String, String) {
        let settled = self.done.iter().chain(&self.settled).cloned().collect::<Vec<_>>().join(" ");
        let guessing = self.prev.iter().skip(self.settled.len()).cloned().collect::<Vec<_>>().join(" ");
        (settled, guessing)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------- the models

/// The picked speech model, loaded. `transcribe` takes up to about 30 s of 16 kHz mono samples (-1 to 1); `transcribe_long` any length.
pub struct Speech {
    model: Model,
}

enum Model {
    Nano(Nano),
    Parakeet(Parakeet),
}

struct Nano {
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
    /// Each token's piece, by id (vocab.txt: `id<TAB>piece`).
    pieces: Vec<String>,
}

struct Parakeet {
    mel: Mutex<Session>,
    encoder: Mutex<Session>,
    decoder: Mutex<Session>,
    pieces: Vec<String>,
    blank: usize,
    max_per_step: usize,
}

/// Nano's decoder prompt (language, no timestamps, punctuation on...: the bake-off's) and its end token.
const NANO_PROMPT: [i64; 6] = [13764, 7, 4, 5, 221, 62];
const NANO_END: i64 = 3;

impl Speech {
    /// The model in `dir`: Nano when it holds `encoder.int8.onnx` and `decoder.int8.onnx`, Parakeet v3 when it holds `nemo128.onnx`,
    /// `encoder-model.int8.onnx` and `decoder_joint-model.int8.onnx`.
    pub fn load(dir: &Path, threads: usize) -> Result<Speech, String> {
        Speech::load_on(dir, threads, None)
    }

    /// Whether `dir` holds all the files of one of the two models (what `load` needs), so a missing model can be told before anything is recorded.
    pub fn present(dir: &Path) -> bool {
        let all = |files: &[&str]| files.iter().all(|f| dir.join(f).is_file());
        all(&["nemo128.onnx", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx", "vocab.txt", "config.json"]) || all(&["encoder.int8.onnx", "decoder.int8.onnx", "vocab.txt"])
    }

    /// `load` on the DirectML card with that DXGI index (None: the processor). The speech model's card is its own (dictation's switch),
    /// not the grammar models' process-wide one.
    pub fn load_on(dir: &Path, threads: usize, device: Option<u32>) -> Result<Speech, String> {
        let has = |f: &str| dir.join(f).is_file();
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).map_err(|e| format!("{}: {e}", dir.join(f).display()));
        let open = |f: &str| open_session_on(&dir.join(f), threads, device).map(Mutex::new);
        if has("nemo128.onnx") {
            // One line per token: the piece, a space, the id (a piece may hold a space: split at the last one).
            let mut pieces = vec![String::new(); 0];
            for line in read("vocab.txt")?.lines() {
                let (piece, id) = line.rsplit_once(' ').ok_or("vocab.txt: a line without an id")?;
                let id: usize = id.trim().parse().map_err(|_| format!("vocab.txt: bad id in {line:?}"))?;
                if pieces.len() <= id {
                    pieces.resize(id + 1, String::new());
                }
                pieces[id] = piece.replace('\u{2581}', " ");
            }
            let blank = pieces.iter().position(|p| p == "<blk>").ok_or("vocab.txt has no <blk>")?;
            let config: serde_json::Value = serde_json::from_str(&read("config.json").unwrap_or_default()).unwrap_or_default();
            let max_per_step = config["max_tokens_per_step"].as_u64().unwrap_or(10) as usize;
            return Ok(Speech { model: Model::Parakeet(Parakeet {
                mel: open("nemo128.onnx")?, encoder: open("encoder-model.int8.onnx")?, decoder: open("decoder_joint-model.int8.onnx")?, pieces, blank, max_per_step,
            }) });
        }
        if has("encoder.int8.onnx") && has("decoder.int8.onnx") {
            let mut pieces = vec![];
            for line in read("vocab.txt")?.lines() {
                pieces.push(line.split_once('\t').ok_or("vocab.txt: a line without a tab")?.1.to_string());
            }
            return Ok(Speech { model: Model::Nano(Nano { encoder: open("encoder.int8.onnx")?, decoder: open("decoder.int8.onnx")?, pieces }) });
        }
        Err(format!("{}: no speech model here (wanted Nano's encoder.int8.onnx and decoder.int8.onnx, or Parakeet's nemo128.onnx and its two models)", dir.display()))
    }

    /// The words in `pcm` (16 kHz mono, at most about 30 s). Empty audio gives no words.
    pub fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
        if pcm.is_empty() {
            return Ok(String::new());
        }
        match &self.model {
            Model::Nano(n) => n.transcribe(pcm),
            Model::Parakeet(p) => p.transcribe(pcm),
        }
    }

    /// Audio of any length: cut at pauses into pieces of at most 30 s, transcribed and joined with one space.
    pub fn transcribe_long(&self, pcm: &[f32]) -> Result<String, String> {
        transcribe_long(pcm, |p| self.transcribe(p))
    }
}

fn lock(s: &Mutex<Session>) -> std::sync::MutexGuard<'_, Session> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn argmax(v: &[f32]) -> usize {
    v.iter().enumerate().fold((0, f32::NEG_INFINITY), |best, (i, &x)| if x > best.1 { (i, x) } else { best }).0
}

impl Nano {
    fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
        let (cross_k, cross_v) = {
            let mut session = lock(&self.encoder);
            let mut out = session
                .run(ort::inputs!["wav" => Tensor::from_array(([1, pcm.len()], pcm.to_vec())).map_err(ort_err)?])
                .map_err(ort_err)?;
            (out.remove("cross_k").ok_or("the encoder has no cross_k")?, out.remove("cross_v").ok_or("the encoder has no cross_v")?)
        };
        // One dummy slot in the cache: ONNX Runtime refuses empty tensors; the offset counts it out (the bake-off's loop does the same).
        let dummy = || Tensor::from_array(([4usize, 1, 4, 1, 128], vec![0f32; 4 * 4 * 128])).map_err(ort_err).map(DynValue::from);
        let (mut self_k, mut self_v, mut slots) = (dummy()?, dummy()?, 1usize);
        let mut tokens: Vec<i64> = NANO_PROMPT.to_vec();
        let mut ids = vec![];
        let mut decoder = lock(&self.decoder);
        for _ in 0..(pcm.len() * 8 / RATE + 40) {
            let inputs = ort::inputs![
                "tokens" => Tensor::from_array(([1, tokens.len()], tokens.clone())).map_err(ort_err)?,
                "offset" => Tensor::from_array(([0usize; 0], vec![slots as i64 - 1])).map_err(ort_err)?,
                "self_k" => self_k, "self_v" => self_v,
                "cross_k" => &cross_k, "cross_v" => &cross_v,
            ];
            let mut out = decoder.run(inputs).map_err(ort_err)?;
            let next = {
                let (_, logits) = out.get("logits").ok_or("the decoder has no logits")?.try_extract_tensor::<f32>().map_err(ort_err)?;
                argmax(logits) as i64
            };
            slots = out.get("new_self_k").ok_or("the decoder has no new_self_k")?.try_extract_tensor::<f32>().map_err(ort_err)?.0[3] as usize;
            self_k = out.remove("new_self_k").ok_or("no new_self_k")?;
            self_v = out.remove("new_self_v").ok_or("no new_self_v")?;
            if next == NANO_END {
                break;
            }
            ids.push(next as usize);
            tokens = vec![next];
        }
        Ok(self.text(&ids))
    }

    /// The pieces as text: byte pieces (`<0x41>`) joined into characters, control pieces (`<|...|>`) dropped, the word-start mark as a space.
    fn text(&self, ids: &[usize]) -> String {
        let (mut out, mut bytes) = (String::new(), Vec::<u8>::new());
        let flush = |out: &mut String, bytes: &mut Vec<u8>| {
            if !bytes.is_empty() {
                out.push_str(&String::from_utf8_lossy(bytes));
                bytes.clear();
            }
        };
        for &i in ids {
            let p = self.pieces.get(i).map(String::as_str).unwrap_or("");
            if let Some(b) = p.strip_prefix("<0x").and_then(|h| h.strip_suffix('>')).filter(|h| h.len() == 2).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                bytes.push(b);
                continue;
            }
            flush(&mut out, &mut bytes);
            if !(p.starts_with("<|") && p.ends_with("|>")) {
                out.push_str(&p.replace('\u{2581}', " "));
            }
        }
        flush(&mut out, &mut bytes);
        out.trim().to_string()
    }
}

impl Parakeet {
    fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
        let (features, feature_len) = {
            let mut session = lock(&self.mel);
            let out = session
                .run(ort::inputs![
                    "waveforms" => Tensor::from_array(([1, pcm.len()], pcm.to_vec())).map_err(ort_err)?,
                    "waveforms_lens" => Tensor::from_array(([1usize], vec![pcm.len() as i64])).map_err(ort_err)?,
                ])
                .map_err(ort_err)?;
            let (shape, f) = out.get("features").ok_or("the mel graph has no features")?.try_extract_tensor::<f32>().map_err(ort_err)?;
            let (_, len) = out.get("features_lens").ok_or("the mel graph has no features_lens")?.try_extract_tensor::<i64>().map_err(ort_err)?;
            (Tensor::from_array(([shape[0] as usize, shape[1] as usize, shape[2] as usize], f.to_vec())).map_err(ort_err)?, len[0])
        };
        let (encoded, frames, steps) = {
            let mut session = lock(&self.encoder);
            let out = session
                .run(ort::inputs!["audio_signal" => features, "length" => Tensor::from_array(([1usize], vec![feature_len])).map_err(ort_err)?])
                .map_err(ort_err)?;
            let (shape, e) = out.get("outputs").ok_or("the encoder has no outputs")?.try_extract_tensor::<f32>().map_err(ort_err)?;
            let (_, lens) = out.get("encoded_lengths").ok_or("the encoder has no encoded_lengths")?.try_extract_tensor::<i64>().map_err(ort_err)?;
            // [1, channels, frames]: the length is clamped to the frames there are, as onnx-asr does for low-precision models.
            (e.to_vec(), shape[1] as usize, (lens[0].max(0) as usize).min(shape[2] as usize))
        };
        let total = encoded.len() / frames.max(1);
        let mut decoder = lock(&self.decoder);
        // The decoder's state: two [2, 1, 640] tensors, zero at the start.
        let (mut state1, mut state2) = (vec![0f32; 2 * 640], vec![0f32; 2 * 640]);
        let (mut tokens, mut t, mut emitted) = (Vec::<usize>::new(), 0usize, 0usize);
        let vocab = self.pieces.len();
        while t < steps {
            let column: Vec<f32> = (0..frames).map(|c| encoded[c * total + t]).collect();
            let last = tokens.last().copied().unwrap_or(self.blank) as i32;
            let out = decoder
                .run(ort::inputs![
                    "encoder_outputs" => Tensor::from_array(([1usize, frames, 1], column)).map_err(ort_err)?,
                    "targets" => Tensor::from_array(([1usize, 1], vec![last])).map_err(ort_err)?,
                    "target_length" => Tensor::from_array(([1usize], vec![1i32])).map_err(ort_err)?,
                    "input_states_1" => Tensor::from_array(([2usize, 1, 640], state1.clone())).map_err(ort_err)?,
                    "input_states_2" => Tensor::from_array(([2usize, 1, 640], state2.clone())).map_err(ort_err)?,
                ])
                .map_err(ort_err)?;
            let (_, scores) = out.get("outputs").ok_or("the decoder has no outputs")?.try_extract_tensor::<f32>().map_err(ort_err)?;
            let token = argmax(&scores[..vocab]);
            let step = argmax(&scores[vocab..]);
            if token != self.blank {
                state1 = out.get("output_states_1").ok_or("no output_states_1")?.try_extract_tensor::<f32>().map_err(ort_err)?.1.to_vec();
                state2 = out.get("output_states_2").ok_or("no output_states_2")?.try_extract_tensor::<f32>().map_err(ort_err)?.1.to_vec();
                tokens.push(token);
                emitted += 1;
            }
            if step > 0 {
                t += step;
                emitted = 0;
            } else if token == self.blank || emitted == self.max_per_step {
                t += 1;
                emitted = 0;
            }
        }
        Ok(tokens.iter().map(|&i| self.pieces[i].as_str()).collect::<String>().trim_start_matches(' ').to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32, amplitude: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| amplitude * (i as f32 * 0.09).sin()).collect()
    }

    fn quiet(seconds: f32) -> Vec<f32> {
        vec![0.0; (seconds * RATE as f32) as usize]
    }

    #[test]
    fn pieces_cut_at_pauses_and_never_exceed_30_s() {
        let clip = [tone(2.0, 0.3), quiet(0.5), tone(2.0, 0.3), quiet(0.2), tone(1.0, 0.3)].concat();
        let got = pieces(&clip);
        assert_eq!(got.len(), 2, "a 200 ms breath is no pause: {got:?}");
        assert!(got[0].end > 2 * RATE && got[0].end < 2 * RATE + RATE / 2, "the first cut is inside the pause");
        assert!(got[1].start >= got[0].end && got[1].end <= clip.len());
        assert!(pieces(&quiet(5.0)).is_empty(), "silence has no piece");
        // 70 s with no pause: cut at the limit, every piece within it, together the whole clip
        let long = tone(70.0, 0.3);
        let got = pieces(&long);
        assert!(got.len() >= 3 && got.iter().all(|r| r.len() <= 30 * RATE), "{got:?}");
        assert_eq!((got[0].start, got.last().unwrap().end), (0, long.len()));
        assert!(got.windows(2).all(|w| w[0].end == w[1].start), "no gap and no overlap");
    }

    /// Live words came out as "So. hello. good morning. everyone. How are we? doing?": each 300 ms pause ended a piece and the model read it
    /// alone. A live piece now ends where the finished text's stretches do: at 1.5 s of quiet, or at a pause once it is long.
    #[test]
    fn a_live_piece_ends_at_a_long_silence_or_at_a_pause_once_long() {
        let words = [tone(1.0, 0.3), quiet(0.5), tone(1.0, 0.3), quiet(0.5)].concat();
        assert_eq!(live_cut(&words), None, "short pauses between words: still one piece");
        let done = [words.clone(), quiet(1.6)].concat();
        let r = live_cut(&done).expect("1.5 s of quiet ends it");
        assert!(r.start < RATE / 10 && r.end > 2 * RATE + RATE / 2 && r.end < 3 * RATE, "both words in one piece: {r:?}");
        let r = live_cut(&[tone(1.0, 0.3), quiet(2.0), tone(1.0, 0.3)].concat()).expect("a long silence before more speech");
        assert!(r.end < RATE + RATE / 2, "only the first: {r:?}");
        let long: Vec<f32> = (0..8).flat_map(|_| [tone(2.0, 0.3), quiet(0.5)].concat()).collect();
        let r = live_cut(&long).expect("20 s with short pauses only is cut at a pause");
        assert!(r.len() <= LIVE_MAX && r.len() > LIVE_MAX - 3 * RATE, "{r:?}");
        assert_eq!(live_cut(&quiet(3.0)), None);
    }

    #[test]
    fn pieces_join_without_losing_or_doubling_words() {
        // three known clips with two seconds of quiet between them (a long silence: each is read alone, no overlap): 70 s of speech in all
        let clip = [tone(22.0, 0.2), quiet(2.0), tone(22.0, 0.3), quiet(2.0), tone(22.0, 0.4)].concat();
        let say = |p: &[f32]| {
            let top = p.iter().cloned().fold(0.0, f32::max);
            Ok(if top < 0.25 { "one three" } else if top < 0.35 { "two" } else { "three four" }.to_string())
        };
        assert_eq!(transcribe_long(&clip, say).unwrap(), "one three two three four");
        // pieces cut inside one long stretch: each piece is asked once, in order
        let seen = std::cell::RefCell::new(vec![]);
        let n = pieces(&tone(70.0, 0.3)).len();
        let text = transcribe_long(&tone(70.0, 0.3), |p| {
            seen.borrow_mut().push(p.len());
            Ok(format!("w{}", seen.borrow().len()))
        })
        .unwrap();
        assert_eq!(text, (1..=n).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" "));
        // The windows overlap at a cut (OVERLAP each side), so together they hold the whole clip and a little more, never a gap.
        assert!(seen.borrow().iter().sum::<usize>() >= 70 * RATE && seen.borrow().iter().sum::<usize>() <= 70 * RATE + 2 * OVERLAP * n, "{:?}", seen.borrow());
        assert_eq!(transcribe_long(&quiet(3.0), |_| Ok("never".into())).unwrap(), "");
        assert_eq!(transcribe_long(&tone(1.0, 0.3), |_| Err("model failed".into())), Err("model failed".into()));
    }

    /// Dictation minor 10: two windows of one cut that overlap are joined where their words agree, so the stop a model puts at the end of its audio and the
    /// capital it puts at the start of it (both made up by the cut) never reach the text.
    #[test]
    fn overlapping_windows_join_where_their_words_agree() {
        // 2 s each side of a cut inside "The kids love the new park": the left window ends "The kids." and the right one begins "In the conference room."
        let left = "We talked for hours about nothing. The meeting is at three in the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids.";
        let right = "In the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids love the new park near the river. I'll send the slides.";
        assert_eq!(merge_overlap(left, right), "We talked for hours about nothing. The meeting is at three in the conference room. I'm not sure, but I'll check. Good morning, everyone. The kids love the new park near the river. I'll send the slides.");
        // a sentence that really ends inside the overlap keeps its stop, from whichever window saw it whole
        assert_eq!(merge_overlap("It is late. We should go home now.", "We should go home now. Then we can eat."), "It is late. We should go home now. Then we can eat.");
        // case and punctuation don't stop words agreeing; the answer keeps one copy of the agreed words
        assert_eq!(merge_overlap("one two three four", "Three, four five six."), "one two three four five six.");
        // nothing agrees (a window the model misread): joined with a space, as before; and empty sides
        assert_eq!(merge_overlap("one two.", "alpha beta."), "one two. alpha beta.");
        assert_eq!((merge_overlap("", "a b"), merge_overlap("a b", "")), ("a b".to_string(), "a b".to_string()));
    }

    /// A model that reads the amplitude-coded words of its window as a speech model does at a cut: it opens with a capital and ends with a stop whatever
    /// the sentence was doing. Word k is 0.5 s of tone at amplitude 0.2 + 0.002 k; words 8 to a sentence ("w7." closes the first).
    fn model_of_words(pcm: &[f32]) -> Result<String, String> {
        const FRAMES_PER_WORD: usize = 8;
        let idx: Vec<i64> = pcm.chunks_exact(FRAME).map(|f| ((f.iter().fold(0f32, |m, x| m.max(x.abs())) - 0.2) / 0.002).round() as i64).collect();
        let mut words = vec![];
        let mut i = 0;
        while i < idx.len() {
            let n = idx[i..].iter().take_while(|k| **k == idx[i]).count();
            if n >= FRAMES_PER_WORD && idx[i] >= 0 {
                words.push(idx[i]);
            }
            i += n;
        }
        let mut out = String::new();
        let mut capital = true;
        for k in &words {
            let w = format!("w{k}");
            out += &(if capital { w.replacen('w', "W", 1) } else { w });
            capital = k % 8 == 7;
            out += if capital { ". " } else { " " };
        }
        if !out.is_empty() && !out.trim_end().ends_with('.') {
            out = format!("{}.", out.trim_end());
        }
        Ok(out.trim().to_string())
    }

    /// Dictation minor 10: speech with no pause for 70 s is cut where it must be (inside a sentence), and the text is the one the whole recording gives:
    /// the same words, one stop where each sentence ends, none where a cut fell.
    #[test]
    fn a_cut_inside_unbroken_speech_leaves_no_stray_stop() {
        let word = |k: usize| -> Vec<f32> { (0..RATE / 2).map(|i| (0.2 + 0.002 * k as f32) * (i as f32 * 0.09).sin()).collect() };
        let clip: Vec<f32> = (0..140).flat_map(word).collect(); // 70 s, 18 sentences
        let whole = model_of_words(&clip).unwrap();
        assert_eq!(whole.matches(". ").count() + 1, 18, "the stand-in model: {whole}");
        let got = transcribe_long(&clip, model_of_words).unwrap();
        assert_eq!(got, whole, "every cut inside a sentence leaves it whole");
        // the same where the cut falls at a short pause inside a sentence (the speaker's breath: 0.4 s between w49 and w50)
        let paused: Vec<f32> = (0..50).flat_map(word).chain(vec![0.0; RATE * 2 / 5]).chain((50..140).flat_map(word)).collect();
        assert_eq!(transcribe_long(&paused, model_of_words).unwrap(), whole, "a short pause is not a sentence end");
    }

    /// A speaker's short pauses (a comma's) don't cut the audio the model reads: it reads whole stretches up to 28 s, and cuts at a long silence (1.5 s) or
    /// where 28 s run out. Fragments of a word or two lose their context (a 70 s list read with pauses: 7.5% of the words wrong cut at every pause).
    #[test]
    fn short_pauses_stay_inside_a_piece_and_long_ones_cut() {
        let calls = |gap: f32| {
            let n = std::cell::Cell::new(0);
            let audio = [tone(5.0, 0.3), quiet(gap), tone(5.0, 0.3), quiet(gap), tone(5.0, 0.3)].concat();
            transcribe_long(&audio, |_| { n.set(n.get() + 1); Ok("x".into()) }).unwrap();
            n.get()
        };
        assert_eq!((calls(0.5), calls(1.0), calls(2.0)), (1, 1, 3));
        // 40 s of speech with 0.5 s pauses: at most 28 s a piece, so two (never one over the cap)
        let long = std::iter::repeat([tone(4.0, 0.3), quiet(0.5)].concat()).take(9).flatten().collect::<Vec<f32>>();
        let sizes = std::cell::RefCell::new(vec![]);
        transcribe_long(&long, |p| { sizes.borrow_mut().push(p.len()); Ok("x".into()) }).unwrap();
        assert!(sizes.borrow().len() == 2 && sizes.borrow().iter().all(|&n| n <= 28 * RATE + FRAME * 2), "{:?}", sizes.borrow());
    }

    #[test]
    fn live_settles_only_words_two_passes_agree_on() {
        let mut l = Live::new();
        assert_eq!(l.update("hello wor"), (String::new(), "hello wor".into())); // one pass: nothing settled yet
        assert_eq!(l.update("hello world how"), ("hello".into(), "world how".into())); // "hello" agreed; "wor" became "world"
        assert_eq!(l.update("hello world how are"), ("hello world how".into(), "are".into()));
        // a word agrees only if every word before it does: "big" is the same, but "a" before it changed
        let mut l = Live::new();
        l.update("a big plan");
        assert_eq!(l.update("the big plan"), (String::new(), "the big plan".into()));
        // a comma or a capital coming and going is not a disagreement
        let mut l = Live::new();
        l.update("hello, world");
        assert_eq!(l.update("Hello world again").0, "Hello world");
    }

    #[test]
    fn live_settled_text_never_shrinks() {
        let mut l = Live::new();
        l.update("one two three");
        assert_eq!(l.update("one two three four").0, "one two three");
        // a later pass that disagrees or is shorter changes nothing already settled
        assert_eq!(l.update("one too").0, "one two three");
        assert_eq!(l.update("").0, "one two three");
        let (settled, _) = l.update("one two three four five");
        assert!(settled.starts_with("one two three"));
        let mut last = 0;
        for p in ["a b", "a b c", "x", "a b c d", "a b c d e", "a"] {
            let n = l.update(p).0.len();
            assert!(n >= last);
            last = n;
        }
    }

    #[test]
    fn live_resets_at_a_pause_cut() {
        let mut l = Live::new();
        l.update("good morning every");
        l.update("good morning everyone");
        // the pause: the piece's last read is final, the next piece starts fresh and needs its own two agreeing passes
        assert_eq!(l.cut("good morning everyone"), ("good morning everyone".into(), String::new()));
        assert_eq!(l.update("today we"), ("good morning everyone".into(), "today we".into()));
        assert_eq!(l.update("today we start"), ("good morning everyone today we".into(), "start".into()));
        // a cut never loses settled words even if the last read is shorter
        assert_eq!(l.cut("today").0, "good morning everyone today we");
    }

    /// A cut keeps the settled words as they were (the typed text depends on them) and adds only the words beyond them.
    #[test]
    fn a_cut_keeps_the_settled_words_and_adds_only_what_follows() {
        let mut l = Live::new();
        l.update("Hello there, how are");
        assert_eq!(l.update("Hello there, how are you").0, "Hello there, how are");
        // the final read punctuates differently: the settled words stay, the new ones are added
        let mut l = Live::new();
        l.update("Hello there, how");
        l.update("Hello there, how are");
        assert_eq!(l.cut("Hello there. How are you?"), ("Hello there, how are you?".into(), String::new()));
        // so what was typed from the settled words is still a prefix, and live typing goes on
        assert!(l.update("today we").0.starts_with("Hello there, how are you?"));
    }
}
