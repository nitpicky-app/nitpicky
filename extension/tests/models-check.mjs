// The setup and popup cards' numbers come from one module and match MODEL_CARD.md. node extension/tests/models-check.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const card = readFileSync(join(here, "..", "..", "docs", "MODEL_CARD.md"), "utf8");
const results = [];
const check = (name, run) => { try { run(); results.push(`PASS ${name}`); } catch (error) { results.push(`FAIL ${name}: ${error.message.split("\n")[0]}`); } };
let mod;
try { mod = await import("../lib/models.ts"); } catch (error) { console.log(`FAIL lib/models.ts: ${error.message.split("\n")[0]}`); process.exit(1); }
const { MODELS, HERO } = mod;
const by = Object.fromEntries(MODELS.map((m) => [m.id, m]));
check("three models, in order", () => assert.deepEqual(MODELS.map((m) => m.id), ["standard", "light", "thorough"]));
// The card's "whole app" rows: [BEA, CWEB, GMEG as "F (P, R)", fiction changed %]
const cells = (row) => row.split("|").map((c) => c.trim());
const wholeApp = (name) => {
  const [a, b] = card.split("\n").filter((l) => l.startsWith(`| ${name}, whole app`)).map(cells);
  const score = (c) => { const [f05, precision, recall] = c.match(/[\d.]+/g).map(Number); return { recall, precision, f05 }; };
  return { bea: score(a[2]), cweb: score(b[5]), gmeg: score(b[6]), changed: Number(b[7]) };
};
for (const m of [...MODELS, mod.TWELVE_B]) check(`${m.name}'s scores are the card's "whole app" row`, () => {
  const row = wholeApp(`Nitpicky ${m.name}`);
  assert.deepEqual([m.bea, m.cweb, m.gmeg, m.kept], [row.bea, row.cweb, row.gmeg, +(100 - row.changed).toFixed(1)]);
});
check("the hero's numbers: Standard's and GECToR-2024's rows", () => {
  const [a, b] = card.split("\n").filter((l) => l.startsWith("| GECToR-2024 (RoBERTa-large)")).map(cells), std = wholeApp("Nitpicky Standard");
  assert.deepEqual(HERO, { bea: std.bea.f05, gectorBea: parseFloat(a[2]), cweb: std.cweb.f05, gectorCweb: parseFloat(b[5]), styleChangedPer100: Math.round(std.changed), gectorStyleChangedPer100: Math.round(b[7]) });
});
// Every card's cost from one Chrome run of the built engine on the same 664 texts (726 sentences): page memory from
// performance.measureUserAgentSpecificMemory, time per sentence.
check("all three cards' cost comes from one measurement", () => {
  assert.deepEqual([by.standard.memory, by.standard.speed], ["2.9 GB", "0.14 s"]);  // memory: measured with the masked-LM check
  assert.deepEqual([by.light.memory, by.light.speed], ["0.7 GB", "0.08 s"]);
  assert.deepEqual([by.thorough.memory, by.thorough.speed], ["5.3 GB", "0.23 s"]);
});
check("Standard's download is the card's, with the masked-LM check's 4 files", () => { assert.equal(by.standard.downloadMb, 948); assert.ok(card.includes("about 950 MB"), "not found"); });
check("engines and folders", () => { assert.equal(by.standard.engine, "tagger"); assert.equal(by.light.engine, "tagger"); assert.equal(by.thorough.engine, "tagger-thorough"); assert.equal(by.thorough.folder, "models/grammar-large"); assert.equal(by.standard.folder, "models/grammar"); });
// The desktop's four cards, one copy of the 12B's facts (desktop/app/ui/models.ts builds from these).
const { TWELVE_B, DESK_MODELS } = mod;
check("the desktop's four models, in its order", () => assert.deepEqual(DESK_MODELS?.map((m) => m.id), ["light", "standard", "thorough", "12b"]));
check("the 12B's facts", () => { assert.equal(DESK_MODELS[3], TWELVE_B); assert.deepEqual([TWELVE_B.memory, TWELVE_B.speed, TWELVE_B.downloadMb], ["9 GB", "1.9 s", 7381]); });
check("the desktop's Light and Thorough say what they are there", () => { assert.ok(!DESK_MODELS[0].suits.includes("Replaces Standard")); assert.equal(DESK_MODELS[2].tag, "Best for essays"); assert.deepEqual(DESK_MODELS[1].cweb, by.standard.cweb); });
// The desktop's "everyday mistakes" score per model (shown in its setup window): written in MODEL_CARD.md.
check("the desktop's everyday scores", () => { assert.deepEqual(DESK_MODELS.map((m) => m.everyday), [51.57, 57.46, 57.18, 57.99]); for (const n of ["51.57", "57.46", "57.18", "57.99"]) assert.ok(card.includes(n), `${n} not in MODEL_CARD.md`); });
check("the card's sizes and memory for Light and Standard", () => { assert.ok(card.includes("about 349 MB") && card.includes("about 0.7 GB") && card.includes("about 2.9 GB")); });
const failed = results.filter((r) => r.startsWith("FAIL")).length;
console.log(results.join("\n"));
process.exit(failed ? 1 : 0);
