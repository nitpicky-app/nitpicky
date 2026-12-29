// The extension's troubleshooting checks (lib/browser-checks.ts) with stand-ins for the browser.
//   node --test extension/tests/browser-checks.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
createRequire(import.meta.url)("../public/dictation-route.js");
const { TOPICS, runCheck } = await import("../lib/browser-checks.ts");
const { GRAMMAR_FILES, THOROUGH_FILES } = await import("../lib/model-files.ts");

const SPEECH = globalThis.NitpickyDictationRoute.MODELS[0].files;
const files = (names) => names.map((name) => ({ name, size: 9 }));
const absent = { present: false };
const NOTHING = [8080, 18080, 28080].map((port) => ({ port, at: "none" }));
// A browser where everything works on its own model; `over` breaks one thing. `answers` are the worker's, by message type.
function browser({ store = {}, answers = {}, ...over } = {}) {
  const saved = { engine: "tagger", dictation: { on: true }, ...store };
  const said = { "nitpicky-desk": absent, "nitpicky-status": { desk: absent }, "nitpicky-try-engine": { ok: true }, "nitpicky-find-desk": [{ port: 8080, at: "nitpicky" }], "nitpicky-tag": { content: "She goes to school every day." }, ...answers };
  return {
    get: async (d) => ({ ...d, ...saved }), send: async (m) => said[m.type],
    files: async (slot) => files(slot === "grammar" ? GRAMMAR_FILES : THOROUGH_FILES), speech: async () => files(SPEECH),
    wasm: () => true, online: () => true, fetch: async () => new Response("{}"), space: async () => ({ quota: 50e9, usage: 0 }),
    permission: async () => "granted", microphone: async () => {}, ...over,
  };
}
const check = (part, id, over, limit) => runCheck(part, id, browser(over), limit);
async function bad(part, id, over, say, action) {
  const r = await check(part, id, over);
  assert.equal(r.at, "failed", `${part}/${id}: ${JSON.stringify(r)}`);
  assert.match(r.say, say);
  assert.equal(r.action?.id, action);
  return r;
}

test("every check of every page passes in a browser where everything works", async () => {
  assert.deepEqual(Object.fromEntries(Object.entries(TOPICS).map(([p, t]) => [p, t.checks.map((c) => c.id)])), {
    model: ["files", "wasm", "engine"], desktop: ["ports", "model"], download: ["online", "site", "space"], dictation: ["files", "allowed", "microphone"], nothing: ["on", "sites", "model", "sentence"] });
  assert.deepEqual(Object.values(TOPICS).map((t) => t.title), ["The model didn't load", "The desktop app wasn't found", "The download failed", "Dictation didn't work", "Nothing gets underlined"]);
  const desk = { present: true, running: "standard", model: "standard", notice: null };
  for (const [part, topic] of Object.entries(TOPICS)) for (const { id } of topic.checks) {
    const r = await check(part, id, part === "desktop" ? { answers: { "nitpicky-status": { desk } } } : {});
    assert.equal(r.at, "passed", `${part}/${id}: ${JSON.stringify(r)}`);
  }
});

test("the model's page names the missing files, a browser that can't run it, and the engine's own error", async () => {
  await bad("model", "files", { files: async () => [{ name: "model.onnx", size: 0 }, ...files(["config.json"])] }, /model\.onnx, tokenizer\.json, verb-form-vocab\.txt/, "add-model");
  await bad("model", "files", { store: { engine: "tagger-thorough" }, files: async (s) => (s === "grammar" ? files(GRAMMAR_FILES) : []) }, /Thorough.*model\.onnx, config\.json, tokenizer\.json/, "add-model");
  await bad("model", "files", { store: { engine: "none" } }, /No grammar model/, "add-model");
  await bad("model", "wasm", { wasm: () => false }, /WebAssembly/);
  await bad("model", "engine", { answers: { "nitpicky-try-engine": { ok: false, error: "no available backend found" } } }, /^no available backend found$/, "add-model");
});

test("the desktop's page tells nothing there from another program and from an app without a model", async () => {
  const none = await bad("desktop", "ports", { answers: { "nitpicky-find-desk": NOTHING } }, /Nothing answered/, "get-desktop");
  assert.equal(none.command, "Get-Process nitpicky*");
  const other = await bad("desktop", "ports", { answers: { "nitpicky-find-desk": [{ port: 8080, at: "other" }, ...NOTHING.slice(1)] } }, /port 8080/);
  assert.equal(other.command, "Get-NetTCPConnection -LocalPort 8080,18080,28080 -State Listen");
  await bad("desktop", "ports", { answers: { "nitpicky-find-desk": [{ port: 8080, at: "other" }, { port: 18080, at: "starting" }, { port: 28080, at: "none" }] } }, /starting/);
  assert.match((await check("desktop", "ports", { answers: { "nitpicky-find-desk": [{ port: 8080, at: "other" }, { port: 18080, at: "nitpicky" }] } })).say, /18080/);
  const slow = await check("desktop", "ports", { answers: { "nitpicky-find-desk": [{ port: 8080, at: "slow" }, ...NOTHING.slice(1)] } });
  assert.ok(slow.at === "unknown" && /port 8080 didn't answer in time/i.test(slow.say), "a port that didn't answer in time is no other program");
  await bad("desktop", "model", { answers: { "nitpicky-status": { desk: { present: false, model: "standard", running: null, notice: "The desktop app is running but has no grammar model set up." } } } }, /no grammar model set up/);
  assert.equal((await check("desktop", "model")).at, "unknown", "no app to ask");
});

test("the download's page: offline, a site that refuses or can't be reached, and too little space", async () => {
  await bad("download", "online", { online: () => false }, /offline/);
  const asked = [];
  await check("download", "site", { fetch: async (url) => { asked.push(url); return new Response("{}"); } });
  assert.deepEqual(asked, ["https://huggingface.co/nitpicky-app/grammar-standard/resolve/main/config.json"], "one small file of our own repo");
  for (const status of [401, 403, 404]) await bad("download", "site", { fetch: async () => new Response("", { status }) }, /^The models can't be downloaded yet\.$/);
  await bad("download", "site", { fetch: async () => new Response("", { status: 503 }) }, /503/);
  await bad("download", "site", { fetch: async () => { throw new TypeError("Failed to fetch"); } }, /couldn't be reached/);
  await bad("download", "space", { space: async () => ({ quota: 10e6, usage: 5e6 }) }, /5 MB is free.*Standard needs \d+ MB/);
});

test("dictation's page: off, no model, a microphone that wasn't allowed, blocked, missing or busy", async () => {
  await bad("dictation", "files", { store: { dictation: { on: false } } }, /turned off/, "open-dictation");
  await bad("dictation", "files", { speech: async () => files(SPEECH.slice(1)) }, new RegExp(SPEECH[0].replace(/\./g, "\\.")), "open-dictation");
  await bad("dictation", "allowed", { permission: async () => "prompt" }, /hasn't been allowed/, "allow-microphone");
  await bad("dictation", "allowed", { permission: async () => "denied" }, /blocked/);
  const failing = (name) => ({ microphone: async () => { throw new DOMException("x", name); } });
  await bad("dictation", "microphone", failing("NotFoundError"), /No microphone/);
  await bad("dictation", "microphone", failing("NotReadableError"), /couldn't be opened/);
  assert.equal((await check("dictation", "microphone", { permission: async () => "prompt", microphone: async () => assert.fail("it must not ask") })).at, "unknown", "opening it would ask");
});

test("nothing underlined: off, no site on the list, no model, a model that finds nothing or says nothing", async () => {
  await bad("nothing", "on", { store: { enabled: false } }, /turned off/, "turn-on");
  await bad("nothing", "on", { store: { checkWriting: false } }, /turned off/, "turn-on");
  await bad("nothing", "sites", { store: { siteMode: "only", onlySites: [] } }, /none is on the list/);
  const two = await check("nothing", "sites", { store: { paused: ["bank.example", "clinic.example"] } });
  assert.match(two.say, /turned off on 2 sites/);
  assert.ok(!two.say.includes("example"), "the details may be sent to someone: no site names");
  await bad("nothing", "model", { store: { engine: "none" } }, /No grammar model/, "add-model");
  assert.equal((await check("nothing", "model", { store: { engine: "none" }, answers: { "nitpicky-desk": { present: true, running: "standard" } } })).at, "passed", "the desktop app's counts");
  await bad("nothing", "sentence", { answers: { "nitpicky-tag": { error: true } } }, /didn't answer/, "fix-model");
  await bad("nothing", "sentence", { answers: { "nitpicky-tag": { content: "She go to school every day." } } }, /found nothing/);
  assert.equal((await check("nothing", "sentence", { answers: { "nitpicky-tag": { error: true, again: true } } })).at, "unknown", "still loading");
});

test("a check that hangs, breaks or doesn't exist is unknown, never passed", async () => {
  assert.equal((await check("download", "site", { fetch: () => new Promise(() => {}) }, 30)).at, "unknown");
  assert.equal((await check("model", "files", { files: async () => { throw new Error("no"); } })).at, "unknown");
  assert.equal((await check("model", "engine", { answers: { "nitpicky-try-engine": undefined } })).at, "unknown", "no answer at all");
  for (const id of ["nope", "toString"]) assert.equal((await check("model", id)).at, "unknown");
  assert.equal(TOPICS.model.checks.find((c) => c.id === "engine").doing, "Loading the model…");
});
