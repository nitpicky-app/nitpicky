// The speed test (0.3 s of timed work; the rest of its wall time, a second or two, is starting two WASM runtimes): the compute work is the desktop app's graph (bench-matmul.onnx, one [128, 768] x [768, 768]
// MatMul, scripts/make_bench_graph.py) run through ONNX Runtime Web on WASM, once on one thread and once on the grammar engine's own
// thread count; the memory part is four copies of a 256 MB buffer. Returns { single, multi, memGbps }: higher is faster (lib/speed.ts).
// Runs in the offscreen page, or in speed-test.html (the page runner), never in a page of the writer's. Nothing leaves the computer.
(() => {
  // Two buffers of 128 MB, 8 copies: the same gigabyte moved as the desktop's 4 x 256 MB, with half the memory held (on this computer 256 MB and 128 MB
  // buffers both read 12-13.5 GB/s; 64 MB read 3-5 % higher and 32 MB 13 %, as the cache starts to help).
  const RUN_MS = 150, COPY_BYTES = 128 * 2 ** 20, COPIES = 8;
  const url = (path) => (globalThis.chrome?.runtime?.getURL ? chrome.runtime.getURL(path) : new URL(path, location.href).href);
  // The grammar engine's setting (grammar-engine.js): the same thread count the models run on.
  const modelThreads = () => Math.max(1, Math.min(4, navigator.hardwareConcurrency || 1));

  // Each thread count gets its own runtime instance: ONNX Runtime Web reads numThreads once, when its WASM starts.
  async function matmulsPerSecond(threads, graph) {
    const ort = await import(`${url("grammar/ort.wasm.min.mjs")}?instance=speed${threads}`);
    ort.env.wasm.wasmPaths = url("grammar/");
    ort.env.wasm.numThreads = threads;
    const session = await ort.InferenceSession.create(graph, { executionProviders: ["wasm"], graphOptimizationLevel: "all" });
    const fill = (n, m) => Float32Array.from({ length: n }, (_, i) => (i % m) * 0.01);
    const feeds = { a: new ort.Tensor("float32", fill(128 * 768, 17), [128, 768]), b: new ort.Tensor("float32", fill(768 * 768, 13), [768, 768]) };
    await session.run(feeds);  // warm-up: the first run allocates
    const start = performance.now();
    let runs = 0;
    while (performance.now() - start < RUN_MS) { await session.run(feeds); runs++; }
    const seconds = (performance.now() - start) / 1000;
    await session.release?.();
    return runs / seconds;
  }

  // Copy speed in GB/s, as the desktop counts it.
  function copyGbps() {
    const from = new Uint8Array(COPY_BYTES).fill(1), to = new Uint8Array(COPY_BYTES).fill(2);
    const start = performance.now();
    for (let i = 0; i < COPIES; i++) to.set(from);
    return (COPIES * COPY_BYTES) / ((performance.now() - start) / 1000) / 1e9;
  }

  async function run() {
    const graph = new Uint8Array(await (await fetch(url("bench-matmul.onnx"))).arrayBuffer());
    const single = await matmulsPerSecond(1, graph);
    const multi = await matmulsPerSecond(modelThreads(), graph);
    return { single, multi, memGbps: copyGbps() };
  }

  // The machine as a browser knows it, without the desktop app: thread count, processor name and cores (chrome.system.cpu, which
  // Firefox lacks) and RAM (chrome.system.memory). Clock speed and memory type are not visible to a browser: they stay null.
  async function browserMachine() {
    const cpu = await chrome.system?.cpu?.getInfo?.().catch(() => null);
    const memory = await chrome.system?.memory?.getInfo?.().catch(() => null);
    return {
      cpu: cpu?.modelName || null, cores: null, threads: cpu?.numOfProcessors || navigator.hardwareConcurrency || 1, baseMhz: null,
      ramGb: memory?.capacity ? Math.round((memory.capacity / 2 ** 30) * 10) / 10 : null, memType: null, memMhz: null,
    };
  }

  // The newest 20 checks' seconds a sentence for one model (lib/speed.ts addTiming); a value that isn't a positive number is dropped.
  const addTiming = (list, seconds) => {
    const kept = Array.isArray(list) ? list : [];
    return Number.isFinite(seconds) && seconds > 0 ? [...kept, Math.round(seconds * 1e4) / 1e4].slice(-20) : kept;
  };

  // The grammar checks in flight in this page (offscreen.js wraps each in watch()): the test, which holds 256 MB and starts two more WASM runtimes,
  // waits for them to be over rather than slow a writer's sentence.
  let inFlight = 0;
  const busy = () => inFlight > 0;
  function watch(promise) {
    inFlight++;
    const over = () => { inFlight--; };
    promise.then(over, over);
    return promise;
  }

  // Waits until isBusy() has been false for quietMs running; false when that doesn't happen within limitMs (the caller skips the test).
  async function whenQuiet(isBusy, { limitMs = 10000, quietMs = 1000, stepMs = 100, now = Date.now, sleep = (ms) => new Promise((r) => setTimeout(r, ms)) } = {}) {
    const start = now();
    let quietSince = null;
    while (now() - start < limitMs) {
      if (isBusy()) quietSince = null;
      else {
        quietSince ??= now();
        if (now() - quietSince >= quietMs) return true;
      }
      await sleep(stepMs);
    }
    return false;
  }

  // The test in a frame of its own (speed-test.html?run), taken away when it answers: the page that holds the grammar engine never holds the copy
  // buffers or the two extra WASM runtimes, which go with the frame.
  function runIsolated(limitMs = 60000) {
    return new Promise((resolve, reject) => {
      const frame = document.createElement("iframe");
      frame.style.display = "none";
      const end = (settle, value) => { removeEventListener("message", heard); clearTimeout(timer); frame.remove(); settle(value); };
      const heard = (e) => {
        const got = e.source === frame.contentWindow && e.data?.nitpickySpeed;
        if (got) got.error ? end(reject, new Error(got.error)) : end(resolve, got.bench);
      };
      const timer = setTimeout(() => end(reject, new Error("the speed test took too long")), limitMs);
      addEventListener("message", heard);
      frame.src = url("speed-test.html?run");
      document.body.append(frame);
    });
  }

  // Inside that frame: run, tell the page that opened it, nothing else.
  if (typeof location !== "undefined" && location.search === "?run" && globalThis.parent !== globalThis) {
    run().then((bench) => parent.postMessage({ nitpickySpeed: { bench } }, "*"), (error) => parent.postMessage({ nitpickySpeed: { error: String(error) } }, "*"));
  }

  globalThis.NitpickySpeed = { run, runIsolated, browserMachine, modelThreads, addTiming, watch, busy, whenQuiet, COPY_BYTES, COPIES };
})();
