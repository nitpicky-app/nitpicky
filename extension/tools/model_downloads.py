"""Writes extension/lib/model-downloads.json: what both apps' Download buttons fetch, with each file's size and SHA-256, from the local files.
Run it again after a model file changes:  python extension/tools/model_downloads.py
With --stage <folder> it also lays the files out as the Hugging Face repos hold them (hard links: no extra space), one folder per repo, ready to upload.
The repos' pages are written on Hugging Face, so nothing here touches them."""
import argparse, hashlib, json, os, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HEADS = ["head-possessive.json", "head-punct.json", "head-soundalike.json"]
STANDARD, LARGE, LIGHT, GGUF = (ROOT / "data" / p for p in ("onnx/se2-heads", "onnx/large-g22", "onnx/light-lre1-ship", "models"))
DEBERTA = ROOT / "data/onnx/deberta-large-gotutiyan"  # nitpicky_model/onnx_export.py on gotutiyan/gector-deberta-large-5k; config.json holds its strictness
same = lambda folder, names: {n: folder / n for n in names}
# id: (repo, {name in the repo and in the apps' folders: local file}). fp16 for Standard and Thorough: the same suggestions as fp32 in both engines, half the size.
SETS = {
    "standard": ("grammar-standard", {"model.onnx": STANDARD / "model.fp16.onnx", "easy.onnx": STANDARD / "easy.fp16.onnx", **same(STANDARD, [
        "config.json", "tokenizer.json", "verb-form-vocab.txt", "spelling.json", *HEADS, "mlm.f16.onnx", "detector.f16.onnx", "gap.f16.onnx", "mlm.json", "mlm-tokenizer.json"])}),
    "light": ("grammar-light", {"model.onnx": LIGHT / "model.int8-heads.onnx", "easy.onnx": LIGHT / "easy.int8.onnx",
        **same(LIGHT, ["config.json", "tokenizer.json", "verb-form-vocab.txt", "spelling.json", *HEADS])}),
    "thorough": ("grammar-thorough", {"model.onnx": LARGE / "model.fp16.onnx", **same(LARGE, ["config.json", "tokenizer.json"])}),
    "deberta-large": ("gector-deberta-large-5k-onnx", same(DEBERTA, ["config.json"]) | {"model.onnx": DEBERTA / "model.fp16.onnx"}),
    "12b": ("grammar-12b", same(GGUF, ["nitpicky-grammar-12b.Q4_K_M.gguf"])),
    "rewriter-2b": ("rewriter-2b", {"nitpicky-rewriter-2b.Q8_0.gguf": GGUF / "nitpicky-rewriter-2b-rs2b.Q8_0.gguf"}),
    "rewriter-4b": ("rewriter-4b", {"nitpicky-rewriter-4b-rs4d.Q8_0.gguf": GGUF / "nitpicky-rewriter-4b-rs4d.Q8_0.gguf"}),
}

VOICE = ROOT / "data/pocket-tts"
# Not in the Download buttons' list: extension/public/pocket-tts.js takes it from its first homes, and from here when one is gone.
COPIES = {"pocket-tts-english": {**same(VOICE, ["bundle.json", "tokenizer.model", "text_conditioner_int8.onnx", "flow_lm_main_int8.onnx", "flow_lm_flow_int8.onnx", "mimi_decoder_int8.onnx"]),
                                 **{p.name: p for p in sorted((VOICE / "voices").glob("*.safetensors"))}}}
MIRRORS = ("gector-deberta-large-5k-onnx", "pocket-tts-english")  # other people's models, kept off the organisation's page
owner = lambda repo: "motrky" if repo in MIRRORS else "nitpicky-app"

def lay_out(folder, files):
    folder.mkdir(parents=True, exist_ok=True)
    for n, p in files.items():
        (folder / n).unlink(missing_ok=True)
        os.link(p, folder / n)

def size_at(url):
    try:
        with urllib.request.urlopen(urllib.request.Request(url, method="HEAD"), timeout=20) as r:
            return int(r.headers["Content-Length"])
    except OSError:
        return None

def sha(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--stage", type=Path)
    ap.add_argument("--check", action="store_true", help="after publishing: every file of the list and the voice copy is there, without a token, at its size")
    args = ap.parse_args()
    if args.check:
        listed = json.loads((ROOT / "extension/lib/model-downloads.json").read_text(encoding="utf-8"))
        want = {f"{m['repo']}/resolve/main/{f['name']}": f["bytes"] for m in listed for f in m["files"]}
        want |= {f"{owner(repo)}/{repo}/resolve/main/{n}": p.stat().st_size for repo, files in COPIES.items() for n, p in files.items()}
        missing = [url for url, size in want.items() if size_at(f"https://huggingface.co/{url}") != size]
        print(*missing, f"{len(want) - len(missing)} of {len(want)} files are there", sep="\n")
        raise SystemExit(bool(missing))
    stage = args.stage
    out = []
    for id_, (repo, files) in SETS.items():
        out.append({"id": id_, "repo": f"{owner(repo)}/{repo}", "files": [{"name": n, "bytes": p.stat().st_size, "sha256": sha(p)} for n, p in sorted(files.items())]})
        print(id_, round(sum(f["bytes"] for f in out[-1]["files"]) / 1e6), "MB")
        if stage:
            lay_out(stage / repo, files)
    for repo, files in COPIES.items() if stage else ():
        lay_out(stage / repo, files)
    (ROOT / "extension/lib/model-downloads.json").write_text(json.dumps(out, indent=1) + "\n", encoding="utf-8", newline="\n")
