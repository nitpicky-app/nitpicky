// What the word card offers for a word, and the form a chosen word goes in as (writing-tools.js formsFor / withOffers), on the real
// word list. Run: node --test extension/tests/word-offers.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "../public/writing-tools.js";

const { formsFor, withOffers } = globalThis.NitpickyTools;
const read = (file) => JSON.parse(readFileSync(new URL(`../public/${file}`, import.meta.url), "utf8"));
const T = { ...read("word-list.json"), labels: read("word-labels.json") };
const entry = (word, part, synonyms = [], target = null) => ({ word, meanings: [{ part, synonyms, antonyms: [], definitions: [{ text: "x", target }] }] });
const listed = (groups) => groups.flatMap((g) => g.words);
const words = (groups) => listed(groups).map((s) => s.word);
const put = (groups, word) => listed(groups).find((s) => s.word === word)?.put;
const shape = (groups) => groups.map((g) => [g.label, g.general, words([g])]);

test("the form put in matches the word typed", () => {
  assert.deepEqual(formsFor(T, "liked", "like", "verb", "enjoy"), ["enjoyed"]);
  assert.deepEqual(formsFor(T, "walked", "walk", "verb", "go"), ["went", "gone"]);
  assert.deepEqual(formsFor(T, "walking", "walk", "verb", "go"), ["going"]);
  assert.deepEqual(formsFor(T, "sets", "set", "verb", "set up"), ["sets up"]);
  assert.deepEqual(formsFor(T, "learned", "learn", "verb", "enjoy"), ["enjoyed"]); // the form list only has "learnt"
  assert.deepEqual(formsFor(T, "boxes", "box", "noun", "child"), ["children"]);
  assert.deepEqual(formsFor(T, "bigger", "big", "adjective", "large"), []);
  assert.deepEqual(formsFor(T, "better", "good", "adjective", "fine"), []);
  assert.deepEqual(formsFor(T, "colour", "color", "noun", "tint"), ["tint"]);
  assert.deepEqual(formsFor(T, "Happy", "happy", "adjective", "glad"), ["glad"]);
  assert.deepEqual(formsFor(T, "details", "detail", "noun", "information"), []); // no plural anyone writes
});

test("a word with two readings gets the form for each", () => {
  const found = { word: "found", meanings: [{ part: "verb", synonyms: ["establish"], antonyms: [],
    definitions: [{ text: "simple past of find", target: "find" }, { text: "To start.", target: null }] }] };
  const table = { words: { find: { verb: [[0, ["discover"], []]] } }, labels: ["come upon"], verb: { find: ["finds", "found", "found", "finding"], discover: ["discovers", "discovered", "discovered", "discovering"] },
    plural: {}, graded: [], common: "establish discover discovered" };
  const list = withOffers(table, "found", found).meanings[0].synonyms;
  assert.deepEqual(put(list, "establish"), ["establish"]);
  assert.deepEqual(put(list, "discover"), ["discovered"]);
});

test("synonyms come grouped by meaning, Wiktionary's other words last, without rare ones", () => {
  const table = { words: { take: { verb: [[0, ["seize", "grab"], []], [1, ["grab", "get"], []], [2, ["claim"], [], 1]] } },
    labels: ["get hold of", "receive", "require"], verb: {}, plural: {}, graded: [], common: "seize grab get claim obtain" };
  const got = withOffers(table, "take", entry("take", "verb", ["get", "obtain", "rection", "take"]));
  assert.deepEqual(shape(got.meanings[0].synonyms), [
    ["get hold of", false, ["seize", "grab"]],
    ["receive", false, ["get"]],
    ["require", true, ["claim"]],
    ["", false, ["obtain"]],
  ]);
});

// "passage" used to offer words for one meaning as if they fit every meaning.
test("each meaning of \"passage\" keeps its own words", () => {
  const groups = withOffers(T, "passage", entry("passage", "noun", ["passing"])).meanings[0].synonyms;
  const holding = (word) => groups.find((g) => words([g]).includes(word));
  assert.equal(holding("section")?.general, true, JSON.stringify(groups));
  assert.match(holding("section").label, /text|writing/i);
  assert.equal(holding("passageway")?.general, false);
  assert.notEqual(holding("passageway"), holding("section"));
  assert.ok(holding("enactment") && holding("transit"));
  assert.ok(groups.length <= 8 && groups.every((g) => g.words.length && g.label.length <= 80), JSON.stringify(groups));
});

// The writer chooses; no word is left out for what it means.
test("nothing is left out for being rude", () => {
  const rude = ["sleep with", "take"];
  assert.deepEqual(words(withOffers(T, "had", entry("have", "verb", rude, "have")).meanings[0].synonyms).filter((w) => rude.includes(w)).sort(), rude);
  assert.ok(words(withOffers(T, "black", entry("black", "adjective", ["colored"])).meanings[0].synonyms).includes("colored"));
  assert.ok(!("blocked" in T) && !("never" in T));
  // The word counts come from text with such words scrubbed out, which must not make them "rare".
  assert.ok(words(withOffers(T, "gender", entry("gender", "noun", ["sex"])).meanings[0].synonyms).includes("sex"));
  for (const w of ["porn", "nude", "penis", "fuck", "shit", "bitch", "slut"]) assert.ok(T.common.split(" ").includes(w), w);
});

test("opposites are offered the same way, and the entry given in isn't changed", () => {
  const given = entry("happy", "adjective", ["glad"]);
  const got = withOffers(T, "happy", given).meanings[0];
  assert.ok(words(got.antonyms).includes("unhappy"));
  assert.ok(got.synonyms.length <= 8 && words(got.synonyms).includes("glad"));
  assert.equal(new Set(words(got.synonyms)).size, words(got.synonyms).length, "each word once");
  assert.deepEqual(given.meanings[0].synonyms, ["glad"]);
});

const forms = (rows) => { for (const [typed, base, part, word, put] of rows) assert.deepEqual(formsFor(T, typed, base, part, word), put, `${typed} (${part} of ${base}) -> ${word}`); };

test("an inflected word never gets a bare base form", () => forms([
  ["had", "have", "verb", "hold", ["held"]],
  ["has", "have", "verb", "hold", ["holds"]],
  ["did", "do", "verb", "perform", ["performed"]],
  ["laid", "lay", "verb", "place", ["placed"]],
  ["was", "be", "verb", "exist", ["existed"]],
  ["am", "be", "verb", "exist", []],
  ["organised", "organize", "verb", "form", ["formed"]],
  ["walked", "walk", "noun", "stroll", []],
  ["walked", "walk", "adjective", "mobile", []],
  ["thoughts", "think", "verb", "believe", []],
  ["teacher's", "teacher", "noun", "instructor", ["instructor's"]],
  ["teacher’s", "teacher", "noun", "instructor", ["instructor’s"]],
  ["went", "go", "verb", "halt", ["halted"]],
]));

test("a past that is spelled like the base is offered too", () => forms([
  ["put", "put", "verb", "place", ["place", "placed"]],
  ["read", "read", "verb", "understand", ["understand", "understood"]],
  ["put", "put", "noun", "throw", ["throw"]],
]));

test("a comparative that has a WordNet entry of its own still gets no button", () => {
  // "bigger" is in the word list's comparatives; "larger" is only marked as one by the dictionary entry itself.
  for (const [typed, word, target] of [["bigger", "large", null], ["better", "improved", null], ["larger", "big", "large"]]) {
    const given = entry(typed, "adjective", [word], target);
    if (target) given.meanings[0].definitions[0].text = `comparative form of ${target}: more ${target}`;
    const got = withOffers(T, typed, given).meanings[0].synonyms;
    assert.deepEqual(put(got, word), [], `${typed} -> ${JSON.stringify(got)}`);
  }
});

test("the normal plural is used when the dictionary also has a rare one", () => forms([
  ["cameras", "camera", "noun", "lens", ["lenses"]],
  ["friends", "friend", "noun", "brother", ["brothers"]],
  ["buses", "bus", "noun", "coach", ["coaches"]],
]));

test("the setting says every word that is sent", () => {
  const strings = JSON.parse(readFileSync(new URL("../public/ui-strings.json", import.meta.url), "utf8"));
  assert.ok(!JSON.stringify(strings).includes("Sends only that word"));
});

test("a part of speech listed twice offers each word once", () => {
  // Wiktionary has two verb entries for "like", each with the same synonyms.
  const given = entry("like", "verb", ["enjoy"]);
  given.meanings.push(given.meanings[0], { ...given.meanings[0], part: "noun" });
  const [first, again, noun] = withOffers(T, "like", given).meanings;
  assert.ok(words(first.synonyms).includes("enjoy"));
  assert.deepEqual(again.synonyms, []);
  assert.ok(noun.synonyms.length, "another part of speech keeps its own list");
});

// A broader noun still fits the sentence ("that section of the book"); a broader verb doesn't ("I know pizza" for "I like pizza").
test("only nouns are offered a more general word", () => {
  const groups = withOffers(T, "like", entry("like", "verb", ["enjoy"])).meanings[0].synonyms;
  assert.ok(groups.length && groups.every((g) => !g.general), JSON.stringify(groups));
});

test("without the table nothing is offered", () => {
  assert.deepEqual(withOffers(null, "take", entry("take", "verb", ["rape"])).meanings[0].synonyms, []);
});

test("a word that is also a form of another gets that word's own synonyms: \"liked\" can become \"enjoyed\"", async () => {
  // As Wiktionary has it: "liked" is an adjective in its own right and the past of "like", whose page lists the synonyms.
  const link = '<span class="form-of-definition-link"><a href="/wiki/like#English">like</a></span>';
  const pages = {
    liked: { definitions: [{ partOfSpeech: "Adjective", definitions: [{ definition: "Viewed favorably." }] }, { partOfSpeech: "Verb", definitions: [{ definition: `simple past of ${link}` }] }], source: "==English==\n===Verb===\n# past\n" },
    like: { definitions: [{ partOfSpeech: "Verb", definitions: [{ definition: "To enjoy." }] }], source: "==English==\n===Verb===\n# To enjoy.\n#: {{syn|en|enjoy}}\n" },
  };
  const real = globalThis.fetch;
  globalThis.fetch = async (url) => {
    const address = String(url), source = address.includes("action=parse");
    const page = pages[source ? new URL(address).searchParams.get("page") : address.split("/").pop()];
    return Response.json(source ? { parse: { wikitext: page.source } } : { en: page.definitions });
  };
  try {
    const verb = withOffers(T, "liked", await globalThis.NitpickyTools.lookupWord("liked")).meanings.find((m) => m.part === "verb");
    assert.deepEqual(put(verb.synonyms, "enjoy"), ["enjoyed"], JSON.stringify(verb.synonyms));
  } finally {
    globalThis.fetch = real;
  }
});
