// The voice window's engine logic (ui/voiceEngine.ts), a port of the extension's offscreen.js `say`, run on fake
// seams: the order of states, newest-ask-wins. The real voice and the hidden window are on
// the manual list. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { VOICE_STATUS } from "../ui/extras.ts";
import { buttonLabel, buttonText, reading, SAID } from "../ui/voiceView.ts";
import { createVoice } from "../ui/voiceEngine.ts";

/// Fakes that log what happens. `gate` holds a clip's generation until released.
function rig(over = {}) {
  const log = [];
  const seams = {
    pieces: (text) => text.split(".").map((p) => p.trim()).filter(Boolean),
    load: async () => ({ id: "tts" }),
    generate: async (tts, piece, voice) => { log.push(`generate ${piece} (${voice})`); return `blob:${piece}`; },
    play: async (url, speed) => { log.push(`play ${url} at ${speed}`); },
    stopAudio: () => log.push("stopAudio"),
    report: (state) => log.push(`state ${state}`),
    ...over,
  };
  return { log, voice: createVoice(seams) };
}

test("a reading goes loading, speaking, then idle, piece by piece, with the voice setting", async () => {
  const { log, voice } = rig();
  await voice.say({ text: "One. Two.", voice: "george", speed: 1.3 });
  const of = (prefix) => log.filter((l) => l.startsWith(prefix));
  assert.equal(log[0], "stopAudio", "a new reading stops what was playing");
  assert.deepEqual(of("state"), ["state loading", "state speaking", "state speaking", "state idle"]);
  assert.deepEqual(of("generate"), ["generate One (george)", "generate Two (george)"], "each piece in the voice chosen, in order");
  assert.deepEqual(of("play"), ["play blob:One at 1.3", "play blob:Two at 1.3"], "played at the reading speed chosen");
});

test("nothing to read says nothing", async () => {
  const { log, voice } = rig();
  await voice.say({ text: " . ", voice: "alba" });
  assert.deepEqual(log.filter((l) => l.startsWith("state")), []);
});

test("an engine that can't load, or a sound that can't play, is 'failed'", async () => {
  let r = rig({ load: async () => { throw new Error("offline"); } });
  await r.voice.say({ text: "Hi.", voice: "alba" });
  assert.deepEqual(r.log.filter((l) => l.startsWith("state")), ["state loading", "state failed"]);
  r = rig({ play: async () => { throw new Error("no audio"); } });
  await r.voice.say({ text: "Hi.", voice: "alba" });
  assert.deepEqual(r.log.filter((l) => l.startsWith("state")), ["state loading", "state speaking", "state failed"]);
});

test("a piece still being made when the reading stops is told so, and plays nothing", async () => {
  let release, told;
  const held = new Promise((r) => { release = r; });
  const { log, voice } = rig({ generate: async (tts, piece, name, stopped) => { await held; told = stopped(); return told ? null : "blob"; } });
  const said = voice.say({ text: "One.", voice: "alba" });
  await new Promise((r) => setTimeout(r, 5));
  voice.stop();
  release();
  await said;
  assert.equal(told, true);
  assert.deepEqual(log.filter((l) => l.startsWith("play")), []);
});

test("a newer reading replaces the one in progress: the old one stops and never reports", async () => {
  let release;
  const held = new Promise((r) => { release = r; });
  const log = [];
  const voice = createVoice({
    pieces: (t) => [t],
    load: async () => ({}),
    generate: async (_, piece) => { if (piece === "old") await held; return `blob:${piece}`; },
    play: async (url) => { log.push(`play ${url}`); },
    stopAudio: () => {},
    report: (s) => log.push(`state ${s}`),
  });
  const first = voice.say({ text: "old", voice: "alba" });
  await voice.say({ text: "new", voice: "alba" });
  release();
  await first;
  assert.deepEqual(log, ["state loading", "state loading", "state speaking", "play blob:new", "state idle"], "the old reading played nothing and said nothing more");
});

test("stop ends the reading at once and reports idle", async () => {
  const { log, voice } = rig();
  voice.stop();
  assert.deepEqual(log, ["stopAudio", "state idle"]);
});

test("generation stays one piece ahead of playback, never further", async () => {
  const log = [];
  let release;
  const held = new Promise((r) => { release = r; });
  const voice = createVoice({
    pieces: () => ["A", "B", "C", "D"],
    load: async () => ({}),
    generate: async (_, piece) => { log.push(`gen ${piece}`); return `u${piece}`; },
    play: async (url) => { log.push(`play ${url}`); if (url === "uA") await held; },
    stopAudio: () => {},
    report: () => {},
  });
  const done = voice.say({ text: "x", voice: "alba", speed: 1 });
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(log, ["gen A", "gen B", "play uA"], "while A plays, B is made and C is not");
  release();
  await done;
  assert.deepEqual(log, ["gen A", "gen B", "play uA", "gen C", "play uB", "gen D", "play uC", "play uD"]);
});

test("warming loads the engine and says nothing; a failed warm-up is not an error", async () => {
  const log = [];
  const voice = createVoice({ pieces: (t) => [t], load: async () => (log.push("load"), {}), generate: async () => "u", play: async () => {}, stopAudio: () => {}, report: (s) => log.push(s) });
  await voice.warm();
  assert.deepEqual(log, ["load"]);
  const broken = createVoice({ pieces: (t) => [t], load: async () => { throw new Error("offline"); }, generate: async () => "u", play: async () => {}, stopAudio: () => {}, report: (s) => log.push(s) });
  await broken.warm();
  assert.deepEqual(log, ["load"], "nothing reported: the first real ask reports the failure");
});

test("the engine is the extension's, and everything it loads from the app itself is in the build", () => {
  const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  const page = read("../ui/voice.ts"), build = read("../vite.config.ts"), offscreen = read("../../../extension/public/offscreen.js");
  assert.match(page, /extension\/public\/pocket-tts\.js/);
  for (const file of ["pocket-worker.js", "pocket-tts-main.onnx"]) assert.ok(page.includes(file) && build.includes(file) && offscreen.includes(file), file);
  const engine = read("../../../extension/public/pocket-tts.js"), csp = read("../src-tauri/tauri.conf.json");
  assert.ok(engine.includes("https://huggingface.co/") && csp.includes("https://huggingface.co https://*.huggingface.co https://*.hf.co"), "the model's address is one the app may reach");
});

test("the panel says nothing of an idle voice, and why a voice failed", () => {
  assert.match(VOICE_STATUS.failed, /^Couldn't load the voice/);
  assert.equal(VOICE_STATUS.idle, "");
});

test("the button says loading, then reading, and a click while either stops; a screen reader hears each change in a few words", () => {
  assert.deepEqual(["idle", "loading", "speaking", "failed"].map(buttonText), ["Read aloud", "Loading voice", "Reading", "Read aloud"]);
  assert.deepEqual(["idle", "loading", "speaking", "missing"].map(buttonLabel), ["Read aloud", "Stop reading", "Stop reading", "Read aloud"]);
  assert.deepEqual(["idle", "loading", "speaking", "failed", "missing"].map(reading), [false, true, true, false, false]);
  assert.deepEqual([SAID.loading, SAID.speaking, SAID.idle], ["Loading voice", "Reading", undefined], "nothing is said for the end of a reading");
});
