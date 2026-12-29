// Read aloud's engine on a thread of its own (pocket-tts.js `remote` is the other side), so making sound never holds up a page, a check or a Stop.
import "./pocket-tts.js";

let engine;
const stopped = new Set();
onmessage = async ({ data: { id, open, say, voice, stop } }) => {
  if (stop) { stopped.add(stop); return; }
  try {
    if (open) {
      const ort = await import(`${open.runtime}ort.wasm.min.mjs`);
      ort.env.wasm.wasmPaths = open.runtime;
      engine = await globalThis.NitpickyPocket.open({ ort, threads: open.threads, graph: async () => new Uint8Array(await (await fetch(open.graph)).arrayBuffer()) });
      return postMessage({ id });
    }
    const sound = await engine.speak(say, voice, { stopped: () => stopped.has(id), onAudio: () => postMessage({ id, going: true }) });
    stopped.delete(id);
    postMessage({ id, sound }, [sound.buffer]);
  } catch (error) {
    postMessage({ id, error: String(error?.message || error) });
  }
};
