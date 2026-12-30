// The rewriter in this browser: llama.cpp's WebAssembly and WebGPU build (wllama, in public/wllama from setup-grammar.mjs) with the model file from the
// browser's own storage. background.js asks it what it would ask the desktop app's server, when there is none: one request a port, and closing the port
// stops that request. The model loads at the first request and leaves the memory after a few quiet minutes.
globalThis.NitpickyRewriter = (() => {
  const IDLE = 5 * 60_000, BEAT = 1_000;
  const NO_GPU = "rewriter-no-gpu";  // localStorage: the version that found this computer's graphics card unusable for it
  const SLOTS = 4;  // best of 4 asks for its tries together
  let loaded = null, using = 0, writing = 0, timer, emptied;  // loaded: { file, engine: a promise of it }

  const version = fetch("manifest.json").then((r) => r.json()).then((m) => m.version).catch(() => "?");  // this page has no getManifest
  async function modelFile({ size, file }) {
    const models = await (await navigator.storage.getDirectory()).getDirectoryHandle("models");
    return (await (await models.getDirectoryHandle(`rewriter-${size}`)).getFileHandle(file)).getFile();
  }

  // One of the requests writing-tools.js makes of llama.cpp's server.
  async function answer(engine, route, body, wrote = () => {}, signal) {
    if (route === "/tokenize") return { tokens: await engine.tokenize(body.content, { addSpecial: false }) };
    if (route === "/detokenize") return { content: await engine.detokenize(body.tokens) };
    if (route !== "/completion") throw new Error(`no ${route} here`);
    const { n_predict, ...ask } = body;
    let content = "";
    for await (const part of await engine.createCompletion({ ...ask, max_tokens: n_predict, stream: true, abortSignal: signal })) {
      const text = part.choices[0]?.text ?? "";
      content += text;
      if (text) wrote(text.length);
    }
    return { content, tokens: body.return_tokens ? await engine.tokenize(content, { addSpecial: false }) : [] };  // it doesn't give the tokens it wrote
  }

  // Some graphics drivers give wrong numbers without an error. One easy sentence shows it: most of its words must come back.
  const SENTENCE = "The kitchen window was open all night and the rain came in.";
  async function writesSense(engine, file) {
    const { text } = await NitpickyTools.rewriteWithModel(SENTENCE, () => false, null, { mode: "retry", post: async (route, body) => (route === "info" ? { model: file } : answer(engine, route, body)) });
    const words = new Set(text.toLowerCase().match(/[a-z]+/g));
    return SENTENCE.toLowerCase().match(/[a-z]+/g).filter((w) => words.has(w)).length >= 6;
  }

  // Graphics built into an Intel processor is no faster at this than the processor itself, starts later and takes more memory.
  async function graphicsCard() {
    const info = (await navigator.gpu?.requestAdapter({ powerPreference: "high-performance" }).catch(() => null))?.info;
    return !!info && !info.isFallbackAdapter && !(info.vendor === "intel" && !/hpg/.test(info.architecture));
  }

  async function open(model) {
    const { Wllama } = await import(chrome.runtime.getURL("wllama/wllama.js"));
    const data = await modelFile(model), cores = navigator.hardwareConcurrency || 2;
    const start = async (gpu) => {
      const engine = new Wllama({ default: chrome.runtime.getURL("wllama/wllama.wasm") }, { suppressNativeLog: true });
      try {
        await engine.loadModel([data], { n_ctx: 8192, n_parallel: SLOTS, n_ctx_checkpoints: 0, cache_idle_slots: false, n_threads: Math.max(1, Math.min(8, Math.ceil(cores / 2))), ...(gpu ? {} : { n_gpu_layers: 0 }) });
        if (gpu && !(await writesSense(engine, model.file))) throw new Error("the graphics card's answers are wrong");
        return engine;
      } catch (error) {
        await engine.exit().catch(() => {});
        throw error;
      }
    };
    if (localStorage.getItem(NO_GPU) !== await version && (await graphicsCard())) {
      try { return await start(true); } catch (error) { console.warn("The rewriter runs on the processor:", error); localStorage.setItem(NO_GPU, await version); }
    }
    return start(false);
  }

  async function unload() {
    clearTimeout(timer);
    const old = loaded;
    loaded = null;
    await old?.engine.then((engine) => engine.exit()).catch(() => {});
  }

  // llama.cpp would keep a copy of every finished text in memory, up to 8 GB, and wllama can't turn that off. A slot has nothing to copy once it is
  // empty, and restoring a slot from an empty file fails and leaves it empty.
  const emptySlots = (engine) => Promise.all(Array.from({ length: SLOTS }, (_, slot) => engine.restoreSlotState(new Uint8Array(0), slot).catch(() => {})));

  function engineFor(model) {
    if (loaded && loaded.file !== model.file && using === 1) void unload();  // the other rewriter was picked; one still in use finishes first
    if (!loaded) {
      const mine = loaded = { file: model.file, ready: false, engine: open(model).catch((error) => { throw Object.assign(new Error(String(error?.message ?? error)), { cantStart: true }); }) };
      mine.engine.then(() => { mine.ready = true; }, () => { if (loaded === mine) loaded = null; });  // the next rewrite can try again
    }
    return loaded.engine;
  }

  async function ask({ model, route, body }, wrote, signal) {
    const writes = route === "/completion";
    clearTimeout(timer);
    using++;
    try {
      const engine = await engineFor(model);
      if (writes && !writing++) emptied = emptySlots(engine);
      try {
        if (writes) await emptied;
        signal.throwIfAborted();
        return await answer(engine, route, body, wrote, signal);
      } catch (error) {
        if (!signal.aborted) void unload();  // a graphics card that was reset, or memory that ran out: the next request starts afresh
        throw error;
      } finally { if (writes) writing--; }
    } finally {
      if (!--using) timer = setTimeout(unload, IDLE);
    }
  }

  chrome.runtime.onConnect?.addListener((port) => {
    if (port.name !== "nitpicky-rewriter") return;
    const stop = new AbortController();
    let beat, count = 0, at = 0;
    port.onDisconnect.addListener(() => { clearInterval(beat); stop.abort(); });
    port.onMessage.addListener(async (message) => {
      const tell = (reply) => { if (!stop.signal.aborted) port.postMessage(reply); };
      // The worker that asked stays awake, and hears Stop, while no words come. -1: the model is still loading.
      const beatNow = () => tell({ wrote: loaded?.ready ? 0 : -1 });
      beat = setInterval(beatNow, BEAT);
      beatNow();
      try {
        const json = await ask(message, (n) => { count += n; if (Date.now() - at >= 300) { tell({ wrote: count }); count = 0; at = Date.now(); } }, stop.signal);
        tell({ json });
      } catch (error) {
        if (!stop.signal.aborted) console.warn("The rewriter failed:", error);
        tell({ error: String(error?.message ?? error), cantStart: error?.cantStart === true });
      } finally { clearInterval(beat); }
    });
  });

  return { unload };
})();
