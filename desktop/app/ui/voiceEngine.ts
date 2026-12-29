// The Read aloud engine's logic is the extension's own (writing-tools.js `createVoice`, also used by offscreen.js): a reading is cut into pieces
// (`speechPieces`, the first one small), each made while the one before it plays, and played in order; a newer reading (or Stop) replaces the one in
// progress. The seams (the engine, the audio, the reports) are passed in, so a node test runs this; voice.ts supplies the real ones.
import "../../../extension/public/writing-tools.js";

export type State = "loading" | "speaking" | "idle" | "failed";

export type Seams<Tts> = {
  pieces: (text: string) => string[];
  /// Opens the engine (once: the caller keeps it); `voice` is the one about to be asked for. `ahead`: no click is waiting, so it may also make a first sound.
  load: (voice: string, ahead: boolean) => Promise<Tts>;
  /// One piece as audio: an address `play` can play, or null when `stopped` says the reading is over.
  generate: (tts: Tts, piece: string, voice: string, stopped: () => boolean) => Promise<string | null>;
  /// Plays one clip to its end at `speed`; rejects if it can't.
  play: (url: string, speed: number) => Promise<void>;
  stopAudio: () => void;
  report: (state: State) => void;
};

export type Voice = { say(ask: { text: string; voice: string; speed: number }): Promise<void>; stop(): void; warm(voice: string): Promise<void> };

export const createVoice = <Tts>(seams: Seams<Tts>): Voice =>
  (globalThis as unknown as { NitpickyTools: { createVoice: (s: Seams<Tts>) => Voice } }).NitpickyTools.createVoice(seams);
