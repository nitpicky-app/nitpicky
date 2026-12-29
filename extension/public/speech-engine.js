// The in-browser speech model and the parts around it, the same steps as desktop/engine/src/speech.rs (read its header). Loaded by the
// offscreen page after the onnxruntime-web module is imported, and by node for test-speech-engine.js.
//   NitpickySpeech.create({ ort, encoder, decoder, vocab })   Cohere Transcribe 2 Nano (Apache 2.0, int8 ONNX by joeleaver): the encoder takes the raw waveform, a greedy
//                                                             decoder loop with a key/value cache, token pieces from vocab.txt (`id<TAB>piece`).
//                                                             encoder, decoder: the files' bytes or ort sessions; returns { transcribe(Float32Array 16 kHz) -> text }
//   NitpickySpeech.pieces(pcm)                                the speech cut at pauses (30 ms frames, 300 ms of quiet), pieces up to 26 s, as [start, end]
//   NitpickySpeech.transcribeLong(pcm, transcribe)            any length: pieces joined back while the gap is under 1.5 s and the stretch under 26 s; a cut inside speech is read with overlapping windows and joined by mergeOverlap
//   NitpickySpeech.liveCut(pcm)                               where the live words' piece ends: 1.5 s of quiet, or a pause past 12 s; null while speech goes on
//   NitpickySpeech.Live                                       the live words: settled when two passes in a row agree on them
//   NitpickySpeech.levelOf(samples), pcmBase64(samples)       the wave's level 0..1; the desktop route's wire form
globalThis.NitpickySpeech = (() => {
  const RATE = 16000, FRAME = RATE * 30 / 1000, PAUSE_FRAMES = 10, MAX_PIECE = 26 * RATE, MAX_READ = 26 * RATE, LONG_SILENCE = 3 * RATE / 2, OVERLAP = 2 * RATE;

  const rms = (pcm, from, to) => {
    let sum = 0;
    for (let i = from; i < to; i++) sum += pcm[i] * pcm[i];
    return Math.sqrt(sum / Math.max(1, to - from));
  };

  // Which 30 ms frames carry sound: louder than a tenth of the loudest frame within 5 s of it, and never below a floor (room noise, a quiet mic).
  function loud(pcm) {
    const near = Math.floor(5 * RATE / FRAME), levels = [];
    for (let i = 0; i < pcm.length; i += FRAME) levels.push(rms(pcm, i, Math.min(pcm.length, i + FRAME)));
    return levels.map((level, i) => {
      let top = 0;
      for (let j = Math.max(0, i - near); j < Math.min(levels.length, i + near + 1); j++) top = Math.max(top, levels[j]);
      return level >= Math.max(top * 0.1, 0.003);
    });
  }

  // The speech cut at pauses into pieces of at most 26 s, as [start, end] sample ranges. Silence gives none. Each piece keeps a quiet frame on both sides.
  function pieces(pcm) {
    const isLoud = loud(pcm), frames = isLoud.length, out = [];
    let i = 0;
    while (i < frames) {
      if (!isLoud[i]) { i++; continue; }
      const start = i;
      let end = i, quiet = 0;
      while (i < frames && quiet < PAUSE_FRAMES) {
        if (isLoud[i]) { end = i; quiet = 0; } else quiet++;
        i++;
      }
      const b = Math.min((end + 2) * FRAME, pcm.length);
      let from = Math.max(0, start - 1) * FRAME;
      while (b - from > MAX_PIECE) {
        // the quietest frame in the last 5 s before the limit
        let cut = from + MAX_PIECE, least = Infinity;
        for (let x = from + MAX_PIECE - 5 * RATE; x < from + MAX_PIECE - FRAME; x += FRAME) {
          const r = rms(pcm, x, x + FRAME);
          if (r < least) { least = r; cut = x; }
        }
        out.push([from, cut]);
        from = cut;
      }
      out.push([from, b]);
    }
    return out;
  }

  // Two windows of the same speech, `left` then `right`, which overlap by about OVERLAP on each side of a cut, joined where their words agree (the longest run of at
  // least two words found in the end of `left` and the start of `right`, cut in its middle: `left`'s punctuation before, `right`'s after). A model puts a stop at the end
  // of its audio and a capital at the start of it whatever the sentence is doing, and both fall outside the middle. Words that agree nowhere: joined with a space.
  function mergeOverlap(left, right) {
    const l = left.split(/\s+/).filter(Boolean), r = right.split(/\s+/).filter(Boolean), SPAN = 30;
    const norm = (w) => w.replace(/[^\p{L}\p{N}']/gu, "").toLowerCase();
    const lk = l.map(norm), rk = r.map(norm);
    let best = null;
    for (let i = Math.max(0, l.length - SPAN); i < l.length; i++) {
      for (let j = 0; j < Math.min(r.length, SPAN); j++) {
        let run = 0;
        while (i + run < l.length && j + run < r.length && lk[i + run] === rk[j + run] && lk[i + run]) run++;
        if (run >= 2 && (!best || run >= best.run)) best = { i, j, run };
      }
    }
    return (best ? [...l.slice(0, best.i + (best.run >> 1)), ...r.slice(best.j + (best.run >> 1))] : [...l, ...r]).join(" ");
  }

  // Where the live words' current piece ends, as [start, end], or null while the speaker may still be going on: its pieces joined as transcribeLong joins
  // them, ended by 1.5 s of quiet (after it, or before the next speech) or by reaching LIVE_MAX at a pause. speech.rs `live_cut`.
  const LIVE_MAX = 12 * RATE;
  function liveCut(pcm) {
    const ps = pieces(pcm);
    if (!ps.length) return null;
    let [start, end] = ps[0];
    for (const p of ps.slice(1)) {
      if (p[0] - end >= LONG_SILENCE || p[1] - start > LIVE_MAX) return [start, end];
      end = p[1];
    }
    return pcm.length - end >= LONG_SILENCE ? [start, end] : null;
  }

  async function transcribeLong(pcm, transcribe) {
    // [start, end, follows]: follows = less than a long silence after the one before (a cut inside speech, not a pause the speaker made between thoughts)
    const stretches = [];
    for (const r of pieces(pcm)) {
      const last = stretches.at(-1);
      if (last && r[0] - last[1] < LONG_SILENCE && r[1] - last[0] <= MAX_READ) last[1] = r[1];
      else stretches.push([...r, last ? r[0] - last[1] < LONG_SILENCE : false]);
    }
    let text = "";
    for (const [n, [a, b, follows]] of stretches.entries()) {
      const from = follows ? Math.max(0, a - OVERLAP) : a, to = stretches[n + 1]?.[2] ? Math.min(pcm.length, b + OVERLAP) : b;
      const t = (await transcribe(pcm.subarray(from, to))).trim();
      if (t) text = !text ? t : follows ? mergeOverlap(text, t) : `${text} ${t}`;
    }
    return text;
  }

  // Live words while speaking: a word is settled when two passes in a row agree on it and on every word before it. Settled words never change or shrink.
  const key = (w) => w.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "").toLowerCase();  // a comma or a capital that comes and goes is not a disagreement
  class Live {
    constructor() { this.done = []; this.settled = []; this.prev = []; }
    view() { return [[...this.done, ...this.settled].join(" "), this.prev.slice(this.settled.length).join(" ")]; }
    update(pass) {
      const words = pass.split(/\s+/).filter(Boolean);
      let agreed = 0;
      while (agreed < words.length && agreed < this.prev.length && key(words[agreed]) === key(this.prev[agreed])) agreed++;
      for (let i = this.settled.length; i < agreed; i++) this.settled.push(words[i]);
      this.prev = words;
      return this.view();
    }
    // A pause cut ends the piece: its last pass is final, so it all counts as settled, and the next piece starts fresh.
    cut(lastPass) {
      const words = lastPass.split(/\s+/).filter(Boolean);
      this.settled.push(...words.slice(this.settled.length));  // the settled words stay as they were (they may be typed already); only the words beyond them are new
      this.done.push(...this.settled);
      this.settled = [];
      this.prev = [];
      return this.view();
    }
  }

  // 0 to 1 from the newest samples: decibels from -50 (nothing) to -10 (loud).
  function levelOf(samples) {
    if (!samples.length) return 0;
    const r = rms(samples, 0, samples.length);
    return Math.min(1, Math.max(0, (20 * Math.log10(Math.max(r, 1e-6)) + 50) / 40));
  }

  // 16 kHz mono 16-bit little-endian samples in base64: the body of the desktop's /nitpicky/dictate.
  function pcmBase64(samples) {
    const bytes = new Uint8Array(samples.length * 2), view = new DataView(bytes.buffer);
    samples.forEach((x, i) => view.setInt16(i * 2, Math.round(Math.max(-1, Math.min(1, x)) * (x < 0 ? 32768 : 32767)), true));
    let text = "";
    for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(text);
  }

  // Nano's pieces as text: byte pieces (<0x41>) joined into characters, control pieces (<|...|>) dropped, the word-start mark a space.
  function decodeNano(ids, vocab) {
    let out = "", bytes = [];
    const flush = () => { if (bytes.length) { out += new TextDecoder().decode(Uint8Array.from(bytes)); bytes = []; } };
    for (const id of ids) {
      const p = vocab[id] ?? "", m = /^<0x([0-9A-Fa-f]{2})>$/.exec(p);
      if (m) { bytes.push(parseInt(m[1], 16)); continue; }
      flush();
      if (!(p.startsWith("<|") && p.endsWith("|>"))) out += p.replaceAll("▁", " ");
    }
    flush();
    return out.trim();
  }

  const NANO_PROMPT = [13764, 7, 4, 5, 221, 62], NANO_END = 3;

  function argmax(a) {
    let best = 0;
    for (let i = 1; i < a.length; i++) if (a[i] > a[best]) best = i;
    return best;
  }

  // encoder, decoder: bytes (Uint8Array / ArrayBuffer) or ready ort sessions. A greedy decoder with a cache, as speech.rs's Nano::transcribe.
  async function create({ ort, encoder, decoder, vocab, executionProviders = ["wasm"] }) {
    const open = (x) => (x && typeof x.run === "function" ? x : ort.InferenceSession.create(x instanceof Uint8Array ? x : new Uint8Array(x), { executionProviders, graphOptimizationLevel: "all" }));
    const [enc, dec] = await Promise.all([open(encoder), open(decoder)]);
    const pieceList = typeof vocab === "string" ? vocab.split("\n").filter(Boolean).map((l) => l.slice(l.indexOf("\t") + 1)) : vocab;
    const f32 = (data, dims) => new ort.Tensor("float32", data, dims);

    async function transcribe(pcm) {
      if (!pcm.length) return "";
      const out = await enc.run({ wav: f32(Float32Array.from(pcm), [1, pcm.length]) });
      // One dummy slot in the cache: ONNX Runtime refuses empty tensors; the offset counts it out (the bake-off's loop does the same).
      let selfK = f32(new Float32Array(4 * 4 * 128), [4, 1, 4, 1, 128]), selfV = f32(new Float32Array(4 * 4 * 128), [4, 1, 4, 1, 128]), slots = 1;
      let tokens = NANO_PROMPT.slice();
      const ids = [], limit = Math.floor(pcm.length * 8 / RATE) + 40;
      for (let step = 0; step < limit; step++) {
        const result = await dec.run({
          tokens: new ort.Tensor("int64", BigInt64Array.from(tokens, BigInt), [1, tokens.length]),
          offset: new ort.Tensor("int64", BigInt64Array.from([BigInt(slots - 1)]), []),
          self_k: selfK, self_v: selfV, cross_k: out.cross_k, cross_v: out.cross_v,
        });
        const next = argmax(result.logits.data);
        slots = result.new_self_k.dims[3];
        selfK = result.new_self_k;
        selfV = result.new_self_v;
        if (next === NANO_END) break;
        ids.push(next);
        tokens = [next];
      }
      return decodeNano(ids, pieceList);
    }
    return { transcribe };
  }

  return { RATE, LIVE_MAX, pieces, liveCut, transcribeLong, mergeOverlap, Live, levelOf, pcmBase64, decodeNano, create };
})();
