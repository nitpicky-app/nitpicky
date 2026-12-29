import { DESK_MODELS, deskCards, type DeskModelFacts } from "../../../extension/lib/models";

// The grammar model list's cards: the extension's facts (one source, lib/models.ts), the 12B's included.
export type ModelId = DeskModelFacts["id"];
export type Card = DeskModelFacts;
export const CARDS: Card[] = DESK_MODELS;
// The popup's list: DeBERTa-large too, where its file is (the setup window offers only ours).
export { deskCards };
// One short line for the setup window's rows, where the numbers carry the comparison.
export const SHORT: Partial<Record<ModelId, string>> = {
  light: "For older or low-memory computers.",
  standard: "For everyday writing on any computer.",
  thorough: "For long or tricky writing. Needs 16 GB of memory.",
  "12b": "The most corrections, but slow. Needs about 9 GB free.",
};
