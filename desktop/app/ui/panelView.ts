// What the suggestions panel (Panel.svelte) says and works out: the pure part, so a node test can run it (tests/panel.test.mjs). The
// extension's summary panel (content.js renderDash) is the model: its tabs, its type counts, its Stats tiles, its empty lines, its History.
import strings from "../../../extension/public/ui-strings.json" with { type: "json" };

/// One suggestion as the panel gets it (nitpicky_win::session::Item, the parts the page uses).
export type Entry = { id: number; original: string; replacement: string; reason: string; kind?: string | null; rule?: string | null; start?: number; key?: string; context?: string };
export type Status = string | Record<string, unknown>;
export type Change = { original: string; replacement: string };
export type Dismissed = Change & { key: string };
/// writing-tools.js textStats.
export type Stats = { words: number; characters: number; charactersNoSpaces: number; sentences: number; minutes: number; speakingMinutes: number; grade: number | null };

/// The tabs, in the extension's order.
export const TABS = [["suggestions", "Suggestions"], ["stats", "Stats"], ["history", "History"]] as const;
export type Tab = (typeof TABS)[number][0];

const tools = (): { textStats(t: string): Stats; plural(n: number, w: string): string; countLabel(s: Stats): string; shortMinutes(m: number): string } => (globalThis as any).NitpickyTools;
export const statsOf = (text: string): Stats => tools().textStats(text);
/// "12 words · 64 characters", the extension's pill and Stats count.
export const countLabel = (s: Stats): string => tools().countLabel(s);
export const plural = (n: number, word: string): string => tools().plural(n, word);
/// The pill's line for a selection (the extension's): its count, and how many suggestions overlap it, none said for none.
export const selectedLabel = (text: string, inside: number): string => `${countLabel(statsOf(text))} selected${inside ? ` · ${plural(inside, "suggestion")}` : ""}`;

/// The Stats tab's tiles, in the extension's order.
export function tiles(s: Stats): [string, string][] {
  const t = tools();
  return [
    [s.words.toLocaleString(), "Words"], [s.characters.toLocaleString(), "Characters"], [s.charactersNoSpaces.toLocaleString(), "No spaces"],
    [s.sentences.toLocaleString(), "Sentences"], [t.shortMinutes(s.minutes), "Min to read"], [t.shortMinutes(s.speakingMinutes), "Min to speak"],
  ];
}

/// The grade note under the tiles (the extension's words).
export const gradeNote = (s: Stats): string => (s.grade ? `Reads at about grade ${s.grade}. That's a rough estimate from word and sentence length.` : "A reading level appears once there are at least 30 words.");

/// "Grammar 2 · Spelling 1": how many suggestions of each type, in the extension's order; "" for none.
export function typeCounts(items: Pick<Entry, "kind">[]): string {
  const labels = strings.card.types as Record<string, string>;
  return Object.keys(labels)
    .map((kind): [string, number] => [labels[kind], items.filter((i) => (i.kind ?? "grammar") === kind).length])
    .filter(([, n]) => n)
    .map(([label, n]) => `${label} ${n}`)
    .join(" · ");
}

/// The chip in the header: the count, or what is going on.
export function chipText(count: number, status: Status): string {
  if (status === "Checking") return "Checking";
  return count === 1 ? "1 suggestion" : count === 0 ? "No suggestions" : `${count} suggestions`;
}

/// What the Suggestions tab says with no suggestions, by the check's state (the extension's words where it has them).
export function emptyLine(status: Status): string {
  if (status === "Checking") return "Still checking.";
  if (typeof status === "object") {
    if ("Error" in status) return String(status.Error);
    const done = status.Done as { partial?: boolean } | undefined;
    if (done?.partial) return "Part of this text is too long, or needed too many changes to suggest safely. It may not be error-free. Try shorter sentences.";
  }
  return "Nothing to fix";
}

/// Accept all takes only these: not one Nitpicky isn't sure of.
export const sure = (i: Entry): boolean => i.kind !== "maybe";
/// The button that shows the unsure ones, or hides them again.
export const unsureLabel = (n: number, shown: boolean): string => (shown ? "Hide unsure fixes" : `Show ${n} unsure ${n === 1 ? "fix" : "fixes"}`);

const same = (a: Change, b: Change) => a.original === b.original && a.replacement === b.replacement;

/// Accept all (the page does it one Accept at a time, each after the recheck of the one before: an Accept is only good for the text it was
/// checked on): the next suggestion to accept, the last in the text first so the ones before it keep their places, among the ones still on
/// the list that were there when Accept all was clicked (`todo`, spent one by one). Null when none is left.
export function nextToAccept(todo: Change[], items: Entry[]): Entry | null {
  const order = items.filter(sure).sort((a, b) => (b.start ?? b.id) - (a.start ?? a.id));
  return order.find((i) => todo.some((t) => same(t, i))) ?? null;
}
/// `todo` without one match of `done`.
export function spent(todo: Change[], done: Change): Change[] {
  const at = todo.findIndex((t) => same(t, done));
  return at < 0 ? todo : todo.filter((_, i) => i !== at);
}

/// The History lists: newest first, at most 50 each.
const KEEP = 50;
export const remember = <T>(list: T[], item: T): T[] => [item, ...list].slice(0, KEEP);

/// The History note (the extension's, for the desktop: the fixed list lasts until Nitpicky restarts).
export const historyNote = "The fixed list clears when Nitpicky restarts. Dismissed suggestions stay hidden until you bring them back here or in Settings.";

/// Which way a tab change slides: to a later tab, forwards.
export const tabDir = (from: Tab, to: Tab): "tab-next" | "tab-back" => (TABS.findIndex(([n]) => n === to) >= TABS.findIndex(([n]) => n === from) ? "tab-next" : "tab-back");

/// How long Accept all waits for a recheck before it gives up (the app stopped answering, or the writer left).
export const ACCEPT_ALL_WAIT_MS = 6000;
