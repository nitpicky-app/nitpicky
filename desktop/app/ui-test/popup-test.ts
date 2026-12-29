// The tray popup's page tests, in headless Chrome against a stand-in for Tauri's invoke (@tauri-apps/api/mocks), as the extension popup's
// tests stand in for Chrome's APIs. Run by tests/popup-page.test.mjs (npm test). Prints one line per test into <pre id="results">.
// With ?shot=<tab>[:<page>] (and &theme=dark|light) it shows that screen with a fuller fixture and runs no tests: the screenshots.
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { mount, tick, unmount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../ui/scrollbars.css";
import "../../../extension/styles/motion.css";
import "../../../extension/styles/base.css";
import "../../../extension/public/icons.js";
import Popup from "../ui/Popup.svelte";
import Slider from "../../../extension/lib/ui/Slider.svelte";
import map from "../ui/settingsMap.json" with { type: "json" };
import reference from "../../../extension/lib/speed-reference.json";
import type { Settings } from "../ui/popupView";

type Call = [string, any];
const rec = (a: any, b: any) => JSON.stringify(a) === JSON.stringify(b);
const REDUCED = matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// --- the stand-in for the Rust side
const fresh = (): Settings => ({
  paused: false, never: ["slack.exe"], apps_on: [], boxes: [{ app: "outlook.exe", automation_id: "Body", class: "", name: "" }], check_new_apps: true,
  check_shortcut: "Ctrl+Alt+Enter", pause_shortcut: "Ctrl+Shift+Alt+Enter", accept_shortcut: "Alt+Enter", grammar_dir: "C:\\nitpicky\\grammar", model_dir: "C:\\nitpicky\\models",
  llama_server: null, grammar_model: "standard", theme: "match", rewriter: "2b", fast_rewrites: false, rules: {},
  dictionary: ["kubernetes"], ignored: [{ key: "a".repeat(40), original: "their is", replacement: "there is", context: "but their is a problem.", at: 5 }],
  dialect: "us", dialect_note: false, citations: false, readAloud: false, wordLookup: false, alwaysWordCount: false, voice: "alba", voiceSpeed: 1, shareFeedback: false, updateCheck: true,
  dictation: { on: false, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" },
  grammarGpu: { on: false, card: null }, rewriterGpu: { on: false, card: null }, dictationGpu: { on: false, card: null }, ownGrammar: null, ownRewriter: null,
});
// The graphics cards the stand-in reports (gpu_cards), and what a check says (gpu_check): `gate` holds a check until the test lets it go.
const RTX = { name: "NVIDIA GeForce RTX 4060", memoryMb: 8188, usableMb: 8188, refusal: null as any };
const ARC = { name: "Intel(R) Arc(TM) 140T GPU (16GB)", memoryMb: 128, usableMb: 18512, refusal: null as any };
const gpuFresh = () => ({ cards: [RTX] as any[], external: false, verdict: { kind: "passed", cpuS: 1.2, gpuS: 0.4, slower: false } as any, gate: null as Promise<void> | null, error: "", state: null as any });
const sentFixture = () => [
  { sentence: "I seen [number] dogs.", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", source: "desktop", version: "0.1.0", at: 9 },
  { sentence: "Their is a cat.", original: "Their is", suggestion: "There is", outcome: "rejected", model: "light", source: "desktop", version: "0.1.0", at: 9 },  // the same millisecond as the first: the list can't key its rows on `at`
];
const REF = reference as any;
const speechFixture = () => [
  { id: "stand-in-a", name: "Stand-in balanced", role: "balanced", downloadMb: 640, werClean: 2.3, licence: "Apache-2.0", secondsPer10s: { desktop: 1.4 }, installed: true },
  { id: "stand-in-b", name: "Stand-in accurate", role: "accurate", downloadMb: 2100, werClean: 1.9, licence: "Apache-2.0", secondsPer10s: { desktop: 6.2 }, installed: false },
];
// The troubleshooting pages (troubleshoot.rs): what failed, each check's outcome, and what "Try to start again" does. `slow` holds a check.
const PORT = { at: "failed", say: "node.exe (process 4312) is using it.", fix: "Close that program, then try to start again.", action: null, command: "Get-NetTCPConnection -LocalPort 8080 -State Listen", log: [] };
const passed = { at: "passed", say: null, fix: null, action: null, command: null, log: [] };
const troubleFresh = () => ({ failures: [] as any[], retry: null as string | null, retryGate: null as Promise<void> | null, slow: {} as Record<string, Promise<void>>, checks: { "server/port": PORT } as Record<string, any> });
const CHECKS: Record<string, [string, string][]> = {
  server: [["program", "llama-server is installed"], ["port", "Port 8080 is free"]], grammar: [["files", "The model's files are there"], ["memory", "There is enough free memory"]],
  rewriter: [["server", "The model server is running"]], dictation: [["allowed", "Windows lets apps use the microphone"]], nothing: [["on", "Checking is on"]],
};
const backend = { download: null as Promise<void> | null, modelGet: null as Promise<void> | null, speech: speechFixture() as any[], sent: sentFixture() as any[], settings: fresh(), calls: [] as Call[], missing: [] as [string, string][], deberta: false, trouble: troubleFresh(), steps: [] as { name: string; at: string }[], now: { app: "notepad.exe", checked: true, suggestions: 3 }, refuse: "", hold: null as Promise<void> | null, cancelDownload: (() => {}) as () => void, autostart: false, notices: [] as string[], recent: "winword.exe", gpu: gpuFresh() };
// A model of the writer's own (own_model.rs, hub.rs): what the commands answer. `gate` holds one until the test lets it go; `error` refuses it.
const GEMMA = { path: "C:\\models\\gemma-3-4b-it-Q4_K_M.gguf", name: "gemma-3-4b-it-Q4_K_M", license: "", downloaded: false };
const hubFile = (name: string, gb: number, fits = true) => ({ name, bytes: gb * 1e9, sha256: "a".repeat(64), fits });
const ownFresh = () => ({ picked: GEMMA as any, seconds: 2.04, gate: null as Promise<void> | null, error: "",
  found: [{ repo: "unsloth/Qwen3.5-2B-GGUF", license: "Apache 2.0", downloads: 1592040 }, { repo: "someone/odd", license: "Licence not stated", downloads: 3 }] as any[],
  model: { repo: "unsloth/Qwen3.5-2B-GGUF", license: "Apache 2.0", files: [hubFile("Qwen3.5-2B-Q4_K_M.gguf", 1.28), hubFile("Qwen3.5-2B-Q8_0.gguf", 2.01), hubFile("Qwen3.5-2B-Q6_K.gguf", 1.57), hubFile("Qwen3.5-2B-Q2_K.gguf", 0.9), hubFile("Qwen3.5-2B-F32.gguf", 40, false)] } as any });
let ownSide = ownFresh();
async function ownAnswer(cmd: string, args: any) {
  const [entry, choice] = args.job === "grammar" ? ["ownGrammar", "grammar_model"] : ["ownRewriter", "rewriter"], at = backend.settings as any;
  if (cmd === "own_remove") { at[entry] = null; if (at[choice] === "own") at[choice] = args.job === "grammar" ? "standard" : "2b"; return null; }
  await ownSide.gate;
  if (ownSide.error) throw ownSide.error;
  const model = cmd === "own_use" ? at[entry] : cmd === "hub_get" ? { path: "C:\\nitpicky\\models\\own\\x.gguf", name: args.file.replace(".gguf", ""), license: ownSide.model.license, downloaded: true } : ownSide.picked;
  if (!model) return null; // the file picker was closed
  Object.assign(at, { [entry]: model, [choice]: "own" });
  return { model, seconds: ownSide.seconds };
}
(window as any).__backend = backend;
(window as any).__emit = emit;
const last = (cmd: string) => backend.calls.filter(([c]) => c === cmd).at(-1)?.[1];
const lastChange = () => last("save_settings")?.change;

mockIPC(async (cmd, args: any) => {
  backend.calls.push([cmd, args]);
  switch (cmd) {
    case "get_settings": return structuredClone(backend.settings);
    case "save_settings":
      if (backend.hold) await backend.hold;
      if (backend.refuse) throw backend.refuse;
      Object.assign(backend.settings, args.change);
      return backend.notices;
    case "status":
      return { checking: backend.steps.some((x) => x.name === "Grammar model" && x.at === "loading") ? "Starting" : backend.settings.paused ? "Paused" : "On", server: "Running", models: [["standard", "ready"], ["rewriter-2b", "loading"]], notices: backend.notices, missing: backend.missing, deberta: backend.deberta, starting: structuredClone(backend.steps), failures: structuredClone(backend.trouble.failures) };
    case "troubleshoot": return { error: backend.trouble.failures.find((f) => f.part === args.part)?.why ?? null, checks: CHECKS[args.part]!.map(([id, name]) => ({ id, name })), retry: args.part === "nothing" ? null : "Try to start again" };
    case "troubleshoot_check": await backend.trouble.slow[`${args.part}/${args.id}`]; return structuredClone(backend.trouble.checks[`${args.part}/${args.id}`] ?? passed);
    case "troubleshoot_retry": await backend.trouble.retryGate; if (backend.trouble.retry) throw backend.trouble.retry; backend.trouble.failures = []; backend.trouble.checks = {}; return null;
    case "feedback_sent": return structuredClone(backend.sent);
    case "feedback_sent_clear": backend.sent = []; return null;
    case "recent_app": return backend.recent;
    case "get_autostart": return backend.autostart;
    case "set_autostart": backend.autostart = args.on; return backend.autostart;
    case "now": return backend.now;
    case "get_theme": return { floating: "light", page: null };
    case "dictation_models": return structuredClone(backend.speech);
    case "dictation_devices": return ["Headset (USB)", "Laptop microphone"];
    case "dictation_model_get": return (async () => {
      await backend.download;
      backend.speech.forEach((m) => m.id === args.id && (m.installed = true));
    })();
    case "dictation_model_cancel": backend.cancelDownload(); return null;
    case "model_get": return backend.modelGet;
    case "dictation_model_remove": backend.speech.forEach((m) => m.id === args.id && (m.installed = false)); return null;
    case "own_choose": case "own_use": case "own_remove": case "hub_get": return ownAnswer(cmd, args);
    case "hub_search": await ownSide.gate; if (ownSide.error) throw ownSide.error; return /\//.test(args.words) ? { model: structuredClone(ownSide.model) } : { found: structuredClone(ownSide.found) };
    case "hub_files": return structuredClone(ownSide.model);
    case "gpu_cards": {
      // What the section is in now (gpu_check.rs GpuState): the test's own, else "in use" when the saved switch is on and "off" when it isn't.
      const on = ((backend.settings as any)[({ grammar: "grammarGpu", rewriter: "rewriterGpu", dictation: "dictationGpu" } as any)[args.section]] ?? {}).on;
      const state = backend.gpu.state ?? (on ? { kind: "inUse", verdict: structuredClone(backend.gpu.verdict) } : { kind: "off" });
      return { cards: structuredClone(backend.gpu.cards), external: backend.gpu.external, state };
    }
    case "gpu_check": return (async () => {
      await backend.gpu.gate;
      if (backend.gpu.error) throw backend.gpu.error;
      // The Rust side saves the switch as the verdict says: on with the card after a pass, off otherwise.
      (backend.settings as any)[({ grammar: "grammarGpu", rewriter: "rewriterGpu", dictation: "dictationGpu" } as any)[args.section]] = backend.gpu.verdict.kind === "passed" ? { on: true, card: args.card } : { on: false, card: null };
      backend.gpu.state = null; // a check changes what the section is: it is as the saved switch says now
      return structuredClone(backend.gpu.verdict);
    })();
    case "machine_info": case "speed_test": return { machine: REF.machine, bench: REF.bench.desktop, timings: {}, gpu: { ...((backend.settings as any).grammarGpu.on ? { standard: 0.31 } : {}), ...((backend.settings as any).dictationGpu.on ? { "stand-in-a": 0.9 } : {}) } };
    default: return null;
  }
}, { shouldMockEvents: true });

// "Report a problem" posts from the page itself (ui/feedback.ts): caught here, so no test ever reaches the server.
const posted: any[] = [];
let postStatus = 201;
const realFetch = window.fetch.bind(window);
window.fetch = (async (url: any, init?: any) => (String(url).endsWith("/report") ? (posted.push(JSON.parse(init.body)), new Response(null, { status: postStatus })) : realFetch(url, init))) as typeof fetch;

// --- the page
type Mounted = { root: HTMLElement; stop: () => void };
function start(over: Partial<Settings> = {}): Mounted {
  backend.settings = { ...fresh(), ...over };
  backend.calls = [];
  backend.missing = []; backend.deberta = false;
  backend.steps = [];
  backend.trouble = troubleFresh();
  backend.refuse = "";
  backend.hold = null;
  backend.autostart = false;
  backend.notices = [];
  backend.gpu = gpuFresh();
  ownSide = ownFresh();
  backend.sent = sentFixture();
  backend.now = { app: "notepad.exe", checked: true, suggestions: 3 };
  const root = document.createElement("div");
  root.style.height = "100%";
  document.getElementById("app")!.append(root);
  const app = mount(Popup, { target: root });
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
const byText = (sel: string, text: string | RegExp) => [...document.querySelectorAll<HTMLElement>(sel)].find((e) => (typeof text === "string" ? e.textContent?.trim() === text : text.test(e.textContent ?? ""))) ?? null;
const ready = () => until(() => q("#app-now") && q("#state") && q("#state")!.textContent !== "Starting", "the popup");
async function click(sel: string | (() => HTMLElement | null), what = String(sel)) {
  const el = await until(() => (typeof sel === "string" ? q(sel) : sel()), what);
  el.click();
  await sleep(20);
}
async function setValue(el: HTMLInputElement | HTMLSelectElement, value: string) {
  el.value = value;
  el.dispatchEvent(new Event("change", { bubbles: true }));
  await sleep(20);
}
const press = (el: Element, init: KeyboardEventInit) => { const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init }); el.dispatchEvent(e); return e; };
const tabTo = (name: string) => click(`#tab-${name}`);
// Settings' pages (Popup.svelte PARENT): the lists that open from another page than Settings itself.
const PARENTS: Record<string, string> = { rules: "yours", words: "yours", ignored: "yours", boxes: "apps", sent: "general" };
const atSettings = () => q('[data-view="settings"] #open-general');
async function openPage(page: string) {
  await tabTo("settings");
  for (const p of [PARENTS[page], page]) if (p) { await click(`#open-${p}`); await until(() => q(`[data-view="${p}"]`) && !q('[data-view="settings"]'), `the ${p} page`); }
}
const saved = async (what: string, expect: (c: any) => boolean) => {
  await until(() => lastChange() && expect(lastChange()), `${what}: saved ${JSON.stringify(lastChange())}`);
};
const eq = (a: unknown, b: unknown, what: string) => { if (!rec(a, b)) throw new Error(`${what}: got ${JSON.stringify(a)}, wanted ${JSON.stringify(b)}`); };
const ok = (v: unknown, what: string) => { if (!v) throw new Error(what); };


// --- the graphics card switches (GpuSwitch.svelte)
const gpuSwitch = (section: string) => q<HTMLInputElement>(`input.switch[aria-label="Use graphics card for ${section}"]`);
const gpuSelect = (section = "grammar") => q<HTMLSelectElement>(`.gpu[data-section="${section}"] select.gpu-card`);
const gpuNote = (section = "grammar") => q(`.gpu[data-section="${section}"] .gpu-note`)?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const KEY = (c: { name: string; memoryMb: number }) => `${c.name}|${c.memoryMb}`;
const CHECKING = "Checking the graphics card…";
const gpuOn = (c = RTX) => ({ on: true, card: { name: c.name, memoryMb: c.memoryMb } });
const gate = () => { let release = () => {}; backend.gpu.gate = new Promise<void>((r) => (release = r)); return release; };

// --- a model of the writer's own (OwnModel.svelte): grammar's row is on Settings > Model, the rewriter's on Tools
const own = (job = "rewriter") => q<HTMLElement>(`.own[data-job="${job}"]`);
const ownRadio = (job = "rewriter") => own(job)?.querySelector<HTMLInputElement>('input[type="radio"]') ?? null;
const ownButton = (text: string | RegExp, job = "rewriter") => () => [...(own(job)?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => (typeof text === "string" ? b.textContent!.trim() === text : text.test(b.textContent!))) ?? null;
const ownSays = (job = "rewriter") => own(job)?.querySelector(".says")?.textContent?.trim() ?? "";
const scrolled = () => { let n = 0; for (let e: Element | null = q(".panels")!.parentElement; e; e = e.parentElement) n += e.scrollTop; return n; };
const holdOwn = () => { let release = () => {}; ownSide.gate = new Promise<void>((r) => (release = r)); return release; };
const atOwn = async (job = "rewriter") => { if (job === "grammar") await openPage("model"); else await tabTo("tools"); await until(() => ownRadio(job), "the row"); };
async function searchFor(words: string) {
  const box = await until(() => own()!.querySelector<HTMLInputElement>('input[type="search"]'), "the search box");
  box.value = words; box.dispatchEvent(new Event("input", { bubbles: true })); await sleep(20);
  await click(ownButton("Search"), "Search");
}

// --- each setting changed through its control (the round trip: no setting lost)
type Drive = { keys: string[]; over?: Partial<Settings>; run: () => Promise<void> };
const toolsToggle = (id: string, key: string, over: Partial<Settings> = {}): Drive => ({ keys: [key], over, run: async () => { await tabTo("tools"); const was = (backend.settings as any)[key]; await click(`#${id}`); await saved(key, (c) => c[key] === !was); } });
const drives: Drive[] = [
  { keys: ["checkWriting"], run: async () => { await openPage("general"); const mid = (e: Element) => { const r = e.getBoundingClientRect(); return (r.top + r.bottom) / 2; }, box = q("#checkWriting")!; ok(Math.abs(mid(box) - mid(box.closest("label")!.querySelector(".label")!)) <= 1, "a switch with no description sits level with its name"); await click("#checkWriting"); await saved("writing", (c) => c.checkWriting === false); } },
  { keys: ["rewriteEnabled"], run: async () => { await openPage("general"); await click("#rewriteEnabled"); await saved("rewriting", (c) => c.rewriteEnabled === false); } },
  { keys: ["paused"], run: async () => { await click("header #state-switch"); await saved("paused", (c) => c.paused === true); } },
  { keys: ["paused"], run: async () => { await click("#hero-button"); await saved("hero Pause", (c) => c.paused === true); eq(q("#hero-button")?.textContent, "Resume", "the button says Resume"); } },
  { keys: ["never", "apps_on"], run: async () => { await openPage("apps"); await click('[aria-label="Check Slack"]'); await saved("app on", (c) => rec(c.never, []) && rec(c.apps_on, ["slack.exe"])); } },
  { keys: ["never", "apps_on"], run: async () => { await openPage("apps"); await click(() => byText("button", "Add Word")); await saved("app added", (c) => rec(c.never, ["slack.exe", "winword.exe"])); } },
  { keys: ["never", "apps_on"], run: async () => { await openPage("apps"); await click('[aria-label="Remove Slack"]'); await saved("app removed", (c) => rec(c.never, []) && rec(c.apps_on, [])); } },
  { keys: ["check_new_apps"], run: async () => { await openPage("apps"); await click("#new-apps"); await saved("new apps", (c) => c.check_new_apps === false); } },
  { keys: ["boxes"], run: async () => { await openPage("boxes"); await click(() => byText("button", "Check again")); await saved("box", (c) => rec(c.boxes, [])); } },
  ...([["check_shortcut", "Check the selection"], ["pause_shortcut", "Pause and resume"], ["accept_shortcut", "Accept a suggestion"]] as const).map(([key, label]): Drive => ({ keys: [key], run: async () => {
    await openPage("general");
    const field = await until(() => q<HTMLInputElement>(`input.keys[aria-label^="${label}"]`), "the field");
    press(field, { key: "k", code: "KeyK", ctrlKey: true, altKey: true });
    await saved(key, (c) => c[key] === "Ctrl+Alt+K");
  } })),
  ...(["grammar_dir", "model_dir", "llama_server"] as const).map((key): Drive => ({ keys: [key], run: async () => {
    await openPage("model");
    const label = { grammar_dir: "Grammar folder", model_dir: "Model folder", llama_server: "llama-server" }[key];
    const field = await until(() => byText(".paths label", label)?.querySelector("input"), label);
    await setValue(field, key === "llama_server" ? "" : "D:\\models");
    await saved(key, (c) => (key === "llama_server" ? c.llama_server === null : c[key] === "D:\\models"));
  } })),
  { keys: ["grammar_model"], run: async () => { await openPage("model"); await click('input[name="grammar-model"][value="light"]'); await saved("model", (c) => c.grammar_model === "light"); } },
  { keys: ["theme"], run: async () => { await openPage("general"); await setValue(await until(() => q<HTMLSelectElement>("#theme"), "theme"), "dark"); await saved("theme", (c) => c.theme === "dark"); } },
  { keys: ["rewriter"], run: async () => { await tabTo("tools"); await click('input[name="rewriter"][value="best"]'); await saved("rewriter", (c) => c.rewriter === "4b"); } },
  ...(["grammar", "rewriter"] as const).map((job): Drive => ({ keys: [job === "grammar" ? "ownGrammar" : "ownRewriter"], run: async () => {
    await atOwn(job); await click(() => ownRadio(job)); await click(ownButton("Choose a file", job), "Choose a file");
    await until(() => last("own_choose")?.job === job && ownRadio(job)?.checked, "the file is in use");
  } })),
  { keys: ["fast_rewrites"], run: async () => { await tabTo("tools"); await click('input[name="rewriter"][value="fast"]'); await saved("fast", (c) => c.fast_rewrites === true); } },
  { keys: ["rules"], run: async () => { await openPage("rules"); await click(".rule input.switch:not(:disabled)"); await saved("rule", (c) => Object.keys(c.rules).length === 1); } },
  { keys: ["dictionary"], run: async () => { await openPage("words"); await click(() => byText("button", "Remove")); await saved("word", (c) => rec(c.dictionary, [])); } },
  { keys: ["ignored"], run: async () => { await openPage("ignored"); await click(() => byText("button", "Bring back")); await saved("ignored", (c) => rec(c.ignored, [])); } },
  { keys: ["dialect"], run: async () => { await openPage("yours"); await click("#dialect-uk"); await saved("dialect", (c) => c.dialect === "uk"); } },
  { keys: ["dictation"], run: async () => { await openPage("dictation"); await click("#dictation-on"); await saved("dictation", (c) => c.dictation.on === true && c.dictation.level === "b" && c.dictation.shortcut === "Ctrl+Shift+Space"); } },
  { keys: ["grammarGpu"], over: { grammarGpu: gpuOn() }, run: async () => { await openPage("model"); await click(() => gpuSwitch("grammar")); await saved("grammar card", (c) => rec(c.grammarGpu, { on: false, card: gpuOn().card })); } },
  { keys: ["rewriterGpu"], over: { rewriterGpu: gpuOn() }, run: async () => { await tabTo("tools"); await click(() => gpuSwitch("the rewriter")); await saved("rewriter card", (c) => rec(c.rewriterGpu, { on: false, card: gpuOn().card })); } },
  { keys: ["dictationGpu"], over: { dictationGpu: gpuOn(), dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }, run: async () => { await openPage("dictation"); await click(() => gpuSwitch("dictation")); await saved("dictation card", (c) => rec(c.dictationGpu, { on: false, card: gpuOn().card })); } },
  { keys: ["shareFeedback"], run: async () => { await openPage("general"); await click("#shareFeedback"); await saved("sharing", (c) => c.shareFeedback === true); } },
  { keys: ["updateCheck"], run: async () => { await openPage("general"); await click("#updateCheck"); await saved("update check", (c) => c.updateCheck === false); } },
  { keys: ["alwaysWordCount"], run: async () => { await openPage("general"); await click("#alwaysWordCount"); await saved("word count", (c) => c.alwaysWordCount === true); } },
  { keys: ["dialect_note"], over: { dialect_note: true }, run: async () => { await openPage("yours"); await saved("dialect note", (c) => c.dialect_note === false); } },
  toolsToggle("citations", "citations"), toolsToggle("readAloud", "readAloud"), toolsToggle("wordLookup", "wordLookup"),
  { keys: ["voice"], over: { readAloud: true }, run: async () => { await tabTo("tools"); const sel = await until(() => q<HTMLSelectElement>("#voice"), "voice"); await setValue(sel, "george"); await saved("voice", (c) => c.voice === "george"); } },
  { keys: ["voiceSpeed"], over: { readAloud: true }, run: async () => { await tabTo("tools"); const r = await until(() => q<HTMLInputElement>("#voiceSpeed"), "speed"); await setValue(r, "1.2"); await saved("speed", (c) => c.voiceSpeed === 1.2); } },
];
const AUTOMATIC = Object.keys(map).filter((k) => /^automatic/.test((map as Record<string, string>)[k]!));

// --- the tests
const tests: [string, () => Promise<void>, Partial<Settings>?][] = [
  ["while the app starts Home shows what is ready and what still loads, and the pills go once all of it is there", async () => {
    const at = (g: string, r: string) => [["Grammar model", g], ["Model server", "ready"], ["Rewriter", r]].map(([name, at]) => ({ name: name!, at: at! }));
    const pills = () => [...document.querySelectorAll<HTMLElement>(".steps li")].map((li) => li.dataset.at);
    backend.steps = at("loading", "loading");
    await until(() => pills().length === 3, "the pills", 5000);
    eq(pills(), ["loading", "ready", "loading"], "each as it is");
    await until(() => /^Starting…/.test(q(".hero")!.textContent!.trim()), "nothing is checked yet");
    backend.steps = at("ready", "loading");
    await until(() => q("#count"), "checking works while the rewriter still loads");
    eq(pills(), ["ready", "ready", "loading"], "the rewriter's pill is still there");
    backend.steps = [];
    await until(() => !q(".steps"), "gone at the end");
  }],
  ["Home shows the app, its suggestion count, the state, and the three tabs", async () => {
    await until(() => q("#count")?.textContent?.trim() === "3", "3 suggestions");
    eq(q("#app-now")?.textContent, "Notepad", "the app (by its usual name)");
    eq(q("#state")?.textContent, "On", "the chip");
    eq([...document.querySelectorAll('[role="tab"]')].map((t) => t.textContent?.trim()), ["Home", "Tools", "Settings"], "tabs");
    eq(q('[role="tab"][aria-selected="true"]')?.id, "tab-home", "Home is selected");
  }],
  ["the tabs switch between Home, Tools and Settings", async () => {
    await tabTo("tools");
    await until(() => q("#panel-tools") && !q("#panel-home"), "Tools shows, Home does not");
    eq([...document.querySelectorAll("h1")].map((h) => h.textContent), ["Tools"], "one main heading, for screen readers");
    ok(byText("h2", /^Rewriter/) && byText("h2", "Extras"), "Tools has the Rewriter and Extras");
    await tabTo("settings");
    await until(() => q("#panel-settings") && atSettings(), "Settings has its pages");
    eq([...document.querySelectorAll('[data-view="settings"] button[id^="open-"] b')].map((e) => e.textContent?.trim()), ["General", "Model", "Dictation", "Apps", "Your words", "Nothing gets underlined?", "Report a problem"], "in this order");
    await until(() => !q("#panel-tools"), "Settings alone");
    const panels = q(".panels")!;
    ok(panels.scrollHeight <= panels.clientHeight, `the whole list shows without scrolling (${panels.scrollHeight} in ${panels.clientHeight})`);
    ok(!byText("*", "Enable Nitpicky"), "no second pause switch: the header's is on every tab");
    eq(q('[role="tab"][aria-selected="true"]')?.id, "tab-settings", "Settings is selected");
    await tabTo("home");
    await until(() => q("#panel-home"), "back on Home");
  }],
  ["Home: Pause saves, says Resume, and the chip follows; Resume saves again", async () => {
    await click("#hero-button");
    await saved("pause", (c) => c.paused === true);
    await until(() => q("#state")?.textContent === "Paused" && q(".hero")?.textContent?.includes("paused"), "paused");
    await click("#hero-button");
    await saved("resume", (c) => c.paused === false);
    await until(() => q("#state")?.textContent === "On", "on again");
  }],
  ["the header's switch pauses and resumes checking on every tab, and follows Pause on Home", async () => {
    const sw = () => q<HTMLInputElement>("header #state-switch");
    for (const name of ["settings", "home"]) {
      await tabTo(name);
      const s = await until(() => sw(), `the switch on ${name}`);
      eq(s.getAttribute("role"), "switch", "a switch");
      ok(s.checked, "on while checking");
      eq(s.getAttribute("aria-label"), "Check my writing", "a name that doesn't change with the state");
      eq(s.getAttribute("aria-checked"), "true", "the state is aria-checked's");
    }
    await click("header #state-switch");
    await saved("switch off", (c) => c.paused === true);
    await until(() => q("#state")?.textContent === "Paused" && !sw()!.checked, "the switch off, Paused");
    eq([sw()!.getAttribute("aria-label"), sw()!.getAttribute("aria-checked")], ["Check my writing", "false"], "still the same name, now not checked");
    await click("#hero-button");
    await saved("resume", (c) => c.paused === false);
    await until(() => q("#state")?.textContent === "On" && sw()!.checked, "Resume on Home turns the switch on");
  }],
  ["the Tools controls follow a pending save and roll back a refusal", async () => {
    await tabTo("tools");
    let release!: () => void;
    backend.hold = new Promise<void>((r) => (release = r));
    try {
      await click("#readAloud");
      ok(q("#voice"), "show the voice picker without waiting for save_settings");
      backend.refuse = "Could not save the voice.";
    } finally { release(); }
    await until(() => !q("#voice") && q('[role="alert"]'), "the voice picker goes back on refusal");
  }],
  ["the header's switch: the chip follows the click at once, and a refused save puts the switch back", async () => {
    const sw = () => q<HTMLInputElement>("header #state-switch")!;
    await until(() => sw() && !sw().disabled, "the switch");
    let release!: () => void;
    backend.hold = new Promise<void>((r) => (release = r));
    sw().click();
    await until(() => q("#state")?.textContent === "Paused", "the chip says Paused while the save is still going");
    backend.refuse = "That shortcut is taken.";
    release();
    await until(() => q('[role="alert"]')?.textContent === "That shortcut is taken.", "the refusal");
    await until(() => sw().checked && sw().getAttribute("aria-checked") === "true", "the switch is back on");
    eq(q("#state")?.textContent, "On", "and the chip with it");
  }],
  ["Home says what is wrong instead of a count: no model, a skipped app, no text box, a clean box", async () => {
    backend.missing = [["standard", "its files are missing"]];
    await emit("settings-changed");
    await until(() => q(".hero")?.getAttribute("data-state") === "nomodel", "nomodel");
    eq(q("#hero-button")?.textContent, "Get models", "the button");
    await click("#hero-button");
    ok(last("open_setup") !== undefined, "Get models opens the setup");
  }],
  ["Quit is a power button in the header on every tab, and asks Rust to quit", async () => {
    for (const name of ["tools", "settings", "home"]) {
      await tabTo(name);
      const button = await until(() => q<HTMLButtonElement>("header #quit"), `Quit in the header on ${name}`);
      eq(button.getAttribute("aria-label"), "Quit Nitpicky", "its name");
      eq(button.title, "Quit Nitpicky", "its tooltip");
      ok(button.querySelector("svg") && !button.textContent!.trim(), "an icon, no text");
      ok(!q("#panels #quit"), "no second Quit inside the page");
    }
    await click("#quit");
    ok(q<HTMLButtonElement>("#quit")?.disabled && q("#state")?.textContent === "Quitting…", "show Quit in the click");
    await until(() => backend.calls.some(([c]) => c === "quit_app"), "quit_app was not called");
  }],
  ["Escape closes the popup, but not when a shortcut field takes it", async () => {
    await openPage("general");
    const field = await until(() => q<HTMLInputElement>("input.keys"), "a shortcut field");
    field.focus();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await sleep(30);
    eq(backend.calls.filter(([c]) => c === "popup_close").length, 1, "Escape on the page closes it once");
    press(field, { key: "Escape", code: "Escape" });
    await sleep(30);
    eq(backend.calls.filter(([c]) => c === "popup_close").length, 1, "Escape in a shortcut field only leaves the field");
  }],
  ["each page opens from Settings, the lists from their own page, and Back goes up one page with the keyboard focus on the row it came from", async () => {
    const titles: Record<string, string> = { general: "General", model: "Model", dictation: "Dictation", apps: "Apps", yours: "Your words", rules: "Customize rules", words: "Added words", ignored: "Ignored suggestions", sent: "What's been sent", report: "Report a problem", boxes: "Boxes turned off" };
    for (const [page, title] of Object.entries(titles)) {
      await openPage(page);
      await until(() => q("h1")?.textContent === title, `the ${title} page`);
      ok(document.activeElement === q(`[data-view="${page}"] h1`), `the focus is on ${title}`);
      const up = PARENTS[page] ?? "settings";
      await click(() => byText("button", /Back/));
      await until(() => q(`[data-view="${up}"]`) && !q(`[data-view="${page}"]`), `${up} after ${page}`);
      eq(document.activeElement?.id, `open-${page}`, "the focus is on its row");
    }
  }],
  ["a tab click leaves a list page, and the popup showing again starts on Settings' top", async () => {
    await openPage("apps");
    await until(() => q("h1")?.textContent === "Apps", "Apps");
    await tabTo("home");
    await tabTo("settings");
    await until(() => atSettings() && !q('[data-view="apps"]'), "Settings, not Apps");
    await openPage("words");
    await emit("popup-shown");
    await until(atSettings, "Settings after the popup showed again");
  }],
  ["Settings, Sharing: off by default, says what is sent and masked and that reports stay private, and the list of what was sent opens, clears and goes back", async () => {
    await openPage("general");
    const box = await until(() => q<HTMLInputElement>("#shareFeedback"), "the sharing switch");
    ok(!box.checked, "off by default");
    const about = box.closest("label")?.textContent?.replace(/\s+/g, " ") ?? "";
    ok(about.startsWith("Share suggestions to help improve Nitpicky"), about);
    for (const part of [/sentence/, /accepted or rejected/, /rule and model/, /app and version/, /emails, links, @handles and numbers are masked/i, /password boxes, private windows/, /apps Nitpicky doesn't check/, /kept private/]) ok(part.test(about), `the text says ${part}: ${about}`);
    eq(q("#open-sent")?.textContent?.replace(/\s+/g, " ").trim(), "See what's been sent (2)", "the row says how many");
    await click("#open-sent");
    await until(() => q("h1")?.textContent === "What's been sent", "the list page");
    ok(/shared or reported/.test(q('[data-view="sent"]')!.textContent!), "the list says it holds reports too");
    const items = () => [...document.querySelectorAll<HTMLElement>("#sent-list .item")].map((e) => e.textContent!.replace(/\s+/g, " ").trim());
    await until(() => items().length === 2, "two reports");
    ok(items()[0]!.includes("I seen [number] dogs.") && items()[0]!.includes("seen saw") && /accepted/.test(items()[0]!), items()[0]!);
    ok(items()[1]!.includes("Their is") && /rejected/.test(items()[1]!), items()[1]!);
    await click("#sent-clear");
    eq(items().length, 2, "the first click only asks");
    ok(/Click again/.test(q("#sent-clear")!.textContent!), "it asks again");
    await click("#sent-clear");
    await until(() => items().length === 0 && /Nothing has been sent/.test(q("#sent-list")?.textContent ?? ""), "the list is empty");
    eq(backend.sent, [], "the saved list is cleared");
    await click(() => byText("button", /Back/));
    await until(() => q("#open-sent"), "Sharing again");
    eq(q("#open-sent")?.textContent?.replace(/\s+/g, " ").trim(), "See what's been sent", "no count when empty");
  }],
  ["Report a problem: Home's link opens it with the box ready, Send posts the masked words with the model in use, and a failure keeps them", async () => {
    posted.length = 0; postStatus = 201;
    const link = await until(() => q("#report-problem"), "the link on Home");
    eq(link.textContent?.trim(), "Report a problem", "the link");
    await click("#report-problem");
    const box = () => q<HTMLTextAreaElement>("#problem")!, send = () => q<HTMLButtonElement>("#problem-send")!, said = () => q("#problem-status")?.textContent ?? "";
    const type = async (value: string) => { box().value = value; box().dispatchEvent(new Event("input", { bubbles: true })); await sleep(20); };
    await until(() => box() && document.activeElement === box(), "the box has the focus");
    ok(/Emails, links and numbers are hidden/.test(q('[data-view="report"]')!.textContent!) && /can't reply/.test(q('[data-view="report"]')!.textContent!), "what is hidden, and no reply");
    ok(send().disabled && box().maxLength === 2000, "Send is off with nothing typed; the server's limit");
    await type("It missed teh, ask jo@x.io"); send().click();
    await until(() => said() === "Sent. Thank you.", `sent: ${said()}`);
    eq(posted, [{ problem: "It missed teh, ask [email]", model: "standard", source: "desktop", version: "0.1.0" }], "what was posted");
    eq(box().value, "", "the box is emptied");
    postStatus = 500;
    await type("It broke"); eq(said(), "", "typing clears the last answer");
    send().click();
    await until(() => said() === "Couldn't send. Check your connection and try again.", `failed: ${said()}`);
    eq(box().value, "It broke", "the words stay");
    await click(() => byText("button", /Back/));
    await until(() => q("#open-report"), "Back to the Settings list");
  }],
  ["a part that didn't start stays on Home with its reason, in view, until it works; Troubleshoot opens its page, and Back returns Home", async () => {
    const why = "The model server isn't running: port 8080 is taken by another program.";
    backend.notices = [why];
    backend.trouble.failures = [{ part: "server", why }];
    const row = () => q('.failed[data-part="server"]');
    await until(row, "the row", 5000);
    ok(row()!.textContent!.includes("Model server didn't start") && row()!.textContent!.includes(why), "what and why");
    eq([...document.querySelectorAll(".notice")].filter((n) => n.textContent === why).length, 0, "said once");
    await sleep(REDUCED ? 50 : 500);
    const button = q('.failed button')!.getBoundingClientRect(), panel = q(".panels")!.getBoundingClientRect();
    ok(button.bottom <= panel.bottom, `in view without scrolling (${button.bottom} of ${panel.bottom})`);
    await until(() => q(".failed button"), "its row", 5000); // the next poll
    await click(".failed button");
    const page = () => q('[data-view="trouble"]');
    await until(() => page() && document.activeElement === page()!.querySelector("h1"), "the title has the focus");
    eq(page()!.querySelector("h1")!.textContent, "Model server didn't start", "the page");
    await click(() => byText('[data-view="trouble"] button', /Back/));
    await until(row, "Home again");
    backend.trouble.failures = []; backend.notices = [];
    await until(() => !row(), "gone once it works", 5000);
  }],
  ["a page says what is wrong and how to look, and Copy copies exactly the command", async () => {
    backend.trouble.failures = [{ part: "server", why: "Port 8080 is taken." }];
    await until(() => q(".failed button"), "its row", 5000); // the next poll
    await click(".failed button");
    const line = () => q('[data-check="port"]');
    await until(() => line()?.dataset.at === "failed" && q('[data-check="program"]')?.dataset.at === "passed", "both checks");
    eq(q("#trouble-summary")!.textContent, PORT.say, "the summary is the failed check's reason");
    ok(line()!.textContent!.includes(PORT.fix), "what to do");
    eq(line()!.querySelector("code")!.textContent, PORT.command, "the command");
    await click('[data-check="port"] .command button');
    eq(last("copy_text"), { text: PORT.command }, "copied as it is");
    eq(q('[data-check="port"] .command button')!.textContent, "Copied", "and it says so");
    const details = q("#trouble-details")!.textContent!;
    ok(details.startsWith("Nitpicky 0.1.0\nModel server didn't start\nError: Port 8080 is taken.") && details.includes("failed: Port 8080 is free: node.exe"), details);
    await click("#trouble-report");
    await until(() => q("#problem"), "Report a problem");
  }],
  ["Try to start again answers in the same frame, says why it failed again, and the checks run again when it works", async () => {
    backend.trouble.failures = [{ part: "server", why: "Port 8080 is taken." }];
    await until(() => q(".failed button"), "its row", 5000); // the next poll
    await click(".failed button");
    const retry = () => q<HTMLButtonElement>("#trouble-retry")!;
    await until(() => q('[data-check="port"]')?.dataset.at === "failed", "the checks");
    let open = () => {};
    backend.trouble.retryGate = new Promise((r) => (open = r));
    backend.trouble.retry = "Port 8080 is still taken.";
    retry().click(); await tick();
    ok(retry().textContent === "Starting…" && retry().disabled, "at once");
    open();
    await until(() => q("#trouble-error")?.textContent === "Port 8080 is still taken.", "its reason");
    eq(last("troubleshoot_retry"), { part: "server" }, "that part alone");
    backend.trouble.retry = null; backend.trouble.retryGate = null;
    await click("#trouble-retry");
    await until(() => !q("#trouble-error") && q("#trouble-summary")?.textContent === "Everything checked here is working.", "it works");
  }],
  ["the buttons on a failed check do their work: another model, another part's page, Windows' settings, Settings pages", async () => {
    const act = (id: string, label: string) => ({ ...PORT, command: null, action: { id, label } });
    const press = async (part: string, check: string, id: string) => {
      backend.trouble.failures = [{ part, why: "x" }];
      backend.trouble.checks = { [`${part}/${check}`]: act(id, "Do it") };
      await tabTo("home");
      await until(() => q(`.failed[data-part="${part}"] button`), `${part}'s row`, 5000);
      await click(`.failed[data-part="${part}"] button`);
      await click(() => byText("[data-check] .act button", "Do it"), `${part}: ${id}`);
    };
    await press("grammar", "memory", "use-standard");
    await until(() => rec(lastChange(), { grammar_model: "standard" }), "Standard is saved");
    await press("rewriter", "server", "part-server");
    await until(() => q('[data-view="trouble"] h1')?.textContent === "Model server didn't start", "the server's page");
    await press("dictation", "allowed", "microphone-settings");
    await until(() => last("open_microphone_settings") !== undefined || backend.calls.some(([c]) => c === "open_microphone_settings"), "Windows' page");
    await press("grammar", "files", "open-model");
    await until(() => q('[data-view="model"]'), "Settings, Model");
    await press("rewriter", "server", "open-rewriter");
    await until(() => q("#panel-tools"), "Tools");
  }, { grammar_model: "thorough" }],
  ["a check still running when its page is left says nothing on the next one", async () => {
    let open = () => {};
    backend.trouble.slow = { "server/port": new Promise((r) => (open = r)) };
    backend.trouble.failures = [{ part: "server", why: "x" }, { part: "grammar", why: "y" }];
    await until(() => q('.failed[data-part="server"] button'), "the rows", 5000);
    await click('.failed[data-part="server"] button');
    await until(() => q('[data-check="port"]')?.dataset.at === "running", "it runs");
    await click(() => byText('[data-view="trouble"] button', /Back/));
    await click('.failed[data-part="grammar"] button');
    await until(() => q('[data-check="files"]')?.dataset.at === "passed", "the second page");
    open(); await sleep(400);
    ok(!q('[data-check="port"]') && !q("[data-view=trouble]")!.textContent!.includes("node.exe"), "only its own rows");
  }],
  ["the page is still there after the popup was hidden, and checks again", async () => {
    backend.trouble.failures = [{ part: "server", why: "Port 8080 is taken." }];
    await until(() => q(".failed button"), "its row", 5000); // the next poll
    await click(".failed button");
    await until(() => q('[data-check="port"]')?.dataset.at === "failed", "the checks");
    await emit("popup-hidden");
    backend.trouble.checks = {};
    await emit("popup-shown");
    await until(() => q('[data-view="trouble"] h1')?.textContent === "Model server didn't start" && q('[data-check="port"]')?.dataset.at === "passed", "the page, with new answers");
    await click(() => byText('[data-view="trouble"] button', /Back/));
    await until(() => q(".failed"), "Back goes Home");
  }],
  ["Settings has the page for when nothing is underlined, and Resume there resumes", async () => {
    backend.trouble.checks = { "nothing/on": { ...PORT, say: "Nitpicky is paused.", command: null, action: { id: "resume", label: "Resume" } } };
    await openPage("trouble");
    eq(q('[data-view="trouble"] h1')!.textContent, "Nothing gets underlined", "its page");
    ok(!q("#trouble-retry"), "nothing to start again");
    await click(() => byText("[data-check] .act button", "Resume"), "Resume");
    await until(() => rec(lastChange(), { paused: false }), "saved");
    await click(() => byText('[data-view="trouble"] button', /Back/));
    await until(() => atSettings() && document.activeElement?.id === "open-trouble", "Back to its row");
  }, { paused: true }],
  ["Settings rows say what is inside: the model, dictation, apps, then boxes, words and rules on their pages", async () => {
    await tabTo("settings");
    const has = (id: string, text: string) => until(() => q(`#open-${id}`)?.textContent?.includes(text), `${id}: ${text}`);
    await has("model", "Standard"); await has("dictation", "Off"); await has("apps", "Everywhere, except 2 apps");
    await openPage("apps"); await has("boxes", "(1)");
    await openPage("yours"); await has("rules", "1 changed"); await has("words", "(1)");
  }, { never: ["a.exe", "b.exe"], rules: { capitals: false } }],
  ["Settings, Model: Get models and Change model folder open the setup, and the rewriter row goes to Tools", async () => {
    await openPage("model");
    await click("#get-models");
    await click("#change-folder");
    eq(backend.calls.filter(([c]) => c === "open_setup").length, 2, "open_setup twice");
    await click("#open-rewriter");
    await until(() => q("#panel-tools"), "Tools");
  }],
  ["a refused change says why and the page shows what is saved", async () => {
    backend.refuse = "That shortcut is taken.";
    await openPage("general");
    await click("#checkWriting");
    await until(() => q('[role="alert"]')?.textContent === "That shortcut is taken.", "the refusal");
    ok(backend.settings.checkWriting !== false, "nothing was saved");
    ok(q<HTMLInputElement>("#checkWriting")?.checked === true, "the switch is back on");
  }],
  ["Settings, Start with Windows: the switch reads the Run value, and a click adds and removes it", async () => {
    await openPage("general");
    ok(q<HTMLInputElement>("#autostart")?.checked === false, "off at first");
    await click("#autostart");
    await until(() => backend.autostart && q<HTMLInputElement>("#autostart")?.checked, "on");
    eq(last("set_autostart"), { on: true }, "asked to turn on");
    await click("#autostart");
    await until(() => !backend.autostart && q<HTMLInputElement>("#autostart")?.checked === false, "off again");
  }],
  ["Start with Windows: the keyboard focus stays on the switch after it is toggled", async () => {
    await openPage("general");
    const sw = await until(() => q<HTMLInputElement>("#autostart"), "the switch");
    sw.focus();
    await click("#autostart");
    await until(() => backend.autostart, "on");
    await sleep(100);
    eq(document.activeElement?.id, "autostart", "the focus is on the switch (the view was not drawn again)");
    ok(document.activeElement === q("#autostart"), "and it is the same switch");
  }],
  ["Start with Windows already set in the registry shows on", async () => {
    backend.autostart = true;
    await emit("settings-changed");
    await openPage("general");
    await until(() => q<HTMLInputElement>("#autostart")?.checked, "on from the registry");
  }],
  ["the Atkinson font loads: tokens.css's @font-face resolves to a file the bundle carries", async () => {
    const faces = await document.fonts.load('400 14px "Nitpicky UI"');
    ok(faces.length > 0 && faces[0]!.status === "loaded", `the face is ${faces[0]?.status ?? "missing"}`);
    ok(document.fonts.check('700 14px "Nitpicky UI"'), "bold is covered too (a variable face)");
    ok(getComputedStyle(document.body).fontFamily.startsWith('"Nitpicky UI"'), `the page's font is ${getComputedStyle(document.body).fontFamily}`);
  }],
  ["DeBERTa-large is a choice for everyone, says whose it is, its limits and when its file isn't here, and can be chosen", async () => {
    const row = () => q<HTMLInputElement>('input[name="grammar-model"][value="deberta-large"]');
    await openPage("model");
    const choice = (await until(row, "its row")).closest(".model-choice")!;
    await until(() => /Not on this computer yet/.test(choice.textContent!), "its file isn't here");
    backend.deberta = true;
    await until(() => !/Not on this computer yet/.test(choice.textContent!), "its file is here", 8000);
    ok(/DeBERTa-large/.test(choice.textContent!) && /Not by us/.test(choice.textContent!) && /Non-commercial use only/.test(choice.textContent!), choice.textContent!);
    await click(row);
    await saved("the choice", (c) => c.grammar_model === "deberta-large");
  }],
  ["the Model row in Settings says when the chosen model isn't set up, so the red dot on the tab leads somewhere", async () => {
    backend.missing = [["thorough", "no folder"]];
    await tabTo("settings");
    await until(() => q("#open-model")?.textContent?.includes("Thorough isn't set up"), "the row says so");
  }, { grammar_model: "thorough" }],
  ["every view change is animated: opening Apps slides it in over Settings and Back slides it out, each ending on the right view", async () => {
    await tabTo("settings");
    await until(() => q('[data-view="settings"]'), "Settings");
    await click("#open-apps");
    const apps = await until(() => q('[data-view="apps"]'), "the Apps view");
    if (REDUCED) ok(apps.getAnimations().length === 0, "Apps arrives with no animation under reduced motion");
    else {
      ok(q('[data-view="settings"]'), "Settings is still there while Apps slides in");
      ok(apps.getAnimations().length > 0, "Apps is animating");
      ok(q('[data-view="settings"]')!.getAnimations().length > 0, "Settings is animating out");
    }
    await until(() => q('[data-view="apps"]') && !q('[data-view="settings"]'), "Apps alone after the slide");
    await click(() => byText("button", /Back/));
    const settings = await until(() => q('[data-view="settings"]'), "Settings again");
    if (REDUCED) ok(settings.getAnimations().length === 0, "Back is instant under reduced motion");
    else {
      ok(q('[data-view="apps"]'), "Apps is still there while it slides out");
      ok(q('[data-view="apps"]')!.getAnimations().length > 0, "Apps is animating out");
      ok(settings.getAnimations().length > 0, "Settings is animating in");
    }
    await until(() => q('[data-view="settings"]') && !q('[data-view="apps"]'), "Settings alone after Back");
  }],
  ["switching tabs slides the panel in and the old one out, and the tab line moves", async () => {
    const line = q("#tab-line")!;
    const before = line.style.transform;
    await tabTo("tools");
    const tools = await until(() => q("#panel-tools"), "Tools");
    if (REDUCED) ok(tools.getAnimations().length === 0, "no animation under reduced motion");
    else { ok(q("#panel-home"), "Home is still there while Tools arrives"); ok(tools.getAnimations().length > 0, "Tools is animating"); }
    await until(() => q("#panel-tools") && !q("#panel-home"), "Tools alone");
    ok(line.style.transform !== before, "the tab line moved");
    ok(REDUCED ? parseFloat(getComputedStyle(line).transitionDuration) === 0 : parseFloat(getComputedStyle(line).transitionDuration) > 0, "the tab line glides unless motion is reduced");
  }],
  ["a row removed from a list folds away, and an expand opens by height and opacity", async () => {
    await openPage("words");
    await click(() => byText("button", "Remove"));
    if (!REDUCED) await until(() => [...document.querySelectorAll(".row")].find((r) => r.getAnimations().length > 0), "the removed row folding");
    await until(() => !q(".row .word"), "the row gone");
    await tabTo("home");
    const body = await until(() => q(".body"), "the Status disclosure");
    const was = parseFloat(getComputedStyle(body).opacity);
    await click(() => byText("button", /^Status/));
    await sleep(60);
    if (!REDUCED) ok(parseFloat(getComputedStyle(body).opacity) > was && parseFloat(getComputedStyle(body).opacity) < 1, "Status fades in while it opens");
    await until(() => getComputedStyle(body).opacity === "1", "Status open");
  }],
  ["the window fades and slides in when shown, fades before it hides, and is invisible while hidden", async () => {
    const box = q(".popup")!;
    await emit("popup-closing");
    await until(() => box.classList.contains("leaving"), "leaving");
    await emit("popup-hidden");
    await until(() => box.classList.contains("closed"), "closed");
    eq(getComputedStyle(box).opacity, "0", "hidden: invisible");
    await emit("popup-shown");
    await until(() => box.classList.contains("entering") && !box.classList.contains("closed"), "entering");
    eq(getComputedStyle(box).animationName, REDUCED ? "none" : "popup-in", "the opening animation");
    ok(REDUCED || parseFloat(getComputedStyle(box).animationDuration) <= 0.25, "no longer than 250 ms");
  }],
  ["the custom controls: a slider's fill follows its value, and reduced motion turns every transition off", async () => {
    await tabTo("tools");
    const r = await until(() => q<HTMLInputElement>("#voiceSpeed"), "the slider");
    await setValue(r, "1.5");
    await until(() => r.parentElement?.style.getPropertyValue("--p") === "1", "the fill at the end");
    eq(r.getAttribute("aria-valuetext"), "1.5×", "the spoken value");
    const sw = q<HTMLInputElement>("#wordLookup")!, radio = q('input.radio[name="rewriter"]')!;
    for (const [el, pseudo] of [[sw, null], [radio, null], [r.parentElement!.querySelector("i")!, null]] as const) {
      const d = getComputedStyle(el, pseudo).transitionDuration.split(",").map(parseFloat);
      ok(REDUCED ? d.every((x) => x === 0) : d.some((x) => x > 0 && x <= 0.25), `${el.className || el.tagName}: transitions ${REDUCED ? "off" : "on, 250 ms at most"} (${d})`);
    }
    ok(getComputedStyle(sw).appearance === "none" && getComputedStyle(radio).appearance === "none" && getComputedStyle(r).appearance === "none", "no native look");
  }, { readAloud: true }],
  ["Dictation is off at first, says it stays on this computer, and shows its choices only once it is on", async () => {
    await openPage("dictation");
    const on = await until(() => q<HTMLInputElement>("#dictation-on"), "the switch");
    eq(on.checked, false, "off by default");
    ok(/your voice is never sent or saved/.test(on.closest("label")!.textContent!), "the privacy line");
    ok(!q("#dictation-mic") && !q('input[name="dictation-level"]'), "no choices while it is off");
    await click("#dictation-on");
    await until(() => q('input[name="dictation-level"]'), "the choices");
    eq([...document.querySelectorAll('input[name="dictation-level"]')].map((r) => (r.closest("label")!.querySelector("b") as HTMLElement).textContent), ["Clean up, keep my words", "Exactly as I said it"], "the two levels, in the spec's words");
    eq(q<HTMLInputElement>('input[name="dictation-level"][value="b"]')!.checked, true, "Clean up is the default");
    eq(q<HTMLInputElement>('input[name="dictation-live"][value="bar"]')!.checked, true, "In the bar is the default");
  }],
  ["the Dictation section saves each choice, whole", async () => {
    await openPage("dictation");
    const whole = (c: any, over: object) => rec(c.dictation, { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar", layout: "auto", fixes: "auto", ...over });
    eq(q<HTMLInputElement>('input[name="dictation-fixes"][value="auto"]')?.checked, true, "grammar fixes are made for you by default");
    await click('input[name="dictation-fixes"][value="suggest"]');
    await saved("fixes", (c) => whole(c, { fixes: "suggest" }));
    await click('input[name="dictation-fixes"][value="auto"]');
    await saved("fixes back", (c) => whole(c, {}));
    await click('input[name="dictation-level"][value="a"]');
    await saved("level", (c) => whole(c, { level: "a" }));
    await until(() => !q('input[name="dictation-fixes"]'), "no fixes to choose about without the clean-up");
    await click('input[name="dictation-live"][value="type"]');
    await saved("live", (c) => whole(c, { level: "a", live: "type" }));
    ok(q<HTMLSelectElement>("#dictation-mode")!.disabled && q<HTMLSelectElement>("#dictation-mode")!.value === "toggle", "typing into the app is press to start and stop");
    await click('input[name="dictation-live"][value="bar"]');
    await saved("live back", (c) => whole(c, { level: "a" }));
    const layout = await until(() => q<HTMLSelectElement>("#dictation-layout"), "Lay out emails");
    eq([...layout.options].map((o) => o.textContent), ["Automatic", "Always", "Off"], "Lay out emails: Automatic first");
    eq(layout.value, "auto", "Automatic is the default");
    ok(/Lay out emails/.test(layout.closest("label")!.textContent!), "named for the writer");
    await setValue(layout, "always");
    await saved("layout", (c) => whole(c, { level: "a", layout: "always" }));
    await setValue(layout, "auto");
    await saved("layout back", (c) => whole(c, { level: "a" }));
    await setValue(await until(() => q<HTMLSelectElement>("#dictation-mic"), "mic"), "Headset (USB)");
    await saved("mic", (c) => whole(c, { level: "a", mic: "Headset (USB)" }));
    eq([...document.querySelectorAll("#dictation-mic option")].map((o) => o.textContent), ["Default", "Headset (USB)", "Laptop microphone"], "Default first, then the devices");
    await setValue(q<HTMLSelectElement>("#dictation-mode")!, "toggle");
    await saved("mode", (c) => whole(c, { level: "a", mic: "Headset (USB)", mode: "toggle" }));
    const field = q<HTMLInputElement>("#dictation-shortcut")!;
    press(field, { key: "k", code: "KeyK", ctrlKey: true, altKey: true });
    await saved("shortcut", (c) => whole(c, { level: "a", mic: "Headset (USB)", mode: "toggle", shortcut: "Ctrl+Alt+K" }));
    await until(() => !q<HTMLFieldSetElement>("fieldset")!.disabled, "the popup is ready again");
    await click("#dictation-try");
    eq(q("#dictation-try")?.textContent, "Starting…", "the mic has not yet said it is listening");
    await emit("dictation", { state: "listening" });
    await until(() => q("#dictation-try")?.textContent === "Stop", "listening");
    await emit("dictation", { state: "done" });
    await until(() => q("#dictation-try")?.textContent === "Try it", "done");
    await until(() => backend.calls.some(([c]) => c === "dictate_toggle"), "Try it starts dictation");
    await click("#dictation-on");
    await saved("off", (c) => c.dictation.on === false);
  }, { dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }],
  ["the speech model rows show size, word errors and the speed estimate for this computer", async () => {
    await openPage("dictation");
    const rows = await until(() => { const r = [...document.querySelectorAll<HTMLElement>(".model")]; return r.length === 2 ? r : null; }, "two rows");
    const t = (i: number) => rows[i]!.textContent!.replace(/\s+/g, " ");
    ok(t(0).includes("Stand-in balanced") && t(0).includes("Balanced") && t(0).includes("640 MB") && t(0).includes("2.3% word errors"), `row 1: ${t(0)}`);
    ok(/About 1\.4 s for 10 s of speech \(estimate for this computer\)/.test(t(0)), `the estimate: ${t(0)}`);
    ok(t(1).includes("2.1 GB") && /About 6 s for 10 s of speech/.test(t(1)), `row 2: ${t(1)}`);
    eq(rows.map((r) => r.querySelector("button")!.textContent), ["Remove", "Download"], "an installed model can be removed, another downloaded");
    await click(() => rows[1]!.querySelector("input"));
    await saved("model", (c) => c.dictation.model === "stand-in-b");
    let release = () => {};
    backend.download = new Promise<void>((r) => (release = r));
    await click(() => rows[1]!.querySelector("button"));
    await until(() => backend.calls.some(([c, a]) => c === "dictation_model_get" && a.id === "stand-in-b"), "Download");
    const button = () => document.querySelectorAll<HTMLButtonElement>(".model")[1]!.querySelector("button")!;
    await until(() => button().textContent === "Downloading…" && button().disabled, "the button says it is downloading");
    await emit("dictation-download", { id: "stand-in-b", percent: 42 });
    await until(() => button().textContent === "Downloading… 42%", "the progress");
    await emit("dictation-download", { id: "stand-in-a", percent: 7 });
    await sleep(60);
    eq(button().textContent, "Downloading… 42%", "another model's progress is not shown on this row");
    release();
    await until(() => button().textContent === "Remove" && !button().disabled, "now downloaded");
  }, { dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }],
  // Dictation minor 5b: a download in progress has a Cancel button beside its progress; it calls dictation_model_cancel, the download ends with the
  // app's own words, and the row goes back to "Download".
  ["a speech model download has a Cancel button that stops it, and says so", async () => {
    backend.speech = speechFixture(); // the earlier test downloaded the second model
    await openPage("dictation");
    const row = () => document.querySelectorAll<HTMLElement>(".model")[1]!;
    const buttons = () => [...row().querySelectorAll("button")].map((b) => b.textContent);
    await until(() => document.querySelectorAll(".model").length === 2, "two rows");
    eq(buttons(), ["Download"], "no Cancel before a download");
    backend.download = new Promise<void>((_, reject) => (backend.cancelDownload = () => reject("The download was cancelled.")));
    backend.download.catch(() => {});
    await click(() => row().querySelector("button"));
    await until(() => buttons().join("|") === "Downloading…|Cancel", "Cancel beside the progress");
    ok(!last("dictation_model_cancel"), "not pressed yet");
    await click(() => byText("button", "Cancel"));
    await until(() => last("dictation_model_cancel") !== undefined, "dictation_model_cancel");
    await until(() => buttons().join("|") === "Download", "the row goes back to Download");
    eq(q('[role="alert"]')?.textContent, "The download was cancelled.", "the app's words");
    backend.download = null;
  }, { dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }],
  ["Use graphics card (grammar) sits under the model rows, off, with no dropdown", async () => {
    await openPage("model");
    const sw = await until(() => gpuSwitch("grammar"), "the grammar switch");
    eq(sw.getAttribute("role"), "switch", "a switch");
    ok(!sw.checked && !sw.disabled, "off, and usable when a card is there");
    ok(!gpuSelect(), "no dropdown while off");
    ok(q('[aria-label="Grammar model"]')!.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING, "under the model rows");
    ok(q('input[name="grammar-model"]')!.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING, "under the models");
  }],
  ["turning it on with one card checks that card at once, says it is checking, then what it measured, and stays on", async () => {
    const release = gate();
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === CHECKING, "Checking the graphics card…");
    eq(gpuSelect()?.value, KEY(RTX), "the only card is preselected");
    eq(last("gpu_check"), { section: "grammar", card: { name: RTX.name, memoryMb: RTX.memoryMb } }, "the check is asked for that card");
    release();
    await until(() => gpuNote() === "Measured on your graphics card: 0.40 s a sentence, against 1.20 s on the processor.", "the measured sentence");
    ok(gpuSwitch("grammar")!.checked, "still on after the pass");
    eq(backend.settings.grammarGpu, gpuOn(), "saved on with the card");
  }],
  ["the dropdown lists the cards by name and memory, and the check waits for a choice when there are two", async () => {
    backend.gpu.cards = [RTX, ARC];
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    const sel = await until(() => gpuSelect(), "the dropdown");
    eq([...sel.options].map((o) => o.textContent?.trim()), ["Choose a card", "NVIDIA GeForce RTX 4060 (8 GB)", "Intel Arc 140T GPU (18.1 GB)"], "the options");
    await sleep(150);
    ok(!last("gpu_check"), "nothing is checked before a card is chosen");
    await setValue(sel, KEY(ARC));
    await until(() => last("gpu_check"), "the check");
    eq(last("gpu_check").card, { name: ARC.name, memoryMb: 128 }, "the chosen card, by its saved name and memory");
  }],
  ["a card that answers differently is refused: the switch goes back off, with the reason", async () => {
    backend.gpu.verdict = { kind: "different", same: 6, of: 10 };
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === "This graphics card gave different answers from the processor, so Nitpicky keeps using the processor.", "the refusal");
    ok(!gpuSwitch("grammar")!.checked, "off again");
    await until(() => !gpuSelect(), "the dropdown folded away again");
    eq(backend.settings.grammarGpu.on, false, "saved off");
  }],
  ["a check that could not run says why, and the switch ends off", async () => {
    backend.gpu.verdict = { kind: "failed", why: "The graphics card driver stopped answering." };
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === "The graphics card driver stopped answering.", "the reason");
    ok(!gpuSwitch("grammar")!.checked, "off");
  }],
  ["a check that errors (not just fails) is a sentence and an off switch, not a stuck page", async () => {
    backend.gpu.error = "Nitpicky is still starting. Try again in a moment.";
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === "Nitpicky is still starting. Try again in a moment.", "the error");
    ok(!gpuSwitch("grammar")!.checked && !gpuSwitch("grammar")!.disabled, "off and usable again");
  }],
  ["a card too big for the model shows disabled in the dropdown with its size sentence", async () => {
    backend.gpu.cards = [{ ...RTX, refusal: { kind: "tooBig", needsGb: 8.14, hasGb: 6 } }, ARC];
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    const sel = await until(() => gpuSelect(), "the dropdown");
    const rtx = [...sel.options].find((o) => o.value === KEY(RTX))!;
    ok(rtx.disabled, "the small card cannot be chosen");
    await until(() => document.querySelector('.gpu[data-section="grammar"]')?.textContent?.includes("NVIDIA GeForce RTX 4060: Too big for this card's memory (needs about 8.1 GB, the card has 6 GB)."), "its size sentence");
    eq(last("gpu_check").card.name, ARC.name, "the one card that fits is the one checked");
  }],
  ["when no card fits, turning it on says why and stays off, with nothing run", async () => {
    backend.gpu.cards = [{ ...RTX, refusal: { kind: "tooBig", needsGb: 8.14, hasGb: 6 } }];
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === "Too big for this card's memory (needs about 8.1 GB, the card has 6 GB).", "the size sentence");
    ok(!gpuSwitch("grammar")!.checked, "off");
    ok(!last("gpu_check"), "no check ran");
  }],
  ["with no graphics card the switch is off and disabled, and says so", async () => {
    backend.gpu.cards = [];
    await openPage("model");
    await until(() => gpuNote() === "No graphics card found", "the note");
    ok(gpuSwitch("grammar")!.disabled && !gpuSwitch("grammar")!.checked, "disabled");
  }],
  ["with the writer's own llama-server the rewriter's switch is disabled and says who decides", async () => {
    backend.gpu.external = true;
    await tabTo("tools");
    await until(() => gpuNote("rewriter") === "Your own llama-server decides where models run.", "the note");
    ok(gpuSwitch("the rewriter")!.disabled, "disabled");
  }],
  ["a card slower than the processor still passes, and says it is slower", async () => {
    backend.gpu.verdict = { kind: "passed", cpuS: 0.09, gpuS: 0.31, slower: true };
    await openPage("model");
    await click(() => gpuSwitch("grammar"));
    await until(() => gpuNote() === "Slower than your processor here (0.31 s vs 0.09 s a sentence). It is on because the answers agree.", "the slower sentence");
    ok(gpuSwitch("grammar")!.checked, "on");
  }],
  ["a switch that is on shows its saved card in the dropdown, and turning it off saves off and hides the dropdown", async () => {
    backend.gpu.cards = [RTX, ARC];
    await openPage("model");
    const sel = await until(() => gpuSelect(), "the dropdown");
    eq(sel.value, KEY(RTX), "the saved card is chosen");
    ok(gpuSwitch("grammar")!.checked, "on");
    await click(() => gpuSwitch("grammar"));
    await saved("off", (c) => c.grammarGpu.on === false && c.grammarGpu.card.name === RTX.name);
    await until(() => !gpuSelect(), "the dropdown goes");
    ok(!last("gpu_check"), "turning off checks nothing");
  }, { grammarGpu: gpuOn() }],
  // The compare line and "Test again" were only in the setup window's list; the popup's "Compare the models" has them too (the
  // same SpeedNote), and Test again asks the app for a new test.
  ["Compare the models has the compare line under the cards and Test again asks for a new test", async () => {
    await openPage("model");
    await click(() => byText("button", /Compare the models/));
    const line = await until(() => q("#speed-compare")?.textContent, "the compare line");
    ok(/^Your computer: .*Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H\./.test(line), line);
    eq(backend.calls.filter(([c]) => c === "speed_test").length, 0, "no test asked for yet");
    await click(() => byText("button", "Test again"), "Test again");
    await until(() => backend.calls.filter(([c]) => c === "speed_test").length === 1, "the test asked for");
    await until(() => byText("button", "Test again"), "the button comes back after the test");
  }],
  // A model that runs on the card shows the card's own figure in its row, in the grammar list and the speech list (the stand-in's machine_info
  // gives the check's seconds for a switch that is saved on).
  ["a model on the graphics card shows 'measured on your graphics card' with its check's seconds, the others keep their estimates", async () => {
    await openPage("model");
    await click(() => byText("button", /Compare the models/));
    const grammar = await until(() => { const g = q('.model-card[data-model="standard"]'); return g?.textContent?.includes("measured on your graphics card") ? g.parentElement! : null; }, "the grammar figure");
    const text = grammar.textContent!.replace(/\s+/g, " ");
    ok(text.includes("About 0.31 s a sentence (measured on your graphics card)"), text);
    ok(text.includes("(estimate for this computer)"), `Light and Thorough keep estimates: ${text}`);
    await openPage("dictation");
    await until(() => q(".model"), "the speech models");
    const rows = [...document.querySelectorAll<HTMLElement>(".model")].filter((r) => r.textContent!.includes("Stand-in"));
    ok(/About 0\.9 s for 10 s of speech \(measured on your graphics card\)/.test(rows[0]!.textContent!.replace(/\s+/g, " ")), rows[0]!.textContent!);
    ok(/estimate for this computer/.test(rows[1]!.textContent!), "the other speech model keeps its estimate");
  }, { grammarGpu: gpuOn(), dictationGpu: gpuOn(), dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }],
  // The switch shows what is true. A saved switch whose pass is out of date, whose card is gone, or whose card failed to load is not in use,
  // so it shows off with the reason, and turning it on checks again.
  ["a saved switch with no current pass shows off and says it needs a check, and turning it on checks the saved card", async () => {
    backend.gpu.cards = [RTX, ARC];
    backend.gpu.state = { kind: "needsCheck" };
    await openPage("model");
    await until(() => gpuNote().startsWith("This graphics card needs a new check"), "the needs-a-check note");
    ok(!gpuSwitch("grammar")!.checked, "off while the processor is used");
    ok(!gpuSelect(), "no dropdown while off");
    await click(() => gpuSwitch("grammar"));
    await until(() => last("gpu_check"), "the check");
    eq(last("gpu_check").card, { name: RTX.name, memoryMb: RTX.memoryMb }, "the saved card is the one checked");
  }, { grammarGpu: gpuOn() }],
  ["a saved card that is gone shows the switch off, no card chosen, and says the processor is used", async () => {
    backend.gpu.cards = [ARC];
    backend.gpu.state = { kind: "cardGone" };
    await openPage("model");
    await until(() => gpuNote() === "The graphics card you chose isn't in this computer any more, so the processor is used.", "the card-gone note");
    ok(!gpuSwitch("grammar")!.checked, "off");
    ok(!gpuSelect(), "no dropdown");
    await click(() => gpuSwitch("grammar"));
    const sel = await until(() => gpuSelect(), "the dropdown");
    eq(sel.value, KEY(ARC), "the card that is there is the one on offer, not the gone one");
  }, { grammarGpu: gpuOn() }],
  ["a card that couldn't load the models shows off with the reason", async () => {
    backend.gpu.state = { kind: "fellBack", why: "Your graphics card couldn't load it, so the processor is used." };
    await openPage("model");
    await until(() => gpuNote() === "Your graphics card couldn't load it, so the processor is used.", "the fallback note");
    ok(!gpuSwitch("grammar")!.checked, "off");
  }, { grammarGpu: gpuOn() }],
  ["a switch in use says what its check measured, also when the popup is opened again", async () => {
    await openPage("model");
    await until(() => gpuNote() === "Measured on your graphics card: 0.40 s a sentence, against 1.20 s on the processor.", "the saved verdict's sentence");
    ok(gpuSwitch("grammar")!.checked, "on");
  }, { grammarGpu: gpuOn() }],
  ["your own model: a row for the rewriter and one for grammar; choosing it with no model opens the panel, keeps the earlier choice and saves nothing", async () => {
    for (const [job, name, was, group] of [["rewriter", "rewriter", "normal", "Rewriter"], ["grammar", "grammar-model", "standard", "Grammar model"]] as const) {
      await atOwn(job);
      const rows = [...document.querySelectorAll<HTMLInputElement>(`[role="radiogroup"][aria-label="${group}"] input[name="${name}"]`)];
      eq([rows.length, rows.at(-1)!.value], [job === "grammar" ? 6 : 4, "own"], "the last of the group");
      ok(/Your own model/.test(own(job)!.textContent!) && /Not tested by Nitpicky/.test(own(job)!.textContent!), "its name and the label");
      ok(!own(job)!.querySelector(".panel"), "closed at first");
      ownRadio(job)!.click();
      await until(() => ownButton("Choose a file", job)(), "the panel");
      eq([ownRadio(job)!.checked, q<HTMLInputElement>(`input[name="${name}"][value="${was}"]`)!.checked], [false, true], "the earlier choice stays");
    }
    eq(backend.calls.filter(([c]) => /^save_|^own_|^hub_/.test(c)), [], "nothing saved and nothing asked");
  }],
  ["your own model: choosing a file shows each step at once, then how fast it is", async () => {
    const release = holdOwn();
    await atOwn(); await click(() => ownRadio());
    (await until(ownButton("Choose a file"), "the button")).click();
    await Promise.resolve();
    await until(() => ownSays() === "Waiting for your file…", "the first step", 40);
    await emit("own-model", { job: "grammar", step: "trying" });
    eq(ownSays(), "Waiting for your file…", "the other job's steps aren't this one's");
    await emit("own-model", { job: "rewriter", step: "loading" });
    await until(() => ownSays() === "Opening the model…", "loading");
    await emit("own-model", { job: "rewriter", step: "trying" });
    await until(() => ownSays() === "Trying it on two sentences…", "trying");
    release();
    await until(() => ownSays() === "Works. About 2 seconds a sentence.", "the result");
    ok(ownRadio()!.checked && /gemma-3-4b-it-Q4_K_M/.test(own()!.textContent!), "in use, by its name");
    eq(last("own_choose"), { job: "rewriter" }, "the command");
  }],
  ["your own model: a model that can't be used says why, and the earlier one stays; closing the file picker says nothing", async () => {
    await atOwn("grammar"); await click(() => ownRadio("grammar"));
    ownSide.error = "This file isn't a model Nitpicky can read.";
    await click(ownButton("Choose a file", "grammar"));
    await until(() => ownSays("grammar") === ownSide.error, "why");
    ok(own("grammar")!.querySelector('.says[role="alert"]'), "announced");
    eq([ownRadio("grammar")!.checked, q<HTMLInputElement>('input[name="grammar-model"][value="standard"]')!.checked], [false, true], "Standard stays");
    ownSide.error = ""; ownSide.picked = null;
    await click(ownButton("Choose a file", "grammar"));
    await until(() => ownSays("grammar") === "", "nothing to say");
  }],
  ["your own model: ours can be picked again, and back to it tries the same file", async () => {
    await atOwn();
    ok(ownRadio()!.checked, "in use");
    await click('input[name="rewriter"][value="normal"]');
    await saved("ours", (c) => c.rewriter === "2b");
    await until(() => !ownRadio()!.disabled && !ownRadio()!.checked, "ours is in use");
    ownRadio()!.click();
    await until(() => last("own_use")?.job === "rewriter" && ownRadio()!.checked, "used again");
    ok(!own()!.querySelector(".panel"), "no panel needed");
  }, { rewriter: "own", ownRewriter: GEMMA }],
  ["your own model: Remove asks first, and says what happens to the file", async () => {
    await atOwn(); await click(ownButton("Change"));
    await click(ownButton("Remove"));
    ok(/Your file stays where it is/.test(own()!.textContent!), "a chosen file is only forgotten");
    ok(!last("own_remove"), "asked first");
    await click(ownButton("Keep it"));
    await click(ownButton("Remove")); await click(ownButton("Remove it"));
    await until(() => last("own_remove")?.job === "rewriter" && q<HTMLInputElement>('input[name="rewriter"][value="normal"]')!.checked, "ours again");
  }, { rewriter: "own", ownRewriter: GEMMA }],
  ["your own model: one Nitpicky downloaded is deleted, and the panel says so before", async () => {
    await atOwn(); await click(ownButton("Change"));
    ok(/Choosing another model deletes this one/.test(own()!.textContent!), "another model takes its place");
    await click(ownButton("Remove"));
    ok(/deletes its file/i.test(own()!.textContent!), "the file goes");
  }, { rewriter: "own", ownRewriter: { ...GEMMA, downloaded: true, license: "Apache 2.0" } }],
  ["your own model: a search lists models with maker, licence and downloads; one opens to its files, the best fit first", async () => {
    await atOwn(); await click(() => ownRadio());
    ok((await until(ownButton("Search"), "Search") as HTMLButtonElement).disabled, "nothing to search for yet");
    await searchFor("qwen 2b");
    await until(ownButton(/Qwen3\.5-2B-GGUF/), "a result");
    eq(last("hub_search"), { words: "qwen 2b" }, "the words");
    const box = own()!.querySelector("form")!.getBoundingClientRect(), first = ownButton(/Qwen3\.5-2B-GGUF/)()!.getBoundingClientRect(), view = q(".panels")!.getBoundingClientRect();
    eq(scrolled(), 0, "only the panel moved, not the window");
    ok(box.top >= view.top && first.bottom <= view.bottom, "the box and the first result are both in view");
    ok(/unsloth/.test(own()!.textContent!) && /Apache 2\.0/.test(own()!.textContent!) && /1\.6M downloads/.test(own()!.textContent!), "maker, licence, downloads");
    await click(ownButton(/Qwen3\.5-2B-GGUF/));
    const rows = await until(() => { const l = [...own()!.querySelectorAll(".file")]; return l.length && l; }, "the files");
    eq(rows.length, 3, "the first three");
    ok(/Q4_K_M/.test(rows[0]!.textContent!) && /1\.3 GB/.test(rows[0]!.textContent!) && /Fits this computer/.test(rows[0]!.textContent!), "size and fit");
    ok(/Not tested by Nitpicky/.test(own()!.querySelector(".model")!.textContent!) && /Apache 2\.0/.test(own()!.querySelector(".model")!.textContent!), "said before Download");
    await click(ownButton("Show all 5 files"));
    ok(/more memory than this computer has/.test([...own()!.querySelectorAll(".file")].at(-1)!.textContent!), "too big is a warning");
    ok(![...own()!.querySelectorAll<HTMLButtonElement>(".file button")].at(-1)!.disabled, "and only a warning");
    await click(ownButton("Back to results"));
    await until(ownButton(/someone|odd/), "the results again");
    eq(backend.calls.filter(([c]) => c === "hub_search").length, 1, "without asking again");
  }],
  ["your own model: Download shows how far it is, can be cancelled, then the model is in use", async () => {
    let release = holdOwn();
    await atOwn(); await click(() => ownRadio());
    release(); await searchFor("https://huggingface.co/unsloth/Qwen3.5-2B-GGUF");
    await until(() => own()!.querySelector(".file"), "a link opens the model");
    release = holdOwn();
    await click(ownButton("Download"));
    await until(ownButton("Cancel"), "Cancel");
    await emit("model-download", 42);
    await until(ownButton("Downloading… 42%"), "the percent");
    ok(!(ownButton("Cancel")() as HTMLButtonElement).matches(":disabled"), "Cancel can be pressed");
    await click(ownButton("Cancel"));
    ok(backend.calls.some(([c]) => c === "model_cancel"), "cancelled");
    ownSide.error = "The download was cancelled."; release();
    await until(() => ownSays() === "The download was cancelled.", "said");
    ownSide.error = ""; ownSide.gate = null; ownSide.seconds = 0.2;
    await click(ownButton("Download"));
    await until(() => ownSays() === "Works. Under a second a sentence.", "in use");
    eq(last("hub_get"), { job: "rewriter", repo: "unsloth/Qwen3.5-2B-GGUF", file: "Qwen3.5-2B-Q4_K_M.gguf" }, "the file");
    ok(ownRadio()!.checked, "chosen");
  }],
  ["your own model: a search that fails says why, and one that finds nothing says so", async () => {
    await atOwn(); await click(() => ownRadio());
    ownSide.error = "Paste a Hugging Face link, or download the file and choose it here.";
    await searchFor("https://evil.com/x");
    await until(() => ownSays() === ownSide.error, "why");
    ownSide.error = ""; ownSide.found = [];
    await searchFor("zzz");
    await until(() => /Nothing found/.test(own()!.textContent!), "nothing found");
    eq(ownSays(), "", "the earlier error is gone");
  }],
  ["your own model: a name is only text, and a long one doesn't widen the popup", async () => {
    await atOwn();
    ok(own()!.textContent!.includes("<b>bold</b><img src=x>") && !own()!.querySelector("img"), "text");
    for (const el of [q(".panels")!, document.documentElement]) ok(el.scrollWidth <= el.clientWidth, `${el.className}: ${el.scrollWidth} in ${el.clientWidth}`);
    await click(ownButton("Change"));
    ownSide.model.files[0].name = "y".repeat(200) + ".gguf"; ownSide.found[0].repo = "o/" + "z".repeat(96);
    await searchFor("x"); await click(ownButton(/zzz/)); await until(() => own()!.querySelector(".file"), "the files");
    await sleep(300);
    for (const el of [q(".panels")!, document.documentElement]) ok(el.scrollWidth <= el.clientWidth, `${el.className}: ${el.scrollWidth} in ${el.clientWidth}`);
  }, { rewriter: "own", ownRewriter: { ...GEMMA, name: "<b>bold</b><img src=x>" + "w".repeat(200) } }],
  ["your own grammar model: Settings names it, a missing file says so, and Home keeps checking with Standard", async () => {
    await tabTo("settings");
    ok(/Your own model/.test((await until(() => q("#open-model"), "the row")).textContent!), "named");
    backend.missing = [["own", "its file isn't at C:\\gone.gguf"]];
    await emit("popup-shown");
    await until(() => /isn't set up/.test(q("#open-model")!.textContent!), "the row says so");
    await openPage("model");
    await until(() => /Not set up: its file isn't at C:\\gone\.gguf\. Standard is used until it is\./.test(own("grammar")!.textContent!), "why");
    await tabTo("home");
    ok(!/Add a model/.test(q(".hero")!.textContent!), "Standard still checks");
  }, { grammar_model: "own", ownGrammar: GEMMA }],
  ["Tools: the rewriter's switch sits under the rewriter choices and checks the rewriter", async () => {
    await tabTo("tools");
    const sw = await until(() => gpuSwitch("the rewriter"), "the rewriter switch");
    ok(q('[aria-label="Rewriter"]')!.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING, "under the rewriter choices");
    await click(() => sw);
    await until(() => last("gpu_check"), "the check");
    eq(last("gpu_check").section, "rewriter", "the rewriter section");
    await until(() => gpuNote("rewriter").startsWith("Measured on your graphics card: 0.40 s a passage"), "a passage is its unit");
  }],
  ["Settings > Dictation has its own switch, and checks the speech model on a card", async () => {
    await openPage("dictation");
    const sw = await until(() => gpuSwitch("dictation"), "the dictation switch");
    ok(q("#dictation-on")!.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING, "on the Dictation page");
    await click(() => sw);
    await until(() => last("gpu_check")?.section === "dictation", "the dictation check");
    await until(() => gpuNote("dictation").includes("a clip"), "a clip is its unit");
  }, { dictation: { on: true, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" } }],
];

// Tests that start the page themselves (they need it hidden, so they do not wait for it to be ready).
const alone: [string, () => Promise<void>][] = [
  ["a popup that starts hidden reads nothing from the app until it is shown", async () => {
    const real = Object.getOwnPropertyDescriptor(Document.prototype, "visibilityState")!;
    Object.defineProperty(document, "visibilityState", { configurable: true, get: () => "hidden" });
    const m = start();
    try {
      await sleep(400);
      eq(backend.calls.map(([c]) => c), [], "no invoke while hidden");
      await emit("popup-shown");
      await until(() => backend.calls.some(([c]) => c === "status"), "the first read when shown");
    } finally {
      delete (document as any).visibilityState;
      Object.defineProperty(Document.prototype, "visibilityState", real);
      m.stop();
    }
  }],
];

async function runTests() {
  const out = document.getElementById("results")!;
  // Written once at the end: the runner takes the first text it sees.
  const lines: string[] = [];
  const say = (line: string) => lines.push(line);
  let failed = 0;
  for (const [name, run, over] of tests) {
    const m = start(over);
    try {
      await ready();
      await run();
      say(`ok - ${name}`);
    } catch (e) {
      failed++;
      say(`FAILED - ${name}: ${(e as Error).message}`);
    }
    m.stop();
  }
  for (const [name, run] of alone) {
    try {
      await run();
      say(`ok - ${name}`);
    } catch (e) {
      failed++;
      say(`FAILED - ${name}: ${(e as Error).message}`);
    }
  }
  const covered = new Set<string>();
  for (const d of drives) {
    const m = start(d.over);
    try {
      await ready();
      await d.run();
      d.keys.forEach((k) => covered.add(k));
      say(`ok - changing ${d.keys.join(", ")} through its control saves it (${JSON.stringify(lastChange())})`);
    } catch (e) {
      failed++;
      say(`FAILED - changing ${d.keys.join(", ")}: ${(e as Error).message}`);
    }
    m.stop();
  }
  const keys = Object.keys(map).filter((k) => k !== "_about");
  const missing = keys.filter((k) => !covered.has(k) && !AUTOMATIC.includes(k));
  if (missing.length) { failed++; say(`FAILED - settings with no control tested: ${missing.join(", ")}`); }
  else say(`ok - all ${keys.length} settings are in the popup (${AUTOMATIC.length} are set by Rust)`);
  say(failed ? `${failed} FAILED` : `${tests.length + alone.length + drives.length + 1} passed`);
  out.textContent = `${lines.join("\n")}\n`;
}

// The controls on their own (?shot=controls): a switch, a checkbox, a radio pair and the slider, as the screenshots and the keyboard tests use them.
function controls(theme: string | null) {
  document.getElementById("app")!.innerHTML = `<div style="padding:16px;max-width:360px;background:var(--page);color:var(--ink);font:14px var(--font)">
    <div class="group" style="background:var(--surface);border:1px solid var(--line);border-radius:14px;padding:6px 14px;display:grid;gap:12px">
      <label style="display:flex;justify-content:space-between;align-items:center">Switch<input class="switch" type="checkbox" id="c-switch" /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Switch on<input class="switch" type="checkbox" id="c-switch-on" checked /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Checkbox<input class="check" type="checkbox" id="c-check" /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Checkbox checked<input class="check" type="checkbox" id="c-check-on" checked /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Checkbox off<input class="check" type="checkbox" id="c-check-off" disabled /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Radio A<input class="radio" type="radio" name="c-r" id="c-radio-a" checked /></label>
      <label style="display:flex;justify-content:space-between;align-items:center">Radio B<input class="radio" type="radio" name="c-r" id="c-radio-b" /></label>
      <label style="display:flex;align-items:center;gap:8px">Speed<span id="c-slider-host" style="flex:1;display:flex"></span><output id="c-out" style="min-width:2.6em;text-align:right">1.0×</output></label>
    </div></div>`;
  let v = 1;
  mount(Slider, { target: document.getElementById("c-slider-host")!, props: { id: "c-slider", label: "Reading speed", min: 0.7, max: 1.5, step: 0.1, get value() { return v; }, set value(n: number) { v = n; document.getElementById("c-out")!.textContent = `${n.toFixed(1)}×`; }, onchange: (n: number) => ((window as any).__changed = n) } });
  document.documentElement.dataset.theme = theme ?? "light";
  document.body.dataset.ready = "1";
}

const params = new URLSearchParams(location.search);
// --- the screenshots (scripts/popup-shots.mjs): ?shot=home | tools | settings | settings:<page>, as settings:model or settings:words
async function shot(spec: string, theme: string | null) {
  if (theme) document.documentElement.dataset.theme = theme;
  document.documentElement.style.background = theme === "dark" ? "#c9c4b8" : "#4a4f59";
  const rich: Partial<Settings> = {
    never: ["slack.exe", "teams.exe"], apps_on: [], rules: { capitals: false }, dictionary: ["kubernetes", "nitpicky", "zed"], dictation: { on: true, level: "b", model: "stand-in-a", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar" }, readAloud: true, wordLookup: true,
    ignored: [{ key: "a".repeat(40), original: "their is", replacement: "there is", context: "but their is a problem.", at: 5 }, { key: "b".repeat(40), original: "teh", replacement: "the", context: "saw teh cat on", at: 6 }],
  };
  if (spec === "controls") return controls(theme);
  // &gpu=<section>:<state> shows a graphics card switch: passed, slower, different, failed, toobig (a card too small), menu (on, with the dropdown shown as a list).
  const [gpuSection, gpuState] = (params.get("gpu") ?? "").split(":");
  if (gpuState === "menu") (rich as any)[`${gpuSection}Gpu`] = gpuOn();
  start(rich);
  backend.now = { app: "winword.exe", checked: true, suggestions: 4 };
  backend.deberta = params.has("deberta"); // &deberta: DeBERTa-large's file is there
  // &starting: just started, with the grammar model and the rewriter still loading.
  if (params.has("starting")) {
    backend.steps = [["Grammar model", "loading"], ["Model server", "ready"], ["Rewriter", "loading"], ["Dictation", "failed"]].map(([name, at]) => ({ name: name!, at: at! }));
    await until(() => q(".steps") && q(".hero")?.dataset.state === "starting", "the start", 5000);
    await sleep(700);
    document.body.dataset.ready = "1";
    return;
  }
  // &failed: the model server didn't start (its row on Home); &failed=server: its troubleshooting page.
  if (params.has("failed")) {
    backend.trouble.failures = [{ part: "server", why: "The model server isn't running: port 8080 is taken by another program." }];
    await until(() => q(".failed button"), "its row", 5000);
    if (params.get("failed")) { await click(".failed button"); await until(() => q('[data-check="port"]')?.dataset.at === "failed", "the checks"); }
    await sleep(700);
    document.body.dataset.ready = "1";
    return;
  }
  await ready();
  if (gpuSection) {
    backend.gpu.cards = gpuState === "toobig" ? [{ ...RTX, refusal: { kind: "tooBig", needsGb: 8.14, hasGb: 6 } }, ARC] : gpuState === "menu" ? [RTX, { ...ARC, refusal: { kind: "tooBig", needsGb: 8.14, hasGb: 6 } }] : [RTX];
    backend.gpu.verdict = { passed: { kind: "passed", cpuS: 1.2, gpuS: 0.4, slower: false }, slower: { kind: "passed", cpuS: 0.09, gpuS: 0.31, slower: true }, different: { kind: "different", same: 6, of: 10 }, failed: { kind: "failed", why: "The graphics card driver stopped answering." } }[gpuState!] ?? backend.gpu.verdict;
  }
  const [tab, page] = spec.split(":");
  if (page) await openPage(page);
  else await tabTo(tab!);
  if (gpuSection) {
    const box = await until(() => q<HTMLElement>(`.gpu[data-section="${gpuSection}"]`), "the graphics card switch");
    if (gpuState === "menu") { const sel = await until(() => gpuSelect(gpuSection), "the dropdown"); sel.size = sel.options.length; }
    else { await click(() => gpuSwitch(({ grammar: "grammar", rewriter: "the rewriter", dictation: "dictation" } as any)[gpuSection])); await sleep(300); }
    box.scrollIntoView({ block: "center" });
  }
  // &own=<job>:<state> shows the writer's own model: open (the panel), found (a search), files (one model), used (one in use, being removed).
  const [ownJob, ownState] = (params.get("own") ?? "").split(":");
  if (ownState) {
    if (ownState === "used") Object.assign(backend.settings, { rewriter: "own", ownRewriter: { ...GEMMA, name: ownSide.model.files[0].name.replace(".gguf", ""), license: "Apache 2.0", downloaded: true } });
    if (ownState === "used") { await emit("popup-shown"); await until(() => ownRadio(ownJob)!.checked, "in use"); }
    await click(() => own(ownJob)!.querySelector<HTMLElement>("button.text"));
    if (ownState === "used") await click(ownButton("Remove", ownJob));
    if (ownState === "found" || ownState === "files") await searchFor("qwen 2b");
    if (ownState === "files") await click(ownButton(/GGUF/, ownJob));
    await sleep(300);
    const at = ownState === "used" ? byText(".own h3", "Hugging Face") : ownState === "open" ? own(ownJob) : null;
    if (at) q(".panels")!.scrollTop += at.getBoundingClientRect().top - q(".panels")!.getBoundingClientRect().top;
  }
  const scroll = params.get("scroll") ?? ""; // pixels, or the id of what to bring to the top
  if (Number(scroll)) document.querySelector(".panels")!.scrollTo({ top: Number(scroll) });
  else if (scroll) {
    const box = document.querySelector(".panels")!;
    box.scrollTop += document.getElementById(scroll)!.getBoundingClientRect().top - box.getBoundingClientRect().top;
  }
  await sleep(700);
  document.body.dataset.ready = "1";
}

// popup-test.html?published: "A new version is out", which has nothing to ask before the release (extension/lib/release.ts).
async function updateTests() {
  const asked: string[] = [], lines: string[] = [], realFetch = window.fetch;
  let latest = "99.0.0";
  window.fetch = async (url: any, ...rest: any[]) => (String(url).includes("version.json") ? (asked.push(String(url)), { ok: true, json: async () => ({ desktop: latest }) } as any) : realFetch(url, ...rest));
  const line = () => q("#update-line");
  const run = async (name: string, over: Partial<Settings>, work: () => Promise<void>) => {
    localStorage.removeItem("nitpicky-update");
    asked.length = 0;
    const m = start(over);
    try { await ready(); await work(); lines.push(`ok - ${name}`); } catch (e) { lines.push(`FAILED - ${name}: ${(e as Error).message}`); }
    m.stop();
  };
  await run("a newer version is said once on Home, its link opens through Rust, and showing the popup again doesn't ask again", {}, async () => {
    await until(() => /Nitpicky 99\.0\.0 is out/.test(line()?.textContent ?? ""), "the line");
    await click("#update-line a");
    eq(last("open_link")?.url, "https://github.com/nitpicky-app/nitpicky/releases/latest", "the link");
    await emit("popup-shown");
    await sleep(200);
    eq(asked.length, 1, "one ask");
  });
  await run("with the switch off nothing is asked", { updateCheck: false }, async () => {
    await sleep(300);
    ok(!asked.length && !line(), "nothing");
  });
  latest = "0.0.1";
  await run("the newest version says nothing", {}, async () => {
    await until(() => asked.length === 1, "the ask");
    await sleep(100);
    ok(!line(), "no line");
  });
  await run("a model that isn't here has a Download button, which asks for that model and shows how far it is", {}, async () => {
    backend.missing = [["thorough", "model.onnx isn't in Thorough's folder"]];
    await openPage("model");
    const words = () => [...document.querySelectorAll(".model-choice button")].map((b) => b.textContent!.trim()).join(" | ");
    await until(() => /Download Thorough \| Download DeBERTa-large/.test(words()), "a button on each model that isn't here, and only there", 8000);
    let end = () => {};
    backend.modelGet = new Promise((r) => (end = r));
    await click(() => byText(".model-choice button", "Download Thorough"));
    await until(() => last("model_get")?.id === "thorough", "the model asked for");
    await emit("model-download", 42);
    await until(() => /Downloading… 42% \| Cancel/.test(words()), "how far it is");
    ok(byText<HTMLButtonElement>(".model-choice button", "Download DeBERTa-large")!.disabled, "one at a time");
    backend.missing = [];
    end();
    await until(() => !/Thorough/.test(words()), "and then it is a model like the others", 8000);
  });
  const failed = lines.filter((l) => l.startsWith("FAILED")).length;
  document.getElementById("results")!.textContent = [...lines, failed ? `${failed} FAILED` : `${lines.length} passed`].join("\n");
}

if (params.has("published")) void updateTests();
else if (params.get("shot")) shot(params.get("shot")!, params.get("theme"));
else runTests().catch((e) => { document.getElementById("results")!.textContent += `CRASHED ${e}\n`; });
