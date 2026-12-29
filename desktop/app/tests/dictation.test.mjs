// The dictation bar's logic (ui/dictationView.ts): the wave's spring, the timer, the live text's lift and the end sentences. Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { BARS, MAX_H, MIN_H, fresh, holdFor, lift, sentence, step, timer, ends } from "../ui/dictationView.ts";

const run = (bars, level, seconds, fps = 60) => {
  let t = 0;
  for (let i = 0; i < seconds * fps; i++, t += 1 / fps) bars = step(bars, level, 1 / fps, t);
  return bars;
};

test("silence is every bar at its smallest and still", () => {
  const bars = run(fresh(), 0, 1);
  assert.equal(bars.length, BARS);
  assert.ok(bars.every((b) => b.y === MIN_H && b.v === 0));
});

test("a loud voice lifts the bars smoothly within their limits, and they settle back", () => {
  let bars = fresh();
  const first = step(bars, 1, 1 / 60, 0);
  assert.ok(first.every((b) => b.y < MIN_H + 2), "the first frame moves only a little: a spring, not a jump");
  bars = run(bars, 1, 0.6);
  assert.ok(bars.every((b) => b.y >= MIN_H && b.y <= MAX_H));
  assert.ok(Math.max(...bars.map((b) => b.y)) > 14, "loud is tall");
  assert.ok(bars[BARS / 2].y > bars[0].y, "the middle bars lead the edges");
  bars = run(bars, 0, 1);
  assert.ok(bars.every((b) => b.y - MIN_H < 0.05), "and silence brings them back down");
});

test("a bar never moves far in one frame, even after a stall", () => {
  let bars = run(fresh(), 1, 0.5);
  const before = bars.map((b) => b.y);
  bars = step(bars, 0, 5, 3); // a window that was frozen for 5 s
  assert.ok(bars.every((b, i) => Math.abs(b.y - before[i]) < 6), "a stalled frame counts as 1/30 s, not 5 s");
});

test("the timer reads minutes and seconds", () => {
  assert.deepEqual([0, 7.9, 65, 120, 750, -3].map(timer), ["0:00", "0:07", "1:05", "2:00", "12:30", "0:00"]);
});

test("the live text is lifted only by what does not fit, in whole pixels", () => {
  assert.equal(lift(21, 42), 0);
  assert.equal(lift(42, 42), 0);
  assert.equal(lift(63, 42), 21);
  assert.equal(lift(63.4, 42), 21);
});

test("a note stays 2.5 s, a command's note with Undo 5 s, and a plain done goes at once", () => {
  assert.equal(holdFor({ state: "done" }), 0);
  assert.equal(holdFor({ state: "done", message: "Kept as typed." }), 2500);
  assert.equal(holdFor({ state: "done", message: "Deleted 'you all'", undo: true }), 5000);
  assert.equal(holdFor({ state: "copied", message: "Copied." }), 2500);
});

test("the end states say their sentence, and a plain done says nothing", () => {
  assert.equal(sentence({ state: "copied" }), "Copied. Paste it where you want it.");
  assert.equal(sentence({ state: "nothing" }), "Didn't hear anything.");
  assert.equal(sentence({ state: "done", message: "Kept as typed." }), "Kept as typed.");
  assert.equal(sentence({ state: "done" }), "");
  assert.equal(sentence({ state: "error", message: "No microphone was found." }), "No microphone was found.");
  assert.equal(sentence({ state: "listening", level: 0.3 }), "");
  assert.deepEqual(["listening", "writing", "done", "copied", "nothing", "error"].map((state) => ends({ state })), [false, false, true, true, true, true]);
});
