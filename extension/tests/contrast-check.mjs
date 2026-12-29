// WCAG AA contrast (4.5:1) for the design tokens, light and dark. node extension/tests/contrast-check.mjs
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const path = join(dirname(fileURLToPath(import.meta.url)), "..", "styles", "tokens.css");
if (!existsSync(path)) {
  console.log(`FAIL no tokens at ${path}`);
  process.exit(1);
}
const css = readFileSync(path, "utf8");
// The light set is the :root block; the dark set is the [data-theme="dark"] block (the media-query copy must match it).
const block = (selector) => {
  const at = css.indexOf(selector);
  if (at < 0) return {};
  const body = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
  return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]]));
};
const light = block(":root {"), dark = block('[data-theme="dark"] {');
const lum = (hex) => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
const PAIRS = [["ink", "page"], ["ink", "surface"], ["muted", "page"], ["muted", "surface"], ["on-accent", "teal"], ["ink", "swash"]];
let failed = 0;
for (const [mode, set] of [["light", light], ["dark", dark]]) {
  for (const [fg, bg] of PAIRS) {
    if (!set[fg] || !set[bg]) { failed++; console.log(`FAIL ${mode} ${fg} on ${bg}: token missing`); continue; }
    const r = ratio(set[fg], set[bg]);
    const ok = r >= 4.5;
    if (!ok) failed++;
    console.log(`${ok ? "PASS" : "FAIL"} ${mode} ${fg} on ${bg}: ${r.toFixed(2)}:1`);
  }
}
// Dictation's states in the page's pill (content.js has its own palette, the same values as the tokens): the live words, the guessed ones at 62% opacity,
// the quiet note, the mic and wave in ink, and the recording dot and border (the error colour, a graphic: 3:1).
{
  const js = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "public", "content.js"), "utf8");
  const pick = (selector) => { const at = js.indexOf(selector); const body = js.slice(js.indexOf("{", at) + 1, js.indexOf("}", at)); return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]])); };
  const pill = { light: pick(".root {"), dark: { ...pick(".root {"), ...pick(".root.dark {") } };
  const mix = (fg, bg, a) => "#" + [1, 3, 5].map((i) => Math.round(parseInt(fg.slice(i, i + 2), 16) * a + parseInt(bg.slice(i, i + 2), 16) * (1 - a)).toString(16).padStart(2, "0")).join("");
  for (const [mode, set] of Object.entries(pill)) {
    const rows = [["settled words", set.ink, set.paper, 4.5], ["guessed words (62%)", mix(set.ink, set.paper, 0.62), set.paper, 4.5], ["the quiet note", set.muted, set.paper, 4.5],
      ["the stop square on its button", set.ink, set.hover, 4.5], ["the recording dot and border", set.fix, set.paper, 3]];
    for (const [name, fg, bg, need] of rows) {
      const r = ratio(fg, bg), ok = r >= need;
      if (!ok) failed++;
      console.log(`${ok ? "PASS" : "FAIL"} ${mode} dictation ${name}: ${r.toFixed(2)}:1 (needs ${need})`);
    }
  }
}
// The dark media-query copy and the [data-theme="dark"] block must hold the same values.
const mediaRoot = (() => { const at = css.indexOf("@media (prefers-color-scheme: dark)"); if (at < 0) return {}; const inner = css.indexOf("{", css.indexOf("{", at) + 1); const body = css.slice(inner + 1, css.indexOf("}", inner)); return Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]])); })();
const same = Object.keys(dark).length > 0 && Object.entries(dark).every(([k, v]) => mediaRoot[k] === v);
if (!same) failed++;
console.log(`${same ? "PASS" : "FAIL"} the system dark mode uses the same values as the Dark theme`);
process.exit(failed ? 1 : 0);
