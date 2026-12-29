// Opt-in sharing (feedback.js), without a browser: the masking, the report a suggestion becomes (held to the Worker's own rules, feedback/src/report.js),
// the sender (a stand-in fetch: nothing here reaches the network) and the extension's gates (off, incognito, a site turned off, a page that isn't a site).
//   node extension/tests/engine/test-feedback.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const path = require("path");
globalThis.NitpickyFeedback = undefined;
require("../../public/writing-tools.js");
require("../../public/feedback.js");
const F = globalThis.NitpickyFeedback;

// --- a storage change: the page applies the changed settings, but a sent report alone (every report written, in every tab) is nothing to apply
assert.strictEqual(globalThis.NitpickyTools.settingsFrom({ sentReports: { newValue: [{}] } }), null, "the list of what was sent alone wakes nothing");
assert.deepStrictEqual(globalThis.NitpickyTools.settingsFrom({ enabled: { newValue: false }, sentReports: { newValue: [] } }), { enabled: false }, "with another change, only the other change");
assert.deepStrictEqual(globalThis.NitpickyTools.settingsFrom({ rules: { newValue: { a: false } }, theme: {} }), { rules: { a: false }, theme: undefined }, "a removed key reads as undefined");

// --- masking: emails, links, handles, numbers
const cases = [
  ["Mail me at jo.smith+x@mail.example.co.uk today.", "Mail me at [email] today."],
  ["See https://example.com/a?b=1&c=2, then www.example.org/x.", "See [link], then [link]."],
  ["Ask @jo_99 or @Ann.", "Ask [@handle] or [@handle]."],
  ["It cost 3,000 dollars, 12.5% at 10:30 on 2026-12-11 (call 555 0100).", "It cost [number] dollars, [number]% at [number] on [number] (call [number] [number])."],
  ["Room 42B, version 1.2.3.", "Room [number]B, version [number]."],
  ["A link inside: http://user@host.com/path and then x@y.io.", "A link inside: [link] and then [email]."],
  ["Nothing private here, only words.", "Nothing private here, only words."],
  // Links with no scheme, other schemes, letters beyond English in emails, digits beyond 0-9
  ["see example.com/reset?token=abc123xyz now", "see [link] now"],
  ["at github.com/someone/secret-repo or mysite.io.", "at [link] or [link]."],
  ["get ftp://files.example.net/a.zip", "get [link]"],
  ["write user@münchen.de or josé@example.com or user@localhost", "write [email] or [email] or [email]"],
  ["code ١٢٣ and １２３", "code [number] and [number]"],
  // a missing space after a full stop is a writing slip, not a link
  ["I was there.Then I left. It works in Node.js and e.g. here.", "I was there.Then I left. It works in Node.js and e.g. here."],
];
for (const [text, want] of cases) assert.strictEqual(F.mask(text), want, text);
assert.strictEqual(F.mask(F.mask("a@b.co 12")), "[email] [number]", "masking twice changes nothing more");

// --- the sentence a suggestion is in, and the model's name
const text = "First one. I seen the a dog yesterday. Last one.";
assert.strictEqual(F.sentenceAt(text, text.indexOf("seen")), "I seen the a dog yesterday.");
assert.strictEqual(F.modelId("tagger", "light"), "light");
assert.strictEqual(F.modelId("tagger", "standard"), "standard");
assert.strictEqual(F.modelId("tagger", undefined), "standard");
assert.strictEqual(F.modelId("tagger-thorough", "standard"), "thorough");
// the desktop app answering the extension: its tier, not the extension's own choice
assert.strictEqual(F.modelId("tagger", "light", "std"), "standard");
assert.strictEqual(F.modelId("tagger", "light", "thorough"), "thorough");
assert.strictEqual(F.modelId("none", undefined, "12b"), "12b");
assert.strictEqual(F.modelId("none"), "none");
assert.strictEqual(F.modelId("tagger", "light", null), "light");
assert.strictEqual(F.modelId("tagger", "light", "own"), "own");

// --- the report: masked, held to the server's limits
const base = { sentence: "I seen 3 dogs, see https://x.io now.", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", source: "extension", version: "0.2.0" };
assert.deepStrictEqual(F.report(base), { ...base, sentence: "I seen [number] dogs, see [link] now." });
assert.strictEqual(F.report({ ...base, original: "9 dogs", suggestion: "12 dogs" }).original, "[number] dogs");
assert.strictEqual(F.report({ ...base, model: "own" }), null, "a fix from the writer's own model is never shared");
assert.strictEqual("edited" in F.report(base), false);
assert.strictEqual("rule" in F.report({ ...base, rule: undefined }), false);
assert.strictEqual("rule" in F.report({ ...base, rule: "Not A Rule!" }), false, "a rule id the server would refuse is left out, not the report");
assert.strictEqual(F.report({ ...base, suggestion: "" }).suggestion, "", "a deletion has an empty suggestion");
assert.deepStrictEqual(F.report({ ...base, outcome: "edited", edited: "saw 2" }).edited, "saw [number]");
assert.strictEqual(F.report({ ...base, outcome: "edited" }), null, "edited with no edit");
assert.strictEqual(F.report({ ...base, edited: "x" }), null, "an edit with no 'edited' outcome");
assert.strictEqual(F.report({ ...base, original: "" }), null, "no words to change (an insertion)");
// a fix inside an email or a link would send a piece of it: such a report is not sent at all
assert.strictEqual(F.report({ ...base, sentence: "Write to jonh.smith@example.com today.", original: "jonh", suggestion: "john" }), null);
assert.strictEqual(F.report({ ...base, sentence: "See exmaple.com/page now.", original: "exmaple", suggestion: "example" }), null);
assert.strictEqual(F.report({ ...base, sentence: "Write to jo@x.io, jonh.", original: "jonh", suggestion: "john" }).original, "jonh", "the same words outside the email are fine");
assert.strictEqual(F.report({ ...base, sentence: "x".repeat(1001) }), null);
assert.strictEqual(F.report({ ...base, sentence: "7 ".repeat(200).trim() }), null, "too long once masked");
assert.ok(F.report({ ...base, sentence: "7 ".repeat(100).trim() }), "short enough masked");
assert.strictEqual(F.report({ ...base, original: "y".repeat(301) }), null);
assert.strictEqual(F.report({ ...base, outcome: "ignored" }), null);
assert.strictEqual(F.report({ ...base, source: "web" }), null);
assert.strictEqual(F.report({ ...base, version: "0.2" }), null);
assert.strictEqual(F.report({ ...base, model: "Standard Model" }), null);
// whatever it makes, the Worker accepts: its own check
(async () => {
  const { check } = await import(path.join(PUBLIC, "..", "..", "feedback", "src", "report.js").replace(/\\/g, "/").replace(/^([A-Za-z]):/, "file:///$1:"));
  for (const r of [F.report(base), F.report({ ...base, outcome: "rejected", rule: undefined }), F.report({ ...base, outcome: "edited", edited: "saw it" })]) assert.ok(check(r), JSON.stringify(r));

  // --- sending: one POST, JSON, to the endpoint; only a 201 is a success; a failure is quiet
  const calls = [];
  const fetchWith = (status) => async (url, init) => { calls.push([url, init]); return { status }; };
  assert.strictEqual(await F.send(F.report(base), fetchWith(201)), true);
  assert.strictEqual(calls[0][0], "https://nitpicky-feedback.nitpicky-app.workers.dev/report");
  assert.strictEqual(calls[0][1].method, "POST");
  assert.strictEqual(calls[0][1].headers["Content-Type"], "application/json");
  assert.deepStrictEqual(JSON.parse(calls[0][1].body), F.report(base));
  assert.strictEqual(await F.send(F.report(base), fetchWith(429)), false);
  assert.strictEqual(await F.send(F.report(base), fetchWith(400)), false);
  assert.strictEqual(await F.send(F.report(base), async () => { throw new TypeError("offline"); }), false);

  // --- the list of what was sent: newest first, the last 100
  let list = [];
  for (let i = 0; i < 105; i++) list = F.remember(list, { ...base, original: `w${i}` }, i);
  assert.strictEqual(list.length, 100);
  assert.deepStrictEqual([list[0].original, list[0].at, list[99].original], ["w104", 104, "w5"]);

  // --- the extension's gates, with stand-ins for storage, fetch and the tab
  const message = { type: "nitpicky-feedback", sentence: "I seen 3 dogs.", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", unknown: "ignored" };
  const tab = (over = {}) => ({ tab: { id: 1, url: "https://example.com/page", incognito: false, ...over } });
  const run = async (stored, sender, status = 201) => {
    const store = { ...stored }, fetched = [];
    const storage = { get: async (d) => ({ ...d, ...store }), set: async (v) => Object.assign(store, v) };
    const sent = await F.handle(message, sender, { storage, fetch: async (url, init) => { fetched.push(JSON.parse(init.body)); return { status }; }, version: "0.2.0" });
    return { sent, fetched, store };
  };
  let r = await run({ shareFeedback: true }, tab());
  assert.strictEqual(r.sent, true);
  assert.deepStrictEqual(r.fetched, [{ sentence: "I seen [number] dogs.", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", source: "extension", version: "0.2.0" }]);
  assert.strictEqual(r.store.sentReports.length, 1);
  assert.strictEqual(r.store.sentReports[0].sentence, "I seen [number] dogs.", "the list holds what was sent, masked");
  assert.strictEqual(typeof r.store.sentReports[0].at, "number");
  for (const [name, stored, sender] of [
    ["off (the default)", {}, tab()],
    ["off, said so", { shareFeedback: false }, tab()],
    ["a private window", { shareFeedback: true }, tab({ incognito: true })],
    ["a site turned off", { shareFeedback: true, paused: ["example.com"] }, tab()],
    ["a site not in the only-these list", { shareFeedback: true, siteMode: "only", onlySites: ["other.com"] }, tab()],
    ["checking turned off", { shareFeedback: true, enabled: false }, tab()],
    ["the setup page", { shareFeedback: true }, tab({ url: "chrome-extension://abc/setup.html" })],
    ["no tab", { shareFeedback: true }, {}],
  ]) {
    r = await run(stored, sender);
    assert.deepStrictEqual([name, r.sent, r.fetched.length, r.store.sentReports], [name, false, 0, undefined]);
  }
  r = await run({ shareFeedback: true, siteMode: "only", onlySites: ["example.com"] }, tab());
  assert.strictEqual(r.sent, true, "a site in the only-these list");
  r = await run({ shareFeedback: true }, tab(), 429);
  assert.deepStrictEqual([r.sent, r.fetched.length, r.store.sentReports], [false, 1, undefined], "refused: dropped, not listed");
  // a report the server's rules would refuse is never sent
  const long = await F.handle({ ...message, sentence: "x".repeat(2000) }, tab(), { storage: { get: async (d) => ({ ...d, shareFeedback: true }), set: async () => {} }, fetch: async () => { throw new Error("must not send"); }, version: "0.2.0" });
  assert.strictEqual(long, false);
  // a storage or fetch that throws never throws out
  assert.strictEqual(await F.handle(message, tab(), { storage: { get: async () => { throw new Error("gone"); } }, fetch: async () => ({ status: 201 }), version: "0.2.0" }), false);
  // many at once (Accept all): none is lost from the list
  const store = { shareFeedback: true };
  const storage = { get: async (d) => ({ ...d, ...store }), set: async (v) => Object.assign(store, v) };
  await Promise.all(Array.from({ length: 12 }, (_, i) => F.handle({ ...message, original: `w${i}` }, tab(), { storage, fetch: async () => ({ status: 201 }), version: "0.2.0" })));
  assert.strictEqual(store.sentReports.length, 12);

  // --- reports the writer sends by hand: a wrong suggestion, or a problem
  const hand = { sentence: "I saw there dog near x.io today.", original: "there", suggestion: "their", outcome: "reported", model: "standard", source: "extension", version: "0.1.0" };
  assert.deepStrictEqual(F.report(hand), { ...hand, sentence: "I saw there dog near [link] today." });
  assert.strictEqual(F.report({ ...hand, edited: "there, 2" }).edited, "there, [number]", "what it should say, masked");
  assert.strictEqual("edited" in F.report({ ...hand, edited: "   " }), false, "an empty box is left out");
  assert.strictEqual(F.report({ ...hand, original: "", suggestion: "," }).original, "", "a reported insertion");
  const wide = F.report({ ...hand, sentence: "word ".repeat(400) + "there dog " + "more ".repeat(400) });
  assert.ok(wide && wide.sentence.includes("there dog") && wide.sentence.length <= 1000, "a very long sentence is cut around the words");
  assert.strictEqual(F.report({ ...hand, model: "own" }), null);
  const typed = { problem: "  It missed teh, ask jo@x.io  ", model: "standard", source: "desktop", version: "0.1.0" };
  assert.deepStrictEqual(F.problem(typed), { ...typed, problem: "It missed teh, ask [email]" });
  for (const no of ["", "   ", "x".repeat(2001)]) assert.strictEqual(F.problem({ ...typed, problem: no }), null);
  // Masking makes a number longer: a report that fitted as typed is cut to the server's limit, not dropped with "check your connection".
  assert.strictEqual(F.problem({ ...typed, problem: "1 ".repeat(1000) }).problem.length, 2000);
  const cut = F.report({ sentence: "We saw " + "1 ".repeat(290), original: "saw", suggestion: "see", outcome: "reported", edited: "2 ".repeat(150), model: "standard", source: "desktop", version: "0.1.0" });
  assert.deepStrictEqual([cut.sentence.length, cut.edited.length], [1000, 300]);
  for (const r of [F.report(hand), F.report({ ...hand, edited: "there" }), F.report({ ...hand, original: "" })]) assert.ok(check(r), JSON.stringify(r));
  const { checkProblem } = await import(path.join(PUBLIC, "..", "..", "feedback", "src", "report.js").replace(/\\/g, "/").replace(/^([A-Za-z]):/, "file:///$1:"));
  assert.ok(checkProblem(F.problem(typed)));

  // the press of Send is the yes: no sharing switch, no site list; a private window sends but keeps nothing
  const press = async (msg, sender, stored = {}, status = 201) => {
    const store = { ...stored }, fetched = [];
    const storage = { get: async (d) => ({ ...d, ...store }), set: async (v) => Object.assign(store, v) };
    const sent = await F.sendByHand(msg, sender, { storage, fetch: async (url, init) => { fetched.push(JSON.parse(init.body)); return { status }; }, version: "0.1.0" });
    return { sent, fetched, store };
  };
  const report = { type: "nitpicky-report", sentence: "I saw there dog.", original: "there", suggestion: "their", should: "there", model: "standard", unknown: "ignored" };
  let h = await press(report, tab(), { paused: ["example.com"] });
  assert.deepStrictEqual([h.sent, h.fetched], [true, [{ sentence: "I saw there dog.", original: "there", suggestion: "their", outcome: "reported", edited: "there", model: "standard", source: "extension", version: "0.1.0" }]]);
  assert.strictEqual(h.store.sentReports.length, 1, "it shows under What's been sent");
  h = await press(report, tab({ incognito: true }));
  assert.deepStrictEqual([h.sent, h.fetched.length, h.store.sentReports], [true, 1, undefined]);
  h = await press({ type: "nitpicky-problem", problem: "Broken.", model: "light" }, {});
  assert.deepStrictEqual([h.sent, h.fetched, h.store.sentReports], [true, [{ problem: "Broken.", model: "light", source: "extension", version: "0.1.0" }], undefined]);
  h = await press(report, tab(), {}, 429);
  assert.deepStrictEqual([h.sent, h.store.sentReports], [false, undefined], "refused: said, not listed");
  h = await press({ type: "nitpicky-problem", problem: "" }, {});
  assert.deepStrictEqual([h.sent, h.fetched.length], [false, 0]);
  console.log("PASS feedback");
})().catch((e) => { console.error(e); process.exit(1); });
