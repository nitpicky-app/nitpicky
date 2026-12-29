// What the Read aloud buttons show and say for each state of the voice (the same words as the extension's content.js): the icon is VoiceIcon.svelte's,
// the text and the screen-reader line are these. A plain module, so a node test can run it.
// The icons are icons.js's (the extension's own file): the pages that draw one load them through this module.
import "../../../extension/public/icons.js";

export type VoiceState = "idle" | "loading" | "speaking" | "failed";

export const reading = (state: string): boolean => state === "loading" || state === "speaking";

/// The button's words: while it loads or reads, a click stops it.
export const buttonText = (state: string): string => (state === "loading" ? "Loading voice" : state === "speaking" ? "Reading" : "Read aloud");
export const buttonLabel = (state: string): string => (reading(state) ? "Stop reading" : "Read aloud");

/// What a screen reader is told, once per change of state.
export const SAID: Record<string, string> = { loading: "Loading voice", speaking: "Reading", failed: "Voice failed" };
