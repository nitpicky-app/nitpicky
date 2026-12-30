// The only places text can go, all allowed by the manifest: the grammar model in this browser, the desktop app's copy of it on this
// computer (127.0.0.1, only while that app runs), the Rewriter in this browser, in that app or
// on a local llama-server, Crossref when the writer has turned on source lookups and clicks Find sources, and a dictionary, one word at a time,
// if word lookup is turned on, and Nitpicky's own feedback server when the writer has turned on "Share suggestions" (feedback.js). The read-aloud voice runs here on this computer too.
importScripts("writing-tools.js", "model-catalog.js", "memory.js", "feedback.js", "speed-test.js", "dictation-route.js");
let wordList; // word-list.json and word-labels.json, read once while this worker lives

// The desktop app's port: 8080 (llama-server's default, so the writer's own is found there too), or the first free of the others when another program
// holds it (state.rs PORTS). Its status is asked on all of them at once (findDesk), and SERVER is the one it answered on.
const PORTS = [8080, 18080, 28080], at = (port) => `http://127.0.0.1:${port}`;
let SERVER = at(PORTS[0]);

async function serverModels(signal) {
  const response = await fetch(`${SERVER}/models`, { signal });
  if (!response.ok) throw new Error(String(response.status));
  return (await response.json()).data.filter((m) => m.source !== "cache");
}

// pick reads one streamed chunk and returns its text (/completion, the Rewriter, puts it in content).
async function readStream(response, pick) {
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let text = "", pending = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return text;
    const lines = (pending + value).split("\n");
    pending = lines.pop();
    for (const line of lines) {
      if (!line.startsWith("data: ") || line.includes("[DONE]")) continue;
      text += pick(JSON.parse(line.slice(6)));
    }
  }
}

// A streamed /completion as one answer: the text and, when the request asked for them (return_tokens), the tokens, in order.
// `wrote` hears how many characters came, at most every 300 ms.
async function readCompletion(response, wrote = () => {}) {
  let content = "", told = 0, at = 0;
  const tokens = [];
  await readStream(response, (chunk) => {
    content += chunk.content || "";
    tokens.push(...(chunk.tokens || []));
    if (content.length > told && Date.now() - at >= 300) { wrote(content.length - told); told = content.length; at = Date.now(); }
    return "";
  });
  return { content, tokens };
}

// AUDIO_PLAYBACK alone closes the page after 30 silent seconds, and the models take longer than that to download or stay loaded. USER_MEDIA: dictation's microphone.
let opening = null;
async function offscreenPage() {
  if (await chrome.offscreen.hasDocument()) return;
  opening ??= chrome.offscreen.createDocument({ url: "offscreen.html", reasons: ["AUDIO_PLAYBACK", "WORKERS", "USER_MEDIA"], justification: "Plays pronunciations, runs the grammar model, the rewriter and the read-aloud voice, and records the microphone while dictation is on." }).finally(() => { opening = null; });
  await opening;
}

// The rewriter in this browser (rewriter-engine.js): the one picked in Settings, else the one that was added; null when there is none.
async function browserRewriter() {
  const { REWRITER, REWRITER_4B } = NitpickyCatalog, { rewriter } = await chrome.storage.local.get({ rewriter: "2b" });
  const folder = await modelsFolder().catch(() => null);
  for (const w of rewriter === "4b" ? [REWRITER_4B, REWRITER] : [REWRITER, REWRITER_4B]) {
    const size = w.size.toLowerCase();
    if (await folder?.getDirectoryHandle(`rewriter-${size}`).then((f) => f.getFileHandle(w.file)).catch(() => null)) return { size, file: w.file };
  }
  return null;
}
// One of its requests. wrote hears how many characters came (-1 while the model loads); `signal` ends it.
async function askBrowserRewriter(model, route, body, wrote, signal) {
  await offscreenPage();
  return new Promise((resolve, reject) => {
    const port = chrome.runtime.connect({ name: "nitpicky-rewriter" });
    const end = (settle, value) => { settle(value); port.disconnect(); };
    signal.addEventListener("abort", () => end(reject, new Error("stopped")));
    port.onDisconnect.addListener(() => reject(new Error("the rewriter's page closed")));
    port.onMessage.addListener((m) => { if ("wrote" in m) wrote(m.wrote); else if (m.error) end(reject, Object.assign(new Error(m.error), { cantStart: m.cantStart })); else end(resolve, m.json); });
    port.postMessage({ model, route, body });
  });
}
// Where rewrites are made: the server that lists a rewriter (the desktop app's or the writer's own), else this browser. A closed port takes Windows about 2 s
// to refuse, so once this browser has answered, the ports aren't asked again for a while, unless the desktop app is seen.
let rewritesHere = 0;
async function findRewriter() {
  const own = await browserRewriter();
  if (own && Date.now() - rewritesHere < 5 * MINUTE && !deskKept?.value?.present) return { own };
  const model = (await serverModels(own ? AbortSignal.timeout(DESKTOP_WAIT) : undefined).catch(() => [])).find((m) => /nitpicky-rewriter/i.test(m.id));
  rewritesHere = model ? 0 : Date.now();
  return model ? { model } : { own };
}

async function playRecording(url, prefetch, playback, tabId) {
  await offscreenPage();
  return chrome.runtime.sendMessage({ type: "nitpicky-offscreen-play", url, prefetch, playback, tabId });
}

// The grammar model counts as added when its slot holds every file it needs (GRAMMAR_FILES in lib/model-files.ts).
const GRAMMAR_FILES = ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"];
const modelsFolder = async () => (await navigator.storage.getDirectory()).getDirectoryHandle("models");
async function hasGrammarModel() {
  try {
    const folder = await (await modelsFolder()).getDirectoryHandle("grammar");
    for (const name of GRAMMAR_FILES) await folder.getFileHandle(name);
    return true;
  } catch {
    return false;
  }
}

// On update: a saved choice of a removed engine (the old .gguf checkers) moves to the grammar tagger, or to none
// without it, and their files, which nothing reads any more, are deleted.
// The careful toggle's setting is dropped: the desktop's own model decides the 12B now.
async function migrate() {
  await chrome.storage.local.remove("desktopCareful");
  const { engine } = await chrome.storage.local.get("engine");
  if (engine !== undefined) {
    const next = NitpickyTools.migrateEngine(engine, await hasGrammarModel());
    if (next !== engine) await chrome.storage.local.set({ engine: next });
  }
  const models = await modelsFolder().catch(() => null);
  if (!models) return;
  const old = [];
  for await (const name of models.keys()) if (name.endsWith(".gguf")) old.push(name);
  for (const name of old) await models.removeEntry(name);
}

// The desktop app (nitpicky-app) answers the same sentence check as the offscreen page, on the same port, when it runs.
// After a failure the desktop isn't asked again for a while, so a missing or slow one costs one wait, not one per sentence.
const MINUTE = 60_000, DESKTOP_WAIT = 1500, THOROUGH_WAIT = 6000;
let desktopSkipUntil = 0, thoroughSkipUntil = 0, desktopAnswered = 0, desktopSkipWhy = null; // "again" while a short back-off is the longest

// Whatever answers on this port is checked field by field and rebuilt: only what a real reply has, or null (the offscreen page
// answers) if anything is off. `sentence` bounds the edits' offsets (UTF-16, as the page counts them).
const text = (v, max) => typeof v === "string" && v.length <= max;
const only = (v, ok) => v === undefined || ok(v);
const edit = (e, length) => e && typeof e === "object" && Number.isInteger(e.start) && Number.isInteger(e.end) && 0 <= e.start && e.start <= e.end && e.end <= length
  && text(e.replacement, 1000) && only(e.reason, (v) => text(v, 500)) && only(e.type, (v) => text(v, 50)) && only(e.rule, (v) => text(v, 40));
const pick = (e) => ({ start: e.start, end: e.end, replacement: e.replacement, ...(e.reason !== undefined && { reason: e.reason }), ...(e.type !== undefined && { type: e.type }), ...(e.rule !== undefined && { rule: e.rule }) });
// Which rule made each change (llm-engine.js Trace.owners(): [[start, end, rule id]], offsets within a text of `length`): rebuilt, or undefined if it is off.
const ownersOf = (v, length) => (Array.isArray(v) && v.length <= 500 && v.every((o) => Array.isArray(o) && o.length === 3 && Number.isInteger(o[0]) && Number.isInteger(o[1])
  && 0 <= o[0] && o[0] <= o[1] && o[1] <= length && text(o[2], 40)) ? v.map(([a, b, rule]) => [a, b, rule]) : undefined);
function desktopReply(r, sentence) {
  if (!r || typeof r !== "object" || !text(r.content, 20_000) || !only(r.flagged, (v) => text(v, 20_000)) || !only(r.cut, (v) => typeof v === "boolean")
    || !only(r.optional, (v) => Array.isArray(v) && v.length <= 200 && v.every((e) => edit(e, sentence.length))) || !only(r.unknown, (v) => Array.isArray(v) && v.length <= 500 && v.every((w) => text(w, 200)))
    || !only(r.maybe, (v) => Array.isArray(v) && v.length <= 200 && v.every((e) => edit(e, sentence.length)))
    || !only(r.owners, (v) => ownersOf(v, sentence.length) !== undefined)) return null;
  return { content: r.content, flagged: r.flagged, optional: r.optional?.map(pick), maybe: r.maybe?.map(pick), unknown: r.unknown?.slice(), cut: r.cut, owners: ownersOf(r.owners, sentence.length) };
}

// A back-off runs from when the failure happened, and a later, shorter one never shortens a longer. A long one also means the
// desktop is gone for now, so its status says absent until it is asked again; a short one (loading, busy, slow) means "again soon".
const backOff = (ms) => {
  if (Date.now() + ms >= desktopSkipUntil) { desktopSkipUntil = Date.now() + ms; desktopSkipWhy = ms >= 30_000 ? null : "again"; }
  if (ms >= 30_000) keepDesk({ present: false });
};
// A desktop that has said "again" (loading, busy, slow) for 30 s with no answer between is given up on: the 30 s back-off, absent.
// A run also ends when nothing has said "again" for 10 s (the tab closed mid-load, the desktop went away): the next one starts over.
let againSince = 0, againLast = 0, exhausted = false;
const again = () => {
  // After giving up, a still-loading retry stays on the fallback. A real answer resets the budget.
  if (exhausted) { backOff(30_000); return null; }
  if (Date.now() - againLast > 10_000) againSince = 0;
  againLast = Date.now();
  againSince ||= Date.now();
  if (Date.now() - againSince < 30_000) return "again";
  againSince = 0;
  exhausted = true;
  backOff(30_000);
  return null;
};

// Keep status across worker restarts for 30 s, or 2 s after a startup response or timeout.
// present: its status answered and a grammar model runs there, so every check goes to it. Any failure (no server, a 404 from an
// older desktop, a 503 while it starts, a hang, a reply of the wrong shape) is { present: false }, and the sentence back-offs above
// are untouched: an older desktop still gets the sentences.
const DESK_IDS = ["light", "standard", "thorough", "12b", "own", "deberta-large"], DESK_NAMES = { light: "Light", standard: "Standard", thorough: "Thorough", "12b": "12B", own: "your own model", "deberta-large": "DeBERTa-large" };
let deskKept = null, deskAsking = null; // deskKept: { at, ttl, value }
const keepDesk = (value, ttl = 30_000) => { deskKept = { at: Date.now(), ttl, value, server: SERVER }; chrome.storage.session.set({ desk: deskKept }).catch(() => {}); return value; };
// This computer's details and speed test as the desktop sends them (machine.rs), every field checked: a status whose machine is
// off in any way is used without it (the browser measures for itself). bench may be null: the desktop's test has not run yet.
function machineFrom(m) {
  const x = m?.machine, b = m?.bench;
  const num = (v) => typeof v === "number" && Number.isFinite(v) && v >= 0 && v <= 1e9, maybe = (v) => v == null || num(v), str = (v) => v == null || (typeof v === "string" && v.length <= 100);
  if (!x || typeof x !== "object" || !num(x.threads) || !maybe(x.cores) || !maybe(x.baseMhz) || !maybe(x.ramGb) || !maybe(x.memMhz) || !str(x.cpu) || !str(x.memType)) return null;
  if (b != null && (typeof b !== "object" || ![b.single, b.multi, b.memGbps].every((v) => num(v) && v > 0))) return null;
  return { machine: { cpu: x.cpu ?? null, cores: x.cores ?? null, threads: x.threads, baseMhz: x.baseMhz ?? null, ramGb: x.ramGb ?? null, memType: x.memType ?? null, memMhz: x.memMhz ?? null },
    bench: b ? { single: b.single, multi: b.multi, memGbps: b.memGbps } : null,
    // The desktop's grammar models run on a graphics card now: its seconds are kept under their own key (noteTiming), not the processor's.
    ...(m.gpuGrammar === true ? { gpuGrammar: true } : {}) };
}
// Whether Dictation is on at the desktop and the speech model it would use (null: none), or off.
const dictationFrom = (d) => (d && typeof d === "object" && d.on === true && text(d.model, 100) ? { on: true, model: d.model } : { on: false, model: null });
function deskFrom(r) {
  const id = (v) => DESK_IDS.includes(v);
  const model = (m) => m && typeof m === "object" && id(m.id) && typeof m.usable === "boolean" && (m.why == null || typeof m.why === "string");
  if (!r || typeof r !== "object" || !id(r.grammar_model) || !(r.running === null || id(r.running)) || typeof r.careful !== "boolean"
    || !Array.isArray(r.models) || r.models.length > 10 || !r.models.every(model)) return { present: false };
  const present = r.running !== null;
  return { present, model: r.grammar_model, running: r.running, careful: r.careful, dictation: dictationFrom(r.dictation), ...(machineFrom(r.machine) ? { machine: machineFrom(r.machine) } : {}), models: r.models.map((m) => ({ id: m.id, usable: m.usable, why: text(m.why, 1000) ? m.why : null })),
    // The names of the writer's own models there: grammar's if there is one, the rewriter's if it is in use.
    ...(text(r.own_grammar, 200) ? { ownGrammar: r.own_grammar } : {}), ...(text(r.own_rewriter, 200) ? { ownRewriter: r.own_rewriter } : {}),
    notice: !present ? "The desktop app is running but has no grammar model set up."
      : r.running !== r.grammar_model ? `The desktop app is using ${DESK_NAMES[r.running]}: ${DESK_NAMES[r.grammar_model]} couldn't start.` : null };
}
const deskPost = (route, body, wait = DESKTOP_WAIT, server = SERVER) => fetch(`${server}/nitpicky/${route}`, { method: "POST", headers: { "Content-Type": "application/json" }, body, signal: AbortSignal.timeout(wait) });
const keptDesk = async () => {
  if (!deskKept) {
    deskKept = (await chrome.storage.session.get({ desk: null }).catch(() => ({}))).desk || null;
    if (PORTS.some((p) => at(p) === deskKept?.server)) SERVER = deskKept.server;  // the worker restarted: the desktop is where it was
  }
  return deskKept;
};
// The first port, in order, where the desktop app is (it answers, or says it is starting); else what the last one said.
async function findDesk() {
  const asked = await Promise.all(PORTS.map((port) => deskPost("status", "", DESKTOP_WAIT, at(port)).then(async (r) => {
    if (r.status === 503) return { there: true, value: { present: false }, ttl: 2000 };
    const value = r.ok ? deskFrom(await r.json()) : { present: false };
    return { there: !!value.model, value };
  }).catch((e) => ({ value: { present: false }, ttl: e?.name === "TimeoutError" ? 2000 : 30_000 }))));
  const i = asked.findIndex((a) => a.there), last = PORTS.findIndex((p) => at(p) === SERVER);
  if (i < 0) {
    if (asked[last].ttl !== 2000) SERVER = at(PORTS[0]);  // gone, not only slow
    return asked[last];
  }
  if (i !== last) { SERVER = at(PORTS[i]); desktopSkipUntil = 0; }  // the back-off was for the other port
  return asked[i];
}
// Never rejects: a body that isn't JSON is { present: false } too, and is kept.
async function desk(force = false) {
  await keptDesk();
  if (!force && deskKept && Date.now() - deskKept.at < (deskKept.ttl ?? 30_000)) return deskKept.value;
  // A starting or temporarily busy desktop must not disappear for a full cache interval.
  deskAsking ??= findDesk().then(({ value, ttl }) => keepDesk(value, ttl)).finally(() => { deskAsking = null; });
  return deskAsking;
}

// The troubleshooting pages (lib/browser-checks.ts): what answers on each of the desktop's ports, and one sentence through this browser's own engine,
// with the error offscreenTag leaves out. Windows takes about 2 s to refuse a closed port, so the ports get 4 s here: one that needs longer is "slow".
const findDeskPorts = () => Promise.all(PORTS.map((port) => deskPost("status", "", 4000, at(port)).then(async (r) => (
  r.status === 503 ? "starting" : r.ok && deskFrom(await r.json().catch(() => null)).model ? "nitpicky" : "other")).catch((e) => (e?.name === "TimeoutError" ? "slow" : "none")).then((what) => ({ port, at: what }))));
async function tryEngine() {
  const { engine } = await chrome.storage.local.get({ engine: "tagger" });
  await offscreenPage();
  const r = await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-tag", sentence: "She go to school every day.", doc: [], thorough: engine === "tagger-thorough" });
  if (typeof r?.content !== "string") throw new Error(r?.error || "The model didn't answer.");
  return { ok: true };
}

// This computer for the speed estimate (lib/speed.ts): the desktop's own details and test when its status carries them (source
// "desktop"), else the browser's (source "browser"): the details it can see, and one speed test in the offscreen page, kept in local
// storage with the machine it ran on and the extension's version. again: run the test again ("Test again"). A test that fails
// gives bench null and is not kept. Nothing here leaves the computer.
let measuring = null;
async function machineInfo(again) {
  const d = await desk();
  if (d.machine) return { source: "desktop", ...d.machine };
  const machine = await NitpickySpeed.browserMachine(), version = chrome.runtime.getManifest().version;
  const { speedTest } = await chrome.storage.local.get({ speedTest: null });
  if (!again && speedTest?.version === version && JSON.stringify(speedTest.machine) === JSON.stringify(machine) && speedTest.bench) return { source: "browser", machine, bench: speedTest.bench };
  measuring ??= (async () => {
    await offscreenPage();
    const reply = await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-speed-test" }).catch(() => null);
    const bench = reply?.bench && [reply.bench.single, reply.bench.multi, reply.bench.memGbps].every((v) => Number.isFinite(v) && v > 0) ? reply.bench : null;
    if (bench) await chrome.storage.local.set({ speedTest: { machine, bench, version } });
    return bench;
  })().finally(() => { measuring = null; });
  return { source: "browser", machine, bench: await measuring };
}

// Each answered sentence's seconds, for the speed estimate's real timings: the newest 20 per model in local storage, no text. The model is
// the one the desktop runs (its last known status; unknown: nothing is kept), or this browser's own. One at a time: a read and a write each.
let timingChain = Promise.resolve();
function noteTiming(since, where) {
  const seconds = (Date.now() - since) / 1000;
  timingChain = timingChain.then(async () => {
    let model = null;
    // The sentence route runs the quick pipeline: with the 12B or the writer's own model chosen that is Standard's, so their own time is never recorded here.
    if (where === "desktop") model = (await keptDesk())?.value?.running?.replace(/^(12b|own)$/, "standard") ?? null;
    else {
      const { engine, grammarVariant } = await chrome.storage.local.get({ engine: "tagger", grammarVariant: "standard" });
      model = engine === "tagger-thorough" ? "thorough" : grammarVariant === "light" ? "light" : "standard";
    }
    if (!DESK_IDS.includes(model)) return;
    if (where === "desktop" && (await keptDesk())?.value?.machine?.gpuGrammar === true) model += "@gpu";
    const { timings } = await chrome.storage.local.get({ timings: {} });
    const next = NitpickySpeed.addTiming(timings[model], seconds);
    if (next !== timings[model]) await chrome.storage.local.set({ timings: { ...timings, [model]: next } });
  }).catch(() => {});
}

// The popup's model choice, saved by the desktop (its Settings save path): its answer is the new status, or its reason for refusing.
// It answers once its checks restart, and a switch to or from the 12B restarts its model server too: tens of seconds. Chrome stops
// a worker whose fetch hasn't answered in about 30 s, so the POST waits 25 s at most, and while it hasn't answered the status is
// asked once a second (each ask writes session storage, which keeps the worker alive), up to 90 asks, until it shows the choice.
// Only a refusal (409) shows the desktop's own words: other bodies can carry serde's text or paths.
async function chooseDeskModel(model) {
  const failed = { ok: false, error: "The desktop app couldn't switch models. Try again in a moment." };
  if (!DESK_IDS.includes(model)) return failed;
  const answer = async (r) => {
    const body = await r.json().catch(() => null);
    if (r.status === 409) return text(body?.error, 500) ? { ok: false, error: body.error } : failed;
    const value = r.ok ? deskFrom(body) : {};
    return value.model ? { ok: true, desk: keepDesk(value) } : failed;
  };
  // No answer in time: it may still be switching, so this never settles and the status decides. Refused at once: not running.
  let waited = false;
  const post = deskPost("model", JSON.stringify({ grammar_model: model }), 25_000)
    .then(answer, (e) => (e?.name === "TimeoutError" ? ((waited = true), new Promise(() => {})) : { ok: false, error: "The desktop app isn't running." }));
  // The desktop saves the pick first and runs it only once its checks restart (the 12B's careful check once its server is back), so
  // a saved pick alone isn't proof of a fallback, even after the POST times out. Give the restart the full polling window.
  const done = (d) => d.model === model && d.running === model && (!["12b", "own"].includes(model) || d.careful);
  const attempts = 90;
  for (let i = 0; i < attempts; i++) {
    const settled = await Promise.race([post, new Promise((resolve) => setTimeout(resolve, 1000))]);
    if (settled) return settled;
    const now = await desk(true);
    if (done(now) || (i === attempts - 1 && waited && now.model === model && now.running && now.running !== model)) return { ok: true, desk: now };
  }
  return failed;
}

// The writer's rule overrides ("Customize rules", rules.js), as a plain {id: bool} object, or undefined for none. Only booleans go on; the
// desktop and the offscreen page ignore ids they don't know. Every request that asks a check of an engine carries them: the desktop
// applies the extension's rules, not its own, and keys its cache by them.
const ruleOverrides = (rules) => {
  const kept = rules && typeof rules === "object" && !Array.isArray(rules) ? Object.fromEntries(Object.entries(rules).filter(([, v]) => typeof v === "boolean")) : {};
  return Object.keys(kept).length ? kept : undefined;
};

// What the writer told the app (memory.js `wire`), as the fields a request to the desktop carries: the dictionary words, the keys
// of the suggestions they turned down (never their words) and a dialect other than US. The desktop applies them like the rules and keys its answers
// by them. Strings only, and the newest of each list, so a hand-edited setting can't make a request huge.
const memoryFields = (memory) => {
  const list = (a, max) => (Array.isArray(a) ? a.filter((v) => typeof v === "string" && v.length <= 64).slice(-max) : []);
  const dictionary = list(memory?.dictionary, 2000), ignored = list(memory?.ignored, 1000);
  return { ...(dictionary.length ? { dictionary } : {}), ...(ignored.length ? { ignored } : {}), ...(["uk", "ca", "au"].includes(memory?.dialect) ? { dialect: memory.dialect } : {}) };
};

// The desktop's reply, or why not: use the offscreen page. "again": the desktop is there but loading, busy or slow, so the sentence
// is asked again after the short back-off; "skip": it can't take this sentence (a 400); null: gone, or never there. A failed ask
// sets the back-off, by what failed. While the desktop's own model is a large one (Thorough, DeBERTa-large), a sentence gets Thorough's longer wait.
async function askDesktop({ sentence, doc = [], caps = true, thorough = false, text, rules, afterStop, memory }) {
  const now = Date.now();
  if (now < desktopSkipUntil) return desktopSkipWhy === "again" ? again() : null;
  if (thorough && now < thoroughSkipUntil) return null;
  const slow = thorough || ["thorough", "deberta-large"].includes((await keptDesk())?.value?.running);
  try {
    const response = await fetch(`${SERVER}/nitpicky/correct`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ sentence, doc, caps: caps !== false, thorough: !!thorough, ...(text ? { text } : {}), ...(ruleOverrides(rules) ? { rules: ruleOverrides(rules) } : {}), ...(afterStop === true ? { after_stop: true } : {}), ...memoryFields(memory) }), signal: AbortSignal.timeout(slow ? THOROUGH_WAIT : DESKTOP_WAIT) });
    if (response.ok) {
      const answer = desktopReply(await response.json(), sentence);
      if (answer) {
        againSince = 0;
        exhausted = false;
        desktopAnswered = Date.now();
        chrome.storage.session.set({ desktopAnswered }).catch(() => {}); // the popup reads it, and the worker may restart
        return answer;
      }
    } else if (response.status === 400) {
      return "skip"; // this sentence only (a lone surrogate): no back-off
    } else if (response.status === 503 && (await response.json().then(({ error }) => error === "loading" || (typeof error === "string" && error.endsWith("is busy")), () => false))) {
      backOff(2000); // its model is loading, or busy (the words are serve.rs's; desktop-check.mjs reads them from there)
      return again();
    } else if (thorough && (response.status === 501 || response.status === 503)) {
      thoroughSkipUntil = Math.max(thoroughSkipUntil, Date.now() + 5 * MINUTE); // no large model there, or it won't load: ordinary checks still go to the desktop
      return null;
    }
  } catch (error) {
    if (thorough && error?.name === "TimeoutError") { // the large model is slow here: only thorough waits
      thoroughSkipUntil = Math.max(thoroughSkipUntil, Date.now() + 30_000);
      return null;
    }
    if (error?.name === "TimeoutError") { // slow, or hung: the status says which, asked again at most once per 10 s
      backOff(2000);
      (deskKept && Date.now() - deskKept.at < 10_000 ? Promise.resolve(deskKept.value) : desk(true)).then((d) => { if (!d.present) backOff(30_000); });
      return again();
    }
  } // absent, or bad JSON
  backOff(30_000);
  return null;
}

// The desktop's 12B careful check (POST /nitpicky/careful): a whole text, which can take minutes, so the offscreen page fetches it
// (Chrome stops a worker whose fetch takes over 30 s to answer). Every failure answers { error }, and the quick suggestions stay.
const CAREFUL_MAX = 20_000, CAREFUL_TYPES = ["grammar", "spelling", "punctuation", "clarity"];
let carefulSkipUntil = 0;

// As desktopReply: checked field by field and rebuilt, offsets within `text`, a reason and a type the page can show.
function carefulReply(r, full) {
  const ok = (e) => edit(e, full.length) && text(e.reason, 500) && CAREFUL_TYPES.includes(e.type);
  if (!r || typeof r !== "object" || typeof r.partial !== "boolean" || !Array.isArray(r.suggestions) || r.suggestions.length > 5000 || !r.suggestions.every(ok)) return null;
  return { suggestions: r.suggestions.map(pick), partial: r.partial };
}

async function askCareful({ text: full, breaks = [], rules, memory }) {
  if (Date.now() < carefulSkipUntil || !text(full, CAREFUL_MAX) || !Array.isArray(breaks) || !breaks.every(Number.isInteger)) return { error: true };
  await offscreenPage();
  // ponytail: an API call every 20 s keeps the worker from its 30 s idle stop while the offscreen page waits; drop it if Chrome
  // counts a pending message as activity everywhere.
  const ping = setInterval(() => chrome.runtime.getPlatformInfo?.(() => {}), 20_000);
  let r;
  try {
    r = await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-careful", server: SERVER, text: full, breaks, rules: ruleOverrides(rules), memory: memoryFields(memory) });
  } finally {
    clearInterval(ping);
  }
  const answer = r?.status === 200 && carefulReply(r.body, full);
  if (answer) return answer;
  if (r?.status === 503 || r?.status === 404) { carefulSkipUntil = Math.max(carefulSkipUntil, Date.now() + 10_000); return { error: true }; } // no 12B there now (a stale status): quiet, one wasted ask per 10 s, and the status will say so
  if (r?.cancelled || r?.status === 409) return { error: true, again: true }; // another text (or tab) went first: ask again later
  if (![400, 413].includes(r?.status)) carefulSkipUntil = Date.now() + 30_000; // absent, timed out, 502, 504, a bad reply
  return { error: true };
}

async function offscreenTag(message) {
  await offscreenPage();
  const result = await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-tag", sentence: message.sentence, doc: message.doc || [], caps: message.caps !== false, thorough: !!message.thorough, text: message.text, rules: ruleOverrides(message.rules), afterStop: message.afterStop === true });
  return result && !result.error ? { content: result.content, flagged: result.flagged, optional: result.optional, maybe: result.maybe, unknown: result.unknown, cut: result.cut, owners: result.owners } : { error: true };
}

// The whole-message text stage (CAP1 so far) on the merged text, in the offscreen page that holds the dictionary. Nothing else leaves
// the page: with no model folder there, or any failure, the text comes back as an error and the sentence suggestions stand.
async function offscreenTextStage({ original, merged, rules, memory }) {
  if (typeof original !== "string" || typeof merged !== "string" || original.length > 100_000 || merged.length > 100_000) return { error: true };
  await offscreenPage();
  const result = await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-text-stage", original, merged, rules: ruleOverrides(rules), dialect: memoryFields(memory).dialect });
  return typeof result?.merged === "string" ? { merged: result.merged, owners: ownersOf(result.owners, merged.length), more: result.more === true } : { error: true };
}

// The desktop's text stage (POST /nitpicky/stage: the writer's text, the merged text and the tier's layers -> the merged text after the MLM,
// CAP1 and, for "std", MC8), asked first while the answers come from the desktop: it holds the dictionary and the models, so a browser with
// no model folder gets the stage too. null on any failure (the caller uses the offscreen page). The stage takes about a second, so the wait
// is short (4 s). The route isn't asked again for a minute (stageSkipUntil) after a timeout, a network error, a bad reply or a 5xx that isn't
// "loading", so a hung one never stacks waits. A 400 or 413 (this text only) and a "loading" 503 (the models are being read: the next check
// asks again) set no back-off. A body over the gate's 256 KiB never leaves (413 there): the offscreen page takes it. The sentences' own asks
// (desktopSkipUntil) are not touched.
const STAGE_TIERS = ["std", "thorough", "12b"], STAGE_MAX = 100_000, STAGE_WAIT = 4_000, STAGE_SKIP = 60_000, STAGE_BODY_MAX = 256 * 1024;
let stageSkipUntil = 0;
async function desktopTextStage({ original, merged, tier, rules, memory }) {
  if (!STAGE_TIERS.includes(tier) || original.length > STAGE_MAX || merged.length > STAGE_MAX || Date.now() < desktopSkipUntil || Date.now() < stageSkipUntil) return null;
  const body = JSON.stringify({ text: original, merged, tier, ...(ruleOverrides(rules) ? { rules: ruleOverrides(rules) } : {}), ...memoryFields(memory) });
  if (new TextEncoder().encode(body).length > STAGE_BODY_MAX) return null;
  try {
    const response = await deskPost("stage", body, STAGE_WAIT);
    if (response.ok) {
      const reply = await response.json();
      if (typeof reply?.merged === "string" && reply.merged.length <= 2 * STAGE_MAX) return { merged: reply.merged, owners: ownersOf(reply.owners, merged.length), more: reply.more === true };
    } else if (response.status === 400 || response.status === 413) {
      return null;
    } else if (response.status === 503 && (await response.json().then(({ error }) => error === "loading", () => false))) {
      return null;
    }
  } catch {}
  stageSkipUntil = Date.now() + STAGE_SKIP;
  return null;
}

// Dictation: the page asks to start, stop or cancel; the gates and the route are decided here (dictation-route.js), the microphone and the speech model are the
// offscreen page's. The words and the text come back as events, passed on to the tab that asked.
// Every message and event of a dictation carries its id (made by the tab): the offscreen page and the tab ignore another dictation's. A stop or cancel that arrives
// while this start is still opening the offscreen page is held in `starting`, and sent right after the start message (the offscreen page remembers it for the start
// under way); the tab closing does the same.
let startingHolds = null;
const starting = () => (startingHolds ??= NitpickyDictationRoute.holds());  // made when first used: the worker's tests load this file without dictation-route.js
const dictationId = (id) => (typeof id === "string" && id.length > 0 && id.length <= 64 ? id : null);
const dictateGate = async (message, sender) => {
  const tab = sender.tab && { ...sender.tab, url: sender.tab.url || sender.url }, id = dictationId(message.id);  // Firefox leaves tab.url out; the sender is the top page
  if (!tab?.id || !tab.url || !id) return { ok: false, refused: "site" };
  starting().open(id, tab.id);
  try {
    return await dictateStart(message, tab, id);
  } finally {
    const held = starting().close(id);
    if (held) { dictating = null; chrome.runtime.sendMessage({ type: "nitpicky-offscreen-dictate", action: held, tabId: tab.id, id }).catch(() => {}); }
  }
};
const dictateStart = async (message, tab, id) => {
  const stored = await chrome.storage.local.get({ dictation: null, enabled: true, paused: [], siteMode: "all", onlySites: [], rules: {}, dialect: "us" });
  const settings = NitpickyDictationRoute.normalize(stored.dictation);
  let host = "", origin = "";
  try { ({ hostname: host, origin } = new URL(tab.url)); } catch {}
  const refused = NitpickyDictationRoute.gates({ settings, incognito: tab.incognito === true, siteAllowed: stored.enabled !== false && !!host && NitpickyTools.siteAllowed(host, stored), field: message.field });
  if (refused) return { ok: false, refused };
  const options = NitpickyDictationRoute.startOptions(message, settings);
  const { where, level } = NitpickyDictationRoute.route({ desk: await desk(), level: options.level });
  await offscreenPage();
  // From here the offscreen page exists: a stop or cancel that comes now goes straight to it, and a start already under way remembers it.
  const held = starting().close(id);
  const sent = chrome.runtime.sendMessage({ type: "nitpicky-offscreen-dictate", action: "start", server: SERVER, tabId: tab.id, id, where, live: options.live, level, mic: options.mic, model: options.model, fixes: options.fixes, rules: ruleOverrides(stored.rules), dialect: stored.dialect });
  dictating = { tab: tab.id, id, origin };
  if (held) chrome.runtime.sendMessage({ type: "nitpicky-offscreen-dictate", action: held, tabId: tab.id, id }).catch(() => {});  // after the start message: same order at the other end
  const reply = await sent;
  if (!reply?.ok || held === "cancel") dictating = null;
  return { ...(reply || { ok: false }), where, level };
};
// The dictation under way: closing its tab or going to another page ends the recording (the words are dropped, the microphone let go). The same page changing its address
// by itself (a single-page app's pushState) does not.
let dictating = null;
const dropDictation = (tabId) => {
  starting().holdTab(tabId, "cancel");  // a start still opening the offscreen page
  if (tabId !== dictating?.tab) return;
  const { id } = dictating;
  dictating = null;
  chrome.runtime.sendMessage({ type: "nitpicky-offscreen-dictate", action: "cancel", tabId, id }).catch(() => {});
};
chrome.tabs.onRemoved.addListener(dropDictation);
chrome.tabs.onUpdated.addListener((tabId, change) => {
  if (NitpickyDictationRoute.navigated(change, tabId === dictating?.tab ? dictating.origin : null)) dropDictation(tabId);
});
async function dictate(message, sender) {
  if (message.action === "start") return dictateGate(message, sender);
  const id = dictationId(message.id);
  if (!["stop", "cancel"].includes(message.action) || !id) return { ok: false };
  if (starting().hold(id, message.action)) return { ok: true };  // the offscreen page isn't open yet: held until the start message has gone out
  if (!(await chrome.offscreen.hasDocument())) return { ok: false };
  if (message.action === "cancel" && dictating?.id === id) dictating = null;
  return chrome.runtime.sendMessage({ type: "nitpicky-offscreen-dictate", action: message.action, tabId: sender.tab?.id, id });
}

chrome.runtime.onInstalled.addListener(({ reason }) => {
  // Nothing is checked until a model is added on the setup page, which then switches to it.
  if (reason === "install") {
    chrome.storage.local.get(["engine", "setupComplete"]).then(async ({ engine, setupComplete }) => {
      if (engine !== undefined || setupComplete) return; // older versions saved an engine, but no completion flag
      await chrome.storage.local.set({ engine: "none" });
      await chrome.tabs.create({ url: "setup.html" });
    });
  }
  if (reason === "update") migrate().catch(() => {});
  // A spelling dialect from the system language, for a first run and for an install from before the setting (shown once in the popup)
  if (reason === "install" || reason === "update") globalThis.NitpickyMemory.ensureDialect().catch(() => {});
});

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (message.type === "nitpicky-feedback") {
    // Opt-in sharing (feedback.js): only with "Share suggestions" on, never from a private window or a site turned off, masked first, and one try:
    // fetched from here (not the page) so a page's CSP can't block it. The server allows any origin, so the manifest needs no permission for it.
    NitpickyFeedback.handle(message, sender, { consent: globalThis.NitpickyDataConsent, storage: chrome.storage.local, fetch: (url, init) => fetch(url, init), version: chrome.runtime.getManifest().version });
    return;
  }
  if (message.type === "nitpicky-report" || message.type === "nitpicky-problem") {
    // The writer pressed Send on a report of their own (feedback.js sendByHand); the card or the popup waits to say whether it went.
    NitpickyFeedback.sendByHand(message, sender, { consent: globalThis.NitpickyDataConsent, storage: chrome.storage.local, fetch: (url, init) => fetch(url, init), version: chrome.runtime.getManifest().version }).then(reply);
    return true;
  }
  if (message.type === "nitpicky-voice") {
    // Only ever handled here and on this computer: read-aloud sends no text anywhere.
    const tabId = sender.tab?.id;
    chrome.storage.local.get({ voice: "", voiceSpeed: 1 }).then(async ({ voice, voiceSpeed }) => {
      await offscreenPage();
      await chrome.runtime.sendMessage({ type: "nitpicky-offscreen-voice", action: message.action, text: message.text, voice: NitpickyCatalog.knownVoice(message.voice || voice), speed: voiceSpeed, tabId });
      reply({ ok: true });
    }).catch(() => reply({ ok: false }));
    return true;
  }
  if (message.type === "nitpicky-dictate") {
    dictate(message, sender).then(reply, () => reply({ ok: false }));
    return true;
  }
  if (message.type === "nitpicky-dictation-event") {
    // From the offscreen page to the tab that is dictating (never to another).
    if (message.tabId !== undefined && !sender.tab) { const { tabId, type, ...event } = message; chrome.tabs.sendMessage(tabId, { type: "nitpicky-dictation", ...event }).catch(() => {}); }
    return;
  }
  if (message.type === "nitpicky-voice-state") {
    // Passed on to the tab that asked. The popup hears it directly.
    if (message.tabId !== undefined) chrome.tabs.sendMessage(message.tabId, message).catch(() => {});
    return;
  }
  if (message.type === "nitpicky-recording-ended" && !sender.tab && message.tabId !== undefined) {
    chrome.tabs.sendMessage(message.tabId, message).catch(() => {});
    return;
  }
  if (message.type === "nitpicky-play") {
    if (!NitpickyTools.isRecordingUrl(message.url)) { reply({ played: false }); return; }
    // prefetch: the word card has just opened; the recording is fetched now so the click only plays it.
    playRecording(message.url, message.prefetch === true, message.playback, sender.tab?.id).then((result) => reply({ played: !!result?.played, ready: !!result?.ready })).catch(() => reply({ played: false }));
    return true;
  }
  if (message.type === "nitpicky-tag") {
    // The desktop app's grammar model if it runs, else the tagger in this browser's offscreen page; the sentence goes nowhere else.
    // With no answer from either, the reply says why the desktop didn't answer: again (loading, busy, slow) or skip (this sentence).
    (async () => {
      const began = Date.now();
      const answer = await askDesktop(message);
      if (answer && typeof answer === "object") { noteTiming(began, "desktop"); return answer; }
      const ownBegan = Date.now();
      const own = await offscreenTag(message).catch(() => ({ error: true }));
      if (!own.error) noteTiming(ownBegan, "browser");
      return own.error && answer ? { error: true, [answer]: true } : own;
    })().then(reply).catch(() => reply({ error: true }));
    return true;
  }
  if (message.type === "nitpicky-text-stage") {
    (async () => {
      const typed = typeof message.original === "string" && typeof message.merged === "string";
      return (typed && (await desktopTextStage(message))) || offscreenTextStage(message);
    })().then(reply).catch(() => reply({ error: true }));
    return true;
  }
  if (message.type === "nitpicky-careful") {
    askCareful(message).then(reply).catch(() => reply({ error: true }));
    return true;
  }
  if (message.type === "nitpicky-desk") {
    desk().then(reply, () => reply({ present: false }));
    return true;
  }
  if (message.type === "nitpicky-fix") {
    // Troubleshoot in a page's card: a page can't open an extension page itself. A known page only (lib/browser-checks.ts TOPICS).
    if (["model", "desktop", "download", "dictation", "nothing"].includes(message.part)) chrome.tabs.create({ url: `setup.html#fix-${message.part}` });
    reply();
    return;
  }
  if (message.type === "nitpicky-add-model") {  // the summary's button, or the rewrite card's, while there is no model
    chrome.tabs.create({ url: message.use === "rewrite" ? "setup.html#rewriter" : "setup.html#models" });
    reply();
    return;
  }
  if (message.type === "nitpicky-find-desk") {
    findDeskPorts().then(reply);
    return true;
  }
  if (message.type === "nitpicky-try-engine") {
    tryEngine().then(reply, (e) => reply({ ok: false, error: String(e?.message ?? e).replace(/^(\w*Error: )+/, "").slice(0, 500) }));
    return true;
  }
  if (message.type === "nitpicky-machine") {
    machineInfo(message.again === true).then(reply, () => reply({ source: "browser", machine: null, bench: null }));
    return true;
  }
  if (message.type === "nitpicky-desk-model") {
    chooseDeskModel(message.model).then(reply, () => reply({ ok: false, error: "The desktop app couldn't switch models. Try again in a moment." }));
    return true;
  }
  if (message.type === "nitpicky-status") {
    (async () => {
      // running, rewriter: only about llama-server (the desktop app's or the writer's own). browserRewriter: the one in this browser, "2b" or "4b". desk: asked afresh.
      const [all, desktopNow, own] = await Promise.all([serverModels(AbortSignal.timeout(DESKTOP_WAIT)).catch(() => null), desk(true), browserRewriter()]);
      const { desktopAnswered: stored } = await chrome.storage.session.get({ desktopAnswered: 0 }).catch(() => ({}));
      const desktop = Date.now() - Math.max(desktopAnswered, stored || 0) < MINUTE;
      reply({ desktop, desk: desktopNow, running: !!all, rewriter: !!all?.some((m) => /nitpicky-rewriter/i.test(m.id)), browserRewriter: own?.size ?? null });
    })().catch(() => reply({ running: false, desk: { present: false } }));
    return true;
  }
  if (message.type === "nitpicky-rewrite") {
    // Our rewriter, with the raw prompt it was trained on. Its decoding (writing-tools.js) needs three
    // routes and the model's id: /completion (streamed for the same 30-second worker limit, tokens kept for the banlist),
    // /tokenize and /detokenize, and /apply-template for a person's own model; "info" says which rewriter is loaded. Nothing else can be asked here.
    const route = message.route || "/completion";
    if (!["/completion", "/tokenize", "/detokenize", "/apply-template", "info"].includes(route)) { reply({ error: true }); return; }
    findRewriter().then(async ({ model, own }) => {
      if (!model && !own) return reply({ missing: true });
      if (route === "info") return reply({ json: { model: model ? model.id : own.file } });
      // The page that asked hears the words come, for its progress; once it no longer wants them (Stop) the request ends, and the computer is free again.
      const stop = new AbortController(), tab = sender.tab?.id, listens = tab !== undefined && message.id;
      const wrote = (n) => { if (listens) chrome.tabs.sendMessage(tab, { type: "nitpicky-rewrite-words", id: message.id, n }, { frameId: sender.frameId }).then((r) => { if (r?.go === false) stop.abort(); }).catch(() => {}); };
      if (!model) return reply({ json: await askBrowserRewriter(own, route, message.body, wrote, stop.signal) });
      const body = JSON.stringify({ ...message.body, model: model.id, ...(route === "/completion" ? { stream: true } : {}) });
      const response = await fetch(`${SERVER}${route}`, { method: "POST", headers: { "Content-Type": "application/json" }, body, signal: stop.signal });
      if (!response.ok) throw new Error(String(response.status));
      reply({ json: route === "/completion" ? await readCompletion(response, wrote) : await response.json() });
    }).catch((error) => reply({ error: true, cantStart: error?.cantStart === true }));
    return true;
  }
  if (message.type === "nitpicky-word") {
    // Checked here too: nothing goes out unless this is turned on, and then only a dictionary title.
    chrome.storage.local.get({ wordLookup: false }).then(async ({ wordLookup }) => {
      if (!wordLookup || !NitpickyTools.isDictionaryTitle(message.title)) throw new Error("not allowed");
      const response = await fetch(NitpickyTools.definitionUrl(message.title));
      if (response.status === 404) return reply({ definitions: null });
      if (!response.ok) throw new Error(String(response.status));
      const source = await fetch(NitpickyTools.wikitextUrl(message.title)).then((r) => r.json()).catch(() => null);
      reply({ definitions: await response.json(), wikitext: source?.parse?.wikitext });
    }).catch(() => reply({ error: true }));
    return true;
  }
  if (message.type === "nitpicky-offers") {
    // The word card's synonyms and opposites (writing-tools.js withOffers). The list is bundled: nothing goes out.
    chrome.storage.local.get({ wordLookup: false }).then(async ({ wordLookup }) => {
      if (!wordLookup) throw new Error("not allowed");
      wordList ||= Promise.all(["word-list.json", "word-labels.json"].map((file) => fetch(chrome.runtime.getURL(file)).then((r) => r.json())))
        .then(([list, labels]) => ({ ...list, labels }));
      reply({ entry: NitpickyTools.withOffers(await wordList, message.typed, message.entry) });
    }).catch(() => { wordList = undefined; reply({ error: true }); });
    return true;
  }
  if (message.type === "nitpicky-sources") {
    // Checked here too, so nothing can reach Crossref unless the writer turned this on.
    chrome.storage.local.get({ citations: false }).then(async ({ citations }) => {
      if (!citations) throw new Error("source lookups are off");
      const response = await fetch(NitpickyTools.sourcesUrl(message.text));
      if (!response.ok) throw new Error(String(response.status));
      reply({ result: await response.json() });
    }).catch(() => reply({ error: true }));
    return true;
  }
});
