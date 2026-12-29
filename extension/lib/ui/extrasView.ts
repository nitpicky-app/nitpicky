// The extras' settings (Settings.svelte): the three toggles and the voice list. The wording is extension/public/ui-strings.json's `extras`
// (the extension's own), the voices are model-catalog.js's. Plain functions, so a node test can run them.
import strings from "../../public/ui-strings.json" with { type: "json" };
import "../../public/model-catalog.js";

export type ToggleKey = "wordLookup" | "citations" | "readAloud";
/// The extension's Tools tab order.
const ORDER: ToggleKey[] = ["wordLookup", "citations", "readAloud"];

export const toggles = (): { key: ToggleKey; label: string; help: string }[] => ORDER.map((key) => ({ key, ...strings.extras[key] }));
export const voiceLabel: string = strings.extras.voice.label;

type Catalog = { VOICES: Record<string, [string, string][]> };
export const voiceGroups = (): { label: string; voices: { id: string; name: string }[] }[] =>
  Object.entries((globalThis as unknown as { NitpickyCatalog: Catalog }).NitpickyCatalog.VOICES).map(([label, list]) => ({ label, voices: list.map(([id, name]) => ({ id, name })) }));

/// The Read aloud speed slider: the extension's words and range (Tools.svelte).
export const speedSlider = { key: "voiceSpeed", label: "Reading speed", min: 0.7, max: 1.5, step: 0.1 } as const;
export const speedText = (speed: number): string => `${Number(speed).toFixed(1)}×`;
