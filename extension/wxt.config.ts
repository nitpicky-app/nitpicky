// @ts-ignore: no Node types here; WXT runs this file in Node.
import { readdirSync, readFileSync } from "node:fs";
// @ts-ignore
import { resolve } from "node:path";
import { defineConfig } from "wxt";

// Only in the test build (npm run build:test, .output/chrome-mv3-test): the page tests, their stand-ins, their pages and the tag that loads them.
const TESTS = resolve("tests/pages");
const TEST_PAGES = ["demo", "motion-test"];
// Firefox (npm run build:firefox): Manifest V2, whose background page stays open and holds the models; firefox.js comes first everywhere.
const withShim = (html: string) => { const at = html.indexOf("<script"); return at < 0 ? html : `${html.slice(0, at)}<script src="/firefox.js"></script>\n${html.slice(at)}`; };
const noHooks = (html: string) => html.replace(/^.*test-hook\.js.*\r?\n/gm, "");

// The engine, background, offscreen page and in-page UI ship from public/ unchanged; WXT builds the Svelte pages.
export default defineConfig({
  modules: ["@wxt-dev/module-svelte"],
  zip: { artifactTemplate: "nitpicky-{{version}}-{{browser}}.zip", sourcesTemplate: "nitpicky-{{version}}-sources.zip" },
  hooks: {
    "entrypoints:found": (wxt, found) => {
      if (wxt.config.mode === "production") found.splice(0, found.length, ...found.filter((e) => !TEST_PAGES.includes(e.name)));
    },
    "build:publicAssets": (wxt, files) => {
      const release = wxt.config.mode === "production", firefox = wxt.config.browser === "firefox";
      const page = (html: string) => { const kept = release ? noHooks(html) : html; return firefox ? withShim(kept) : kept; };
      files.splice(0, files.length, ...[...files, ...(release ? [] : readdirSync(TESTS).map((f: string) => ({ absoluteSrc: resolve(TESTS, f), relativeDest: f })))].filter((f) => firefox ? !f.relativeDest.startsWith("wllama") : f.relativeDest !== "firefox.js").map((f) =>
        f.relativeDest.endsWith(".html") && "absoluteSrc" in f ? { relativeDest: f.relativeDest, contents: page(readFileSync(f.absoluteSrc, "utf8")) } : f));
    },
    "build:manifestGenerated": (wxt, manifest) => {
      if (wxt.config.browser !== "firefox") return;
      const background = readFileSync("public/background.js", "utf8").match(/^importScripts\((.*)\);/m)![1];
      manifest.background = { scripts: ["firefox.js", ...JSON.parse(`[${background}]`), "background.js"] } as typeof manifest.background;
      for (const s of manifest.content_scripts!) if (!("world" in s)) s.js!.unshift("firefox.js");
      manifest.permissions = manifest.permissions!.filter((p) => !["system.cpu", "system.memory", "offscreen"].includes(p));
      delete manifest.cross_origin_opener_policy;
      delete manifest.cross_origin_embedder_policy;
      // 140: the first with CSS highlights (the underlines in rich text) and with data_collection_permissions, which addons.mozilla.org asks for.
      // Nothing is collected unless the writer turns on "Share suggestions" or presses Send on a report (feedback.js).
      manifest.browser_specific_settings = { gecko: { id: "nitpicky@nitpicky-app", strict_min_version: "140.0", data_collection_permissions: { required: ["none"], optional: ["websiteContent"] } } } as typeof manifest.browser_specific_settings;
    },
  },
  vite: ({ mode, browser }) => ({ plugins: [
    ...(mode === "production" ? [{ name: "no-test-hooks", transformIndexHtml: { order: "pre" as const, handler: noHooks } }] : []),
    ...(browser === "firefox" ? [{ name: "firefox-first", transformIndexHtml: { order: "post" as const, handler: withShim } }] : []),
  ] }),
  manifest: {
    name: "Nitpicky",
    version: "0.1.0",
    description: "Fix your writing and keep your voice, with a model that runs on your own computer.",
    permissions: ["storage", "activeTab", "system.cpu", "system.memory", "offscreen", "unlimitedStorage"],
    host_permissions: ["http://127.0.0.1:8080/*", "http://127.0.0.1:18080/*", "http://127.0.0.1:28080/*", "https://api.crossref.org/*", "https://en.wiktionary.org/*"],
    background: { service_worker: "background.js" },
    content_security_policy: { extension_pages: "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'" },
    cross_origin_opener_policy: { value: "same-origin" },
    cross_origin_embedder_policy: { value: "require-corp" },
    icons: { 16: "icons/icon-16.png", 32: "icons/icon-32.png", 48: "icons/icon-48.png", 128: "icons/icon-128.png" },
    action: { default_popup: "popup.html", default_title: "Nitpicky", default_icon: { 16: "icons/icon-16.png", 32: "icons/icon-32.png" } },
    web_accessible_resources: [{ resources: ["fonts/atkinson-hyperlegible-next-latin.woff2"], matches: ["<all_urls>"] }],
    content_scripts: [{
      matches: ["<all_urls>"],
      js: ["icons.js", "ai-tells.js", "rules.js", "memory.js", "rules-new.js", "model-catalog.js", "writing-tools.js", "llm-engine.js", "ui-strings.js", "feedback.js", "dictation-cleanup.js", "dictation-route.js", "content.js"],
      css: ["content.css"],
      run_at: "document_idle",
    }, {
      // Google Docs, edit mode only, also when the link names a signed-in account (/document/u/1/d/...). The bridge runs in the page's own world, at once, because Docs reads the flag it sets
      // early; the reader and the adapter come after the main script (it picks them up by their own event).
      matches: ["https://docs.google.com/document/d/*/edit*", "https://docs.google.com/document/u/*/d/*/edit*"],
      js: ["gdocs/bridge.js"],
      run_at: "document_start",
      world: "MAIN",
    }, {
      matches: ["https://docs.google.com/document/d/*/edit*", "https://docs.google.com/document/u/*/d/*/edit*"],
      js: ["gdocs/layout.js", "gdocs/adapter.js"],
      run_at: "document_idle",
    }],
  },
});
