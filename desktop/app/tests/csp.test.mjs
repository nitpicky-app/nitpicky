// The app's pages may reach only the hosts the extras need, each the one the extension's own functions use, and
// nothing goes there unless its setting is on (tests/extras-run.test.mjs). Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "../../../extension/public/writing-tools.js";
import "../../../extension/public/feedback.js";
import { VERSION_FILE } from "../../../extension/lib/update.ts";

const csp = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
const tools = globalThis.NitpickyTools;
const hosts = (directive) => csp[directive].split(/\s+/).filter((s) => s.startsWith("https://")).map((s) => s.slice("https://".length)).sort();

test("connect-src has the extension's hosts for Crossref, Wiktionary and Commons recordings, the voice model's, and no others", () => {
  const used = new Set([new URL(tools.sourcesUrl("a b")).host, new URL(tools.definitionUrl("word")).host, new URL(tools.wikitextUrl("word")).host]);
  used.add("commons.wikimedia.org"); // a recording's address, asked of Commons' API (offscreen.js playRecording)
  used.add("upload.wikimedia.org"); // and the file it names
  // Read aloud's model comes from Hugging Face the first time (offscreen.js MODEL), which then sends the file from its own CDN.
  for (const host of ["huggingface.co", "*.huggingface.co", "*.hf.co"]) used.add(host);
  // Opt-in sharing: the project's own feedback server (extension/public/feedback.js ENDPOINT), reached only while "Share suggestions" is on (tests/feedback.test.mjs).
  used.add(new URL(globalThis.NitpickyFeedback.ENDPOINT).host);
  // "A new version is out": one small file of this project's, at most once a day (extension/lib/update.ts); the path keeps every other project out.
  used.add(new URL(".", VERSION_FILE).href.slice("https://".length));
  assert.deepEqual(hosts("connect-src"), [...used].sort());
  assert.match(csp["connect-src"], /ipc: http:\/\/ipc\.localhost/, "the app's own IPC");
  assert.equal(csp["default-src"], "'self'");
});

test("recordings are the only media from the net", () => {
  assert.deepEqual(hosts("media-src"), ["commons.wikimedia.org", "upload.wikimedia.org"]);
});

test("the voice engine ships inside the app, so no page or worker can run a script from outside", () => {
  assert.equal(csp["script-src"], "'self' 'wasm-unsafe-eval'");
  assert.equal(csp["worker-src"], "'self' blob:");
});
