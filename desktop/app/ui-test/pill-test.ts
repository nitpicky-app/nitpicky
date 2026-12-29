// The pill's mic (Pill.svelte), in headless Chrome against a stand-in for Tauri's invoke and events, run by tests/pill-page.test.mjs.
// Prints one line per test into <pre id="results">. With ?shot=<name>&theme=light|dark it shows that state and runs no tests: the screenshots (scripts/dictation-shots.mjs).
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit, listen } from "@tauri-apps/api/event";
import { mount, unmount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../../../extension/styles/motion.css";
import Pill from "../ui/Pill.svelte";

const REDUCED = matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const calls: [string, any][] = [];
mockIPC((cmd, args) => { calls.push([cmd, args]); return null; }, { shouldMockEvents: true });
const called = (cmd: string) => calls.filter(([c]) => c === cmd);

const q = <E extends Element = HTMLElement>(sel: string) => document.querySelector<E>(sel);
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

const rgb = (c: string) => (c.match(/[\d.]+/g) ?? []).slice(0, 3).map(Number);
const lum = ([r, g, b]: number[]) => { const [x, y, z] = [r, g, b].map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * x! + 0.7152 * y! + 0.0722 * z!; };
const ratio = (a: number[], b: number[]) => { const [p, o] = [lum(a), lum(b)].sort((m, n) => n - m); return (p! + 0.05) / (o! + 0.05); };

// The window's widths at 100 %: place.rs Size (Compact 62, Full 96, and each plus the mic's 16).
let app: ReturnType<typeof mount> | null = null;
async function start(width: number, theme = "light") {
  calls.length = 0;
  document.documentElement.dataset.theme = theme;
  document.body.style.background = theme === "dark" ? "#444" : "#ddd";
  const root = document.getElementById("app")!;
  root.innerHTML = "";
  root.style.cssText = `width:${width}px;height:30px`;
  app = mount(Pill, { target: root });
  await sleep(30);
}
const stop = () => { if (app) unmount(app); app = null; };
const update = (fixes: number, suggestions = 0) =>
  emit("update", { items: [...Array(fixes).fill({ kind: "fix" }), ...Array(suggestions).fill({ kind: "clarity" })], status: "Done", typing: false });
const hover = (on: boolean) => document.documentElement.dispatchEvent(new MouseEvent(on ? "mouseenter" : "mouseleave"));
const micOn = (on: boolean) => emit("pill-mic", on);
const say = (e: object) => emit("dictation", e);

const tests: [string, () => Promise<void>][] = [
  ["the pill receives the last update after its listener is ready", async () => {
    const off = await listen("pill-ready", () => { void update(2); });
    try {
      await start(96);
      eq(q(".main")?.getAttribute("aria-label"), "2 suggestions", "initial count");
    } finally { off(); }
  }],
  ["checking is named only while the ring is shown", async () => {
    await start(62);
    await emit("update", { items: [], status: "Checking", typing: false });
    await sleep(25);
    const checking = () => q(".main")?.getAttribute("aria-label")?.includes("checking");
    ok(!checking(), "short check");
    await until(() => q(".mark.spinning"), "the ring");
    ok(checking(), "long check");
    await update(0);
    await until(() => !checking() && !q(".mark.spinning"), "finished");
  }],
  ["a rewrite whose panel is away shows how far it is at every size, and the count returns when it ends or the panel is back", async () => {
    const at = { part: 1, parts: 4, share: 0 };
    for (const width of [28, 62, 78, 96, 300]) {
      await start(width);
      await update(3);
      await emit("rewrite-progress", at);
      const shown = await until(() => q(".rewrite"), `the progress at ${width}`);
      ok(/…$/.test(shown.textContent!), `nothing written yet, no number: ${shown.textContent}`);
      eq(q(".main")!.getAttribute("aria-label"), "Rewriting: opens the rewrite", "its name before the first words");
      await emit("rewrite-share", 0.37);
      await until(() => /37%$/.test(shown.textContent!), "the percentage");
      const main = q(".main")!;
      ok(main.scrollWidth <= main.clientWidth + 1 && shown.getBoundingClientRect().width <= width, `it fits ${width}: ${shown.getBoundingClientRect().width}`);
      eq(main.getAttribute("aria-label"), "Rewriting, 37% done: opens the rewrite", "its name");
      await emit("panel-back", {});
      await until(() => !q(".rewrite"), "the count while the panel is open");
      await emit("panel-close", {});
      await until(() => q(".rewrite"), "the progress again");
      await emit("rewrite-progress", null);
      await until(() => !q(".rewrite"), "the count at the end");
      eq(main.getAttribute("aria-label")?.startsWith("3 suggestions"), true, "the count's name");
      stop();
    }
  }],
  ["at rest the pill has no mic, and the quiet dot stays a dot", async () => {
    await start(62);
    await update(0);
    await until(() => q(".mark"), "the dot");
    ok(!q(".mic"), "no mic at rest");
    eq(called("pill_hover").length, 0, "Rust isn't asked to grow it");
    // Rust says "no mic" (Dictation off, or the pointer isn't on the pill): the same.
    await micOn(false);
    await sleep(40);
    ok(!q(".mic") && q(".mark"), "still the dot");
  }],
  ["hover and focus tell Rust once per change, and the mic shows only when Rust has made room", async () => {
    await start(96);
    await update(3);
    await until(() => q(".counts b"), "the count");
    hover(true); hover(true);
    await until(() => called("pill_hover").length === 1, "told once");
    eq(called("pill_hover")[0]![1], { hovered: true }, "hovered");
    ok(!q(".mic"), "no mic until the window has grown");
    await micOn(true);
    const mic = await until(() => q<HTMLButtonElement>(".mic"), "the mic");
    eq(mic.getAttribute("aria-label"), "Dictate", "its name");
    ok(q(".main .counts b")?.textContent === "3", "the count stays");
    // Keyboard focus counts as hover: leaving the pointer does not tell Rust while focus stays.
    q<HTMLElement>(".main")!.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    hover(false);
    await sleep(40);
    eq(called("pill_hover").length, 1, "focus keeps it");
    q<HTMLElement>(".main")!.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    await until(() => called("pill_hover").length === 2, "told again");
    eq(called("pill_hover")[1]![1], { hovered: false }, "left");
    await micOn(false);
    await until(() => !q(".mic"), "the mic goes");
  }],
  ["the mic starts and stops dictation, and the pill shows the wave while listening", async () => {
    await start(112);
    await update(2);
    await micOn(true);
    (await until(() => q<HTMLButtonElement>(".mic"), "the mic")).click();
    eq(called("dictate_toggle").length, 1, "start");
    await Promise.resolve();
    eq(q(".mic")?.getAttribute("aria-label"), "Starting dictation", "loading before the first microphone event");
    await say({ state: "listening", level: 0.8, seconds: 1 });
    await until(() => q(".wave"), "the wave");
    eq(q(".mic")!.getAttribute("aria-label"), "Stop dictation", "stop");
    ok(!q(".main"), "the pill is the wave and the stop button");
    eq(q(".wave")!.children.length, 5, "five bars");
    const h = [...q(".wave")!.children].map((b) => b.getBoundingClientRect().height);
    if (REDUCED) ok(h.every((x) => x === 8), `still bars under reduced motion: ${h}`);
    else ok(h[2]! > h[0]! && h[2]! > 10, `the middle bar follows the level: ${h}`);
    q<HTMLButtonElement>(".mic")!.click();
    eq(called("dictate_toggle").length, 2, "stop");
    await say({ state: "writing" });
    await until(() => q<HTMLButtonElement>(".mic")?.disabled, "no stop while writing");
    eq(q(".mic")!.getAttribute("aria-label"), "Writing", "writing");
    q<HTMLButtonElement>(".mic")!.click();
    eq(called("dictate_toggle").length, 2, "a click while writing does nothing");
    await say({ state: "done" });
    await until(() => q(".main"), "the count again");
    await micOn(false);
    await until(() => !q(".mic"), "the mic is gone");
  }],
  ["in the chip (no room for a mic) a dictation leaves the pill as it was", async () => {
    await start(28);
    await update(4);
    await say({ state: "listening", level: 0.5 });
    await sleep(60);
    ok(q(".main") && !q(".wave") && !q(".mic"), "the chip stays the count");
  }],
  ["the counts fit the window made for them, with and without the mic", async () => {
    for (const [width, fixes, suggestions, mic] of [[62, 7, 0, false], [78, 7, 0, true], [96, 88, 12, false], [112, 88, 12, true], [78, 0, 0, true], [112, 3, 0, true]] as const) {
      await start(width);
      await update(fixes, suggestions);
      await sleep(40);
      await micOn(mic);
      await sleep(mic ? 40 : 10);
      const pill = q(".pill")!.getBoundingClientRect(), main = q(".main")!;
      ok(pill.width <= width + 0.5, `${width}px window, ${fixes}/${suggestions}${mic ? " with the mic" : ""}: the pill is ${pill.width}px wide`);
      ok(main.scrollWidth <= main.clientWidth + 1, `${width}px window: the count is cut off (${main.scrollWidth} > ${main.clientWidth})`);
      if (mic) { const m = q(".mic")!.getBoundingClientRect(); ok(m.right <= pill.right && m.left >= pill.left, "the mic is inside the pill"); }
      stop();
    }
  }],
  ["the whole pill takes the click (its padding and rim too, not just the count's text), at every size, with and without the mic", async () => {
    // Before the mic the pill was one button; the count's button must still fill it (the mic, when there, is the only other target).
    for (const [width, fixes, suggestions, mic] of [[62, 0, 0, false], [62, 1, 0, false], [96, 1, 0, false], [96, 3, 2, false], [28, 4, 0, false], [78, 1, 0, true], [112, 3, 2, true]] as const) {
      await start(width);
      await update(fixes, suggestions);
      await sleep(40);
      if (mic) await micOn(true);
      await sleep(40);
      const p = q(".pill")!.getBoundingClientRect(), what = `${width}px window, ${fixes}/${suggestions}${mic ? " with the mic" : ""}`;
      const centre = { x: p.left + p.width / 2, y: p.top + p.height / 2 };
      // The middle (the window's middle at the plain sizes), the inside of each end, and just inside the top and the bottom.
      const points: [string, number, number][] = [["the left end", p.left + 3, centre.y], ["the top", p.left + 14, p.top + 2], ["the bottom", p.left + 14, p.bottom - 2]];
      if (!mic) points.push(["the middle", centre.x, centre.y], ["the right end", p.right - 3, centre.y], ["the top at the middle", centre.x, p.top + 2]);
      for (const [name, x, y] of points) {
        const at = document.elementFromPoint(x, y);
        ok(at?.closest(".main"), `${what}: ${name} (${Math.round(x)}, ${Math.round(y)}) is ${at?.tagName}.${at?.className}, not the count's button`);
      }
      let clicked = 0;
      const off = await listen("pill-clicked", () => clicked++);
      (document.elementFromPoint(p.left + 3, centre.y)!.closest(".main") as HTMLElement).click();
      await until(() => clicked, "pill-clicked");
      off();
      stop();
    }
  }],
  ["the mic and the wave pass the contrast checks in both themes", async () => {
    for (const theme of ["light", "dark"]) {
      await start(112, theme);
      await update(2);
      await micOn(true);
      const mic = await until(() => q(".mic"), "the mic");
      const surface = rgb(getComputedStyle(q(".pill")!).backgroundColor);
      ok(ratio(rgb(getComputedStyle(mic).color), surface) >= 4.5, `${theme}: the mic's icon`);
      await say({ state: "listening", level: 0.5 });
      await until(() => q(".mic.listening"), "stop");
      ok(ratio(rgb(getComputedStyle(q(".mic")!).color), surface) >= 3, `${theme}: the stop icon (non-text, 3:1)`);
      ok(ratio(rgb(getComputedStyle(q(".wave i")!).backgroundColor), surface) >= 3, `${theme}: the bars`);
      await say({ state: "done" });
      stop();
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

// --- the screenshots: ?shot=rest|dot|hover|dot-hover|listening|writing  &theme=light|dark. The window sizes are place.rs's.
async function shot(name: string, theme: string) {
  document.documentElement.style.background = theme === "dark" ? "#c9c4b8" : "#4a4f59";
  const [width, fixes, suggestions, mic] = ({ rest: [96, 3, 1, false], dot: [62, 0, 0, false], hover: [112, 3, 1, true], "dot-hover": [78, 0, 0, true], listening: [112, 3, 1, true], writing: [112, 3, 1, true] } as Record<string, [number, number, number, boolean]>)[name]!;
  await start(width, theme);
  await update(fixes, suggestions);
  await sleep(60);
  if (mic) await micOn(true);
  if (name === "listening") for (let i = 0; i < 14; i++) { await say({ state: "listening", level: 0.3 + 0.6 * Math.abs(Math.sin(i * 0.9)) }); await sleep(45); }
  if (name === "writing") await say({ state: "writing" });
  await sleep(400);
  document.body.dataset.ready = "1";
}

const params = new URLSearchParams(location.search);
if (params.get("shot")) shot(params.get("shot")!, params.get("theme") ?? "light");
else runTests().catch((e) => { document.getElementById("results")!.textContent += `CRASHED ${e}\n`; });
