// The checks behind the extension's troubleshooting pages (setup.html#fix-<part>), as troubleshoot.rs's are the desktop app's: they only read, each
// has a time limit, and one that can't finish is "unknown", never passed.
import type { Result, Topic } from "./troubleshoot.ts";
import { BROWSER, items, megabytes } from "./downloads.ts";
import { GRAMMAR_FILES, THOROUGH_FILES, filesIn, speechFilesIn } from "./model-files.ts";
import { deskName, type Desk } from "./models.ts";

export type Part = "model" | "desktop" | "download" | "dictation" | "nothing";
type File = { name: string; size: number };
/** The browser calls, replaced in tests. */
export type Deps = {
  get: (defaults: Record<string, unknown>) => Promise<any>; send: (message: { type: string } & Record<string, unknown>) => Promise<any>;
  files: (slot: "grammar" | "grammar-large") => Promise<File[]>; speech: (id: string) => Promise<File[]>;
  wasm: () => boolean; online: () => boolean; fetch: typeof fetch; space: () => Promise<StorageEstimate>;
  permission: () => Promise<PermissionState>; microphone: () => Promise<void>;
};
// The smallest module with a SIMD instruction: the engine's own WebAssembly needs SIMD.
const SIMD = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 10, 1, 8, 0, 65, 0, 253, 15, 253, 98, 11]);
const BROWSER_DEPS: Deps = {
  get: (defaults) => chrome.storage.local.get(defaults), send: (message) => chrome.runtime.sendMessage(message),
  files: filesIn, speech: speechFilesIn,
  wasm: () => typeof WebAssembly === "object" && WebAssembly.validate(SIMD), online: () => navigator.onLine, fetch: (...args) => fetch(...args), space: () => navigator.storage.estimate(),
  permission: () => navigator.permissions.query({ name: "microphone" as PermissionName }).then((p) => p.state),
  microphone: async () => { (await navigator.mediaDevices.getUserMedia({ audio: true })).getTracks().forEach((t) => t.stop()); },
};

const LOADING = "Loading the model…", WRONG = "She go to school every day.", LIMIT = 5_000, LOAD_LIMIT = 60_000;
export const TOPICS: Record<Part, Topic> = {
  model: { title: "The model didn't load", checks: [{ id: "files", name: "The model's files are in this browser" }, { id: "wasm", name: "This browser can run the model" }, { id: "engine", name: "The model loads and answers", doing: LOADING }] },
  desktop: { title: "The desktop app wasn't found", checks: [{ id: "ports", name: "The desktop app answers" }, { id: "model", name: "It has a grammar model" }] },
  download: { title: "The download failed", checks: [{ id: "online", name: "The browser is online" }, { id: "site", name: "The download site answers" }, { id: "space", name: "There is enough free space" }] },
  dictation: { title: "Dictation didn't work", checks: [{ id: "files", name: "Dictation is on and has a speech model" }, { id: "allowed", name: "The microphone is allowed" }, { id: "microphone", name: "The microphone opens" }] },
  nothing: { title: "Nothing gets underlined", checks: [{ id: "on", name: "Checking is on" }, { id: "sites", name: "Your sites are checked" }, { id: "model", name: "There is a grammar model" }, { id: "sentence", name: "A sentence with a mistake gets a suggestion", doing: LOADING }] },
};

const passed = (say?: string): Result => ({ at: "passed", say });
const unknown = (say: string): Result => ({ at: "unknown", say });
const failed = (say: string, more: Partial<Result> = {}): Result => ({ at: "failed", say, ...more });
const ADD = { action: { id: "add-model", label: "Add the model" } };
const DICTATION = { action: { id: "open-dictation", label: "Open Dictation" } };
// Named only when it isn't there whole: an empty file is a copy that broke off.
const lacks = (have: File[], need: string[]) => need.filter((n) => !have.some((f) => f.name === n && f.size > 0));

async function modelFiles(d: Deps): Promise<Result> {
  const { engine } = await d.get({ engine: "tagger" });
  if (!String(engine).startsWith("tagger")) return failed("No grammar model has been added to this browser.", ADD);
  const small = lacks(await d.files("grammar"), GRAMMAR_FILES);
  if (small.length) return failed(`These files are missing: ${small.join(", ")}.`, ADD);
  const large = engine === "tagger-thorough" ? lacks(await d.files("grammar-large"), THOROUGH_FILES) : [];
  return large.length ? failed(`Thorough is missing these files: ${large.join(", ")}.`, ADD) : passed();
}

type Port = { port: number; at: "nitpicky" | "starting" | "other" | "slow" | "none" };
const CHECKS: Record<Part, Record<string, (d: Deps) => Promise<Result>>> = {
  model: {
    files: modelFiles,
    wasm: async (d) => (d.wasm() ? passed() : failed("WebAssembly is turned off, or this browser is too old for it.", { fix: "Update the browser, and turn WebAssembly on if its settings have it off." })),
    engine: async (d) => {
      const r = await d.send({ type: "nitpicky-try-engine" });
      if (typeof r?.ok !== "boolean") return unknown("The extension didn't answer. Reload it on the browser's extensions page.");
      return r.ok ? passed() : failed(r.error || "The model didn't answer.", { fix: "Add the model again. If that doesn't help, restart the browser.", ...ADD });
    },
  },
  desktop: {
    ports: async (d) => {
      const ports: Port[] = await d.send({ type: "nitpicky-find-desk" });
      const at = (what: Port["at"]) => ports.find((p) => p.at === what)?.port;
      if (at("nitpicky")) return passed(`It answered on port ${at("nitpicky")}.`);
      if (at("starting")) return failed("The desktop app is still starting.", { fix: "Give it a moment, then run the checks again." });
      if (at("other")) return failed(`Something answers on port ${at("other")}, but it isn't Nitpicky.`, {
        fix: "Start the Nitpicky desktop app. It uses another port when that one is taken.", command: "Get-NetTCPConnection -LocalPort 8080,18080,28080 -State Listen" });
      if (at("slow")) return unknown(`Port ${at("slow")} didn't answer in time. If Nitpicky is open, it may be busy: run the checks again in a moment.`);
      return failed("Nothing answered on this computer.", { fix: "Start Nitpicky from the Start menu, then run the checks again.", action: { id: "get-desktop", label: "Get the desktop app" }, command: "Get-Process nitpicky*" });
    },
    model: async (d) => {
      const desk: Desk | undefined = (await d.send({ type: "nitpicky-status" }))?.desk;
      if (desk?.present) return passed(`It uses ${deskName(desk.running, desk.ownGrammar)}.`);
      return desk?.model ? failed(desk.notice || "The desktop app has no grammar model running.", { fix: "Add one in the desktop app's Settings, under Model." }) : unknown("The desktop app has to answer first.");
    },
  },
  download: {
    online: async (d) => (d.online() ? passed() : failed("The browser is offline.", { fix: "Connect to the internet, then download again. It carries on from where it stopped." })),
    site: async (d) => {
      const small = items("standard").find((f) => f.name === "config.json")!;
      const r = await d.fetch(small.url, { cache: "no-store" }).catch(() => null);
      if (!r) return failed("The download site couldn't be reached.", { fix: "A firewall, a proxy or a blocker may be stopping huggingface.co." });
      if ([401, 403, 404].includes(r.status)) return failed("The models can't be downloaded yet.");
      return r.ok ? passed() : failed(`The download site answered with an error (${r.status}).`, { fix: "Try again later." });
    },
    space: async (d) => {
      const { quota, usage } = await d.space();
      if (quota === undefined || usage === undefined) return unknown("The browser doesn't say how much space is free.");
      const free = Math.max(0, Math.round((quota - usage) / 1e6));
      // Which download failed isn't known here: the first model that wouldn't fit is named.
      const needs = [["Standard", megabytes(BROWSER.standard)], ["Thorough", megabytes(BROWSER.standard) + megabytes(BROWSER.thorough)]] as const;
      const short = needs.find(([, mb]) => free < mb);
      return short ? failed(`Only ${free} MB is free for the browser. ${short[0]} needs ${short[1]} MB.`, { fix: "Free some space on the disk, then download again." }) : passed();
    },
  },
  dictation: {
    files: async (d) => {
      const route = (globalThis as any).NitpickyDictationRoute, saved = route.normalize((await d.get({ dictation: null })).dictation);
      if (!saved.on) return failed("Dictation is turned off.", DICTATION);
      if ((await d.send({ type: "nitpicky-desk" }))?.dictation?.on) return passed("The desktop app's speech model is used.");
      const missing = lacks(await d.speech(saved.model), route.MODELS.find((m: { id: string }) => m.id === saved.model).files);
      return missing.length ? failed(`The speech model's files are missing: ${missing.join(", ")}.`, DICTATION) : passed();
    },
    allowed: async (d) => {
      const state = await d.permission();
      if (state === "granted") return passed();
      if (state === "denied") return failed("The browser blocked the microphone for Nitpicky.", { fix: "Click the icon beside this page's address, allow the microphone, then run the checks again." });
      return failed("Nitpicky hasn't been allowed to use the microphone yet.", { action: { id: "allow-microphone", label: "Allow the microphone" } });
    },
    microphone: async (d) => {
      if ((await d.permission()) !== "granted") return unknown("Allow the microphone first."); // opening it would ask
      try { await d.microphone(); return passed(); } catch (e) {
        return (e as Error).name === "NotFoundError" ? failed("No microphone was found.", { fix: "Plug one in, or turn it on in Windows' sound settings." })
          : failed("The microphone couldn't be opened.", { fix: "Another program may be using it, or Windows may be blocking it: Settings, Privacy & security, Microphone." });
      }
    },
  },
  nothing: {
    on: async (d) => {
      const s = await d.get({ enabled: true, checkWriting: true });
      return s.enabled !== false && s.checkWriting !== false ? passed() : failed("Checking is turned off.", { action: { id: "turn-on", label: "Turn on" } });
    },
    // How many sites, never which: the details may be sent to someone.
    sites: async (d) => {
      const { siteMode, onlySites, paused } = await d.get({ siteMode: "all", onlySites: [], paused: [] });
      const n = (list: string[]) => `${list.length} ${list.length === 1 ? "site" : "sites"}`;
      if (siteMode === "only") return onlySites.length ? passed(`Only the ${n(onlySites)} on your list ${onlySites.length === 1 ? "is" : "are"} checked.`)
        : failed("Only the sites on your list are checked, and none is on the list.", { fix: "Open the popup on the site and turn it on, or change Sites in the popup's Settings." });
      return passed(paused.length ? `It is turned off on ${n(paused)}. Sites, in the popup's Settings, lists them.` : undefined);
    },
    model: async (d) => ((await d.send({ type: "nitpicky-desk" }))?.present ? passed("The desktop app's model is used.") : modelFiles(d)),
    sentence: async (d) => {
      const r = await d.send({ type: "nitpicky-tag", sentence: WRONG });
      if (r?.again) return unknown("The desktop app is still loading its model.");
      if (typeof r?.content !== "string") return failed("The model didn't answer.", { action: { id: "fix-model", label: "Find out why" } });
      return r.content.trim() === WRONG ? failed("The model answered, but found nothing in a sentence with a mistake.", { fix: "Verb agreement may be turned off under Customize rules. If it isn't, add the model again." }) : passed("Checking works. Click into a text box and write a few words to see it.");
    },
  },
};

export function runCheck(part: Part, id: string, deps?: Partial<Deps>, limit?: number): Promise<Result> {
  const check = Object.hasOwn(CHECKS, part) && Object.hasOwn(CHECKS[part], id) ? CHECKS[part][id] : undefined;
  if (!check) return Promise.resolve(unknown("There is no such check."));
  const ms = limit ?? (TOPICS[part].checks.find((c) => c.id === id)?.doing ? LOAD_LIMIT : LIMIT);
  let timer: ReturnType<typeof setTimeout>;
  const late = new Promise<Result>((resolve) => { timer = setTimeout(() => resolve(unknown("This check took too long.")), ms); });
  return Promise.race([check({ ...BROWSER_DEPS, ...deps }).catch(() => unknown("This check couldn't finish.")), late]).finally(() => clearTimeout(timer));
}
