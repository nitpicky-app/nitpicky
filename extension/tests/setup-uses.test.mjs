import { test } from "node:test";
import assert from "node:assert/strict";
import { MODELS, DESK_MODELS } from "../lib/models.ts";
import speech from "../lib/dictation-models.json" with { type: "json" };
import { defaults, total, size, initialPicks } from "../lib/uses.ts";

for (const app of ["desktop", "extension"]) {
  test(app + " starts with just writing, switching to Light strictly below 8 GB", () => {
    assert.deepEqual(initialPicks, ["grammar"]);
    for (const [gb, id] of [[null, "standard"], [8, "standard"], [7.99, "light"]]) {
      const m = (app === "desktop" ? DESK_MODELS : MODELS).find(m => m.id === id);
      const [grammar] = defaults(app, gb);
      assert.deepEqual([grammar.id, grammar.name, grammar.mb, grammar.ram], [m.id, m.name, m.downloadMb, parseFloat(m.memory)]);
    }
  });
  test(app + " one default per use, all four costs come from the catalogs", () => {
    const cards = defaults(app, 16);
    const { REWRITER, READER } = globalThis.NitpickyCatalog;
    const d = speech.find(m => m.apps.includes(app) && m.id === "cohere-nano");
    assert.deepEqual(cards.map(m => m.use), ["grammar", "rewrite", "dictation", "read"]);
    assert.deepEqual(cards.slice(1).map(m => [m.name, m.mb, m.ram]), [
      [REWRITER.name + " " + REWRITER.size, REWRITER.downloadGb * 1000, app === "desktop" ? REWRITER.memoryGb : REWRITER.browser.memoryGb],
      [d.name, d.downloadMb, d.memoryGb], [READER.name, READER.downloadGb * 1000, READER.memoryGb],
    ]);
    assert.equal(cards[1].id, REWRITER.size.toLowerCase());
    assert.equal(cards[2].id, d.id);
    const chosen = cards.filter(m => ["dictation", "read"].includes(m.use));
    assert.deepEqual(total(chosen), { mb: d.downloadMb + READER.downloadGb * 1000, ram: +(d.memoryGb + READER.memoryGb).toFixed(2) });
    assert.equal(size(1414), "1.4 GB");
    assert.equal(size(7381), "7.4 GB");
    assert.equal(size(999.6), "1000 MB");
  });
}

import { options, isRecommended, memoryNote } from "../lib/uses.ts";

test("a chosen model replaces the default in the card, its name and its size", () => {
  const std = defaults("extension", 16)[0], thorough = MODELS.find(m => m.id === "thorough");
  const [chosen] = defaults("extension", 16, { grammar: "thorough" });
  assert.equal(std.id, "standard");
  assert.deepEqual([chosen.id, chosen.name, chosen.mb, chosen.ram], [thorough.id, thorough.name, thorough.downloadMb, parseFloat(thorough.memory)]);
  assert.equal(size(chosen.mb), "1.8 GB");
  assert.equal(defaults("extension", 16, { grammar: "nonsense" })[0].id, "standard", "an unknown id falls back to the default");
  assert.deepEqual(defaults("extension", 16, { grammar: "thorough" }).slice(1), defaults("extension", 16).slice(1), "other uses keep theirs");
});

test("each app lists only the models it can download, from the catalogs", () => {
  assert.deepEqual(options("extension", "grammar").map(m => m.id).sort(), MODELS.map(m => m.id).sort());
  assert.deepEqual(options("desktop", "grammar").map(m => m.id).sort(), DESK_MODELS.map(m => m.id).sort());
  assert.equal(options("desktop", "grammar")[0].id, "standard", "the recommended model comes first");
  assert.equal(options("extension", "grammar", 6)[0].id, "light", "and under 8 GB that is Light");
  assert.deepEqual(options("desktop", "grammar").slice(1).map(m => m.id), ["light", "thorough", "12b"], "the rest keep the catalog order");
  assert.ok(options("desktop", "grammar").some(m => m.id === "12b") && !options("extension", "grammar").some(m => m.id === "12b"));
  assert.deepEqual(options("desktop", "rewrite").map(m => m.id), ["2b", "4b"]);
  assert.deepEqual(options("extension", "rewrite").map(m => m.id), ["2b", "4b"]);
  assert.equal(options("desktop", "read").length, 1);
  assert.deepEqual(options("desktop", "dictation").map(m => m.id), speech.filter(m => m.apps.includes("desktop")).map(m => m.id));
  for (const app of ["desktop", "extension"]) for (const use of ["grammar", "rewrite", "dictation", "read"]) {
    const rec = options(app, use).filter(m => isRecommended(m, 16));
    assert.equal(rec.length, 1, `${app} ${use} has one recommended model`);
    assert.equal(rec[0].id, defaults(app, 16)[["grammar", "rewrite", "dictation", "read"].indexOf(use)].id);
  }
  assert.equal(options("desktop", "grammar").find(m => isRecommended(m, 6)).id, "light");
  assert.equal(options("desktop", "rewrite").find(m => m.id === "4b").ram, null, "the 4B's memory isn't measured, and isn't made up");
});

test("a model too big for this computer gets a quiet note, and nothing is hidden", () => {
  const [light, standard, thorough, twelve] = options("desktop", "grammar");
  assert.equal(memoryNote(thorough, 8), "Needs about 5.3 GB of memory; this computer has 8 GB.");
  assert.equal(memoryNote(twelve, 8), "Needs about 9 GB of memory; this computer has 8 GB.");
  assert.equal(memoryNote(thorough, 16), "");
  assert.equal(memoryNote(thorough, null), "");
  assert.equal(memoryNote(light, 8), "");
  assert.equal(memoryNote(standard, 8), "");
  assert.equal(options("desktop", "grammar").length, 4);
});

test("a use with more than one model says what each is for", () => {
  for (const app of ["desktop", "extension"]) for (const use of ["grammar", "rewrite"]) {
    const list = options(app, use, 16);
    if (list.length > 1) for (const m of list) assert.ok(m.suits?.length > 20, `${app} ${m.name}`);
  }
  assert.equal(options("extension", "grammar", 16)[0].suits, MODELS.find(m => m.id === "standard").suits);
});
test("Thorough is best for essays, not the most accurate: on everyday writing it scores below Standard", () => {
  const [thorough, standard] = ["thorough", "standard"].map(id => DESK_MODELS.find(m => m.id === id));
  assert.ok(thorough.everyday < standard.everyday);
  for (const m of [thorough, MODELS.find(m => m.id === "thorough")]) assert.equal(m.tag, "Best for essays");
});
