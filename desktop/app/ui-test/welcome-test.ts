// The setup window's page tests (Welcome.svelte), in headless Chrome against a stand-in for Tauri's invoke (@tauri-apps/api/mocks), as the
// popup's tests are (popup-test.ts). Run by tests/welcome-page.test.mjs (npm test). Prints one line per test into <pre id="results">.
// With ?shot=<screen> (and &theme=dark|light) it shows that screen with a fuller fixture and runs no tests: the screenshots
// (scripts/welcome-shots.mjs), which also ask `window.__fit()` whether anything is clipped at that window size.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { mount, unmount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../ui/scrollbars.css";
import "../../../extension/styles/motion.css";
import "../../../extension/styles/base.css";
import "../ui/welcome.css";
import { DICTATION } from "../ui/popupView";
import { defaults } from "../../../extension/lib/uses";
import Welcome from "../ui/Welcome.svelte";

const params = new URLSearchParams(location.search);
type Call = [string, any];
type Settings = Record<string, any>;
const rec = (a: any, b: any) => JSON.stringify(a) === JSON.stringify(b);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// --- the stand-in for the Rust side
const fresh = (): Settings => ({
  checkWriting: true, rewriteEnabled: true, dictation: { ...DICTATION }, readAloud: false,
  paused: false, never: ["slack.exe"], apps_on: [], boxes: [{ app: "outlook.exe", automation_id: "Body", class: "", name: "" }], check_new_apps: true,
  check_shortcut: "Ctrl+Alt+Enter", pause_shortcut: "Ctrl+Shift+Alt+Enter", accept_shortcut: "Alt+Enter", grammar_dir: "", model_dir: "",
  grammar_model: "standard", dialect: "us", dialect_note: false, rules: {},
});
const NO_12B = "its file isn't in C:\\nitpicky\\models";
const NOT_SET_UP = "its files aren't in C:\\nitpicky\\grammar";
const backend = {
  settings: fresh(), calls: [] as Call[], machine: null as any, missing: [] as [string, string][], statusDelay: 0, recent: "winword.exe" as string | null, refuse: "", notepad: "", starting: false,
  // What the folder picker does next: a sentence, null (cancelled) or an Error (a wrong folder).
  pick: "Added. Nitpicky can use it now." as string | null | Error,
  // The model download in progress: it arrives, or it fails with a sentence.
  finish: () => {}, fail: (_why: string) => {},
};
const names = (cmd: string) => backend.calls.filter(([c]) => c === cmd);
const last = (cmd: string) => names(cmd).at(-1)?.[1];
const closed = () => names("plugin:window|close").length;

mockWindows("welcome");
mockIPC((cmd, args: any) => {
  backend.calls.push([cmd, args]);
  switch (cmd) {
    case "dictation_models": return [{ id: "cohere-nano", role: "balanced", installed: !!names("dictation_model_get").length }];
    case "get_settings": if (backend.starting) throw "starting"; return structuredClone(backend.settings);
    case "save_settings":
      if (backend.refuse) throw backend.refuse;
      Object.assign(backend.settings, args.change);
      return [];
    case "status": return backend.statusDelay ? sleep(backend.statusDelay).then(() => ({ missing: backend.missing })) : { missing: backend.missing };
    case "machine_info": case "speed_test": return structuredClone(backend.machine);
    case "recent_app": return backend.recent;
    case "get_theme": return { floating: "light", page: null };
    case "pick_folder": {
      const r = backend.pick;
      if (r instanceof Error) throw r.message;
      if (r) backend.missing = [];
      return r;
    }
    case "model_get": return new Promise((done, fail) => { backend.finish = () => { backend.missing = []; done(null); }; backend.fail = fail; });
    case "model_cancel": backend.fail("The download was cancelled."); return null;
    case "open_notepad": if (backend.notepad) throw backend.notepad; return null;
    default: return null;
  }
}, { shouldMockEvents: true });

// --- the page
type Mounted = { root: HTMLElement; stop: () => void };
const SIZE = { width: 520, height: 560 };
// `at`: the window's size, as a window the system shrank to the work area is; `hash`: where the address starts (#step-3).
function start(over: Settings = {}, hash = "", at: { width: number; height: number } | null = SIZE): Mounted {
  // __missing and __starting are the stand-in's: what the status lists as unusable, and an app that hasn't started.
  const { __missing, __starting, __machine, __statusDelay, ...settings } = over;
  backend.machine = __machine ?? null;
  backend.settings = { ...fresh(), ...settings };
  backend.calls = [];
  backend.missing = __missing ?? [];
  backend.statusDelay = __statusDelay ?? 0;
  backend.refuse = "";
  backend.notepad = "";
  backend.starting = !!__starting;
  backend.recent = "winword.exe";
  backend.pick = "Added. Nitpicky can use it now.";
  history.replaceState(null, "", location.pathname + location.search + hash);
  const root = document.createElement("div");
  root.style.cssText = at ? `width:${at.width}px;height:${at.height}px;position:relative` : "height:100%";
  document.getElementById("app")!.append(root);
  const app = mount(Welcome, { target: root });
  return { root, stop: () => { unmount(app); root.remove(); } };
}
async function until<T>(f: () => T | null | undefined | false, what: string, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`never saw: ${what}`);
    await sleep(15);
  }
}
const q = <E extends Element = HTMLElement>(sel: string) => document.querySelector<E>(sel);
const qa = <E extends Element = HTMLElement>(sel: string) => [...document.querySelectorAll<E>(sel)];
const byText = <E extends Element = HTMLElement>(sel: string, text: string | RegExp) => qa<E>(sel).find((e) => (typeof text === "string" ? e.textContent?.trim() === text : text.test(e.textContent ?? ""))) ?? null;
const h1 = () => q("h1")?.textContent?.trim() ?? "";
const eyebrow = () => q(".eyebrow")?.textContent?.trim() ?? "";
const primary = () => q<HTMLButtonElement>("footer button.primary");
const footerText = () => qa("footer button").map((b) => b.textContent?.trim()).join(" | ");
const ready = () => until(() => (q("h1") || q(".muted")) && q("button.primary"), "the page");
// The step settles once its slide-in is over and the first poll has shown the settings.
const address = (n: number) => ["", "", "#step-2", "#step-3", "#step-4", "#step-5", "#models", "#files", "#preferences"][n];
const step = async (n: number) => {
  const title = ["Welcome to Nitpicky", "", "", "", "", "", "Choose a model", "Add its files", "Spelling and shortcuts"][n];
  await until(() => location.hash === address(n) && (title ? h1() === title : eyebrow() === `Step ${n} of 5`) && !q(".muted"), `step ${n}: ${h1()} / ${eyebrow()}`);
  await sleep(30);
};
async function click(sel: string | HTMLElement | (() => HTMLElement | null), what = String(sel)) {
  const el = await until(() => (typeof sel === "string" ? q(sel) : typeof sel === "function" ? sel() : sel), what);
  el.click();
  await sleep(20);
}
const press = (el: Element, init: KeyboardEventInit) => { const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }); el.dispatchEvent(e); return e; };
const next = (label = "Next") => click(() => byText("footer button", label), `the ${label} button`);
const back = () => click(() => byText("footer button", "Back"), "Back");
const eq = (a: unknown, b: unknown, what: string) => { if (!rec(a, b)) throw new Error(`${what}: got ${JSON.stringify(a)}, wanted ${JSON.stringify(b)}`); };
const ok = (v: unknown, what: string) => { if (!v) throw new Error(what); };
const rowOf = (name: string) => qa('[role="radio"]').find((e) => e.getAttribute("aria-label")?.startsWith(`${name}:`));
const row = (name: string) => until(() => qa('[role="radio"]').find((e) => e.getAttribute("aria-label")?.startsWith(`${name}:`)), `the ${name} row`);
const checked = () => qa('[role="radio"]').find((e) => e.getAttribute("aria-checked") === "true")?.getAttribute("aria-label")?.split(":")[0];
const lastChange = () => last("save_settings")?.change;

// --- how the page fits a window: nothing wider than the window, the buttons inside it, a long page scrolling in its own area
function fit(): string[] {
  const out: string[] = [];
  const win = q(".window")!.getBoundingClientRect();
  const main = q("main")!, mr = main.getBoundingClientRect();
  if (main.scrollWidth > main.clientWidth + 1) out.push(`the page is wider than its area (${main.scrollWidth} > ${main.clientWidth})`);
  const footer = q("footer")!.getBoundingClientRect();
  if (footer.bottom > win.bottom + 0.5 || footer.top < mr.bottom - 0.5) out.push(`the footer is off its place (${footer.top}-${footer.bottom} in ${win.bottom})`);
  for (const b of qa("footer button, header button")) {
    const r = b.getBoundingClientRect();
    if (r.left < win.left - 0.5 || r.right > win.right + 0.5 || r.top < win.top - 0.5 || r.bottom > win.bottom + 0.5) out.push(`${b.textContent?.trim() || b.getAttribute("aria-label")} is outside the window`);
    if (b.scrollWidth > b.clientWidth + 1) out.push(`${b.textContent?.trim()} is clipped`);
  }
  for (const e of qa("main h1, main .lead, main .eyebrow, main .panel, main .group, main small, main .note")) {
    const r = e.getBoundingClientRect();
    if (r.width && (r.right > mr.right + 0.5 || r.left < mr.left - 0.5)) out.push(`${e.className || e.tagName} sticks out of the area sideways`);
    if (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== "visible") out.push(`${e.className || e.tagName} is clipped`);
  }
  return out;
}
(window as any).__fit = fit;
// The page's text and buttons stay inside the area on every screen (the area may scroll). `scrolls`: whether the page needed it.
async function fitsEverywhere(sizes: { width: number; height: number }[]) {
  const seen: string[] = [];
  for (const size of sizes) {
    for (const [n, over] of [[0, {}], [2, {}], [3, {}], [4, {}], [5, {}], [6, {}], [7, {}], [8, {}], [7, { grammar_model: "12b" }]] as [number, Settings][]) {
      const m = start(n === 7 ? { ...over, __missing: [["12b", NO_12B], ["standard", NOT_SET_UP]] } : over, address(n), size);
      try {
        await ready();
        await sleep(350); // the slide-in
        const bad = fit();
        if (bad.length) seen.push(`${size.width}x${size.height}, ${n ? `step ${n}` : "welcome"}: ${bad.join("; ")}`);
        const main = q("main")!;
        if (n === 8) { await click(() => byText("button", /Apps, boxes and shortcuts/)); await sleep(500); const open = fit(); if (open.length) seen.push(`${size.width}x${size.height}, step 4 open: ${open.join("; ")}`); main.scrollTo({ top: 99999 }); await sleep(30); ok(q("footer")!.getBoundingClientRect().bottom <= size.height + 0.5, "the footer stays in the window while the area scrolls"); }
        if (n === 6) { await click(() => byText("button", /More test scores/)); await sleep(500); const open = fit(); if (open.length) seen.push(`${size.width}x${size.height}, step 1 more scores: ${open.join("; ")}`); }
      } finally {
        m.stop();
      }
    }
  }
  if (seen.length) throw new Error(seen.join("\n"));
}

// --- the tests
type Test = [string, () => Promise<void>, Settings?, string?];
const everyday: Test[] = [
  ["choose several uses, block an empty choice, and get just the selected models", async () => {
    await next("Get started");
    await step(2);
    eq(h1(), "What will you use Nitpicky for?", "question");
    eq(qa(".option .check:checked").map(el => el.closest<HTMLElement>("[data-use]")?.dataset.use), ["grammar"], "first pick");
    for (const card of defaults("desktop")) {
      const text = q(`[data-use="${card.use}"]`)?.textContent ?? "";
      ok(text.includes(card.name) && text.includes(String(card.ram)), card.title + " catalog");
    }
    eq(qa(".option .diagram").length, 4, "four diagrams");
    ok(qa(".option").every(el => el.querySelector(".badge svg") && !el.querySelector(".desc") && (el.querySelector(".sr")?.textContent?.length ?? 0) > 40), "an icon each, and the description only for screen readers");
    ok(qa(".option").every(el => el.textContent?.includes("when used")), "RAM when used");
    await click('[data-use="grammar"] input');
    ok(primary()?.disabled, "no picks");
    await click('[data-use="dictation"] input');
    await click('[data-use="read"] input');
    await next(); await step(3);
    eq(qa(".model-row").map(el => el.dataset.use), ["dictation", "read"], "only picked uses");
    ok(!q('[role="radio"]') && !q(".grammar") && !q(".try-it"), "no other setup");
    ok(q(".totals")?.textContent?.includes("when used"), "total RAM");
    eq(names("dictation_model_get").length, 0, "no download on opening");
    await click('[data-use="dictation"] button');
    eq(last("dictation_model_get"), { id: "cohere-nano" }, "only the default");
    await next(); await step(4);
    eq(qa(".trial").map(el => el.dataset.use), ["dictation", "read"], "picked tries");
    ok(!backend.settings.checkWriting && !backend.settings.rewriteEnabled && backend.settings.dictation.on && backend.settings.readAloud, "independent uses");
    await next(); await step(5);
    ok(!q(".finish")?.textContent?.includes("Alt+Enter") && q(".finish")?.textContent?.includes("Ctrl+Shift+Space"), "only applicable shortcuts");
  }],
  ["a card's model chooser opens when ticked, picking a model keeps the card ticked, and the choice is what is saved, planned and asked for", async () => {
    await next("Get started");
    await step(2);
    const radios = (use: string) => qa<HTMLInputElement>(`[data-use="${use}"] .chooser input[type="radio"]`);
    const chooser = (use: string) => q(`[data-use="${use}"] .chooser`)!;
    const open = (use: string) => chooser(use).classList.contains("open") && !(chooser(use) as any).inert;
    const radio = (use: string, id: string) => radios(use).find(r => r.value === id)!;
    eq(qa(".chooser").length, 2, "only grammar and rewrite have more than one model here");
    eq(radios("grammar").map(r => r.value), ["standard", "light", "thorough", "12b"], "every grammar model the desktop has, the recommended one first");
    eq(radios("rewrite").map(r => r.value), ["2b", "4b"], "every rewriter (the 1.7B was dropped)");
    ok(open("grammar") && !open("rewrite") && (chooser("rewrite") as any).inert, "only the ticked card's chooser is open");
    eq(q('[data-use="grammar"] [role="radiogroup"]')?.getAttribute("aria-label"), "Model for Fix my writing", "the group's name");
    eq(qa('[data-use="grammar"] .tag').map(t => t.closest(".row")?.querySelector("input")?.value), ["standard"], "Standard is the recommended one");
    ok(qa('[data-use="grammar"] .row').every(r => /\d+(\.\d)? (MB|GB).*[\d.]+ GB when used/.test(r.textContent ?? "")), "size and memory on every row");
    ok(radios("grammar").every(r => !r.closest("label.face")), "the radios are not inside the card's label");
    await click('[data-use="rewrite"] input');
    ok(open("rewrite") && q<HTMLInputElement>('[data-use="rewrite"] .check')!.checked, "ticking the card opens its chooser");
    const memoryCells = qa('.chooser.open [id^="mem-"] .chip');
    const edges = memoryCells.map(cell => Math.round(cell.getBoundingClientRect().right));
    ok(memoryCells.length === 6 && new Set(edges).size === 1, "both model lists share a memory column");
    const unknown = q('#mem-rewrite-4b .chip')!;
    ok(unknown.title === "memory not measured" && unknown.textContent?.includes("—"), "unmeasured memory has a dash and a tooltip");
    await click(radio("grammar", "thorough"));
    await click(radio("rewrite", "4b"));
    ok(q<HTMLInputElement>('[data-use="grammar"] .check')!.checked && q<HTMLInputElement>('[data-use="rewrite"] .check')!.checked, "picking a model keeps both cards ticked");
    ok(/Thorough/.test(q('[data-use="grammar"] .model')?.textContent ?? "") && /1\.9 GB/.test(q('[data-use="grammar"] .cost')?.textContent ?? ""), "the card shows Thorough and its size");
    ok(/4B/.test(q('[data-use="rewrite"] .model')?.textContent ?? "") && /memory not measured/.test(q('[data-use="rewrite"] .cost')?.textContent ?? ""), "and the 4B, with its memory not made up");
    await next(); await step(3);
    eq([lastChange()?.grammar_model, lastChange()?.rewriter], ["thorough", "4b"], "the choices are saved");
    eq(qa(".model-row").map(r => [r.querySelector(".info b")?.textContent, r.querySelector(".info .chip")?.textContent]), [["Fix my writing: Thorough", "Download: 1.9 GB"], ["Rewrite on request: Nitpicky Rewriter 4B", "Download: 4.5 GB"]], "the plan's rows");
    ok(/5\.3 GB when used together/.test(q(".totals")?.textContent ?? "") && /memory of Nitpicky Rewriter 4B hasn't been measured/.test(document.body.textContent ?? ""), "the total says what it leaves out");
    await click(() => byText('[data-use="grammar"] button', "Choose folder"));
    eq(last("pick_folder"), { gguf: false }, "the Thorough folder asked for");
    await click(() => byText('[data-use="rewrite"] button', "Choose folder"));
    eq(last("pick_folder"), { gguf: false, rewriter: true }, "the rewriter folder asked for");
    await back(); await step(2);
    ok(radio("grammar", "thorough").checked && radio("rewrite", "4b").checked, "going back keeps the choices");
    await click(radio("grammar", "12b"));
    backend.missing = [["12b", NO_12B], ["standard", NOT_SET_UP]];
    await next(); await step(3);
    eq(lastChange()?.grammar_model, "12b", "the 12B saved");
    await click(() => byText('[data-use="grammar"] button', "Choose folder"));
    eq(last("pick_folder"), { gguf: true }, "the 12B's file asked for");
    await back(); await step(2);
    await click('[data-use="rewrite"] input');
    const folded = () => getComputedStyle(chooser("rewrite")).visibility === "hidden" && chooser("rewrite").getBoundingClientRect().height < 1;
    for (let i = 0; i < 40 && !folded(); i++) await sleep(50);  // a 200 ms fold, longer on a busy machine
    ok(!open("rewrite") && folded(), "unticking closes the chooser and takes it out of reach");
    await click('[data-use="rewrite"] input');
    ok(open("rewrite") && radio("rewrite", "4b").checked, "ticking it again keeps the choice");
  }, { __missing: [["thorough", NOT_SET_UP], ["12b", NO_12B], ["standard", NOT_SET_UP]] }],
  ["a model this computer may struggle to hold has a quiet note, and is still offered", async () => {
    await step(2);
    const notes = (id: string) => q(`[data-use="grammar"] input[value="${id}"]`)?.closest(".row")?.querySelector(".warn")?.textContent ?? "";
    eq(notes("thorough"), "Needs about 5.3 GB of memory; this computer has 6 GB.", "Thorough");
    eq(notes("12b"), "Needs about 9 GB of memory; this computer has 6 GB.", "the 12B");
    eq([notes("light"), notes("standard")], ["", ""], "the small ones have none");
    eq(qa('[data-use="grammar"] .chooser input[type="radio"]').length, 4, "nothing is hidden");
    eq(qa('[data-use="grammar"] .tag').map(t => t.closest(".row")?.querySelector("input")?.value), ["light"], "Light is the recommended one under 8 GB");
    ok(q<HTMLInputElement>('[data-use="grammar"] input[value="light"]')!.checked, "and is picked");
  }, { __machine: { machine: { ramGb: 6 } } }, "#step-2"],
  ["under 8 GB, writing alone gets the small default", async () => {
    await step(2);
    ok(q('[data-use="grammar"]')?.textContent?.includes("Light"), "small model");
    await next(); await step(3);
    eq(qa(".model-row").length, 1, "one model");
    eq(backend.settings.grammar_model, "light", "Light saved");
    eq(names("dictation_model_get").length, 0, "no speech model");
  }, { __machine: { machine: {ramGb: 6} } }, "#step-2"],

  ["the first page welcomes: wordmark, close button, what it does, the progress, and one button", async () => {
    await step(0);
    ok(q('header svg[aria-label="Nitpicky"]'), "the wordmark");
    ok(q('header button[aria-label="Close"]'), "the close button");
    ok(!q('header button[aria-label="Minimize"]'), "no minimize button: the installer's window has none");
    ok(q("img")?.getAttribute("src"), "the logo");
    ok(/runs on this computer and leaves your style alone\. It can also rewrite a sentence/.test(q(".lead")?.textContent ?? ""), "the lead");
    eq(qa(".uses li b").map(e => e.textContent), ["Fix my writing", "Rewrite on request", "Dictation", "Read aloud"], "the four uses, titled");
    ok(qa(".uses li").every(li => li.querySelector(".badge svg") && (li.querySelector(".text span")?.textContent?.length ?? 0) > 10), "each with an icon and a plain line");
    eq(eyebrow(), "Step 1 of 5", "the first step");
    eq(footerText(), "Get started", "one button, no Back");
    eq(qa(".dots li").length, 5, "all steps");
  }],
  ["Get started opens step 2 with Back to the welcome, 'Step 2 of 5' and the dots", async () => {
    await next("Get started");
    await step(2);
    eq(h1(), "What will you use Nitpicky for?", "the title");
    eq(qa(".dots li").length, 5, "five dots");
    eq(q(".dots")?.getAttribute("aria-label"), "Step 2 of 5", "the dots' label");
    ok(q(".dots li.on") && qa(".dots li").indexOf(q(".dots li.on")!) === 1, "the second dot is the current one");
    eq(footerText(), "Back | Next", "Back and one primary button");
    await back();
    await step(0);
    eq(eyebrow(), "Step 1 of 5", "the welcome is first");
  }],
  ["each model row shows its estimate for this computer, the compare line sits under the list with the hardware note, and Test again runs the test", async () => {
    await step(6);
    const here = (name: string) => rowOf(name)?.querySelector(".here")?.textContent ?? "";
    await until(() => here("Standard"), "Standard's estimate");
    eq(here("Light"), "About 0.09 s a sentence (estimate for this computer)", "Light, 1.4x our time (our clock 3.7 GHz against 2.9, and 10% more)");
    eq(here("Standard"), "About 0.27 s a sentence (estimate for this computer)", "Standard");
    eq(here("Thorough"), "About 0.38 s a sentence (estimate for this computer)", "Thorough");
    eq(here("12B"), "About 7 s a sentence (estimate for this computer)", "the 12B, by memory speed");
    eq([...(rowOf("Standard")?.querySelectorAll(".nums > span") ?? [])].map((e) => e.textContent!.replace(/\s+/g, " ").trim()).at(-1), "Speed 0.27 s", "the Speed number is this computer's");
    eq(q("#speed-compare")?.textContent, "Your computer: Intel Core i5-8250U, 4 cores, 2.9 GHz, 8 GB DDR4-2400. Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H.", "the compare line");
    ok(/Core Ultra 9 computer/.test(q(".note.key")?.textContent ?? ""), "the hardware note stays");
    eq(names("speed_test").length, 0, "no test asked for yet");
    await click(() => byText("button", "Test again"), "Test again");
    await until(() => names("speed_test").length === 1, "the test asked for");
  }, { __machine: { machine: { cpu: "Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", cores: 4, threads: 8, baseMhz: 2900, ramGb: 7.9, memType: "DDR4", memMhz: 2400 }, bench: null, cards: [], timings: {} } }, "#models"],
  ["without any machine details the rows keep the times from our machine, and there is no compare line", async () => {
    await step(6);
    ok(!q(".here") && !q("#speed-compare"), "nothing about this computer");
    eq([...(rowOf("Standard")?.querySelectorAll(".nums > span") ?? [])].map((e) => e.textContent!.replace(/\s+/g, " ").trim()).at(-1), "Speed 0.14 s", "Standard's own time");
  }, {}, "#models"],
  ["Settings lists the four models with the saved one chosen, each with its numbers, and more test scores behind a link", async () => {
    await step(6);
    eq(qa('[role="radio"]').map((e) => e.getAttribute("aria-label")), ["Light: Smaller", "Standard: Recommended", "Thorough: Best for essays", "12B: Most accurate, slow"], "the models");
    eq(checked(), "Standard", "the saved model");
    const nums = (name: string) => [...(rowOf(name)?.querySelectorAll(".nums > span") ?? [])].map((e) => e.textContent!.replace(/\s+/g, " ").trim());
    eq(nums("Light"), ["Accuracy 51.57", "Memory 0.7 GB", "Download 349 MB", "Speed 0.08 s"], "Light's numbers");
    eq(nums("Standard"), ["Accuracy 57.46", "Memory 2.9 GB", "Download 1.1 GB", "Speed 0.14 s"], "Standard's numbers");
    eq(nums("Thorough"), ["Accuracy 57.18", "Memory 5.3 GB", "Download 1.9 GB", "Speed 0.23 s"], "Thorough's numbers");
    eq(nums("12B"), ["Accuracy 57.99", "Memory 9 GB", "Download 7.4 GB", "Speed 1.9 s"], "the 12B's numbers");
    eq(qa(".legend b").map((e) => e.textContent), ["Accuracy", "Memory", "Download", "Speed"], "the legend");
    ok(/everyday mistakes/.test(q(".legend")?.textContent ?? "") && /out of 100/.test(q(".note.key")?.textContent ?? ""), "the accuracy is named and explained");
    ok(!/Compare the models/.test(q("main")?.textContent ?? ""), "no Compare the models");
    for (const r of qa('[role="radio"]')) ok((r.querySelector(".text small")?.textContent ?? "").length <= 60, `one short line (${r.textContent})`);
    const more = await until(() => byText("button.toggle", /More test scores/), "the More test scores link");
    eq(more.getAttribute("aria-expanded"), "false", "closed at first");
    await click(() => more);
    eq(more.getAttribute("aria-expanded"), "true", "open");
    const text = q('section[aria-label="Standard, numbers"]')?.textContent ?? "";
    ok(/72\.1/.test(text), `Standard's test scores (${text})`);
    ok(/71\.2/.test(q('section[aria-label="Light, numbers"]')?.textContent ?? ""), "Light's BEA-2019 score");
    ok(/Core Ultra 9 computer/.test(q(".note.key")?.textContent ?? "") && !/laptop/i.test(q("main")?.textContent ?? ""), "the hardware note says computer");
  }, {}, "#models"],
  ["choosing a model saves it: a click, Enter and Space; the chosen one again saves again; arrow keys choose nothing", async () => {
    await step(6);
    await click(await row("Light"));
    eq(lastChange(), { grammar_model: "light" }, "click");
    eq(checked(), "Light", "Light is chosen");
    press(await row("12B"), { key: "Enter" });
    await until(() => lastChange()?.grammar_model === "12b", "Enter");
    await until(() => !q('[aria-disabled="true"]'), "the save to end");
    press(await row("Thorough"), { key: " " });
    await until(() => lastChange()?.grammar_model === "thorough", "Space");
    await until(() => !q('[aria-disabled="true"]'), "the save to end");
    const before = names("save_settings").length;
    await click(await row("Thorough"));
    await until(() => names("save_settings").length === before + 1, "the chosen one again saved again");
    press(await row("Thorough"), { key: "ArrowDown" });
    press(await row("Thorough"), { key: "ArrowUp" });
    await sleep(60);
    eq(names("save_settings").length, before + 1, "arrow keys saved nothing");
    eq(backend.settings.grammar_model, "thorough", "the setting");
  }, {}, "#models"],
  ["a refused choice says why and the page shows what is saved", async () => {
    await step(6);
    backend.refuse = "That model can't start.";
    await click(await row("Light"));
    await until(() => q('[role="alert"]')?.textContent === "That model can't start.", "the refusal");
    eq(backend.settings.grammar_model, "standard", "nothing was saved");
    await until(() => checked() === "Standard", "the saved model is shown again");
  }, {}, "#models"],
  ["a model whose files are missing says so, and that Standard is used until they are", async () => {
    await step(6);
    await click(await row("Thorough"));
    await until(() => /Not set up: its files aren't in C:\\nitpicky\\grammar\. Standard is used until it is\./.test(q(".why")?.textContent ?? ""), "the not-set-up line");
    eq(qa(".why").length, 1, "only the chosen model's line (the others' files are there)");
    ok(/^Thorough: Best for essays\. Not set up: its files aren't in/.test(rowOf("Thorough")?.getAttribute("aria-label") ?? ""), "a screen reader hears why it is unavailable");
    eq(rowOf("Light")?.getAttribute("aria-label"), "Light: Smaller", "a model that is set up keeps its short name");
  }, { __missing: [["thorough", NOT_SET_UP]] }, "#models"],
  ["model files with the files missing: Choose the folder is the one button, Skip goes on, the folder picker saves and the page turns to Next", async () => {
    await step(6);
    await next();
    await step(7);
    eq(h1(), "Add its files", "the title");
    ok(/Download Standard, or choose the folder that holds its files\./.test(q(".lead")?.textContent ?? ""), "the lead names the model");
    ok(/Not set up: its files aren't in C:\\nitpicky\\grammar\./.test(q(".state")?.textContent ?? ""), "why it isn't set up");
    eq(q(".state")?.getAttribute("data-state"), "missing", "state");
    eq(footerText(), "Back | Skip | Choose the Standard folder", "Back, Skip and the one primary button");
    await click(() => byText("footer button", "Choose the Standard folder"));
    await until(() => q(".status")?.textContent === "Added. Nitpicky can use it now.", "the picker's answer");
    eq(last("pick_folder"), { gguf: false }, "the grammar folder asked for");
    await until(() => footerText() === "Back | Next", `the page turned to Next (${footerText()})`);
    eq(q(".state")?.getAttribute("data-state"), "ready", "state");
    ok(/files are in place/.test(q(".state")?.textContent ?? ""), "the files are in place");
    await next();
    await step(8);
  }, { __missing: [["standard", NOT_SET_UP]] }, "#models"],
  ["model files never shows the files as in place while the status is still on its way", async () => {
    // The settings arrive first, the list of what is missing a moment later: a page that showed the settings alone would say 'ready' and enable Next.
    const seen = new Set<string>();
    const watch = setInterval(() => { const s = q(".state")?.getAttribute("data-state"); if (s) seen.add(s); if (/^Next$/.test(footerText().split(" | ").at(-1) ?? "")) seen.add("next"); }, 4);
    await step(7);
    await until(() => q(".state")?.getAttribute("data-state") === "missing", "the missing state");
    await sleep(60);
    clearInterval(watch);
    eq([...seen].sort(), ["missing"], "every state the page showed");
  }, { __missing: [["standard", NOT_SET_UP]], __statusDelay: 150 }, "#files"],
  ["model files: a cancelled picker changes nothing, a wrong folder says what it lacks, and Skip opens preferences", async () => {
    await step(7);
    backend.pick = null;
    await click(() => byText("footer button", "Choose the Standard folder"));
    await sleep(60);
    eq(q(".status")?.textContent, "", "nothing said after a cancel");
    backend.pick = new Error("That folder can't be used: tagger.onnx isn't in D:\\x.");
    await click(() => byText("footer button", "Choose the Standard folder"));
    await until(() => q(".status")?.textContent === "That folder can't be used: tagger.onnx isn't in D:\\x.", "the wrong folder's line");
    eq(footerText(), "Back | Skip | Choose the Standard folder", "still not set up");
    await click(() => byText("footer button", "Skip"));
    await step(8);
    await back();
    await step(7);
  }, { __missing: [["standard", NOT_SET_UP]] }, "#files"],
  ["model files with the files in place: no Skip, Next goes on, and another folder can still be chosen (Settings' Change model folder comes here)", async () => {
    await step(7);
    eq(footerText(), "Back | Next", "Back and Next");
    eq(q(".state")?.getAttribute("data-state"), "ready", "state");
    await click(() => byText("main button", "Choose a different folder"));
    await until(() => last("pick_folder") !== undefined, "the picker");
    eq(last("pick_folder"), { gguf: false }, "the grammar folder asked for");
    await next();
    await step(8);
  }, {}, "#files"],
  ["model files for the 12B asks for its file's folder, and for Standard's as a second button; the picker is asked for each", async () => {
    await step(7);
    ok(/Download 12B, or choose the folder that holds its files\./.test(q(".lead")?.textContent ?? ""), "the lead");
    ok(/The 12B also needs Standard's files\./.test(q(".note")?.textContent ?? ""), "the note");
    await click(() => byText("footer button", "Choose the 12B folder"));
    await until(() => last("pick_folder") !== undefined, "the picker");
    eq(last("pick_folder"), { gguf: true }, "the 12B's file");
  }, { grammar_model: "12b", __missing: [["12b", NO_12B], ["standard", NOT_SET_UP]] }, "#files"],
  ["model files for the 12B with Standard's files missing offers Standard's folder too", async () => {
    await step(7);
    await click(() => byText("button", "Choose the Standard model folder too"));
    await until(() => last("pick_folder")?.gguf === false, "Standard's folder asked for");
  }, { grammar_model: "12b", __missing: [["12b", NO_12B], ["standard", NOT_SET_UP]] }, "#files"],
  ["step 4 gives the sentence, opens Notepad and says what to expect; a failed open shows why", async () => {
    await step(4);
    eq(h1(), "Try it", "the title");
    eq(q(".sample")?.textContent, "She go to school every day.", "the sentence");
    ok(/Accept/.test(q(".trial .step")?.textContent ?? "") && qa(".trial p").length === 1 && !q(".note"), "one instruction, and no note while the model is ready: " + qa(".trial p, .note").map(e => e.className + "=" + e.textContent).join("; "));
    await click(() => byText("main button", "Open Notepad"));
    await until(() => last("open_notepad") !== undefined, "open_notepad");
    backend.notepad = "Notepad couldn't be opened.";
    await click(() => byText("main button", "Open Notepad"));
    await until(() => q('[role="alert"]')?.textContent === "Notepad couldn't be opened.", "the failure");
    eq(footerText(), "Back | Next", "Back and Next");
  }, {}, "#step-4"],
  ["step 4 without a model says Nitpicky can't check yet", async () => {
    await step(4);
    await until(() => /can't check anything until it has a model/.test(q(".note")?.textContent ?? ""), "the note");
  }, { __missing: [["standard", NOT_SET_UP]] }, "#step-4"],
  ["Settings: the spelling choice saves, and the apps, boxes and shortcuts are behind a link", async () => {
    await step(8);
    eq(h1(), "Spelling and shortcuts", "the title");
    await click("#dialect-uk");
    await until(() => lastChange()?.dialect === "uk", "the dialect saved");
    const more = await until(() => byText("button.toggle", /Apps, boxes and shortcuts/), "the link");
    eq(more.getAttribute("aria-expanded"), "false", "closed at first");
    await click(() => more);
    eq(more.getAttribute("aria-expanded"), "true", "open");
    await click('[aria-label="Check Slack"]');
    await until(() => rec(lastChange()?.never, []) && rec(lastChange()?.apps_on, ["slack.exe"]), "an app turned on");
    await click(() => byText("button", "Add Word"));
    await until(() => (lastChange()?.never ?? []).includes("winword.exe") || (lastChange()?.apps_on ?? []).includes("winword.exe"), "the last app added");
    await click(() => byText("button", "Check again"));
    await until(() => rec(lastChange()?.boxes, []), "a box checked again");
    const field = await until(() => q<HTMLInputElement>("input.keys"), "a shortcut field");
    press(field, { key: "k", code: "KeyK", ctrlKey: true, altKey: true });
    await until(() => lastChange()?.check_shortcut === "Ctrl+Alt+K", "a shortcut saved");
  }, {}, "#preferences"],
  ["step 5 with a model: 'Nitpicky is ready', the tray and Finish, which saves and closes the window", async () => {
    await step(5);
    eq(h1(), "Nitpicky is ready", "the title");
    ok(/Ctrl\+Alt\+Enter checks now/.test(q(".finish")?.textContent ?? "") && q(".big svg"), "what to do now, under a check");
    ok(/lives in the tray, by the clock/.test(q(".tray")?.textContent ?? "") && q(".tray .art img") && q(".tray .art svg"), "the tray drawing and its line");
    eq(footerText(), "Back | Finish", "Back and Finish");
    ok(!closed(), "still open");
    await next("Finish");
    await until(() => closed() === 1, "the window closing");
    eq(last("save_settings"), { change: {} }, "saved what is shown");
  }, {}, "#step-5"],
  ["step 5 without a model says 'Some models still need to be added' and links back to the choice", async () => {
    await step(5);
    eq(h1(), "Some models still need to be added", "the title");
    ok(/can't check until it has a model/.test(q(".finish")?.textContent ?? "") && /Still to add/.test(q(".finish .state")?.textContent ?? ""), "the line and the clock");
    await click(() => byText("button.link", "Add Standard"));
    await step(3);
  }, { __missing: [["standard", NOT_SET_UP]] }, "#step-5"],
  ["Finish with a refused save shows why and keeps the window open; before the app started it closes anyway", async () => {
    await step(5);
    backend.refuse = "The settings file is read-only.";
    await next("Finish");
    await until(() => q('[role="alert"]')?.textContent === "The settings file is read-only.", "the refusal");
    eq(closed(), 0, "not closed");
    eq(primary()?.disabled, false, "Finish can be pressed again");
    backend.refuse = "";
    await next("Finish");
    await until(() => closed() === 1, "closed after a good save");
  }, {}, "#step-5"],
  ["Finish while the app is still starting closes (closing saves the defaults)", async () => {
    backend.refuse = "Nitpicky is still starting.";
    ok(q(".muted")?.textContent?.includes("Nitpicky is starting"), "the starting line");
    await next("Finish");
    await until(() => closed() === 1, "closed");
  }, { __starting: true }, "#step-5"],
  ["the close button closes the window", async () => {
    await click('header button[aria-label="Close"]');
    await until(() => closed() === 1, "close");
  }],
  ["Back walks the steps down, and the address follows", async () => {
    await step(5);
    await back();
    await step(4);
    await back();
    await step(3);
    await back();
    await step(2);
    await back();
    await step(0);
    eq(location.hash, "", "the welcome has no address");
  }, {}, "#step-5"],
  ["the address moves the page, as the extension's setup does", async () => {
    await step(0);
    location.hash = "#step-3";
    await step(3);
    location.hash = "#step-9";
    await until(() => h1() === "Welcome to Nitpicky", "the welcome for an address that is none");
  }],
  ["the settings changing elsewhere (the popup's Get models) update the page", async () => {
    await step(7);
    eq(footerText(), "Back | Skip | Choose the Standard folder", "not set up");
    backend.missing = [];
    backend.settings.grammar_model = "light";
    await emit("settings-changed");
    await until(() => footerText() === "Back | Next" && /Light's files/.test(q(".lead")?.textContent ?? ""), "the page turned to Light, set up");
  }, { __missing: [["standard", NOT_SET_UP]] }, "#files"],
  ["the heading takes focus on each step, for the keyboard", async () => {
    await step(0);
    await next("Get started");
    await step(2);
    await until(() => document.activeElement === q("h1"), "the heading focused");
  }],
  ["the window's face loads, and Dark takes the dark tokens", async () => {
    await step(0);
    // tokens.css names the face by a path only the extension serves (it fails here, and in the app); welcome.css's own comes after it and wins.
    await document.fonts.load('16px "Nitpicky UI"').catch(() => {});
    ok([...document.fonts].some((f) => f.family.includes("Nitpicky UI") && f.status === "loaded"), "Nitpicky UI loaded");
    try {
      document.documentElement.dataset.theme = "dark";
      eq(getComputedStyle(q(".window")!).backgroundColor, "rgb(28, 26, 22)", "the dark page colour");
      eq(getComputedStyle(q("footer button.primary")!).backgroundColor, "rgb(127, 182, 194)", "the dark primary button");
      document.documentElement.dataset.theme = "light";
      eq(getComputedStyle(q(".window")!).backgroundColor, "rgb(255, 250, 240)", "the light page colour");
    } finally {
      delete document.documentElement.dataset.theme;
    }
  }],
  ["every page fits the window at 520x560, 400x480 and the smallest it can be (400x360): nothing sticks out, the buttons stay inside, a long page scrolls in its own area", async () => {
    await fitsEverywhere([{ width: 520, height: 560 }, { width: 400, height: 480 }, { width: 400, height: 360 }]);
  }],
  ["every page fits the shorter window a small screen at 150% leaves (520x470)", async () => {
    await fitsEverywhere([{ width: 520, height: 470 }]);
  }],
];

// welcome-test.html?published: the pages as they are once the models are on Hugging Face (release.ts).
const published: Test[] = [
  ["Get the models downloads a model: how far it is, Cancel, what went wrong, and then it is Added", async () => {
    await step(3);
    const row = '[data-use="grammar"]', words = () => qa(`${row} button`).map((b) => b.textContent?.trim()).join(" | ");
    eq(words(), "Download | Choose folder", "Download first, the folder as the other way");
    await click(() => byText(`${row} button`, "Download"));
    await until(() => words() === "Downloading… | Cancel | Choose folder", "the download starting");
    eq(last("model_get"), { id: "standard" }, "the model asked for");
    await emit("model-download", 42);
    await until(() => words() === "Downloading… 42% | Cancel | Choose folder", "how far it is");
    ok(primary()!.disabled && byText<HTMLButtonElement>(`${row} button`, "Choose folder")!.disabled, "nothing else meanwhile");
    await click(() => byText(`${row} button`, "Cancel"));
    await until(() => /The download was cancelled\./.test(q("main")!.textContent!) && words() === "Download | Choose folder", "cancelled");
    await click(() => byText(`${row} button`, "Download"));
    await until(() => /Cancel/.test(words()), "a second try");
    backend.finish();
    await until(() => /Added/.test(q(row)!.textContent!) && !words(), "the row says Added");
    ok(!primary()!.disabled, "Next opens");
  }, { __missing: [["standard", NOT_SET_UP]] }, "#step-3"],
  ["model files offers Download as the page's main button, and the folder beside it", async () => {
    await step(7);
    ok(/Download 12B, or choose the folder that holds its files\./.test(q(".lead")?.textContent ?? ""), "the lead");
    eq(qa("button.primary").map((b) => b.textContent?.trim()), ["Download 12B"], "one main button");
    await click(() => byText("main button", "Download 12B"));
    await until(() => rec(last("model_get"), { id: "12b" }), "the 12B asked for");
    backend.finish();
    await until(() => footerText() === "Back | Next", "the page turned to Next");
  }, { grammar_model: "12b", __missing: [["12b", NO_12B], ["standard", NOT_SET_UP]] }, "#files"],
];

async function runTests() {
  const tests = params.has("published") ? published : everyday;
  const out = document.getElementById("results")!;
  // Written once at the end: the runner takes the first text it sees.
  const lines: string[] = [];
  let failed = 0;
  for (const [name, run, over, hash] of tests) {
    const wantsOwnMount = /^every page fits/.test(name);
    const m = wantsOwnMount ? null : start(over, hash ?? "");
    try {
      if (!wantsOwnMount) await ready().catch(async () => { if (!backend.starting) throw new Error("the page never showed"); });
      await run();
      lines.push(`ok - ${name}`);
    } catch (e) {
      failed++;
      lines.push(`FAILED - ${name}: ${(e as Error).message}`);
    }
    m?.stop();
  }
  lines.push(failed ? `${failed} FAILED` : `${tests.length} passed`);
  out.textContent = `${lines.join("\n")}\n`;
}

// --- the screenshots (scripts/welcome-shots.mjs): ?shot=welcome | uses-open | uses-writer | plan-thorough | model | model-compare | model-missing | files-missing | files-ready | files-12b | try | spelling | spelling-more | done | done-nomodel
async function shot(spec: string, theme: string | null) {
  if (theme) document.documentElement.dataset.theme = theme;
  document.documentElement.style.background = theme === "dark" ? "#c9c4b8" : "#4a4f59";
  const [n, over, missing] = ({
    welcome: [0, {}, []],
    uses: [2, {}, []],
    plan: [3, {}, [["standard", NOT_SET_UP]]],
    "uses-open": [2, {}, []],
    "uses-writer": [2, {}, []],
    "plan-thorough": [2, {}, [["thorough", NOT_SET_UP]]],
    model: [6, {}, []],
    "model-compare": [6, {}, []],
    "model-missing": [6, { grammar_model: "thorough" }, [["thorough", NOT_SET_UP]]],
    "files-missing": [7, {}, [["standard", NOT_SET_UP]]],
    "files-ready": [7, {}, []],
    "files-12b": [7, { grammar_model: "12b" }, [["12b", NO_12B], ["standard", NOT_SET_UP]]],
    try: [4, {}, []],
    spelling: [8, {}, []],
    "spelling-more": [8, {}, []],
    done: [5, {}, []],
    "done-nomodel": [5, {}, [["standard", NOT_SET_UP]]],
  } as Record<string, [number, Settings, [string, string][]]>)[spec]!;
  const m = start({ ...over, __missing: missing }, address(n), null);
  await ready();
  await until(() => !q(".muted"), "the settings");
  if (spec === "uses-open") await click('[data-use="dictation"] input');
  if (spec === "uses-writer") await click('[data-use="rewrite"] input');
  if (spec === "plan-thorough") { await click('[data-use="grammar"] input[value="thorough"]'); await click('[data-use="dictation"] input'); await next(); await step(3); }
  if (spec === "model-compare") { await click(() => byText("button", /More test scores/)); await sleep(500); q("main")!.scrollTo({ top: 360 }); }
  if (spec === "spelling-more") await click(() => byText("button", /Apps, boxes and shortcuts/));
  await sleep(700);
  (window as any).__stop = m.stop;
  document.body.dataset.ready = "1";
}

if (params.get("shot")) shot(params.get("shot")!, params.get("theme"));
else runTests().catch((e) => { document.getElementById("results")!.textContent += `CRASHED ${e}\n`; });
