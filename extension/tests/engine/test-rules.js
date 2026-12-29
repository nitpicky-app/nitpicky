// "Customize rules" in the browser engine.
//
//   node extension/tests/engine/test-rules.js
//     No models. rules.js against rules.json (the same ids in the same order, the same defaults, the desktop-only ids), effective / normalize /
//     rulesHash / on (unknown ids and non-booleans ignored, no overrides = hash ""), and every browser rule has a switch the engine reads.
//
//   uv run --no-sync python -m nitpicky_model.test_rules_js [id,id,...]
//     The engine: every browser rule's example (rules.json: text, on, off, and the keys isolate / fed / tier / browser the file's examples carry)
//     run through the extension's own check (NitpickyLLM.check -> NitpickyGrammar.correct per sentence -> the text stage, in headless Chrome with
//     data/onnx/se2-heads, the folder the browser tier is held to), once with the rule on and once off, and the text after the suggestions
//     must equal example.on / example.off. nitpicky_model/test_rules.py holds the Python reference to the same file, so JS equal to the
//     file is JS equal to Python.
//
// The page calls `await runRuleExamples({ only, thorough })` (loaded after the engine scripts, with rules.json beside it).
const IS_NODE = typeof process !== "undefined" && !!process.versions?.node && typeof require === "function";
const PUBLIC = IS_NODE && require("path").join(__dirname, "..", "..", "public");

// ------------------------------------------------------------------------------------------------------------- the page: the examples
if (!IS_NODE) {
  // fed: a main-model proposal for a one-sentence text, in place of the tagger's own answer (the file's examples for the voice filters the
  // shipped models almost never trigger). The real tagger still reads the sentence first (the heads and the spelling layer need its passes).
  const fed = { text: null };
  let installed = false;
  const installFed = () => {
    if (installed) return;
    installed = true;
    const create = globalThis.NitpickyTaggerEngine.create;
    globalThis.NitpickyTaggerEngine.create = (options) => {
      const engine = create(options);
      if (options.maxLength === 128) return engine;  // the easy model
      const real = engine.correct;
      engine.correct = async (texts, settings) => {
        const out = await real.call(engine, texts, settings);
        return fed.text === null ? out : texts.map((t) => [{ start: 0, end: t.length, replacement: fed.text }]);
      };
      return engine;
    };
  };

  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const applyEdits = (text, edits) => {
    let out = "", at = 0;
    for (const e of [...edits].sort((a, b) => a.start - b.start)) { out += text.slice(at, e.start) + e.replacement; at = e.end; }
    return out + text.slice(at);
  };

  // The text after the extension's check on it, under the writer's overrides R: the suggestions all applied, except the thorough mode's held ones
  // (offered, never applied by themselves).
  async function finalText(text, R, { fedText, thorough }) {
    const L = globalThis.NitpickyLLM, G = globalThis.NitpickyGrammar;
    let failure = null;
    L.reset();
    L.thorough = !!thorough;
    fed.text = fedText ?? null;
    L.complete = (sentence, doc, caps, whole, extra) => G.correct(sentence, { thorough: !!thorough, doc, caps, text: whole, rules: extra.rules, afterStop: extra.afterStop })
      .catch((error) => { failure = error; throw error; });
    // Thorough's example is one merge stage (rules_examples.thorough: no text stage), the others go on to the masked-LM check, CAP1 and the text rules
    L.textStage = thorough ? async (_, merged) => merged : async (original, merged, _tier, rules) => {
      const trace = new L.Trace(merged);  // which rule made each change: the owners the stage's answer carries (as offscreen.js sends them)
      return { merged: await G.textStage(original, merged, { rules, trace }), owners: trace.owners() };
    };
    let found = L.check(text, undefined, { rules: R });
    for (let i = 0; i < 4800; i++) {  // 2 minutes
      if (L.status() !== "checking") break;
      await sleep(25);
      found = L.check(text, undefined, { rules: R });
    }
    if (failure || L.status() === "offline") throw new Error(`the check failed: ${failure?.stack || failure || "offline"}`);
    found = L.check(text, undefined, { rules: R });
    if (L.status() === "checking") throw new Error("the check did not finish");
    finalText.found = found;  // the suggestions themselves: their `rule` ids are compared with rule-ids.json
    return applyEdits(text, found.filter((e) => !String(e.reason).startsWith("This may be on purpose")));
  }

  globalThis.runRuleExamples = async ({ only = null, thorough = false, log = () => {} } = {}) => {
    installFed();
    const rules = await (await fetch("rules.json")).json();
    const out = [];
    for (const rule of rules.filter((r) => r.apps.includes("browser") && (!only || only.includes(r.id)))) {
      const base = { ...rule.example }, mine = { ...base, ...(base.browser || {}) };
      delete mine.browser;
      if ((mine.tier === "thorough") !== thorough) continue;  // Thorough's one rule runs on its own page (the large model needs about 3 GB)
      const alone = Object.fromEntries((mine.isolate || []).map((id) => [id, false]));  // layers that would fix the same slip, off in both runs
      const row = { id: rule.id, ok: true };
      for (const side of ["on", "off"]) {
        let got;
        try { got = await finalText(mine.text, { ...alone, [rule.id]: side === "on" }, { fedText: mine.fed, thorough }); } catch (error) { got = `ERROR ${error?.message || error}`; }
        row[side] = got;
        if (side === "on") row.rules = [...new Set((finalText.found || []).map((e) => e.rule))].sort();  // the rule ids of the on-run's suggestions
        row[`want_${side}`] = mine[side];
        row.ok &&= got === mine[side];
      }
      log(`${row.ok ? "ok  " : "FAIL"} ${rule.id}`);
      out.push(row);
    }
    return out;
  };
}

// ------------------------------------------------------------------------------------------------------------- node: the API and the file
if (IS_NODE) {
  const assert = require("assert");
  const fs = require("fs");
  const path = require("path");
  require("../../public/rules.js");
  const R = globalThis.NitpickyRules;
  const file = JSON.parse(fs.readFileSync(path.join(PUBLIC, "rules.json"), "utf8"));

  // the table in rules.js is a copy of the file's ids, order and defaults: a rule added to one and not the other fails here
  assert.deepStrictEqual(R.RULE_IDS, file.map((r) => r.id), "rules.js RULE_IDS must equal rules.json's ids, in its order");
  assert.deepStrictEqual(R.DEFAULTS, Object.fromEntries(file.map((r) => [r.id, r.default])), "rules.js defaults must equal rules.json's");
  assert.deepStrictEqual([...R.DESKTOP_ONLY].sort(), file.filter((r) => !r.apps.includes("browser")).map((r) => r.id).sort(), "the desktop-only ids");
  console.log("ok ids, order, defaults and desktop-only ids equal rules.json");
  // the card's Tip line: cardTipFor gives the file's `cardTip` for the rules that have one, and nothing for the
  // others and for what is no rule. The `tip` (written for the Customize rules list) is never the card's, not even where a rule has no cardTip.
  assert.deepStrictEqual(R.CARD_TIPS, Object.fromEntries(file.filter((r) => r.cardTip).map((r) => [r.id, r.cardTip])), "rules.js card tips must equal rules.json's");
  for (const r of file) assert.strictEqual(R.cardTipFor(r.id), r.cardTip || "", r.id);
  for (const id of ["no-such-rule", "", undefined, null, "constructor", "__proto__", "toString"]) assert.strictEqual(R.cardTipFor(id), "", String(id));
  assert.ok(file.some((r) => r.tip && r.cardTip && r.tip !== r.cardTip), "a rule's card tip is its own text");
  assert.strictEqual(R.TIPS, undefined, "no table of the settings tips on the card side");
  console.log("ok cardTipFor: the file's card tips, none for a rule without one or an unknown id");

  // effective / normalize / on / rulesHash
  const ids = R.RULE_IDS, first = ids[0];
  assert.deepStrictEqual(R.effective({}), R.DEFAULTS);
  assert.deepStrictEqual(R.normalize({}), {});
  assert.strictEqual(R.rulesHash({}), "", "no overrides: the hash is empty, so the cache keys are today's");
  assert.strictEqual(R.rulesHash(undefined), "");
  const flipped = { [first]: !R.DEFAULTS[first], "no-such-rule": true, [ids[1]]: "yes", [ids[2]]: null, [ids[3]]: R.DEFAULTS[ids[3]] };
  assert.deepStrictEqual(R.normalize(flipped), { [first]: !R.DEFAULTS[first] }, "unknown ids, non-booleans and a value equal to the default are dropped");
  assert.strictEqual(R.effective(flipped)[first], !R.DEFAULTS[first]);
  assert.ok(!("no-such-rule" in R.effective(flipped)));
  assert.strictEqual(R.on(flipped, first), !R.DEFAULTS[first]);
  assert.strictEqual(R.on(undefined, "capitals"), false, "capitals is the rule that is off as shipped");
  assert.strictEqual(R.on(undefined, "spelling-dialect"), true, "spelling-dialect is on as shipped");
  assert.strictEqual(R.on({ capitals: true }, "capitals"), true);
  assert.strictEqual(R.on(null, "cap1"), true);
  const h = R.rulesHash(flipped);
  assert.match(h, /^[0-9a-f]{8}$/);
  assert.strictEqual(R.rulesHash(R.effective(flipped)), h, "the hash of the effective map is the hash of the overrides");
  assert.strictEqual(R.rulesHash({ [ids[5]]: !R.DEFAULTS[ids[5]], [first]: !R.DEFAULTS[first] }), R.rulesHash({ [first]: !R.DEFAULTS[first], [ids[5]]: !R.DEFAULTS[ids[5]] }), "order of keys doesn't matter");
  assert.notStrictEqual(R.rulesHash({ [ids[5]]: !R.DEFAULTS[ids[5]] }), h, "other rules, other hash");
  assert.notStrictEqual(R.rulesHash({ [first]: !R.DEFAULTS[first] }), R.rulesHash({ [first]: !R.DEFAULTS[first], [ids[5]]: !R.DEFAULTS[ids[5]] }));
  console.log("ok effective, normalize, on, rulesHash");

  // every browser rule has a switch the engine reads (the id as a string in an engine file, or its underscore name for rules-new.js's table)
  const engineFiles = ["grammar-engine.js", "spell.js", "text-stage.js", "mlm.js", "rules-new.js", "llm-engine.js", "runons.js", "heads.js"];
  const sources = engineFiles.map((f) => fs.readFileSync(path.join(PUBLIC, f), "utf8")).join("\n");
  for (const r of file.filter((x) => x.apps.includes("browser"))) {
    const names = [`"${r.id}"`, `"${r.id.replaceAll("-", "_")}"`];
    assert.ok(names.some((n) => sources.includes(n)), `no engine file reads the rule ${r.id}`);
  }
  // desktop-only: missing-words (no insert pass or MC8 here) is read nowhere; web-words is read where spLeave keeps the word list's "common" part,
  // which only the desktop's spelling.json set (tier "desk", the parity pages) has: the browser's set lacks it, so in the browser it does nothing
  assert.ok(!sources.includes('"missing-words"'), "missing-words is desktop-only, yet an engine file reads it");
  console.log("ok every browser rule is read by an engine file; missing-words is not");

  // the cache key: an answer made under other rules is never served (llm-engine.js keyOf, request)
  require("../../public/ai-tells.js");
  require("../../public/rules-new.js");
  require("../../public/llm-engine.js");
  const L = globalThis.NitpickyLLM;
  const asked = [];
  L.complete = async (sentence, doc, caps, text, extra) => { asked.push({ sentence, rules: { ...extra.rules }, afterStop: extra.afterStop }); return sentence.toLowerCase().includes("teh") ? sentence.replace("teh", "the") : sentence; };
  L.textStage = null;
  const settle = async (text, rules) => {
    let r = L.check(text, undefined, { rules });
    for (let i = 0; i < 100 && L.status() === "checking"; i++) { await new Promise((ok) => setTimeout(ok, 5)); r = L.check(text, undefined, { rules }); }
    return L.check(text, undefined, { rules });
  };
  (async () => {
    L.reset();
    await settle("Fix teh thing.", {});
    assert.strictEqual(asked.length, 1);
    await settle("Fix teh thing.", {});
    assert.strictEqual(asked.length, 1, "the same rules: the cached answer is served");
    await settle("Fix teh thing.", { cap1: false });
    assert.strictEqual(asked.length, 2, "other rules: asked again");
    assert.deepStrictEqual(asked[1].rules, { cap1: false }, "the overrides go out with the ask");
    assert.deepStrictEqual(asked[0].rules, {}, "no overrides: nothing goes out");
    await settle("Fix teh thing.", { cap1: false, "no-such-rule": false });
    assert.strictEqual(asked.length, 2, "an unknown id changes nothing");
    await settle("Fix teh thing.", {});
    assert.strictEqual(asked.length, 2, "back to the defaults: the first answer is still there");
    // a rules tag and the sentence are kept apart (as check.rs does), so a tag cannot run into a sentence that starts like one
    const tag = globalThis.NitpickyRules.rulesHash({ cap1: false });
    assert.ok(tag, "a changed rule makes a tag");
    assert.strictEqual(L.keyOf("Fix teh thing.", { cap1: false }, false), `${tag}Fix teh thing.`, "tag, separator, sentence");
    assert.strictEqual(L.keyOf("Fix teh thing.", {}, false), "Fix teh thing.", "no changed rule: the key is the sentence");
    // the rule "capitals" reads whether the sentence follows a stop: a second sentence is asked with it, and only then
    await settle("I went. Fix teh thing.", { capitals: true });
    assert.ok(asked.some((a) => a.sentence === "Fix teh thing." && a.afterStop === true), "afterStop goes out for the sentence after a stop");
    // the voice filters read the writer's rules
    assert.strictEqual(L.suggestions("I wanna go home now please.", "I want to go home now please.").length, 0, "formal-tone on: a casual word isn't formalized");
    assert.strictEqual(L.suggestions("I wanna go home now please.", "I want to go home now please.", { "formal-tone": false }).length, 1, "formal-tone off: it is");
    console.log("ok cache keys, the asks carry the rules, voice filters read the rules");
    console.log("ALL CHECKS PASSED (the engine examples: python -m nitpicky_model.test_rules_js)");
  })().catch((error) => { console.error(error); process.exit(1); });
}
