// The speed estimate for this computer, as the pages use it: the reference machine, the extension's details and test (background.js
// "nitpicky-machine"), and each card's line. The arithmetic is lib/speed.ts; nothing here leaves the computer.
import reference from "./speed-reference.json";
import { compareLine, figure, per10s, per100, type Info, type Reference } from "./speed";

export const REFERENCE = reference as unknown as Reference;
type Kind = "compute" | "memory";

// The extension's machine and test, with its own recorded timings. null: it couldn't say (no answer, an old worker).
export async function loadInfo(again = false): Promise<Info | null> {
  const reply = await chrome.runtime.sendMessage({ type: "nitpicky-machine", ...(again ? { again: true } : {}) }).catch(() => null);
  if (!reply?.machine) return null;
  const { timings } = await chrome.storage.local.get({ timings: {} }).catch(() => ({ timings: {} }));
  return { source: reply.source === "desktop" ? "desktop" : "browser", machine: reply.machine, bench: reply.bench ?? null, timings };
}

// Which of our two machines' times a figure scales from: the desktop's models by the desktop's, the browser's by the browser's. A
// browser test is a different harness from the desktop's, so for the desktop's models it is left out unless the desktop gave its own.
const reading = (info: Info | null, desk: boolean): Info | null => (info && desk && info.source !== "desktop" ? { ...info, bench: null } : info);

export const cardFigure = (model: { id: string; kind: Kind }, info: Info | null, desk: boolean) => figure(model.id, model.kind, desk ? "desktop" : "extension", reading(info, desk), REFERENCE, false);
// A rewriter's seconds per 100 words (llama-server models run on the desktop side, so by the desktop's figures).
export const cardPer100 = (seconds: number, info: Info | null) => per100(seconds, "memory", "desktop", reading(info, true), REFERENCE, false);
export const compare = (info: Info | null, desk: boolean) => (info?.machine ? compareLine(info.machine, reading(info, desk)?.bench ?? null, REFERENCE, desk ? "desktop" : "extension") : "");
// A speech model's seconds per 10 s of speech (the browser's), by this computer's details.
export const cardPer10s = (seconds: number, info: Info | null) => per10s(seconds, info, REFERENCE);
