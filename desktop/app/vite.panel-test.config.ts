import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// The suggestions panel's page tests and screenshot page (ui-test/panel-test.*), built into dist-test-panel/ and run in headless Chrome by
// tests/panel-page.test.mjs (the extension's run-page-tests.mjs). Its own folder, so it builds beside the popup's and the setup window's. Not part of the app.
export default defineConfig({
  root: "ui-test",
  base: "./",
  plugins: [svelte()],
  // tokens.css names the font as /fonts/..., a folder of the extension's build; here it is bundled from the extension's public folder, so every window loads it.
  resolve: { dedupe: ["svelte"], alias: [{ find: /^\/fonts\//, replacement: decodeURIComponent(new URL("../../extension/public/fonts/", import.meta.url).pathname).slice(1) }] },
  build: { outDir: "../dist-test-panel", emptyOutDir: true, rolldownOptions: { input: { "panel-test": "ui-test/panel-test.html" } } },
});
