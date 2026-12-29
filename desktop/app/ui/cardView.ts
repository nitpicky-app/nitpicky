// What the suggestion card (Card.svelte) says and does: the wording is extension/public/ui-strings.json (the extension's content.js
// reads a copy of it), so both apps' cards read alike. Plain functions, so a node test can run them (tests/card.test.mjs).
import strings from "../../../extension/public/ui-strings.json" with { type: "json" };
import rules from "../../../extension/public/rules.json" with { type: "json" };

/// What Rust sends the card page (`card-open`): one fix, where it is among the fixes, and how the card was opened.
export type CardFix = { id: number; original: string; replacement: string; reason: string; kind: string | null; rule?: string | null; sentence: string; index: number; total: number; how: "Hover" | "Click" };
export type Action = "accept" | "dismiss" | "addWord" | "next";

const types: Record<string, string> = strings.card.types;

/// Drawn amber, as advice, and not red, as a mistake: clarity, and what Nitpicky isn't sure of.
export const amber = (kind: string | null | undefined): boolean => kind === "clarity" || kind === "maybe";

/// "Grammar", "Spelling", ...; none for a fix with no type.
export const typeLabel = (kind: string | null): string => (kind && types[kind]) || "";

/// The Tip line: the `cardTip` rules.json gives the rule that made the suggestion, "" for a rule without one, no rule or an unknown one.
/// (The `tip` is written for the Customize rules list; a card never shows it.) The card and the panel show it under the reason, and nothing when it is "".
const tips = new Map((rules as { id: string; cardTip?: string }[]).map((r) => [r.id, r.cardTip ?? ""]));
export const cardTipFor = (rule: string | null | undefined): string => (rule ? tips.get(rule) ?? "" : "");
export const tipLabel: string = strings.card.tip;

/// "2 of 5".
export const position = (index: number, total: number): string => strings.card.position.replace("{n}", String(index)).replace("{total}", String(total));

/// The struck-out words (none for an insertion), the new ones ("(remove)" for a deletion) and the words a screen reader says between.
export const changeText = (f: CardFix) => ({ from: f.original, to: f.replacement || strings.card.remove, aria: strings.card.changeTo });

/// A spelling suggestion for one word can go in the personal dictionary (the extension's card shows the button on the same ones).
const ONE_WORD = /^[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?$/u;
export const canAddWord = (kind: string | null | undefined, original: string): boolean => kind === "spelling" && ONE_WORD.test(original.trim());

/// The buttons, in the extension's order; Add to dictionary on a spelling word's, Next only when there is another suggestion to go on to.
export function buttons(f: CardFix): { action: Action; label: string; primary: boolean }[] {
  const all: { action: Action; label: string; primary: boolean }[] = [{ action: "accept", label: strings.card.accept, primary: true }, { action: "dismiss", label: strings.card.dismiss, primary: false }];
  if (canAddWord(f.kind, f.original)) all.push({ action: "addWord", label: strings.card.addWord, primary: false });
  return f.total > 1 ? [...all, { action: "next", label: strings.card.next, primary: false }] : all;
}

const COMMANDS: Record<Action, string> = { accept: "accept", dismiss: "dismiss", addWord: "add_word", next: "card_next" };

/// The Rust command a button calls: Accept, Dismiss and Add to dictionary are the panel's own; Next is the card's.
export const commandFor = (action: Action, f: CardFix) => ({ command: COMMANDS[action], args: { id: f.id } });

export const label = strings.card.label;

/// "Never check this box" on the card and in the panel; Rust refuses, with why, a box it can't tell from the others in its app.
export const neverBoxWords = { link: strings.card.neverBox, done: strings.card.neverBoxDone };

/// "Report as wrong": the extension's wording (ui-strings.json).
export const reportWords = {
  link: strings.card.report, title: strings.card.reportTitle, sends: strings.card.reportSends, send: strings.card.reportSend, cancel: strings.card.reportCancel,
  done: strings.card.reportDone, sent: strings.card.reportSent, failed: strings.card.reportFailed, cant: strings.card.reportCant,
};
