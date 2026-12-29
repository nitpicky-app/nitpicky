import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
// @ts-expect-error: Node's own modules, whose types this folder doesn't install
import { cpSync } from "node:fs";
// @ts-expect-error: the same
import { fileURLToPath } from "node:url";

// Read aloud's worker, its runtime (onnxruntime-web, MIT: `node extension/setup-grammar.mjs` fetches it) and its model's graph: the extension's own copies, unbundled.
const VOICE_FILES = ["grammar/ort.wasm.min.mjs", "grammar/ort-wasm-simd-threaded.mjs", "grammar/ort-wasm-simd-threaded.wasm", "pocket-tts-main.onnx", "pocket-worker.js", "pocket-tts.js"];
const voiceFiles = { name: "voice-files", closeBundle: () => VOICE_FILES.forEach((file) => cpSync(fileURLToPath(new URL(`../../extension/public/${file}`, import.meta.url)), fileURLToPath(new URL(`dist/voice/${file.split("/").pop()}`, import.meta.url)))) };

// One HTML page per window, built into dist/ (tauri.conf.json's frontendDist). Inputs are relative to desktop/app.
export default defineConfig({
  root: "ui",
  base: "./",
  plugins: [svelte(), voiceFiles],
  // Button.svelte comes from extension/: one Svelte runtime (this folder's), not a second copy from extension/node_modules.
  // tokens.css names the font as /fonts/..., a folder of the extension's build; here it is bundled from the extension's public folder, so every window loads it.
  resolve: { dedupe: ["svelte"], alias: [{ find: /^\/fonts\//, replacement: decodeURIComponent(new URL("../../extension/public/fonts/", import.meta.url).pathname).slice(1) }] },
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    rolldownOptions: { input: { card: "ui/card.html", selbar: "ui/selbar.html", pill: "ui/pill.html", panel: "ui/panel.html", overlay: "ui/overlay.html", popup: "ui/popup.html", welcome: "ui/welcome.html", voice: "ui/voice.html", wordcard: "ui/wordcard.html", dictation: "ui/dictation.html" } },
  },
});
