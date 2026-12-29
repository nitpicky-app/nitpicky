"""dictation.json: three spoken messages (loudness, word times, and what the dictation engine typed). The page draws them; it plays nothing.

1. node extension/tests/voice-bench.mjs OUT/said --voices anna,george,jane --lines said.json     (SAID below, as a JSON list)
2. uv run --no-sync python website/tools/dictation.py OUT

Heard and typed are the engine's answers, never written by hand. Word times are Parakeet TDT's own token frames (80 ms).
"""
import difflib, json, re, subprocess, sys, wave
from pathlib import Path
import numpy as np, onnxruntime as ort

ROOT, SITE, OUT = Path(__file__).resolve().parents[2], Path(__file__).resolve().parents[1], Path(sys.argv[1]).resolve()
CLI, SPEECH = ROOT / "desktop/target/release/nitpicky-engine-cli.exe", ROOT / "data/onnx/speech"
SAID = [("anna", 0, "Um, hi Sam, so, um, I wanted to check if we're still on for Tuesday, no, Wednesday. Thanks, Maya."),
        ("george", 3, "Running late, sorry. Um, start without me. I'll be there at ten, no, eleven. Save me a bagel."),
        ("jane", 1, "So, um, the launch is on the twelfth, no, the fourteenth, and we'll need the the big room. Honestly, I can't wait.")]
PEAKS = 40  # bars a second

bare = lambda w: re.sub(r"[^a-z0-9']", "", w.lower())
def same(a, b):
    """For each word of a, its place in b, or None."""
    at = [None] * len(a)
    for i, j, n in difflib.SequenceMatcher(None, [bare(w) for w in a], [bare(w) for w in b], False).get_matching_blocks():
        for k in range(n): at[i + k] = j + k
    return at

def engine(*args): subprocess.run([str(CLI), *map(str, args)], check=True)

def heard_times(files):
    d = SPEECH / "parakeet-tdt-v3"; so = ort.SessionOptions(); so.intra_op_num_threads = 4
    mel, enc, dec = [ort.InferenceSession(str(d / f), so) for f in ("nemo128.onnx", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx")]
    vocab = {int(l.rsplit(" ", 1)[1]): l.rsplit(" ", 1)[0] for l in (d / "vocab.txt").read_text("utf-8").splitlines() if l.strip()}
    blank = max(vocab)
    for f in files:
        x = sound(f)
        feats, n = mel.run(None, {"waveforms": x[None], "waveforms_lens": np.array([len(x)], np.int64)})
        e, el = enc.run(None, {"audio_signal": feats, "length": n})
        s1 = np.zeros((2, 1, 640), np.float32); s2 = s1; last, t, still, words = blank, 0, 0, []
        while t < int(el[0]):
            o, _, n1, n2 = dec.run(None, {"encoder_outputs": e[:, :, t:t + 1], "targets": np.array([[last]], np.int32), "target_length": np.array([1], np.int32), "input_states_1": s1, "input_states_2": s2})
            o = o.reshape(-1); k, step = int(o[:blank + 1].argmax()), int(o[blank + 1:].argmax())
            if k != blank:
                last, s1, s2 = k, n1, n2
                piece, a, b = vocab[k], t * .08, (t + max(step, 1)) * .08
                if piece.startswith("\u2581") or not words: words.append([piece.replace("\u2581", ""), a, b])
                else: words[-1] = [words[-1][0] + piece, words[-1][1], b]
            still = still + 1 if step == 0 else 0
            t += step if step or (k != blank and still < 10) else 1
        yield words

def sound(f):
    with wave.open(str(f)) as w: return np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768

def times(words, heard):
    """[start, end] of each word written; one the timing model left out takes the gap it was said in."""
    at = same(words, [w for w, *_ in heard]); out = [heard[j][1:] if j is not None else None for j in at]
    for i, t in enumerate(out):
        if t is None: out[i] = [out[i - 1][1] if i else 0, next((u[0] for u in out[i + 1:] if u), out[i - 1][1] + .3)]
    return [[round(a, 2), round(b, 2)] for a, b in out]

def main():
    clips = [(f"said-{i + 1}", OUT / "said" / f"{v}-{n}.wav") for i, (v, n, _) in enumerate(SAID)]
    small = OUT / "16k"; small.mkdir(exist_ok=True)
    for name, f in clips:
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", f, "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", small / f"{name}.wav"], check=True)
    files = [small / f"{n}.wav" for n, _ in clips]
    (OUT / "files.json").write_text(json.dumps([f.as_posix() for f in files]))
    engine("transcribe", SPEECH / "cohere-nano", OUT / "files.json", OUT / "heard.json")
    heard = json.loads((OUT / "heard.json").read_text("utf-8"))
    (OUT / "cases.json").write_text(json.dumps([dict(text=t, prev="", before="", layout=i == 0, dialect="us") for i, t in enumerate(heard)]))
    engine("dictate", OUT / "cases.json", OUT / "typed.json")
    typed = [t["text"] for t in json.loads((OUT / "typed.json").read_text("utf-8"))]
    # the grammar model's fixes come after the clean-up: on these three it must have none, or the page would show less than the app does
    (OUT / "plain.json").write_text(json.dumps(heard))
    engine("cleanup", OUT / "plain.json", OUT / "checked.json", "--grammar", ROOT / "data/app-grammar-2026-12-11/standard")
    words_of = lambda t: [bare(w) for w in t.split()]
    for a, b in zip(typed, json.loads((OUT / "checked.json").read_text("utf-8"))): assert words_of(a) == words_of(b), (a, b)
    for (_, _, text), h in zip(SAID, heard): assert words_of(text) == words_of(h), (text, h)  # the words shown under the sound are the ones the engine heard
    parts = []
    for f, when in zip(files, heard_times(files)):
        x = sound(f); size = 16000 // PEAKS
        loud = [float(np.sqrt((x[i:i + size] ** 2).mean())) for i in range(0, len(x), size)]
        parts.append((when, round(len(x) / 16000, 2), [round(99 * (v / max(loud)) ** .7) for v in loud]))
    said = []
    for (_, _, text), h, t, (when, seconds, peaks) in zip(SAID, heard, typed, parts):
        words, kept = text.split(), same(text.split(), t.split())
        said.append(dict(typed=t, seconds=seconds, peaks=peaks, words=[[w, *s, int(k is None)] for w, s, k in zip(words, times(words, when), kept)]))
    (SITE / "dictation.json").write_text(json.dumps(said, ensure_ascii=False, separators=(",", ":")) + "\n", "utf-8", newline="\n")
    for s in said: print("cut:", " ".join(w for w, _, _, c in s["words"] if c), "| typed:", repr(s["typed"]), "|", [w for w in s["words"] if w[3]])
main()
