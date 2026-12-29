// The graphics card switch's words (ui/gpu.ts): what each verdict says, and how a card is named in the dropdown. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { cardText, checkingText, gb, sentence, SETTING } from "../ui/gpu.ts";

test("a card is named by its name and the memory it can use, in GB", () => {
  assert.equal(gb(8192), "8 GB");
  assert.equal(gb(18512), "18.1 GB");
  assert.equal(cardText({ name: "Intel(R) Arc(TM) 140T GPU (16GB)", memoryMb: 128, usableMb: 18512, refusal: null }), "Intel Arc 140T GPU (18.1 GB)");
});

test("each verdict says one plain sentence", () => {
  assert.equal(sentence({ kind: "different", same: 6, of: 10 }, "grammar"), "This graphics card gave different answers from the processor, so Nitpicky keeps using the processor.");
  assert.equal(sentence({ kind: "failed", why: "The driver stopped." }, "grammar"), "The driver stopped.");
  assert.equal(sentence({ kind: "tooBig", needsGb: 8.14, hasGb: 6 }, "rewriter"), "Too big for this card's memory (needs about 8.1 GB, the card has 6 GB).");
  assert.equal(sentence({ kind: "external" }, "rewriter"), "Your own llama-server decides where models run.");
  assert.equal(sentence({ kind: "passed", cpuS: 0.09, gpuS: 0.31, slower: true }, "grammar"), "Slower than your processor here (0.31 s vs 0.09 s a sentence). It is on because the answers agree.");
  assert.equal(sentence({ kind: "passed", cpuS: 1.4, gpuS: 0.6, slower: false }, "rewriter"), "Measured on your graphics card: 0.60 s a passage, against 1.40 s on the processor.");
  assert.equal(sentence({ kind: "passed", cpuS: 0.4, gpuS: 0.2, slower: false }, "dictation"), "Measured on your graphics card: 0.20 s a clip, against 0.40 s on the processor.");
});

test("each section has its own setting", () => {
  assert.deepEqual(SETTING, { grammar: "grammarGpu", rewriter: "rewriterGpu", dictation: "dictationGpu" });
});

test("a running check counts its items off once it knows how many", () => {
  assert.equal(checkingText(null), "Checking the graphics card…");
  assert.equal(checkingText({ done: 0, total: 40 }), "Checking the graphics card… 0 of 40");
  assert.equal(checkingText({ done: 17, total: 40 }), "Checking the graphics card… 17 of 40");
});
