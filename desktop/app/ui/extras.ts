// What the panel's and the word card's extras do, on the extension's own writing-tools.js (plain JS: it sets globalThis.NitpickyTools, and
// without a `chrome.runtime` it uses fetch, so it works in a webview as it does on the extension's demo page). Plain functions with
// `ask` and `fetch` as seams, so a node test can run them. Nothing here goes online unless its setting is on (the callers pass it).
import "../../../extension/public/writing-tools.js";

/* eslint-disable @typescript-eslint/no-explicit-any */
const tools = (): any => (globalThis as any).NitpickyTools;

export type Source = { title: string; doi: string; authors: string[]; year: number | null; venue: string };

/// Crossref's matches for `text` (the extension's `findSources`). The selected text leaves this computer, so it is only asked when `on`.
export async function findSources(text: string, on: boolean): Promise<Source[]> {
  if (!on) throw new Error("source lookups are off");
  return tools().findSources(text);
}

/// `selected` with the in-text citation inside its closing punctuation (content.js addCitation: "what they learned (Smith, 2020).").
export function withCitation(selected: string, source: Source): string {
  const t = tools();
  const spot: number = t.citationSpot(selected);
  return `${selected.slice(0, spot)} ${t.inTextCitation(source)}${selected.slice(spot)}`;
}

/// Add citation (content.js addCitation): the selection with its in-text citation, and what goes at the end of the writer's text (the
/// extension's `referenceAddition`: nothing if the source is listed already, a References heading if there isn't one). `readField` reads
/// the whole text; when it can't (a field with no text pattern, a very long text) the citation still goes in, with a `note` to say so.
export async function citationPlan(selected: string, source: Source, readField: () => Promise<string>): Promise<{ text: string; reference: string; note: string | null }> {
  const text = withCitation(selected, source);
  try {
    return { text, reference: tools().referenceAddition(await readField(), source), note: null };
  } catch {
    return { text, reference: "", note: "The reference list wasn't added, because this text can't be read in full. Use Copy to paste the reference where it belongs." };
  }
}

/// The source's "Open" link (content.js: `tools.doiLink`), or none without a DOI. It is opened by Rust, only on the writer's click.
export const sourceLink = (source: Source): string | null => (source.doi ? tools().doiLink(source.doi) : null);

/// A synonym swapped in for `word` takes on its capitals (content.js: `tools.matchCapitals`).
export const swapped = (word: string, chip: string): string => tools().matchCapitals(chip, word);

/// A synonym or opposite, and what Replace would put in for it (one form, two, or none).
export type Offer = { word: string; put: string[] };
/// The words for one meaning, under its name (empty for a word with one meaning); `also` marks Wiktionary's words in no group.
export type Meaning = { label: string; general: boolean; also?: boolean; words: Offer[] };
export type Entry = { word: string; phonetic?: string; audio?: string; source: string; note?: string; meanings: { part: string; definitions: { text: string; example?: string; slang?: boolean }[]; synonyms: Meaning[]; antonyms: Meaning[] }[] };
export type Looked = { state: "off" } | { state: "not-a-word" } | { state: "none" } | { state: "offline" } | { state: "ok"; entry: Entry };

// The extension's word list (synonyms and opposites), loaded with the first lookup.
const wordList = () => Promise.all([import("../../../extension/public/word-list.json", { with: { type: "json" } }),
  import("../../../extension/public/word-labels.json", { with: { type: "json" } })]).then(([list, labels]) => ({ ...list.default, labels: labels.default }));

async function dictionary(word: string): Promise<Looked> {
  try {
    const entry = await tools().lookupWord(word);
    return entry ? { state: "ok", entry } : { state: "none" };
  } catch {
    return { state: "offline" };
  }
}

/// The dictionary entry for one word (the extension's `lookupWord`), with the synonyms and opposites its card offers (`withOffers`):
/// only a single word ever leaves, and only when `on`.
export async function lookup(word: string, on: boolean): Promise<Looked> {
  if (!on) return { state: "off" };
  const t = tools();
  if (!t.isLookupWord(word)) return { state: "not-a-word" };
  const looked = await dictionary(word);
  if (looked.state !== "ok") return looked;
  return { state: "ok", entry: t.withOffers(await wordList().catch(() => null), word, looked.entry) };
}

/// The meaning of a synonym the card offered, which may be a phrase ("set up"): the entry as the dictionary has it.
export async function lookupChip(word: string, on: boolean): Promise<Looked> {
  if (!on) return { state: "off" };
  return tools().isDictionaryTitle(word) ? dictionary(word) : { state: "none" };
}

/// A person's recording of the word if there is one, then Read aloud's voice when it is on, then the system voice (content.js `sayWord`).
/// `readAloud` speaks through the app's voice; `system` is speechSynthesis (the last resort: it sounds robotic).
/// A recording or the system voice owns the end callback. Read aloud sends its own voice-state events.
export async function sayWord(entry: Pick<Entry, "word" | "audio">, how: { readAloud: ((word: string) => Promise<void>) | null; system: (word: string, ended: () => void) => void; play?: (url: string, ended: () => void) => Promise<boolean>; shown?: (state: "loading" | "speaking" | "idle") => void }): Promise<"recording" | "voice" | "system"> {
  how.shown?.("loading");
  const ended = () => how.shown?.("idle");
  const play = how.play ?? ((url, done) => tools().playRecording(url, done) as Promise<boolean>);
  if (entry.audio && tools().isRecordingUrl(entry.audio) && (await play(entry.audio, ended))) {
    how.shown?.("speaking");
    return "recording";
  }
  if (how.readAloud) {
    try {
      await how.readAloud(entry.word);
    } catch (e) {
      how.shown?.("idle");
      throw e;
    }
    return "voice";
  }
  how.system(entry.word, ended);
  how.shown?.("speaking");
  return "system";
}

/// What the panel says of the voice, by the state the voice window reports.
export const VOICE_STATUS: Record<string, string> = {
  loading: "Loading the voice. The first time, this downloads the model.",
  speaking: "Reading.",
  idle: "",
  failed: "Couldn't load the voice. Check your connection and try again.",
};
