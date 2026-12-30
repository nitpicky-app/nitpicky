// The rewriter's decoding, ported from nitpicky_eval/rv.py: A-mid's prompt, the banlist client, best of 4 by MBR, Rewrite more.
// node extension/tests/engine/test-rewrite-decode.js   (a fake llama-server; nothing is started, no port is bound)
const assert = require("assert");
for (const f of ["ai-tells.js", "rules.js", "rules-new.js", "llm-engine.js", "model-catalog.js", "writing-tools.js"]) require(`../../public/${f}`);
const T = globalThis.NitpickyTools;

const SRC = "The meeting starts in the evening, so we can drive there after work and still be on time.";
const GOOD = "The meeting begins in the evening, which means we can drive over after work and still arrive on time.";
const small2 = "She keeps the old letters in a box under the bed and reads them every winter.";
const GOOD2 = "The old letters are in a box under her bed, and she reads them every winter.";
const TELL = "Notably, the meeting begins in the evening, so we can drive over after work and still be on time.";

// A fake llama-server. Tokens are words with their leading space (as a real vocabulary has them) or one other character each.
// `model(promptText, prefixText, banned, body)` answers the whole continuation after `prefixText`; `banned` holds the pieces
// logit_bias forbids at the first generated position.
function fake(model, { noTokenize = false, failOn = () => false } = {}) {
  const vocab = [], ids = new Map();
  const id = (piece) => { if (!ids.has(piece)) { ids.set(piece, vocab.length); vocab.push(piece); } return ids.get(piece); };
  const pieces = (text) => text.match(/ ?[A-Za-z']+|[^A-Za-z']/g) || [];
  const calls = [];
  const post = async (route, body) => {
    calls.push([route, body]);
    if (failOn(route, body)) throw new Error("boom");
    if (route === "/tokenize") { if (noTokenize) throw new Error("404"); return { tokens: pieces(body.content).map(id) }; }
    if (route === "/apply-template") return { prompt: `<user>${body.messages[0].content}</user>\nRewritten:` };
    if (route === "/detokenize") return { content: body.tokens.map((t) => vocab[t]).join("") };
    assert.strictEqual(route, "/completion");
    const given = Array.isArray(body.prompt) ? body.prompt.map((t) => vocab[t]).join("") : body.prompt;
    const text = given.slice(given.lastIndexOf("\nRewritten:") + "\nRewritten:".length);
    const promptText = given.slice(0, given.length - text.length);
    const banned = new Set((body.logit_bias || []).filter(([, on]) => on === false).map(([t]) => vocab[t]));
    const full = model(promptText, text, banned, body);
    const piecesOut = pieces(full);
    const cut = body.n_predict ? piecesOut.slice(0, body.n_predict) : piecesOut;
    const reply = { content: cut.join("") };
    if (body.return_tokens) reply.tokens = cut.map(id);
    return reply;
  };
  return { post, calls };
}
const completions = (f) => f.calls.filter(([r]) => r === "/completion");

(async () => {
  // The prompt: the "Change:" line, byte for byte as training/run_state.py (parity: test_rewrite_parity).
  assert.strictEqual(T.REWRITE_PROMPT("x"), "Rewrite this text so it reads more clearly, in the writer's own voice: x\nRewritten:");
  assert.strictEqual(T.REWRITE_PROMPT("x", "mid"), "Change: mid\nRewrite this text so it reads more clearly, in the writer's own voice: x\nRewritten:");
  assert.deepStrictEqual(T.rewriteRequest("x", false, "mid").prompt, T.REWRITE_PROMPT("x", "mid"));
  assert.deepStrictEqual([T.rewriterTraits("nitpicky-rewriter-2b.Q8_0"), T.rewriterTraits("nitpicky-rewriter-1.7b.Q8_0"), T.rewriterTraits("nitpicky-rewriter-4b.Q4_K_M.gguf"), T.rewriterTraits("nitpicky-rewriter-4b-rs4d.Q8_0.gguf")],
    [{ amount: "mid", canForce: true }, { amount: "", canForce: false }, { amount: "", canForce: false }, { amount: "mid", canForce: true }]);

  // A person's own model (decode.rs's tests): asked in its own chat format, thinking off, with the model's start mark; without a format, the plain prompt.
  assert.deepStrictEqual(T.rewriterTraits("nitpicky-rewriter-own"), { amount: "own", canForce: false });
  const own = fake((prompt) => { assert.ok(prompt.startsWith("<user>Rewrite this text"), prompt); return ` ${GOOD}`; });
  assert.deepStrictEqual(await T.askBanned(own.post, SRC, { amount: "own" }), { out: GOOD, backtracks: 0 });
  assert.deepStrictEqual(own.calls[0], ["/apply-template", { messages: [{ role: "user", content: T.OWN_REWRITE + SRC }], chat_template_kwargs: { enable_thinking: false } }]);
  assert.ok(own.calls.filter(([r]) => r === "/tokenize").every(([, b]) => b.add_special === true));
  const ownRun = await T.rewriteWithModel(SRC, () => false, null, { post: async (route, body) => (route === "info" ? { model: "nitpicky-rewriter-own" } : own.post(route, body)) });
  assert.deepStrictEqual([ownRun.text, ownRun.canForce], [GOOD, false], "Rewrite more is only for ours");
  const noFormat = fake((prompt) => { assert.strictEqual(prompt, T.REWRITE_PROMPT(SRC)); return GOOD; }, { failOn: (route) => route === "/apply-template" });
  assert.strictEqual((await T.askBanned(noFormat.post, SRC, { amount: "own" })).out, GOOD);
  for (const [answer, want] of [["Sure! Here is the corrected sentence:", ""], ["Here's the rewrite: He goes to school.", "He goes to school."],
    ["Certainly, here is a clearer version: He goes to school.", "He goes to school."], ['"He goes to school."', "He goes to school."], ["\u201cHe goes to school.\u201d", "He goes to school."],
    ["<think>He needs goes.", ""], ["**He goes to school.**", "He goes to school."], ["He goes to school.", "He goes to school."], ["Sure, he goes to school.", "Sure, he goes to school."]])
    assert.strictEqual(T.ownAnswer("He go to school.", answer), want, answer);
  assert.strictEqual(T.ownAnswer('"He go to school."', '"He goes to school."'), '"He goes to school."');
  assert.strictEqual(T.ownAnswer("Here is the plan: we leaves.", "Here is the plan: we leave."), "Here is the plan: we leave.");

  assert.strictEqual(T.DEFAULT_MODE, "best4", "best of 4 is the default decoding; Fast rewrites (retry) is the opt-out");
  // How far a rewrite is. No time is named until this run has shown its own pace (a guess is a false estimate): words must have
  // come for 5 s and be a tenth of the text (a twentieth said 391 s with 186 left on a busy processor, a tenth 238 with 180). A run that stalls has longer left, never "almost done". Nothing written yet: no percentage.
  const far = (run, at) => { const p = T.rewriteProgress({ began: 0, share: 0, ...run }, at * 1000); return [p.percent, p.left]; };
  const words = { first: { share: 0.02, at: 20000 } };  // a slow start (the model was loading) isn't counted
  assert.deepStrictEqual([far({}, 10), far({ ...words, share: 0.02 }, 20), far({ ...words, share: 0.2 }, 23), far({ ...words, share: 0.22 }, 30), far({ ...words, share: 0.22 }, 60), far({ ...words, share: 0.97 }, 70), far({ ...words, share: 0.08 }, 40), far({ ...words, share: 0.13 }, 40)],
    [[null, ""], [2, ""], [20, ""], [22, "about 40 s left"], [22, "about 3 min left"], [97, "almost done"], [8, ""], [13, "about 3 min left"]], "a rewrite's progress");
  assert.deepStrictEqual([far({ share: 0.5 }, 60), far({ share: 0 }, 600)], [[50, "about 60 s left"], [null, ""]], "Rewrite more only knows its parts");
  const line = (run, more, at = 30) => T.rewriteLine({ began: 0, share: 0, part: 1, parts: 1, ...run }, more, at * 1000);
  assert.deepStrictEqual([line({}), line({ parts: 3 }), line({ ...words, share: 0.22, part: 2, parts: 3 }), line({ parts: 3 }, true), line({}, true), line({ starting: true }), line({ starting: true, ...words, share: 0.02 })],
    ["Rewriting…", "Rewriting part 1 of 3…", "Rewriting part 2 of 3… About 40 s left.", "Looking for a different version, part 1 of 3…", "Looking for a different version…", "Starting the rewriter…", "Rewriting…"]);

  // The demo options (?fast, ?citations ...) are read from the address only on the extension's own demo page, never from a host page.
  const loc = (protocol, pathname, search) => ({ protocol, pathname, search });
  assert.strictEqual(T.demoQuery("?site", loc("https://example.com:", "/demo.html", "?fast"), false), "?site", "a page that sets NITPICKY_DEMO wins");
  assert.strictEqual(T.demoQuery(undefined, loc("https://example.com:", "/article", "?fast"), true), "", "a host page's ?fast is not ours");
  assert.strictEqual(T.demoQuery(undefined, loc("https://example.com:", "/demo.html", "?fast"), true), "", "a host page called demo.html is not ours either");
  assert.strictEqual(T.demoQuery(undefined, loc("chrome-extension:", "/demo.html", "?fast"), true), "?fast", "the extension's own demo page");
  assert.strictEqual(T.demoQuery(undefined, loc("http:", "/demo.html", "?test&fast"), false), "?test&fast", "the demo page served for the page tests (no extension)");

  // chrF and the MBR choice
  assert.strictEqual(T.chrf("the cat sat", "the cat sat"), 1);
  assert.strictEqual(T.chrf("abc", "xyz"), 0);
  assert.ok(T.chrf("the cat sat down", "the cat sat") > 0 && T.chrf("the cat sat down", "the cat sat") < 1);
  const near = "He walked to the shop and bought some bread.", near2 = "He walked to the shop and bought bread.", odd = "A man purchased loaves at a store.";
  assert.strictEqual(T.mbrPick("He went to the shop and got some bread.", [odd, near, near2], [true, true, true]), near);
  assert.strictEqual(T.mbrPick("src", [odd, near, near2], [true, false, false]), odd, "one passing candidate is shown");
  assert.strictEqual(T.mbrPick("src", [odd, near, near2], [false, false, false]), odd, "none passing: the greedy one");

  // A try that keeps the certainty words, names and numbers wins before the one most like the others
  const SRC2 = "Ana thinks it might rain on ten of the days.", sure2 = "Ana thinks it will rain on ten of the days.", sure3 = "Ana thinks it will rain for ten of the days.", kept2 = "Ana believes it might rain on 10 of those days.";
  assert.deepStrictEqual(T.slipFlags(SRC2, sure2), ["certainty"]);
  assert.deepStrictEqual(T.slipFlags(SRC2, kept2), [], "ten and 10 are the same number");
  assert.strictEqual(T.mbrPick(SRC2, [sure2, sure3, kept2], [true, true, true]), kept2);
  assert.strictEqual(T.mbrPick(SRC2, [sure2, sure3, kept2], [true, true, false]), T.mbrPick(SRC2, [sure2, sure3], [true, true]), "all flagged: as before");

  // The marked words: the parts joined are exactly the rewrite, and the changed ones are what differs from the original
  const parts = T.rewriteMarks(SRC, GOOD);
  assert.strictEqual(parts.map((p) => p.text).join(""), GOOD);
  assert.ok(parts.some((p) => p.changed) && parts.some((p) => !p.changed));
  assert.deepStrictEqual(T.rewriteMarks(SRC, SRC), [{ text: SRC, changed: false }]);
  // words the rewrite dropped are marked too, so the writer can see what went (the parts joined are still the rewrite)
  const gone = T.rewriteMarks("We went to the big old house and we liked it only a little.", "We went to the house and we liked it.");
  assert.strictEqual(gone.map((p) => p.text).join(""), "We went to the house and we liked it.");
  assert.deepStrictEqual(gone.filter((p) => p.removed).map((p) => p.removed.trim()), ["big old", "only a little"]);
  assert.strictEqual(T.rewriteMarks("Two  lines\nhere.", "Two lines\nhere now.").map((p) => p.text).join(""), "Two lines\nhere now.");
  // The banlist's first violation
  assert.strictEqual(T.firstViolation(SRC, GOOD), null);
  const v = T.firstViolation(SRC, TELL);
  assert.deepStrictEqual([v[0], TELL.slice(v[0], v[1])], [0, "Notably"]);
  const semi = "The meeting starts in the evening; we can drive there after work.";
  const w = T.firstViolation(SRC, semi);
  assert.strictEqual(semi.slice(w[0], w[1]).slice(-1), ";");

  // askBanned: a clean answer is one tokenize and one completion, and asks for tokens
  let f = fake(() => ` ${GOOD}`);
  let r = await T.askBanned(f.post, SRC, { amount: "mid" });
  assert.deepStrictEqual([r.out, r.backtracks, f.calls.map(([x]) => x)], [GOOD, 0, ["/tokenize", "/completion"]]);
  assert.strictEqual(f.calls[0][1].content, T.REWRITE_PROMPT(SRC, "mid"));
  assert.ok(completions(f)[0][1].return_tokens && completions(f)[0][1].temperature === 0 && completions(f)[0][1].top_k === 1 && completions(f)[0][1].stop[0] === "\n");
  // ...a tell word is backed up to its first token, banned at that one position, and the answer goes on freely
  const after = " the meeting begins in the evening, so we can drive over after work and still be on time.";
  f = fake((p, prefix, banned) => (prefix ? after : banned.has(" Notably") ? " So" : ` ${TELL}`));
  r = await T.askBanned(f.post, SRC, { amount: "mid" });
  assert.ok(!/notably/i.test(r.out) && r.backtracks === 1, r.out);
  const step = completions(f).find(([, b]) => b.n_predict === 1);
  assert.deepStrictEqual(step[1].logit_bias.length, 1);
  assert.strictEqual(step[1].logit_bias[0][1], false);
  // ...at most four backtracks, then what it has
  f = fake((p, prefix) => (prefix ? "" : ` Notably, ${GOOD}`)); // a server that ignores the ban: it stops after the limit
  r = await T.askBanned(f.post, SRC, { amount: "mid", maxBacktracks: 2 });
  assert.strictEqual(r.backtracks, 2);
  // ...a server without /tokenize still answers (no ban)
  f = fake(() => ` ${TELL}`, { noTokenize: true });
  r = await T.askBanned(f.post, SRC, { amount: "mid" });
  assert.deepStrictEqual([r.out, r.backtracks, typeof completions(f)[0][1].prompt], [TELL, 0, "string"]);
  // ...and a sampler goes into every request
  f = fake(() => ` ${GOOD}`);
  await T.askBanned(f.post, SRC, { amount: "high", sample: { temperature: 0.9, top_p: 0.95, top_k: 40, seed: 17 } });
  assert.deepStrictEqual([completions(f)[0][1].temperature, completions(f)[0][1].seed, completions(f)[0][1].top_k], [0.9, 17, 40]);

  // The whole rewrite, one retry: the greedy try, and a sample (seed 14) only when it fails
  const seeds = (fk) => completions(fk).map(([, b]) => b.seed ?? null);
  f = fake(() => ` ${GOOD}`);
  let done = await T.rewriteWithModel(SRC, () => false, null, { mode: "retry", amount: "mid", post: f.post });
  assert.deepStrictEqual([done.text, done.tries, seeds(f)], [GOOD, 1, [null]]);
  assert.ok(f.calls[0][1].content.startsWith("Change: mid\n"));
  f = fake((p, prefix, banned, body) => (body.temperature === 0 ? ` ${SRC}` : ` ${GOOD}`));
  done = await T.rewriteWithModel(SRC, () => false, null, { mode: "retry", amount: "mid", post: f.post });
  assert.deepStrictEqual([done.text, done.tries, seeds(f)], [GOOD, 2, [null, 14]]);
  f = fake((p, prefix, banned, body) => (body.temperature === 0 ? ` ${GOOD}` : ` ${SRC}`));  // a retry that fails is not kept
  done = await T.rewriteWithModel(SRC, () => false, null, { mode: "retry", amount: "", post: f.post });
  assert.ok(!f.calls[0][1].content.startsWith("Change:"), "a model without the Change line gets the plain prompt");

  // Best of 4: the greedy try and seeds 14, 15, 16, all four at once; the one most like the others among those that pass
  const A = "The meeting begins in the evening, so we can drive over after work and still be on time.";
  const B = "The meeting begins in the evening, so we can drive there after work and still arrive on time.";
  const C = "Tonight's meeting is in the evening and a drive after work will get us there on time.";
  const by = { 14: A, 15: B, 16: C };
  f = fake((p, prefix, banned, body) => ` ${body.temperature === 0 ? SRC : by[body.seed]}`);  // the greedy try copies: it fails the gate
  done = await T.rewriteWithModel(SRC, () => false, null, { mode: "best4", amount: "mid", post: f.post });
  assert.deepStrictEqual([seeds(f).sort(), done.tries], [[14, 15, 16, null], 4]);
  assert.ok([A, B].includes(done.text), done.text);
  // no candidate passes: the greedy try is shown, with its problems
  f = fake(() => ` ${SRC}`);
  done = await T.rewriteWithModel(SRC, () => false, null, { mode: "best4", amount: "mid", post: f.post });
  assert.strictEqual(done.text, SRC);
  assert.ok(done.problems[0].includes("Barely changed."));
  // one of the four failing: the others decide
  f = fake((p, prefix, banned, body) => ` ${GOOD}`, { failOn: (route, body) => route === "/completion" && body.seed === 15 });
  done = await T.rewriteWithModel(SRC, () => false, null, { mode: "best4", amount: "mid", post: f.post });
  assert.strictEqual(done.text, GOOD);
  // all four failing: the rewriter didn't answer
  f = fake(() => ` ${GOOD}`, { failOn: (route) => route === "/completion" });
  await assert.rejects(T.rewriteWithModel(SRC, () => false, null, { mode: "best4", amount: "mid", post: f.post }), /boom/);
  // the grammar check counts too: a candidate that adds a mistake is not chosen
  f = fake((p, prefix, banned, body) => ` ${body.seed === 14 ? A : body.seed === 15 ? A.replace("we can", "we can drives") : body.temperature === 0 ? SRC : B}`);
  const errors = async (t) => (t.includes("can drives") ? 1 : 0);
  done = await T.rewriteWithModel(SRC, () => false, errors, { mode: "best4", amount: "mid", post: f.post });
  assert.ok(!done.text.includes("drives"), done.text);
  // a closed card: no request after it says stop
  f = fake(() => ` ${GOOD}`);
  await assert.rejects(T.rewriteWithModel(SRC, () => f.calls.length >= 1, null, { mode: "best4", amount: "mid", post: f.post }), (e) => e.cancelled === true);
  assert.strictEqual(f.calls.length, 1, "nothing starts after stop: the one request that was already on its way");

  // the model lookup goes through the same post and the same stop check
  f = fake(() => ` ${GOOD}`);
  const plain = f.post;
  f.post = async (route, body) => (route === "info" ? { model: "nitpicky-rewriter-2b.Q8_0" } : plain(route, body));
  await T.rewriteWithModel(SRC, () => false, null, { mode: "retry", post: f.post });
  assert.ok(f.calls[0][1].content.startsWith("Change: mid\n"), "the Change line comes from the model id asked through post");
  f = fake(() => ` ${GOOD}`);
  await assert.rejects(T.rewriteWithModel(SRC, () => true, null, { post: f.post }), (e) => e.cancelled === true);
  assert.strictEqual(f.calls.length, 0, "a closed card doesn't even ask which model is loaded");

  // Each part is told with the whole text as it stands then (finished parts rewritten, the rest the writer's own), in a finished rewrite's shape,
  // so the card can show it live and "Keep finished parts" can use it as it is.
  const told = [], two = ` ${SRC}\n\n${small2} `;
  f = fake((p) => ` ${p.includes(small2) ? GOOD2 : GOOD}`);
  done = await T.rewriteWithModel(two, () => false, null, { mode: "retry", amount: "mid", post: f.post, onPart: (at) => told.push(at) });
  assert.deepStrictEqual(told.map((t) => [t.part, t.parts, t.soFar.text, t.rest]), [[1, 2, two, two.slice(1)], [2, 2, ` ${GOOD}\n\n${small2} `, `${small2} `]]);
  assert.deepStrictEqual([told[1].soFar.chunks, told[1].soFar.problems, told[1].soFar.canForce], [[GOOD, small2], [[], []], true]);
  assert.deepStrictEqual([done.text, Object.keys(told[1].soFar).sort()], [` ${GOOD}\n\n${GOOD2} `, Object.keys(done).sort()]);
  // Within a part the share follows the words as they come, over its four tries, and only ever grows; a stopped run tells the server to stop too.
  const shares = [], go = [];
  let off = false;
  const spoken = (route, body, wrote) => { if (route === "/completion") for (let i = 0; i < 4; i++) go.push(wrote(SRC.length / 4)); return f.post(route, body); };
  await T.rewriteWithModel(two, () => false, null, { mode: "best4", amount: "mid", post: spoken, onShare: (s) => shares.push(s) });
  assert.ok(shares.length > 10 && shares.every((s, i) => s > (shares[i - 1] ?? 0) && s < 1) && shares[0] < 0.05 && shares.at(-1) > 0.9, JSON.stringify(shares));
  assert.ok(go.every((g) => g === true));
  shares.length = go.length = 0;
  await T.rewriteWithModel(SRC, () => off, null, { mode: "retry", amount: "mid", post: (...a) => { off = a[0] === "/completion"; return spoken(...a); } }).catch(() => {});
  assert.ok(go.length && go.every((g) => g === false), "stopped: the words are no longer wanted");
  await T.rewriteWithModel(SRC, () => false, null, { mode: "force", amount: "mid", post: spoken, onShare: (s) => shares.push(s) });
  assert.strictEqual(shares.length, 0, "Rewrite more tries an unknown number of times: no share within a part");

  // Rewrite more: Change: high, sampled with the banlist, seeds 14.., the first that passes and changes >= 15% of the words
  const small = "The meeting starts in the evening, so we can drive there after work and still be on time.";
  const slight = small.replace("starts", "begins");  // under 15%
  const big = "Tonight the meeting kicks off in the evening and a drive after work gets us there with time to spare.";
  const answers = { 14: slight, 15: SRC, 16: big, 17: GOOD };
  f = fake((p, prefix, banned, body) => ` ${answers[body.seed] ?? SRC}`);
  done = await T.rewriteWithModel(small, () => false, null, { mode: "force", amount: "mid", post: f.post });
  assert.deepStrictEqual([done.text, done.forced, seeds(f)], [big, 1, [14, 15, 16]]);
  assert.ok(f.calls[0][1].content.startsWith("Change: high\n"), f.calls[0][1].content);
  assert.deepStrictEqual([completions(f)[0][1].temperature, completions(f)[0][1].top_p, completions(f)[0][1].top_k], [0.9, 0.95, 40]);
  // none passes in six: nothing forced, the earlier rewrite stays
  f = fake(() => ` ${slight}`);
  done = await T.rewriteWithModel(small, () => false, null, { mode: "force", amount: "mid", post: f.post, fallback: [GOOD] });
  assert.deepStrictEqual([done.forced, done.text, seeds(f)], [0, GOOD, [14, 15, 16, 17, 18, 19]]);
  // a model with no Change line can't be forced
  await assert.rejects(T.rewriteWithModel(small, () => false, null, { mode: "force", amount: "", post: f.post }), /Change/);
  console.log("ALL CHECKS PASSED");
})().catch((e) => { console.error(e); process.exit(1); });
