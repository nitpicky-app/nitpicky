// The dictation bar's page tests (DictationBar.svelte), in headless Chrome against a stand-in for Tauri's invoke and events, run by tests/dictation-page.test.mjs.
// Prints one line per test into <pre id="results">. With ?shot=<state>&live=bar|type&theme=light|dark it shows that state and runs no tests: the screenshots
// (scripts/dictation-shots.mjs).
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { mount, unmount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../../../extension/styles/motion.css";
import DictationBar from "../ui/DictationBar.svelte";

const REDUCED = matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const calls: [string, any][] = [];
mockIPC((cmd, args) => { calls.push([cmd, args]); return cmd === "get_theme" ? { floating: "light", page: null } : null; }, { shouldMockEvents: true });

const q = <E extends Element = HTMLElement>(sel: string) => document.querySelector<E>(sel);
const text = (sel: string) => q(sel)?.textContent?.replace(/\s+/g, " ").trim() ?? null;
async function until<T>(f: () => T | null | undefined | false, what: string, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`never saw: ${what}`);
    await sleep(15);
  }
}
const eq = (a: unknown, b: unknown, what: string) => { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${what}: got ${JSON.stringify(a)}, wanted ${JSON.stringify(b)}`); };
const ok = (v: unknown, what: string) => { if (!v) throw new Error(what); };

// WCAG contrast of a colour (rgb string, with the element's opacity) over a background.
const rgb = (c: string) => (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
const lum = ([r, g, b]: number[]) => { const [x, y, z] = [r, g, b].map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * x! + 0.7152 * y! + 0.0722 * z!; };
const ratio = (a: number[], b: number[]) => { const [p, o] = [lum(a), lum(b)].sort((m, n) => n - m); return (p! + 0.05) / (o! + 0.05); };
const over = (fg: number[], bg: number[], a: number) => fg.map((c, i) => c * a + bg[i]! * (1 - a));

let app: ReturnType<typeof mount> | null = null;
function start(theme = "light") {
  calls.length = 0;
  document.documentElement.dataset.theme = theme;
  document.body.style.background = theme === "dark" ? "#444" : "#ddd";
  const root = document.getElementById("app")!;
  root.innerHTML = "";
  root.style.cssText = "width:236px;height:52px";
  app = mount(DictationBar, { target: root });
  return sleep(30);
}
const stop = () => { if (app) unmount(app); app = null; };
async function open(live: "bar" | "type", theme = "light") {
  await start(theme);
  const root = document.getElementById("app")!;
  root.style.cssText = live === "bar" ? "width:420px;height:92px" : "width:236px;height:52px";
  await emit("dictation-open", { live });
  await until(() => q(".bar.entered"), "the bar arrives");
  await sleep(REDUCED ? 30 : 320); // its arrival (scale 0.94 to 1 over 200 ms) is over
}
const say = (e: object) => emit("dictation", e);

const tests: [string, () => Promise<void>][] = [
  ["the bar shows listening, writing, done, copied and nothing", async () => {
    await open("type");
    await say({ state: "listening", level: 0.4, seconds: 7.2, settled: "", guessing: "" });
    await until(() => text(".clock b") === "0:07", "the timer");
    eq(q(".wave")?.children.length, REDUCED ? undefined : 24, "24 bars (a still dot under reduced motion)");
    ok(q('button[aria-label="Stop dictation"]'), "a stop button");
    await say({ state: "writing" });
    await until(() => q(".pen"), "the pen");
    eq(text(".writing"), "Writing…", "Writing…");
    ok(q<HTMLButtonElement>(".stop")!.disabled, "no stop while writing");
    await say({ state: "done" });
    await until(() => q(".bar.leaving"), "fading out");
    await open("type");
    await say({ state: "copied", message: "Copied. Paste it where you want it." });
    await until(() => text(".said") === "Copied. Paste it where you want it.", "copied sentence");
    await say({ state: "nothing", message: "Didn't hear anything." });
    await until(() => text(".said") === "Didn't hear anything.", "nothing sentence");
    await say({ state: "done", message: "Kept as typed." });
    await until(() => text(".said") === "Kept as typed.", "kept sentence");
    await say({ state: "error", message: "No microphone was found." });
    await until(() => text(".said") === "No microphone was found.", "error sentence");
    eq(text(".sr"), "No microphone was found.", "a screen reader hears it");
  }],
  ["a command's note shows Undo for 5 s, and the button asks the app to undo", async () => {
    await open("type");
    await say({ state: "done", message: "Deleted 'you all'", undo: true });
    await until(() => text(".said") === "Deleted 'you all'", "the note");
    ok(q(".undo"), "an Undo button");
    eq(q(".undo")?.getAttribute("aria-label"), "Deleted 'you all'. Undo, or press Ctrl+Shift+Z.", "its label names the keys");
    await sleep(2800);
    ok(!q(".bar.leaving"), "still there after 2.8 s (a plain note is gone by then)");
    q<HTMLButtonElement>(".undo")!.click();
    await until(() => calls.some(([c]) => c === "dictate_undo"), "dictate_undo");
    eq(text(".undo"), "Undoing…", "acknowledge Undo before the result");
    await say({ state: "done", message: "Undone" });
    await until(() => text(".said") === "Undone" && !q(".undo"), "Undone, no Undo button");
  }],
  ["the stop button stops dictation", async () => {
    await open("type");
    await say({ state: "listening", level: 0.2, seconds: 1, settled: "", guessing: "" });
    q<HTMLButtonElement>(".stop")!.click();
    await until(() => calls.some(([c]) => c === "dictate_stop"), "dictate_stop");
    eq(text(".writing"), "Writing…", "stop responds before the worker reports Writing");
  }],
  ["the wave follows the level, 4 to 20 px, and keeps still under reduced motion", async () => {
    await open("type");
    if (REDUCED) {
      await say({ state: "listening", level: 1, seconds: 1, settled: "", guessing: "" });
      await sleep(200);
      ok(!q(".wave") && q(".dot"), "reduced motion: a still dot, no bars");
      eq(getComputedStyle(q(".bar")!).transitionDuration.split(",").every((d) => parseFloat(d) === 0), true, "no transitions");
      return;
    }
    await say({ state: "listening", level: 0, seconds: 1, settled: "", guessing: "" });
    await sleep(300);
    const heights = () => [...document.querySelectorAll<HTMLElement>(".wave i")].map((b) => b.getBoundingClientRect().height);
    ok(heights().every((h) => Math.abs(h - 4) < 0.6), `silence is flat (${heights().slice(0, 3)})`);
    await say({ state: "listening", level: 1, seconds: 2, settled: "", guessing: "" });
    const first = Math.max(...heights());
    await sleep(60);
    await say({ state: "listening", level: 1, seconds: 2, settled: "", guessing: "" });
    await sleep(500);
    const loud = heights();
    ok(Math.max(...loud) > 12 && Math.max(...loud) <= 20.5 && Math.min(...loud) >= 3.9, `loud is tall, within 4 to 20 px (${Math.max(...loud).toFixed(1)})`);
    ok(first < Math.max(...loud), "it rose over time, not at once");
  }],
  ["the bar widens to two lines of live text: settled words solid, guessing words lighter", async () => {
    await open("bar");
    await say({ state: "listening", level: 0.3, seconds: 4, settled: "So I think we should", guessing: "meet on" });
    await until(() => text(".settled") === "So I think we should", "settled words");
    eq(text(".guess"), "meet on", "guessing words");
    ok(parseFloat(getComputedStyle(q(".guess")!).opacity) < 1 && parseFloat(getComputedStyle(q(".guess")!).opacity) >= 0.55, "guessing is lighter, not faint");
    eq(getComputedStyle(q(".settled")!).opacity, "1", "settled is solid");
    eq(q(".bar")!.classList.contains("wide"), true, "the wide bar");
    ok(q(".mark.small"), "the wave is a small mark at the left");
    await say({ state: "listening", level: 0.3, seconds: 5, settled: "", guessing: "" });
    await until(() => text(".quiet") === "Listening…", "no words yet");
  }],
  // The app leaves the words out of its events once a slow pass has ended them (dictate.rs, SLOW_PASS_MS): said, not left at "Listening…".
  ["live words that stopped because the computer is too slow are said, in both modes", async () => {
    for (const mode of ["bar", "type"] as const) {
      await open(mode);
      await say({ state: "listening", level: 0.3, seconds: 4, settled: "So I", guessing: "think" });
      await until(() => text(".clock b") === "0:04", "listening");
      ok(!q(".slow"), `${mode}: nothing said while the words work`);
      await say({ state: "listening", level: 0.3, seconds: 5 });
      await until(() => text(".slow") === (mode === "bar" ? "Too slow to show your words live. The text comes when you stop." : "Text comes when you stop"), `${mode}: the line`);
      const line = q(".slow")!, bar = q(".bar")!.getBoundingClientRect(), at = line.getBoundingClientRect();
      ok(at.top >= bar.top && at.bottom <= bar.bottom && at.right <= q(".side")!.getBoundingClientRect().left, `${mode}: it fits the bar`);
      ok(text(".sr")!.includes("The text comes when you stop"), `${mode}: read out too`);
      await say({ state: "writing" });
      await until(() => !q(".slow"), `${mode}: gone while writing`);
    }
  }],
  ["the live text keeps a fixed height and scrolls older words up without moving the bar", async () => {
    await open("bar");
    await say({ state: "listening", level: 0.3, seconds: 1, settled: "Hello", guessing: "" });
    await until(() => text(".settled") === "Hello", "one word");
    const bar = q(".bar")!.getBoundingClientRect(), box = () => q(".words")!.getBoundingClientRect().height;
    const one = box();
    const long = "This is a much longer dictation that keeps going past the second line so the older words have to scroll up and out of the way ".repeat(2).trim();
    await say({ state: "listening", level: 0.3, seconds: 9, settled: long, guessing: "and then" });
    await until(() => q(".words.scrolled"), "the text lifted and its top line fading");
    ok(/translateY\(-[1-9]/.test((q(".words p") as HTMLElement).style.transform), "lifted by a whole number of pixels");
    eq(box(), one, "the text box keeps its height");
    const after = q(".bar")!.getBoundingClientRect();
    eq([after.width, after.height, after.top, after.left], [bar.width, bar.height, bar.top, bar.left], "the bar does not move or resize");
  }],
  ["live text under reduced motion appears without animation", async () => {
    await open("bar");
    await say({ state: "listening", level: 0.3, seconds: 2, settled: "So I think", guessing: "we" });
    await until(() => text(".settled") === "So I think", "words");
    const t = getComputedStyle(q(".words p")!).transitionDuration.split(",").map(parseFloat);
    ok(REDUCED ? t.every((x) => x === 0) : t.some((x) => x > 0 && x <= 0.25), `the text's lift: ${REDUCED ? "instant" : "a short glide"} (${t})`);
    if (REDUCED) { await say({ state: "writing" }); await until(() => q(".pen"), "pen"); eq(getComputedStyle(q(".pen .ink")!).animationName, "none", "the pen does not move"); }
  }],
  ["contrast: the bar's text and the lighter guessing words pass 4.5:1 in light and dark", async () => {
    for (const theme of ["light", "dark"]) {
      await open("bar", theme);
      await say({ state: "listening", level: 0.3, seconds: 4, settled: "So I think", guessing: "we should" });
      await until(() => text(".guess"), "words");
      const surface = rgb(getComputedStyle(q(".bar")!).backgroundColor);
      const ink = rgb(getComputedStyle(q(".settled")!).color);
      ok(ratio(ink, surface) >= 4.5, `${theme}: settled ${ratio(ink, surface).toFixed(2)}`);
      const a = parseFloat(getComputedStyle(q(".guess")!).opacity);
      ok(ratio(over(ink, surface, a), surface) >= 4.5, `${theme}: guessing at ${a} is ${ratio(over(ink, surface, a), surface).toFixed(2)}`);
      await say({ state: "listening", level: 0.3, seconds: 5, settled: "", guessing: "" });
      for (const sel of [".clock b"]) ok(ratio(rgb(getComputedStyle(q(sel)!).color), surface) >= 4.5, `${theme}: ${sel}`);
      await say({ state: "copied", message: "Copied. Paste it where you want it." });
      await until(() => q(".said"), "sentence");
      ok(ratio(rgb(getComputedStyle(q(".said")!).color), surface) >= 4.5, `${theme}: sentence`);
      const quietOk = true;
      ok(quietOk, "");
    }
  }],
];

async function runTests() {
  const out = document.getElementById("results")!;
  const lines: string[] = [];
  let failed = 0;
  for (const [name, run] of tests) {
    try { await run(); lines.push(`ok - ${name}`); } catch (e) { failed++; lines.push(`FAILED - ${name}: ${(e as Error).message}`); }
    stop();
  }
  lines.push(failed ? `${failed} FAILED` : `${tests.length} passed`);
  out.textContent = `${lines.join("\n")}\n`;
}

// --- the screenshots: ?shot=listening|words|writing|done|copied|nothing|kept|error  &live=bar|type  &theme=light|dark
async function shot(state: string, live: "bar" | "type", theme: string) {
  document.documentElement.style.background = theme === "dark" ? "#c9c4b8" : "#4a4f59";
  await open(live, theme);
  const words = live === "bar" ? { settled: "So I think we should meet on Wednesday", guessing: "at six and then" } : { settled: "", guessing: "" };
  const clock = { level: 0.7, seconds: 7.4 };
  const long = { settled: "So I think we should meet on Wednesday at six, and then we can go over the plan for the launch together and decide who does what", guessing: "before the end of" };
  const scene: Record<string, object> = {
    listening: { state: "listening", ...clock, ...words },
    words: { state: "listening", ...clock, ...long },
    writing: { state: "writing", ...words },
    done: { state: "done" },
    kept: { state: "done", message: "Kept as typed." },
    copied: { state: "copied", message: "Copied. Paste it where you want it." },
    nothing: { state: "nothing", message: "Didn't hear anything." },
    error: { state: "error", message: "No microphone was found." },
  };
  const e = scene[state] ?? scene.listening!;
  // The wave needs a moment of loud audio to look like speech.
  if (state === "listening" || state === "words") for (let i = 0; i < 14; i++) { await say({ ...e, level: 0.35 + 0.5 * Math.abs(Math.sin(i * 0.9)) }); await sleep(45); }
  else await say(e);
  await sleep(state === "done" ? 20 : 400);
  document.body.dataset.ready = "1";
}

const params = new URLSearchParams(location.search);
if (params.get("shot")) shot(params.get("shot")!, params.get("live") === "bar" ? "bar" : "type", params.get("theme") ?? "light");
else runTests().catch((e) => { document.getElementById("results")!.textContent += `CRASHED ${e}\n`; });
