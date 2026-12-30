// background.js asks the desktop app for each sentence first (POST /nitpicky/correct on its gate) and falls back to the offscreen page:
// the reply used, every failure's fallback and back-off, the popup's "desktop answered" flag. The real background.js runs in a vm
// with stand-ins for chrome.*, against a fake desktop server on a free port (only the host:port fetch goes to is rewritten, so
// the shipped SERVER constant is what's tested). No Chrome needed. The careful check (POST /nitpicky/careful) goes through the real
// offscreen.js too, in a vm of its own. The status and model routes (POST /nitpicky/status, /nitpicky/model) are faked with the
// shapes of the desktop's serve.rs, and the content script's engine (llm-engine.js with its neighbours) runs in a vm of its own,
// its messages going to that worker.
// node extension/tests/desktop-check.mjs
import assert from "node:assert/strict";
import http from "node:http";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const PUBLIC = join(dirname(fileURLToPath(import.meta.url)), "..", "public");
(await import("node:module")).createRequire(import.meta.url)(join(PUBLIC, "memory.js"));  // sets globalThis.NitpickyMemory: the key, as the page computes it
const source = readFileSync(join(PUBLIC, "background.js"), "utf8");
const speedSource = readFileSync(join(PUBLIC, "speed-test.js"), "utf8"), catalogSource = readFileSync(join(PUBLIC, "model-catalog.js"), "utf8");
const offscreenSource = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "public", "offscreen.js"), "utf8");
assert.match(offscreenSource, /const CAREFUL_WAIT = 120_000;/, "the offscreen page's wait is unchanged");
assert.match(source, /const PORTS = \[8080, 18080, 28080\]/, "the ports are the desktop's (state.rs PORTS)");
assert.ok(readFileSync(join(PUBLIC, "..", "..", "desktop", "app", "src-tauri", "src", "state.rs"), "utf8").includes("pub const PORTS: [u16; 3] = [8080, 18080, 28080];"), "and the desktop's are the extension's");

// The fake desktop: `mode` picks what it does; `asked` holds the request bodies it got.
let mode = "ok", raw = null, literal = "", serverRewriter = false;
const asked = [];
const GOOD = { content: "She goes home.", flagged: "She goes home. And", optional: [{ start: 1, end: 2, replacement: "x", reason: "r" }], unknown: ["goes"], cut: true };
const desktop = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    if (dead) { req.socket.destroy(); return; }  // the desktop app quit
    if (req.url === "/nitpicky/status" || req.url === "/nitpicky/model") { deskRoute(req, body, res); return; }
    if (req.url === "/models" && statusMode === "hungModels") { setTimeout(() => res.destroy(), 3000).unref(); return; }
    if (req.url === "/models" && serverRewriter) { res.writeHead(200).end(JSON.stringify({ data: [{ id: "nitpicky-rewriter-2b.Q8_0", source: "preset" }] })); return; }
    if (req.url === "/tokenize") { res.writeHead(200).end(JSON.stringify({ tokens: ["server", JSON.parse(body).model] })); return; }
    if (req.url === "/models") { res.writeHead(404); res.end(); return; }  // the status check's look at llama-server
    if (req.url === "/nitpicky/careful" && body === "") { probes++; res.writeHead(probeAnswer, { "content-type": "application/json" }).end('{"error":"x"}'); return; }  // the status's look
    if (req.url === "/nitpicky/careful") { carefulAnswer(req, JSON.parse(body), res); return; }
    if (req.url === "/nitpicky/stage") { stageAnswer(req, JSON.parse(body), res); return; }
    assert.equal(req.method + " " + req.url, "POST /nitpicky/correct");
    const ask = JSON.parse(body);
    asked.push(ask);
    if (ask.sentence.startsWith("SLOW500")) { setTimeout(() => res.writeHead(500).end("{}"), 300); return; }
    if (ask.sentence.startsWith("FAST500")) { res.writeHead(500).end("{}"); return; }
    if (ask.sentence.startsWith("SLOWLOAD")) { setTimeout(() => res.writeHead(503).end(JSON.stringify({ error: "loading" })), 300); return; }
    const send = (code, text) => { res.writeHead(code, { "content-type": "application/json" }); res.end(text); };
    if (mode === "loadingOnce" || mode === "busyOnce") { send(503, JSON.stringify({ error: mode === "loadingOnce" ? "loading" : "the desktop app's grammar model is busy" })); mode = "ok"; return; }
    if (mode === "ok") send(200, JSON.stringify(GOOD));
    else if (mode === "byrules") send(200, JSON.stringify(ask.rules ? { content: ask.sentence } : GOOD));  // the desktop's answer depends on the rules it was sent
    else if (mode === "bymemory") send(200, JSON.stringify(ask.dictionary ? { content: ask.sentence } : GOOD));  // the desktop's answer depends on the dictionary it was sent
    else if (mode === "raw") send(200, JSON.stringify(raw));
    else if (mode === "slow2") setTimeout(() => send(200, JSON.stringify(GOOD)), 2000);
    else if (mode === "slow25") setTimeout(() => send(200, JSON.stringify(GOOD)), 2500);
    else if (mode === "plain") send(200, JSON.stringify({ content: "Plain." }));
    else if (mode === "500") send(500, '{"error":"the check failed"}');
    else if (mode === "400") send(400, '{"error":"not a sentence to check"}');
    else if (mode === "loading") send(503, '{"error":"loading"}');
    else if (mode === "busy") send(503, JSON.stringify({ error: "the desktop app's grammar model is busy" }));
    else if (mode === "rawtext") send(503, literal);
    else if (mode === "literal") send(503, JSON.stringify({ error: literal }));
    else if (mode === "failed") send(503, '{"error":"the desktop app\'s thorough model couldn\'t be loaded"}');
    else if (mode === "501") send(501, '{"error":"needs the large model"}');
    else if (mode === "badjson") send(200, "not json {");
    else if (mode === "shape") send(200, '{"nope":1}');
    else if (mode === "shape2") send(200, '{"content":"x","optional":"no"}');
    else if (mode === "html") send(200, "<html></html>");
    else if (mode === "hang") setTimeout(() => res.destroy(), 3000).unref();
    else if (mode === "hang8") setTimeout(() => res.destroy(), 8000).unref();
  });
});
// The careful route: `carefulMode` picks what it does; `carefulAsked` holds the request bodies and their Origin headers.
let carefulMode = "ok", carefulRaw = null, probeAnswer = 400, probes = 0;  // an empty ask: 400 with the 12B, 503 without (serve.rs)
const carefulAsked = [];
const CAREFUL = { suggestions: [{ start: 3, end: 5, replacement: "goes", reason: "The spelling or form of this word looks off.", type: "grammar" }], partial: false };
function carefulAnswer(req, ask, res) {
  carefulAsked.push({ ...ask, origin: req.headers.origin });
  const send = (code, value) => { res.writeHead(code, { "content-type": "application/json" }); res.end(typeof value === "string" ? value : JSON.stringify(value)); };
  const m = ask.text.startsWith("SLOW ") ? "slow" : carefulMode;
  if (m === "ok") send(200, CAREFUL);
  else if (m === "raw") send(200, carefulRaw);
  else if (m === "slow") setTimeout(() => send(200, CAREFUL), 400);
  else if (m === "hang") setTimeout(() => res.destroy(), 3000).unref();
  else send(Number(m), { error: "no" });
}
// The text-stage route (POST /nitpicky/stage, serve.rs): `stageMode` picks what it does; `stageAsked` holds the request bodies. "ok" stands
// in for the stage's layers with one edit of its own: "She" to "The" at the start of the merged text.
let stageMode = "ok";
const stageAsked = [];
function stageAnswer(req, ask, res) {
  stageAsked.push(ask);
  const send = (code, value) => { res.writeHead(code, { "content-type": "application/json" }); res.end(typeof value === "string" ? value : JSON.stringify(value)); };
  if (stageMode === "ok") send(200, { merged: ask.merged.replace(/^She/, "The") });
  else if (stageMode === "bad") send(200, { nope: 1 });
  else if (stageMode === "hang") setTimeout(() => res.destroy(), 3000).unref();
  else if (stageMode === "loading") send(503, { error: "loading" });
  else send(Number(stageMode), { error: "no" });
}
// The status and model routes, in serve.rs's shapes: `statusMode` picks what /nitpicky/status does and `deskState` is its answer;
// `statusAsks` counts the asks; `modelAsked` holds /nitpicky/model's bodies, and `modelAnswer` ([code, body]) overrides its reply.
const IDS = ["light", "standard", "thorough", "12b"];
const MODELS = IDS.map((id) => ({ id, usable: id !== "12b", why: id === "12b" ? "The 12B's files aren't on this computer." : null }));
const STATUS = (model = "standard", running = model, careful = false) => ({ version: 1, grammar_model: model, running, models: MODELS, careful });
let dead = false, statusMode = "ok", deskState = STATUS(), statusRaw = null, statusAsks = 0, modelAnswer = null, modelDelay = 0;
const switchTimers = [];  // a switch's later steps, cleared between tests so one test's switch never lands in the next
const modelAsked = [];
function deskRoute(req, body, res) {
  const send = (code, value) => { res.writeHead(code, { "content-type": "application/json" }); res.end(typeof value === "string" ? value : JSON.stringify(value)); };
  assert.equal(req.method, "POST");
  if (req.url === "/nitpicky/status") {
    statusAsks++;
    if (statusMode === "ok" || statusMode === "hungModels") send(200, deskState);
    else if (statusMode === "404") send(404, "");
    else if (statusMode === "starting") send(503, { error: "starting" });
    else if (statusMode === "raw") send(200, statusRaw);
    else if (statusMode === "hang") setTimeout(() => res.destroy(), 3000).unref();
    return;
  }
  if (statusMode === "404") { send(404, ""); return; }
  const ask = JSON.parse(body);
  modelAsked.push(ask);
  if (modelAnswer) { setTimeout(() => send(...modelAnswer), modelDelay === "hang" ? 0 : modelDelay); return; }  // refused before any change
  // As the real desktop (state.rs apply_settings): the new settings at once, so the status names the pick while `running` is still the
  // old model; `running` when the checks are back (modelDelay, or half of it for the 12B, whose `careful` comes when its server is
  // back, at modelDelay), and then the answer. "hang": the answer never comes, `running` after 3 s. "fallback": the answer never
  // comes and `running` stays the old model (the pick couldn't start).
  const pick = ask.grammar_model, later = (ms, change) => switchTimers.push(setTimeout(() => { deskState = { ...deskState, ...change }; }, ms).unref());
  deskState = { ...deskState, grammar_model: pick };
  if (modelDelay === "fallback") return;
  if (modelDelay === "hang") { later(3000, { running: pick, careful: ["12b", "own"].includes(pick) }); return; }
  later(["12b", "own"].includes(pick) ? modelDelay / 2 : modelDelay, { running: pick, careful: false });
  switchTimers.push(setTimeout(() => { deskState = { ...deskState, careful: ["12b", "own"].includes(pick) }; send(200, deskState); }, modelDelay));
}
await new Promise((r) => desktop.listen(0, "127.0.0.1", r));
const port = desktop.address().port;
// A port nothing listens on: the desktop absent.
const closed = http.createServer();
await new Promise((r) => closed.listen(0, "127.0.0.1", r));
const absentPort = closed.address().port;
await new Promise((r) => closed.close(r));

// A fresh background worker: its own back-off state, a clock the test moves, and an offscreen page that answers "OFFSCREEN <sentence>".
// noModel: the browser has no grammar model of its own, so the offscreen page fails every sentence.
// fastWaits: the worker's own fetch waits are a tenth as long (1.5 s is 150 ms), so a run of timeouts takes little real time.
// speed: what the offscreen page's speed test answers (null: it fails); cpu: false is a browser without chrome.system.cpu (Firefox);
// local: the extension's local storage, shared by workers that are one browser.
const BENCH = { single: 10, multi: 20, memGbps: 5 };
function worker(at = port, session = {}, { noModel = false, fastWaits = false, speed = BENCH, cpu = true, local = {}, step = 0, second = absentPort, rewriters = [] } = {}) {  // second: what 18080 leads to
  const w = { clock: 1_000_000, offscreen: 0, urls: [], listener: null, page: null, waits: [], offscreenStages: [], speedRuns: 0, ports: [], pageHears: () => ({ go: true }) };
  const fetchLocal = (url, init) => { w.urls.push(String(url)); return fetch(String(url).replace(/^http:\/\/127\.0\.0\.1:(\d+)/, (_, p) => `http://127.0.0.1:${{ 8080: at, 18080: second }[p] ?? absentPort}`), init); };
  // The offscreen page: the real offscreen.js for the careful call (its 120 s wait shortened to 1 s here), else a stand-in.
  const shortWait = { any: (s) => AbortSignal.any(s), timeout: (ms) => { w.waits.push(ms); return AbortSignal.timeout(ms === 120_000 ? 1000 : ms); } };
  vm.runInNewContext(offscreenSource, { navigator: {}, chrome: { runtime: { onMessage: { addListener: (f) => (w.page = f) } } }, globalThis: { NitpickyTools: { createVoice: () => ({}) } }, NitpickyTools: {}, fetch: fetchLocal, AbortSignal: shortWait, AbortController, JSON, console });
  // The rewriter's page (rewriter-engine.js): says it is loading, then answers, or waits for Stop. `rewriters`: the files this browser has.
  const connect = ({ name }) => {
    const heard = [], ask = { name };
    w.ports.push(ask);
    return { onMessage: { addListener: (f) => heard.push(f) }, onDisconnect: { addListener() {} }, disconnect: () => { ask.closed = true; },
      postMessage: (m) => {
        const say = (reply, ms) => setTimeout(() => heard.forEach((f) => f(reply)), ms);
        Object.assign(ask, JSON.parse(JSON.stringify(m)));
        say({ wrote: -1 }, 5);
        if (!m.body.wait) say(m.body.broken ? { error: "no memory", cantStart: true } : { json: { tokens: ["browser", m.model.size] } }, 20);
      } };
  };
  const at_ = (tree) => { const get = async (n) => { if (!tree[n]) throw new Error("NotFoundError"); return at_(tree[n]); }; return { getDirectoryHandle: get, getFileHandle: get }; };
  const file = { "2b": "nitpicky-rewriter-2b.Q8_0.gguf", "4b": "nitpicky-rewriter-4b-rs4d.Q8_0.gguf" };
  const storage = rewriters.length ? { storage: { getDirectory: async () => at_({ models: Object.fromEntries(rewriters.map((s) => [`rewriter-${s}`, { [file[s]]: {} }])) }) } } : {};
  const chrome = {
    runtime: {
      connect,
      onInstalled: { addListener() {} },
      onMessage: { addListener: (f) => (w.listener = f) },
      sendMessage: async (m) => {
        if (m.type === "nitpicky-offscreen-careful") return new Promise((resolve) => w.page(JSON.parse(JSON.stringify(m)), {}, (r) => resolve(JSON.parse(JSON.stringify(r)))));
        // the offscreen text stage (this browser's folder): with a model, it makes the same edit, so a fallback to it can be seen
        if (m.type === "nitpicky-offscreen-text-stage") { w.offscreenStages.push(m); return noModel ? { error: true } : { merged: m.merged.replace(/^She/, "The") }; }
        if (m.type === "nitpicky-offscreen-speed-test") { w.speedRuns++; return speed ? { bench: speed } : { error: "no runtime" }; }
        w.offscreen++; return m.sentence === "Break it." || noModel ? { error: "no model" } : { content: `OFFSCREEN ${m.sentence}` };
      },
      getPlatformInfo() {},
      getManifest: () => ({ version: "0.2.0" }),
    },
    system: { ...(cpu ? { cpu: { getInfo: async () => ({ modelName: "Test CPU @ 3 GHz", numOfProcessors: 8 }) } } : {}), memory: { getInfo: async () => ({ capacity: 16 * 2 ** 30, availableCapacity: 8 * 2 ** 30 }) } },
    offscreen: { hasDocument: async () => true },
    storage: { local: { get: async (defaults = {}) => ({ ...defaults, ...JSON.parse(JSON.stringify(local)) }), set: async (v) => { Object.assign(local, JSON.parse(JSON.stringify(v))); } },
      session: { get: async (key) => (typeof key === "string" ? { [key]: session[key] } : { ...key, ...session }), set: async (v) => { Object.assign(session, JSON.parse(JSON.stringify(v))); } } },
    tabs: { create() {}, sendMessage: async (_, m) => w.pageHears(m), onRemoved: { addListener() {} }, onUpdated: { addListener() {} } },
  };
  const waits = fastWaits ? { any: (s) => AbortSignal.any(s), timeout: (ms) => AbortSignal.timeout(ms / 10) } : AbortSignal;
  const sandbox = vm.createContext({ chrome, importScripts() {}, fetch: fetchLocal, AbortSignal: waits, AbortController, URL, console, setTimeout: (fn, ms) => setTimeout(fn, fastWaits && ms === 1000 ? 100 : ms), clearTimeout, setInterval, clearInterval, Date: { now: () => (w.clock += step) }, TextDecoderStream, TextEncoder, navigator: { hardwareConcurrency: 6, ...storage } });  // step: each look at the clock moves it (the timings test)
  vm.runInContext(speedSource, sandbox);  // background.js's importScripts("speed-test.js"): the machine's details
  vm.runInContext(catalogSource, sandbox);
  vm.runInContext(source, sandbox);
  // out of the vm's realm; a message the worker doesn't handle answers "no reply" instead of never
  w.send = (message, sender = {}) => new Promise((resolve) => { if (w.listener(message, sender, (r) => resolve(JSON.parse(JSON.stringify(r ?? null)))) !== true) resolve("no reply"); });
  w.careful = (text = "She go home.", breaks = []) => w.send({ type: "nitpicky-careful", text, breaks });
  w.tag = (sentence = "She go home.", thorough = false) => w.send({ type: "nitpicky-tag", sentence, doc: [["go", false]], thorough });
  w.desk = () => w.send({ type: "nitpicky-desk" });
  w.machine = (again) => w.send({ type: "nitpicky-machine", ...(again ? { again } : {}) });
  w.local = local;
  return w;
}

// A page with the content script's engine (wxt.config.ts's order), its messages going to worker `w` and its clock w's; with no
// worker, a page outside the extension. `stored` is the extension's saved settings.
const PAGE_FILES = ["ai-tells.js", "rules.js", "memory.js", "rules-new.js", "llm-engine.js", "writing-tools.js"].map((f) => readFileSync(join(PUBLIC, f), "utf8"));
// realStage: the text stage goes to the worker too (the desktop's route, then the offscreen page), not the mock; log: the page's console.
function page(w, stored = { engine: "none" }, { realStage = false, log = console } = {}) {
  const chrome = w && {
    // the whole-message text stage is not under test here (except with realStage): the mock answers it with the merged text unchanged
    runtime: { id: "nitpicky", sendMessage: (m) => (m.type === "nitpicky-text-stage" && !realStage ? Promise.resolve({ merged: m.merged }) : w.send(m)) },
    storage: { local: { get: (defaults, done) => setTimeout(() => done({ ...defaults, ...stored })) }, onChanged: { addListener() {} } },
  };
  const context = vm.createContext({ chrome, console: log, setTimeout, clearTimeout, TextEncoder, Date: w ? { now: () => w.clock } : Date });
  for (const code of PAGE_FILES) vm.runInContext(code, context);
  const p = { engine: context.NitpickyEngine, llm: context.NitpickyLLM, updates: 0, asksBefore: statusAsks };
  p.loaded = async () => { await until(() => statusAsks > p.asksBefore); await wait(50); };  // its first status answer has arrived
  p.engine.onUpdate = () => p.updates++;
  p.check = (t) => JSON.parse(JSON.stringify(p.engine.check(t)));
  return p;
}
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(ok, ms = 3000) {
  for (const end = Date.now() + ms; !ok(); await wait(10)) if (Date.now() > end) throw new Error(`waited ${ms} ms for ${ok}`);
}
// Bad replies: any invalid element makes the whole reply unusable.
const BAD = [
  ["a null in optional", { content: "x", optional: [null] }],
  ["an optional that is a string", { content: "x", optional: ["a"] }],
  ["a string offset", { content: "x", optional: [{ start: "0", end: 1, replacement: "a" }] }],
  ["a fractional offset", { content: "x", optional: [{ start: 0.5, end: 1, replacement: "a" }] }],
  ["a negative offset", { content: "x", optional: [{ start: -1, end: 1, replacement: "a" }] }],
  ["an offset past the sentence", { content: "x", optional: [{ start: 0, end: 13, replacement: "a" }] }],
  ["end before start", { content: "x", optional: [{ start: 5, end: 2, replacement: "a" }] }],
  ["a replacement that isn't a string", { content: "x", optional: [{ start: 0, end: 1, replacement: 7 }] }],
  ["a reason that isn't a string", { content: "x", optional: [{ start: 0, end: 1, replacement: "a", reason: 1 }] }],
  ["a huge replacement", { content: "x", optional: [{ start: 0, end: 1, replacement: "a".repeat(5000) }] }],
  ["a non-string unknown word", { content: "x", unknown: ["a", 2] }],
  ["unknown that isn't a list", { content: "x", unknown: "a" }],
  ["flagged that isn't a string", { content: "x", flagged: 1 }],
  ["cut that isn't a boolean", { content: "x", cut: "yes" }],
  ["a content that isn't a string", { content: 5 }],
];
const off = (s) => ({ content: `OFFSCREEN ${s}` });
const results = [];
async function test(name, fn) {
  stageMode = "ok"; stageAsked.length = 0;
  mode = "ok"; asked.length = 0; carefulMode = "ok"; carefulAsked.length = 0; probeAnswer = 400; probes = 0;
  dead = serverRewriter = false; statusMode = "ok"; deskState = STATUS(); statusAsks = 0; modelAsked.length = 0; modelAnswer = null; modelDelay = 0;
  switchTimers.splice(0).forEach(clearTimeout);
  try { await fn(); results.push(`PASS ${name}`); } catch (e) { results.push(`FAIL ${name}: ${e.message}`); }
}

await test("the desktop's reply is used, with every field, and the offscreen page isn't asked", async () => {
  const w = worker();
  assert.deepEqual(await w.tag(), GOOD);
  assert.equal(w.offscreen, 0);
  assert.deepEqual(asked, [{ sentence: "She go home.", doc: [["go", false]], caps: true, thorough: false }]);
  assert.equal(w.urls[0], "http://127.0.0.1:8080/nitpicky/correct");
  mode = "plain";
  assert.deepEqual(await w.tag("Plain"), { content: "Plain." });
});

for (const [name, m] of [["a 500", "500"], ["bad JSON", "badjson"], ["a reply of the wrong shape", "shape"], ["an optional that isn't a list", "shape2"], ["a page that isn't JSON", "html"], ["an unexpected 503", "failed"]]) {
  await test(`${name}: the offscreen answer is used, and for 30 s the desktop isn't asked again`, async () => {
    const w = worker();
    mode = m;
    assert.deepEqual(await w.tag("One."), off("One."));
    assert.equal(asked.length, 1);
    mode = "ok";
    w.clock += 29_000;
    assert.deepEqual(await w.tag("Two."), off("Two."));
    assert.equal(asked.length, 1, "backed off");
    w.clock += 1_001;
    assert.deepEqual(await w.tag("Three."), GOOD);
    assert.equal(asked.length, 2);
  });
}

for (const [name, body] of BAD) {
  await test(`${name}: the whole reply is refused, the offscreen answer used, 30 s back-off`, async () => {
    const w = worker();
    mode = "raw"; raw = body;
    assert.deepEqual(await w.tag("She go home."), off("She go home."));
    mode = "ok";
    assert.deepEqual(await w.tag("Two."), off("Two."));
    assert.equal(asked.length, 1);
  });
}

await test("a good reply is rebuilt from checked fields: extra properties don't come through", async () => {
  const w = worker();
  mode = "raw";
  raw = { content: "She goes home.", extra: 1, optional: [{ start: 0, end: 12, replacement: "x", evil: "y", type: "clarity" }, { start: 3, end: 3, replacement: "" }], unknown: ["a"], cut: false, __proto__x: 1 };
  assert.deepEqual(await w.tag("She go home."), { content: "She goes home.", optional: [{ start: 0, end: 12, replacement: "x", type: "clarity" }, { start: 3, end: 3, replacement: "" }], unknown: ["a"], cut: false });
});

await test("the desktop absent: the offscreen answer at once, then no more asking for 30 s", async () => {
  const w = worker(absentPort);
  const began = Date.now();
  assert.deepEqual(await w.tag("One."), off("One."));
  assert.ok(Date.now() - began < 1000, "a refused connection is quick");
  assert.equal(w.urls.length, 1);
  assert.deepEqual(await w.tag("Two."), off("Two."));
  assert.equal(w.urls.length, 1, "backed off");
  w.clock += 30_001;
  await w.tag("Three.");
  assert.equal(w.urls.length, 2);
});

await test("a hang costs 1.5 s at most, once; the next sentences don't wait", async () => {
  const w = worker();
  mode = "hang";
  let began = Date.now();
  assert.deepEqual(await w.tag("One."), off("One."));
  const first = Date.now() - began;
  assert.ok(first >= 1400 && first < 2000, `first took ${first} ms`);
  began = Date.now();
  assert.deepEqual(await w.tag("Two."), off("Two."));
  assert.deepEqual(await w.tag("Three."), off("Three."));
  assert.ok(Date.now() - began < 200, "no wait while backed off");
  assert.equal(asked.length, 1);
});

await test("a hang after the headers (a stalled body) is cut off at 1.5 s too", async () => {
  const slow = http.createServer((req, res) => { res.writeHead(200, { "content-type": "application/json" }); res.write('{"content":'); setTimeout(() => res.destroy(), 3000).unref(); });
  await new Promise((r) => slow.listen(0, "127.0.0.1", r));
  const w2 = worker(slow.address().port);
  const began = Date.now();
  assert.deepEqual(await w2.tag("One."), off("One."));
  assert.ok(Date.now() - began < 2000);
  slow.closeAllConnections();
  await new Promise((r) => slow.close(r));
});

await test("loading (503) backs off 2 s, not 30", async () => {
  const w = worker();
  mode = "loading";
  assert.deepEqual(await w.tag("One."), off("One."));
  mode = "ok";
  w.clock += 1_500;
  assert.deepEqual(await w.tag("Two."), off("Two."));
  assert.equal(asked.length, 1);
  w.clock += 600;
  assert.deepEqual(await w.tag("Three."), GOOD);
});

for (const [name, m] of [["loading", "loading"], ["busy", "busy"]]) {
  for (const thorough of [false, true]) {
    await test(`a ${name} 503${thorough ? " for thorough" : ""} backs off 2 s for every ask, thorough not for 5 minutes`, async () => {
      const w = worker();
      mode = m;
      assert.deepEqual(await w.tag("One.", thorough), off("One."));
      mode = "ok";
      w.clock += 1_500;
      assert.deepEqual(await w.tag("Two.", thorough), off("Two."));
      assert.deepEqual(await w.tag("Two.", !thorough), off("Two."));
      assert.equal(asked.length, 1);
      w.clock += 600;
      assert.deepEqual(await w.tag("Three.", thorough), GOOD);
    });
  }
}

await test("a 503 that isn't exactly loading or busy, or isn't JSON, backs off 30 s", async () => {
  for (const body of [`{"error":"the desktop app's grammar model couldn't be loaded"}`, `"loading"`, `{"error":"is busy now"}`, "{}", "loading"]) {
    const w = worker();
    mode = "rawtext"; literal = body;
    assert.deepEqual(await w.tag("One."), off("One."));
    mode = "ok";
    w.clock += 2_100;
    assert.deepEqual(await w.tag("Two."), off("Two."), body);
  }
});

// The desktop's own words (serve.rs busy()) are what background.js has to recognize: read them from the source.
await test("every 503 text serve.rs's busy() says is recognized (2 s), so the two can't drift", async () => {
  const rust = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "..", "desktop", "app", "src-tauri", "src", "serve.rs"), "utf8");
  const body = rust.match(/fn busy\(&self\)[^{]*\{([\s\S]*?)\n    \}/)?.[1];
  assert.ok(body, "serve.rs has no busy()");
  const said = [...body.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1].replace(/\\'/g, "'"));
  assert.ok(said.includes("loading") && said.some((t) => t.endsWith("is busy")) && said.length === 2, `busy() says ${JSON.stringify(said)}`);
  for (const text of said) {
    const w = worker();
    mode = "literal"; literal = text;
    assert.deepEqual(await w.tag("One."), off("One."));
    mode = "ok";
    w.clock += 2_100;
    assert.deepEqual(await w.tag("Two."), GOOD, `"${text}" should be a 2 s back-off`);
  }
});

await test("a 400 (a lone surrogate) falls back for that sentence only, with no back-off", async () => {
  const w = worker();
  mode = "400";
  assert.deepEqual(await w.tag("Bad."), off("Bad."));
  mode = "ok";
  assert.deepEqual(await w.tag("Fine."), GOOD);
  assert.equal(asked.length, 2);
});

await test("thorough: a 501 falls back and thorough isn't asked for 5 minutes; normal requests still are", async () => {
  const w = worker();
  mode = "501";
  assert.deepEqual(await w.tag("One.", true), off("One."));
  mode = "ok";
  assert.deepEqual(await w.tag("Two.", false), GOOD, "normal unaffected");
  assert.deepEqual(await w.tag("Three.", true), off("Three."), "thorough not asked");
  assert.equal(asked.length, 2);
  w.clock += 299_000;
  assert.deepEqual(await w.tag("Four.", true), off("Four."));
  w.clock += 2_000;
  assert.deepEqual(await w.tag("Five.", true), GOOD);
  assert.equal(asked.at(-1).thorough, true);
});

await test("thorough that can't be loaded (503) is held back for 5 minutes, normal requests unaffected", async () => {
  const w = worker();
  mode = "failed";
  assert.deepEqual(await w.tag("One.", true), off("One."));
  mode = "ok";
  assert.deepEqual(await w.tag("Two.", false), GOOD);
  assert.deepEqual(await w.tag("Three.", true), off("Three."));
});

await test("the popup's flag: on for a minute after the desktop answered, else off", async () => {
  const w = worker();
  const status = async () => (await w.send({ type: "nitpicky-status" })).desktop;
  assert.equal(await status(), false, "never asked");
  await w.tag();
  assert.equal(await status(), true);
  w.clock += 59_000;
  assert.equal(await status(), true);
  w.clock += 2_000;
  assert.equal(await status(), false);
  mode = "500";
  w.clock += 31_000;
  await w.tag();
  assert.equal(await status(), false, "a failure isn't an answer");
});

await test("a desktop that never answers changes nothing: the offscreen reply as before, and an offscreen failure is still an error", async () => {
  const w = worker(absentPort);
  assert.deepEqual(await w.tag("One."), off("One."));
  assert.deepEqual(await w.tag("Break it."), { error: true });
  const status = await w.send({ type: "nitpicky-status" });
  assert.equal(status.running, false);
  assert.equal(status.desktop, false);
});

await test("a back-off runs from when the request failed, and a later 2 s never shortens a 30 s", async () => {
  const w = worker();
  const slow = w.tag("SLOW500 a"); // fails 300 ms later; the clock moves 10 s meanwhile
  w.clock += 10_000;
  await slow;
  w.clock += 29_000; // 29 s after the failure
  assert.deepEqual(await w.tag("Two."), off("Two."));
  assert.equal(asked.length, 1);
  w.clock += 1_100;
  assert.deepEqual(await w.tag("Three."), GOOD);
  // A loading answer arriving after a failure doesn't cut its back-off short.
  const w2 = worker();
  const loading = w2.tag("SLOWLOAD a");
  await w2.tag("FAST500 b");
  await loading;
  w2.clock += 5_000;
  assert.deepEqual(await w2.tag("Two."), off("Two."));
  assert.equal(asked.length, 4, `asked ${asked.length}`);
});

await test("thorough waits up to 6 s, and its timeout holds back only thorough asks", async () => {
  const w = worker();
  mode = "slow2";
  assert.deepEqual(await w.tag("Two seconds.", true), GOOD, "a slow thorough answer is used");
  assert.deepEqual(await w.tag("Two seconds."), off("Two seconds."), "a normal one is cut at 1.5 s");
  const w2 = worker();
  mode = "hang8";
  const began = Date.now();
  assert.deepEqual(await w2.tag("One.", true), off("One."));
  const took = Date.now() - began;
  assert.ok(took >= 5800 && took < 7000, `took ${took} ms`);
  mode = "ok";
  assert.deepEqual(await w2.tag("Normal."), GOOD, "normal asks still go to the desktop");
  assert.deepEqual(await w2.tag("Again.", true), off("Again."), "thorough waits");
  w2.clock += 30_001;
  assert.deepEqual(await w2.tag("Later.", true), GOOD);
});

await test("the popup's flag survives a worker restart (session storage)", async () => {
  const session = {};
  const a = worker(port, session);
  await a.tag();
  const b = worker(port, session); // a new worker, same browser session and clock
  b.clock = a.clock;
  assert.equal((await b.send({ type: "nitpicky-status" })).desktop, true);
  b.clock += 61_000;
  assert.equal((await b.send({ type: "nitpicky-status" })).desktop, false);
});

// --- The careful check

await test("careful: the desktop's 12B answer comes back rebuilt, fetched by the offscreen page with the extension's request", async () => {
  const w = worker();
  carefulMode = "raw";
  carefulRaw = { suggestions: [{ start: 3, end: 5, replacement: "goes", reason: "r", type: "grammar", evil: 1 }, { start: 0, end: 0, replacement: "Oh, ", reason: "r", type: "clarity" }], partial: true, extra: 1 };
  assert.deepEqual(await w.careful("She go home.", [4]), { suggestions: [{ start: 3, end: 5, replacement: "goes", reason: "r", type: "grammar" }, { start: 0, end: 0, replacement: "Oh, ", reason: "r", type: "clarity" }], partial: true });
  assert.deepEqual(carefulAsked.map(({ text, breaks }) => [text, breaks]), [["She go home.", [4]]]);
  assert.equal(w.urls.at(-1), "http://127.0.0.1:8080/nitpicky/careful");
  assert.ok(w.waits.includes(120_000), "the offscreen page waits 120 s");
});

const CAREFUL_BAD = [
  ["no partial", { suggestions: [] }],
  ["suggestions that aren't a list", { suggestions: {}, partial: false }],
  ["an offset past the text", { suggestions: [{ start: 0, end: 13, replacement: "a", reason: "r", type: "grammar" }], partial: false }],
  ["end before start", { suggestions: [{ start: 4, end: 2, replacement: "a", reason: "r", type: "grammar" }], partial: false }],
  ["no reason", { suggestions: [{ start: 0, end: 1, replacement: "a", type: "grammar" }], partial: false }],
  ["a type the page can't show", { suggestions: [{ start: 0, end: 1, replacement: "a", reason: "r", type: "evil" }], partial: false }],
  ["a replacement that isn't a string", { suggestions: [{ start: 0, end: 1, replacement: 1, reason: "r", type: "grammar" }], partial: false }],
  ["a null suggestion", { suggestions: [null], partial: false }],
];
for (const [name, body] of CAREFUL_BAD) {
  await test(`careful: ${name} is refused, and the careful check backs off 30 s (the quick one doesn't)`, async () => {
    const w = worker();
    carefulMode = "raw"; carefulRaw = body;
    assert.deepEqual(await w.careful(), { error: true });
    carefulMode = "ok";
    w.clock += 29_000;
    assert.deepEqual(await w.careful(), { error: true });
    assert.equal(carefulAsked.length, 1, "backed off");
    assert.deepEqual(await w.tag(), GOOD, "the quick check still asks the desktop");
    w.clock += 1_001;
    assert.deepEqual(await w.careful(), CAREFUL);
  });
}

await test("careful: whether the 12B is there comes from the status (desk().careful), never from an empty careful ask", async () => {
  const w = worker();
  await w.tag();
  assert.equal((await w.desk()).careful, false);
  deskState = STATUS("12b", "12b", true);
  assert.equal((await w.send({ type: "nitpicky-status" })).desk.careful, true, "the popup's ask is fresh");
  assert.equal(probes, 0, "no empty ask to the careful route");
  assert.equal((await w.send({ type: "nitpicky-status" })).careful, undefined, "the old toggle's flag is gone");
});

for (const code of ["503", "404"]) {
  await test(`careful: a ${code} is quiet and backs off 10 s (no 12B there now, a stale status), then asks again`, async () => {
    const w = worker();
    carefulMode = code;
    assert.deepEqual(await w.careful(), { error: true });
    carefulMode = "ok";
    w.clock += 9_000;
    assert.deepEqual(await w.careful(), { error: true });
    assert.equal(carefulAsked.length, 1, "no second request inside the back-off");
    w.clock += 1_001;
    assert.deepEqual(await w.careful(), CAREFUL, "asked again once it ends");
    assert.equal(probes, 0);
  });
}

for (const code of ["409", "400", "413"]) {
  await test(`careful: a ${code} keeps the quick suggestions with no back-off${code === "409" ? ", and says to ask again" : ""}`, async () => {
    const w = worker();
    carefulMode = code;
    assert.deepEqual(await w.careful(), code === "409" ? { error: true, again: true } : { error: true });
    carefulMode = "ok";
    assert.deepEqual(await w.careful(), CAREFUL);
  });
}

for (const [name, m] of [["a 502", "502"], ["a 504 (the 12B took too long)", "504"], ["a 500", "500"]]) {
  await test(`careful: ${name} backs off 30 s`, async () => {
    const w = worker();
    carefulMode = m;
    assert.deepEqual(await w.careful(), { error: true });
    carefulMode = "ok";
    w.clock += 29_000;
    assert.deepEqual(await w.careful(), { error: true });
    w.clock += 1_001;
    assert.deepEqual(await w.careful(), CAREFUL);
  });
}

await test("careful: the desktop absent, or hung past the wait, backs off 30 s", async () => {
  const w = worker(absentPort);
  assert.deepEqual(await w.careful(), { error: true });
  assert.deepEqual(await w.careful(), { error: true });
  assert.equal(w.urls.filter((u) => u.endsWith("/careful")).length, 1, "backed off");
  const w2 = worker();
  carefulMode = "hang";
  const began = Date.now();
  assert.deepEqual(await w2.careful(), { error: true });
  assert.ok(Date.now() - began < 2500, "the (shortened) wait ends it");
  carefulMode = "ok";
  assert.deepEqual(await w2.careful(), { error: true }, "backed off");
});

await test("careful: a newer text aborts the call still out, without a back-off", async () => {
  const w = worker();
  const older = w.careful("SLOW She go home.");
  await new Promise((r) => setTimeout(r, 100));
  assert.deepEqual(await w.careful("She go home."), CAREFUL);
  assert.deepEqual(await older, { error: true, again: true }, "aborted: asked again next time");
  assert.deepEqual(await w.careful("She go home again."), CAREFUL, "no back-off after an abort");
});

await test("careful: a text over 20,000 characters, or odd breaks, never leave the browser", async () => {
  const w = worker();
  assert.deepEqual(await w.careful("a".repeat(20_001)), { error: true });
  assert.deepEqual(await w.careful("Fine.", ["1"]), { error: true });
  assert.equal(carefulAsked.length, 0);
  assert.deepEqual(await w.careful("é".repeat(20_000)), CAREFUL, "20,000 is the limit");
});


// --- The extension finds the desktop (POST /nitpicky/status) and checks with its model.

const T = "She go home.";
const NO_DICTATION = { on: false, model: null };  // the status carries dictation since the dictation plan; off in these stand-ins
await test("desk(): the status rebuilt, with no notice while the desktop runs its saved model", async () => {
  const w = worker();
  assert.deepEqual(await w.desk(), { present: true, model: "standard", running: "standard", careful: false, dictation: NO_DICTATION, models: MODELS, notice: null });
  assert.equal(w.urls[0], "http://127.0.0.1:8080/nitpicky/status");
  deskState = { ...STATUS("12b", "12b", true), extra: 1, models: MODELS.map((m) => ({ ...m, evil: 1 })) };
  assert.deepEqual(await (worker()).desk(), { present: true, model: "12b", running: "12b", careful: true, dictation: NO_DICTATION, models: MODELS, notice: null }, "extra fields don't come through");
});

await test("desk(): after a fallback the desktop is present, with its notice", async () => {
  deskState = STATUS("thorough", "standard");
  assert.deepEqual(await worker().desk(), { present: true, model: "thorough", running: "standard", careful: false, dictation: NO_DICTATION, models: MODELS, notice: "The desktop app is using Standard: Thorough couldn't start." });
});

await test("desk(): the writer's own models come with their names, and never a path", async () => {
  const own = { id: "own", usable: true, why: null };
  deskState = { ...STATUS("own", "own", true), models: [...MODELS, own], own_grammar: "Gemma <b>4</b>", own_rewriter: "x".repeat(201) };
  const d = await worker().desk();
  assert.deepEqual([d.present, d.model, d.running, d.careful, d.notice, d.models.at(-1)], [true, "own", "own", true, null, own]);
  assert.deepEqual([d.ownGrammar, "ownRewriter" in d], ["Gemma <b>4</b>", false], "a name too long to be one is left out");
  deskState = { ...STATUS("own", "standard"), models: [...MODELS, own] };
  assert.equal((await worker().desk()).notice, "The desktop app is using Standard: your own model couldn't start.");
});
await test("desk(): DeBERTa-large, once the desktop has it, is one of its models", async () => {
  const deberta = { id: "deberta-large", usable: true, why: null };
  deskState = { ...STATUS("deberta-large"), models: [...MODELS, deberta] };
  const d = await worker().desk();
  assert.deepEqual([d.present, d.model, d.running, d.notice, d.models.at(-1)], [true, "deberta-large", "deberta-large", null, deberta]);
  deskState = { ...STATUS("deberta-large", "standard"), models: [...MODELS, deberta] };
  assert.equal((await worker().desk()).notice, "The desktop app is using Standard: DeBERTa-large couldn't start.");
});
await test("nitpicky-desk-model to the writer's own model waits for its check too", async () => {
  modelDelay = 3000;
  const r = await worker().send({ type: "nitpicky-desk-model", model: "own" });
  assert.deepEqual([r.ok, r.desk?.model, r.desk?.running, r.desk?.careful], [true, "own", "own", true], JSON.stringify(r));
});

await test("desk(): running null is not present, and says why", async () => {
  deskState = STATUS("standard", null);
  assert.deepEqual(await worker().desk(), { present: false, model: "standard", running: null, careful: false, dictation: NO_DICTATION, models: MODELS, notice: "The desktop app is running but has no grammar model set up." });
});

await test("desk(): no server, a 404 (an older desktop), a 503 while starting, a hang, or a bad reply: { present: false }", async () => {
  assert.deepEqual(await worker(absentPort).desk(), { present: false });
  for (const m of ["404", "starting"]) { statusMode = m; assert.deepEqual(await worker().desk(), { present: false }, m); }
  statusMode = "hang";
  const began = Date.now();
  assert.deepEqual(await worker().desk(), { present: false });
  assert.ok(Date.now() - began < 2000, "the 1.5 s wait");
  statusMode = "raw";
  for (const bad of [null, "x", { ...STATUS(), grammar_model: "huge" }, { ...STATUS(), running: "huge" }, { ...STATUS(), careful: "yes" }, { ...STATUS(), models: "all" },
    { ...STATUS(), models: [{ id: "huge", usable: true, why: null }] }, { ...STATUS(), models: [{ id: "light", usable: 1, why: null }] }, { ...STATUS(), models: [{ id: "light", usable: false, why: 7 }] },
    { ...STATUS(), models: [{ id: "light", usable: false, why: {} }] }]) {
    statusRaw = bad;
    assert.deepEqual(await worker().desk(), { present: false }, JSON.stringify(bad));
  }
});

await test("desk(): a long reason does not hide a working desktop", async () => {
  deskState.models = [{ id: "light", usable: false, why: "x".repeat(1001) }];
  const d = await worker().desk();
  assert.equal(d.present, true);
  assert.equal(d.models[0].why, null);
});

// The rewriter: a server that lists one makes the rewrites, else the one in this browser, else there is none.
const rewrite = (w, extra = {}, sender) => w.send({ type: "nitpicky-rewrite", route: "/tokenize", body: { content: "Hi" }, ...extra }, sender);
await test("a rewrite with no rewriter anywhere says one is missing", async () => {
  assert.deepEqual(await rewrite(worker(absentPort)), { missing: true });
  assert.deepEqual(await rewrite(worker(port)), { missing: true }, "an open desktop app without one is no rewriter");
});
await test("a rewrite runs in this browser when no server has a rewriter, and the ports aren't asked again for a while", async () => {
  const w = worker(absentPort, {}, { rewriters: ["2b"] });
  assert.deepEqual(await rewrite(w), { json: { tokens: ["browser", "2b"] } });
  assert.deepEqual([w.ports[0].name, w.ports[0].model.file, w.ports[0].route, w.ports[0].closed], ["nitpicky-rewriter", "nitpicky-rewriter-2b.Q8_0.gguf", "/tokenize", true]);
  const looks = w.urls.length;
  assert.deepEqual(await rewrite(w, { route: "info" }), { json: { model: "nitpicky-rewriter-2b.Q8_0.gguf" } });
  assert.equal(w.urls.length, looks);
  w.clock += 5 * 60_000 + 1;
  await rewrite(w);
  assert.ok(w.urls.length > looks);
});
await test("the desktop app's rewriter is used while it has one, before this browser's", async () => {
  serverRewriter = true;
  const w = worker(port, {}, { rewriters: ["2b", "4b"] });
  assert.deepEqual(await rewrite(w), { json: { tokens: ["server", "nitpicky-rewriter-2b.Q8_0"] } });
  assert.equal(w.ports.length, 0);
});
await test("the rewriter picked in Settings is used, or the one that is there", async () => {
  const used = async (rewriters, rewriter) => (await rewrite(worker(absentPort, {}, { rewriters, local: { rewriter } }))).json.tokens[1];
  assert.deepEqual([await used(["2b", "4b"], "4b"), await used(["2b", "4b"], "2b"), await used(["2b"], "4b"), await used(["4b"], "2b")], ["4b", "2b", "2b", "4b"]);
  assert.equal((await worker(absentPort, {}, { rewriters: ["4b"] }).send({ type: "nitpicky-status" })).browserRewriter, "4b");
  assert.equal((await worker(absentPort).send({ type: "nitpicky-status" })).browserRewriter, null);
});
await test("a rewriter that can't start says so, and Stop ends the request in this browser", async () => {
  const w = worker(absentPort, {}, { rewriters: ["2b"] });
  assert.deepEqual(await rewrite(w, { body: { broken: true } }), { error: true, cantStart: true });
  const heard = [];
  w.pageHears = (m) => { heard.push([m.id, m.n]); return { go: false }; };
  assert.deepEqual(await rewrite(w, { id: 7, body: { wait: true } }, { tab: { id: 3 }, frameId: 0 }), { error: true, cantStart: false });
  assert.deepEqual([heard, w.ports[1].closed], [[[7, -1]], true]);
});

await test("a hung list of rewriters cannot hold the popup status open", async () => {
  statusMode = "hungModels";
  const w = worker(port, {}, { fastWaits: true });
  const began = Date.now();
  const status = await w.send({ type: "nitpicky-status" });
  assert.ok(Date.now() - began < 1500, "status waited for the hung list");
  assert.equal(status.desk.present, true);
  assert.equal(status.running, false);
});

await test("desk(): a startup probe can recover after two seconds", async () => {
  const w = worker();
  statusMode = "starting";
  assert.deepEqual(await w.desk(), { present: false });
  statusMode = "ok";
  w.clock += 2100;
  assert.equal((await w.desk()).present, true);
});

await test("desk(): asked once per 30 s, kept across a worker restart, and fresh for the popup's nitpicky-status", async () => {
  const session = {};
  const w = worker(port, session);
  const first = await w.desk();
  await Promise.all([w.desk(), w.desk(), w.desk()]);
  w.clock += 29_000;
  await w.desk();
  assert.equal(statusAsks, 1, "cached");
  w.clock += 1_001;
  await w.desk();
  assert.equal(statusAsks, 2, "30 s later, asked again");
  const b = worker(port, session);
  b.clock = w.clock;
  assert.deepEqual(await b.desk(), first, "a restarted worker reads session storage");
  assert.equal(statusAsks, 2);
  deskState = STATUS("light");
  assert.equal((await b.send({ type: "nitpicky-status" })).desk.model, "light", "the popup gets a fresh answer");
  assert.equal(statusAsks, 3);
  assert.equal((await b.desk()).model, "light", "and it is cached");
  assert.equal(statusAsks, 3);
});

await test("an older desktop (404 to the status) still gets the sentences, with no back-off from the status", async () => {
  statusMode = "404";
  const w = worker();
  assert.deepEqual(await w.desk(), { present: false });
  assert.deepEqual(await w.tag(), GOOD);
  const p = page(worker(), { engine: "tagger" });
  await until(() => statusAsks >= 2);
  p.check(T);
  await until(() => asked.length === 2);
  await until(() => p.engine.status() === null);
  assert.ok(p.check(T).some((e) => e.reason === "This is the right word in the wrong form."), "the browser's choice, answered by the desktop");
});

await test("a failed sentence (the desktop quit) forgets the desktop at once: desk() says absent without asking", async () => {
  const w = worker();
  assert.equal((await w.desk()).present, true);
  dead = true;
  assert.deepEqual(await w.tag("One."), off("One."));
  dead = false;
  assert.deepEqual(await w.desk(), { present: false });
  assert.equal(statusAsks, 1, "not asked");
  w.clock += 30_001;
  assert.equal((await w.desk()).present, true, "asked again 30 s on");
});

await test("nitpicky-desk-model: the desktop's answer becomes the status, its refusals come back with their reason", async () => {
  const w = worker();
  await w.desk();
  const r = await w.send({ type: "nitpicky-desk-model", model: "light" });
  assert.deepEqual(r, { ok: true, desk: { present: true, model: "light", running: "light", careful: false, dictation: NO_DICTATION, models: MODELS, notice: null } });
  assert.deepEqual(modelAsked, [{ grammar_model: "light" }]);
  assert.equal(w.urls.at(-1), "http://127.0.0.1:8080/nitpicky/model");
  assert.deepEqual(await w.desk(), r.desk, "cached, without another status ask");
  assert.equal(statusAsks, 1);
  modelAnswer = [409, { error: "The 12B's files aren't on this computer." }];
  assert.deepEqual(await w.send({ type: "nitpicky-desk-model", model: "12b" }), { ok: false, error: "The 12B's files aren't on this computer." });
  assert.equal((await w.desk()).model, "light", "a refusal changes nothing");
  // Only a 409's reason is shown: other bodies can carry serde's words or paths.
  const failed = { ok: false, error: "The desktop app couldn't switch models. Try again in a moment." };
  modelAnswer = [400, "not json"];
  assert.deepEqual(await w.send({ type: "nitpicky-desk-model", model: "thorough" }), failed);
  for (const code of [400, 500, 503]) {
    modelAnswer = [code, { error: "invalid type at C:\\Users\\Someone\\settings.json" }];
    assert.deepEqual(await w.send({ type: "nitpicky-desk-model", model: "thorough" }), failed, String(code));
  }
  modelAnswer = [200, { nope: 1 }];
  assert.deepEqual(await w.send({ type: "nitpicky-desk-model", model: "thorough" }), failed);
  const asks = modelAsked.length;
  assert.deepEqual(await w.send({ type: "nitpicky-desk-model", model: "huge" }), failed);
  assert.equal(modelAsked.length, asks, "an unknown id never leaves the browser");
  assert.deepEqual(await worker(absentPort).send({ type: "nitpicky-desk-model", model: "light" }), { ok: false, error: "The desktop app isn't running." });
});

// POST /nitpicky/model answers once the desktop's checks restart, and a switch to or from the 12B restarts its model server too:
// seconds, not the sentence check's 1.5 s.
// Chrome stops a worker whose fetch hasn't answered in about 30 s, so the worker never waits on the POST alone: while it hasn't
// answered, the status is asked once a second until it shows the choice.
// The status names the pick before the restart is done: until the POST's own wait is over, a status counts only once the pick runs
// (and, for the 12B, once its careful check answers), so no false fallback notice, wrong bars or careful: false.
await test("nitpicky-desk-model waits for a slow switch, and answers with the pick running, not the restart's halfway status", async () => {
  modelDelay = 3000;
  const r = await worker().send({ type: "nitpicky-desk-model", model: "light" });
  assert.deepEqual([r.ok, r.desk?.model, r.desk?.running, r.desk?.notice], [true, "light", "light", null], JSON.stringify(r));
});
await test("nitpicky-desk-model to the 12B waits for its careful check too", async () => {
  modelDelay = 3000;
  const r = await worker().send({ type: "nitpicky-desk-model", model: "12b" });
  assert.deepEqual([r.ok, r.desk?.model, r.desk?.running, r.desk?.careful], [true, "12b", "12b", true], JSON.stringify(r));
});
await test("nitpicky-desk-model: a switch whose answer never comes is done when the status shows the pick running, never 'isn't running'", async () => {
  modelDelay = "hang";
  const w = worker();
  const r = await w.send({ type: "nitpicky-desk-model", model: "12b" });
  assert.deepEqual([r.ok, r.desk?.model, r.desk?.running, r.desk?.careful], [true, "12b", "12b", true], JSON.stringify(r));
  assert.ok(statusAsks >= 3, `${statusAsks} status asks`);
  assert.equal((await w.desk()).running, "12b", "kept");
});
await test("a model still starting after the POST timeout is not an early fallback", async () => {
  modelDelay = 3800;
  const r = await worker(port, {}, { fastWaits: true }).send({ type: "nitpicky-desk-model", model: "thorough" });
  assert.deepEqual([r.ok, r.desk?.running, r.desk?.notice], [true, "thorough", null]);
});
await test("nitpicky-desk-model: after polling ends a real fallback has its notice", async () => {
  modelDelay = "fallback";
  const r = await worker(port, {}, { fastWaits: true }).send({ type: "nitpicky-desk-model", model: "thorough" });
  assert.deepEqual([r.ok, r.desk?.model, r.desk?.running, r.desk?.notice], [true, "thorough", "standard", "The desktop app is using Standard: Thorough couldn't start."], JSON.stringify(r));
});
await test("nitpicky-desk-model: a refusal that comes late still shows its reason", async () => {
  modelDelay = 1800; modelAnswer = [409, { error: "The 12B's files aren't on this computer." }];
  assert.deepEqual(await worker().send({ type: "nitpicky-desk-model", model: "12b" }), { ok: false, error: "The 12B's files aren't on this computer." });
});

await test("engine, no browser model: with the desktop present, a typed error gets the desktop's suggestion", async () => {
  const p = page(worker(port, {}, { noModel: true }));
  await p.loaded();
  p.check(T);
  await until(() => asked.length === 1 && p.engine.status() === null);
  assert.ok(p.check(T).some((e) => e.replacement === "goes" && e.reason === "This is the right word in the wrong form."), JSON.stringify(p.check(T)));
  assert.equal(asked[0].thorough, false);
});

await test("engine: thorough isn't sent while the desktop is present (it checks with its own model)", async () => {
  const p = page(worker(), { engine: "tagger-thorough" });
  await p.loaded();
  p.check(T);
  await until(() => asked.length === 1);
  assert.equal(asked[0].thorough, false);
});

await test("engine: fixes from DeBERTa-large on the desktop are marked as not ours, so they are never shared; Thorough's stay ours", async () => {
  for (const [model, tier] of [["deberta-large", "own"], ["thorough", "thorough"]]) {
    deskState = STATUS(model);
    const p = page(worker());
    await p.loaded();
    p.check(T);
    assert.deepEqual([p.llm.deskTier, p.llm.shownTier], ["thorough", tier], model);
    await until(() => p.engine.status() === null); // its request is answered before the next test counts its own
  }
});

await test("engine, no browser model: the desktop's running null means no model, nothing sent", async () => {
  deskState = STATUS("standard", null);
  const p = page(worker(port, {}, { noModel: true }));
  await p.loaded();
  assert.deepEqual(p.check(T), []);
  await wait(100);
  assert.equal(asked.length, 0);
  assert.equal(p.engine.status(), "nomodel");
});

await test("engine: the desktop quits mid-check with no browser model: no Checking… left, and it says there is no model", async () => {
  const p = page(worker(port, {}, { noModel: true }));
  await p.loaded();
  dead = true;
  const heard = p.updates;
  p.check(T);
  await until(() => p.engine.status() !== "checking");
  assert.equal(p.engine.status(), "nomodel", "no Checking… and no Model offline");
  assert.ok(p.updates > heard, "the interface hears of it");
  assert.deepEqual(p.check(T), []);
  dead = false;
  await wait(100);
  assert.equal(asked.length, 0, "the next check asks nothing");
});

await test("engine: the 12B's careful check runs when the desktop's model is the 12B, with no toggle stored", async () => {
  deskState = STATUS("12b", "12b", true);
  const p = page(worker(port, {}, { noModel: true }));
  p.llm.carefulPause = 40;
  await p.loaded();
  p.check(T);
  await until(() => carefulAsked.length === 1);
  await until(() => JSON.stringify(p.check(T)) === JSON.stringify(CAREFUL.suggestions));
  // careful true but another model chosen: no careful call
  carefulAsked.length = 0;
  deskState = STATUS("standard", "standard", true);
  const q = page(worker(port, {}, { noModel: true }));
  q.llm.carefulPause = 40;
  await q.loaded();
  q.check("They go home.");
  await wait(300);
  assert.equal(carefulAsked.length, 0);
});

await test("engine: 20 sentences in 10 s make at most 1 status ask, and one more 30 s on", async () => {
  const w = worker();
  const p = page(w, { engine: "tagger" });
  let text = "";
  for (let i = 0; i < 20; i++) {
    text += `She go home ${i}. `;
    p.check(text);
    w.clock += 500;
    await wait(15);
  }
  assert.ok(statusAsks <= 1, `${statusAsks} status asks`);
  w.clock += 30_000;
  p.check(text + "Done.");
  await until(() => statusAsks === 2);
  await wait(100);
  assert.equal(statusAsks, 2);
});


// --- A loading or slow desktop is not a missing one; a model switch refreshes open pages.

await test("worker, no browser model: a loading or busy desktop answers { error, again }, during its 2 s back-off too; a 400 { error, skip }; gone, a plain error", async () => {
  for (const m of ["loading", "busy"]) {
    const w = worker(port, {}, { noModel: true });
    await w.desk();
    mode = m;
    assert.deepEqual(await w.tag("One."), { error: true, again: true }, m);
    assert.deepEqual(await w.tag("Two."), { error: true, again: true }, `${m}, backed off`);
    assert.equal((await w.desk()).present, true, `${m}: still present`);
  }
  mode = "400";
  assert.deepEqual(await worker(port, {}, { noModel: true }).tag("Bad."), { error: true, skip: true });
  assert.deepEqual(await worker(absentPort, {}, { noModel: true }).tag("One."), { error: true });
});

await test("engine: the desktop answers loading once: Checking… meanwhile, then the desktop's answer within 3 s", async () => {
  const w = worker(port, {}, { noModel: true });
  const p = page(w);
  await p.loaded();
  mode = "loadingOnce";
  p.check(T);
  // The server seeing the request doesn't mean the worker has read the 503 and set the back-off yet.
  await until(() => asked.length === 1 && w.offscreen === 1);
  w.clock += 2_100; // the worker's 2 s back-off passes
  const began = Date.now();
  for (;;) {
    const now = p.check(T);
    if (now.some((e) => e.reason === "This is the right word in the wrong form.")) break;
    assert.equal(p.engine.status(), "checking");
    assert.ok(Date.now() - began < 3000, "answered within 3 s");
    await wait(50);
  }
  assert.equal(asked.length, 2);
  assert.equal(statusAsks, 1, "the desktop wasn't counted gone");
});

await test("engine: a busy desktop is retried too, and a 400 sentence is skipped as partly checked, the desktop kept", async () => {
  const w = worker(port, {}, { noModel: true });
  const p = page(w);
  await p.loaded();
  mode = "busyOnce";
  p.check(T);
  await until(() => asked.length === 1);
  w.clock += 2_100;
  await until(() => p.check(T).some((e) => e.reason === "This is the right word in the wrong form."));
  mode = "400";
  p.check("Odd one.");
  await until(() => asked.length === 3 && p.engine.status() !== "checking");
  assert.deepEqual(p.check("Odd one."), [], "the page re-checks on the update: nothing to show");
  await until(() => p.engine.status() !== "checking");  // the text stage (answered by the mock above) is a promise too
  assert.equal(p.engine.status(), "partial", "Couldn't check all, not Model offline");
  mode = "ok";
  p.check("Odd one. She go out.");
  await until(() => asked.length === 4, 1000);
  assert.equal(asked.at(-1).sentence, "She go out.", "the desktop still gets sentences");
});

await test("desk(): a 200 status that isn't JSON is { present: false }, kept, and nitpicky-status still answers in full", async () => {
  statusMode = "raw"; statusRaw = "not json {";
  const w = worker();
  assert.deepEqual(await w.desk(), { present: false });
  await w.desk();
  assert.equal(statusAsks, 1, "kept: not asked again");
  const st = await w.send({ type: "nitpicky-status" });
  assert.deepEqual(st.desk, { present: false });
  assert.ok(!("humanizer" in st) && "desktop" in st, JSON.stringify(st));
});

await test("engine: the desktop's model changing resets what was checked, so open pages ask again", async () => {
  const w = worker(port, {}, { noModel: true });
  const p = page(w);
  await p.loaded();
  p.check(T);
  await until(() => asked.length === 1 && p.engine.status() === null);
  for (const [model, running] of [["light", "light"], ["thorough", "standard"]]) {
    deskState = STATUS(model, running);
    w.clock += 30_001;
    const n = asked.length, asks = statusAsks;
    p.check(T);
    await until(() => statusAsks > asks);
    await wait(50);
    p.check(T);
    await until(() => asked.length === n + 1, 1000);
  }
  w.clock += 30_001;
  const n = asked.length;
  p.check(T);
  await wait(200);
  p.check(T);
  await wait(100);
  assert.equal(asked.length, n, "the same model: nothing asked again");
});

await test("the desktop running Thorough: a 2.5 s sentence is waited for, and the desktop stays present", async () => {
  deskState = STATUS("thorough");
  const w = worker(port, {}, { noModel: true });
  await w.desk();
  mode = "slow25";
  assert.deepEqual(await w.tag(T), GOOD);
  assert.equal((await w.desk()).present, true);
});

await test("a sentence past its wait while the status still answers: tried again, not counted gone", async () => {
  const w = worker(port, {}, { noModel: true });
  await w.desk();
  w.clock += 10_000; // the status was asked 10 s ago (once per 10 s after a timeout)
  mode = "slow25";
  assert.deepEqual(await w.tag(T), { error: true, again: true });
  await until(() => statusAsks === 2); // the worker looked again
  await wait(50);
  assert.equal((await w.desk()).present, true);
  mode = "ok";
  w.clock += 2_100;
  assert.deepEqual(await w.tag(T), GOOD, "asked again 2 s on");
  // A hang whose status doesn't answer either: gone.
  const w2 = worker(port, {}, { noModel: true });
  await w2.desk();
  w2.clock += 10_000;
  mode = "hang"; statusMode = "hang";
  await w2.tag(T);
  await until(() => statusAsks === 4, 4000);
  await wait(1700);
  assert.deepEqual(await w2.desk(), { present: false });
  mode = "ok"; statusMode = "ok";
  w2.clock += 2_100;
  assert.deepEqual(await w2.tag(T), { error: true }, "backed off 30 s");
});


// --- A desktop stuck loading or timing out is given up on after about 30 s.

await test("engine: a desktop that answers loading forever is given up on after about 30 s: no Checking… left", async () => {
  const w = worker(port, {}, { noModel: true });
  const p = page(w);
  p.llm.againPause = 20;
  await p.loaded();
  mode = "loading";
  p.check(T);
  await until(() => asked.length === 1);
  const began = w.clock;
  while (p.engine.status() === "checking" && w.clock - began < 40_000) { w.clock += 2_100; await wait(30); }
  const took = w.clock - began;
  assert.ok(took >= 29_000 && took <= 34_000, `gave up after ${took} ms`);
  assert.equal(p.engine.status(), "nomodel", "no Checking… and no Model offline");
  assert.deepEqual(p.check(T), [], "nothing is checked");
  assert.deepEqual(await w.desk(), { present: false }, "counted absent");
  const n = asked.length;
  w.clock += 29_000;
  assert.deepEqual(await w.tag(T), { error: true }, "the 30 s back-off");
  assert.equal(asked.length, n);
  w.clock += 2100;
  assert.deepEqual(await w.tag(T), { error: true }, "a still-loading retry does not start another 30 s of Checking");
  mode = "ok";
  w.clock += 30_001;
  assert.deepEqual(await w.tag(T), GOOD, "a real answer recovers");
});

await test("a desktop that times out on every sentence: at most 4 status asks in 30 s, then given up on", async () => {
  const w = worker(port, {}, { noModel: true, fastWaits: true });
  await w.desk();
  mode = "hang";
  const began = w.clock;
  let r;
  while (w.clock - began < 40_000) {
    r = await w.tag(T);
    if (!r.again) break;
    await wait(20);  // a status ask meanwhile answers
    w.clock += 2_100;
  }
  const took = w.clock - began;
  assert.deepEqual(r, { error: true }, "given up on");
  assert.ok(took >= 29_000 && took <= 34_000, `after ${took} ms`);
  assert.ok(statusAsks >= 2 && statusAsks <= 4, `${statusAsks} status asks`);
  assert.deepEqual(await w.desk(), { present: false });
});

await test("an answer ends a run of agains: the 30 s starts over", async () => {
  const w = worker(port, {}, { noModel: true });
  await w.desk();
  mode = "loading";
  assert.deepEqual(await w.tag(T), { error: true, again: true });
  w.clock += 25_000;
  mode = "ok";
  assert.deepEqual(await w.tag(T), GOOD);
  mode = "loading";
  assert.deepEqual(await w.tag(T), { error: true, again: true });
  w.clock += 25_000;
  assert.deepEqual(await w.tag(T), { error: true, again: true }, "25 s into a new run");
});

await test("a run of agains that ends with no answer (the tab closed mid-load) doesn't count against the next one a minute on", async () => {
  const w = worker(port, {}, { noModel: true });
  await w.desk();
  mode = "loading";
  assert.deepEqual(await w.tag(T), { error: true, again: true });
  w.clock += 2_100;
  assert.deepEqual(await w.tag(T), { error: true, again: true });
  w.clock += 60_000;  // nothing asked meanwhile: that run ended without an answer
  const n = asked.length;
  assert.deepEqual(await w.tag(T), { error: true, again: true }, "a new run, not given up on");
  assert.equal(asked.length, n + 1, "the sentence was asked");
  assert.equal((await w.desk()).present, true, "still present");
});

// The text stage for the desktop's answers (POST /nitpicky/stage), asked by the worker first, then the offscreen page.
const STAGED = (p) => p.check(T).find((e) => e.replacement === "The");  // the stage's own edit (the mock desktop's), on "She" in T
await test("text stage: the desktop's answers get the stage from the desktop's route, with no browser folder", async () => {
  const w = worker(port, {}, { noModel: true });
  const p = page(w, { engine: "none" }, { realStage: true });
  await p.loaded();
  p.check(T);
  await until(() => asked.length === 1 && p.engine.status() === null);
  p.check(T);  // the sentences are in: the stage starts
  await until(() => STAGED(p));
  assert.deepEqual(stageAsked, [{ text: T, merged: "She goes home. And", tier: "std" }]);
  assert.deepEqual([STAGED(p).start, STAGED(p).end], [0, 3]);
  assert.equal(w.offscreenStages.length, 0, "the offscreen page isn't asked");
  assert.ok(p.check(T).some((e) => e.replacement === "goes"), "the sentence suggestion stands");
  // Thorough: its tier
  deskState = STATUS("thorough", "thorough");
  const q = page(worker(port, {}, { noModel: true }), { engine: "none" }, { realStage: true });
  await q.loaded();
  q.check(T);
  await until(() => q.engine.status() === null && asked.length === 2);
  q.check(T);
  await until(() => stageAsked.length === 2);
  assert.equal(stageAsked[1].tier, "thorough");
});

await test("text stage: the 12B's careful answers get the stage too, as tier 12b", async () => {
  deskState = STATUS("12b", "12b", true);
  const p = page(worker(port, {}, { noModel: true }), { engine: "none" }, { realStage: true });
  p.llm.carefulPause = 40;
  await p.loaded();
  p.check(T);
  await until(() => carefulAsked.length === 1);
  await until(() => { p.check(T); return stageAsked.some((a) => a.tier === "12b"); });
  // the mock's careful suggestion (3..5 -> "goes") makes "Shegoeso home."; the stage's edit on "She" touches it, so they are one suggestion
  await until(() => p.check(T).some((e) => e.replacement === "Thegoeso" && e.start === 0 && e.end === 6));
  assert.deepEqual(stageAsked.find((a) => a.tier === "12b"), { text: T, merged: "Shegoeso home.", tier: "12b" });
});

for (const [name, m] of [["a 500", "500"], ["a reply of the wrong shape", "bad"], ["a 501 (no models for the stage)", "501"]]) {
  await test(`text stage: ${name} from the desktop falls back to the offscreen stage`, async () => {
    stageMode = m;
    const w = worker();
    const p = page(w, { engine: "none" }, { realStage: true });
    await p.loaded();
    p.check(T);
    await until(() => asked.length === 1 && p.engine.status() === null);
    p.check(T);
    await until(() => STAGED(p));
    assert.equal(stageAsked.length, 1);
    assert.equal(w.offscreenStages.length, 1, "the browser's own stage answered");
    assert.deepEqual(w.offscreenStages[0].merged, "She goes home. And");
  });
}

await test("text stage: a failing route and no browser folder keep the sentence suggestions, warn once, and are remembered for a minute", async () => {
  stageMode = "500";
  const warnings = [];
  const w = worker(port, {}, { noModel: true });
  const p = page(w, { engine: "none" }, { realStage: true, log: { ...console, warn: (...a) => warnings.push(a.join(" ")) } });
  await p.loaded();
  p.check(T);
  await until(() => asked.length === 1 && p.engine.status() === null);
  p.check(T);
  await until(() => warnings.length === 1);
  assert.notEqual(p.engine.status(), "checking", "not checking once the stage has failed");
  assert.ok(p.check(T).some((e) => e.replacement === "goes") && !STAGED(p), "the sentence suggestions stand");
  // the failure is remembered for a minute (no loop, and the pill is done): the same text isn't asked again, not even the browser's stage
  const asks = w.offscreenStages.length;
  p.check(T);
  await wait(100);
  assert.equal(w.offscreenStages.length, asks, "not asked again within the minute");
  assert.equal(stageAsked.length, 1, "the route isn't asked within 60 s of a failure");
  assert.equal(warnings.length, 1, "said once");
  stageMode = "ok";  // the desktop's route recovers: asked again after the minute
  w.clock += 61_000;
  await until(() => STAGED(p));
  assert.equal(stageAsked.length, 2);
  assert.equal(warnings.length, 1);
});

await test("text stage: a hung route is given up on at 4 s, not asked again for 60 s, and sets no back-off for the sentences", async () => {
  stageMode = "hang";
  const w = worker(port, {}, { noModel: true, fastWaits: true });  // the 4 s wait is 0.4 s here; the mock hangs for 3 s
  const ask = (merged = "She goes home. And") => w.send({ type: "nitpicky-text-stage", original: T, merged, tier: "std" });
  const began = Date.now();
  assert.equal((await ask()).error, true);
  assert.ok(Date.now() - began < 1500, "the short wait ended it");
  const second = Date.now();
  assert.equal((await ask("She goes home.")).error, true);
  assert.ok(Date.now() - second < 300, "a second text within the minute doesn't wait on the route");
  assert.equal(stageAsked.length, 1, "and doesn't ask it");
  assert.deepEqual(await w.tag(), GOOD, "the desktop still answers sentences");
  stageMode = "ok";
  w.clock += 60_001;
  assert.deepEqual(await ask(), { merged: "The goes home. And", more: false }, "asked again after the minute");
  assert.equal(stageAsked.length, 2);
});

// Only a timeout, a network error, a bad reply or a 5xx other than loading sets the route's 60 s back-off.
for (const [name, mode] of [["a 413", "413"], ["a 400", "400"], ["a loading 503", "loading"]]) {
  await test(`text stage: ${name} sets no back-off: the next text asks the route again`, async () => {
    stageMode = mode;
    const w = worker(port, {}, { noModel: true });
    const ask = (merged) => w.send({ type: "nitpicky-text-stage", original: T, merged, tier: "std" });
    assert.equal((await ask("She goes home. And")).error, true, "this text falls back to the offscreen page (no folder here)");
    assert.equal(stageAsked.length, 1);
    stageMode = "ok";
    assert.deepEqual(await ask("She goes home."), { merged: "The goes home.", more: false }, "asked again at once");
    assert.equal(stageAsked.length, 2);
    assert.equal((await w.tag()).content, GOOD.content, "and the sentences' own asks were never held back");
  });
}

await test("text stage: a 503 that isn't loading sets the 60 s back-off", async () => {
  stageMode = "503";
  const w = worker(port, {}, { noModel: true });
  const ask = (merged) => w.send({ type: "nitpicky-text-stage", original: T, merged, tier: "std" });
  await ask("She goes home. And");
  stageMode = "ok";
  assert.equal((await ask("She goes home.")).error, true);
  assert.equal(stageAsked.length, 1, "not asked again within the minute");
});

await test("text stage: a tier the desktop doesn't know, or a text over 100,000 characters, never goes to it", async () => {
  const w = worker(port, {}, { noModel: true });
  for (const m of [{ original: T, merged: T, tier: "light" }, { original: T, merged: T }, { original: "a".repeat(100_001), merged: "a", tier: "std" }]) {
    assert.deepEqual(await w.send({ type: "nitpicky-text-stage", ...m }), { error: true });
  }
  assert.equal(stageAsked.length, 0);
  assert.deepEqual(await w.send({ type: "nitpicky-text-stage", original: T, merged: "She goes home. And", tier: "std" }), { merged: "The goes home. And", more: false });
  assert.equal(stageAsked.length, 1);
});


// The writer's overrides ride in every desktop request (as `rules`), and the cache keys keep answers made under
// other rules apart, so a reset to the defaults never gets an overridden answer.
await test("rules: a sentence ask, a text-stage ask and a careful ask carry the overrides; with none, the bodies are as before", async () => {
  const w = worker();
  const R = { cap1: false, "ai-words": false };
  asked.length = 0; stageAsked.length = 0; carefulAsked.length = 0;
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [], rules: R, afterStop: true });
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [] });
  assert.deepEqual(asked[0].rules, R);
  assert.equal(asked[0].after_stop, true, "capitals' flag goes in the desktop's own field name");
  assert.ok(!("rules" in asked[1]) && !("after_stop" in asked[1]), JSON.stringify(asked[1]));
  await w.send({ type: "nitpicky-text-stage", original: T, merged: "She goes home. And", tier: "std", rules: R });
  await w.send({ type: "nitpicky-text-stage", original: T, merged: "She goes home. And", tier: "std" });
  assert.deepEqual(stageAsked[0].rules, R);
  assert.ok(!("rules" in stageAsked[1]), JSON.stringify(stageAsked[1]));
  await w.send({ type: "nitpicky-careful", text: "She go home.", breaks: [], rules: R });
  await w.send({ type: "nitpicky-careful", text: "She go home.", breaks: [] });
  assert.deepEqual(carefulAsked[0].rules, R);
  assert.ok(!("rules" in carefulAsked[1]), JSON.stringify(carefulAsked[1]));
  // anything that isn't a map of booleans is dropped before it leaves
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [], rules: { cap1: "no", x: 1, "ai-words": false } });
  assert.deepEqual(asked[2].rules, { "ai-words": false });
});

await test("rules: the engine sends the stored overrides, keeps answers made under other rules apart, and a reset asks for the defaults again", async () => {
  mode = "byrules";
  asked.length = 0;
  const p = page(worker(), { engine: "tagger" });
  await p.loaded();
  const off = { cap1: false }, run = (rules) => JSON.parse(JSON.stringify(p.engine.check(T, undefined, { rules })));
  run(off);
  await until(() => asked.length === 1 && p.engine.status() === null);
  assert.deepEqual(asked[0].rules, off, JSON.stringify(asked[0]));
  assert.deepEqual(run(off).filter((e) => e.replacement === "goes"), [], "under these rules the desktop changed nothing");
  run(undefined);  // the reset: no overrides at all
  await until(() => asked.length === 2 && p.engine.status() === null);
  assert.ok(!("rules" in asked[1]), "the defaults ask for the defaults, not for the earlier answer");
  assert.ok(run(undefined).some((e) => e.replacement === "goes"), "and show the default answer");
  run({ "oxford-comma": false, "removed-long-ago": true });  // equal to the defaults: the same key as no overrides
  assert.equal(asked.length, 2, "an override that equals the default is no override, and an unknown id changes nothing");
  assert.equal(await p.engine.grammarErrors(T, { rules: { "ai-words": false } }), 0, "the rewrite card's count asks under the overrides too");
  assert.deepEqual(asked.at(-1).rules, { "ai-words": false });
  mode = "ok";
});

// The dictionary, the dismissal keys and the dialect ride in the desktop requests like the rules, and a change of memory never gets an
// answer made under another one.
await test("memory: a sentence ask, a text-stage ask and a careful ask carry the dictionary, the keys and the dialect; with none, the bodies are as before", async () => {
  const w = worker();
  const K = "a".repeat(40), M = { dictionary: ["kubernetes", "foo"], ignored: [K], dialect: "uk" };
  asked.length = 0; stageAsked.length = 0; carefulAsked.length = 0;
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [], memory: M });
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [] });
  for (const field of ["dictionary", "ignored", "dialect"]) assert.deepEqual(asked[0][field], M[field], field);
  for (const field of ["dictionary", "ignored", "dialect"]) assert.ok(!(field in asked[1]), `${field} is left out when there is none`);
  await w.send({ type: "nitpicky-text-stage", original: T, merged: "She goes home. And", tier: "std", memory: { dictionary: ["foo"] } });
  await w.send({ type: "nitpicky-text-stage", original: T, merged: "She goes home. And", tier: "std" });
  assert.deepEqual(stageAsked[0].dictionary, ["foo"]);
  assert.ok(!("dictionary" in stageAsked[1]) && !("dialect" in stageAsked[1]), JSON.stringify(stageAsked[1]));
  await w.send({ type: "nitpicky-careful", text: "She go home.", breaks: [], memory: M });
  await w.send({ type: "nitpicky-careful", text: "She go home.", breaks: [] });
  for (const field of ["dictionary", "ignored", "dialect"]) assert.deepEqual(carefulAsked[0][field], M[field], `careful ${field}`);
  assert.ok(!("ignored" in carefulAsked[1]), JSON.stringify(carefulAsked[1]));
  // junk is dropped before it leaves: only strings, a known non-US dialect
  await w.send({ type: "nitpicky-tag", sentence: "She go home.", doc: [], memory: { dictionary: ["a", 3, null], ignored: "x", dialect: "klingon" } });
  assert.deepEqual([asked[2].dictionary, "ignored" in asked[2], "dialect" in asked[2]], [["a"], false, false]);
});

await test("memory: the engine sends the stored dictionary, keeps answers made under another one apart, and dismissing asks nothing", async () => {
  mode = "bymemory";
  asked.length = 0;
  const p = page(worker(), { engine: "tagger" });
  await p.loaded();
  const dict = { dictionary: ["go"] }, run = (memory) => JSON.parse(JSON.stringify(p.engine.check(T, undefined, { memory })));
  run(dict);
  await until(() => asked.length === 1 && p.engine.status() === null);
  assert.deepEqual(asked[0].dictionary, ["go"], JSON.stringify(asked[0]));
  assert.deepEqual(run(dict).filter((e) => e.replacement === "goes"), [], "with the word in the dictionary the desktop changed nothing");
  run(undefined);  // the dictionary emptied: back to asking for the plain answer, not the earlier one
  await until(() => asked.length === 2 && p.engine.status() === null);
  assert.ok(!("dictionary" in asked[1]));
  const shown = run(undefined), fix = shown.find((e) => e.replacement === "goes");
  assert.ok(fix, "and shows the plain answer");
  const key = globalThis.NitpickyMemory.ignoreKey(T, fix.start, fix.end, fix.replacement);
  assert.deepEqual(run({ ignored: [key] }).filter((e) => e.replacement === "goes"), [], "a dismissed suggestion is hidden");
  assert.equal(asked.length, 2, "dismissing asks the desktop nothing: the key is applied to the answer already held");
  assert.ok(run({ ignored: [], dictionary: [], dialect: "us" }).some((e) => e.replacement === "goes"), "and an empty memory has it back");
  assert.equal(asked.length, 2);
  mode = "ok";
});

// The speed estimate's machine (lib/speed.ts reads it): the desktop's own details and test when its status has them, else the browser's.
const MACHINE = { cpu: "Intel(R) Core(TM) i5-8250U", cores: 4, threads: 8, baseMhz: 1600, ramGb: 7.9, memType: "DDR4", memMhz: 2400 };
const TEST = { single: 40, multi: 100, memGbps: 20 };
await test("machine: the desktop's own details and speed test are used, as from the desktop, and the browser runs no test", async () => {
  deskState = { ...STATUS(), machine: { machine: MACHINE, bench: TEST } };
  const w = worker();
  assert.deepEqual(await w.machine(), { source: "desktop", machine: MACHINE, bench: TEST });
  assert.equal(w.speedRuns, 0);
});
await test("machine: a desktop that has not run its test yet (no bench) still gives its details", async () => {
  deskState = { ...STATUS(), machine: { machine: MACHINE, bench: null } };
  const w = worker();
  assert.deepEqual(await w.machine(), { source: "desktop", machine: MACHINE, bench: null });
});
for (const [name, machine] of [["numbers that are not numbers", { machine: { ...MACHINE, threads: "8" }, bench: TEST }], ["a negative score", { machine: MACHINE, bench: { ...TEST, multi: -1 } }],
  ["no machine inside", { bench: TEST }], ["a machine that is not an object", "fast"], ["an unknown memory type with a long name", { machine: { ...MACHINE, memType: "x".repeat(500) }, bench: TEST }]]) {
  await test(`machine: a desktop status with ${name} is not used: the browser's own details and test`, async () => {
    deskState = { ...STATUS(), machine };
    const w = worker();
    const got = await w.machine();
    assert.equal(got.source, "browser");
    assert.deepEqual(got.bench, BENCH);
  });
}
await test("machine: without the desktop, the browser's details, one test in the offscreen page, kept until the machine or version changes or it is asked again", async () => {
  statusMode = "404";
  const local = {};
  const w = worker(port, {}, { local });
  const first = await w.machine();
  assert.deepEqual(first, { source: "browser", machine: { cpu: "Test CPU @ 3 GHz", cores: null, threads: 8, baseMhz: null, ramGb: 16, memType: null, memMhz: null }, bench: BENCH });
  assert.equal(w.speedRuns, 1);
  assert.deepEqual(Object.keys(local.speedTest).sort(), ["bench", "machine", "version"], "kept in the extension's local storage");
  assert.deepEqual(await w.machine(), first);
  assert.equal(w.speedRuns, 1, "not run again");
  const restarted = worker(port, {}, { local });
  assert.deepEqual(await restarted.machine(), first);
  assert.equal(restarted.speedRuns, 0, "a restarted worker reads the kept test");
  await w.machine(true);
  assert.equal(w.speedRuns, 2, "Test again runs it");
  local.speedTest.machine.threads = 4;
  await w.machine();
  assert.equal(w.speedRuns, 3, "a changed machine runs it again");
  local.speedTest.version = "0.1.0";
  await w.machine();
  assert.equal(w.speedRuns, 4, "a new extension version runs it again");
});
await test("machine: without chrome.system.cpu (Firefox) the thread count stands in and the name is unknown", async () => {
  statusMode = "404";
  const w = worker(port, {}, { cpu: false });
  const got = await w.machine();
  assert.deepEqual(got.machine, { cpu: null, cores: null, threads: 6, baseMhz: null, ramGb: 16, memType: null, memMhz: null });
  assert.equal(got.source, "browser");
});
await test("machine: a failed test gives no scores and is not kept", async () => {
  statusMode = "404";
  const local = {};
  const w = worker(port, {}, { speed: null, local });
  const got = await w.machine();
  assert.equal(got.bench, null);
  assert.equal(local.speedTest, undefined);
  assert.equal(got.machine.threads, 8);
});

// Real timings for the speed estimate: each answered sentence's seconds (never the text), the last 20 per model, in local storage.
const seen = (local) => JSON.stringify(local.timings ?? {});
const settled = () => new Promise((resolve) => setTimeout(resolve, 60));  // the worker writes after it has answered
await test("timings: a sentence the desktop answered adds its seconds under the model the desktop runs", async () => {
  const local = {};
  const w = worker(port, {}, { local, step: 250 });
  await w.desk();  // the status is known: standard
  await w.tag("She go home."); await settled();
  assert.deepEqual(Object.keys(local.timings), ["standard"], seen(local));
  assert.equal(local.timings.standard.length, 1);
  assert.ok(local.timings.standard[0] > 0 && local.timings.standard[0] < 5, seen(local));
  assert.doesNotMatch(JSON.stringify(local), /home/, "no text is kept");
});
await test("timings: with the 12B running, the sentence route's seconds are Standard's quick check, never the 12B's", async () => {
  deskState = STATUS("12b");
  const local = {};
  const w = worker(port, {}, { local, step: 250 });
  await w.desk();
  await w.tag("She go home."); await settled();
  assert.deepEqual(Object.keys(local.timings), ["standard"], seen(local));
});
await test("timings: with the desktop's grammar models on a graphics card, the seconds are kept under their own key, apart from the processor's", async () => {
  deskState = { ...STATUS(), machine: { machine: MACHINE, bench: TEST, gpuGrammar: true } };
  const local = {};
  const w = worker(port, {}, { local, step: 250 });
  await w.desk();
  await w.tag("She go home."); await settled();
  assert.deepEqual(Object.keys(local.timings), ["standard@gpu"], seen(local));
  deskState = { ...STATUS(), machine: { machine: MACHINE, bench: TEST } };
  const later = worker(port, {}, { local, step: 250 }); // the card is off now: a new status
  await later.desk(); await later.tag("She go home again."); await settled();
  assert.deepEqual(Object.keys(local.timings).sort(), ["standard", "standard@gpu"], seen(local));
});
await test("timings: a sentence this browser's own model answered goes under that model (Light, Standard or Thorough)", async () => {
  dead = true;  // no desktop
  const local = { engine: "tagger", grammarVariant: "light" };
  const w = worker(port, {}, { local, step: 250 });
  await w.tag("She go home."); await settled();
  assert.deepEqual(Object.keys(local.timings), ["light"], seen(local));
  local.engine = "tagger-thorough";
  await w.tag("She go home too."); await settled();
  assert.deepEqual(Object.keys(local.timings).sort(), ["light", "thorough"], seen(local));
  local.engine = "tagger"; local.grammarVariant = "standard";
  await w.tag("She go home again."); await settled();
  assert.deepEqual(Object.keys(local.timings).sort(), ["light", "standard", "thorough"], seen(local));
});
await test("timings: a failed check records nothing, and only the newest 20 stay", async () => {
  dead = true;
  const local = {};
  const w = worker(port, {}, { local, step: 250 });
  await w.tag("Break it."); await settled();
  assert.equal(local.timings, undefined);
  for (let i = 0; i < 25; i++) await w.tag(`She go home ${i}.`); await settled();
  assert.equal(local.timings.standard.length, 20);
});
await test("timings: a desktop whose model isn't known yet adds nothing (never a guess)", async () => {
  const local = {};
  const w = worker(port, {}, { local, step: 250 });
  await w.tag("She go home."); await settled();
  assert.equal(local.timings, undefined, seen(local));
});

desktop.closeAllConnections();
await new Promise((r) => desktop.close(r));
console.log(results.join("\n"));
process.exit(results.some((r) => r.startsWith("FAIL")) ? 1 : 0);
