// What the tray popup says (Popup.svelte): the pure part, so a node test can run it (tests/popup.test.mjs).
import type { Box } from "./boxes.ts";
import type { ModelId } from "./models.ts";
import type { Ignored } from "./memory.ts";
import type { Overrides } from "./rules.ts";
import type { GpuChoice } from "./gpu.ts";

export type Now = { app: string | null; checked: boolean; suggestions: number };

/// settings.rs's Dictation: off until turned on; level a (exactly as said), b (clean up, the default); live "bar" or "type"; mode "hold" or "toggle"; layout "auto", "always" or "off" (Lay out emails).
export type Dictation = { on: boolean; level: "a" | "b"; model: string; mic: string; mode: "hold" | "toggle"; shortcut: string; live: "bar" | "type"; layout: "auto" | "always" | "off"; fixes: "auto" | "suggest" };
export const DICTATION: Dictation = { on: false, level: "b", model: "", mic: "default", mode: "hold", shortcut: "Ctrl+Shift+Space", live: "bar", layout: "auto", fixes: "auto" };
/// settings.rs's OwnModel: a model of the writer's own.
export type OwnModel = { path: string; name: string; license: string; downloaded: boolean };
/// settings.rs's Settings, as the popup reads and changes it. Every change is saved at once (the extension popup's way): Rust checks it, saves
/// it and applies it, and answers with the notices; a refused change says why and nothing changes.
export type Settings = {
  checkWriting?: boolean; rewriteEnabled?: boolean;
  paused: boolean; never: string[]; apps_on: string[]; boxes: Box[]; check_new_apps: boolean; check_shortcut: string; pause_shortcut: string; accept_shortcut: string; grammar_dir: string; model_dir: string;
  llama_server: string | null; grammar_model: ModelId | "own"; theme: "match" | "light" | "dark"; rewriter: string; fast_rewrites: boolean; rules: Overrides;
  dictionary: string[]; ignored: Ignored[]; dialect: string; dialect_note: boolean;
  citations: boolean; readAloud: boolean; wordLookup: boolean; alwaysWordCount: boolean; voice: string; voiceSpeed: number; shareFeedback: boolean; updateCheck: boolean;
  dictation: Dictation;
  ownGrammar?: OwnModel | null; ownRewriter?: OwnModel | null;
  /// settings.rs's three "Use graphics card" choices (GpuSwitch.svelte).
  grammarGpu: GpuChoice; rewriterGpu: GpuChoice; dictationGpu: GpuChoice;
};
/// The pages over Settings: its five, and the long lists that open from them.
export type Page = "general" | "model" | "dictation" | "apps" | "yours" | "rules" | "words" | "ignored" | "boxes" | "sent" | "report" | "trouble";
/// commands.rs's StatusView.
export type Status = { checking: string; server: string; models: [string, string][]; notices: string[]; missing: [ModelId | "own", string][]; deberta?: boolean; starting?: Step[]; failures?: Failure[] };
/// troubleshoot.rs's Part and Failure: what isn't working, and its own reason.
export type Part = "server" | "grammar" | "rewriter" | "dictation" | "nothing";
export type Failure = { part: Part; why: string };
/// Each part's troubleshooting page, by its title.
export const FAILED: Record<Part, string> = {
  server: "Model server didn't start", grammar: "Grammar model didn't load", rewriter: "Rewriter didn't load", dictation: "Dictation didn't load", nothing: "Nothing gets underlined",
};
/// startup.rs: what still loads after the app's start; none once it is all there.
export type Step = { name: string; at: "loading" | "ready" | "failed" };
type Setup = Pick<Settings, "checkWriting" | "paused" | "grammar_model" | "check_new_apps" | "never" | "apps_on">;

export type Hero = { kind: "starting" | "paused" | "nomodel" | "nofield" | "skipped" | "clean" | "counts"; say: string; sub: string; button: "Pause" | "Resume" | "Get models" | null; suggestions: number };

/// The hero card on Home, in the extension's order of what matters: not started, paused, no model, no text box, an app that isn't checked,
/// then the counts. The chosen model's files missing means nothing can be checked.
export function hero(s: Setup | null, status: Pick<Status, "missing" | "checking"> | null, now: Now): Hero {
  const h = (kind: Hero["kind"], say: string, sub: string, button: Hero["button"], suggestions = 0): Hero => ({ kind, say, sub, button, suggestions });
  if (!s || !status) return h("starting", "Starting…", "Reading your settings.", null);
  if (s.paused) return h("paused", "Nitpicky is paused", "It isn't checking anything until you resume.", "Resume");
  if (s.checkWriting === false) return h("nofield", "Writing checks are off", "Turn them on under Settings, General.", "Pause");
  // Without its file a model of the writer's own gives way to Standard.
  const model = s.grammar_model === "own" ? "standard" : s.grammar_model;
  if (status.missing.some(([m]) => m === model)) return h("nomodel", "Add a model to start checking", "It takes a minute, and stays on this computer.", "Get models");
  if (status.checking === "Starting") return h("starting", "Starting…", "It checks your writing as soon as the grammar model is ready.", null);
  if (!now.app) return h("nofield", "Click into a text box", "Its suggestions show up here.", "Pause");
  if (!now.checked) return h("skipped", `${now.app} isn't checked`, "Turn it on under Settings, Apps.", "Pause");
  if (now.suggestions === 0) return h("clean", "Looks good", "Nothing to fix in this text box.", "Pause");
  return h("counts", "", "", "Pause", now.suggestions);
}

/// Home's rows for the parts that didn't start. With no grammar model at all, the hero already says so and how to add one.
export const failureRows = (status: Pick<Status, "failures"> | null, at: Hero["kind"]): (Failure & { title: string })[] =>
  (status?.failures ?? []).filter((f) => f.part !== "grammar" || at !== "nomodel").map((f) => ({ part: f.part, title: FAILED[f.part], why: f.why }));

/// The notices that aren't already a failed part's reason.
export const otherNotices = (status: Pick<Status, "failures" | "notices"> | null): string[] => (status?.notices ?? []).filter((n) => !status?.failures?.some((f) => f.why === n));

/// The Settings row for the apps list, as the extension's "Everywhere, except 2 sites".
export function appsLine(s: Setup): string {
  const n = (k: number) => `${k} ${k === 1 ? "app" : "apps"}`;
  // Only the apps turned on, and never wins.
  if (!s.check_new_apps) return `Only ${n(new Set(s.apps_on.filter((a) => !s.never.includes(a))).size)}`;
  const off = s.never.length;
  return off ? `Everywhere, except ${n(off)}` : "Everywhere";
}

/// How the model server says the rewriter is (ready, loading, not loaded, failed), or null when it isn't one of its models yet.
export const rewriterState = (models: [string, string][]): string | null => models.find(([id]) => /rewrit/i.test(id))?.[1] ?? null;

/// The rewriter's one choice, from the two settings behind it. The 4B is always the best of four, whatever an older file says about fast.
export const rewriterPace = (s: Pick<Settings, "rewriter" | "fast_rewrites">): "Fast" | "Normal" | "Best" | "Your own model" => (s.rewriter === "own" ? "Your own model" : s.rewriter === "4b" ? "Best" : s.fast_rewrites ? "Fast" : "Normal");

/// The red dot on the Settings tab: the chosen model can't be used.
export const tabAlert = (s: Setup | null, status: Pick<Status, "missing"> | null): boolean => !!s && s.checkWriting !== false && !!status && status.missing.some(([m]) => m === s.grammar_model);
