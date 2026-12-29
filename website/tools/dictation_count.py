"""Behind the home page's words on dictation: 200 sentences written the way people talk (shared/fixtures/dictation-cleanup.jsonl), read aloud by a
synthetic voice (nitpicky_eval/make_dictation_clips.py), through the app's own speech engine and clean-up. Writes dictation-count.json.

"um", "uh" and "hmm" left out 60 of 62 times, the correction kept 28 of 34 ("Tuesday, no, Wednesday"), a doubled word typed once
38 of 45, and nothing changed in 50 of 50 sentences with nothing to clean up. A synthetic voice doesn't mumble: real life is harder.

    uv run --no-sync python -m nitpicky_eval.make_dictation_clips       # once: the clips
    uv run --no-sync python website/tools/dictation_count.py        # from the repo root

The rules were written looking at every second clip (dictation_e2e.py, "build half"); `unseen` counts only the others.
"""
import json, re, sys, tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from nitpicky_eval.dictation_e2e import CLIPS, FILLERS, MODELS, run

NUMBERS = {w: str(n) for n, w in enumerate("one two three four five six seven eight nine ten eleven twelve".split(), 1)} | {"thirty": "30"}
words = lambda t: [NUMBERS.get(w, w) for w in re.sub(r"[^a-z0-9' ]+", " ", t.lower().replace("’", "'")).split()]
def doubled(text):
    w = [x for x in words(text) if x not in FILLERS]
    return sum(a == b for a, b in zip(w, w[1:]))
hum = FILLERS | {"hum"}  # how the speech model writes a spoken "hmm"

clips = json.loads((CLIPS / "manifest.json").read_text("utf-8"))
with tempfile.TemporaryDirectory() as d:
    a, b, c = (Path(d, n) for n in ("a.json", "b.json", "c.json"))
    a.write_text(json.dumps([str(CLIPS / m["wav"]) for m in clips]))
    run("transcribe", MODELS / "cohere-nano", a, b)
    heard = json.loads(b.read_text("utf-8"))
    a.write_text(json.dumps(heard))
    run("cleanup", a, c)
    typed = json.loads(c.read_text("utf-8"))

# which clips a line is about, and what counts as right
KINDS = {
    "ums": (lambda m: set(words(m["text"])) & FILLERS, lambda m, h, t: not set(words(t)) & hum),
    "doubled": (lambda m: doubled(m["text"]) > doubled(m["expected"]), lambda m, h, t: doubled(t) <= doubled(m["expected"])),
    "corrections": (lambda m: m["kind"] == "selfcorrect", lambda m, h, t: words(t) == words(m["expected"])),
    "untouched": (lambda m: m["kind"] == "unchanged", lambda m, h, t: t == h),
}
out = {"sentences": len(clips)}
for name, (about, right) in KINDS.items():
    rows = [(i, right(m, h, t), m["text"], t) for i, (m, h, t) in enumerate(zip(clips, heard, typed)) if about(m)]
    unseen = [ok for i, ok, *_ in rows if i % 2 == 0]
    out[name] = {"right": sum(r[1] for r in rows), "of": len(rows), "unseen": [sum(unseen), len(unseen)]}
    print(name, out[name], *(f"\n   {said}  =>  {t}" for _, ok, said, t in rows if not ok))
Path(__file__).with_name("dictation-count.json").write_text(json.dumps(out, indent=1) + "\n", "utf-8")
