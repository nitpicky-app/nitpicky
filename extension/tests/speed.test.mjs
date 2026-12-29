// The shared speed estimate.   node --test extension/tests/speed.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { estimate, label, compareLine, figure, scaled, addTiming, per100 } from "../lib/speed.ts";
import { MODELS } from "../lib/models.ts";
import real from "../lib/speed-reference.json" with { type: "json" };

const machine = { cpu: "Intel Core Ultra 9 285H", cores: 16, threads: 16, baseMhz: 2900, ramGb: 32, memType: "DDR5", memMhz: null };
const b = { single: 100, multi: 400, memGbps: 50 };
const ref = { machine, bench: { extension: b, desktop: b }, seconds: { extension: { standard: 0.14, light: 0.07 }, desktop: { "12b": 1.86, standard: 0.14 } } };
const m = machine;

test("compute model scales by the multi score", () => assert.equal(estimate("standard", "compute", "extension", ref, { single: 50, multi: 200, memGbps: 50 }, m).seconds, 0.28));
test("memory model scales by memory speed, never faster than compute allows", () => {
  assert.equal(estimate("12b", "memory", "desktop", ref, { single: 100, multi: 400, memGbps: 25 }, m).seconds, 3.72);
  assert.equal(estimate("12b", "memory", "desktop", ref, { single: 50, multi: 100, memGbps: 100 }, m).seconds, 7.44); // compute ratio 4x wins over memory 0.5x
});
test("never faster than our machine's time", () => assert.equal(estimate("standard", "compute", "extension", ref, { single: 999, multi: 9999, memGbps: 999 }, m).seconds, 0.14));
test("slower of two when test and hardware disagree over 2x, marked rough", () => {
  const h = estimate("standard", "compute", "extension", ref, b, { ...m, threads: 4, baseMhz: 1450 });
  assert.equal(h.rough, true);
  assert.equal(h.seconds, 1.12); // the hardware says 8x slower, the test says the same: the slower is shown
});
test("test and hardware within 2x: the test is shown, not rough", () => {
  const h = estimate("standard", "compute", "extension", ref, { single: 50, multi: 200, memGbps: 50 }, { ...m, threads: 8 });
  assert.deepEqual(h, { seconds: 0.28, source: "estimate", rough: false });
});
test("hardware alone when there is no test", () => assert.equal(estimate("standard", "compute", "extension", ref, null, { ...m, threads: 8, baseMhz: 2900 }).seconds, 0.28));
test("hardware alone with no clock known (a browser) counts threads only", () => assert.equal(estimate("standard", "compute", "extension", ref, null, { ...m, threads: 4, baseMhz: null }).seconds, 0.56));
test("memory by hardware alone uses memory type and speed, else compute", () => {
  const r = { ...ref, machine: { ...machine, memMhz: 5600 } };
  assert.equal(estimate("12b", "memory", "desktop", r, null, { ...machine, memType: "DDR4", memMhz: 2800 }).seconds, 3.72);
  assert.equal(estimate("12b", "memory", "desktop", r, null, { ...machine, threads: 8, memType: "unknown", memMhz: null }).seconds, 3.72); // compute ratio 2
});
test("five real timings replace the estimate", () => assert.deepEqual(estimate("standard", "compute", "extension", ref, b, m, [0.2, 0.3, 0.25, 0.21, 0.22]), { seconds: 0.22, source: "measured", rough: false }));
test("four timings do not", () => assert.equal(estimate("standard", "compute", "extension", ref, b, m, [0.2, 0.3, 0.25, 0.21]).source, "estimate"));
test("a graphics card time wins", () => assert.equal(estimate("12b", "memory", "desktop", ref, b, m, [], 0.4).source, "gpu"));
test("unknown model is null", () => assert.equal(estimate("nope", "compute", "extension", ref, b, m), null));
test("labels", () => {
  assert.equal(label({ seconds: 0.28, source: "estimate", rough: false }), "About 0.28 s a sentence (estimate for this computer)");
  assert.match(label({ seconds: 0.3, source: "estimate", rough: true }), /rough/);
  assert.match(label({ seconds: 0.2, source: "measured", rough: false }), /measured on this computer/);
  assert.match(label({ seconds: 0.2, source: "desktop", rough: false }), /from the desktop app/);
  assert.match(label({ seconds: 0.2, source: "gpu", rough: false }), /measured on your graphics card/);
  assert.equal(label({ seconds: 3.72, source: "estimate", rough: false }), "About 4 s a sentence (estimate for this computer)");
});
test("compare line names both machines and the ratios", () => assert.equal(
  compareLine({ cpu: "Intel Core i5-8250U", cores: 4, threads: 8, baseMhz: 1600, ramGb: 8, memType: "DDR4", memMhz: 2400 }, { single: 50, multi: 100, memGbps: 20 }, ref, "desktop"),
  "Your computer: Intel Core i5-8250U, 4 cores, 1.6 GHz, 8 GB DDR4-2400. Ours: Intel Core Ultra 9 285H, 16 cores, 2.9 GHz, 32 GB DDR5. Speed test: 0.25× ours (compute), 0.4× (memory)."));
test("compare line from a browser: no clock, no memory type, no test", () => assert.equal(
  compareLine({ cpu: "Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", cores: null, threads: 8, baseMhz: null, ramGb: 7.7, memType: null, memMhz: null }, null, ref, "extension"),
  "Your computer: Intel Core i5-8250U, 8 threads, 8 GB. Ours: Intel Core Ultra 9 285H, 16 cores, 2.9 GHz, 32 GB DDR5."));
test("the shipped reference carries the extension's times from models.ts", () => {
  for (const mod of MODELS) assert.equal(real.seconds.extension[mod.id], parseFloat(mod.speed));
  assert.equal(real.seconds.desktop["12b"], 1.86);
  assert.equal(real.machine.threads, 16);
});

// The accuracy bar (scripts/speed_bar.py): this machine limited to 2, 4 and 8 processors by affinity, the desktop's speed test
// and the engine's seconds a sentence on 150 everyday dev texts under each limit. The estimate is never faster than measured (x 0.98) and
// within 2x of it. (Before the fix the hardware ratio counted all 16 threads although the models use 4: 5.9x too slow at 2 processors.)
const BAR = {
  2: { bench: { single: 902.9, multi: 1510.1, memGbps: 19.0 }, light: 0.0791, standard: 0.2779, thorough: 0.4492 },
  4: { bench: { single: 922.1, multi: 2259.2, memGbps: 20.2 }, light: 0.0711, standard: 0.2423, thorough: 0.3759 },
  8: { bench: { single: 905.3, multi: 2084.4, memGbps: 20.1 }, light: 0.0684, standard: 0.2299, thorough: 0.3717 },
};
for (const [cpus, row] of Object.entries(BAR)) for (const model of ["light", "standard", "thorough"]) {
  test(`the bar: ${model} on ${cpus} processors`, () => {
    const h = estimate(model, "compute", "desktop", real, row.bench, { ...real.machine, threads: Number(cpus) });
    assert.ok(h.seconds >= row[model] * 0.98 && h.seconds <= row[model] * 2, `${h.seconds} s against ${row[model]} s measured`);
  });
}
test("headroom pads a compute model on a slower machine and a memory model not at all", () => {
  const r = { ...ref, headroom: 1.1 };
  assert.equal(estimate("standard", "compute", "extension", r, { single: 50, multi: 200, memGbps: 50 }, m).seconds, 0.308);
  assert.equal(estimate("12b", "memory", "desktop", r, { single: 100, multi: 400, memGbps: 25 }, m).seconds, 3.72);
});
test("a machine as fast as ours shows our time, not padded", () => assert.equal(estimate("standard", "compute", "desktop", real, real.bench.desktop, real.machine).seconds, 0.19));

// What the model cards show.
const info = (over = {}) => ({ source: "browser", machine: { ...m, threads: 8 }, bench: null, ...over });
test("figure: the card's line, from the details alone", () => assert.equal(figure("standard", "compute", "extension", info(), ref, false), "About 0.28 s a sentence (estimate for this computer)"));
test("figure: the desktop's own figures read as from the desktop app when the extension shows them, not in the desktop itself", () => {
  assert.equal(figure("standard", "compute", "desktop", info({ source: "desktop" }), ref, false), "About 0.28 s a sentence (from the desktop app)");
  assert.equal(figure("standard", "compute", "desktop", info({ source: "desktop" }), ref, true), "About 0.28 s a sentence (estimate for this computer)");
});
test("figure: five timings win, from the info", () => assert.equal(figure("standard", "compute", "extension", info({ timings: { standard: [0.2, 0.2, 0.2, 0.2, 0.2] } }), ref, false), "About 0.2 s a sentence (measured on this computer)"));
test("figure: nothing known about this computer, or an unknown model, shows nothing", () => {
  assert.equal(figure("standard", "compute", "extension", null, ref, false), null);
  assert.equal(figure("standard", "compute", "extension", info({ machine: null }), ref, false), null);
  assert.equal(figure("nope", "compute", "extension", info(), ref, false), null);
});
test("scaled: any time of ours scaled the same way, per 100 words for the rewriters", () => {
  assert.deepEqual(scaled(12.3, "memory", "desktop", ref, { single: 100, multi: 400, memGbps: 25 }, m), { seconds: 24.6, source: "estimate", rough: false });
  assert.equal(scaled(12.3, "memory", "desktop", ref, { single: 999, multi: 9999, memGbps: 999 }, m).seconds, 12.3, "never faster than ours");
});
test("addTiming keeps the newest 20 and drops what is not a time", () => {
  let list = [];
  for (let i = 1; i <= 25; i++) list = addTiming(list, i / 100);
  assert.equal(list.length, 20);
  assert.deepEqual([list[0], list[19]], [0.06, 0.25]);
  assert.deepEqual(addTiming([0.1], NaN), [0.1]);
  assert.deepEqual(addTiming([0.1], -2), [0.1]);
  assert.deepEqual(addTiming(undefined, 0.3), [0.3]);
});
test("per100: a rewriter's time per 100 words, scaled like the rest, with its source", () => {
  assert.equal(per100(12.3, "memory", "desktop", info(), ref, true), "About 25 s per 100 words (estimate for this computer)");
  assert.equal(per100(12.3, "memory", "desktop", info({ source: "desktop" }), ref, false), "About 25 s per 100 words (from the desktop app)");
  assert.equal(per100(12.3, "memory", "desktop", null, ref, false), null);
});

// The public wording for our machine: only "32 GB DDR5 RAM and an Intel Core Ultra 9 285H"; the registry's MHz is no "base clock".
test("the shipped reference names our machine in the public words, with no clock, no memory speed and no 'laptop'", () => {
  const line = compareLine({ cpu: "Intel Core i5-8250U", cores: 4, threads: 8, baseMhz: 1600, ramGb: 8, memType: "DDR4", memMhz: 2400 }, null, real, "desktop");
  assert.ok(line.endsWith("Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H."), line);
  assert.doesNotMatch(line, /base clock|LPDDR|3\.7|16 cores/);
  assert.doesNotMatch(JSON.stringify(real), /laptop/i);
});

// No test result and no clock (a browser before its test ran): nothing separates the machine from ours, so there is no estimate to show.
test("no speed test and no clock: no estimate (not our own time under 'estimate for this computer')", () => {
  const browser = { cpu: null, cores: null, threads: 8, baseMhz: null, ramGb: 8, memType: null, memMhz: null };
  assert.equal(estimate("standard", "compute", "extension", real, null, browser), null);
  assert.equal(estimate("12b", "memory", "desktop", real, null, { ...browser, threads: 16 }), null);
  assert.equal(figure("standard", "compute", "extension", { source: "browser", machine: browser, bench: null }, real, false), null);
  assert.equal(per100(12.3, "memory", "desktop", { source: "browser", machine: { ...browser, threads: 16 }, bench: null }, real, false), null);
  // with a clock, a test, or too few threads there is something to scale by
  assert.equal(estimate("standard", "compute", "extension", real, real.bench.extension, browser).seconds, 0.14);
  assert.ok(estimate("standard", "compute", "extension", real, null, { ...browser, threads: 2 }).seconds > 0.14);
  assert.ok(estimate("standard", "compute", "extension", real, null, { ...browser, baseMhz: 1800 }).seconds > 0.14);
});

// A model on the graphics card shows the card's own figure: the check's seconds, then the median of its own timings once there are five;
// the card's timings are kept apart ("@gpu") and never stand in for the processor's.
test("figure: a model on the graphics card says so, with the check's seconds, then its own five timings", () => {
  const withCard = (over = {}) => info({ source: "desktop", gpu: { standard: 0.31 }, ...over });
  assert.equal(figure("standard", "compute", "desktop", withCard(), ref, true), "About 0.31 s a sentence (measured on your graphics card)");
  assert.equal(figure("standard", "compute", "desktop", withCard({ timings: { "standard@gpu": [0.2, 0.2, 0.2, 0.2, 0.2], standard: [9, 9, 9, 9, 9] } }), ref, true), "About 0.2 s a sentence (measured on your graphics card)");
  assert.equal(figure("standard", "compute", "desktop", withCard({ timings: { "standard@gpu": [0.2, 0.2] } }), ref, true), "About 0.31 s a sentence (measured on your graphics card)", "fewer than five: the check's");
  assert.equal(figure("light", "compute", "desktop", withCard(), ref, true), null, "a model that is not on the card keeps its estimate (none for light in this stand-in)");
});
test("figure: card timings are ignored once the card is off, and the processor's own five show", () => {
  const off = info({ source: "desktop", timings: { "standard@gpu": [0.2, 0.2, 0.2, 0.2, 0.2], standard: [0.5, 0.5, 0.5, 0.5, 0.5] } });
  assert.equal(figure("standard", "compute", "desktop", off, ref, true), "About 0.5 s a sentence (measured on this computer)");
});

test("a rough figure from the desktop app reads naturally", () => {
  assert.equal(label({ seconds: 0.3, source: "desktop", rough: true }), "About 0.3 s a sentence (rough estimate from the desktop app)");
  assert.equal(label({ seconds: 0.3, source: "estimate", rough: true }), "About 0.3 s a sentence (rough estimate for this computer)");
});
