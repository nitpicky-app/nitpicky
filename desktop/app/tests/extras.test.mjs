// The extras' settings toggles (ui/extrasView.ts), on the real extension/public/ui-strings.json, and that the
// wording is the extension's own (its Tools tab and setup page say the same). Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { toggles, voiceGroups } from "../../../extension/lib/ui/extrasView.ts";

const ext = (name) => readFileSync(new URL(`../../../extension/${name}`, import.meta.url), "utf8");
const strings = JSON.parse(ext("public/ui-strings.json"));

test("the toggles are the extension's three, in its order, labelled from ui-strings.json", () => {
  assert.deepEqual(toggles().map((t) => t.key), ["wordLookup", "citations", "readAloud"]);
  assert.deepEqual(toggles().map((t) => t.label), ["Word lookup", "Find sources", "Read aloud"]);
  for (const t of toggles()) assert.deepEqual([t.label, t.help], [strings.extras[t.key].label, strings.extras[t.key].help]);
});

test("each label and help line is the extension's: both popups draw the same Extras, and its setup page says the same words", () => {
  assert.match(ext("entrypoints/popup/Tools.svelte"), /import Extras from "\.\.\/\.\.\/lib\/ui\/Extras\.svelte"/);
  assert.match(readFileSync(new URL("../ui/PopupTools.svelte", import.meta.url), "utf8"), /extension\/lib\/ui\/Extras\.svelte/);
  const theirs = ext("entrypoints/setup/Extras.svelte");
  for (const t of toggles()) {
    assert.ok(theirs.includes(t.label), `label ${t.label}`);
    assert.ok(theirs.includes(t.help), `help for ${t.key}`);
  }
  assert.doesNotMatch(theirs, /Humaniz/);
  assert.equal(strings.extras.voice.label, "Voice");
});

test("the voice list is the extension's catalog, the default first", () => {
  const groups = voiceGroups();
  assert.deepEqual(groups.map((g) => g.label), ["British", "American"]);
  assert.deepEqual(groups[0].voices[0], { id: "alba", name: "Alba" });
  assert.equal(groups.flatMap((g) => g.voices).length, 9);
});

// --- The voice's speed, and the rest of the extras
import { speedSlider, speedText } from "../../../extension/lib/ui/extrasView.ts";

test("the reading speed slider: its words and range", () => {
  assert.deepEqual(speedSlider, { key: "voiceSpeed", label: "Reading speed", min: 0.7, max: 1.5, step: 0.1 });
  assert.equal(speedText(1.3), "1.3×");
  assert.equal(speedText(1), "1.0×");
});
