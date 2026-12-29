// The graphics card switches' words and shapes (GpuSwitch.svelte). The shapes are gpu_check.rs's (GpuVerdict, Offer) and settings.rs's (GpuChoice).
export type GpuSection = "grammar" | "rewriter" | "dictation";
export type CardId = { name: string; memoryMb: number };
export type GpuChoice = { on: boolean; card: CardId | null };
export const GPU_OFF: GpuChoice = { on: false, card: null };
export type GpuVerdict =
  | { kind: "passed"; cpuS: number; gpuS: number; slower: boolean }
  | { kind: "different"; same: number; of: number }
  | { kind: "tooBig"; needsGb: number; hasGb: number }
  | { kind: "failed"; why: string }
  | { kind: "external" };
/// One card of a dropdown: `refusal` says why it can't be chosen (null: it can).
export type Offer = { name: string; memoryMb: number; usableMb: number; refusal: GpuVerdict | null };
/// What the saved switch comes to now (gpu_check.rs GpuState): only "inUse" runs the models on the card.
export type GpuState = { kind: "off" } | { kind: "inUse"; verdict: GpuVerdict } | { kind: "needsCheck" } | { kind: "cardGone" } | { kind: "fellBack"; why: string };
export type GpuCards = { cards: Offer[]; external: boolean; state: GpuState };

export const SETTING = { grammar: "grammarGpu", rewriter: "rewriterGpu", dictation: "dictationGpu" } as const;
/// The switch's accessible name ends with this.
export const FOR = { grammar: "grammar", rewriter: "the rewriter", dictation: "dictation" } as const;
const UNIT = { grammar: "sentence", rewriter: "passage", dictation: "clip" } as const;
export const NO_CARD = "No graphics card found";
export const CHECKING = "Checking the graphics card…";
/// What a running check says: how far it is once Rust has said how many items it runs (gpu-check-progress).
export const checkingText = (p: { done: number; total: number } | null) => (p?.total ? `${CHECKING} ${p.done} of ${p.total}` : CHECKING);

const tenth = (n: number) => String(Math.round(n * 10) / 10);
const secs = (n: number) => `${n < 10 ? n.toFixed(2) : n.toFixed(1)} s`;
export const gb = (mb: number) => `${tenth(mb / 1024)} GB`;
/// The card's name without the trademark signs and the memory some drivers put in it (the memory it can use is said after it).
export const cardName = (name: string) => name.replace(/\((r|tm|c)\)/gi, "").replace(/\(\d+ ?GB\)/i, "").replace(/\s+/g, " ").trim();
export const cardText = (o: Offer) => `${cardName(o.name)} (${gb(o.usableMb)})`;
export const cardKey = (c: CardId) => `${c.name}|${c.memoryMb}`;

/// What a section that is not in use says, or what its saved check measured when it is: "" for an off switch.
export function stateSentence(state: GpuState, section: GpuSection): string {
  switch (state.kind) {
    case "off": return "";
    case "inUse": return sentence(state.verdict, section);
    case "needsCheck": return "This graphics card needs a new check (the driver or Nitpicky changed). Turn the switch on to run it; the processor is used until then.";
    case "cardGone": return "The graphics card you chose isn't in this computer any more, so the processor is used.";
    case "fellBack": return state.why;
  }
}

/// What a check found, in one sentence for the writer.
export function sentence(v: GpuVerdict, section: GpuSection): string {
  switch (v.kind) {
    case "different": return "This graphics card gave different answers from the processor, so Nitpicky keeps using the processor.";
    case "failed": return v.why;
    case "tooBig": return `Too big for this card's memory (needs about ${tenth(v.needsGb)} GB, the card has ${tenth(v.hasGb)} GB).`;
    case "external": return "Your own llama-server decides where models run.";
    case "passed": return v.slower
      ? `Slower than your processor here (${secs(v.gpuS)} vs ${secs(v.cpuS)} a ${UNIT[section]}). It is on because the answers agree.`
      : `Measured on your graphics card: ${secs(v.gpuS)} a ${UNIT[section]}, against ${secs(v.cpuS)} on the processor.`;
  }
}
