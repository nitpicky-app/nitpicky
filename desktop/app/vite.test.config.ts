import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The popup's page tests and screenshot page (ui-test/), built into dist-test/ and run in headless Chrome by tests/popup-page.test.mjs
// (the extension's run-page-tests.mjs). Not part of the app.
export default defineConfig({
  root: "ui-test",
  mode: "test",  // ?published: the popup as it is after the release (release.ts)
  base: "./",
  plugins: [svelte()],
  // tokens.css names the font as /fonts/..., a folder of the extension's build; here it is bundled from the extension's public folder, so every window loads it.
  resolve: { dedupe: ["svelte"], alias: [{ find: /^\/fonts\//, replacement: decodeURIComponent(new URL("../../extension/public/fonts/", import.meta.url).pathname).slice(1) }] },
  build: { outDir: "../dist-test", emptyOutDir: true, rolldownOptions: { input: { "popup-test": "ui-test/popup-test.html", "dictation-test": "ui-test/dictation-test.html", "pill-test": "ui-test/pill-test.html", "wordcard-test": "ui-test/wordcard-test.html", "card-test": "ui-test/card-test.html" } } },
});
