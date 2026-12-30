// Plays audio from a page of the extension's own, where a website's security rules can't block it, and where the
// models can run without slowing the page down.
const { speechPieces, createVoice } = globalThis.NitpickyTools;

let playing = null, engine = null;

function stopAudio() {
  if (!playing) return;
  playing.pause();
  playing = null;
}

function playUrl(url) {
  stopAudio();
  const audio = playing = new Audio(url);
  return { audio, started: audio.play() };
}

// Fetched first, because the settings that let the voice model use several threads also block outside audio otherwise.
// Commons' redirect to a file doesn't allow that kind of fetch, so this asks its API for the file's real address.
// One recording is fetched once per session, and can be fetched before it is asked for (the word card does, as it opens).
const recordings = new Map();
function recordingUrl(url) {
  if (!recordings.has(url)) {
    recordings.set(url, (async () => {
      const file = decodeURIComponent(url.split("/Special:FilePath/")[1]);
      const lookup = await fetch(`https://commons.wikimedia.org/w/api.php?action=query&format=json&prop=imageinfo&iiprop=url&origin=*&titles=${encodeURIComponent(`File:${file}`)}`);
      const pages = Object.values((await lookup.json()).query?.pages || {});
      const address = pages[0]?.imageinfo?.[0]?.url;
      if (!address?.startsWith("https://upload.wikimedia.org/")) throw new Error("no such recording");
      const response = await fetch(address);
      if (!response.ok) throw new Error(String(response.status));
      return URL.createObjectURL(await response.blob());
    })().catch((error) => { recordings.delete(url); throw error; }));  // a failure is tried again on the next ask
  }
  return recordings.get(url);
}

async function playRecording({ url, playback, tabId }) {
  const { audio, started } = playUrl(await recordingUrl(url));
  await started;
  audio.onended = audio.onpause = audio.onerror = () => {
    audio.onended = audio.onpause = audio.onerror = null;
    chrome.runtime.sendMessage({ type: "nitpicky-recording-ended", playback, tabId }).catch(() => {});
  };
}

const VOICE_THREADS = 2;  // more made it no quicker (voice-bench.mjs)
function loadEngine(voice, ahead = false) {
  engine ??= (async () => {
    const tts = await NitpickyPocket.remote({ worker: chrome.runtime.getURL("pocket-worker.js"), runtime: chrome.runtime.getURL("grammar/"),
      graph: chrome.runtime.getURL("pocket-tts-main.onnx"), threads: Math.min(VOICE_THREADS, navigator.hardwareConcurrency || 1) });
    // Loaded ahead of a click, the first sound is made here too, in the voice that will be asked for, so the first reading doesn't pay for the engine's start.
    if (ahead) await tts.speak("Hi.", voice).catch(() => {});
    return tts;
  })().catch((error) => {
    engine = null; // so a retry after a failed download can work
    throw error;
  });
  return engine;
}

const tell = (tabId, state) => chrome.runtime.sendMessage({ type: "nitpicky-voice-state", state, tabId }).catch(() => {});

function playToEnd(url, speed) {
  return new Promise((resolve, reject) => {
    const { audio, started } = playUrl(url);
    audio.playbackRate = speed || 1;  // the voice keeps its pitch
    const done = () => { URL.revokeObjectURL(url); resolve(); };
    audio.addEventListener("ended", done, { once: true });
    audio.addEventListener("pause", done, { once: true }); // stopped by the writer
    audio.addEventListener("error", reject, { once: true });
    started.catch(reject);
  });
}

// One reading at a time (writing-tools.js createVoice); the tab that asked is told how it goes.
let asker;
const reader = createVoice({
  pieces: speechPieces,
  load: loadEngine,
  generate: async (tts, piece, voice, stopped) => {
    const sound = await tts.speak(piece, voice, { stopped });
    return stopped() ? null : URL.createObjectURL(NitpickyPocket.wav(sound));
  },
  play: playToEnd,
  stopAudio,
  report: (state) => asker !== undefined && tell(asker, state),
});
function say({ text, voice, speed, tabId }) {
  asker = tabId;
  return reader.say({ text, voice, speed });
}

// The desktop app's 12B careful check, fetched here because it can take minutes (background.js checks the answer). Newest wins:
// a newer text aborts the call still out.
const CAREFUL_WAIT = 120_000;  // `server`: where background.js found the desktop
let carefulCall = null;
function careful({ server, text, breaks, rules, memory }, reply) {
  carefulCall?.abort();
  const call = carefulCall = new AbortController();
  fetch(`${server}/nitpicky/careful`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ text, breaks, ...(rules && Object.keys(rules).length ? { rules } : {}), ...(memory && typeof memory === "object" ? memory : {}) }), signal: AbortSignal.any([call.signal, AbortSignal.timeout(CAREFUL_WAIT)]) })
    .then(async (r) => reply({ status: r.status, body: await r.json().catch(() => null) }))
    .catch(() => reply({ status: 0, cancelled: call.signal.aborted }))
    .finally(() => { if (carefulCall === call) carefulCall = null; });
}

chrome.runtime.onMessage.addListener((message, _sender, reply) => {
  if (message.type === "nitpicky-offscreen-careful") {
    careful(message, reply);
    return true;
  }
  if (message.type === "nitpicky-offscreen-tag") {  // the grammar tagger (grammar-engine.js): one sentence, its corrected form
    globalThis.NitpickySpeed.watch(globalThis.NitpickyGrammar.correct(message.sentence, { thorough: message.thorough, doc: message.doc || [], caps: message.caps !== false, text: message.text, rules: message.rules, afterStop: message.afterStop === true })).then(reply).catch((error) => reply({ error: String(error) }));  // { content, flagged? }
    return true;
  }
  if (message.type === "nitpicky-offscreen-text-stage") {  // the whole-message text stage (text-stage.js): the merged text after it
    const trace = new globalThis.NitpickyLLM.Trace(message.merged);  // which rule made each change: the reply's `owners`
    let more = false;  // a long text, read a slice a call: ask again for the rest
    globalThis.NitpickySpeed.watch(globalThis.NitpickyGrammar.textStage(message.original, message.merged, { rules: message.rules, dialect: message.dialect, trace, onMore: () => { more = true; } })).then((merged) => reply({ merged, owners: trace.owners(), more })).catch((error) => reply({ error: String(error) }));
    return true;
  }
  if (message.type === "nitpicky-offscreen-speed-test") {  // the speed test (speed-test.js): three scores, for the speed estimate
    // Not while a check runs (it holds 256 MB and starts two more WASM runtimes): after the checks are over, or {busy: true} if they never are. In a frame of its
    // own, so nothing of it stays in this page.
    const speed = globalThis.NitpickySpeed;
    speed.whenQuiet(speed.busy).then((quiet) => quiet ? speed.runIsolated().then((bench) => reply({ bench })) : reply({ busy: true })).catch((error) => reply({ error: String(error) }));
    return true;
  }
  if (message.type === "nitpicky-offscreen-rewriter-off") {  // its model was removed from the browser
    void globalThis.NitpickyRewriter.unload();
    return;
  }
  if (message.type === "nitpicky-offscreen-play") {
    if (message.prefetch) { recordingUrl(message.url).then(() => reply({ ready: true }), () => reply({ ready: false })); return true; }
    reader.stop();  // a recording replaces a reading; its report would only say idle
    playRecording(message).then(() => reply({ played: true })).catch(() => reply({ played: false }));
    return true;
  }
  if (message.type === "nitpicky-offscreen-voice") {
    if (message.action === "say") say(message);
    else if (message.action === "warm") reader.warm(message.voice);  // Read aloud is on and a text box is in use: the engine loads before the first click
    else {
      asker = message.tabId;
      reader.stop();
    }
  }
});
