// The suggestions panel's pure part (ui/panelView.ts, which Panel.svelte renders): the tabs, the type counts, the Stats tiles, the empty lines, the order
// Accept all goes in, History. Run: npm test (node's type stripping reads the .ts; writing-tools.js is the extension's, as the panel loads it).
import { test } from "node:test";
import assert from "node:assert/strict";
import "../../../extension/public/writing-tools.js";
import { ACCEPT_ALL_WAIT_MS, TABS, chipText, countLabel, emptyLine, gradeNote, historyNote, nextToAccept, remember, selectedLabel, spent, statsOf, tabDir, tiles, typeCounts } from "../ui/panelView.ts";

test("the tabs are the extension's", () => {
  assert.deepEqual(TABS.map(([, label]) => label), ["Suggestions", "Stats", "History"]);
});

test("the type counts are the extension's: each type with its number, in its order, none for a type with none", () => {
  assert.equal(typeCounts([{ kind: "grammar" }, { kind: "spelling" }, { kind: "grammar" }, { kind: "clarity" }]), "Grammar 2 · Spelling 1 · Clarity 1");
  assert.equal(typeCounts([{ kind: "punctuation" }]), "Punctuation 1");
  assert.equal(typeCounts([{ kind: null }, {}]), "Grammar 2", "no type counts as grammar");
  assert.equal(typeCounts([]), "");
});

test("the chip says how many suggestions, or that it is checking", () => {
  assert.equal(chipText(0, "Idle"), "No suggestions");
  assert.equal(chipText(1, "Idle"), "1 suggestion");
  assert.equal(chipText(12, { Done: { partial: false } }), "12 suggestions");
  assert.equal(chipText(3, "Checking"), "Checking");
});

test("the empty line says what is going on", () => {
  assert.equal(emptyLine("Checking"), "Still checking.");
  assert.equal(emptyLine({ Done: { partial: false } }), "Nothing to fix");
  assert.match(emptyLine({ Done: { partial: true } }), /too long/);
  assert.equal(emptyLine({ Error: "The model isn't available." }), "The model isn't available.");
  assert.equal(emptyLine("Idle"), "Nothing to fix");
});

test("the counts are the extension's: words, characters, no spaces, sentences, minutes to read and to speak", () => {
  const s = statsOf("She goes to school every day. Nobody minds.");
  assert.deepEqual([s.words, s.characters, s.charactersNoSpaces, s.sentences], [8, 43, 36, 2]);
  assert.equal(countLabel(s), "8 words · 43 characters");
  assert.equal(countLabel(statsOf("Hi")), "1 word · 2 characters");
  assert.deepEqual(tiles(s).map(([, label]) => label), ["Words", "Characters", "No spaces", "Sentences", "Min to read", "Min to speak"]);
  assert.deepEqual(tiles(s).map(([value]) => value), ["8", "43", "36", "2", "<1", "<1"]);
  assert.deepEqual(tiles(statsOf("word ".repeat(1500))).map(([value]) => value).slice(4), ["6", "12"], "238 and 130 words a minute");
  assert.equal(tiles(statsOf("word ".repeat(2000)))[0][0], "2,000", "thousands separated");
});

test("the reading level needs 30 words", () => {
  assert.match(gradeNote(statsOf("Short.")), /at least 30 words/);
  assert.match(gradeNote(statsOf("The quick brown fox jumps over the lazy dog. ".repeat(4))), /^Reads at about grade \d+\./);
});

test("Accept all goes last in the text first, and only through what was on the list when it was clicked", () => {
  const item = (id, original, replacement, start) => ({ id, original, replacement, reason: "", start });
  const list = [item(1, "a", "an", 0), item(2, "b", "bee", 40), item(3, "c", "see", 20)];
  const todo = list.map(({ original, replacement }) => ({ original, replacement }));
  assert.equal(nextToAccept(todo, list).id, 2, "the one at 40");
  const next = spent(todo, { original: "b", replacement: "bee" });
  assert.equal(next.length, 2);
  assert.equal(nextToAccept(next, [item(9, "a", "an", 0), item(8, "c", "see", 20), item(7, "new", "newer", 60)]).id, 8, "ids change on a recheck; the words are what it goes by, and the new one is left out");
  assert.equal(nextToAccept([{ original: "a", replacement: "an" }], [{ ...item(1, "a", "an", 0), kind: "maybe" }]), null, "one Nitpicky isn't sure of never goes in with Accept all");
  assert.equal(nextToAccept([], list), null);
  assert.equal(nextToAccept(todo, []), null);
  assert.deepEqual(spent(todo, { original: "zzz", replacement: "y" }), todo, "nothing spent for words not on it");
  assert.ok(ACCEPT_ALL_WAIT_MS >= 3000, "it waits a model's recheck");
});

test("History keeps the newest first, at most 50", () => {
  let list = [];
  for (let i = 0; i < 60; i++) list = remember(list, i);
  assert.equal(list.length, 50);
  assert.equal(list[0], 59);
  assert.match(historyNote, /clears when Nitpicky restarts/);
});

test("a tab change slides forwards to a later tab and back to an earlier one", () => {
  assert.equal(tabDir("suggestions", "stats"), "tab-next");
  assert.equal(tabDir("history", "suggestions"), "tab-back");
});

test("the pill's selection line is the extension's: the count, then the suggestions inside the selection, none when there are none", () => {
  assert.equal(selectedLabel("Hi there", 0), "2 words · 8 characters selected");
  assert.equal(selectedLabel("Hi there", 1), "2 words · 8 characters selected · 1 suggestion");
  assert.equal(selectedLabel("Hi there", 3), "2 words · 8 characters selected · 3 suggestions");
});
