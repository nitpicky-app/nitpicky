// The list logic behind "Your words" and "Ignored suggestions": the same text files the extension reads and writes
// (extension/public/memory.js), one word per line for the dictionary, and `key TAB original TAB replacement TAB context TAB time` per
// line for the dismissals. Plain functions, so a node test can run them (tests/memory.test.mjs). settings.rs cleans what is saved.

export type Ignored = { key: string; original: string; replacement: string; context: string; at: number };

const ONE_WORD = /^[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?$/u;
const KEY = /^[0-9a-f]{40}$/;

/// One dictionary word (trimmed, lowercase), or "" for anything that isn't one word.
export const cleanWord = (w: string): string => (ONE_WORD.test(w.trim().toLowerCase()) ? w.trim().toLowerCase() : "");

/// A word file: one word a line, blank lines and # notes skipped, no repeats, anything that isn't one word left out.
export const parseWords = (text: string): string[] => [...new Set(text.split(/\r?\n/).map((l) => l.trim()).filter((l) => l && !l.startsWith("#")).map(cleanWord).filter(Boolean))];
export const wordsToText = (list: string[]): string => [...list].sort().map((w) => `${w}\n`).join("");

const field = (s: string): string => String(s ?? "").replace(/[\t\r\n]+/g, " ");
export const ignoredToText = (list: Ignored[]): string => list.map((i) => `${i.key}\t${field(i.original)}\t${field(i.replacement)}\t${field(i.context)}\t${Number(i.at) || 0}\n`).join("");
export function parseIgnored(text: string): Ignored[] {
  const seen = new Set<string>(), out: Ignored[] = [];
  for (const line of text.split(/\r?\n/)) {
    const [key, original = "", replacement = "", context = "", time = ""] = line.split("\t");
    if (!KEY.test(key) || seen.has(key)) continue;
    seen.add(key);
    out.push({ key, original, replacement, context, at: Number(time) || 0 });
  }
  return out;
}

/// What an import adds to a list: the new words, or the new dismissals (a key already there is kept as it is).
export const withWords = (list: string[], file: string): string[] => [...new Set([...list, ...parseWords(file)])];
export const withIgnored = (list: Ignored[], file: string): Ignored[] => [...list, ...parseIgnored(file).filter((i) => !list.some((o) => o.key === i.key))];

/// The rows a search leaves (every word of the query in the row's text, any case).
export function search<T>(list: T[], query: string, text: (row: T) => string): T[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  return list.filter((row) => terms.every((t) => text(row).toLowerCase().includes(t)));
}
export const wordText = (w: string): string => w;
export const ignoredRowText = (i: Ignored): string => `${i.original} ${i.replacement} ${i.context}`;
