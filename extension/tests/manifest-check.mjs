// The built manifest must keep everything the extension relies on. node extension/tests/manifest-check.mjs [folder, such as .output/firefox-mv2]
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const folder = process.argv[2] || join(root, ".output", "chrome-mv3");
const path = join(folder, "manifest.json");
if (!existsSync(path)) {
  console.error(`FAIL no manifest at ${path}`);
  process.exit(1);
}
const m = JSON.parse(readFileSync(path, "utf8"));
const firefox = m.manifest_version === 2;
const HOSTS = ["http://127.0.0.1:18080/*", "http://127.0.0.1:28080/*", "http://127.0.0.1:8080/*", "https://api.crossref.org/*", "https://en.wiktionary.org/*"];
const CSP = "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'";
// firefox.js comes first in every script list and page; the rest of each list is Chrome's.
const scripts = (list) => { if (firefox) assert.equal(list[0], "firefox.js"); return firefox ? list.slice(1) : list; };
const own = firefox ? [
  ["permissions", () => assert.deepEqual([...m.permissions].sort(), ["activeTab", ...HOSTS, "storage", "unlimitedStorage"])],
  ["csp", () => assert.equal(m.content_security_policy, CSP)],
  ["web_accessible_resources", () => assert.ok(m.web_accessible_resources?.includes("fonts/atkinson-hyperlegible-next-latin.woff2"))],
  ["popup", () => assert.ok(m.browser_action?.default_popup?.endsWith("popup.html"))],
  ["background", () => {  // what background.js's own importScripts names, in its order
    const imported = [...readFileSync(join(folder, "background.js"), "utf8").match(/^importScripts\((.*)\);/m)[1].matchAll(/"([^"]+)"/g)].map((x) => x[1]);
    assert.deepEqual(scripts(m.background.scripts), [...imported, "background.js"]);
    assert.notEqual(m.background.persistent, false);  // the models stay loaded
  }],
  ["gecko", () => { const g = m.browser_specific_settings?.gecko; assert.ok(g?.id && parseInt(g.strict_min_version) >= 140 && g.data_collection_permissions?.required); }],
  ["no rewriter runtime, which Firefox can't use", () => assert.ok(!existsSync(join(folder, "wllama")))],
  ["no Chrome-only keys", () => { for (const k of ["cross_origin_opener_policy", "cross_origin_embedder_policy", "host_permissions", "action"]) assert.ok(!(k in m), k); }],
  ["firefox.js first in every page", () => {
    for (const f of readdirSync(folder, { recursive: true }).map(String).filter((f) => f.endsWith(".html"))) assert.match(readFileSync(join(folder, f), "utf8").match(/<script[^>]*>/)?.[0] || "", /src="\/?firefox\.js"/, f);
  }],
] : [
  ["manifest_version", () => assert.equal(m.manifest_version, 3)],
  ["permissions", () => assert.deepEqual([...m.permissions].sort(), ["activeTab", "offscreen", "storage", "system.cpu", "system.memory", "unlimitedStorage"])],
  ["host_permissions", () => assert.deepEqual([...m.host_permissions].sort(), HOSTS)],
  ["csp", () => assert.equal(m.content_security_policy?.extension_pages, CSP)],
  ["coop", () => assert.equal(m.cross_origin_opener_policy?.value, "same-origin")],
  ["coep", () => assert.equal(m.cross_origin_embedder_policy?.value, "require-corp")],
  ["web_accessible_resources", () => assert.ok(m.web_accessible_resources?.some((r) => r.resources.includes("fonts/atkinson-hyperlegible-next-latin.woff2") && r.matches.includes("<all_urls>")))],
  ["action popup", () => assert.ok(m.action?.default_popup?.endsWith("popup.html"))],
  ["background", () => assert.equal(m.background?.service_worker, "background.js")],
  ["the rewriter's runtime", () => { for (const f of ["wllama.js", "wllama.wasm", "worker.js", "thread.js", "LICENCE"]) assert.ok(existsSync(join(folder, "wllama", f)), `missing ${f}`); }],
  ["no Firefox file", () => assert.ok(!existsSync(join(folder, "firefox.js")))],
];
const checks = [
  ...own,
  ["content script order", () => assert.deepEqual(scripts(m.content_scripts?.[0]?.js), ["icons.js", "ai-tells.js", "rules.js", "memory.js", "rules-new.js", "model-catalog.js", "writing-tools.js", "llm-engine.js", "ui-strings.js", "feedback.js", "dictation-cleanup.js", "dictation-route.js", "content.js"])],
  // llm-engine.js asks writing-tools.js as soon as the settings arrive, which can be between two of a page's scripts.
  ["writing-tools.js before llm-engine.js in every page", () => {
    for (const f of readdirSync(folder, { recursive: true }).map(String).filter((f) => f.endsWith(".html"))) {
      const html = readFileSync(join(folder, f), "utf8"), engine = html.indexOf("/llm-engine.js");
      if (engine >= 0) assert.ok(html.slice(0, engine).includes("/writing-tools.js"), f);
    }
  }],
  ["content css", () => assert.deepEqual(m.content_scripts?.[0]?.css, ["content.css"])],
  ["content matches", () => assert.deepEqual(m.content_scripts?.[0]?.matches, ["<all_urls>"])],
  // Google Docs: the page-world bridge at document_start, then the reader and adapter; the main script stays first.
  ["docs scripts", () => {
    const [, bridge, reader] = m.content_scripts;
    assert.deepEqual(bridge.matches, ["https://docs.google.com/document/d/*/edit*", "https://docs.google.com/document/u/*/d/*/edit*"]);
    assert.deepEqual(bridge.js, ["gdocs/bridge.js"]);
    assert.equal(bridge.world, "MAIN");
    assert.equal(bridge.run_at, "document_start");
    assert.deepEqual(reader.matches, ["https://docs.google.com/document/d/*/edit*", "https://docs.google.com/document/u/*/d/*/edit*"]);
    assert.deepEqual(scripts(reader.js), ["gdocs/layout.js", "gdocs/adapter.js"]);
    assert.equal(reader.world ?? "ISOLATED", "ISOLATED");
  }],
  ["no test files or test tags in a release build", () => {
    if (folder.endsWith("-test")) return;
    const files = readdirSync(folder, { recursive: true }).map(String);
    assert.deepEqual(files.filter((f) => /test|stub|fixtures|demo|docspage|hostpage/.test(f) && !/^speed-test\.(js|html)$/.test(f)), []);
    for (const f of files.filter((f) => f.endsWith(".html"))) assert.ok(!readFileSync(join(folder, f), "utf8").includes("test-hook"), f);
  }],
  ["icons", () => assert.equal(m.icons?.["128"], "icons/icon-128.png")],
  // Every file the manifest and the pages name must exist in the built folder.
  ["files present", () => {
    for (const f of [...(m.background.scripts || [m.background.service_worker]), ...m.content_scripts[0].js, ...m.content_scripts[0].css, ...m.content_scripts.slice(1).flatMap((c) => c.js), "offscreen.html", "fonts/atkinson-hyperlegible-next-latin.woff2", "grammar/ort.wasm.min.mjs", "NOTICE-SCOWL.txt"]) {
      assert.ok(existsSync(join(folder, f)), `missing ${f}`);
    }
  }],
];
let failed = 0;
for (const [name, run] of checks) {
  try { run(); console.log(`PASS ${name}`); } catch (error) { failed++; console.log(`FAIL ${name}: ${error.message.split("\n")[0]}`); }
}
process.exit(failed ? 1 : 0);
