// The word card's synonyms and opposites (public/word-list.json, built by scripts/build_word_list.py from Open English WordNet).
// Run: node --test extension/tests/word-list.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, statSync } from "node:fs";

const url = new URL("../public/word-list.json", import.meta.url), labelsUrl = new URL("../public/word-labels.json", import.meta.url);

test("the word list has synonyms, opposites and forms, and stays small", () => {
  const t = { ...JSON.parse(readFileSync(url, "utf8")), labels: JSON.parse(readFileSync(labelsUrl, "utf8")) };
  // Two files: Firefox's add-on store reads no text file over 5 MB.
  for (const file of [url, labelsUrl]) assert.ok(statSync(file).size < 5_000_000, `${file.pathname}: ${statSync(file).size} bytes`);
  // Each part of speech is a list of meanings: [label, synonyms, opposites, 1 when the word is a more general one].
  assert.ok(t.words.happy.adjective.some((g) => g[2].includes("unhappy")));
  const meanings = Object.values(t.words).flatMap((parts) => Object.values(parts)).flat();
  assert.ok(meanings.every((g) => typeof t.labels[g[0]] === "string" && g[1].length <= 6 && g[2].length <= 6 && g[1].length + g[2].length));
  assert.ok(t.labels.every((l) => l.length <= 80 && !/[();]/.test(l)), t.labels.find((l) => l.length > 80 || /[();]/.test(l)));
  assert.ok(meanings.filter((g) => t.labels[g[0]] === "").length > 10_000, "a word with one meaning needs no name for it");
  assert.deepEqual(t.verb.go, ["goes", "went", "gone", "going"]);
  assert.deepEqual(t.verb.enjoy, ["enjoys", "enjoyed", "enjoyed", "enjoying"]);
  assert.equal(t.plural.child, "children");
  for (const w of ["brother", "bus", "camera", "focus", "formula", "forum", "gas"]) assert.equal(t.plural[w], undefined, `${w} takes the normal plural`);
  assert.deepEqual(t.verb.have, ["has", "had", "had", "having"]);
  assert.deepEqual(t.verb.do, ["does", "did", "done", "doing"]);
  assert.deepEqual(t.verb.be, ["is", "was|were", "been", "being"]);
  assert.deepEqual(t.verb.lay, ["lays", "laid", "laid", "laying"]);
  assert.deepEqual(t.verb.bear, ["bears", "bore", "borne", "bearing"]);
  assert.deepEqual(t.verb.halt, ["halts", "halted", "halted", "halting"]);
  assert.deepEqual(t.verb.wrap, ["wraps", "wrapped", "wrapped", "wrapping"]);
  assert.deepEqual(t.verb.ensure, ["ensures", "ensured", "ensured", "ensuring"]);
  assert.notEqual(t.verb.gap?.[1], "gaped"); // that is the past of "gape"
  assert.notEqual(t.verb.ad?.[1], "added"); // nor may a made-up form be another verb's
  assert.notEqual(t.verb.fee?.[1], "feed");
  for (const w of ["bind", "use"]) assert.ok(t.verb[w], w);
  assert.ok(t.graded.includes("bigger"));
});

test("its licence notice ships beside it", () => {
  const notice = readFileSync(new URL("../public/NOTICE-WordNet.txt", import.meta.url), "utf8");
  assert.match(notice, /Creative Commons Attribution 4\.0/);
  assert.match(notice, /Princeton/);
  const setup = readFileSync(new URL("../../desktop/setup/scripts/build-setup.mjs", import.meta.url), "utf8");
  assert.match(setup, /NOTICE-WordNet\.txt/, "the desktop setup packs it");
});
