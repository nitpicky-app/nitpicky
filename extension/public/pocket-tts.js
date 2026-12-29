// Read aloud's engine: Kyutai's Pocket TTS (MIT code, CC BY 4.0 weights) in its 8-bit ONNX export, on the onnxruntime-web build the grammar model already
// uses. Loaded by the extension's offscreen page, by the desktop app's voice window and by node for test-pocket-tts.js. No phonemizer: the model reads text.
//   NitpickyPocket.create({ ort, file, graph, voice, threads }) -> { speak(text, voiceName, { onAudio, stopped, random }) -> Float32Array at 24 kHz, hear(voiceName) }
//     file(name) -> Promise<Uint8Array> of one of FILES; graph() -> the same of pocket-tts-main.onnx, whose weights are in FILES[3]; voice(name) -> Promise<ArrayBuffer> of a voice's .safetensors (the model's memory after hearing it)
//   NitpickyPocket.open({ ort, graph, threads }) -> the same, its files downloaded once and kept by the browser
//   NitpickyPocket.remote({ worker, runtime, graph, threads }) -> { speak(text, voiceName, { stopped }) }: open() in a worker, what both apps use
//   NitpickyPocket.wav(samples) -> Blob
globalThis.NitpickyPocket = (() => {
  // Lets whatever is waiting have its turn. A message, because timers are slowed down in a hidden window.
  const turn = () => new Promise((resolve) => { const { port1, port2 } = new MessageChannel(); port1.onmessage = () => { port1.close(); resolve(); }; port2.postMessage(0); });
  const RATE = 24000, LATENT = 32, WIDTH = 1024, MAX_FRAMES = 500;  // 12.5 frames a second
  const FRAMES_PER_PIECE = 4.5;  // frames a word piece usually takes to say, with room to spare; a slower reading makes its memory longer as it goes
  const END_LOGIT = -4, SPREAD = Math.sqrt(0.7);  // Kyutai's own settings: when the speech is over, and how much two readings differ
  const FILES = ["bundle.json", "tokenizer.model", "text_conditioner_int8.onnx", "flow_lm_main_int8.onnx", "flow_lm_flow_int8.onnx", "mimi_decoder_int8.onnx"];

  // The pieces and scores in a SentencePiece model file (protobuf: field 1 repeated, each with 1 = text, 2 = score, 3 = kind).
  function readTokenizer(bytes) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), pieces = new Map();
    const varint = (at) => { let v = 0, shift = 0, b; do { b = bytes[at++]; v += (b & 127) * 2 ** shift; shift += 7; } while (b & 128); return [v, at]; };
    const fields = (from, to, each) => {
      for (let at = from; at < to;) {
        let key, size;
        [key, at] = varint(at);
        const kind = key & 7;
        if (kind === 2) [size, at] = varint(at); else if (kind === 5) size = 4; else if (kind === 1) size = 8; else { const [, next] = varint(at); each(key >> 3, at, next); at = next; continue; }
        each(key >> 3, at, at + size);
        at += size;
      }
    };
    let id = 0, unknown = 0, worst = 0, longest = 1;
    fields(0, bytes.length, (field, a, b) => {
      if (field !== 1) return;
      let text = "", score = 0, kind = 1;
      fields(a, b, (f, x, y) => {
        if (f === 1) text = new TextDecoder().decode(bytes.subarray(x, y));
        else if (f === 2) score = view.getFloat32(x, true);
        else if (f === 3) [kind] = varint(x);
      });
      if (kind === 2) unknown = id;
      if (kind === 1 || kind === 4) { pieces.set(text, [id, score]); worst = Math.min(worst, score); longest = Math.max(longest, text.length); }  // ordinary and user-defined pieces
      id++;
    });
    return { pieces, unknown, worst: worst - 10, longest };
  }

  // The likeliest cut of the text into pieces (Viterbi over the pieces' scores).
  function encode({ pieces, unknown, worst, longest }, text) {
    const s = `▁${text.trim().replace(/\s+/g, " ").replace(/ /g, "▁")}`, best = [[0, 0, 0]];
    for (let end = 1; end <= s.length; end++) {
      best[end] = [-Infinity, 0, unknown];
      for (let start = Math.max(0, end - longest); start < end; start++) {
        const piece = pieces.get(s.slice(start, end)) || (end - start === 1 ? [unknown, worst] : null);
        if (piece && best[start][0] + piece[1] > best[end][0]) best[end] = [best[start][0] + piece[1], start, piece[0]];
      }
    }
    const ids = [];
    for (let at = s.length; at > 0; at = best[at][1]) ids.unshift(best[at][2]);
    return ids;
  }

  function readSafetensors(buffer) {
    const size = Number(new DataView(buffer).getBigUint64(0, true)), head = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, 8, size)));
    return Object.fromEntries(Object.entries(head).filter(([k]) => k !== "__metadata__").map(([k, t]) => {
      const bytes = buffer.slice(8 + size + t.data_offsets[0], 8 + size + t.data_offsets[1]);
      return [k, { shape: t.shape, data: t.dtype === "I64" ? new BigInt64Array(bytes) : t.dtype === "F32" ? new Float32Array(bytes) : new Uint8Array(bytes) }];
    }));
  }

  // What the model is told to say. It reads plain numbers, years, "3rd" and "Dr." right by itself; the rest is written out here, because it came out wrong
  // when a speech recognizer listened to it (money, dates with slashes, decimals, ranges, units, addresses, "e.g.").
  const ONES = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split(" ");
  const TENS = ", , twenty, thirty, forty, fifty, sixty, seventy, eighty, ninety".split(", "), POWERS = ["", " thousand", " million", " billion", " trillion"];
  const ORDINAL = { one: "first", two: "second", three: "third", five: "fifth", eight: "eighth", nine: "ninth", twelve: "twelfth" };
  const MONTHS = "January February March April May June July August September October November December".split(" ");
  const MONEY = { $: ["dollar", "cent"], "£": ["pound", "penny", "pence"], "€": ["euro", "cent"], "¥": ["yen"] }, SIZE = { k: "thousand", m: "million", b: "billion", bn: "billion", t: "trillion" };
  const UNITS = { km: "kilometer", cm: "centimeter", mm: "millimeter", kg: "kilogram", mg: "milligram", ml: "milliliter", lb: "pound", lbs: "pound", oz: "ounce", ft: "foot", mi: "mile",
    min: "minute", hr: "hour", hrs: "hour", sec: "second", gb: "gigabyte", mb: "megabyte", tb: "terabyte", mph: "mile per hour" };
  const digits = (s) => [...s].filter((c) => c >= "0" && c <= "9").map((c) => ONES[c]).join(" ");
  function hundreds(n) {
    const rest = n % 100, small = rest < 20 ? (rest ? ONES[rest] : "") : TENS[Math.floor(rest / 10)] + (rest % 10 ? `-${ONES[rest % 10]}` : "");
    return [n >= 100 ? `${ONES[Math.floor(n / 100)]} hundred` : "", small].filter(Boolean).join(" ");
  }
  // "1,204.50" -> "one thousand two hundred four point five zero"
  function numberWords(text) {
    const [whole, part] = text.replace(/,/g, "").split("."), n = Number(whole);
    let said = whole.length > 15 ? digits(whole) : n === 0 ? "zero" : "";
    if (!said) for (let k = POWERS.length - 1; k >= 0; k--) {
      const three = Math.floor(n / 1000 ** k) % 1000;
      if (three) said += `${said && " "}${hundreds(three)}${POWERS[k]}`;
    }
    return part ? `${said} point ${digits(part)}` : said;
  }
  const yearWords = (y) => (y % 1000 < 10 ? numberWords(String(y)) : `${hundreds(Math.floor(y / 100))} ${y % 100 < 10 ? (y % 100 ? `oh ${ONES[y % 100]}` : "hundred") : hundreds(y % 100)}`);
  const ordinal = (n) => hundreds(n).replace(/[a-z]+$/, (w) => ORDINAL[w] || (w.endsWith("y") ? `${w.slice(0, -1)}ieth` : `${w}th`));
  const date = (all, y, m, d) => (m >= 1 && m <= 12 && d >= 1 && d <= 31 ? `${MONTHS[m - 1]} ${ordinal(Number(d))}, ${yearWords(Number(y))}` : all);
  const address = (s) => s.replace(/@/g, " at ").replace(/\./g, " dot ").replace(/\//g, " slash ").replace(/_/g, " underscore ").replace(/\s+/g, " ").trim();
  function money(all, sign, amount, size) {
    const [one, part, parts = `${part}s`] = MONEY[sign], many = one === "yen" ? one : `${one}s`, [whole, rest] = amount.replace(/,/g, "").split(".");
    if (size) return `${numberWords(amount)} ${SIZE[size.toLowerCase()] || size} ${many}`;
    if (!part || (rest && rest.length !== 2)) return `${numberWords(amount)} ${many}`;
    const small = Number(rest || 0), cents = small && `${hundreds(small)} ${small === 1 ? part : parts}`, big = `${numberWords(whole)} ${Number(whole) === 1 ? one : many}`;
    return !cents ? big : Number(whole) ? `${big} and ${cents}` : cents;
  }
  const NUM = String.raw`\d+(?:,\d{3})*(?:\.\d+)?`, re = (s, flags = "g") => new RegExp(s, flags);
  const SPOKEN = [
    [/\b(?:https?:\/\/)?(?:www\.)?((?:[\w-]+\.)+(?:com|org|net|edu|gov|io|co|app|dev)(?:\/[\w./-]*[\w/])?)(?![\w@])/gi, (all, rest, at, text) => (text[at - 1] === "@" ? all : address(rest.replace(/\/$/, "")))],
    [/[\w.+-]+@(?:[\w-]+\.)+\w+/g, address],
    [/\b(\d{4})-(\d\d)-(\d\d)\b/g, date],
    [/\b(\d\d?)\/(\d\d?)\/(\d{4})\b/g, (all, a, b, y) => (a > 12 ? date(all, y, b, a) : date(all, y, a, b))],  // month first, unless it can't be
    [/(?<![\d-])(?:(\d{3})-)?(\d{3})-(\d{4})\b(?!-)/g, (all, ...parts) => parts.slice(0, 3).filter(Boolean).map(digits).join(", ")],
    [/\b(?:US|CA|AU|NZ|A|C)(?=\$\d)/g, ""], [/(?<![\w$£€)-])[-−](?=[$£€¥]\d)/g, "minus "],
    [/([$£€¥])(\d[\d,.]*)\s?[–-]\s?[$£€¥]?(?=\d)/g, "$1$2 to $1"], [/(:\d\d(?:\s?[ap]m)?)\s?[–-]\s?(?=\d\d?:\d\d)/gi, "$1 to "],
    [re(String.raw`([$£€¥])(${NUM})(?:\s?(k|m|bn?|t|thousand|million|billion|trillion)\b)?`, "gi"), money],
    [/\b(\d\d?):(\d\d)\b(\s?[ap]\.?m\b)?/gi, (all, h, m, half = "") => {
      if (Number(h) > 24 || Number(m) > 59) return all;
      return `${hundreds(Number(h)) || "zero"}${Number(m) ? ` ${Number(m) < 10 ? "oh " : ""}${hundreds(Number(m))}` : half ? "" : Number(h) > 12 ? " hundred" : " o'clock"}${half}`;
    }],
    [/(\d)\s?:\s?(?=\d)/g, "$1 to "],
    [/\b([123])\/([234])\b/g, (all, a, b) => ({ "1/2": "one half", "1/3": "one third", "2/3": "two thirds", "1/4": "one quarter", "3/4": "three quarters" }[all] || `${a} over ${b}`)],
    [/(?<![\w-])(\d+)\s?[–-]\s?(?=\d+\b(?![-/]))/g, "$1 to "],
    [/(?<![\w)-])[-−](?=\d)/g, "minus "],
    [/(\d)\s?°\s?([CF])\b/g, (all, n, c) => `${n} degrees ${c === "C" ? "Celsius" : "Fahrenheit"}`],
    [/(\d)\s?°/g, "$1 degrees"],
    [re(String.raw`\b(${NUM})\s?(${Object.keys(UNITS).join("|")})\b`, "g"), (all, n, unit) => `${n} ${n === "1" ? UNITS[unit] : UNITS[unit] === "foot" ? "feet" : UNITS[unit].replace(/^\w+/, "$&s")}`],
    [/(\d)\s?%/g, "$1 percent"],
    [/#(?=\d)/g, "number "],
    [/\be\.g\.,?/gi, "for example"], [/\bi\.e\.,?/gi, "that is"], [/\betc\.(?=$|\s*$)/gi, "et cetera."], [/\betc\./gi, "et cetera"], [/\bvs\.?(?=\s)/gi, "versus"],
    [/\s&\s/g, " and "], [/\s\+\s/g, " plus "], [/\s=\s/g, " equals "],
    [/(?<![\w.])(?:\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+\.\d+)(?![\w]|\.\d)/g, numberWords]
  ];
  const asSpoken = (text) => SPOKEN.reduce((s, [find, say]) => s.replace(find, say), text);

  async function create({ ort, file, graph, voice, threads = 4 }) {
    const decode = async (name) => JSON.parse(new TextDecoder().decode(await file(name)));
    ort.env.wasm.numThreads = threads;
    const settings = { executionProviders: ["wasm"], graphOptimizationLevel: "all" }, open = async (name) => ort.InferenceSession.create(await file(name), settings);
    const bundle = await decode("bundle.json"), tokenizer = readTokenizer(await file("tokenizer.model"));
    const main = await ort.InferenceSession.create(await graph(), { ...settings, externalData: [{ path: FILES[3], data: await file(FILES[3]) }] });
    const [words, flow, sound] = [await open(FILES[2]), await open(FILES[4]), await open(FILES[5])];
    const floats = (data, dims) => new ort.Tensor("float32", data, dims);
    const ARRAYS = { float32: Float32Array, int64: BigInt64Array, bool: Uint8Array };
    const fresh = (manifest) => Object.fromEntries(manifest.map((e) => {
      const data = new ARRAYS[e.dtype](e.shape.reduce((a, b) => a * b, 1));
      if (e.fill === "nan") data.fill(NaN); else if (e.fill === "ones") data.fill(1);
      return [e.input_name, new ort.Tensor(e.dtype, data, e.shape)];
    }));
    const next = (state, result, manifest) => { for (const e of manifest) state[e.input_name] = result[e.output_name]; };

    // A voice is what the model remembers after hearing it: the filled places of each layer's memory. Kept for the next piece.
    const voices = new Map();
    function heard(name) {
      if (!voices.has(name)) voices.set(name, voice(name).then(readSafetensors).catch((error) => { voices.delete(name); throw error; }));
      return voices.get(name);
    }

    // The memory at a length of `places`: all of it is copied on every frame, so it is only as long as the reading needs (scripts/pocket_tts_short_memory.py).
    function remember(places, filled) {
      const state = {};
      for (const e of bundle.flow_lm_state_manifest) {
        const { data, shape } = filled(e);
        if (e.key !== "cache") { state[e.input_name] = new ort.Tensor(e.dtype, ARRAYS[e.dtype].from(data), e.shape); continue; }
        const [two, , had, heads, each] = shape, row = heads * each, longer = new Float32Array(two * places * row);
        for (let k = 0; k < two; k++) longer.set(data.subarray(k * had * row, (k + 1) * had * row), k * places * row);
        state[e.input_name] = floats(longer, [two, 1, places, heads, each]);
      }
      return state;
    }
    const fromVoice = (saved) => (e) => (e.key === "cache" ? saved[`${e.module}/cache`] : { data: e.key === "step" ? saved[`${e.module}/offset`].data : [] });

    function normal(random) {
      const noise = new Float32Array(LATENT);
      for (let i = 0; i < LATENT; i++) noise[i] = Math.sqrt(-2 * Math.log(1 - random())) * Math.cos(2 * Math.PI * random()) * SPREAD;
      return noise;
    }

    // One piece of text (a sentence or less) as sound. onAudio gets it in parts as they are made; stopped() ends it early.
    async function speak(text, name, { onAudio, stopped = () => false, random = Math.random } = {}) {
      let said = asSpoken(text).replace(/\s+/g, " ").trim();
      if (!said) return new Float32Array(0);
      said = said[0].toUpperCase() + said.slice(1) + (/[\p{L}\p{N}]$/u.test(said) ? "." : "");
      const tail = said.split(" ").length <= 4 ? 3 : 1;  // frames kept after the model says it is done
      const ids = encode(tokenizer, said);
      const given = (await words.run({ token_ids: new ort.Tensor("int64", BigInt64Array.from(ids, BigInt), [1, ids.length]) }))[words.outputNames[0]];
      const none = floats(new Float32Array(0), [1, 0, WIDTH]), saved = await heard(name), ear = fresh(bundle.mimi_state_manifest);
      let used = Object.entries(saved).find(([k]) => k.endsWith("/cache"))[1].shape[2] + ids.length, places = used + Math.max(32, Math.ceil(ids.length * FRAMES_PER_PIECE));
      let state = remember(places, fromVoice(saved));
      next(state, await main.run({ sequence: floats(new Float32Array(0), [1, 0, LATENT]), text_embeddings: floats(given.data, [1, ids.length, WIDTH]), ...state }), bundle.flow_lm_state_manifest);
      const zero = floats(new Float32Array([0]), [1, 1]), one = floats(new Float32Array([1]), [1, 1]), parts = [];
      let latent = floats(new Float32Array(LATENT).fill(NaN), [1, 1, LATENT]), waiting = [], over = null;
      for (let step = 0; step < MAX_FRAMES && !stopped(); step++, used++) {
        await turn();  // every run of the model holds the thread, so a Stop is heard between two of them
        if (used >= places) state = remember(places += 64, (e) => ({ data: state[e.input_name].data, shape: state[e.input_name].dims }));
        const made = await main.run({ sequence: latent, text_embeddings: none, ...state });
        next(state, made, bundle.flow_lm_state_manifest);
        if (over === null && made.eos_logit.data[0] > END_LOGIT) over = step;
        const last = over !== null && step >= over + tail, x = normal(random);
        const towards = (await flow.run({ c: made.conditioning, s: zero, t: one, x: floats(x, [1, LATENT]) })).flow_dir.data;
        const frame = x.map((v, i) => v + towards[i]);
        latent = floats(frame, [1, 1, LATENT]);
        waiting.push(frame);
        if (!last && waiting.length < (parts.length ? 12 : 3)) continue;
        const all = new Float32Array(waiting.length * LATENT);
        waiting.forEach((f, i) => all.set(f, i * LATENT));
        const out = await sound.run({ latent: floats(all, [1, waiting.length, LATENT]), ...ear });
        next(ear, out, bundle.mimi_state_manifest);
        waiting = [];
        const audio = out[sound.outputNames[0]].data;
        parts.push(audio);
        onAudio?.(audio);
        if (last) break;
      }
      const joined = new Float32Array(parts.reduce((n, p) => n + p.length, 0));
      let at = 0;
      for (const p of parts) { joined.set(p, at); at += p.length; }
      return joined;
    }
    return { speak, hear: (name) => heard(name).then(() => {}) };
  }

  // Where the files come from, at fixed versions, then our own copy (docs/RELEASE.md) for the day a first home is gone. Nothing is sent but the request for the file.
  const MODEL = "https://huggingface.co/KevinAHM/pocket-tts-onnx/resolve/58a6d00cf13d239b6748cb0769f35c580a8f606c/onnx/english_2026-04";
  const VOICES = "https://huggingface.co/kyutai/pocket-tts-without-voice-cloning/resolve/a7056f505a4a8ca72d8b5fb1440071d6f1a35739/languages/english/embeddings";
  const OURS = "https://huggingface.co/motrky/pocket-tts-english/resolve/main";
  async function download(name) {
    const kept = await caches.open("nitpicky-voice"), first = `${name.endsWith(".safetensors") ? VOICES : MODEL}/${name}`, had = await kept.match(first);
    if (had) return new Uint8Array(await had.arrayBuffer());
    const get = async (url) => {
      const reply = await fetch(url);
      if (!reply.ok) throw new Error(`${reply.status} for the voice`);
      return new Uint8Array(await reply.arrayBuffer());
    };
    const bytes = await get(first).catch(() => get(`${OURS}/${name}`));
    await kept.put(first, new Response(bytes)).catch(() => {});  // no room to keep it: it still reads
    return bytes;
  }
  const open = ({ ort, graph, threads }) => create({ ort, graph, threads, file: download, voice: async (name) => (await download(`${name}.safetensors`)).buffer });

  // The engine in its worker (pocket-worker.js at `worker`): the same speak(), and an error when it can't open. `runtime` is the folder of onnxruntime-web's
  // files, `graph` the address of pocket-tts-main.onnx.
  async function remote({ worker: url, runtime, graph, threads }) {
    const worker = new Worker(url, { type: "module" }), asks = new Map();
    let last = 0;
    const ask = (message, stopped) => new Promise((resolve, reject) => { asks.set(++last, { resolve, reject, stopped }); worker.postMessage({ id: last, ...message }); });
    worker.onmessage = ({ data: { id, going, sound, error } }) => {
      const { resolve, reject, stopped } = asks.get(id);
      if (going) { if (stopped?.()) worker.postMessage({ stop: id }); return; }
      asks.delete(id);
      if (error) reject(new Error(error)); else resolve(sound);
    };
    worker.onerror = () => { for (const { reject } of asks.values()) reject(new Error("the voice couldn't start")); asks.clear(); };
    await ask({ open: { runtime, graph, threads } }).catch((error) => { worker.terminate(); throw error; });
    return { speak: (text, voice, { stopped } = {}) => ask({ say: text, voice }, stopped) };
  }

  // 16-bit mono WAV.
  function wav(samples) {
    const bytes = new DataView(new ArrayBuffer(44 + samples.length * 2)), text = (at, s) => [...s].forEach((c, i) => bytes.setUint8(at + i, c.charCodeAt(0)));
    text(0, "RIFF"); bytes.setUint32(4, 36 + samples.length * 2, true); text(8, "WAVEfmt "); bytes.setUint32(16, 16, true);
    bytes.setUint16(20, 1, true); bytes.setUint16(22, 1, true); bytes.setUint32(24, RATE, true); bytes.setUint32(28, RATE * 2, true);
    bytes.setUint16(32, 2, true); bytes.setUint16(34, 16, true); text(36, "data"); bytes.setUint32(40, samples.length * 2, true);
    for (let i = 0; i < samples.length; i++) bytes.setInt16(44 + i * 2, Math.max(-1, Math.min(1, samples[i])) * 32767, true);
    return new Blob([bytes.buffer], { type: "audio/wav" });
  }

  return { create, open, remote, download, asSpoken, encode, readTokenizer, readSafetensors, wav, RATE, FILES };
})();
