"""stet.json: the four texts of "Some mistakes are on purpose", and what each model makes of them. The page's test holds the section to this file.

    HF_HUB_OFFLINE=1 uv run --no-sync python website/tools/stet.py

Nitpicky Standard is the app's own engine on the whole text. The other two are the bare models, one sentence at a time, as in the benchmarks.
"friend": its first and last sentences were changed after GECToR-2024's file was already gone. Until this is run
with that file, stet.json holds the other two models' answers to its middle sentence only, the one the page compares.
"""
import json, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from nitpicky_eval.all_models import raw_other  # noqa: E402

TEXTS = {
    "huck": ["You don't know about me without you have read a book by the name of The Adventures of Tom Sawyer; but that ain't no matter.",
             "That book was made by Mr. Mark Twain, and he told the truth, mainly."],
    "friend": ["So I think your going to love this place.", "Its tiny, loud, and the tacos are sooo good.", "We should of gone last week lol"],
    "weekend": ["My brother and me went hiking on saturday and got lost, definately my fault.", "Rained all day, didn't care.", "Feet hurt, heart full."],
    "argument": ["“I told you it would rain, you never listen,” she said.", "“Me? I never said nothing,” he said.", "Maybe he didnt.", "Maybe he just liked being wrong."],
}


def standard(texts):
    with tempfile.TemporaryDirectory() as d:
        steps, answers = Path(d, "in.json"), Path(d, "out.json")
        steps.write_text(json.dumps([{"op": "check", "text": t} for t in texts]), encoding="utf-8")
        subprocess.run([str(ROOT / "desktop/target/release/nitpicky-engine-cli.exe"), "check", str(ROOT / "data/app-grammar-2026-12-11/standard"), str(steps), str(answers)], check=True, capture_output=True)
        said = json.loads(answers.read_text(encoding="utf-8"))
    for i, answer in enumerate(said):
        assert not answer.get("maybe"), f"not left alone, the app holds a Maybe on: {texts[i]}"
        for e in sorted(answer["suggestions"], key=lambda e: -e["start"]):
            texts[i] = texts[i][:e["start"]] + e["replacement"] + texts[i][e["end"]:]
    return texts


said = {k: " ".join(v) for k, v in TEXTS.items()}
out = {k: {"said": t, "standard": s} for (k, t), s in zip(said.items(), standard(list(said.values())))}
for model in ("gector-2024", "coedit-large"):
    answers = iter(raw_other(model, [s for v in TEXTS.values() for s in v]))
    for k, v in TEXTS.items():
        out[k][model] = " ".join(next(answers) for _ in v)
# CoEdIT straightens curly quotes; that is typing, not a change of words.
text = json.dumps(out, ensure_ascii=False, indent=1).replace("“", '\\"').replace("”", '\\"')
Path(__file__).resolve().parents[1].joinpath("stet.json").write_text(text + "\n", encoding="utf-8", newline="\n")
