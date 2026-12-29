"""desktop/app/src-tauri/icons/icon.ico from the PNGs render-icons.mjs writes: the 16 px drawing at 16, the full logo (scaled
down from 512) at the other sizes the old file had.

uv run --no-sync python -I extension/tools/make-ico.py   (after node extension/tools/render-icons.mjs)
"""
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
big = Image.open(ROOT / "desktop/app/src-tauri/icons/icon.png").convert("RGBA")
small = Image.open(ROOT / "extension/public/icons/icon-16.png").convert("RGBA")
images = [small] + [big.resize((s, s), Image.LANCZOS) for s in (24, 32, 48, 64, 256)]
out = ROOT / "desktop/app/src-tauri/icons/icon.ico"
images[-1].save(out, format="ICO", sizes=[im.size for im in images], append_images=images[:-1])
got = Image.open(out)
assert got.info["sizes"] == {im.size for im in images}, got.info["sizes"]
got.size = (16, 16)
assert got.convert("RGBA").tobytes() == small.tobytes(), "the 16 px entry is not the 16 px drawing"
print(out.relative_to(ROOT), sorted(got.info["sizes"]))
