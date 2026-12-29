// The word card's wording (WordCard.svelte): extension/public/ui-strings.json's `word` group, and the lines content.js `wordHtml` and
// `showWord` write around an entry. Plain functions, so a node test can run them.
import strings from "../../../extension/public/ui-strings.json" with { type: "json" };
import type { Entry } from "./extras";

export const WORD_STRINGS = strings.word;
export const fill = (template: string, word: string) => template.replace("{word}", word);
export const loading = (word: string) => fill(strings.word.looking, word);
export const noEntry = (word: string) => fill(strings.word.none, word);
export const hear = (word: string) => fill(strings.word.hear, word);
export const offlineText = strings.word.offline;
/// content.js: `From <Wiktionary> (CC BY-SA 4.0) and Open English WordNet (CC BY 4.0).` The name is a link to the entry's source (WordCard.svelte; Rust opens it, link.rs), so
/// the line comes in the parts around it.
export const creditBefore = "From ";
export const creditAfter = strings.word.credit;
export const creditText = `${creditBefore}${strings.word.source}${creditAfter}`;

/// content.js: a synonym's view goes back to the word, and puts the synonym in only on Replace.
export const backLabel = (word: string) => fill(strings.word.back, word);
export const replaceLabel = (word: string) => fill(strings.word.replace, word);

/// What to say when the entry isn't the word as typed: an entry that points elsewhere ("brainrot" shows "brain rot" with its pointer text),
/// or a base form ("boxes" shows "box"); nothing when only the capitals differ.
export function headNote(entry: Pick<Entry, "word" | "note" | "meanings">, typed: string): string {
  if (entry.note) return `"${typed}": ${entry.note}.`;
  return entry.word.toLowerCase() === typed.toLowerCase() ? "" : `Showing the base form of "${typed}".`;
}
