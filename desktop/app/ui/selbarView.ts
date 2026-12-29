// The selection row's and the selection panel's buttons (SelBar.svelte, Selection.svelte): the wording is
// extension/public/ui-strings.json's `selection`, the order is the extension's (content.js `updateRewriteButton`): Rewrite, then
// Find sources and Read aloud, each only when its setting is on. A plain function, so a node test can run it.
import strings from "../../../extension/public/ui-strings.json" with { type: "json" };

export type Extra = "sources" | "read";
export type Action = "rewrite" | Extra;

const ORDER: Extra[] = ["sources", "read"];

/// The extras' own labels, in the extension's order, whatever order or unknown names `extras` comes in (Settings::selection_extras).
export const extraButtons = (extras: string[]): { action: Extra; label: string }[] =>
  ORDER.filter((e) => extras.includes(e)).map((action) => ({ action, label: strings.selection[action] }));

/// The row: Rewrite first, then the extras that are on.
export const rowButtons = (extras: string[]): { action: Action; label: string }[] => [{ action: "rewrite", label: strings.selection.rewrite }, ...extraButtons(extras)];
