// The browser's masked-LM check (mlm.js): the parts that need no model, ported from desktop/engine/src/mlm.rs's tests, the tokenizer's text
// offsets (bpe.js encodeText), and the text stage's rule that a failing MLM keeps CAP1. node extension/tests/engine/test-mlm.js
// The model's own answers are held to Python by nitpicky_model/test_mlm_parity.py --node.
const assert = require("assert");
for (const f of ["ai-tells.js", "rules.js", "rules-new.js", "llm-engine.js", "spell.js", "bpe.js", "text-stage.js", "mlm.js"]) require(`../../public/${f}`);
const M = globalThis.NitpickyMlm, spell = globalThis.NitpickySpell, K = M.BROWSER;
const data = M.dataFrom({ skip: ["lol", "idk"], sound: [["its", "it's"]], us_only: ["color", "organize"], gb_only: ["colour", "organise", "practise"] });
const item = (w, cls, orig, rw, cands, at = {}) => ({ s: 0, e: w.length, w, cls, orig, rw, cands, ...at });

// the browser setting has no insert pass
assert.strictEqual(K.ins, false);
assert.deepStrictEqual([K.t_real, K.t_unknown, K.rw_gate, K.rw_hi, K.rw_t, K.keep], [8, 5, 0.02, 0.1, 2, 0.98]);

// dialects and variants
assert.ok(M.dialectSwap(data, "colour", "color") && M.dialectSwap(data, "color", "colour") && M.dialectSwap(data, "colour", "cooler") && M.dialectSwap(data, "practise", "practice"));
assert.ok(!M.dialectSwap(data, "teh", "the") && !M.dialectSwap(data, "cat", "cot"));

// everyday_mlm.mp_blocks: the acronym, plural, risky (t_risky 9) and two-edit-on-an-unknown-word (t_d2 7) blocks
const blocked = (w, cls, c, gap, d) => M.mpBlocks(spell, item(w, cls, 0, null, []), gap, c, d, K);
assert.ok(blocked("dlc", "unknown", "dec", 30, 1) && blocked("js", "real", "is", 30, 1), "a vowelless word of 3 letters or fewer");
assert.ok(!blocked("rly", "real", "ray", 30, 1) && !blocked("wrds", "unknown", "words", 30, 1), "a y is a vowel; 4 letters is no acronym");
assert.ok(blocked("animes", "real", "anime", 30, 1) && blocked("sausages", "real", "sausage", 30, 1) && blocked("boxes", "real", "box", 30, 1));
assert.ok(!blocked("yess", "unknown", "yes", 30, 1), "a word in -ss is no plural");
assert.ok(blocked("aprodites", "unknown", "parodies", 8.9, 2) && !blocked("aprodites", "unknown", "parodies", 9, 2), "a new first letter needs 9");
assert.ok(blocked("wrod", "unknown", "word", 6.9, 2) && !blocked("wrod", "unknown", "word", 7, 2), "two edits on an unknown word need 7");
assert.ok(!blocked("wrod", "real", "word", 6.9, 2), "t_d2 is for unknown words only");

// RWD1 and the rest of apply_decisions: rw_gate 0.02 / rw_hi 0.1 / rw_t 2 against t_real 8, t_unknown 5, cand_min, dialects
const decide = (reads, text = "by it") => M.applyDecisions(spell, data, text, reads, K);
const by = (rw, f) => item("by", "real", -12, rw, [["buy", -9, 1, -0.5, f]]);  // a margin of 2.5
assert.strictEqual(decide([by(0.5, 1000)]), "buy it", "from rw_hi the margin is rw_t 2");
assert.strictEqual(decide([by(0.05, 1000)]), "by it", "between rw_gate and rw_hi it is t_real 8");
assert.strictEqual(decide([by(0.01, 1000)]), "by it", "below rw_gate nothing fires");
assert.strictEqual(decide([by(0.5, 5)]), "by it", "a candidate seen under cand_min times is filtered");
const unknown = (m) => item("by", "unknown", -12, null, [["buy", m, 1, -0.5, 1000]]);
assert.strictEqual(decide([unknown(-6)]), "buy it", "an unknown word needs t_unknown 5 (margin 5.5)");
assert.strictEqual(decide([unknown(-6.6)]), "by it");
const two = item("by", "unknown", -12, null, [["be", -3, 3, 0, 1000], ["bay", -4, 1, 0, 1000], ["buy", -5, 1, 0, 1000]]);
assert.strictEqual(decide([two]), "bay it", "the best by MLM + channel; a 3-edit best is filtered");
assert.strictEqual(decide([item("colour", "unknown", -12, null, [["color", -1, 1, 0, 1000]])], "colour"), "colour", "the dialect swap is filtered");
// no insert pass: a read word replaced, a curly apostrophe kept
const dont = (at) => item("dont", "unknown", -12, null, [["don't", -3, 1, 0, 1000]], at);
assert.strictEqual(decide([dont({ s: 2, e: 6 })], "I dont know’"), "I don’t know’", "a text with curly quotes only");
assert.strictEqual(decide([dont({ s: 2, e: 6 })], "I dont know"), "I don't know");
assert.strictEqual(decide([dont({ s: 4, e: 8 })], "😀 I dont"), "😀 I don't", "positions are characters, not UTF-16 units");

// long texts are windowed
const ids = Array.from({ length: 1000 }, (_, i) => i);
assert.strictEqual(M.windowed(ids.slice(0, 100), 10, 11, [-1]).length, 100);
const w = M.windowed(ids, 500, 501, [-1]);
assert.deepStrictEqual([w.length, w[0], w[1], w[w.length - 1], w[201]], [403, 0, 300, 999, -1], "200 tokens either side, <s> and </s> kept");
const near = M.windowed(ids, 5, 6, [-1, -1]);
assert.deepStrictEqual([near.length, near[1], near[5]], [208, 1, -1]);

// everyday_mlm.skipped: handles, tags, paths, links, code, quoted words, chat words, glued digits, dialect apostrophes
const skipped = (s, word) => { const at = Array.from(s.slice(0, s.indexOf(word))).length; return new M.Text(s).skipped(data.skip, at, at + word.length); };
assert.ok(skipped("ping @dave now", "dave") && skipped("see #tag", "tag") && skipped("a/b path", "b") && skipped("x_y", "y"));
assert.ok(skipped("use `npm install` now", "install") && skipped("go to www.site.com now", "site") && skipped("mail me@site.com now", "site"));
assert.ok(skipped("the \"cach\" word", "cach") && skipped("lol that", "lol") && skipped("café is", "café") && skipped("a2 b", "a") && skipped("livin' it", "livin"));
assert.ok(skipped("open file.txt now", "file"), "a file name");
assert.ok(!skipped("the cach here", "cach") && !skipped("it is, ok", "it") && !skipped("one. two", "one"));
assert.ok(skipped("😀 @dave", "dave"), "a code point is one character");

// everyday_mlm.free_spans: the words the sentence stage left
const free = (src, std) => M.freeSpans(src, std, new M.Text(std));
assert.strictEqual(free("I want to by a car", "I want to buy a car").length, 5, "the changed word is not free");
assert.deepStrictEqual(free("I want to go", "I want to go"), [[0, 1], [2, 6], [7, 9], [10, 12]]);

// bpe.js encodeText: Hugging Face's RoBERTa offsets (trim_offsets): a word's leading space is outside it, an empty space token is (n, n),
// a token inside a multi-byte character spans the character
const chars = []; { const bs = []; for (let b = 33; b <= 126; b++) bs.push(b); for (let b = 161; b <= 172; b++) bs.push(b); for (let b = 174; b <= 255; b++) bs.push(b);
  const cs = [...bs]; let n = 0; for (let b = 0; b < 256; b++) if (!bs.includes(b)) { bs.push(b); cs.push(256 + n++); } bs.forEach((b, i) => { chars[b] = String.fromCodePoint(cs[i]); }); }
const vocab = Object.fromEntries(chars.map((c, i) => [c, i]));
vocab["Ġa"] = 300;
vocab["Ġb"] = 301;
const bpe = globalThis.NitpickyBPE.create();
const toyTokenizer = { model: { vocab, merges: ["Ġ a", "Ġ b"] }, added_tokens: ["<s>", "</s>", "<mask>", "<pad>"].map((content, i) => ({ content, id: 400 + i })) };
bpe.load(toyTokenizer);
const got = bpe.encodeText("a  b\néa");  // "a", " " (the first of two spaces), " b" (merged), "\n", "é" (two bytes), "a"
assert.deepStrictEqual(got.offsets, [[0, 1], [2, 2], [3, 4], [4, 5], [5, 6], [5, 6], [6, 7]]);
assert.deepStrictEqual(got.lead, [false, true, true, false, false, false, false]);
assert.strictEqual(got.ids[2], 301, "\"Ġb\" is one piece");
assert.deepStrictEqual(bpe.encodePlain(" a"), [300]);
assert.strictEqual(bpe.specialId("<mask>"), 402);
assert.deepStrictEqual(bpe.encodeText("😀 a").offsets.slice(0, 2).map((o) => o[1] - o[0] > 0), [true, true], "an astral character counts once: offsets are code points");
assert.deepStrictEqual(bpe.encodeText("😀 a").offsets[bpe.encodeText("😀 a").offsets.length - 1], [2, 3]);

// paragraphs: ranges between runs of line breaks, blank ones left out (mlm.rs paragraphs_split_at_line_breaks)
const para = (t) => M.paragraphs(Array.from(t));
assert.deepStrictEqual(para("One two.\n\nThree four.\r\nFive."), [[0, 8], [10, 21], [23, 28]]);
assert.deepStrictEqual(para("  \n \r\n\t"), []);
assert.deepStrictEqual(para("no break at all."), [[0, 16]]);
assert.deepStrictEqual(para(""), []);
assert.deepStrictEqual(para("😀 a\nb"), [[0, 3], [4, 5]], "code points");
assert.deepStrictEqual([M.SHORT_MAX, M.UNIT_WORK, M.PIECE_WORK, M.MEMO_MAX], [140, 12000, 6, 200], "the same bounds as mlm.rs");

// the memo keeps MEMO_MAX paragraphs, oldest out first
{
  const memo = new Map();
  for (let i = 0; i < M.MEMO_MAX + 5; i++) M.remember(memo, `p${i}`, { reads: [], work: 1 });
  assert.strictEqual(memo.size, M.MEMO_MAX);
  assert.ok(!memo.has("p0") && !memo.has("p4") && memo.has("p5") && memo.has(`p${M.MEMO_MAX + 4}`));
}

// the memo is LRU with room for every paragraph of the message (and 10 more): a 250-paragraph message checked again reads none again
{
  const memo = new Map();
  M.remember(memo, "a", 1, 2); M.remember(memo, "b", 2, 2); M.remember(memo, "a", 1, 2); M.remember(memo, "c", 3, 2);
  assert.deepStrictEqual([...memo.keys()], ["a", "c"], "b was the least recently used");
}
// everyday_mlm's sorted(better, key=-score)[:20]: exact ties keep the order they came in (Python's dict order), not name order
assert.deepStrictEqual(M.bestOf([["zebra", -5], ["apple", -5], ["mango", -4], ["pear", -5]]).map((c) => c[0]), ["mango", "zebra", "apple", "pear"]);
assert.strictEqual(M.bestOf(Array.from({ length: 30 }, (_, i) => [`w${i}`, -i])).length, 20);
// the candidate cache is emptied once it holds CANDS_MAX words
{
  const cache = new Map();
  let made = 0;
  for (let i = 0; i < M.CANDS_MAX; i++) M.cached(cache, `w${i}`, () => ++made);
  assert.strictEqual(cache.size, M.CANDS_MAX);
  M.cached(cache, "w0", () => ++made);
  assert.strictEqual(made, M.CANDS_MAX, "a word kept is not made again");
  M.cached(cache, "new", () => ++made);
  assert.deepStrictEqual([cache.size, made], [1, M.CANDS_MAX + 1], "emptied past CANDS_MAX");
}

// the text stage: the MLM runs first and CAP1 on what it made; an MLM that fails doesn't take CAP1 with it, and is said once per message
(async () => {
  const stage = globalThis.NitpickyTextStage;
  const words = new Set("but I went home was tired".split(" "));
  const ctx = (mlm) => ({ known: (w) => words.has(w), chat: () => false, mlm });
  assert.strictEqual(await stage.textStageWith("bt I went home.", "bt I went home.", ctx(async (o, m) => m.replace("bt", "but"))), "But I went home.", "CAP1 after the MLM");
  assert.strictEqual(await stage.textStageWith("but I went home.", "but I went home.", ctx(null)), "But I went home.", "no MLM files: CAP1 alone");
  const warned = [], warn = console.warn;
  console.warn = (...a) => warned.push(a.join(" "));
  try {
    const broken = async () => { throw new Error("the model failed"); };
    for (let i = 0; i < 3; i++) assert.strictEqual(await stage.textStageWith("but I went home.", "but I went home.", ctx(broken)), "But I went home.", "a failing MLM keeps CAP1");
    assert.strictEqual(warned.length, 1, "one warning for one message");
    assert.ok(warned[0].includes("the model failed"));
    await stage.textStageWith("but I went home.", "but I went home.", ctx(async () => { throw new Error("another failure"); }));
    assert.strictEqual(warned.length, 2, "a different message is said too");
  } finally { console.warn = warn; }
  // schedule: reads placed at their unit's start; one call stops once PASS_WORK is spent and says there is more, the next goes on from there and
  // what is read already costs nothing; a unit too costly to read is passed over for good; a message read whole is never memoed
  const unit = (a, key) => ({ a, b: a + 5, key });
  const reader = (works, calls) => async (u, most) => {
    calls.push(u.key);
    return works[u.key] > most ? { reads: [], work: works[u.key], abandoned: true } : { reads: [{ s: 1, e: 2, w: "x" }], work: works[u.key] };
  };
  const units = [unit(0, "a"), unit(10, "b"), unit(20, "c"), unit(30, "d")];
  let calls = [];
  const memo = new Map(), works = { a: 2000, b: 13000, c: 3500, d: 10 }, go = () => M.schedule(units, memo, false, reader(works, calls));
  let got = await go();
  assert.deepStrictEqual([got.reads.map((r) => [r.s, r.e]), got.skipped, got.more, calls.join("")], [[[1, 2]], 1, true, "ab"], "b is too costly to read, and it ended this call");
  got = await go();
  assert.deepStrictEqual([got.reads.map((r) => r.s), got.work, got.more, calls.join("")], [[1, 21], 3500, true, "abc"], "goes on after it");
  got = await go();
  assert.deepStrictEqual([got.reads.length, got.work, got.skipped, got.more, calls.join("")], [3, 10, 1, false, "abcd"], "to the end");
  got = await go();
  assert.deepStrictEqual([got.reads.length, got.work, got.more, calls.join("")], [3, 0, false, "abcd"], "checked again: nothing is read twice");
  calls = [];
  const fresh = new Map(), one = [unit(0, "a")];
  await M.schedule(one, fresh, true, reader({ a: 1 }, calls));
  await M.schedule(one, fresh, true, reader({ a: 1 }, calls));
  assert.strictEqual(calls.join(""), "aa");
  assert.strictEqual(fresh.size, 0, "a message read whole is not memoed");
  assert.strictEqual(M.WHOLE_WORK, 4000);

  // a paragraph over UNIT_CHARS is read in pieces cut after a sentence's end (mlm.rs's a_long_paragraph_is_cut_at_sentence_ends)
  {
    const text = Array.from("The cat sat on the mat today. ".repeat(100).trimEnd()), cuts = M.paragraphs(text);
    assert.ok(cuts.length > 3 && cuts.every(([a, b]) => b - a <= M.UNIT_CHARS), JSON.stringify(cuts));
    assert.deepStrictEqual([cuts[0][0], cuts.at(-1)[1]], [0, text.length]);
    assert.ok(cuts.slice(1).every(([a], i) => a === cuts[i][1] && text[a - 1] === "."));
    assert.deepStrictEqual(M.paragraphs(Array(1605).fill("a")), [[0, 800], [800, 1600], [1600, 1605]]);
    assert.deepStrictEqual(M.paragraphs(Array(800).fill("a")), [[0, 800]]);
  }

  // a 250-paragraph message, checked again: every paragraph is in the memo (capacity paragraphs + 10), so no unit is read again
  {
    const many = Array.from({ length: 250 }, (_, i) => ({ a: i * 10, b: i * 10 + 5, key: `p${i}` }));
    const memo = new Map(), calls = [];
    const read = async (u) => { calls.push(u.key); return { reads: [], work: 1 }; };
    await M.schedule(many, memo, false, read);
    assert.strictEqual(calls.length, 250);
    await M.schedule(many, memo, false, read);
    assert.strictEqual(calls.length, 250, "0 new reads");
    assert.strictEqual(memo.size, 250);
  }

  // The check with a fake runtime (counts its model calls): one text encoded once per run, and a check that finds a newer one started stops
  // before its next model call, so two quick checks make one full run.
  {
    const log = { mlm: 0, detector: 0, encodes: 0 };
    const V = 500;
    const ort = {
      Tensor: class { constructor(type, data, dims) { this.type = type; this.data = data; this.dims = dims; } },
      InferenceSession: { create: async (bytes) => ({
        run: async (feeds) => {
          if (bytes[0] === 1) { log.mlm++; const m = feeds.rows.dims[0]; return { logprobs: { dims: [m, V], data: new Float32Array(m * V).fill(-5) } }; }
          log.detector++;
          const n = feeds.input_ids.dims[1];
          return { p: { dims: [1, n], data: new Float32Array(n).fill(0.5) } };
        } }) },
    };
    const realCreate = globalThis.NitpickyBPE.create;
    globalThis.NitpickyBPE.create = () => { const b = realCreate(); const enc = b.encodeText.bind(b); b.encodeText = (t) => { log.encodes++; return enc(t); }; return b; };
    const check = await M.create({ ort, mlmBytes: new Uint8Array([1]), detectorBytes: new Uint8Array([2]), tokenizer: toyTokenizer, data: { skip: [], sound: [], us_only: [], gb_only: [] } });
    globalThis.NitpickyBPE.create = realCreate;
    const fake = { flags: () => ({ channel: true }), known: (w) => w === "the", lexiconNear: (w) => (w === "teh" ? ["the"] : []), count: () => 1000, osaWithin: () => 1, channelLogp: () => -1, risky: () => false };
    const keep = async () => 0;
    const text = "teh cat";
    await check.runOn(fake, text, text, keep);
    const one = { ...log };
    assert.ok(one.mlm > 0, "the word is read by the model");
    assert.strictEqual(one.encodes, 2, "a text is encoded once per run, and once more after a space when it opens in lowercase");
    const first = check.runOn(fake, text, text, keep), second = check.runOn(fake, text, text, keep);
    await assert.rejects(first, (e) => e.stale === true && /newer text/.test(e.message));
    await second;
    assert.strictEqual(log.mlm, one.mlm * 2, "one full run, the other made no model call");
    // a long message (250 paragraphs, 4,000 pieces with this tokenizer): a call reads its share and says there is more; asked again it goes on to
    // the last paragraph; checked once more it is answered from the memo, with no model call and the same reads
    const word = (i) => String.fromCharCode(97 + (i % 26), 97 + (Math.floor(i / 26) % 26));
    const long = Array.from({ length: 250 }, (_, i) => `teh cat ${word(i)}`).join("\n");
    let run = await check.runOn(fake, long, long, keep);
    assert.ok(run.more && run.reads.length > 0 && run.reads.length < 250, JSON.stringify([run.work, run.more, run.reads.length]));
    for (let i = 0; run.more && i < 100; i++) run = await check.runOn(fake, long, long, keep);
    assert.deepStrictEqual([run.more, run.skipped, run.reads.length], [false, 0, 250], "every paragraph is read");
    const used = log.mlm + log.detector, again = await check.runOn(fake, long, long, keep);
    assert.strictEqual(log.mlm + log.detector, used, "checked again: no model call");
    assert.deepStrictEqual([again.reads, again.work, again.more], [run.reads, 0, false]);
    // spelling.json without the channel flag: no proposals, no model call, and the reason is logged once
    {
      const warned = [], warn = console.warn, before = log.mlm + log.detector;
      console.warn = (...a) => warned.push(a.join(" "));
      try {
        for (let i = 0; i < 3; i++) {
          const off = await check.runOn({ ...fake, flags: () => ({}) }, text, text, keep);
          assert.deepStrictEqual([off.text, off.reads], [text, []]);
        }
      } finally { console.warn = warn; }
      assert.deepStrictEqual(warned, ["MLM off: spelling.json has no channel lexicon"], "said once");
      assert.strictEqual(log.mlm + log.detector, before);
    }
    // a failing check says nothing of this: the stage lets a stale run through, and still swallows a model failure
    const textStage = globalThis.NitpickyTextStage;
    await assert.rejects(textStage.textStageWith("a", "a", { known: () => false, chat: () => false, mlm: async () => { throw Object.assign(new Error("x"), { stale: true }); } }), /x/);
  }

  // lazy: a load that fails once is not tried again within the wait, then it is, and a success stays
  let clock = 1000, made = 0;
  const load = M.lazy(async () => { if (++made === 1) throw new Error("transient"); return { ok: made }; }, 60000, () => clock);
  await assert.rejects(load(), /transient/);
  await assert.rejects(load(), /transient/);
  assert.strictEqual(made, 1, "the failure is kept within the wait");
  clock += 59999;
  await assert.rejects(load(), /transient/);
  assert.strictEqual(made, 1);
  clock += 1;
  assert.deepStrictEqual(await load(), { ok: 2 }, "after the wait it loads again");
  assert.deepStrictEqual(await load(), { ok: 2 });
  assert.strictEqual(made, 2, "a success is kept");
  console.log("ALL CHECKS PASSED");
})().catch((e) => { console.error(e); process.exit(1); });
