import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// One page, built into dist/ (tauri.conf.json's frontendDist). Its look comes from the extension's tokens (read in place).
export default defineConfig({
  root: "ui",
  base: "./",
  plugins: [svelte()],
  // Wordmark.svelte comes from extension/: one Svelte runtime (this folder's), not a second copy from extension/node_modules.
  resolve: { dedupe: ["svelte"] },
  // Nothing inlined as a data: URL (the page's CSP allows only its own files).
  build: { outDir: "../dist", emptyOutDir: true, assetsInlineLimit: 0 },
});
