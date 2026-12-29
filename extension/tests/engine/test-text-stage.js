// The whole-message text stage (CAP1 so far): nitpicky_model/test_cap1.py's cases, ported, the 3-sentence message, and check()'s
// cache. node extension/tests/engine/test-text-stage.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
for (const f of ["ai-tells.js", "rules.js", "rules-new.js", "llm-engine.js", "text-stage.js"]) require(`../../public/${f}`);
const stage = globalThis.NitpickyTextStage, llm = globalThis.NitpickyLLM;

// A tiny dictionary (spell.known) and chat list (spell.CHAT): the cases below only need these words
const words = new Set(("but also I wanted to tell you about the old garden lol i think so hey how are you check out and know " +
  "the model doesn't catch it nor does the next one see this one we met there pay here end then more went home was tired rained " +
  "she go goes teh the it again very").split(" "));
const lower = new Set([...words].map((w) => w.toLowerCase()));
const ctx = { known: (w) => words.has(w) || lower.has(w.toLowerCase()), chat: (w) => ["lol", "thx", "idk"].includes(w) };
const A = new Set(["i_start"]);
const cap = (s, parts) => stage.capStarts(s, s, parts, ctx);

for (const parts of [A]) {
  // A capital standalone "I" shows normal capitalization: the text's first word gets its capital.
  const s = "but also I wanted to tell you about the old garden.";
  assert.strictEqual(cap(s, parts), "But also I wanted to tell you about the old garden.");
  // All-lowercase chat, a lowercase "i", chat words, links, handles, code and words like iPhone stay.
  for (const t of ["lol i think so", "hey how are you", "check out www.site.com", "iPhone is what I use.", "lol I think so",
    "and i think I know", "www.site.com is where I post.", "@dave I can do it", "`npm` is what I run.",
    "readme.md says I should wait.", "http://x.co I said"]) assert.strictEqual(cap(t, parts), t, t);
  assert.strictEqual(stage.capStarts("but I think so", "but I think so", new Set(), ctx), "but I think so", "off: as recorded");
}
// CAP1 is the text's first word only: a lowercase word after the writer's . ! ? stays (easy_merge's "stops" is not ported)
s = "The model doesn't catch it. nor does it catch the next one.";
assert.strictEqual(cap(s, A), s);
assert.strictEqual(cap("the end. then more", A), "the end. then more");

// The evidence is the whole message. "i went home. I was tired. it rained." has a lone lowercase i, so nothing
// changes; "but we went home. ..." is capitalized because of the "I" in sentence 2 (a per-sentence engine saw none).
// The expected texts are what Python's cap_starts gives (fixtures/cap1.json, written by nitpicky_model/export_cap1_fixture.py)
const fixture = JSON.parse(require("fs").readFileSync(require("path").join(PUBLIC, "..", "..", "shared", "fixtures", "cap1.json"), "utf8"));
assert.ok(fixture.length >= 6);
for (const { original, merged, expected } of fixture) assert.strictEqual(stage.textStage(original, merged, ctx), expected, original);

(async () => {
  const settle = () => new Promise((r) => setTimeout(r, 30));
  // The text stage runs on the whole message once the sentence answers are in, and again when one sentence changes
  const calls = [];
  const tiers = [];
  llm.textStage = async (original, merged, tier) => { calls.push([original, merged]); tiers.push(tier); return stage.textStage(original, merged, ctx); };
  const fixes = { "She go home.": "She goes home.", "but she go home.": "but she goes home.", "buut we go home.": "but we go home." };
  llm.complete = async (sentence) => fixes[sentence] || sentence;
  let updates = 0;
  llm.onChange = () => { updates++; };
  const rows = (text, found) => found.map((e) => [text.slice(e.start, e.end), e.replacement]);
  // the field's loop: check, wait for the sentence answers, check (the stage starts), wait for it, check
  const run = async (text) => { llm.check(text); await settle(); llm.check(text); await settle(); return llm.check(text); };

  const t1 = "but we went home. I was tired. it rained.";
  assert.deepStrictEqual(llm.check(t1), [], "nothing is known yet");
  assert.strictEqual(llm.status(), "checking");
  await settle();
  assert.strictEqual(calls.length, 0, "the stage starts at the next check, not while sentences are still being asked");
  llm.check(t1);
  assert.strictEqual(llm.status(), "checking", "the stage is part of checking");
  await settle();
  assert.strictEqual(calls.length, 1, "once, after the last sentence answered");
  let found = llm.check(t1);
  assert.deepStrictEqual(rows(t1, found), [["but", "But"]]);
  assert.strictEqual(found[0].reason, "A sentence starts with a capital letter.");
  assert.strictEqual(found[0].type, "grammar");
  assert.strictEqual(llm.status(), null);
  assert.deepStrictEqual(calls[0], [t1, t1]);
  llm.check(t1);
  await settle();
  assert.strictEqual(calls.length, 1, "the same text: cached by the whole message");

  // sentence 2 changes: the stage runs again on the new text (not the stale answer), and its result follows the new text
  const t2 = "but we went home. I was very tired. it rained.";
  found = await run(t2);
  assert.strictEqual(calls.length, 2);
  assert.deepStrictEqual(calls[1], [t2, t2]);
  assert.deepStrictEqual(rows(t2, found), [["but", "But"]]);
  // ... and the evidence leaving sentence 2 removes the capital again
  const t3 = "but we went home. it was very tired. it rained.";
  found = await run(t3);
  assert.strictEqual(calls.length, 3);
  assert.deepStrictEqual(found, [], "no capital I left, so CAP1 has nothing to say");

  // the sentence stage's fix and the text stage's capital: separate places stay two suggestions, in text order
  const t4 = "but she go home. I was tired.";
  found = await run(t4);
  assert.deepStrictEqual(rows(t4, found), [["but", "But"], ["go", "goes"]]);
  // a fix on the very word the capital goes on is one suggestion: "buut" -> "but" -> "But"
  const t5 = "buut we go home. I was tired.";
  found = await run(t5);
  assert.deepStrictEqual(rows(t5, found), [["buut", "But"]], "one suggestion over the word, as the writer would accept it");
  assert.strictEqual(found[0].reason, "The spelling or form of this word looks off.", "the sentence stage's reason is kept");

  // the desktop's tier (llm.deskTier, set from its status) goes to the stage with the text, and is part of what the cache holds: the
  // layers differ per tier, so another tier asks again for the same text
  assert.strictEqual(tiers.at(-1), null, "no desktop: no tier");
  llm.deskTier = "thorough";
  const t6a = "but she go home. I was tired. it rained.";
  found = await run(t6a);
  assert.strictEqual(tiers.at(-1), "thorough");
  const n = calls.length;
  llm.check(t6a);
  await settle();
  assert.strictEqual(calls.length, n, "the same tier: cached");
  llm.deskTier = "std";
  llm.check(t6a);
  await settle();
  assert.strictEqual(calls.length, n + 1, "another tier: asked again");
  assert.strictEqual(tiers.at(-1), "std");
  llm.deskTier = null;

  // the reference list is never read (the sentence stage cuts at the "References" line), and the text stage doesn't edit it either:
  // it gets only what comes before the heading; the edits before it still come
  const stagedTexts = [];
  // a stage that would capitalize every line (as an MLM or MC8 edit could land anywhere in what it is given)
  llm.textStage = async (o, m, tier) => { stagedTexts.push(o); return m.replace(/^\p{Ll}/gmu, (c) => c.toUpperCase()); };
  const t7 = "but we went home. I was tired.\n\nReferences\nsmith wrote it. teh title.";
  found = await run(t7);
  assert.deepStrictEqual(rows(t7, found), [["but", "But"]], "the body's capital stays, none in the references");
  assert.ok(stagedTexts.length && stagedTexts.every((x) => x === "but we went home. I was tired.\n\n"), JSON.stringify(stagedTexts));
  assert.ok(found.every((e) => e.end <= t7.indexOf("References")), "no edit at or after the heading");
  llm.textStage = async (original, merged, tier) => { calls.push([original, merged]); tiers.push(tier); return stage.textStage(original, merged, ctx); };

  // a stage that fails leaves the sentence suggestions as they were, says so once, redraws once (the pill must not stay on
  // "Checking..."), is not asked again at once (no loop), and is asked again after a minute
  llm.reset();
  calls.length = 0;
  const warnings = [], warn = console.warn, realNow = Date.now;
  let clock = realNow();
  Date.now = () => clock;
  console.warn = (...a) => warnings.push(a.join(" "));
  let broken = true;
  llm.textStage = async (o, m) => { calls.push([o, m]); if (broken) throw new Error("no spelling model"); return stage.textStage(o, m, ctx); };
  const t6 = "but she go home. I was tired.";
  llm.check(t6);
  await settle();  // the sentences are answered
  const before = updates;
  found = llm.check(t6);  // the stage starts, and fails
  assert.strictEqual(llm.status(), "checking");
  await settle();
  assert.strictEqual(updates, before + 1, "the field is told once, so the pill redraws");
  assert.strictEqual(llm.status(), null, "no longer checking");
  found = llm.check(t6);
  assert.deepStrictEqual(rows(t6, found), [["go", "goes"]], "the sentence suggestions stand");
  await settle();
  assert.strictEqual(calls.length, 1, "a failed answer is remembered for a while: no loop");
  assert.strictEqual(updates, before + 1, "and nothing redraws again");
  assert.strictEqual(warnings.length, 1, "logged");
  assert.ok(warnings[0].includes("no spelling model"));
  clock += 61_000;
  found = llm.check(t6);  // still broken: asked again, the same message is not logged twice
  await settle();
  assert.deepStrictEqual(rows(t6, found), [["go", "goes"]]);
  assert.strictEqual(calls.length, 2, "asked again after the window");
  assert.strictEqual(warnings.length, 1, "once per distinct message");
  broken = false;  // a transient failure is over
  clock += 61_000;
  llm.check(t6);
  await settle();
  assert.strictEqual(calls.length, 3, "retried");
  found = llm.check(t6);
  assert.deepStrictEqual(rows(t6, found), [["but", "But"], ["go", "goes"]], "and the CAP1 edit is there");
  assert.strictEqual(calls.length, 3, "a good answer is kept");
  Date.now = realNow;
  console.warn = warn;

  // A long text: the stage reads a slice a call and says there is more. It is asked again until it is done, "checking" until then, each slice's
  // edits shown as they come; a failure part way keeps what was found; a writer who moved on stops the reading.
  {
    llm.reset();
    const long = "but she went home. it was teh day. we saw teh cat.", slices = ["But she went home. it was teh day. we saw teh cat.", "But she went home. it was the day. we saw teh cat.", "But she went home. it was the day. we saw the cat."];
    let n = 0, release = null;
    const wait = () => new Promise((r) => { release = r; });
    llm.textStage = async () => { const i = n++; await wait(); return { merged: slices[Math.min(i, 2)], more: i < 2 }; };
    llm.check(long); await settle(); llm.check(long); await settle();
    for (const want of [["But"], ["But", "the"], ["But", "the", "the"]]) {
      assert.strictEqual(llm.status(), "checking", "not done yet");
      release(); await settle();
      assert.deepStrictEqual(llm.check(long).map((e) => e.replacement), want);
    }
    assert.deepStrictEqual([llm.status(), n], [null, 3], "read to its end, then left alone");
    llm.reset(); n = 0;
    const quiet = console.warn; console.warn = () => {};
    llm.textStage = async () => { if (n++) throw new Error("the model went away part way"); return { merged: slices[0], more: true }; };
    llm.check(long); await settle(); llm.check(long); await settle();
    assert.deepStrictEqual([llm.check(long).map((e) => e.replacement), llm.status(), n], [["But"], null, 2], "what was found stands");
    console.warn = quiet;
    llm.reset(); n = 0;
    llm.textStage = async (o) => { if (o !== long) return o; n++; await wait(); return { merged: slices[0], more: true }; };
    llm.check(long); await settle(); llm.check(long); await settle();
    const first = release;
    llm.check("Another text now."); await settle(); llm.check("Another text now."); await settle();
    first(); await settle();
    assert.strictEqual(n, 1, "the writer moved on: the old text is not read further");
  }

  // While the stage reruns on a changed text, a stage edit whose text (from the message start up to its end) is unchanged
  // stays on screen, and one whose own words changed is gone: the capital must not blink off while the writer types further on
  llm.reset();
  const held = [];
  let hold = false;
  llm.textStage = async (o, m) => { if (hold) await new Promise((r) => held.push(r)); return stage.textStage(o, m, ctx); };
  const q1 = "but we went home. I was tired. it rained.";
  found = await run(q1);
  assert.deepStrictEqual(rows(q1, found), [["but", "But"]]);
  hold = true;
  const q2 = "but we went home. I was very tired. it rained.";
  assert.deepStrictEqual(rows(q2, llm.check(q2)), [["but", "But"]], "the sentence answers are on their way: the capital stays");
  await settle();
  assert.deepStrictEqual(rows(q2, llm.check(q2)), [["but", "But"]], "the stage starts: the capital stays");
  await settle();
  assert.strictEqual(llm.status(), "checking");
  assert.deepStrictEqual(rows(q2, llm.check(q2)), [["but", "But"]], "and while the stage runs");
  const q3 = "xyz we went home. I was very tired. it rained.";
  assert.deepStrictEqual(rows(q3, llm.check(q3)), [], "its own word changed: gone at once");
  await settle();
  assert.deepStrictEqual(rows(q3, llm.check(q3)), [], "and while the stage for the new text runs");
  hold = false;
  held.splice(0).forEach((r) => r());
  await settle();
  assert.deepStrictEqual(rows(q3, llm.check(q3)), [], "the stage answers: an unknown word gets no capital");
  assert.strictEqual(llm.status(), null);
  // an edit before it drops it too (the text up to its end changed), and it comes back with the new answer
  const q4 = "well but we went home. I was tired. it rained.";
  hold = true;
  const q5 = "but we went home. I was tired. it rained. ok";
  found = await run(q1);
  assert.deepStrictEqual(rows(q1, found), [["but", "But"]]);
  llm.check(q5);
  await settle();
  assert.deepStrictEqual(rows(q5, llm.check(q5)), [["but", "But"]], "an edit at the end: kept");
  llm.check(q4);
  await settle();
  assert.deepStrictEqual(rows(q4, llm.check(q4)), [], "an edit before it: dropped");
  hold = false;
  held.splice(0).forEach((r) => r());
  await settle();

  // a throw inside the stage's success handler (the stage's answer is no text) is a failed stage: staging goes down, the pill leaves
  // "Checking...", it is said once, and the sentence suggestions stand
  llm.reset();
  const warned = [], warn0 = console.warn;
  console.warn = (...a) => warned.push(a.join(" "));
  llm.textStage = async () => null;
  const t8 = "but she go home. I was tired.";
  llm.check(t8);
  await settle();
  llm.check(t8);
  assert.strictEqual(llm.status(), "checking");
  await settle();
  assert.strictEqual(llm.status(), null, "staging went back down");
  assert.deepStrictEqual(rows(t8, llm.check(t8)), [["go", "goes"]]);
  assert.strictEqual(warned.length, 1);
  console.warn = warn0;

  // an older text's stage that stops because a newer one started is no failure: nothing is logged, and the old text is asked again if the
  // writer comes back to it
  llm.reset();
  const warned2 = [], warn1 = console.warn;
  console.warn = (...a) => warned2.push(a.join(" "));
  const asked = [];
  llm.textStage = async (o, m) => { asked.push(m); if (asked.length === 1) { await new Promise((r) => setTimeout(r, 60)); throw Object.assign(new Error("a newer text started"), { stale: true }); } return m; };
  const u1 = "but she go home. I was tired.", u2 = "but she go home. I was very tired.";
  llm.check(u1);
  await settle();
  llm.check(u1);   // the stage for u1 starts and waits
  llm.check(u2);   // the writer types on
  await settle();
  llm.check(u2);   // the stage for u2 starts
  await new Promise((r) => setTimeout(r, 120));
  assert.strictEqual(asked.length, 2);
  assert.strictEqual(warned2.length, 0, "no warning for a superseded run");
  llm.check(u1);
  await settle();
  llm.check(u1);
  assert.strictEqual(asked.length, 3, "u1 is asked again: its stale answer was not kept");
  await settle();
  console.warn = warn1;

  llm.onChange = null;
  llm.reset();
  assert.ok(updates > 0);
  console.log("ALL CHECKS PASSED");
})().catch((error) => { console.error(error); process.exit(1); });
