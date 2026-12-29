// The hidden "voice" window's page (voice.rs): Read aloud on the extension's own engine (pocket-tts.js), with the same model, voices and settings as
// offscreen.js. The logic is voiceEngine.ts's; this is the real engine, audio and events. Not testable without a window: the manual list has it.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "../../../extension/public/writing-tools.js";
import "../../../extension/public/pocket-tts.js";
import { createVoice } from "./voiceEngine";

type Tts = { speak(text: string, voice: string, o?: { stopped?: () => boolean }): Promise<Float32Array> };
type Pocket = { remote(o: { worker: string; runtime: string; graph: string; threads: number }): Promise<Tts>; wav(sound: Float32Array): Blob };
const { NitpickyTools: tools, NitpickyPocket: pocket } = globalThis as unknown as { NitpickyTools: { speechPieces(t: string): string[] }; NitpickyPocket: Pocket };
// The engine's worker, its runtime and the model's graph, copied into the build as they are (vite.config.ts).
const AT = new URL("./voice/", location.href).href;

let engine: Promise<Tts> | null = null;
let playing: HTMLAudioElement | null = null;

function loadEngine(voice: string, ahead: boolean): Promise<Tts> {
  engine ??= (async () => {
    // One thread: more need every page of the app isolated, and made it no quicker.
    const tts = await pocket.remote({ worker: `${AT}pocket-worker.js`, runtime: AT, graph: `${AT}pocket-tts-main.onnx`, threads: 1 });
    // Loaded ahead of a click, the first sound is made here too, in the voice that will be asked for, so the first reading doesn't pay for the engine's start.
    if (ahead) await tts.speak("Hi.", voice).catch(() => {});
    return tts;
  })().catch((error) => {
    engine = null; // so a retry after a failed download can work
    throw error;
  });
  return engine;
}

function stopAudio() {
  playing?.pause();
  playing = null;
}

const voice = createVoice<Tts>({
  pieces: tools.speechPieces,
  load: loadEngine,
  generate: async (tts, piece, name, stopped) => {
    const sound = await tts.speak(piece, name, { stopped });
    return stopped() ? null : URL.createObjectURL(pocket.wav(sound));
  },
  play: (url, speed) =>
    new Promise<void>((resolve, reject) => {
      stopAudio();
      const audio = (playing = new Audio(url));
      const done = () => (URL.revokeObjectURL(url), resolve());
      audio.playbackRate = speed || 1; // the voice keeps its pitch
      audio.addEventListener("ended", done, { once: true });
      audio.addEventListener("pause", done, { once: true }); // stopped by the writer
      audio.addEventListener("error", () => reject(new Error("audio")), { once: true });
      audio.play().catch(reject);
    }),
  stopAudio,
  report: (state) => void invoke("voice_state", { state }),
});

await listen<{ text: string; voice: string; speed: number }>("voice-say", (e) => void voice.say(e.payload));
await listen("voice-stop", () => voice.stop());
// Read aloud is on and the app is idle: the engine loads now, so the first click has nothing left to wait for (voice.rs `warm`).
await listen<{ voice: string }>("voice-warm", (e) => void voice.warm(e.payload.voice));
// The first ask waits for this.
await invoke("voice_ready");
