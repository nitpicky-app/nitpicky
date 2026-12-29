// The recording session of the offscreen page (dictation.js), with a stand-in recorder and stand-in model passes. No browser, no microphone.
//   node extension/tests/engine/test-dictation-session.js
const assert = require("assert");
require("../../public/speech-engine.js");
require("../../public/dictation.js");
const { RATE } = globalThis.NitpickySpeech, { createSession } = globalThis.NitpickyDictate;

const tone = (seconds, amplitude = 0.3) => Float32Array.from({ length: Math.floor(seconds * RATE) }, (_, i) => amplitude * Math.sin(i * 0.09));
const quiet = (seconds) => new Float32Array(Math.floor(seconds * RATE));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (ok) => { for (let i = 0; i < 400 && !ok(); i++) await wait(5); return ok(); };

// A recorder the test feeds; `clock.t` is the session's time in ms, moved by the test.
function rig(options = {}) {
  const clock = { t: 0 }, events = [], finishes = [];
  let onChunk = null, stopped = false;
  const recorder = { start: async (f) => { onChunk = f; return { stop: () => { stopped = true; } }; } };
  const passes = [];
  const session = createSession({
    recorder, live: "bar", level: "b", tickMs: 2, now: () => clock.t,
    pass: async (pcm) => { passes.push(pcm.length); clock.t += options.passMs ?? 100; return (options.say ?? (() => "hello world"))(passes.length, pcm); },
    finish: async (pcm, level) => { finishes.push({ length: pcm.length, level }); if (options.failFinish) throw new Error(options.failFinish); return options.text ?? "Hello world."; },
    emit: (e) => events.push(e), ...options.session,
  });
  return { clock, events, finishes, passes, session, feed: (c) => onChunk(c), stopped: () => stopped };
}

(async () => {
  // listening: the first event comes at once, with a level and the clock; the wave's level follows the newest audio
  let r = rig();
  await r.session.start();
  assert.strictEqual(r.events[0].state, "listening");
  r.feed(tone(1));
  await until(() => r.events.some((e) => e.level > 0.5));
  assert(r.events.some((e) => e.state === "listening" && e.level > 0.5), "the level follows the sound");

  // live words: settled when two passes agree; a pass starts only when the last one is done
  const said = ["hello wor", "hello world how", "hello world how are"];
  r = rig({ say: (n) => said[Math.min(n, 3) - 1] });
  await r.session.start();
  r.feed(tone(1));
  await until(() => r.passes.length >= 3);
  await wait(20);
  const views = r.events.filter((e) => e.state === "listening" && e.settled !== undefined).map((e) => `${e.settled}|${e.guessing}`);
  assert(views.includes("|hello wor") && views.includes("hello|world how") && views.includes("hello world how|are"), views.join(" / "));
  assert(r.passes.every((n) => n >= RATE / 2), "a pass needs half a second of audio");

  // release: the whole recording goes to finish once; the cleaned text is the result; "writing" comes first
  r.feed(tone(1));
  await r.session.stop();
  assert.strictEqual(r.finishes.length, 1);
  assert.strictEqual(r.finishes[0].level, "b");
  assert(r.finishes[0].length >= 2 * RATE);
  const states = r.events.map((e) => e.state);
  assert(states.indexOf("writing") > -1 && states.indexOf("writing") < states.indexOf("result"), states.join());
  assert.strictEqual(r.events.at(-1).text, "Hello world.");
  assert(r.stopped(), "the microphone is released");

  // silence: nothing is sent to finish and the result is "nothing" (the bar says "Didn't hear anything.")
  r = rig();
  await r.session.start();
  r.feed(quiet(2));
  await r.session.stop();
  assert.strictEqual(r.finishes.length, 0, "no empty or silent audio is sent");
  assert.strictEqual(r.events.at(-1).state, "nothing");

  // a model that returns nothing for real speech: also "nothing", not an empty result
  r = rig({ text: "   " });
  await r.session.start();
  r.feed(tone(1));
  await r.session.stop();
  assert.strictEqual(r.events.at(-1).state, "nothing");

  // a slow pass (over 3 s) ends the live words, the events say so (the bar tells the writer), and the text still comes on release
  r = rig({ passMs: 3001 });
  await r.session.start();
  r.feed(tone(1));
  await until(() => r.passes.length >= 1);
  await wait(30);
  const after = r.events.slice(-3);
  assert(after.every((e) => e.state === "listening" && e.settled === undefined) && after.at(-1).liveOff === true, JSON.stringify(after));
  assert(!("liveOff" in r.events[0]), "not before the slow pass");
  const count = r.passes.length;
  r.feed(tone(1));
  await wait(40);
  assert.strictEqual(r.passes.length, count, "no more passes after a slow one");
  await r.session.stop();
  assert.strictEqual(r.events.at(-1).text, "Hello world.");

  // a pause cut (1.5 s of quiet; a short pause no longer cuts): the piece's last read is final and the next piece starts fresh (the pass sees only the new piece)
  r = rig({ say: (n) => (n === 1 ? "good morning" : "today") });
  await r.session.start();
  r.feed(join(tone(1), quiet(1.6)));
  await until(() => r.passes.length >= 1);
  await wait(20);
  r.feed(tone(1));
  await until(() => r.passes.length >= 2);
  await wait(20);
  assert(r.passes.at(-1) < 2.7 * RATE, `the next piece is only the new audio (the quiet after the cut and the new second): ${r.passes.at(-1)}`);
  const cutViews = r.events.filter((e) => e.settled !== undefined).map((e) => `${e.settled}|${e.guessing}`);
  assert(cutViews.includes("good morning|") && cutViews.includes("good morning|today"), cutViews.join(" / "));

  // Escape: the microphone stops, nothing is finished, and the event says cancelled
  r = rig();
  await r.session.start();
  r.feed(tone(1));
  await r.session.cancel();
  assert.strictEqual(r.finishes.length, 0);
  assert.strictEqual(r.events.at(-1).state, "cancelled");
  assert(r.stopped());

  // two minutes stops it by itself, as a release
  r = rig();
  await r.session.start();
  r.feed(tone(1));
  r.clock.t = 120_001;
  await until(() => r.finishes.length === 1);
  assert.strictEqual(r.finishes.length, 1, "the two-minute limit finishes the dictation");
  assert.strictEqual(r.events.at(-1).state, "result");

  // a failing model: the error says so, in words (no stack)
  r = rig({ failFinish: "the speech model didn't load" });
  await r.session.start();
  r.feed(tone(1));
  await r.session.stop();
  assert.strictEqual(r.events.at(-1).state, "error");
  assert(/didn't load/.test(r.events.at(-1).message));

  // a microphone that can't open: an error, no listening
  const events = [];
  const broken = createSession({ recorder: { start: async () => { throw Object.assign(new Error("Permission denied"), { name: "NotAllowedError" }); } }, emit: (e) => events.push(e), pass: async () => "", finish: async () => "" });
  await broken.start();
  assert.strictEqual(events.at(-1).state, "error");
  assert(/microphone/i.test(events.at(-1).message), events.at(-1).message);

  // ---- A stop or cancel while the microphone is still opening. The recorder here answers late, when the test lets it.
  const lateRig = (options = {}) => {
    const events = [], finishes = [];
    let release, onChunk = null, stoppedMic = false;
    const gate = new Promise((r) => { release = r; });
    const recorder = { start: async (f) => { onChunk = f; await gate; return { stop: () => { stoppedMic = true; } }; } };
    const session = createSession({ recorder, tickMs: 2, emit: (e) => events.push(e), pass: async () => "hello", finish: async (pcm) => { finishes.push(pcm.length); return "typed"; }, ...options });
    return { events, finishes, session, release, mic: () => stoppedMic, feed: (c) => onChunk?.(c) };
  };
  // cancel during start: the microphone that opens afterwards is stopped at once, nothing is listened to, and nothing is typed
  let l = lateRig();
  const starting = l.session.start();
  await wait(10);
  await l.session.cancel();
  l.release();
  await starting;
  await wait(30);
  assert(l.mic(), "the microphone that opened after the cancel is stopped");
  assert(!l.events.some((e) => e.state === "listening"), "no listening after the cancel: " + JSON.stringify(l.events));
  assert.strictEqual(l.events.at(-1).state, "cancelled");
  assert.strictEqual(l.finishes.length, 0, "nothing is written");
  // stop during start: nothing (no audio, no room sound typed), and the late microphone is stopped too
  l = lateRig();
  const starting2 = l.session.start();
  await wait(10);
  await l.session.stop();
  l.release();
  await starting2;
  l.feed(tone(1));
  await wait(30);
  assert(l.mic(), "the microphone that opened after the stop is stopped");
  assert.deepStrictEqual(l.events.map((e) => e.state), ["nothing"], JSON.stringify(l.events));
  assert.strictEqual(l.finishes.length, 0);

  // ---- Text with no letter or digit ("Hmm." cleaned to ".") is nothing
  r = rig({ text: "." });
  await r.session.start();
  r.feed(tone(1));
  await r.session.stop();
  assert.strictEqual(r.events.at(-1).state, "nothing", JSON.stringify(r.events.at(-1)));
  r = rig({ text: "Item 4." });
  await r.session.start();
  r.feed(tone(1));
  await r.session.stop();
  assert.strictEqual(r.events.at(-1).state, "result", "a number is text");

  // ---- The recording sent for the whole read is at most the two minutes (the service of the desktop refuses more than a little over)
  r = rig();
  await r.session.start();
  r.feed(tone(121));
  await r.session.stop();
  assert(r.finishes[0].length <= 120 * RATE, `trimmed to 120 s: ${r.finishes[0].length / RATE} s`);

  // ---- A slow pass at a pause cut ends the live words too
  r = rig({ say: () => "good morning", passMs: 3001 });
  await r.session.start();
  r.feed(join(tone(1), quiet(1.6)));
  await until(() => r.passes.length >= 1);
  await wait(30);
  assert(r.events.slice(-3).every((e) => e.state === "listening" && e.settled === undefined), "no live words after a slow cut: " + JSON.stringify(r.events.slice(-3)));
  const cutPasses = r.passes.length;
  r.feed(tone(1));
  await wait(40);
  assert.strictEqual(r.passes.length, cutPasses, "no more passes after a slow one");
  await r.session.cancel();

  // ---- Ids at the offscreen document's page. Every event carries the dictation's id, a stop or cancel of another id is ignored, and one that
  // arrives while the start is still going (the model check, the microphone) is remembered and applied.
  const sent = [];
  globalThis.chrome = { runtime: { sendMessage: async (m) => { sent.push(m); } } };
  const handleRig = (hooks = {}) => {
    let release;
    const gate = new Promise((r2) => { release = r2; }), mics = [];
    const recorder = { start: async () => { await gate; const mic = { stopped: false, stop() { mic.stopped = true; } }; mics.push(mic); return mic; } };
    return { release, mics, hooks: { recorder, backend: { pass: async () => "hi", finish: async () => "typed" }, hasModel: async () => true, ...hooks } };
  };
  const { handle } = globalThis.NitpickyDictate;
  let h = handleRig();
  sent.length = 0;
  const started = handle({ action: "start", id: "A", tabId: 7, where: "browser", model: "m", level: "b", live: "bar" }, h.hooks);
  await wait(10);
  await handle({ action: "cancel", id: "B", tabId: 7 }, h.hooks);  // another dictation's cancel: ignored
  await handle({ action: "cancel", id: "A", tabId: 7 }, h.hooks);  // this one's, while the microphone is opening
  h.release();
  await started;
  await wait(20);
  assert(h.mics.length === 1 && h.mics[0].stopped, "the cancel during the start stopped the microphone");
  assert(sent.every((m) => m.id === "A" && m.tabId === 7), "every event carries the id: " + JSON.stringify(sent));
  assert(!sent.some((m) => m.state === "listening" || m.state === "result"), JSON.stringify(sent));
  // a cancel that comes while the model check is still going (before any session exists)
  let slow;
  h = handleRig({ hasModel: () => new Promise((r2) => { slow = r2; }) });
  sent.length = 0;
  const started2 = handle({ action: "start", id: "C", tabId: 7, where: "browser", model: "m", level: "b", live: "bar" }, h.hooks);
  await wait(10);
  await handle({ action: "cancel", id: "C", tabId: 7 }, h.hooks);
  slow(true);
  h.release();
  await started2;
  await wait(20);
  assert(h.mics.every((m) => m.stopped), "no microphone is left on");
  assert(!sent.some((m) => m.state === "listening" || m.state === "result"), JSON.stringify(sent));
  assert.strictEqual(sent.at(-1).state, "cancelled");
  // a stop that comes during the start: nothing is typed
  h = handleRig();
  sent.length = 0;
  const started3 = handle({ action: "start", id: "D", tabId: 7, where: "browser", model: "m", level: "b", live: "bar" }, h.hooks);
  await wait(10);
  await handle({ action: "stop", id: "D", tabId: 7 }, h.hooks);
  h.release();
  await started3;
  await wait(20);
  assert(h.mics.every((m) => m.stopped) && !sent.some((m) => m.state === "result"), JSON.stringify(sent));

  // the desktop's route is told how the fixes arrive, with the level
  h = handleRig();
  sent.length = 0;
  const asked = [], realFetch = globalThis.fetch;
  globalThis.fetch = async (url, options) => { asked.push([url.split("/").pop(), JSON.parse(options.body)]); return { ok: true, json: async () => ({ text: "Hello world." }) }; };
  let hear = null;
  const recorder = { start: async (f) => { hear = f; return { stop() {} }; } };
  await handle({ action: "start", id: "E", tabId: 7, where: "desktop", level: "b", live: "bar", fixes: "suggest" }, { recorder });
  hear(tone(1));
  await handle({ action: "stop", id: "E", tabId: 7 });
  globalThis.fetch = realFetch;
  const whole = asked.find(([route]) => route === "dictate")[1];
  assert.deepStrictEqual([whole.level, whole.fixes], ["b", "suggest"]);
  assert.strictEqual(sent.at(-1).text, "Hello world.");

  console.log("test-dictation-session: all passed");
})().catch((error) => { console.error(error); process.exit(1); });

function join(...parts) { const out = new Float32Array(parts.reduce((n, p) => n + p.length, 0)); let at = 0; for (const p of parts) { out.set(p, at); at += p.length; } return out; }
