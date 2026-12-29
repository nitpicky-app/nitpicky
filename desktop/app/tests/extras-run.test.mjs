// What the panel's extras do (ui/extras.ts), on the real extension/public/writing-tools.js. Sources and Word lookup make no network call unless their setting is on (fetch is injected). Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { findSources, lookup, withCitation, sayWord } from "../ui/extras.ts";

const tools = globalThis.NitpickyTools;
const TEXT = "The committee met on Monday and approved the budget for 2025.";

/// `fetch` replaced by a counter that answers like Crossref and Wiktionary; restored by `done()`.
function network() {
  const calls = [], real = globalThis.fetch;
  globalThis.fetch = async (url) => {
    calls.push(String(url));
    if (String(url).includes("crossref")) return Response.json({ message: { items: [{ title: ["A study of budgets"], DOI: "10.1/abc", author: [{ family: "Smith" }], issued: { "date-parts": [[2020]] }, "container-title": ["Journal"] }] } });
    if (String(url).includes("action=parse")) return Response.json({ parse: { wikitext: "" } });
    return Response.json({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "A <b>thing</b> said." }] }] });
  };
  return { calls, done: () => { globalThis.fetch = real; } };
}

test("Find sources and Word lookup make no network call while their setting is off", async () => {
  const net = network();
  try {
    await assert.rejects(findSources(TEXT, false), /off/);
    assert.deepEqual(await lookup("budget", false), { state: "off" });
    assert.equal(net.calls.length, 0, net.calls.join(", "));
  } finally { net.done(); }
});

test("with the settings on they use the extension's functions: Crossref for the text, Wiktionary for one word", async () => {
  const net = network();
  try {
    const found = await findSources(TEXT, true);
    assert.equal(found[0].title, "A study of budgets");
    assert.ok(net.calls.length === 1 && net.calls[0].startsWith("https://api.crossref.org/works?"), net.calls.join(", "));
    net.calls.length = 0;
    const word = await lookup("budget", true);
    assert.equal(word.state, "ok");
    assert.ok(net.calls.length >= 1 && net.calls.every((u) => u.startsWith("https://en.wiktionary.org/")), net.calls.join(", "));
    // Only a dictionary word leaves: something that isn't one never reaches the network, on or off.
    net.calls.length = 0;
    assert.deepEqual(await lookup("two words", true), { state: "not-a-word" });
    assert.deepEqual(await lookup("https://x.test/?a=b", true), { state: "not-a-word" });
    assert.equal(net.calls.length, 0);
  } finally { net.done(); }
});

test("Add citation puts the in-text citation inside the sentence's closing punctuation, as the extension does", () => {
  const source = { title: "A study of budgets", doi: "10.1/abc", authors: ["Smith"], year: 2020, venue: "Journal" };
  assert.equal(withCitation("They learned a lot.", source), "They learned a lot (Smith, 2020).");
  assert.equal(withCitation("They learned a lot", source), "They learned a lot (Smith, 2020)");
});

test("a word is said as the extension says it: a person's recording, then Read aloud's voice if on, then the system voice", async () => {
  const log = [];
  const how = (over = {}) => ({ play: async (u) => { log.push(`play ${u}`); return true; }, readAloud: async (w) => { log.push(`voice ${w}`); }, system: (w) => log.push(`system ${w}`), ...over });
  const url = "https://commons.wikimedia.org/wiki/Special:FilePath/En-us-budget.ogg";
  assert.equal(await sayWord({ word: "budget", audio: url }, how()), "recording");
  assert.deepEqual(log.splice(0), [`play ${url}`]);
  // The recording can't be played (or there is none): Read aloud's voice when it is on, else the system voice.
  assert.equal(await sayWord({ word: "budget", audio: url }, how({ play: async () => false })), "voice");
  assert.equal(await sayWord({ word: "budget" }, how({ readAloud: null })), "system");
  assert.equal(await sayWord({ word: "budget", audio: url }, how({ play: async () => false, readAloud: null })), "system");
  assert.deepEqual(log.splice(0), ["voice budget", "system budget", "system budget"]);
  // A recording address that isn't Wikimedia Commons' is never played.
  assert.equal(await sayWord({ word: "budget", audio: "https://evil.test/a.ogg" }, how({ readAloud: null })), "system");
  assert.deepEqual(log.splice(0), ["system budget"]);
});

test("the word's speaker is loading in the call itself, and keeps the bars up until playback ends", async () => {
  const seen = [];
  const url = "https://commons.wikimedia.org/wiki/Special:FilePath/En-us-budget.ogg";
  const how = (over = {}) => ({ shown: (s) => seen.push(s), play: async () => { seen.push("play"); return true; }, readAloud: async () => { seen.push("voice"); }, system: () => seen.push("system"), ...over });
  let finish;
  const asked = sayWord({ word: "budget", audio: url }, how({ play: async (_, ended) => { finish = ended; return true; } }));
  assert.equal(seen[0], "loading", "the first thing it does, before it asks for any sound");
  await asked;
  assert.deepEqual(seen.splice(0), ["loading", "speaking"]);
  finish();
  assert.deepEqual(seen.splice(0), ["idle"]);
  await sayWord({ word: "budget", audio: url }, how({ play: async () => false }));
  assert.deepEqual(seen.splice(0), ["loading", "voice"], "Read aloud's own reports take it from here");
  await sayWord({ word: "budget" }, how({ readAloud: null }));
  assert.deepEqual(seen.splice(0), ["loading", "system", "speaking"]);
  await assert.rejects(sayWord({ word: "budget" }, how({ readAloud: async () => { throw new Error("Read aloud is off"); } })), /off/);
  assert.deepEqual(seen.splice(0), ["loading", "idle"], "a refused ask puts the speaker back");
});

// --- The rest of the extras

import { readFileSync } from "node:fs";
import { citationPlan, sourceLink, swapped } from "../ui/extras.ts";

const content = readFileSync(new URL("../../../extension/public/content.js", import.meta.url), "utf8");
const SOURCE = { title: "A study of budgets", doi: "10.1/abc", authors: ["Smith"], year: 2020, venue: "Journal" };

test("Add citation: the citation in the sentence and the reference at the end, as the extension's addCitation builds them", async () => {
  const doc = "Intro.\nThey learned a lot. More.";
  const plan = await citationPlan("They learned a lot.", SOURCE, async () => doc);
  assert.equal(plan.text, "They learned a lot (Smith, 2020).");
  assert.equal(plan.reference, tools.referenceAddition(doc, SOURCE), "the extension's own function decides what goes at the end");
  assert.equal(plan.reference, `\n\nReferences\n${tools.citation(SOURCE)}`, "no heading yet: a heading and the entry");
  assert.equal(plan.note, null);
});

test("Add citation: an existing References heading gets just the entry, and a source already listed gets nothing", async () => {
  const entry = tools.citation(SOURCE);
  const withHeading = "Text.\n\nReferences\nOther, A. (2019). Something.";
  assert.equal((await citationPlan("Text.", SOURCE, async () => withHeading)).reference, `\n${entry}`);
  const listed = `Text.\n\nReferences\n${entry}`;
  assert.equal((await citationPlan("Text.", SOURCE, async () => listed)).reference, "", "de-duplicated");
  // The same source a second time in one writing session: the second Add citation finds it listed.
  assert.equal((await citationPlan("Text.", SOURCE, async () => `Text. (Smith, 2020)\n\nReferences\n${entry}`)).reference, "");
});

test("Add citation: a field that can't be read whole still gets the citation, and says the reference wasn't added", async () => {
  const plan = await citationPlan("They learned a lot.", SOURCE, async () => { throw "This text is too long to read in full."; });
  assert.equal(plan.text, "They learned a lot (Smith, 2020).");
  assert.equal(plan.reference, "");
  assert.match(plan.note, /reference list wasn't added/);
  assert.match(plan.note, /Copy/);
});

test("a source's Open link is the extension's DOI link, and a source with no DOI has none", () => {
  assert.equal(sourceLink(SOURCE), tools.doiLink("10.1/abc"));
  assert.equal(sourceLink(SOURCE), "https://doi.org/10.1/abc");
  assert.equal(sourceLink({ ...SOURCE, doi: "10.1000/a(b)#c" }), "https://doi.org/10.1000/a(b)%23c");
  assert.equal(sourceLink({ ...SOURCE, doi: "" }), null);
  assert.ok(content.includes('s.doi ? `<a href="${escapeHtml(tools.doiLink(s.doi))}"'), "the extension builds its Open link the same way");
});

test("a synonym takes on the word's capitals, as the extension's chips do", () => {
  assert.equal(swapped("happy", "glad"), "glad");
  assert.equal(swapped("Happy", "glad"), "Glad");
  assert.equal(swapped("HAPPY", "glad"), "GLAD");
  assert.ok(content.includes("tools.matchCapitals(button.dataset.swap, word)"));
});
