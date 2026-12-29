// The offscreen side. The recording session (createSession: the microphone's audio, the live words, the release), its two backends (the desktop app's
// /nitpicky/dictate routes, or the speech model in this browser: speech-engine.js), the microphone and the messages from the service worker.
// Audio stays in memory and is dropped when the dictation ends; nothing is saved or sent anywhere but the desktop app on this computer.
//   Messages (background.js -> here): { type: "nitpicky-offscreen-dictate", action: "start" | "stop" | "cancel", server, tabId, id, where, live, level, mic, model, fixes, rules, dialect }
//   Events (here -> background.js -> the tab): { type: "nitpicky-dictation-event", tabId, id, state, ... }   (id: the dictation's, the tab ignores another's)
//     state: listening { level, seconds, settled?, guessing? }, writing, result { text, level }, nothing, error { message, missing? }, cancelled
globalThis.NitpickyDictate = (() => {
  const S = globalThis.NitpickySpeech, { RATE, pieces, liveCut, Live, levelOf } = S;
  const SLOW_MS = 3000, MAX_MS = 120_000, MIN_PASS = RATE / 2, MAX_SAMPLES = MAX_MS / 1000 * RATE;
  const hasWords = (text) => /[\p{L}\p{N}]/u.test(text);  // "Hmm." cleaned to "." is nothing, not a typed full stop

  // A growing buffer of 16 kHz mono samples.
  const buffer = () => {
    let data = new Float32Array(RATE * 10), length = 0;
    return {
      push(chunk) {
        if (length + chunk.length > data.length) { const next = new Float32Array(Math.max(data.length * 2, length + chunk.length)); next.set(data.subarray(0, length)); data = next; }
        data.set(chunk, length);
        length += chunk.length;
      },
      get length() { return length; },
      since: (from) => data.slice(from, length),
      all: () => data.slice(0, length),
      drop() { data = new Float32Array(0); length = 0; },
    };
  };

  // recorder.start(onChunk) -> { stop() }: the microphone, or a stand-in. pass(pcm) -> text, or undefined to skip (the model is still loading): one live pass over
  // the current piece. finish(pcm, level) -> the cleaned text of the whole recording. emit(event). The next pass starts only when the last is done, so a slow
  // computer updates less often and nothing queues; a pass over 3 s ends the live words for this dictation.
  function createSession({ recorder, pass, finish, emit, live = "bar", level = "b", tickMs = 50, now = () => performance.now() }) {
    const audio = buffer(), words = new Live();
    let handle = null, timer = 0, busy = null, begun = 0, pieceStart = 0, shown = null, liveOff = false, over = false, current = null;

    const startPass = () => {
      const piece = audio.since(pieceStart);
      if (piece.length < MIN_PASS) return;
      if (!pieces(piece).length) return;  // quiet: nothing to read
      const ended = liveCut(piece);  // 1.5 s of quiet ends the piece; cut at every short pause, each bit was read alone ("So. hello. good morning.")
      const began = now();
      busy = (async () => {
        try {
          const text = await pass(ended ? piece.subarray(ended[0], ended[1]) : piece);
          if (over || text === undefined) return;
          if (ended) pieceStart += ended[1];
          if (now() - began > SLOW_MS) { liveOff = true; shown = null; }  // a slow pass ends the live words, at a pause cut too
          else shown = ended ? words.cut(text) : words.update(text);
        } catch { /* a failed pass only skips this update; the release tells the writer if the model is broken */ }
        finally { busy = null; }
      })();
    };

    const tick = () => {
      if (over) return;
      if (now() - begun >= MAX_MS) { stop(); return; }
      if (!busy && !liveOff) startPass();
      const event = { state: "listening", level: levelOf(audio.since(Math.max(0, audio.length - RATE / 20))), seconds: (now() - begun) / 1000 };
      if (shown && !liveOff) { event.settled = shown[0]; event.guessing = shown[1]; }
      if (liveOff) event.liveOff = true;  // the bar says why no words show
      emit(event);
    };

    async function end() {
      over = true;
      clearInterval(timer);
      handle?.stop();
      handle = null;
    }

    async function start() {
      begun = now();
      try {
        const opened = await recorder.start((chunk) => { if (!over) audio.push(chunk); });
        if (over) { opened?.stop(); return; }  // a stop or Escape came while the microphone was opening: let it go at once, listen to nothing
        handle = opened;
      } catch (error) {
        if (over) return;
        over = true;
        const why = error?.name === "NotAllowedError" || error?.name === "SecurityError" ? "The microphone isn't allowed yet. Turn it on in Nitpicky's setup page (the Dictation step)."
          : error?.name === "NotFoundError" ? "No microphone was found." : "Couldn't open the microphone.";
        emit({ state: "error", message: why, mic: true });
        return;
      }
      begun = now();
      emit({ state: "listening", level: 0, seconds: 0 });
      timer = setInterval(tick, tickMs);
    }

    // The key came up (or the mic button again): the whole recording is read once, and the text comes back as the result.
    current = null;
    async function stop() {
      if (over) return current;
      current = (async () => {
        await end();
        if (busy) await Promise.race([busy, new Promise((r) => setTimeout(r, SLOW_MS + 1000))]);  // the pass in flight finishes first: the model reads one thing at a time
        const all = audio.all(), pcm = all.length > MAX_SAMPLES ? all.subarray(0, MAX_SAMPLES) : all;  // at most the two minutes the desktop accepts
        audio.drop();
        if (!pieces(pcm).length) { emit({ state: "nothing" }); return; }  // a muted mic or the wrong device: nothing is sent
        emit({ state: "writing" });
        try {
          const text = (await finish(pcm, level)).trim();
          emit(hasWords(text) ? { state: "result", text, level } : { state: "nothing" });
        } catch (error) {
          emit({ state: "error", message: String(error?.message || "Dictation didn't work.") });
        }
      })();
      return current;
    }

    // Escape: nothing is written.
    async function cancel() {
      if (over) return;
      await end();
      audio.drop();
      emit({ state: "cancelled" });
    }

    return { start, stop, cancel, live, level };
  }

  // ------------------------------------------------------------------------------------------------------------------------------ the microphone

  // The microphone as 16 kHz mono chunks (an AudioContext at that rate does the resampling; the worklet hands the samples over in 50 ms blocks).
  const micRecorder = (deviceId) => ({
    async start(onChunk) {
      const wanted = deviceId && deviceId !== "default" ? { deviceId: { exact: deviceId } } : {};
      const options = { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true };
      const stream = await navigator.mediaDevices.getUserMedia({ audio: { ...options, ...wanted } }).catch((error) => {
        if (error?.name === "OverconstrainedError") return navigator.mediaDevices.getUserMedia({ audio: options });  // the chosen device is gone: the default one
        throw error;
      });
      const context = new AudioContext({ sampleRate: RATE });
      try {
        await context.audioWorklet.addModule(chrome.runtime.getURL("dictation-capture.js"));
      } catch (error) {
        stream.getTracks().forEach((t) => t.stop());
        context.close();
        throw error;
      }
      const source = context.createMediaStreamSource(stream), node = new AudioWorkletNode(context, "nitpicky-capture");
      node.port.onmessage = (event) => onChunk(event.data);
      source.connect(node);  // not on to the speakers
      return { stop() { node.port.onmessage = null; source.disconnect(); stream.getTracks().forEach((t) => t.stop()); context.close(); } };
    },
  });

  // ------------------------------------------------------------------------------------------------------------------------------ the backends

  const WHY = { 409: "Dictation is off in the desktop app.", 503: "The desktop app's speech model isn't ready yet.", 413: "That recording is too long for the desktop app." };
  async function deskPost(server, route, body, wait) {
    let response;
    try {
      response = await fetch(`${server}/nitpicky/${route}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body), signal: AbortSignal.timeout(wait) });
    } catch {
      throw new Error("The desktop app didn't answer.");
    }
    if (!response.ok) throw new Error(WHY[response.status] || "The desktop app couldn't read that.");
    return response.json();
  }

  // The desktop's speech model and clean-up: /nitpicky/dictate-live for a pass (the words so far, joined), /nitpicky/dictate for the whole recording at a level.
  const desktopBackend = (server, fixes) => ({  // `server`: where background.js found the desktop
    pass: async (pcm) => { const r = await deskPost(server, "dictate-live", { pcm: S.pcmBase64(pcm) }, 8000); return `${r.settled || ""} ${r.guessing || ""}`.trim(); },
    finish: async (pcm, level) => { const r = await deskPost(server, "dictate", { pcm: S.pcmBase64(pcm), level, fixes }, 90_000); return typeof r.text === "string" ? r.text : ""; },
  });

  async function modelFolder(id) {
    const root = await navigator.storage.getDirectory();
    return (await (await root.getDirectoryHandle("models")).getDirectoryHandle("speech")).getDirectoryHandle(id);
  }

  // The model files are in the browser's private storage, models/speech/<id>/ (added in the popup's Tools tab). Its own onnxruntime-web instance, so its 0.9 GB is not
  // counted against the grammar models' 4 GB.
  async function hasModel(id) {
    try {
      const folder = await modelFolder(id), files = globalThis.NitpickyDictationRoute.MODELS.find((m) => m.id === id)?.files || [];
      for (const name of files) await folder.getFileHandle(name);
      return true;
    } catch { return false; }
  }
  const engines = new Map();
  function loadEngine(id) {
    if (!engines.has(id)) {
      engines.set(id, (async () => {
        const ort = await import(`${chrome.runtime.getURL("grammar/ort.wasm.min.mjs")}?instance=speech`);
        ort.env.wasm.wasmPaths = chrome.runtime.getURL("grammar/");
        ort.env.wasm.numThreads = Math.max(1, Math.min(4, navigator.hardwareConcurrency || 1));
        const folder = await modelFolder(id), read = async (name) => (await folder.getFileHandle(name)).getFile();
        const [encoder, decoder, vocab] = await Promise.all([read("encoder.int8.onnx").then((f) => f.arrayBuffer()), read("decoder.int8.onnx").then((f) => f.arrayBuffer()), read("vocab.txt").then((f) => f.text())]);
        return S.create({ ort, encoder, decoder, vocab });
      })().catch((error) => { engines.delete(id); throw error; }));
    }
    return engines.get(id);
  }

  // Clean-up B's grammar step: the grammar model in this page, sentence by sentence, as its span edits with their rule ids (the clean-up keeps only spelling, punctuation,
  // capitals, agreement and verb form). None when the grammar model isn't added.
  const grammarEdits = (rules) => async (text) => {
    const G = globalThis.NitpickyGrammar, L = globalThis.NitpickyLLM, R = globalThis.NitpickyRules.normalize(rules), edits = [];
    for (const part of L.sentencesOf(text)) {
      const reply = await G.correct(part.text, { text, rules });
      const hyp = typeof reply === "string" ? reply : reply.content;
      for (const e of L.suggestions(part.text, hyp, R, reply.owners)) edits.push({ start: e.start + part.start, end: e.end + part.start, replacement: e.replacement, rule: e.rule });
    }
    return edits;
  };

  const browserBackend = (model, rules, dialect, fixes) => {
    const ready = loadEngine(model);
    ready.catch(() => {});
    let loaded = null;
    ready.then((e) => { loaded = e; }, () => {});
    return {
      pass: async (pcm) => (loaded ? loaded.transcribe(pcm) : undefined),  // still loading: this pass is skipped, and the recording goes on
      finish: async (pcm, level) => {
        const engine = await ready.catch(() => { throw new Error("The speech model didn't load. Check that it is added in Nitpicky's popup (Tools)."); });
        const heard = await S.transcribeLong(pcm, (p) => engine.transcribe(p));
        if (level === "a") return heard;
        const grammar = globalThis.NitpickyDictationRoute.fixesGrammar(level, fixes) && await globalThis.NitpickyGrammar?.load().then(() => grammarEdits(rules), () => null);  // no grammar model: the clean-up without its grammar step
        return globalThis.NitpickyDictation.clean(heard, "b", grammar, dialect);
      },
    };
  };

  // ------------------------------------------------------------------------------------------------------------------------------ the messages

  // The dictation under way (its session) and the one that is starting (before it has a session). Every message and event carries the dictation's id: a stop or
  // cancel of another id is ignored, and one that arrives while the start is still going (the model check, the microphone) is remembered and applied.
  let active = null, pending = null;
  // hooks: for tests, stand-ins for the microphone, the backend and the model check.
  async function handle(message, hooks = {}) {
    const tell = (event) => chrome.runtime.sendMessage({ type: "nitpicky-dictation-event", tabId: message.tabId, id: message.id, ...event }).catch(() => {});
    if (message.action === "cancel" || message.action === "stop") {
      if (active?.id === message.id) await active[message.action]();
      else if (pending?.id === message.id) pending.held = message.action === "cancel" || pending.held === "cancel" ? "cancel" : "stop";
      return { ok: true };
    }
    if (message.action !== "start") return { ok: false };
    const mine = pending = { id: message.id, held: null };
    // Ends the start when a stop or cancel came meanwhile: nothing is listened to, and nothing is typed.
    const heldAnswer = () => {
      if (!mine.held) return null;
      if (pending === mine) pending = null;
      tell({ state: mine.held === "cancel" ? "cancelled" : "nothing" });
      return { ok: true };
    };
    const old = active;
    active = null;
    await old?.cancel();
    if (heldAnswer()) return { ok: true };
    if (message.where === "browser" && !(await (hooks.hasModel || hasModel)(message.model))) {
      if (pending === mine) pending = null;
      tell({ state: "error", message: "No speech model is added yet. Add one in Nitpicky's popup (Tools, Dictation).", missing: true });
      return { ok: false };
    }
    if (heldAnswer()) return { ok: true };
    const backend = hooks.backend || (message.where === "desktop" ? desktopBackend(message.server, message.fixes) : browserBackend(message.model, message.rules, message.dialect, message.fixes));
    const session = active = createSession({ recorder: hooks.recorder || micRecorder(message.mic), live: message.live, level: message.level, emit: tell, ...backend });
    session.id = message.id;
    if (pending === mine) pending = null;
    await session.start();
    return { ok: true };
  }

  return { createSession, micRecorder, handle, hasModel };
})();
if (typeof chrome !== "undefined" && chrome.runtime?.onMessage && typeof document !== "undefined") {
  chrome.runtime.onMessage.addListener((message, _sender, reply) => {
    if (message.type !== "nitpicky-offscreen-dictate") return;
    globalThis.NitpickyDictate.handle(message).then(reply, () => reply({ ok: false }));
    return true;
  });
}
