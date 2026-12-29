// The dictation bar's logic apart from its page (DictationBar.svelte), so node can test it: the sound wave's spring, the timer, and how the live text scrolls.

export const BARS = 24;
export const MIN_H = 4;
export const MAX_H = 20;

export type Bar = { y: number; v: number };

export const fresh = (n = BARS, min = MIN_H): Bar[] => Array.from({ length: n }, () => ({ y: min, v: 0 }));

// One frame of the wave (dt seconds, t the clock in seconds). Each bar is a spring (stiffness 260, a little under critical damping) pulled to a height between
// `min` and `max` that follows the mic `level` (0 to 1): louder is taller, the middle bars lead, and each bar has its own slow shimmer so the wave is not a
// block. Silence is every bar at `min`, still. The springs make it smooth: a sudden loud word lifts the bars over about a tenth of a second and they settle
// back the same way, never jumping.
export function step(bars: Bar[], level: number, dt: number, t: number, min = MIN_H, max = MAX_H): Bar[] {
  const L = Math.min(1, Math.max(0, level));
  const h = Math.min(dt, 1 / 30); // a stalled frame (a busy window) is not a jump
  return bars.map((b, i) => {
    const middle = 0.4 + 0.6 * Math.sin((Math.PI * (i + 0.5)) / bars.length);
    const shimmer = 0.6 + 0.4 * (0.5 + 0.5 * Math.sin(t * 5.1 + i * 1.9));
    const target = min + (max - min) * L * middle * shimmer;
    const a = 260 * (target - b.y) - 2 * 0.8 * Math.sqrt(260) * b.v;
    const v = b.v + a * h;
    const y = Math.min(max, Math.max(min, b.y + v * h));
    return { y, v: y === min && v < 0 || y === max && v > 0 ? 0 : v };
  });
}

// 0:07, 1:05, 12:30 (a dictation stops at 2:00).
export function timer(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

// How far the live text is lifted so its newest lines show: the text is `content` px tall in a box `box` px tall; a shorter text sits at the top, a taller one is lifted by
// the difference (the older lines go up and out). Rounded to whole pixels, so the lines never blur.
export function lift(content: number, box: number): number {
  return Math.max(0, Math.round(content - box));
}

// What the bar says for each last state (the copy is fixed by the spec; "Kept as typed." is the message the app sends).
export const SENTENCES: Record<string, string> = { copied: "Copied. Paste it where you want it.", nothing: "Didn't hear anything." };

// The live words ended for this dictation: a pass over the audio took more than 3 s (dictate.rs, SLOW_PASS_MS: a busy or slow computer, or a big speech model).
// The app then leaves the words out of its "listening" events; until then they are always there, if only as "".
export const SLOW = "Too slow to show your words live. The text comes when you stop.";
export const slow = (e: Ev) => e.state === "listening" && e.settled === undefined;

// The bar's state from the app's `dictation` event: what to show, and whether it is the end (the bar fades out).
export type Ev = { state: "listening" | "writing" | "done" | "copied" | "nothing" | "error"; level?: number; seconds?: number; message?: string; settled?: string; guessing?: string; undo?: boolean };
export const ends = (e: Ev) => e.state === "done" || e.state === "copied" || e.state === "nothing" || e.state === "error";

// How long an end state stays before the bar fades (ms): a plain done at once, a sentence long enough to read, and a command's note with Undo 5 s (Rust hides the
// window after the same time).
export const holdFor = (e: Ev) => (e.state === "done" && !e.message ? 0 : e.undo ? 5000 : 2500);

// A short sentence the end states show (a done with a message, such as "Kept as typed.", shows it too; a plain done shows nothing).
export function sentence(e: Ev): string {
  if (e.state === "copied" || e.state === "nothing") return e.message || SENTENCES[e.state]!;
  if (e.state === "error") return e.message || "Dictation didn't work.";
  if (e.state === "done") return e.message ?? "";
  return "";
}
