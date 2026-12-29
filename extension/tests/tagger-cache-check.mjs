// tagger-engine.js's caches: a token list read again after many others still has its hidden vectors (the heads and
// the run-on scorer need them), and the score cache stays bounded in a long-running page. A fake model, no files.
// node extension/tests/tagger-cache-check.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const pub = join(dirname(fileURLToPath(import.meta.url)), "..", "public");
for (const f of ["word-split.js", "bpe.js", "tagger-core.js", "tagger-engine.js"]) vm.runInThisContext(readFileSync(join(pub, f), "utf8"));
globalThis.NitpickyBPE.load({ model: { vocab: {}, merges: [] },
  added_tokens: [["[CLS]", 1], ["[SEP]", 2], ["[UNK]", 3], ["$START", 4]].map(([content, id]) => ({ content, id })) });

let calls = 0;
class Tensor { constructor(type, data, dims) { Object.assign(this, { type, data, dims }); } }
const out = (n, width, k) => new Tensor("float32", new Float32Array(n * width * k), [n, width, k]);
const session = { async run({ input_ids }) {
  calls++;
  const [n, width] = input_ids.dims;
  return { logits_labels: out(n, width, 2), logits_d: out(n, width, 2), hidden: out(n, width, 4) };
} };
const config = { id2label: { 0: "$KEEP", 1: "$DELETE" }, label2id: { $KEEP: 0 }, keep_label: "$KEEP", d_label2id: { INCORRECT: 1 },
                 incorrect_label: "INCORRECT" };
const engine = globalThis.NitpickyTaggerEngine.create({ ort: { Tensor }, session, config, decode: null });

const first = ["$START", "the", "first", "sentence"];
assert.ok(await engine.read(first), "read once");
for (let i = 0; i < 200; i++) await engine.read(["$START", "other", String(i)]);
const before = calls;
assert.ok(await engine.read(first), "read again after 200 others: its vectors must come back");
assert.equal(calls, before + 1, "the evicted list is read by the model again");
const again = calls;
await engine.read(first);
assert.equal(calls, again, "a list still kept is not read again");
console.log("PASS tagger-cache-check");
