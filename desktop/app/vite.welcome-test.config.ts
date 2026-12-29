import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The setup window's page tests and screenshot page (ui-test/welcome-test.*), built into dist-test-welcome/ and run in headless Chrome by
// tests/welcome-page.test.mjs (the extension's run-page-tests.mjs) and scripts/welcome-shots.mjs. Not part of the app.
export default defineConfig({
  root: "ui-test",
  mode: "test",  // ?published: the pages as they are once the models are on Hugging Face (release.ts)
  base: "./",
  plugins: [svelte()],
  resolve: { dedupe: ["svelte"] },
  build: { outDir: "../dist-test-welcome", emptyOutDir: true, rolldownOptions: { input: { "welcome-test": "ui-test/welcome-test.html" } } },
});
