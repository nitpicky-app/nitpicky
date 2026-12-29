// The one source for the model cards' facts (setup page and popup). All are the "whole app" rows of the table in
// MODEL_CARD.md; tests/models-check.mjs compares every one with it. kept is 100 minus the share of correct fiction sentences changed. null means not measured.
import { BROWSER, items, megabytes } from "./downloads.ts";

export type Bench = { recall: number; precision: number; f05: number } | null;
export type ModelFacts = {
  id: "standard" | "light" | "thorough"; name: string; tag: string; suits: string;
  downloadMb: number; memory: string | null; speed: string | null; kept: number | null;
  // What limits its speed: the grammar models are small and compute-bound; the 12B reads its weights for every word (memory-bound). lib/speed.ts.
  kind: "compute" | "memory";
  cweb: Bench; gmeg: Bench; bea: Bench; engine: "tagger" | "tagger-thorough"; folder: "models/grammar" | "models/grammar-large";
};

// Memory and speed: one Chrome run of the built engine per model on the same 664 texts (726 sentences) on a machine with 32 GB DDR5 RAM and an Intel Core Ultra 9 285H
// (CPU only): the page's memory (performance.measureUserAgentSpecificMemory) and the time per sentence.
// Standard's memory was measured with the masked-LM check loaded (that call never answers in
// headless Chrome, so it is the WebAssembly heap, 1.9 GB at its peak (unchanged by a 1,346-word message: long messages are read in bounded paragraphs), plus the JavaScript heap in use, about 1.0 GB).
// Downloads: what the Download button fetches (downloads.ts), Thorough's with the Standard files it needs.
const mb = (id: keyof typeof BROWSER) => megabytes(BROWSER[id]);
export const MODELS: ModelFacts[] = [
  {
    id: "standard", name: "Standard", tag: "Recommended",
    suits: "For everyday writing: emails, messages, posts and forms. Works on any computer.",
    downloadMb: mb("standard"), memory: "2.9 GB", speed: "0.14 s", kept: 96.0, kind: "compute",
    cweb: { recall: 33.9, precision: 62.6, f05: 53.5 }, gmeg: { recall: 35.8, precision: 90.0, f05: 69.1 }, bea: { recall: 52.7, precision: 79.4, f05: 72.1 },
    engine: "tagger", folder: "models/grammar",
  },
  {
    id: "light", name: "Light", tag: "Smaller",
    suits: "For older or low-memory computers, and quick notes where speed matters most. Replaces Standard if installed.",
    // Light (retrained easy tagger, Standard's spelling layer, the wide easy gate) with Standard's spelling
    // file: the files sum to 349 MB, the engine's peak memory is the same as the Light it replaced, and the speed is
    // that one's 0.07 s times the 1.13 measured between the two on the same texts and machine.
    downloadMb: mb("light"), memory: "0.7 GB", speed: "0.08 s", kept: 96.8, kind: "compute",
    cweb: { recall: 33.7, precision: 59.9, f05: 51.8 }, gmeg: { recall: 33.7, precision: 89.8, f05: 67.4 }, bea: { recall: 50.1, precision: 79.5, f05: 71.2 },
    engine: "tagger", folder: "models/grammar",
  },
  {
    id: "thorough", name: "Thorough", tag: "Best for essays",
    suits: "For long or tricky writing: essays, reports, and writing in a second language. Needs 16 GB of memory or more.",
    // memory: measured without the masked-LM check (the card says so)
    downloadMb: mb("standard") + mb("thorough"), memory: "5.3 GB", speed: "0.23 s", kept: 96.4, kind: "compute",
    cweb: { recall: 37.0, precision: 63.1, f05: 55.3 }, gmeg: { recall: 36.4, precision: 89.4, f05: 69.3 }, bea: { recall: 53.4, precision: 81.7, f05: 73.9 },
    engine: "tagger-thorough", folder: "models/grammar-large",
  },
];

// Standard against GECToR-2024 (RoBERTa-large), from the same table.
export const HERO = { bea: 72.1, gectorBea: 72.8, cweb: 53.5, gectorCweb: 39.4, styleChangedPer100: 4, gectorStyleChangedPer100: 12 };

// The desktop app's four grammar models, in its order: the cards of its Settings, and of the popup while the desktop provides the
// models. desktop/app/ui/models.ts builds its list from these, so the 12B's facts have one copy. null: not measured.
// everyday: the "everyday dev" score on the desktop (MODEL_CARD.md, our records): real typos and slips, our own set. Light, Standard and Thorough are all
// the built desktop engine's score on the same 2,279 texts; the 12B is the reference on its cached answers (it is never run here).
export type DeskModelFacts = Omit<ModelFacts, "id" | "engine" | "folder"> & { id: ModelFacts["id"] | "12b" | "deberta-large"; everyday: number };
// The desktop's status as the popup gets it (background.js desk()). present: it can check, so it provides the model.
export type Desk = { present: boolean; machine?: { machine: import("./speed").Machine; bench: import("./speed").Bench | null }; model?: DeskModelFacts["id"] | "own"; running?: DeskModelFacts["id"] | "own" | null; ownGrammar?: string; ownRewriter?: string; models?: { id: DeskModelFacts["id"] | "own"; usable: boolean; why: string | null }[]; notice?: string | null; dictation?: { on: boolean; model: string | null } };
export const TWELVE_B: DeskModelFacts = {
  id: "12b", name: "12B", tag: "Most accurate, slow",
  suits: "For the most corrections when you can wait. Standard shows its fixes at once, then the 12B's replace them. Needs about 9 GB of free memory.",
  // The Q4_K_M file; about 9 GB while running. Speed: 1.86 s a sentence, median, through the desktop engine on a machine with 32 GB DDR5 RAM and an Intel Core Ultra 9 285H (CPU only)
  // (test_desktop_server --with-12b).
  downloadMb: megabytes(items("12b")), memory: "9 GB", speed: "1.9 s", kept: 97.8, kind: "memory",
  cweb: { recall: 34.6, precision: 67.1, f05: 56.5 }, gmeg: { recall: 36.2, precision: 93.9, f05: 71.2 }, bea: { recall: 61.0, precision: 82.2, f05: 76.8 }, everyday: 57.99,
};
const facts = (id: ModelFacts["id"], everyday: number): DeskModelFacts => { const { engine, folder, ...rest } = MODELS.find((m) => m.id === id)!; return { ...rest, everyday }; };
export const DESK_MODELS: DeskModelFacts[] = [
  // Unlike the extension's, it is kept beside Standard ("Replaces Standard if installed" isn't so there).
  { ...facts("light", 51.57), suits: "For older or low-memory computers, and quick notes where speed matters most." },
  // The desktop engine also uses the gap model, so its Standard is larger.
  { ...facts("standard", 57.46), downloadMb: megabytes(items("standard")) },
  { ...facts("thorough", 57.18), downloadMb: megabytes([...items("standard"), ...items("thorough")]) },
  TWELVE_B,
];

// Not one of ours, so not in DESK_MODELS: the desktop's popup offers it, the extension lists it once the desktop has it, and nothing recommends it. Whole app, development sets:
// 10.2% of correct fiction sentences changed (Thorough 3.8% there), everyday 56.02 (Thorough 57.22 on the same run). Size, memory and speed are Thorough's: the same network.
export const DEBERTA: DeskModelFacts = {
  id: "deberta-large", name: "DeBERTa-large", tag: "Not by us",
  suits: "By its authors, converted by us. Non-commercial use only. In our test it changed 1 in 10 correct book sentences, so expect more unneeded suggestions than with ours.",
  downloadMb: megabytes([...items("standard"), ...items("deberta-large")]), memory: "5.3 GB", speed: null, kept: 89.8, kind: "compute",
  cweb: null, gmeg: null, bea: null, everyday: 56.02,
};
// The desktop's cards: ours, and DeBERTa-large where the desktop has it.
export const deskCards = (deberta?: boolean) => (deberta ? [...DESK_MODELS, DEBERTA] : DESK_MODELS);

// A desktop grammar model by its name; "own" is a model of the writer's own, which has no card and no scores.
export const deskName = (id?: string | null, own?: string) => (id === "own" ? `Your own model${own ? ` (${own})` : ""}` : deskCards(true).find((m) => m.id === id)?.name);
