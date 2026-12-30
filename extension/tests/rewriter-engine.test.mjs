// The rewriter's page (public/rewriter-engine.js) with a stand-in for wllama. Run: node --test tests/rewriter-engine.test.mjs
import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const calls = [];
globalThis.fakeEngine = {
  tokenize: () => new Promise((r) => setTimeout(r, 40, [1, 2])),  // slow: still open when the first texts are asked for
  restoreSlotState: async (data, slot) => { calls.push(`empty ${slot}`); throw new Error(`nothing in ${data.length} bytes`); },
  createCompletion: async function ({ prompt, abortSignal }) {
    calls.push(`write ${prompt}`);
    return (async function* () {
      for (let i = 0; i < 3; i++) { await new Promise((r) => setTimeout(r, 20)); abortSignal.throwIfAborted(); yield { choices: [{ text: "a" }] }; }
    })();
  },
  exit: async () => { calls.push("exit"); },
};
const wllama = `data:text/javascript,${encodeURIComponent("export class Wllama { constructor() { Object.assign(this, globalThis.fakeEngine); } async loadModel(files, options) { globalThis.loadedWith = options; } }")}`;

let connect;
const folder = { getDirectoryHandle: async () => folder, getFileHandle: async () => ({ getFile: async () => "the model" }) };
const context = vm.createContext({
  AbortController, clearInterval, clearTimeout, setInterval, setTimeout, console: { warn() {} }, Date, Uint8Array, localStorage: { getItem: () => null, setItem() {} },
  fetch: async () => ({ json: async () => ({ version: "1" }) }), navigator: { hardwareConcurrency: 8, storage: { getDirectory: async () => folder } },
  chrome: { runtime: { getURL: () => wllama, onConnect: { addListener: (f) => { connect = f; } } } },
});
new vm.Script(fs.readFileSync(new URL("../public/rewriter-engine.js", import.meta.url), "utf8"), { importModuleDynamically: vm.constants.USE_MAIN_CONTEXT_DEFAULT_LOADER }).runInContext(context);

// One request, as background.js makes it.
function ask(route, body) {
  let hear, gone;
  const told = [];
  const port = { name: "nitpicky-rewriter", onMessage: { addListener: (f) => { hear = f; } }, onDisconnect: { addListener: (f) => { gone = f; } } };
  const done = new Promise((r) => { port.postMessage = (m) => { told.push(m); if (!("wrote" in m)) { gone(); r(m); } }; });
  connect(port);
  hear({ model: { size: "2b", file: "m.gguf" }, route, body });
  return { done, told, stop: () => gone() };
}
const write = (prompt) => ask("/completion", { prompt, n_predict: 9 });
const EMPTY = ["empty 0", "empty 1", "empty 2", "empty 3"];

test("the slots are emptied once before each round of tries, with other requests still open", async () => {
  for (const round of ["one", "two"]) {
    calls.length = 0;
    const words = ask("/tokenize", { content: "hello" }), tries = [1, 2, 3, 4].map((n) => write(`${round} ${n}`));
    for (const t of tries) assert.equal((await t.done).json.content, "aaa");
    assert.deepEqual((await words.done).json.tokens, [1, 2]);
    assert.deepEqual(calls, [...EMPTY, ...[1, 2, 3, 4].map((n) => `write ${round} ${n}`)]);
  }
  assert.deepEqual([globalThis.loadedWith.n_ctx_checkpoints, globalThis.loadedWith.cache_idle_slots, globalThis.loadedWith.n_gpu_layers], [0, false, 0]);
});

test("a stopped request says nothing more, and the next one is answered by the same engine", async () => {
  calls.length = 0;
  const stopped = write("stopped");
  await new Promise((r) => setTimeout(r, 30));
  stopped.stop();
  const before = stopped.told.length;
  await new Promise((r) => setTimeout(r, 60));
  assert.equal(stopped.told.length, before);
  assert.equal((await write("next").done).json.content, "aaa");
  assert.ok(!calls.includes("exit"), calls.join());
});

test("an engine that fails is closed, and the next request starts another", async () => {
  const works = globalThis.fakeEngine.createCompletion;
  await context.NitpickyRewriter.unload();
  globalThis.fakeEngine.createCompletion = async () => { throw new Error("memory ran out"); };
  calls.length = 0;
  assert.equal((await write("x").done).error, "memory ran out");
  globalThis.fakeEngine.createCompletion = works;
  assert.equal((await write("y").done).json.content, "aaa");
  assert.ok(calls.includes("exit"));
  await context.NitpickyRewriter.unload();
});
