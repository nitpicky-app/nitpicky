// The word card's content (ui/wordView.ts), on the real ui-strings.json, and that it says what the extension's word
// card says (content.js wordHtml / showWord). Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { backLabel, fill, headNote, hear, loading, offlineText, noEntry, creditText, replaceLabel, WORD_STRINGS } from "../ui/wordView.ts";

const content = readFileSync(new URL("../../../extension/public/content.js", import.meta.url), "utf8");
const strings = JSON.parse(readFileSync(new URL("../../../extension/public/ui-strings.json", import.meta.url), "utf8"));

test("the card's wording is ui-strings.json's `word` group", () => {
  assert.deepEqual(WORD_STRINGS, strings.word);
  assert.equal(fill("Hear {word}", "budget"), "Hear budget");
  assert.equal(loading("budget"), 'Looking up "budget".');
  assert.equal(noEntry("budget"), 'No dictionary entry for "budget".');
  assert.equal(hear("budget"), "Hear budget");
  assert.equal(offlineText, "Couldn't reach the dictionary. Check your connection and try again.");
});

test("and the extension says the same: its word card has these labels and lines", () => {
  for (const literal of [strings.word.synonyms, strings.word.antonyms, strings.word.also, strings.word.general, strings.word.source, strings.word.hearTitle, strings.word.offline, "Looking up \\\"", "No dictionary entry for \\\"", "Showing the base form of", "CC BY-SA 4.0", "Open English WordNet (CC BY 4.0)", "Replace with \"", "Back to "]) {
    assert.ok(content.includes(literal.replace(/\\"/g, '"')) || content.includes(literal), literal);
  }
});

test("a word shown as another (a base form, or an entry that points elsewhere) says so, as the extension does", () => {
  assert.equal(headNote({ word: "box", meanings: [] }, "boxes"), 'Showing the base form of "boxes".');
  assert.equal(headNote({ word: "brain rot", note: "Alternative form of brain rot", meanings: [] }, "brainrot"), '"brainrot": Alternative form of brain rot.');
  assert.equal(headNote({ word: "Budget", meanings: [] }, "budget"), "", "only a capital differs: nothing to say");
  assert.equal(creditText, "From Wiktionary (CC BY-SA 4.0) and Open English WordNet (CC BY 4.0).");
});

test("a synonym's view has Back and Replace, worded as the extension's", () => {
  assert.equal(backLabel("liked"), "Back to liked");
  assert.equal(replaceLabel("enjoyed"), 'Replace with "enjoyed"');
});

// --- The credit's "Wiktionary" is a link, as in the extension
import { creditAfter, creditBefore } from "../ui/wordView.ts";
import { lookup } from "../ui/extras.ts";

const card = readFileSync(new URL("../ui/WordCard.svelte", import.meta.url), "utf8");

test("the credit reads as the extension's line, with the name as a link that Rust opens on the click", () => {
  assert.equal(`${creditBefore}${WORD_STRINGS.source}${creditAfter}`, creditText);
  assert.ok(content.includes('<a href="${escapeHtml(source)}" target="_blank" rel="noopener noreferrer">Wiktionary</a> (CC BY-SA 4.0) and Open English WordNet (CC BY 4.0).'), "the extension's credit is a link");
  assert.ok(card.includes("<a href={source} onclick={(e) => openSource(e, source)}>{WORD_STRINGS.source}</a>"), "the card's credit is a link to the entry");
  assert.ok(/event\.preventDefault\(\);\s*try \{\s*await invoke\("open_link", \{ url \}\)/.test(card), "a click asks Rust to open it, and the webview doesn't navigate itself");
});

test("a real entry's source is a link link.rs opens: https://en.wiktionary.org/ and a path of plain, quoted ASCII", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => String(url).includes("action=parse") ? Response.json({ parse: { wikitext: "" } }) : Response.json({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "A thing." }] }] });
  try {
    for (const word of ["budget", "don't", "café", "rock 'n' roll", "x-ray"]) {
      const looked = await lookup(word, true);
      if (looked.state !== "ok") continue; // not a lookup word: nothing to link
      const path = looked.entry.source.replace(/^https:\/\/en\.wiktionary\.org\//, "");
      assert.notEqual(path, looked.entry.source, word);
      assert.ok(path && /^[\x21-\x7e]+$/.test(path) && !/["<>\^`{|}]/.test(path), `${word}: ${looked.entry.source}`);
    }
    assert.equal((await lookup("budget", true)).entry.source, "https://en.wiktionary.org/wiki/budget");
  } finally {
    globalThis.fetch = real;
  }
});

test("the desktop card offers the same synonyms as the extension, with what each would go in as", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => String(url).includes("action=parse") ? Response.json({ parse: { wikitext: "==English==\n===Verb===\n# x\n#: {{syn|en|enjoy}}\n" } })
    : Response.json({ en: [{ partOfSpeech: "Verb", definitions: [{ definition: "To enjoy." }] }] });
  try {
    const looked = await lookup("likes", true);
    assert.equal(looked.state, "ok");
    const enjoy = looked.entry.meanings[0].synonyms.flatMap((g) => g.words).find((s) => s.word === "enjoy");
    assert.ok(enjoy, JSON.stringify(looked.entry.meanings[0].synonyms));
  } finally {
    globalThis.fetch = real;
  }
});
