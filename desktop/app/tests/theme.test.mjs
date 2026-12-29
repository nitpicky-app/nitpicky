// The Theme setting on the pages (ui/themeView.ts) and the files that wire it. Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { themeFor } from "../ui/themeView.ts";

const dark = { floating: "dark", page: null };
const light = { floating: "light", page: "light" };

test("the floating windows take the look behind the field", () => {
  assert.equal(themeFor(dark, "floating"), "dark");
  assert.equal(themeFor(light, "floating"), "light");
});

test("the settings and setup windows follow the system (no data-theme) when matching the app, else the choice", () => {
  assert.equal(themeFor(dark, "page"), null);
  assert.equal(themeFor({ floating: "light", page: "dark" }, "page"), "dark");
});

test("nothing from Rust yet, or something odd, sets nothing", () => {
  assert.equal(themeFor(null, "floating"), null);
  assert.equal(themeFor(undefined, "page"), null);
  assert.equal(themeFor({ floating: "sepia", page: 3 }, "floating"), null);
});

test("every window page follows the theme, and the light card palette is loaded after tokens.css", () => {
  for (const [file, kind] of [["pill", "floating"], ["card", "floating"], ["panel", "floating"], ["selbar", "floating"], ["wordcard", "floating"], ["overlay", "floating"], ["popup", "page"], ["welcome", "page"]]) {
    const src = readFileSync(new URL(`../ui/${file}.ts`, import.meta.url), "utf8");
    assert.ok(src.includes(`followTheme("${kind}")`), file);
    assert.ok(src.indexOf("tokens.css") < src.indexOf("theme.css"), `${file}: theme.css after tokens.css`);
  }
});

test("the palette is the extension's: the light card is the surface and ink of tokens.css", () => {
  const css = readFileSync(new URL("../ui/theme.css", import.meta.url), "utf8");
  assert.match(css, /--card:\s*var\(--surface\)/);
  assert.match(css, /--card-ink:\s*var\(--ink\)/);
});
