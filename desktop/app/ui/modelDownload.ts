import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// Every file of a model, checked, into its folder (model_downloads.rs); the app starts using it once it is there. For Download.svelte's `start`.
export async function downloadModel(id: string, progress: (percent: number) => void, signal: AbortSignal) {
  const off = await listen<number>("model-download", (e) => progress(e.payload));
  signal.addEventListener("abort", () => void invoke("model_cancel"));
  try { await invoke("model_get", { id }); }
  finally { off(); }
}
