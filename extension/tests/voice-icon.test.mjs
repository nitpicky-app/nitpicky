// The Read aloud icons (public/icons.js voiceHtml, styles/voice.css): loading and speaking, the same in the extension and the desktop app.
//   node --test extension/tests/voice-icon.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");
await import("../public/icons.js");
const icons = globalThis.NitpickyIcons;
const css = read("../styles/voice.css");

test("loading is the speaker with two arcs that warm up; speaking is five bars; each has a stop square for hover", () => {
  const loading = icons.voiceHtml("loading"), speaking = icons.voiceHtml("speaking");
  assert.match(loading, /class="icon voice-icon voice-loading"/);
  assert.equal([...loading.matchAll(/class="arc a\d"/g)].length, 2);
  assert.equal([...speaking.matchAll(/class="bar b\d"/g)].length, 5);
  for (const svg of [loading, speaking]) {
    assert.match(svg, /aria-hidden="true"/);
    assert.match(svg, /class="stop"/, "the hover shape that says a click stops it");
    assert.match(svg, /stroke-width="2"/, "the other icons' stroke");
    assert.doesNotMatch(svg, /#[0-9a-f]{3,6}|rgb/i, "no colour of its own: it takes the button's");
  }
  assert.equal(icons.voiceHtml("idle"), icons.html("volume-2"), "at rest it is the ordinary speaker");
});

test("the motion is transforms and opacity only, loops only inside the two states, and is off under reduced motion", () => {
  assert.doesNotMatch(css, /#[0-9a-f]{3,6}\b|rgb/i, "colours come from the buttons and tokens, never from here");
  const animated = [...css.matchAll(/@keyframes[^{]+\{([\s\S]*?\}\s*)\}/g)].map((m) => m[1]);
  assert.ok(animated.length >= 2);
  for (const body of animated) assert.doesNotMatch(body.replace(/transform:[^;}]*|opacity:[^;}]*/g, ""), /[a-z-]+:\s*[^;}]+/, "only transform and opacity inside keyframes");
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)[\s\S]*animation: none/);
  assert.match(css, /:is\(button, \[role="button"\]\):is\(:hover, :focus-visible\)/, "the stop square shows on hover and keyboard focus");
});

test("the page script's copy of the rules is the file's", () => {
  const norm = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ").trim();
  assert.ok(norm(read("../public/content.js")).includes(norm(css)), "content.js STYLE holds voice.css, whole");
});
