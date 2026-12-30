// The setup cards in both apps. The speech manifest is also the source of speech_models.rs.
import { DESK_MODELS, MODELS } from "./models.ts";
import speech from "./dictation-models.json" with { type: "json" };
import "../public/model-catalog.js";

export type App = "extension" | "desktop";
export type Use = "grammar" | "rewrite" | "dictation" | "read";
// ram is null where the memory of a model hasn't been measured (the 4B rewriter).
// suits: what the model is for, in a sentence, where there is a choice.
export type Pick = { use: Use; title: string; id: string; name: string; mb: number; ram: number | null; suits?: string };
// The model picked for each use; a use that isn't there gets its default.
export type Chosen = Partial<Record<Use, string>>;
export const initialPicks: Use[] = ["grammar"];

type Extra = { name: string; size: string; file: string; downloadGb: number; memoryGb?: number; secondsPer100Words?: number; secondsPer100WordsBest4?: number; minLlamaBuild?: number; speedLabel?: string };
// browser: its figures in the extension, where they differ from the desktop app's.
type Rewriter = Extra & { browser: { memoryGb: number; secondsPer100WordsBest4: number } };
export const catalog = (globalThis as any).NitpickyCatalog as {
  REWRITER: Rewriter; REWRITER_4B: Rewriter; READER: Extra; DEFAULT_VOICE: string;
  readMemory: () => Promise<{ capacity: number } | null>;
};
export const rewriters = [catalog.REWRITER, catalog.REWRITER_4B];
const rewritersIn = (app: App) => rewriters.map((w) => (app === "desktop" ? w : { ...w, ...w.browser }));
export const writingDefault = (gb?: number | null) => gb && gb < 8 ? "light" : "standard";
const TITLES: Record<Use, string> = { grammar: "Fix my writing", rewrite: "Rewrite on request", dictation: "Dictation", read: "Read aloud" };
// Firefox can't record in the background, so dictation isn't offered there (public/firefox.js sets this before any page script runs).
export const canDictate = !(globalThis as any).NitpickyNoDictation;
// Nor can Firefox run the rewriter: there it stays the desktop app's.
export const canRewrite = !(globalThis as any).NitpickyNoRewriter;
const USES = (Object.keys(TITLES) as Use[]).filter((use) => use !== "dictation" || canDictate);

// The default model's id for a use.
const recommended = (use: Use, gb?: number | null) =>
  use === "grammar" ? writingDefault(gb) : use === "rewrite" ? catalog.REWRITER.size.toLowerCase()
  : use === "dictation" ? speech.find(m => m.role === "balanced")!.id : catalog.DEFAULT_VOICE;

const rewriterSuits = (w: Extra) => (w.size === catalog.REWRITER.size ? "For everyday use." : "For the best rewrites when you can wait.")
  + ` About ${Math.round(w.secondsPer100WordsBest4!)} seconds for 100 words.`;

// Every model this app can download for a use, from the catalogs, the recommended one (for `gb` of memory) first. The read-aloud voice has one model: one entry,
// and no chooser.
export function options(app: App, use: Use, gb?: number | null): Pick[] {
  const first = (list: Pick[]) => [...list.filter(m => m.id === recommended(use, gb)), ...list.filter(m => m.id !== recommended(use, gb))];
  const make = (id: string, name: string, mb: number, ram: number | null | undefined, suits?: string): Pick => ({ use, title: TITLES[use], id, name, mb, ram: ram ?? null, suits });
  if (use === "grammar") return first((app === "desktop" ? DESK_MODELS : MODELS).map(m => make(m.id, m.name, m.downloadMb, parseFloat(m.memory!), m.suits)));
  if (use === "rewrite") {
    const list = app === "desktop" || canRewrite ? rewritersIn(app) : [catalog.REWRITER];
    return first(list.map(w => make(w.size.toLowerCase(), w.name + " " + w.size, w.downloadGb * 1000, w.memoryGb, rewriterSuits(w))));
  }
  if (use === "dictation") return speech.filter(m => m.apps.includes(app)).map(m => make(m.id, m.name, m.downloadMb, m.memoryGb));
  return [make(catalog.DEFAULT_VOICE, catalog.READER.name, catalog.READER.downloadGb * 1000, catalog.READER.memoryGb)];
}

export function defaults(app: App, gb?: number | null, chosen: Chosen = {}): Pick[] {
  return USES.map(use => {
    const list = options(app, use);
    return list.find(m => m.id === chosen[use]) ?? list.find(m => m.id === recommended(use, gb)) ?? list[0]!;
  });
}

export const isRecommended = (m: Pick, gb?: number | null) => m.id === recommended(m.use, gb);
// A quiet note for a model this computer may struggle to hold, or "" (memory in GB; unknown means no note).
export const memoryNote = (m: Pick, gb?: number | null) =>
  gb && m.ram && m.ram > gb * 0.6 ? `Needs about ${m.ram} GB of memory; this computer has ${+gb.toFixed(1)} GB.` : "";

export const size = (mb: number) => mb < 1000 ? `${Math.round(mb)} MB` : `${+(mb / 1000).toFixed(1)} GB`;
export const total = (list: Pick[]) => ({
  mb: list.reduce((n, m) => n + m.mb, 0),
  ram: +list.reduce((n, m) => n + (m.ram ?? 0), 0).toFixed(2),
});
