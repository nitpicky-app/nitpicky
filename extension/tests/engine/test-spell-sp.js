// SP1 / SP_BROWSER spelling restraint (spell.py sp_leave, sp_same, foreign(text, SP_FOREIGN_MIN)), ported from spell.py's own checks
// with a tiny dictionary, so no data is needed: node extension/tests/engine/test-spell-sp.js
const assert = require("assert");
require("../../public/rules.js");
require("../../public/rules-new.js");
require("../../public/spell.js");
const S = globalThis.NitpickySpell;
const doc = {
  words: ["the", "cat", "sat", "on", "mat", "and", "grow", "accurate", "because", "a", "I", "do", "not", "want", "this", "to", "go"],
  counts: { gow: 50, vid: 12, rlly: 3, becuase: 40, acurate: 2, teh: 400 },
  pairs: {}, misspellings: ["becuase", "teh"], informal: [], chat: ["idk"],
  settings: { FOREIGN_MIN: 3, FOREIGN_SHARE: 0.25, LEXICON_MIN: 3, FREQ_WEIGHT: 0.5 }, flags: { channel: true }, channel: { edits: {}, chars: {} },
  sp: { common: true, vowelless: true, foreign_text: true }, sp_browser: { common: false, vowelless: true, foreign_text: true },
  sp_common: 10, sp_foreign_min: 2,
};
const on = (tier) => { globalThis.NITPICKY_TIER = tier; S.load(doc); };

on("desk");  // spell.SP1: the writer's term, name or abbreviation is left by any edit
assert.ok(S.spLeave("gow") && S.spLeave("vid") && S.spLeave("Gow") && S.spLeave("rlly") && S.spLeave("pfp"));
assert.ok(!S.spLeave("becuase"), "a listed misspelling is not a term, however common");
assert.ok(!S.spLeave("acurate") && !S.spLeave("the") && !S.spLeave("RLLY") && !S.spLeave("gö") && !S.spLeave("go"));
assert.ok(S.spSame("thats", "That's") && S.spSame("infront", "in front") && !S.spSame("gow", "grow") && S.spSame("Gow", "gow"));
// an agreement fix of a negative ("dont" -> "doesn't") and a dropped plural s ("informations" -> "information") are fixes, not respellings
assert.ok(S.spSame("dont", "doesn't") && S.spSame("informations", "information is") && S.spSame("childrens", "children") && !S.spSame("mins", "minutes"));
// only a noun that takes no -s: "thats" -> "that" and "someones" -> "someone" stay blocked
assert.ok(S.spSame("wprk", "work") && S.spSame("wlrks", "works") && !S.spSame("wnts", "wants") && !S.spSame("pfp", "pop"));  // a vowel typed as the key beside it is no abbreviation
assert.ok(!S.spSame("thats", "that") && !S.spSame("someones", "someone") && S.spSame("feedbacks", "feedback"));
// the whole message, not the sentence, in another language ("Me declaro mestiza"): SP_FOREIGN_MIN 2
assert.ok(S.foreign("Da domani a Padova va in scena Flormart", S.spForeignMin()) && !S.foreign("I do not want this to go", 2));
assert.ok(S.sp().has("foreign_text") && S.spForeignMin() === 2);

// "terms" and "ending", data-driven like the rest; a file without them has neither
assert.ok(!S.term("ldap") && !S.spLeave("ldap") && !S.ownEnding("frequecies", "frequently", "frequencies"));
S.load({ ...doc, sp: { ...doc.sp, terms: true, ending: true }, use: { terms: "ldap logit" } });
assert.ok(S.term("ldap") && S.term("LDAP") && S.spLeave("logit") && !S.term("dap") && !S.term("ldap logit x"));
for (const [w, model, fix, want] of [["frequecies", "frequently", "frequencies", true], ["therrefore", "there", "therefore", true], ["celcius", "calcium", "celsius", true], ["recieve", "received", "receive", true],
  ["choosed", "chose", "choose", true], ["thier", "there", "their", true], ["crached", "cached", "crashed", false], ["dont", "doesn't", "don't", true], ["parrent", "parents", "parent", true]])
  assert.strictEqual(S.ownEnding(w, model, fix), want, w);
// "closer", "inflect" (keepEnding) and "irregular", the same cases as spell.py's own check
assert.ok(!S.irregular("teached") && !S.ownEnding("belife", "believed", "belief"));
S.load({ ...doc, sp: { ...doc.sp, ending: true, closer: true, inflect: true, irregular: true } });
for (const [w, model, fix, want] of [["belife", "believed", "belief", true], ["workd", "workers", "world", true], ["thier", "there", "their", true],
  ["swould", "would", "should", false], ["dont", "doesn't", "don't", true]]) assert.strictEqual(S.ownEnding(w, model, fix), want, w + " closer");
for (const [w, list, gap, want] of [["senarios", ["scenario", "scenarios"], 8, "scenarios"], ["miror", ["mirrors", "mirror"], 8, "mirror"], ["drawed", ["drew", "drowned"], 8, "drew"],
  ["wonderfull", ["wonderful", "wonderfully"], 8, "wonderful"], ["senarios", ["scenario", "scenarios"], 13, "scenario"]])
  assert.strictEqual(S.keepEnding(w, list, new Map([[list[0], 0], [list[1], -gap]]), 8)[0], want, w);
assert.ok(S.irregular("teached") && S.irregular("Thinked") && !S.irregular("walkd") && S.candidates("teached") === null);
assert.ok(!S.ownEnding("personel", "personal", "personnel"));
S.load({ ...doc, sp: { ...doc.sp, mined: true }, mined: { personel: "personnel" } });
assert.ok(S.ownEnding("personel", "personal", "personnel") && !S.ownEnding("personel", "personnel", "personnel") && !S.spLeave("personel"));
assert.deepStrictEqual(S.candidates("personel"), { words: ["personnel"], sure: true });
// two common words run together are two words ("theirown"), unless the pair is unusual ("roomdining")
S.load({ ...doc, words: [...doc.words, "dining", "room"], counts: { ...doc.counts, dining: 900, room: 900 }, pairs: { "dining room": 500 }, settings: { ...doc.settings, SPLIT_PAIR_MIN: 50 } });
assert.deepStrictEqual(S.candidates("diningroom"), { words: ["dining room"], sure: true });
assert.ok((S.candidates("roomdining") || { words: [] }).words[0] !== "room dining");
assert.ok(S.ownEnding("diningroom", "dining", "dining room") && !S.ownEnding("diningroom", "dining room", "dining room"));
// ... and a small word and a common one, from far fewer sightings ("lecturerof"); not where a letter makes it a word
S.load({ ...doc, words: [...doc.words, "lecturer", "arms", "forearms"], counts: { ...doc.counts, lecturer: 900, arms: 900, forearms: 11 }, pairs: { "lecturer of": 5, "for arms": 5 } });
assert.deepStrictEqual(S.candidates("lecturerof"), { words: ["lecturer of"], sure: true });
assert.ok((S.candidates("forarms") || { words: [] }).words[0] !== "for arms");
const opening = (w) => S.candidates(w, "", "", 3, 2.0, null, null, undefined, true);
// a long word that opens a sentence and has one letter doubled or left single is a slip, whatever its use; a surname isn't
S.load({ ...doc, settings: { ...doc.settings, RATIO_MIN: 10 }, sp: { ...doc.sp, starts: true }, words: [...doc.words, "personally", "waters"], counts: { ...doc.counts, personally: 1600, personaly: 4, waters: 900, watters: 15 }, use: { ...doc.use, starts: "personaly watters" } });
assert.ok(opening("Personaly")?.words[0] === "Personally" && opening("Watters") === null);
delete doc.flags; delete doc.channel;  // the rest is the layer without its letter model
on("desk");

// foreignText: the last message's answer is kept (one message, many sentences), and loading the spelling data again drops it
const message = "Da domani a Padova va in scena Flormart";
on("desk");
assert.ok(S.foreignText(message) && S.foreignText(message) && !S.foreignText("I do not want this to go"));
S.load({ ...doc, words: [...doc.words, ...message.toLowerCase().split(" ")] });  // the same words are in the dictionary now
assert.ok(!S.foreignText(message), "a reload of the spelling data must clear the memo");
on("desk");
assert.ok(S.foreignText(message), "and the original data gives the original answer again");

on("browser");  // spell.SP_BROWSER: SP1 minus "common"
assert.ok(!S.spLeave("gow") && !S.spLeave("vid") && S.spLeave("rlly"));

// SP "listed_caps" (Nowdays): a Capitalized listed misspelling is checked like its lowercase form and is no name when repeated
{
  const withCaps = { ...doc, sp: { ...doc.sp, listed_caps: true }, sp_browser: { ...doc.sp_browser, listed_caps: true } };
  const fix = (tier, d, src, document = null) => { globalThis.NITPICKY_TIER = tier; S.load(d); return S.edits(src, [], document, true).map((e) => e.replacement); };
  assert.deepStrictEqual(fix("desk", doc, "Becuase I said so."), [], "the part off: a Capitalized word is a name");
  for (const tier of ["desk", "browser"]) {
    assert.deepStrictEqual(fix(tier, withCaps, "becuase I said so."), ["because"], "a lowercase word is as before");
    assert.deepStrictEqual(fix(tier, withCaps, "Becuase I said so."), ["Because"], tier);
    const noted = S.documentOf('Why is "Becuase" not flagged? Becuase I said so.');  // written Capitalized and repeated: still no name
    assert.deepStrictEqual(fix(tier, withCaps, "Becuase I said so.", noted), ["Because"], tier + " repeated");
    const name = S.documentOf("Gow is here. Gow is there.");
    assert.deepStrictEqual(fix(tier, withCaps, "Gow is there.", name), [], "a repeated Capitalized name stays a term");
    assert.deepStrictEqual(fix(tier, withCaps, "Gow I said so."), [], "a Capitalized word that is no listed misspelling is a name");
  }
}

delete doc.sp; delete doc.sp_browser; delete doc.bf;  // a folder without these settings: nothing is left
on("desk");
assert.ok(!S.spLeave("gow") && !S.spLeave("rlly") && !S.sp().size && !S.bf().agree_case && !S.bf().keep_rerank);

doc.bf = { agree_case: true, keep_rerank: true, rerank_order: true, k: 8, w: 3.0, clamp: 6.0 };
on("desk");
assert.ok(S.bf().agree_case && S.bf().keep_rerank && S.bf().k === 8);
// keep_rerank's re-sort (rerankTop): ties keep string order, a keep logit lifts a candidate (clamped), the rest follow in their order
{
  const r1 = S.rerankTop(["bb", "aa", "dd"], new Map([["bb", 1], ["aa", 1], ["dd", 0.5]]), [0.5, 0.5], 2, 3, 6);
  assert.deepStrictEqual(r1.list, ["aa", "bb", "dd"], "equal ranks: string order; dd is outside the k best and stays last");
  const r2 = S.rerankTop(["bb", "cc"], new Map([["bb", 1], ["cc", 0.9]]), [0.1, 0.999], 2, 3, 6);
  assert.deepStrictEqual(r2.list, ["cc", "bb"], "keep 0.999 lifts cc (logit clamped to 6) past bb at keep 0.1");
  assert.ok(Math.abs(r2.rank.get("cc") - 18.9) < 1e-9 && r2.rank.get("bb") < 0, "the new ranks are returned");
  assert.deepStrictEqual(S.rerankTop([], new Map(), [], 0, 3, 6).list, [], "an empty candidate list");
}

// batched: three unknown words ask three times, the batch is called once, and the outputs are the per-word ones
(async () => {
  const walk = async (keep) => [await keep(["a1", "a2"], 0), await keep(["b1"], 5), await keep(["c1", "c2", "c3"], 9)];
  let calls = 0;
  const batch = async (asks) => { calls++; return asks.map(({ sentences, start }) => sentences.map((s) => s.length + start / 10)); };
  const got = await S.batched(batch, walk);
  assert.strictEqual(calls, 1, "one batch for the sentence");
  assert.deepStrictEqual(got, await walk(async (sentences, start) => sentences.map((s) => s.length + start / 10)), "the outputs are the per-word ones");
  assert.strictEqual(await S.batched(async () => { throw new Error("no reads wanted"); }, async () => 7), 7, "nothing asked: no batch call");
  await assert.rejects(S.batched(async () => [], walk), /answered 0 of 3/, "a short answer is an error");
  console.log("test-spell-sp ok");
})();
