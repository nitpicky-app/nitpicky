// How the model engine queues sentences and reports its state. node extension/test-llm.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
for (const f of ["ai-tells.js", "rules.js", "memory.js", "rules-new.js", "llm-engine.js", "writing-tools.js"]) require(`../../public/${f}`);
require("../../public/model-catalog.js");
const llm = globalThis.NitpickyLLM, tools = globalThis.NitpickyTools, catalog = globalThis.NitpickyCatalog;

assert.ok(tools.isLookupWord("resilient") && tools.isLookupWord("don't") && tools.isLookupWord("café") && tools.isLookupWord("well-known"));
assert.ok(!tools.isLookupWord("two words") && !tools.isLookupWord("") && !tools.isLookupWord("12345") && !tools.isLookupWord("a".repeat(41)) && !tools.isLookupWord("x/../y"), "only a single word may leave the device");
assert.ok(tools.baseForms("walked").includes("walk") && tools.baseForms("studies").includes("study") && tools.baseForms("running").includes("run") && tools.baseForms("boxes").includes("box"));
assert.strictEqual(tools.baseForms("walked")[0], "walked", "the word itself is tried first");
assert.ok(tools.definitionUrl("Brain rot").endsWith("/page/definition/Brain_rot"));
assert.ok(tools.isDictionaryTitle("brain rot") && !tools.isDictionaryTitle("a/b") && !tools.isDictionaryTitle("x".repeat(41)));
assert.strictEqual(tools.matchCapitals("glad", "happy"), "glad");
assert.strictEqual(tools.matchCapitals("glad", "Happy"), "Glad");
assert.strictEqual(tools.matchCapitals("glad", "HAPPY"), "GLAD");
assert.strictEqual(tools.parseWiktionary({}, "", "x"), null);
assert.strictEqual(tools.parseWiktionary({ en: [] }, "", "x"), null);
assert.strictEqual(tools.cleanHtml('Charm. <style>.a{b:c}</style><span>.mw-parser-output .defdate{font-size:smaller}</span>'), "Charm.", "style sheets are removed");
assert.strictEqual(tools.cleanHtml("Letter (&#931;, &nbsp;x) &amp; more <i>here</i>."), "Letter (Σ, x) & more here.", "entities are decoded");
assert.strictEqual(tools.cleanHtml("Main sense.\n<ol><li>Sub sense</li></ol>"), "Main sense.", "nested senses are left out");
const pointer = '<span class="form-of-definition">Alternative form of <span class="form-of-definition-link"><i><a rel="mw:WikiLink" href="/wiki/brain_rot#English" title="brain rot">brain rot</a></i></span></span>.';
assert.strictEqual(tools.pointsTo(pointer), "brain rot", "follows an entry that only points elsewhere");
assert.strictEqual(tools.pointsTo('simple past and past participle of <a href="/wiki/walk">walk</a>'), "walk");
assert.strictEqual(tools.pointsTo('Feeling <a href="/wiki/pleasure">pleasure</a>.'), null, "an ordinary definition with a link isn't a pointer");
const happyPage = `==English==
===Pronunciation===
* {{IPA|en|/ˈhæpi/|a=US}}
* {{audio|en|en-us-happy.ogg|a=US}}

===Adjective===
{{en-adj}}
# Feeling joy.
#: {{syn|en|glad|cheerful|q1=rare|Thesaurus:happy}}
#: {{ant|en|sad}}

====Synonyms====
* {{l|en|joyful}}, [[content]]

===Verb===
# To make joyful.
#: {{syn|en|gladden}}

==French==
===Adjective===
# {{syn|fr|heureux}}
`;
const parsed = tools.parseWiktionary({ en: [
  { partOfSpeech: "Symbol", definitions: [{ definition: "ISO code." }] },
  { partOfSpeech: "Adjective", definitions: [{ definition: "Feeling <b>joy</b>.", parsedExamples: [{ example: "A <i>happy</i> day." }] }, { definition: "2" }, { definition: "3" }, { definition: "4" }, { definition: "5" }, { definition: "6" }, { definition: "7" }] },
  { partOfSpeech: "Verb", definitions: [{ definition: "To make joyful." }] },
] }, happyPage, "happy");
assert.deepStrictEqual(parsed.meanings.map((m) => m.part), ["adjective", "verb"], "technical sections are dropped");
assert.strictEqual(parsed.meanings[0].definitions[0].text, "Feeling joy.");
assert.strictEqual(parsed.meanings[0].definitions[0].example, "A happy day.");
assert.strictEqual(parsed.meanings[0].definitions.length, 6, "enough to reach newer slang senses, which are usually listed last");
assert.deepStrictEqual(parsed.meanings[0].synonyms, ["glad", "cheerful", "joyful", "content"]);
assert.deepStrictEqual(parsed.meanings[0].antonyms, ["sad"]);
assert.deepStrictEqual(parsed.meanings[1].synonyms, ["gladden"], "each part of speech gets its own, and other languages are ignored");
assert.strictEqual(parsed.phonetic, "/ˈhæpi/");
assert.strictEqual(parsed.audio, "https://commons.wikimedia.org/wiki/Special:FilePath/en-us-happy.ogg");
const slangSource = "==English==\n===Noun===\n# Old sense.\n#: {{syn|en|x}}\n# Another.\n# {{lb|en|slang|Gen Z}} Newest sense.\n===Verb===\n# {{lb|en|transitive}} To do.\n";
const slangEntry = tools.parseWiktionary({ en: [
  { partOfSpeech: "Verb", definitions: [{ definition: "To do." }] },
  { partOfSpeech: "Noun", definitions: [{ definition: "Old sense." }, { definition: "Another." }, { definition: "Newest sense." }] },
] }, slangSource, "x");
assert.strictEqual(slangEntry.meanings[0].part, "verb", "parts of speech stay in the dictionary's order");
const nounDefinitions = slangEntry.meanings[1].definitions;
assert.deepStrictEqual(nounDefinitions.map((d) => d.text), ["Old sense.", "Newest sense.", "Another."], "the main meaning stays first, with slang right after it");
assert.ok(nounDefinitions[1].slang && !nounDefinitions[0].slang && !nounDefinitions[2].slang, "and only slang is labeled");
assert.ok(!slangEntry.meanings[0].definitions[0].slang, "other labels don't count as slang");
const informal = tools.parseWiktionary({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "A." }, { definition: "B." }] }] }, "==English==\n===Noun===\n# A.\n# {{lb|en|informal}} B.\n", "x");
assert.ok(!informal.meanings[0].definitions[1].slang, "informal isn't slang");
assert.ok(slangEntry.complete && !tools.parseWiktionary({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "A." }] }] }, undefined, "x").complete, "an entry knows if it's missing its extras");
assert.ok(!tools.parseWiktionary({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "Only one." }] }] }, slangSource, "x").meanings[0].definitions[0].slang, "if the counts differ, nothing is labeled");
assert.strictEqual(tools.parseWiktionary({ en: [{ partOfSpeech: "Symbol", definitions: [{ definition: "Only this." }] }] }, "", "x").meanings.length, 1, "a word that's only a symbol still shows");
assert.strictEqual(tools.parseWiktionary({ en: [{ partOfSpeech: "Noun", definitions: [{ definition: "Works." }] }] }, undefined, "x").meanings[0].synonyms.length, 0, "works without the page source");

assert.deepStrictEqual(tools.speechPieces("One here. Two here!\nThree."), ["One here.", "Two here!", "Three."]);
assert.deepStrictEqual(tools.speechPieces("  ...  "), [], "nothing to read");
// The first piece is tiny (its first clause, at most 8 words) so sound starts while the rest is made; later pieces stay sentence-sized.
assert.deepStrictEqual(tools.speechPieces("When the rain finally stopped, we walked down to the river and watched the boats. Then we went home."),
  ["When the rain finally stopped,", "we walked down to the river and watched the boats.", "Then we went home."], "the first clause leads");
assert.deepStrictEqual(tools.speechPieces("She opened the old wooden door and stepped quietly into the dark hallway beyond."),
  ["She opened the old wooden door and stepped", "quietly into the dark hallway beyond."], "no clause in reach: eight words");
assert.deepStrictEqual(tools.speechPieces("Well, she opened the old wooden door and stepped quietly into the dark hallway."),
  ["Well, she opened the old wooden door and", "stepped quietly into the dark hallway."], "a one-word lead-in isn't a clause worth a piece");
assert.deepStrictEqual(tools.speechPieces("It was late. We left, and the others stayed on for hours after that."), ["It was late.", "We left, and the others stayed on for hours after that."], "a short first sentence is left whole, and only the first piece is cut");
// Titles, abbreviations and initials never end a piece, in the first (tiny) piece or after it; numbers with a point are not cut.
for (const [text, want] of [
  ["Dear Mr. Patel, thank you.", ["Dear Mr. Patel, thank you."]],
  ["Dr. Lee is here. Mrs. Wu left.", ["Dr. Lee is here.", "Mrs. Wu left."]],
  ["Ask Ms. Gray. Then Prof. Hall, Jr. said so.", ["Ask Ms. Gray.", "Then Prof. Hall, Jr. said so."]],
  ["It was St. Mary Sr. Nolan versus them.", ["It was St. Mary Sr. Nolan versus them."]],
  ["Team A vs. Team B won. Done.", ["Team A vs. Team B won.", "Done."]],
  ["We bought pens, etc. Then we left.", ["We bought pens, etc. Then we left."]],
  ["Pick one, i.e. the red one. Then go.", ["Pick one, i.e. the red one.", "Then go."]],
  ["Try a fruit, e.g. Apples are good. Fine.", ["Try a fruit, e.g. Apples are good.", "Fine."]],
  ["He moved to the U.S. Then he left.", ["He moved to the U.S. Then he left."]],
  ["She left the U.K. Later it ended.", ["She left the U.K. Later it ended."]],
  ["We met at 9 a.m. Nobody came.", ["We met at 9 a.m. Nobody came."]],
  ["Come by 5 p.m. Nobody stayed.", ["Come by 5 p.m. Nobody stayed."]],
  ["Ask J. Smith. Then go.", ["Ask J. Smith.", "Then go."]],
  ["It costs 12.50 today. Next week 3.5 more.", ["It costs 12.50 today.", "Next week 3.5 more."]],
]) assert.deepStrictEqual(tools.speechPieces(text), want, `no cut inside or after an abbreviation: ${text}`);
// The tiny first piece's cut after eight words moves on when it would land right after a title.
assert.deepStrictEqual(tools.speechPieces("Please send the letter back today to Dr. Lee and wait."),
  ["Please send the letter back today to Dr. Lee", "and wait."], "eight words end on a title: the piece goes on to its name");
const longPieces = tools.speechPieces(`${"word ".repeat(200)}end.`);
assert.ok(longPieces.length > 1 && longPieces.every((p) => p.length <= 280), "long sentences are split");
assert.strictEqual(longPieces.join(" "), `${"word ".repeat(200)}end.`.trim(), "and nothing is lost");
const commaPieces = tools.speechPieces(`${"a ".repeat(100)}, ${"b ".repeat(100)}.`);
assert.ok(commaPieces[1].endsWith(","), "splits at a comma when it can (after the small first piece)");
assert.strictEqual(Object.values(catalog.VOICES).flat().length, 9, "the voices the owner picked by ear");
assert.deepStrictEqual(["jane", "af_heart", "", undefined].map(catalog.knownVoice), ["jane", "alba", "alba", "alba"], "a voice that is no longer offered reads in the default one");
assert.ok(Object.values(catalog.VOICES).flat().some(([id]) => id === catalog.DEFAULT_VOICE));
assert.ok(tools.isRecordingUrl("https://commons.wikimedia.org/wiki/Special:FilePath/En-us-happy.ogg"));
// A recording is fetched as the word card opens, not on the click: in the extension the offscreen page is asked to fetch it ahead; elsewhere the audio is preloaded and the click plays that.
{
  const sent = [], url = "https://commons.wikimedia.org/wiki/Special:FilePath/En-us-happy.ogg";
  globalThis.chrome = { runtime: { id: "x", sendMessage: async (m) => { sent.push(m); } } };
  tools.prefetchRecording(url);
  tools.prefetchRecording("https://evil.example/x.ogg");
  assert.deepStrictEqual(sent, [{ type: "nitpicky-play", url, prefetch: true }], "one ask, and only for a Wikimedia recording");
  delete globalThis.chrome;
  const made = [];
  globalThis.Audio = function (src) { made.push(src); this.play = async () => {}; };
  tools.prefetchRecording(url);
  tools.prefetchRecording(url);
  assert.deepStrictEqual(made, [url], "preloaded once per word, for the session");
  (async () => { assert.strictEqual(await tools.playRecording(url), true); assert.deepStrictEqual(made, [url], "the click plays the preloaded one"); })().catch((error) => { console.error(error); process.exit(1); });
}
assert.ok(!tools.isRecordingUrl("https://evil.example/x.ogg") && !tools.isRecordingUrl("javascript:alert(1)") && !tools.isRecordingUrl(""), "only Wikimedia recordings are played");
assert.strictEqual(catalog.speedText(0.15), "About 0.15 s a sentence");
assert.strictEqual(catalog.speedText(5.4), "About 5 s a sentence");
const needs = { memoryGb: 9.5 };
assert.strictEqual(catalog.fit(needs, { capacity: 32, free: 20 }).level, "good");
assert.strictEqual(catalog.fit(needs, { capacity: 32, free: 9 }).level, "tight");
assert.strictEqual(catalog.fit(needs, { capacity: 8, free: 6 }).level, "bad");
assert.strictEqual(catalog.fit(needs, null).level, "unknown", "works without knowing the computer");
assert.strictEqual(catalog.fit({}, { capacity: 32, free: 20 }).level, "unknown", "and without knowing the model");
assert.strictEqual(catalog.speedText(1.41), "About 1.4 s a sentence");
assert.deepStrictEqual(catalog.secondsHere({ seconds: 1 }, 8), { seconds: 2, measured: false, threads: 8 }, "half the threads, about twice as slow");
assert.strictEqual(catalog.secondsHere({ seconds: 1 }, 64).seconds, 1, "never guesses faster than what was measured");
assert.strictEqual(catalog.secondsHere({ seconds: 1 }, 16, [9, 9]).measured, false, "two timings aren't enough");
assert.strictEqual(catalog.secondsHere({}, 16, [1, 9, 1, 1, 1]).seconds, 1, "one slow check doesn't skew it");
assert.strictEqual(catalog.secondsHere({}, 16), null);
// The old .gguf grammar checkers are gone: a saved choice of one moves to the grammar tagger, or to none without a model.
const migrate = tools.migrateEngine;
assert.strictEqual(migrate("model", true), "tagger");
assert.strictEqual(migrate("server", false), "none");
assert.strictEqual(migrate("tagger-thorough", true), "tagger-thorough");
assert.strictEqual(migrate("tagger", false), "tagger", "a current choice is kept, even before its files are added");
assert.strictEqual(migrate("none", true), "none");
assert.deepStrictEqual([migrate("sample", true), migrate("sample", false)], ["tagger", "none"], "the sample checks are gone");
assert.strictEqual(migrate(undefined, true), "tagger", "nothing saved yet");
assert.ok(!("HUMANIZER" in catalog), "the Humanizer was removed");
assert.ok(!("describe" in catalog) && !("recommend" in catalog) && !("OFFERED" in catalog) && !("download" in catalog), "the catalog lists no .gguf grammar models");
// The Rewriter on the writer's llama-server; its numbers are from the test machine.
{
  const r = catalog.REWRITER, q = catalog.REWRITER_4B;
  // The default (Q8_0, b12855, 250 development passages; one retry 72.8, best of 4 80.0; seconds from rewrite-latency.mjs)
  assert.deepStrictEqual([r.size, r.usable, r.usableBest4, "usableOneTry" in r, r.secondsPer100Words, r.secondsPer100WordsBest4, r.memoryGb, r.downloadGb, r.file, r.minLlamaBuild],
    ["2B", 72.8, 80.0, false, 5.8, 12.3, 2.7, 2.0, "nitpicky-rewriter-2b.Q8_0.gguf", 12855]);
  assert.ok(!("REWRITER_1_7B" in catalog), "the 1.7B was dropped");
  assert.strictEqual(Math.round(r.seconds * 100 / 20 * 10) / 10, r.secondsPer100WordsBest4, "the per-sentence figure is the default's (best of 4) per-100-words one");
  assert.ok(r.onRequest && r.link === null, "private weights: no download link until they are published");
  assert.strictEqual(catalog.fit(r, { capacity: 16, free: 8 }).level, "good", "fits a 16 GB laptop");
  // Best quality (the desktop's "4b" preset): the same 250 passages, best of 4 at about 4x the time
  assert.deepStrictEqual([q.size, q.usable, q.usableBest4, q.downloadGb, q.file, q.secondsPer100WordsBest4], ["4B", 75.6, 82.4, 4.5, "nitpicky-rewriter-4b-rs4d.Q8_0.gguf", 44.7]);
}
const feel = (model, seconds) => catalog.experience(model, { seconds, measured: true });
assert.deepStrictEqual(["0.3", "1", "3", "9"].map((s) => feel({}, Number(s)).level), ["good", "good", "tight", "bad"]);
assert.ok(feel({}, 0.44).text.includes("Feels instant") && feel({}, 0.44).text.includes("2 s for a whole paragraph"), feel({}, 0.44).text);
assert.ok(feel({ onRequest: true }, 5.4).text.includes("27 s per 100 words") && feel({ onRequest: true }, 5.4).level === "good");
assert.strictEqual(feel({ onRequest: true }, 30).level, "bad");
assert.strictEqual(catalog.experience({}, null).level, "unknown");

const stats = tools.textStats("Don't stop. Café au lait, please! It's 5 o'clock.");
assert.strictEqual(stats.sentences, 3);
assert.strictEqual(stats.words, 9);
assert.strictEqual(stats.grade, null, "too short for a reading level to mean anything");
assert.strictEqual(tools.textStats("").words, 0);
assert.strictEqual(tools.textStats("a b  c").charactersNoSpaces, 3);
assert.strictEqual(tools.textStats("a b  c").characters, 6);
assert.strictEqual(tools.countLabel(tools.textStats("Hello")), "1 word · 5 characters");
assert.strictEqual(tools.countLabel(tools.textStats("Two words")), "2 words · 9 characters");
assert.strictEqual(tools.shortMinutes(tools.textStats("Two words").speakingMinutes), "<1");
assert.strictEqual(tools.shortMinutes(tools.textStats("word ".repeat(260)).speakingMinutes), "2");
const longText = "The cat sat on the mat and looked at the dog. ".repeat(4);
assert.ok(tools.textStats(longText).grade >= 1 && tools.textStats(longText).grade <= 6, "plain short sentences read easily");
const hard = "Institutional considerations necessitate comprehensive organizational reconfiguration throughout international administrative departments. ".repeat(4);
assert.ok(tools.textStats(hard).grade > 12, "long words and sentences read harder");
assert.strictEqual(tools.readingTime(0.4), "under 1 min read");
assert.strictEqual(tools.readingTime(4.6), "5 min read");
const url = tools.sourcesUrl(`  a  b & c ${"x".repeat(500)}`);
assert.ok(url.startsWith("https://api.crossref.org/works?query.bibliographic=a%20b%20%26%20c"), url);
assert.ok(url.length < 1000, "long selections are cut down");
assert.deepStrictEqual(tools.parseSources({ message: { items: [{ DOI: "10.1/x" }] } }), [], "a record with no title is useless");
assert.deepStrictEqual(tools.parseSources({}), []);
assert.strictEqual(tools.doiLink("10.1000/a b?c"), "https://doi.org/10.1000/a%20b%3Fc");
const settle = () => new Promise((resolve) => setTimeout(resolve, 5));

const problems = tools.humanizeProblems;
const original = 'In 2019, a study of 1,200 students found 23 percent less stress, said Anna Keller of Leeds. She called it "a clear result" overall.';
const faithful = 'A 2019 study of 1200 students found 23% less stress, said Anna Keller of Leeds. She called it "a clear result" in the end.';
assert.deepStrictEqual(problems(original, faithful), [], "1,200 and 1200 are the same number, and rewording is fine");
assert.ok(problems(original, faithful.replace("1200", "1300")).some((p) => p.includes("1200") && p.startsWith("Numbers changed")));
assert.ok(problems(original, faithful.replace("1200", "1300")).some((p) => p.includes("1300") && p.startsWith("Numbers added")));
assert.ok(problems(original, faithful.replace("Anna Keller", "a researcher")).some((p) => p.includes("Keller")), "a lost name is flagged");
assert.ok(problems(original, faithful.replace("a clear result", "an obvious result")).some((p) => p.includes("quotation")));
assert.ok(problems(original, "Short.").some((p) => p.includes("length")));
assert.ok(problems(original, `${faithful} ${faithful}`).some((p) => p.includes("length")));
assert.ok(problems("One line.\nTwo lines.", "One line and two lines here.").some((p) => p.includes("layout")));
assert.ok(problems("Plain English words here.", "Простые английские слова здесь.").some((p) => p.includes("alphabet")));
assert.deepStrictEqual(problems("Hello there.", ""), ["The model didn't return any text."]);
// A stray-quote removal isn't shown while the writer's caret sits right after that quote ("She said. " and a pause
// before the next word). Any other suggestion, and the same one with the caret elsewhere, is shown.
{
  const hidden = (text, s, caret) => tools.strayQuoteAtCaret(text, s, caret);
  const said = 'She said. "';
  assert.strictEqual(hidden(said, { start: 9, end: 11, replacement: "" }, [11, 11]), true, "caret right after the quote");
  assert.strictEqual(hidden(said, { start: 10, end: 11, replacement: "" }, [11, 11]), true, "a span that is only the quote");
  assert.strictEqual(hidden(said, { start: 8, end: 11, replacement: "." }, [11, 11]), true, "a span that keeps the stop");
  assert.strictEqual(hidden(said, { start: 9, end: 11, replacement: "" }, [3, 3]), false, "caret elsewhere");
  assert.strictEqual(hidden(said, { start: 9, end: 11, replacement: "" }, null), false, "caret unknown");
  assert.strictEqual(hidden('He said "go. "', { start: 12, end: 14, replacement: "" }, [14, 14]), true);
  assert.strictEqual(hidden("She said. \u201d", { start: 9, end: 11, replacement: "" }, [11, 11]), true, "curly quote");
  assert.strictEqual(hidden("She sed. \"", { start: 4, end: 7, replacement: "said" }, [10, 10]), false, "another suggestion");
  assert.strictEqual(hidden('She said."', { start: 9, end: 10, replacement: "" }, [10, 10]), false, "a quote against the stop is no stray one");
  assert.strictEqual(hidden("She said, \"", { start: 9, end: 11, replacement: "" }, [11, 11]), false, "no stop before the gap");
  const wide = 'Caf\u00e9 \ud83d\ude00 na\u00efve. "';  // offsets are the page's: UTF-16 units
  assert.strictEqual(hidden(wide, { start: wide.length - 2, end: wide.length, replacement: "" }, [wide.length, wide.length]), true, "offsets map back");
  assert.strictEqual(hidden(wide, { start: wide.length - 2, end: wide.length, replacement: "" }, [wide.length - 2, wide.length - 2]), false);
}

const source = (authors, year = 2020) => ({ authors, year, title: "Sleep and memory in young adults", venue: "", doi: "" });
assert.strictEqual(tools.inTextCitation(source(["Smith"])), "(Smith, 2020)");
assert.strictEqual(tools.inTextCitation(source(["Smith", "Jones"])), "(Smith & Jones, 2020)");
assert.strictEqual(tools.inTextCitation(source(["Smith", "Jones", "Lee"])), "(Smith et al., 2020)");
assert.strictEqual(tools.inTextCitation(source([], null)), "(Sleep and memory in, n.d.)");
assert.strictEqual("what they learned.".slice(0, tools.citationSpot("what they learned.")), "what they learned");
assert.strictEqual(tools.citationSpot(`they said "learned." `), 'they said "learned'.length);
const smith = source(["Smith"]);
assert.ok(tools.referenceAddition("Some text.", smith).startsWith("\n\nReferences\nSmith."));
assert.ok(tools.referenceAddition("Text.\n\nReferences\nOther.", smith).startsWith("\nSmith."), "only one heading");
assert.strictEqual(tools.referenceAddition(`Text.\n\nReferences\n${tools.citation(smith)}`, smith), "", "never listed twice");

// Which rule made each change (Trace; nitpicky_model/test_provenance.py and desktop/engine/src/provenance.rs hold the same cases)
{
  const { Trace, ruleOf } = llm;
  const t = new Trace("teh cat sat on mat");
  t.step("the cat sat on mat", "spelling");
  t.step("The cat sat on mat", "capitals");  // touches the spelling mark: it keeps its rule
  t.step("The cat sat on the mat", "missing-words");
  assert.deepStrictEqual(t.owners(), [[0, 3, "spelling"], [15, 15, "missing-words"]]);
  const p = new Trace("Please reevrt back to me");
  p.step("Please revert back to me", "spelling");
  p.step("Please revert to me", "phrases");  // the table's fix took in the spelling fix
  assert.deepStrictEqual(p.owners(), [[7, 18, "phrases"]]);
  for (const [src, hyp, end, want] of [["Me and Priya has been late.", "Priya and I have been late.", 16, "Priya and I have"], ["Me and him went out.", "He and I went out.", 10, "He and I"]])
    assert.deepStrictEqual(llm.suggestions(src, hyp, undefined, [[0, end, "phrases"]]).map((e) => [e.start, e.end, e.replacement]), [[0, end, want]], "two words that changed places are one fix");
  assert.strictEqual(llm.suggestions("Him and me was late.", "He and I were late.", undefined, [[0, 14, "phrases"]]).length, 2, "words that stay in their places are fixes of their own");
  assert.deepStrictEqual(llm.suggestions("I don't know where is he.", "I don't know where he is.").map((e) => [e.start, e.end, e.replacement, e.reason]), [[13, 24, "where he is", "Word order"]]);
  const u = new Trace("I dont know hes here  now");
  u.edits([{ start: 2, end: 6, replacement: "don't", rule: "contractions" }, { start: 12, end: 15, replacement: "he's", rule: "contractions" }]);
  u.step("I don't know he's here now");  // the doubled space goes: nobody's rule
  assert.deepStrictEqual(u.owners(), [[2, 6, "contractions"], [12, 15, "contractions"], [20, 22, "grammar-model"]]);
  assert.strictEqual(ruleOf(u.owners(), 0, 6), "contractions");
  assert.strictEqual(ruleOf(u.owners(), 19, 23), "grammar-model");
  assert.strictEqual(ruleOf(undefined, 0, 9), "grammar-model", "no owners: the grammar model's");
  const v = new Trace("It was fine");
  v.step("It was fine.", "grammar-model");
  v.step("It was fine", "final-stop");
  assert.deepStrictEqual(v.owners(), [], "a change that is undone is nobody's");
  // every suggestion carries its rule: from the owners of the same texts, else the grammar model's
  const owned = llm.suggestions("I dont know hes here.", "I don't know he's here.", {}, [[2, 6, "contractions"], [12, 15, "contractions"]]);
  assert.deepStrictEqual(owned.map((e) => [e.replacement, e.rule]), [["don't", "contractions"], ["he's", "contractions"]]);
  assert.deepStrictEqual(llm.suggestions("She go home.", "She goes home.", {}).map((e) => e.rule), ["grammar-model"]);
  // an agreement fix keeps the contraction ("don't" -> "doesn't" is still one): not formalizing
  assert.deepStrictEqual(llm.suggestions("She don't like the new office.", "She doesn't like the new office.", {}).map((e) => e.replacement), ["doesn't"]);
  assert.deepStrictEqual(llm.suggestions("He don't know the answer.", "He didn't know the answer.", {}), [], "a tense change is no agreement fix");
  console.log("ok rule ids: Trace, ruleOf, suggestions");
}

(async () => {
  const text = "She go home. Not my best work.\nAnd he left  it.";
  assert.deepStrictEqual(llm.sentencesOf(text).map((p) => p.text), ["She go home.", "Not my best work.", "And he left  it."]);
  for (const p of llm.sentencesOf(text)) assert.strictEqual(text.slice(p.start, p.start + p.text.length), p.text);
  assert.deepStrictEqual(llm.sentencesOf("  12345.\n\n---"), [], "nothing to check without letters");

  // Gmail's lines are separate blocks with nothing between them, and people forget spaces.
  const glued = "She go home.I could of gone.And here is a third.";
  const firstBreak = "She go home.I could of gone.".length;
  const pieces = llm.sentencesOf(glued, [firstBreak]);
  assert.deepStrictEqual(pieces.map((p) => p.text), ["She go home.", "I could of gone.", "And here is a third."]);
  for (const p of pieces) assert.strictEqual(glued.slice(p.start, p.start + p.text.length), p.text, "offsets must point at the real text");
  const titled = "Mr. Smith went to St. Ives. Fine.";
  assert.deepStrictEqual(llm.sentencesOf(titled).map((p) => p.text), ["Mr. Smith went to St. Ives.", "Fine."], "abbreviations don't end sentences");
  for (const p of llm.sentencesOf(titled)) assert.strictEqual(titled.slice(p.start, p.start + p.text.length), p.text);
  for (const one of ["I want to build my app in .NET MAUI.", "Put it in !important now.", "Copy the .env file."]) assert.strictEqual(llm.sentencesOf(one).length, 1, one);
  assert.strictEqual(llm.sentencesOf("I like it .You do too.").length, 2, "a sentence with its space on the wrong side of the stop");
  assert.deepStrictEqual(llm.sentencesOf("Version 2.5 of U.S. law.").length, 1, "only a lowercase word right against a capital counts");
  // A lone quote mark after a sentence's end belongs to that sentence (cweb-tune's cut-off quotes), never to the next or to nothing
  for (const [quoted, want] of [['He said "go. "', ['He said "go. "']], ['"We left," she says. "', ['"We left," she says. "']],
                                ['She left. "Go home," he said. "', ['She left.', '"Go home," he said. "']], ["He left. '", ["He left. '"]],
                                ["Did you?Did you not?", ["Did you?", "Did you not?"]], ["Fine.\n\"", ["Fine."]], ['"', []]]) {
    const got = llm.sentencesOf(quoted);
    assert.deepStrictEqual(got.map((p) => p.text), want, quoted);
    for (const p of got) assert.strictEqual(quoted.slice(p.start, p.start + p.text.length), p.text, "offsets must point at the real text");
  }
  assert.deepStrictEqual(llm.sentencesOf('Hi. "', [4]).map((p) => p.text), ["Hi."], "a rich editor's block break keeps a quote from reaching back");

  // The first answer from a model that is still loading: "Starting…" once it takes a moment, and never again after it has answered.
  {
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    let release, redraws = 0;
    llm.complete = (s) => new Promise((resolve) => { release = () => resolve(s); });
    llm.onChange = () => { redraws++; };
    llm.check("All is fine.");
    assert.strictEqual(llm.starting(), false, "a quick first answer never flashes it");
    await wait(900);
    assert.strictEqual(llm.starting(), true);
    assert.strictEqual(llm.status(), "checking", "still checking, for everything that asks");
    assert.strictEqual(redraws, 1, "the pill is told once");
    release();
    await settle();
    assert.strictEqual(llm.starting(), false);
    llm.check("All is well.");
    await wait(900);
    assert.strictEqual(llm.starting(), false, "a slow sentence later is only Checking…");
    release();
    await settle();
    llm.reset();
  }

  let asked = [], updates = 0, fail = false;
  llm.complete = async (s) => {
    asked.push(s);
    if (fail) throw new Error("server down");
    return s === "She go home." ? " She goes home." : ` ${s}`;
  };
  llm.onChange = () => { updates++; };

  assert.deepStrictEqual(llm.check("She go home. Fine as is."), [], "nothing is known yet");
  assert.strictEqual(llm.status(), "checking", "must not look finished while checking");
  await settle();
  assert.strictEqual(llm.status(), null);
  assert.deepStrictEqual(asked, ["She go home.", "Fine as is."], "one at a time, in reading order");
  assert.strictEqual(updates, 2, "the interface hears about each sentence");

  const found = llm.check("She go home. Fine as is.");
  assert.strictEqual(found.length, 1);
  assert.deepStrictEqual([found[0].start, found[0].end, found[0].replacement], [4, 6, "goes"]);
  assert.strictEqual(found[0].type, "grammar");
  assert.ok(found[0].reason.length > 5);

  // Moved by earlier text: the same result, at the new place, without asking again.
  asked = [];
  const moved = llm.check("Hello there. She go home.");
  await settle();
  assert.deepStrictEqual(asked, ["Hello there."], "only changed sentences go to the model");
  const again = llm.check("Hello there. She go home.");
  assert.strictEqual("Hello there. She go home.".slice(again[0].start, again[0].end), "go");
  assert.ok(moved.length === 1);

  // Sentences deleted before their turn are never sent.
  asked = [];
  llm.check("First one here. Second one here. Third one here.");
  llm.check("First one here.");
  await settle();
  assert.deepStrictEqual(asked, ["First one here."]);

  // A model that isn't running says so, and is tried again later rather than in a loop.
  fail = true;
  asked = [];
  llm.check("The server is down.");
  await settle();
  assert.strictEqual(llm.status(), "offline", "must not claim the text looks good");
  assert.strictEqual(asked.length, 1);
  llm.check("The server is down.");
  await settle();
  assert.strictEqual(asked.length, 1, "no retry straight away");
  fail = false;

  // Voice filters apply to what reaches the interface.
  await new Promise((resolve) => setTimeout(resolve, 5100)); // past the retry wait
  llm.complete = async () => " We leverage this tool.";
  llm.check("We use this tool.");
  await settle();
  assert.deepStrictEqual(llm.check("We use this tool."), [], "an edit adding an AI-tell word never appears");
  llm.complete = async () => " I received the letter on Monday.";
  llm.check("I recieved teh letter on monday.");
  await settle();
  assert.strictEqual(llm.check("I recieved teh letter on monday.").length, 2, "several typos aren't a rewrite");
  // The tagger rejoins words with single spaces: the writer's tabs, space runs and NBSPs are never suggestions (they were shown as
  // "This capitalization looks off."), and a fix next to them keeps them.
  llm.complete = async (s) => ` ${s.split(/\s+/).join(" ").replace("Github", "GitHub").replace(" go ", " goes ")}`;
  const spaced = "2\tGitHub Typo Corpus\tLarge collection of typo edits\nShe  went\u00a0home \t today.\n2\tGithub\tcorpus\nShe  go\thome.";
  llm.check(spaced);
  await settle();
  const spacedFound = llm.check(spaced).map((e) => [spaced.slice(e.start, e.end), e.replacement]);
  assert.deepStrictEqual(spacedFound, [["Github", "GitHub"], ["go", "goes"]], "spacing is never a suggestion");
  // The change cap counts the words' changes, not the writer's spacing: a short tab-separated row keeps its fix, not "Couldn't check all".
  const row = "1\t2\t3\t4\t5\t6\t7\t8\tShe go home.";
  llm.check(row);
  await settle();
  assert.deepStrictEqual(llm.check(row).map((e) => [row.slice(e.start, e.end), e.replacement]), [["go", "goes"]], "a tab row keeps its fix");
  assert.notStrictEqual(llm.status(), "partial", "a tab row isn't 'changed too much'");
  // A space added after a comma, or moved around it, is punctuation; a real case change stays capitalization.
  const reasons = (src, hyp) => llm.suggestions(src, hyp).map((e) => e.reason);
  assert.deepStrictEqual(reasons("Hello,world.", "Hello, world."), ["Punctuation"]);
  assert.deepStrictEqual(reasons("Thanks alot.", "Thanks a lot."), ["Spelling or word form"]);  // one word or two: not punctuation
  assert.deepStrictEqual(reasons("x\t,y", "x, y"), ["Punctuation"]);
  assert.deepStrictEqual(reasons("Then i went.", "Then I went."), ["Capitalization"]);
  // Two words people mix up: the card says what the right one is for. The same cases in edits.rs.
  const told = async (src, hyp) => { llm.complete = async () => " " + hyp; llm.check(src); await settle(); return llm.check(src).map((e) => [e.reason, e.type]); };
  assert.deepStrictEqual(await told("But their is a problem.", "But there is a problem."), [["“There” is for a place, or to say that something exists.", "grammar"]]);
  assert.deepStrictEqual(await told("Its raining a lot today.", "It’s raining a lot today."), [["“It’s” is short for “it is” or “it has”.", "punctuation"]]);
  assert.deepStrictEqual(await told("I could of asked them.", "I could have asked them."), [["After could, would or should it’s “have”. It only sounds like “of”.", "grammar"]]);
  assert.deepStrictEqual(await told("I recieved the book today.", "I received the book today."), [["The spelling or form of this word looks off.", "grammar"]]);
  // Why a fix is offered (edits.rs runs the same cases): only what the fix and the dictionary show, never just the rule's name.
  const why = new Map(globalThis.NITPICKY_REASONS);
  for (const c of JSON.parse(require("fs").readFileSync(`${PUBLIC}/../../shared/fixtures/reasons.json`, "utf8"))) {
    const got = llm.describe(c.text, c, c.new, llm.reason(c.text.slice(c.start, c.end), c.new), c.rule, new Set(c.unknown));
    assert.strictEqual(got.reason, why.get(c.want) ?? c.want, `${c.text} ${c.new} ${c.rule}`);
  }
  // A word the model's answer calls unknown is said to be one, by the sentence stage and by the text stage after it.
  llm.complete = async (s) => ({ content: " " + s.replace("recieved", "received"), unknown: ["recieved", "totaly"] });
  llm.textStage = async (text, merged) => ({ merged: merged.replace("totaly", "totally") });
  const both = "I recieved it totaly late.";
  llm.check(both); await settle(); llm.check(both); await settle();
  assert.deepStrictEqual(llm.check(both).map((e) => e.reason), [why.get("unknown"), why.get("unknown")]);
  llm.textStage = null;
  // Words that change past the cap are still dropped, tabs or not.
  llm.complete = async () => " The cat sat on the mat";
  for (const typos of ["Teh kat sitt onn teh matt", "Teh\tkat\tsitt\tonn\tteh\tmatt"]) {
    llm.check(typos);
    await settle();
    assert.deepStrictEqual(llm.check(typos), [], typos);
    assert.strictEqual(llm.status(), "partial", typos);
  }

  // What the engine is not sure of ("Show unsure fixes"): beside the suggestions, never among them, never on a word one of them touches.
  {
    const was = llm.complete, line = "A flat to live for a year. She go home.", at = line.indexOf(" for a year");
    llm.complete = async (s) => (s.startsWith("A flat") ? { content: s, maybe: [{ start: at, end: at, replacement: " in" }] } : { content: "She goes home.", maybe: [{ start: 4, end: 6, replacement: "went" }] });
    llm.check(line);
    while (llm.status() === "checking") await new Promise((r) => setTimeout(r, 1));
    assert.deepStrictEqual(llm.check(line).map((e) => e.replacement), ["goes"]);
    assert.deepStrictEqual(llm.maybe, [{ start: at, end: at, replacement: " in", reason: "Nitpicky isn't sure about this one. Read it before you accept.", type: "maybe", rule: "easy-model" }]);
    globalThis.NitpickyMemory ??= (require("../../public/memory.js"), globalThis.NitpickyMemory);
    const dismissed = { dictionary: [], ignored: [globalThis.NitpickyMemory.ignoreKey(line, at, at, " in")], dialect: "us" };
    llm.check(line, undefined, { memory: dismissed });
    while (llm.status() === "checking") await new Promise((r) => setTimeout(r, 1));
    assert.deepStrictEqual([llm.check(line, undefined, { memory: dismissed }).length, llm.maybe], [1, []], "a dismissed one stays away");
    llm.complete = was;
  }

  // Run-on flags from the grammar tagger: optional clarity suggestions next to the fixes, never merged into them.
  const long = "We went to the store and we bought some milk and then we walked home and we made dinner and we watched a film and we went to bed late";
  llm.complete = async () => ({ content: ` ${long}`, flagged: ` ${long.replace("walked home and", "walked home. And")}` });
  llm.check(long);
  await settle();
  const shown = llm.check(long);
  assert.strictEqual(shown.length, 1, "one flag, no fixes");
  assert.strictEqual(shown[0].type, "clarity");
  assert.deepStrictEqual([long.slice(shown[0].start, shown[0].end), shown[0].replacement], ["home and", "home. And"], "the break, its capital and the word before are one suggestion");

  // Choosing another model means asking again, because it may answer differently.
  asked = [];
  llm.complete = async (s) => { asked.push(s); return ` ${s}`; };
  llm.check("I recieved teh letter on monday.");
  await settle();
  assert.strictEqual(asked.length, 0, "a known sentence isn't sent again");
  llm.reset();
  llm.check("I recieved teh letter on monday.");
  await settle();
  assert.strictEqual(asked.length, 1, "after a model change it is");

  // The bug behind a false "Looks good": everything was dropped as too big a change, which isn't the same as fine.
  llm.complete = async () => " Something else entirely was written here by the model today.";
  const risky = "My friend go to shop.";
  llm.check(risky);
  await settle();
  assert.deepStrictEqual(llm.check(risky), [], "too big a change is still never suggested");
  assert.strictEqual(llm.status(), "partial", "and the interface must not call the text good");
  llm.complete = async (s) => ` ${s}`;
  llm.check("Short and fine.");
  await settle();
  llm.check("Short and fine.");
  assert.strictEqual(llm.status(), null, "once that sentence is gone, so is the warning");
  llm.check(`${"word ".repeat(300)}end.`);
  assert.strictEqual(llm.status(), "partial", "a sentence too long to check is reported too");
  llm.check("Short and fine.");
  assert.strictEqual(llm.status(), null);
  // A sentence the tagger cut at its 80 pieces had its tail unchecked; its first part's fixes still show.
  llm.complete = async () => ({ content: " She goes home and then some more words.", cut: true });
  llm.check("She go home and then some more words.");
  await settle();
  assert.strictEqual(llm.check("She go home and then some more words.").length, 1, "the first part's fix shows");
  assert.strictEqual(llm.status(), "partial", "a cut sentence is reported as partly checked");
  llm.check("Short and fine.");
  assert.strictEqual(llm.status(), null);
  asked = [];
  llm.complete = async (s) => { asked.push(s); return ` ${s}`; };

  // In a rich editor the heading is only separated by a block, not a line break.
  llm.check("Words here.ReferencesSmith wrote teh title.", ["Words here.".length, "Words here.References".length]);
  await settle();
  assert.deepStrictEqual(asked, ["Words here."], "references are skipped in rich editors too");
  asked = [];

  // A reference list is left alone.
  asked = [];
  llm.check("Plain words here.\n\nReferences\nSmith. (2020). Teh title of it.");
  await settle();
  assert.deepStrictEqual(asked, ["Plain words here."], "the model never reads references");

  // Each sentence goes to the model with the document's repeated words it contains (and whether the document ever
  // capitalizes them), so the spelling layer can tell a repeated typo from a name; a different document asks again.
  // The cache is keyed by the sentence; an answer is only stale when an UNKNOWN word in it (the engine reports which) changes between
  // once / repeated / repeated and capitalized, so common words repeating as the writer types never re-check the document.
  let docs = [];
  llm.reset();
  const unknownIn = (s) => (s.includes("excercise") ? ["excercise"] : s.includes("Puerquitour") ? ["puerquitour"] : []);
  llm.complete = async (s, doc) => { docs.push([s, doc]); return { content: ` ${s}`, unknown: unknownIn(s) }; };
  const essay = "I like excercise a lot. We met Puerquitour twice. Puerquitour is fun. My excercise is long.";
  llm.check(essay);
  await settle();
  // Every repeated word in the sentence goes along (common ones too: only the engine knows which are unknown).
  const entry = (doc, w) => doc.find(([x]) => x === w);
  assert.deepStrictEqual(docs.map(([s]) => s), ["I like excercise a lot.", "We met Puerquitour twice.", "Puerquitour is fun.", "My excercise is long."]);
  assert.deepStrictEqual([entry(docs[0][1], "excercise"), entry(docs[1][1], "puerquitour"), entry(docs[2][1], "puerquitour"), entry(docs[3][1], "excercise")],
    [["excercise", false], ["puerquitour", true], ["puerquitour", true], ["excercise", false]], "the repeated words go with their sentences");
  assert.ok(!entry(docs[0][1], "like"), "a word used once in the document isn't sent");
  docs = [];
  llm.check(essay + " And one more line here.");
  await settle();
  assert.deepStrictEqual(docs.map(([s]) => s), ["And one more line here."], "a new sentence doesn't re-check the others");
  docs = [];
  llm.check("I like excercise a lot.");
  await settle();
  assert.deepStrictEqual(docs, [["I like excercise a lot.", []]], "the typo no longer repeats: asked again");

  // Icons in the pill's cards only work inside template literals; anywhere else, ${icon("x")} would show as text.
  const read = (file) => require("fs").readFileSync(`${PUBLIC}/${file}`, "utf8");
  assert.ok(!/['"]<[^'"\n`]*\$\{icon\(/.test(read("content.js")) && !/'[^'\n`]*\$\{icon\(/.test(read("content.js").replace(/[a-z]'[a-z]/gi, "")), "every icon is inside a template literal");
  require("../../public/icons.js");
  for (const file of ["content.js"]) {  // the Svelte pages use their own inline icons
    for (const m of read(file).matchAll(/(?:\bicon|icons\.element|NitpickyIcons\.element)\("([a-z0-9-]+)"\)|data-icon="([a-z0-9-]+)"/g)) {
      assert.ok(globalThis.NitpickyIcons.names.includes(m[1] || m[2]), `${file} uses an icon that isn't bundled: ${m[1] || m[2]}`);
    }
  }

  // Which sites it runs on.
  assert.ok(tools.siteMatches("mail.example.com", "example.com") && tools.siteMatches("www.example.com", "example.com") && tools.siteMatches("example.com", "www.example.com"), "a site covers its subdomains, and www doesn't matter");
  assert.ok(!tools.siteMatches("notexample.com", "example.com") && !tools.siteMatches("example.com.evil.org", "example.com") && !tools.siteMatches("example.com", "mail.example.com"), "lookalikes don't match, and a subdomain doesn't cover its parent");
  assert.ok(tools.siteAllowed("a.com", { paused: [] }) && !tools.siteAllowed("a.com", { paused: ["a.com"] }), "everywhere except what's listed, by default");
  assert.ok(tools.siteAllowed("a.com", { siteMode: "only", onlySites: ["a.com"], paused: ["a.com"] }), "only mode ignores the skip list");
  assert.ok(!tools.siteAllowed("b.com", { siteMode: "only", onlySites: ["a.com"] }) && !tools.siteAllowed("a.com", { siteMode: "only", onlySites: [] }), "and blocks anything not listed");
  for (const [typed, site] of [["example.com", "example.com"], ["  https://www.Example.com/some/page?q=1 ", "example.com"], ["*.example.com", "example.com"], ["mail.example.co.uk:8080", "mail.example.co.uk"], ["localhost", "localhost"], ["127.0.0.1", "127.0.0.1"]]) assert.strictEqual(tools.siteFromInput(typed), site, typed);
  for (const typed of ["", "   ", "not a site", "example", "a..b", "javascript:alert(1)"]) assert.strictEqual(tools.siteFromInput(typed), null, typed);

  // The worker on install and on update (background.js, with stand-ins for Chrome and the browser's private storage).
  const worker = async (saved, grammarFiles, oldFiles) => {
    const store = { ...saved }, opened = [], listeners = {};
    const folder = (names) => ({ names: new Set(names), async *keys() { yield* this.names; },
      getFileHandle: async function (n) { if (!this.names.has(n)) throw new Error("NotFound"); return {}; },
      removeEntry: async function (n) { this.names.delete(n); } });
    const models = folder(oldFiles), grammar = folder(grammarFiles);
    models.getDirectoryHandle = async (n) => { if (n === "grammar" && grammarFiles.length) return grammar; throw new Error("NotFound"); };
    const saved_ = { chrome: globalThis.chrome, importScripts: globalThis.importScripts, navigator: Object.getOwnPropertyDescriptor(globalThis, "navigator") };
    globalThis.importScripts = () => {};
    Object.defineProperty(globalThis, "navigator", { value: { storage: { getDirectory: async () => ({ getDirectoryHandle: async (n) => { if (n === "models") return models; throw new Error("NotFound"); } }) } }, configurable: true });
    globalThis.chrome = {
      runtime: { onInstalled: { addListener: (f) => { listeners.installed = f; } }, onMessage: { addListener: (f) => { listeners.message = f; } } },
      storage: { local: { get: async (keys) => (typeof keys === "string" ? (keys in store ? { [keys]: store[keys] } : {}) : { ...keys, ...store }), set: async (v) => Object.assign(store, v),
        remove: async (keys) => { for (const k of [].concat(keys)) delete store[k]; } } },
      tabs: { create: (o) => opened.push(o.url), onRemoved: { addListener() {} }, onUpdated: { addListener() {} } }, offscreen: {},
    };
    delete require.cache[require.resolve("../../public/background.js")];
    require("../../public/background.js");
    return { store, opened, models, ask: (message, sender = {}) => new Promise((resolve, reject) => { if (listeners.message(message, sender, resolve) !== true) reject(new Error(`${message.type}: no answer`)); }), fire: async (reason) => { listeners.installed({ reason }); await new Promise((r) => setTimeout(r, 30)); } };
  };
  const GRAMMAR = ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"];
  let w = await worker({}, [], []);
  await w.fire("install");
  assert.ok(w.opened.includes("setup.html") && w.store.engine === "none", "a new install opens setup, and nothing is checked until a model is added");
  for (const saved of [{ engine: "tagger-thorough" }, { setupComplete: true }]) {
    w = await worker(saved, GRAMMAR, []);
    await w.fire("install");
    assert.deepStrictEqual(w.opened, [], "a returning user skips setup, even after reinstalling with saved settings");
  }
  w = await worker({ engine: "model" }, GRAMMAR, ["nitpicky-rewrite-best.Q8_0.gguf", "notes.txt"]);
  await w.fire("update");
  assert.strictEqual(w.store.engine, "tagger", "an old .gguf choice moves to the grammar model once it's added");
  assert.deepStrictEqual([...w.models.names], ["notes.txt"], "and the old .gguf grammar files are deleted, nothing else");
  w = await worker({ engine: "server" }, ["config.json"], []);
  await w.fire("update");
  assert.strictEqual(w.store.engine, "none", "a slot without all its files is not a model");
  w = await worker({ engine: "tagger-thorough" }, GRAMMAR, []);
  await w.fire("update");
  assert.strictEqual(w.store.engine, "tagger-thorough", "a current choice is kept");
  // The careful toggle is gone (the desktop's model decides), so its saved value goes too.
  w = await worker({ engine: "tagger", desktopCareful: true }, GRAMMAR, []);
  await w.fire("update");
  assert.ok(!("desktopCareful" in w.store) && w.store.engine === "tagger", "an update drops desktopCareful, nothing else");

  // The troubleshooting pages' two messages: the ports as they answer, and this browser's own engine with its error, never the desktop's.
  {
    const realFetch = globalThis.fetch, status = { grammar_model: "standard", running: "standard", careful: false, models: [] };
    const ports = { 8080: async () => new Response("<html>"), 18080: async () => new Response(JSON.stringify(status)) };
    const asked = [];
    globalThis.fetch = async (url) => { asked.push(url); const answer = ports[new URL(url).port]; if (!answer) throw new TypeError("refused"); return answer(); };
    try {
      w = await worker({ engine: "tagger-thorough" }, GRAMMAR, []);
      assert.deepStrictEqual(await w.ask({ type: "nitpicky-find-desk" }), [{ port: 8080, at: "other" }, { port: 18080, at: "nitpicky" }, { port: 28080, at: "none" }]);
      ports[18080] = async () => new Response("", { status: 503 });
      assert.strictEqual((await w.ask({ type: "nitpicky-find-desk" }))[1].at, "starting");
      // Windows takes about 2 s to refuse a closed port: the wait is longer than that, and a port that ran out of time is told as slow, never as another program.
      const realTimeout = AbortSignal.timeout, waits = [];
      ports[28080] = async () => { throw new DOMException("timed out", "TimeoutError"); };
      AbortSignal.timeout = (ms) => { waits.push(ms); return realTimeout.call(AbortSignal, ms); };
      try { assert.strictEqual((await w.ask({ type: "nitpicky-find-desk" }))[2].at, "slow"); } finally { AbortSignal.timeout = realTimeout; delete ports[28080]; }
      assert.ok(waits.length === 3 && waits.every((ms) => ms >= 3000 && ms < 5000), String(waits));
      ports[18080] = async () => new Response(JSON.stringify(status));
      for (const part of ["model", "dictation", "nope", undefined]) await w.ask({ type: "nitpicky-fix", part });
      assert.deepStrictEqual(w.opened, ["setup.html#fix-model", "setup.html#fix-dictation"], "a page's Troubleshoot opens a known page only");
      await w.ask({ type: "nitpicky-add-model" });
      assert.strictEqual(w.opened.at(-1), "setup.html#models", "a page's Add a model opens the models");
      asked.length = 0;
      let answer = { error: "Error: model.onnx: no such file" };
      const sent = [];
      chrome.offscreen.hasDocument = async () => true;
      chrome.runtime.sendMessage = async (m) => { sent.push(m); return answer; };
      assert.deepStrictEqual(await w.ask({ type: "nitpicky-try-engine" }), { ok: false, error: "model.onnx: no such file" });
      assert.ok(sent[0].type === "nitpicky-offscreen-tag" && sent[0].thorough === true && !asked.length, "the chosen model, in this browser");
      answer = { content: "They have two cats." };
      assert.deepStrictEqual(await w.ask({ type: "nitpicky-try-engine" }), { ok: true });
      chrome.runtime.sendMessage = async () => { throw new Error("Could not establish connection."); };
      assert.deepStrictEqual(await w.ask({ type: "nitpicky-try-engine" }), { ok: false, error: "Could not establish connection." });
    } finally {
      globalThis.fetch = realFetch;
    }
  }

  // The card's own functions against a fake llama-server.
  {
    const realFetch = globalThis.fetch;
    let calls = [], answer = () => "";
    // A server with no /tokenize: decoding is plain (the banlist has its own tests in test-rewrite-decode.js), one /completion per try.
    const post = async (route, body) => { if (route === "/tokenize") throw new Error("404"); calls.push(body); return { content: ` ${answer(body)}` }; };
    const opts = { amount: "", mode: "retry", post };
    const meeting = "The meeting starts in the evening, so we can drive there after work.";
    const better = "The meeting begins in the evening, which means we can drive over after work.";
    // 1. Each paragraph and a heading line are their own passages, the line breaks kept exactly (the model stops at a newline).
    const paras = tools.rewritePassages("Introduction\nThe results came in late.\n\nThen we went home early.");
    assert.deepStrictEqual([paras.chunks, paras.seps], [["Introduction", "The results came in late.", "Then we went home early."], ["\n", "\n\n", ""]]);
    // 4. An empty answer never deletes text: that passage stays as written, and says why.
    answer = () => "";
    let r = await tools.rewriteWithModel(meeting, () => false, null, opts);
    assert.strictEqual(r.text, meeting, "an empty answer keeps the original");
    assert.ok(r.problems.flat().length > 0, "and is reported");
    // 6. The selection's own leading and trailing spaces stay where they were.
    answer = () => better;
    r = await tools.rewriteWithModel(` ${meeting} `, () => false, null, opts);
    assert.strictEqual(r.text, ` ${better} `);
    // 5. A closed card stops the work between requests: no retry is sent after it closed.
    calls = [];
    answer = () => meeting; // a copy, which would be retried
    await assert.rejects(tools.rewriteWithModel(meeting, () => calls.length >= 1, null, opts), (e) => e.cancelled === true);
    assert.strictEqual(calls.length, 1, "no retry after the card closed");
    globalThis.fetch = realFetch;
  }
  // "cannot" is a negation, and a dropped year may become "the following year" when the year before stays.
  {
    const club = "He lost in 2006 and won in 2007 for the club.";
    assert.ok(!tools.rewriteProblems("I can't go to the party tonight.", "I cannot go to the party this evening.").length, "can't -> cannot is no change");
    assert.ok(tools.rewriteProblems("I can't go to the party tonight.", "I can go to the party this evening.").includes("A not, no or never changed."));
    assert.ok(!tools.rewriteProblems("I won't go to the party tonight.", "I will not go to the party this evening.").length);
    assert.deepStrictEqual(tools.humanizeProblems(club, "He lost in 2006 and won the following year for the club."), []);
    assert.deepStrictEqual(tools.humanizeProblems(club, "He lost in 2006 and won later for the club."), ["Numbers changed or missing: 2007."]);
    assert.deepStrictEqual(tools.humanizeProblems("He won the cup in 2007 for the club.", "He won the cup the following year for the club."), ["Numbers changed or missing: 2007."]);
    assert.deepStrictEqual(tools.humanizeProblems("In 2006, 2007 and 2008 he won the cup.", "In 2006 he won the cup, the next year too."), ["Numbers changed or missing: 2008."]);
  }
  // A rewrite's grammar is checked and waited for, and the field's own queued sentences are not dropped.
  {
    llm.reset();
    const asked = [];
    llm.complete = async (s) => { asked.push(s); await settle(); return s === "She go home." ? " She goes home." : ` ${s}`; };
    llm.check("I saw it there. Then I left early.");  // the field's two sentences, queued
    assert.strictEqual(await llm.checkNow("She go home. We left."), 1, "one grammar edit in the text");
    for (let i = 0; i < 6; i++) await settle();
    assert.ok(asked.includes("I saw it there.") && asked.includes("Then I left early."), "the field's queued sentences still get checked");
    llm.reset();
  }
  // A rewrite that adds a grammar mistake fails: it is retried, and if the retry adds one too, the card is told why.
  {
    const realFetch = globalThis.fetch;
    const meeting = "The meeting starts in the evening, so we can drive there after work.";
    const flawed = "The meeting begins in the evening, so we can drives over after work.";
    const better = "The meeting begins in the evening, which means we can drive over after work.";
    let answers = [], calls = 0;
    const post = async (route) => { if (route === "/tokenize") throw new Error("404"); calls++; return { content: ` ${answers.shift()}` }; };
    const opts = { amount: "", mode: "retry", post };
    const errors = async (t) => (t.includes("we can drives") ? 1 : 0);
    answers = [flawed, better];
    let r = await tools.rewriteWithModel(meeting, () => false, errors, opts);
    assert.deepStrictEqual([calls, r.text, r.problems], [2, better, [[]]], "an added mistake is retried and the clean retry shown");
    answers = [flawed, flawed];
    calls = 0;
    r = await tools.rewriteWithModel(meeting, () => false, errors, opts);
    assert.ok(r.problems[0].includes("It adds a grammar mistake."), JSON.stringify(r.problems));
    globalThis.fetch = realFetch;
  }
  // 2. The worker's rewriter route: only /completion, /tokenize, /detokenize and "info"; each names the rewriter
  // model it found; a streamed completion comes back whole with its tokens.
  {
    const realFetch = globalThis.fetch, seen = [];
    let listed = [{ id: "nitpicky-rewriter-2b.Q8_0" }];
    globalThis.fetch = async (url, options) => {
      const body = options?.body ? JSON.parse(options.body) : null;
      seen.push([String(url).replace("http://127.0.0.1:8080", ""), body]);
      if (String(url).endsWith("/models")) return new Response(JSON.stringify({ data: listed }));
      if (String(url).endsWith("/completion")) {
        return new Response(['data: {"content":" Hi","tokens":[5],"stop":false}', 'data: {"content":" there","tokens":[6],"stop":false}', 'data: {"content":"","tokens":[],"stop":true}', ''].join("\n\n"));
      }
      return new Response(JSON.stringify({ tokens: [1, 2] }));
    };
    const w3 = await worker({}, [], []);
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "info", body: {} }), { json: { model: "nitpicky-rewriter-2b.Q8_0" } });
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/completion", body: { prompt: "p", return_tokens: true } }), { json: { content: " Hi there", tokens: [5, 6] } });
    const asked = seen.filter(([u]) => u === "/completion")[0][1];
    assert.deepStrictEqual([asked.model, asked.stream, asked.prompt], ["nitpicky-rewriter-2b.Q8_0", true, "p"], "the completion names the model and streams");
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/tokenize", body: { content: "x" } }), { json: { tokens: [1, 2] } });
    // The tab that asked hears how many characters came, and stops the request once it no longer wants them.
    const heard = [];
    globalThis.chrome.tabs.sendMessage = async (tab, m, to) => { heard.push([tab, m, to]); return { go: false }; };
    let signal = null;
    const answered = globalThis.fetch;
    globalThis.fetch = (url, options) => { if (String(url).endsWith("/completion")) signal = options.signal; return answered(url, options); };
    await w3.ask({ type: "nitpicky-rewrite", route: "/completion", body: { prompt: "p" }, id: 7 }, { tab: { id: 4 }, frameId: 2 });
    globalThis.fetch = answered;
    assert.deepStrictEqual(heard[0], [4, { type: "nitpicky-rewrite-words", id: 7, n: 3 }, { frameId: 2 }]);
    assert.ok(signal.aborted, "the request is ended");
    assert.strictEqual(seen.filter(([u]) => u === "/tokenize")[0][1].model, "nitpicky-rewriter-2b.Q8_0");
    assert.strictEqual(seen.filter(([u]) => u === "/tokenize")[0][1].stream, undefined, "only a completion streams");
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/v1/chat/completions", body: {} }), { error: true }, "no other route goes through");
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/slots", body: {} }), { error: true });
    seen.length = 0;
    listed = [{ id: "something-else" }];
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/tokenize", body: { content: "x" } }), { missing: true });
    assert.deepStrictEqual(seen.map(([u]) => u), ["/models"], "no rewriter model: nothing else is asked");
    globalThis.fetch = async () => { throw new TypeError("Failed to fetch"); };
    assert.deepStrictEqual(await w3.ask({ type: "nitpicky-rewrite", route: "/completion", body: { prompt: "p" } }), { missing: true }, "nothing is running: the card says to start the desktop app");
    globalThis.fetch = realFetch;
  }

  // The desktop's 12B careful check, once the quick suggestions have settled and the text has rested.
  {
    llm.reset();
    llm.onChange = null;
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    assert.strictEqual(llm.carefulPause, 1500, "asked 1.5 s after the last change");
    assert.ok(/sendMessage\(\{ type: "nitpicky-careful", text, breaks, \.\.\.\(Object\.keys\(rules \|\| \{\}\)\.length \? \{ rules \} : \{\}\), \.\.\.\(memory \? \{ memory \} : \{\}\) \}\)/.test(read("llm-engine.js")), "the worker is asked for the careful check, with the rules and the memory when there are some");
    llm.carefulPause = 40;
    const asks = [];
    llm.askCareful = (text, breaks, rules) => new Promise((resolve) => asks.push({ text, breaks, rules, resolve }));
    let quickWait = 0;
    llm.complete = async (s) => { await wait(quickWait); return s.replace(" go ", " goes "); };
    const He = { start: 0, end: 3, replacement: "He", reason: "r", type: "grammar" };
    const text = "She go home.", quick = () => llm.check(text).map((e) => e.replacement);
    // Off (the default): never asked.
    llm.check(text);
    await wait(120);
    assert.strictEqual(asks.length, 0, "the toggle is off");
    llm.setCareful(true);
    assert.deepStrictEqual(quick(), ["goes"], "the quick suggestions first");
    assert.strictEqual(llm.shownTier, llm.deskTier, "the quick answers are the desktop's quick tier (sharing names it)");
    await wait(20);
    assert.strictEqual(asks.length, 0, "not before the pause");
    await wait(60);
    assert.deepStrictEqual(asks.map((a) => [a.text, a.breaks]), [[text, []]], "one request for the settled text");
    assert.strictEqual(llm.status(), null, "a quick answer flashes nothing");
    await wait(320);
    assert.strictEqual(llm.status(), "careful", "Checking more carefully… once it takes a moment");
    assert.deepStrictEqual(quick(), ["goes"], "the quick ones stay meanwhile");
    asks[0].resolve({ suggestions: [He], partial: true });
    await settle();
    assert.deepStrictEqual(llm.check(text), [He], "the careful suggestions replace the quick ones for that text");
    assert.strictEqual(llm.shownTier, "12b", "what is shown now came from the desktop's 12B");
    llm.ownModel = true;
    llm.check(text);
    assert.strictEqual(llm.shownTier, "own", "or from the writer's own model there (never shared)");
    llm.ownModel = false;
    assert.strictEqual(llm.status(), "partial", "its partial counts");
    await wait(80);
    assert.strictEqual(asks.length, 1, "the same text isn't asked again");
    // A newer edit cancels: the old text's late answer is never shown, and only the newest text is asked.
    llm.check("She go home now.");
    await wait(20);
    llm.check("She go home now!");
    await wait(80);
    assert.deepStrictEqual(asks.slice(1).map((a) => a.text), ["She go home now!"], "the edit in between was never asked");
    llm.check("She go out.");
    asks[1].resolve({ suggestions: [He], partial: false });
    await settle();
    assert.deepStrictEqual(llm.check("She go out.").map((e) => e.replacement), ["goes"], "a late answer for an older text isn't used");
    assert.strictEqual(llm.shownTier, llm.deskTier, "back to the quick tier");
    llm.quickOwn = true;
    llm.check("She go out.");
    assert.strictEqual(llm.shownTier, "own", "a quick model that isn't ours (DeBERTa-large) is never shared either");
    llm.quickOwn = false;
    assert.notStrictEqual(llm.status(), "careful");
    await wait(80);
    // A failure keeps the quick suggestions, says nothing, and isn't retried for that text.
    asks[2].resolve({ error: true });
    await settle();
    assert.deepStrictEqual(llm.check("She go out.").map((e) => e.replacement), ["goes"]);
    assert.strictEqual(llm.status(), null);
    await wait(80);
    assert.strictEqual(asks.length, 3);
    // Blank, or over 20,000 characters: never asked. Breaks are the text's: a new set is a new text.
    llm.check("   ");
    llm.check(`${"She go home. ".repeat(1600)}`);
    await wait(80);
    assert.strictEqual(asks.length, 3);
    llm.check(text, [0]);
    await wait(80);
    assert.deepStrictEqual(asks.slice(3).map((a) => [a.text, a.breaks]), [[text, [0]]]);
    asks[3].resolve({ suggestions: [He], partial: false });
    await settle();
    // Off again: the quick suggestions; on again: asked anew.
    llm.setCareful(false);
    assert.deepStrictEqual(llm.check(text, [0]).map((e) => e.replacement), ["goes"]);
    // Quick still reading: the careful request waits for it.
    llm.reset();
    llm.setCareful(true);
    quickWait = 200;
    llm.check("They go away.");
    await wait(120);
    assert.strictEqual(asks.length, 4, "not while the quick check reads");
    await wait(250);
    assert.deepStrictEqual(asks.slice(4).map((a) => a.text), ["They go away."]);
    asks[4].resolve({ suggestions: [], partial: false });
    await settle();
    assert.deepStrictEqual(llm.check("They go away."), [], "nothing found carefully is nothing shown");
    // A failure after "Checking more carefully…" showed tells the interface, so the pill goes back.
    let changes = 0;
    llm.onChange = () => { changes++; };
    quickWait = 0;
    llm.check("We go now.");
    await wait(450);
    assert.strictEqual(llm.status(), "careful");
    const before = changes;
    asks[5].resolve({ error: true });
    await settle();
    assert.ok(changes > before, "the interface hears of the failure");
    assert.strictEqual(llm.status(), null, "and the line is gone");
    const rejected = changes;
    llm.check("We go home.");
    await wait(450);
    asks[6].resolve(Promise.reject(new Error("the offscreen page went away")));
    await settle();
    assert.ok(changes > rejected && llm.status() === null, "a rejected call too");
    // Cancelled by a newer call (another tab) or a 409: asked again at the next check, once, not marked done.
    llm.check("We go later.");
    await wait(80);
    asks[7].resolve({ error: true, again: true });
    await settle();
    llm.check("We go later.");
    await wait(80);
    assert.deepStrictEqual(asks.slice(8).map((a) => a.text), ["We go later."], "asked again");
    asks[8].resolve({ error: true, again: true });
    await settle();
    llm.check("We go later.");
    await wait(80);
    assert.strictEqual(asks.length, 9, "cancelled twice: not again until the text changes, so two tabs can't take turns forever");
    llm.check("We go later!");
    await wait(80);
    assert.strictEqual(asks.length, 10, "a change asks");
    asks[9].resolve({ suggestions: [], partial: false });
    await settle();
    // The overrides go with the careful ask; the same text under other rules is another ask, and so is the reset.
    llm.check("We go on.", undefined, { rules: { cap1: false } });
    await wait(80);
    assert.deepStrictEqual([asks.length, asks[10]?.rules], [11, { cap1: false }], "asked with the overrides");
    asks[10].resolve({ suggestions: [], partial: false });
    await settle();
    llm.check("We go on.");
    await wait(80);
    assert.deepStrictEqual([asks.length, asks[11].rules], [12, {}], "a reset to the defaults asks again, with no overrides");
    asks[11].resolve({ suggestions: [], partial: false });
    await settle();
    llm.onChange = null;
    llm.setCareful(false);
    llm.reset();
  }
  // The writer's dictionary and dismissals, on the final list after every layer, and the sentence/stage/careful asks carrying and keyed by them.
  {
    llm.reset();
    llm.onChange = null;
    llm.setCareful(false);
    const NM = globalThis.NitpickyMemory, wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const text = "I use Kubernetes and teh cat.", at = (w) => [text.indexOf(w), text.indexOf(w) + w.length];
    const asked = [], carried = [];
    llm.complete = async (sentence, doc, caps, whole, extra) => { asked.push(sentence); carried.push(extra.memory); return ` ${sentence.replace("teh", "the").replace("Kubernetes", "kubernetes")}`; };
    const run = async (memory) => { llm.check(text, undefined, { memory }); await settle(); await settle(); return llm.check(text, undefined, { memory }).map((e) => e.replacement); };
    assert.deepStrictEqual(await run(undefined), ["kubernetes", "the"], "no memory: both fixes");
    assert.deepStrictEqual([asked.length, carried[0]], [1, undefined], "an empty memory carries nothing");
    // spelling and the tagger's edit: the dictionary word is not changed, and the sentence is asked again, with the dictionary in the request
    assert.deepStrictEqual(await run({ dictionary: ["Kubernetes"] }), ["the"]);
    assert.deepStrictEqual([asked.length, carried[1]], [2, { dictionary: ["kubernetes"] }]);
    // no stale answer: an empty memory again gives both back from the first answer, asking nothing
    assert.deepStrictEqual(await run({ dictionary: [], ignored: [], dialect: "us" }), ["kubernetes", "the"]);
    assert.strictEqual(asked.length, 2);
    // a dismissal is applied to the final list: nothing is asked again, the dialect rides along
    const [a, b] = at("teh"), key = NM.ignoreKey(text, a, b, "the");
    assert.deepStrictEqual(await run({ ignored: [{ key }] }), ["kubernetes"]);
    assert.strictEqual(asked.length, 2, "dismissing asks nothing");
    assert.deepStrictEqual(await run({ dialect: "uk" }), ["kubernetes", "the"]);
    assert.deepStrictEqual([asked.length, carried[2]], [3, { dialect: "uk" }]);
    // the text stage: asked with the dictionary (the desktop applies it), kept by it, and its own edit to a dictionary word is dropped from the final list
    const stages = [];
    llm.textStage = async (original, merged, tier, R, memory) => { stages.push(memory); return merged.replace("cat", "Cat"); };
    llm.reset();
    const withStage = async (memory) => { for (let i = 0; i < 3; i++) { llm.check(text, undefined, { memory }); await wait(30); } return llm.check(text, undefined, { memory }).map((e) => e.replacement).join("|"); };
    assert.ok((await withStage(undefined)).includes("Cat"), "the stage's capital is shown");
    assert.deepStrictEqual(stages, [undefined]);
    assert.ok(!(await withStage({ dictionary: ["cat"] })).includes("Cat"), "a dictionary word the stage would change is not shown");
    assert.deepStrictEqual(stages.at(-1), { dictionary: ["cat"] });
    assert.ok((await withStage(undefined)).includes("Cat"), "and back with the memory empty: the stage answer made without it");
    llm.textStage = null;
    // rule ids: a sentence answer's owners and a stage answer's owners ({ merged, owners }) give each suggestion its rule
    llm.complete = async (sentence) => ({ content: sentence.replace("teh", "the"), owners: [[text.indexOf("teh"), text.indexOf("teh") + 3, "spelling"]] });
    llm.textStage = async (original, merged) => ({ merged: merged.replace("cat", "Cat"), owners: [[merged.indexOf("cat"), merged.indexOf("cat") + 3, "cap1"]] });
    llm.reset();
    for (let i = 0; i < 3; i++) { llm.check(text); await wait(30); }
    assert.deepStrictEqual(llm.check(text).map((e) => [e.replacement, e.rule]), [["the", "spelling"], ["Cat", "cap1"]]);
    llm.textStage = async (original, merged) => merged.replace("cat", "Cat");  // a stage that answers with the text only: the grammar model's
    llm.reset();
    for (let i = 0; i < 3; i++) { llm.check(text); await wait(30); }
    assert.deepStrictEqual(llm.check(text).map((e) => e.rule), ["spelling", "grammar-model"]);
    llm.textStage = null;
    // the 12B: asked with the dictionary and the dismissal keys, kept by both, filtered on its final list
    llm.reset();
    llm.complete = async (s) => ` ${s}`;
    llm.carefulPause = 20;
    const careful = [];
    llm.askCareful = (whole, breaks, rules, memory) => new Promise((resolve) => careful.push({ memory, resolve }));
    llm.setCareful(true);
    const answer = { suggestions: [{ start: a, end: b, replacement: "the", reason: "r", type: "grammar" }, { start: 6, end: 16, replacement: "Kubernetes's", reason: "r", type: "grammar" }], partial: false };
    llm.check(text, undefined, { memory: { dictionary: ["kubernetes"], ignored: [{ key }] } });
    await wait(60);
    assert.deepStrictEqual(careful[0].memory, { dictionary: ["kubernetes"], ignored: [key] });
    careful[0].resolve(answer);
    await settle();
    assert.deepStrictEqual(llm.check(text, undefined, { memory: { dictionary: ["kubernetes"], ignored: [{ key }] } }), [], "the 12B's edits to a dictionary word and a dismissed one are both gone");
    assert.strictEqual(llm.check(text, undefined, { memory: {} }).length, 0, "another memory is another ask: nothing shown until its answer");
    await wait(60);
    assert.strictEqual(careful.length, 2, "a change of memory asks the 12B again");
    careful[1].resolve(answer);
    await settle();
    assert.strictEqual(llm.check(text, undefined, { memory: {} }).length, 2);
    llm.setCareful(false);
    llm.reset();
  }
  console.log("ALL CHECKS PASSED");
})().catch((error) => { console.error(error); process.exit(1); });
