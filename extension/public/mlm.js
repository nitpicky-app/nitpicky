// The masked-LM check, browser tier: a port of desktop/engine/src/mlm.rs without its insert pass, which is
// nitpicky_eval/everyday_mlm.py's BROWSER setting (BF1: RWD1 over MP1 over CHOSEN, `keep` 0.98, `ins: false`) read through
// nitpicky_eval/bm1.py's gates. distilroberta-base (mlm.f16.onnx, or mlm.onnx) is the language model and the real-word slip detector
// RWD1 (detector.f16.onnx, or detector.onnx) its gate. It runs on the writer's text and the text the sentence stage made of it:
//
// - Real-word slips: a free lowercase word (the sentence stage left it; not a handle, link, code or quote) is masked; candidates are
//   lexicon words one or two edits away (spelling.json's channel lexicon) plus the sound-alike sets. Each candidate is scored as the sum
//   of its pieces' log-probabilities, the word the same way; with the channel prior it must beat the original by a margin. A dictionary
//   word is looked at only where the detector says it may be a slip (rw_gate) and the main tagger doesn't keep it (`keep`).
//
// Order a port must keep (propose's docstring): each word's candidates are cut to the 20 best by MLM score BEFORE the filters (cand_min,
// max_d, min_len, dialect_swap). Positions are characters (code points), as in Python and Rust; the text is sliced as arrays of them.
// nitpicky_model/test_mlm_parity.py (--node) holds it to the Python caches and runs/ship.browser.<set>.mlm.json; test-mlm.js tests the parts.
globalThis.NitpickyMlm = (() => {
  const MAX_K = 3;      // pieces a candidate may have
  const WINDOW = 200;   // tokens either side of a slot in long texts
  const BEST = 20;      // candidates kept per word, before the filters
  const BATCH = 64;
  // ... and at most this many tokens (rows x padded width) to a batch: attention is quadratic in the width, and a 64 x 500-token batch alone
  // took the WebAssembly heap from 1.9 GB to 3.6 GB (a 1,300-word message); batches of up to 128 tokens are as before.
  const BATCH_TOKENS = 8192;
  // Cost bounds (mirror of mlm.rs). A message is checked again at every pause, so one call reads a slice of a long text and says there is
  // `more`; the caller asks again (llm-engine.js withStage) and what is read already comes from the memo.
  const SHORT_MAX = 140;   // pieces: up to this a message is read whole, as in Python (dev's longest text has 132); longer ones in paragraphs
  const PASS_WORK = 3000;  // MLM input pieces after which one call stops and says there is `more`
  const UNIT_WORK = 12000; // what one paragraph may cost; a unit over it (a wall of unknown words) is never read
  const UNIT_CHARS = 800;  // a longer paragraph is read in pieces of at most this many characters, cut at sentence ends (about SHORT_MAX pieces)
  const WHOLE_WORK = 4000; // what a message read whole may cost (dev's most is 1,035): over it, no word is read
  const PIECE_WORK = 6;    // what each piece of a unit costs before any MLM row: the detector pass and the candidate search
  const MEMO_MAX = 200;    // paragraphs whose reads are kept (at least; schedule keeps one more than the message has), so an edit in a long message runs only its own paragraph again
  const CANDS_MAX = 5000;  // words whose candidates are kept (a cache only: emptied past this, as in mlm.rs)
  const QUOTES = ["\"", "'", "“", "”", "‘", "’"];
  // US/GB spelling rules (everyday_mlm.VARIANTS): two words one rule apart, one of them in only one dialect's list
  const VARIANTS = [["our", "or"], ["re", "er"], ["is", "iz"], ["ys", "yz"], ["ll", "l"], ["c", "s"], ["mme", "m"], ["ogue", "og"],
                    ["ae", "e"], ["oe", "e"], ["ey", "y"], ["y", "i"], ["t", "ed"]];
  // everyday_mlm's knobs: DEFAULT over CHOSEN over MP1 over RWD1 over BF1, then BROWSER's `ins: false` (no insert pass, none of its rows).
  const BROWSER = { t_real: 8, t_unknown: 5, w_ch: 1, cand_min: 10, max_d: 2, min_len: 2, p_ins: 0.2, d_ins: 15, acronym: 3, t_risky: 9, t_d2: 7,
                    rw_gate: 0.02, rw_hi: 0.1, rw_t: 2, keep: 0.98, ins: false };

  const WORD = /[\p{L}\p{Nl}\p{No}]+(?:'[\p{L}\p{Nl}\p{No}]+)?/gu;
  const URL_RE = /\S*:\/\/\S+|www\.\S+|\S+@\S+\.[\p{L}\p{N}_]+/gu;
  const CODE = /`[^`]*`/gu;
  const LOWER = /^[a-z]+(?:'[a-z]+)?$/;
  const cpLen = (s) => { let n = 0; for (const _ of s) n++; return n; };  // eslint-disable-line no-unused-vars
  const isAsciiDigit = (c) => c !== undefined && c >= "0" && c <= "9";
  const isAlnum = (c) => c !== undefined && /^[\p{L}\p{N}]$/u.test(c);

  // The character spans [start, end) of a regex's matches in `text`.
  function spansOf(re, text) {
    const out = [];
    let at = 0, prev = 0;
    for (const m of text.matchAll(re)) {
      at += cpLen(text.slice(prev, m.index));
      const n = cpLen(m[0]);
      out.push([at, at + n]);
      at += n;
      prev = m.index + m[0].length;
    }
    return out;
  }

  // A text with its characters, for slicing by character position, and what `skipped` reads of it (inline code and links).
  class Text {
    constructor(text) {
      this.chars = Array.from(text);
      this.code = spansOf(CODE, text);
      this.urls = spansOf(URL_RE, text);
    }
    slice(a, b) { return this.chars.slice(a, b).join(""); }
    // everyday_mlm.skipped: handles, tags, paths, links, inline code, quoted words, chat words, digits or identifiers glued on, dialect
    // apostrophes. (Digits next to the word are ASCII ones, as in mlm.rs.)
    // Rule toggles (rules.js, `R`): chat-words, inline-code, identifiers (links, and digits or marks glued on), quoted, dropped-g: one guard each.
    skipped(skip, s, e, R) {
      const w = this.slice(s, e), c = this.chars, on = globalThis.NitpickyRules.on;
      if ((on(R, "chat-words") && skip.has(w.toLowerCase())) || !/^[\x00-\x7f]*$/.test(w)) return true;
      if ((on(R, "inline-code") && this.code.some(([a, b]) => a <= s && s < b)) || (on(R, "identifiers") && this.urls.some(([a, b]) => a <= s && s < b))) return true;
      if (on(R, "quoted") && s > 0 && QUOTES.includes(c[s - 1]) && c[e] !== undefined && QUOTES.includes(c[e])) return true;
      const before = s > 0 ? c[s - 1] : undefined, a0 = c[e], a1 = c[e + 1];
      return (on(R, "identifiers") && ((before !== undefined && ("@#/\\.:_-".includes(before) || isAsciiDigit(before))) || isAsciiDigit(a0) || a0 === "_"
        || (a0 !== undefined && "@/.-".includes(a0) && isAlnum(a1)))) || (on(R, "dropped-g") && (a0 === "'" || a0 === "’"));
    }
  }

  // everyday_mlm.free_spans: the words of `std` the sentence stage didn't change, as spans in `std`. (The insert slots between two such
  // words are for the insert pass, which the browser tier doesn't have.)
  function freeSpans(src, std, t) {
    const a = spansOf(WORD, src), b = spansOf(WORD, std), sc = Array.from(src);
    const aw = a.map(([s, e]) => sc.slice(s, e).join("")), bw = b.map(([s, e]) => t.chars.slice(s, e).join(""));
    const free = [];
    for (const [, j, n] of globalThis.NitpickyLLM.matchingBlocks(aw, bw)) for (let k = 0; k < n; k++) free.push(b[j + k]);
    return free;
  }

  // The paragraphs of a text as [start, end) character ranges: what lies between line breaks (a run of \n and \r), blank ones left out.
  function paragraphs(chars) {
    const out = [];
    const space = (from, ok) => { for (let j = from + UNIT_CHARS - 1; j > from; j--) if (chars[j] === " " && ok(chars[j - 1])) return j; return 0; };
    let start = 0;
    for (let i = 0; i <= chars.length; i++) {
      if (i === chars.length || chars[i] === "\n" || chars[i] === "\r") {
        while (i - start > UNIT_CHARS) {
          const cut = space(start, (c) => c === "." || c === "!" || c === "?") || space(start, () => true) || start + UNIT_CHARS;
          out.push([start, cut]);
          start = cut;
        }
        out.push([start, i]);
        start = i + 1;
      }
    }
    return out.filter(([a, b]) => chars.slice(a, b).some((c) => /\P{White_Space}/u.test(c)));
  }

  // `make()`'s promise, made on the first call. A failure is kept for `wait` ms (a check at every pause must not read 330 MB of graphs
  // each time over a file that stays missing), then the next call makes it again; a success is kept for good.
  function lazy(make, wait = 60000, now = Date.now) {
    let promise = null, failedAt = null;
    return () => {
      if (promise && (failedAt === null || now() - failedAt < wait)) return promise;
      failedAt = null;
      const mine = promise = make().catch((error) => { if (promise === mine) failedAt = now(); throw error; });
      return mine;
    };
  }

  // The memo's `remember`: the units' results by key, least recently used out first (a Map keeps insertion order; a unit used again is
  // `remember`ed again, so it is the newest). `cap`: how many it keeps.
  function remember(memo, key, unit, cap = MEMO_MAX) {
    memo.delete(key);
    memo.set(key, unit);
    while (memo.size > cap) memo.delete(memo.keys().next().value);
  }

  // `make()`'s value for `key` in `map`, made once; a map that holds `max` keys is emptied first (a cache, not a record).
  function cached(map, key, make, max = CANDS_MAX) {
    if (!map.has(key)) {
      if (map.size >= max) map.clear();
      map.set(key, make());
    }
    return map.get(key);
  }

  // What a newer check does to the one before it: its next model call throws this (textStageWith lets it through; llm-engine drops the answer).
  const stale = () => Object.assign(new Error("a newer text started"), { stale: true });

  // The units ({a, b, key}: a character range of the text and what identifies its content) in text order, each read by `readUnit(unit,
  // left)` -> {reads, work, abandoned?} (abandoned: it would cost more than `left`; no reads, `work` as far as it was computed) or taken
  // from `memo` (never for a message read whole). A unit that doesn't fit what is left of `budget`, abandoned or kept (an earlier
  // paragraph grew), is skipped and charged what is left: the budget is spent, so a typo-dense text costs the same at every re-check.
  // A kept abandoned unit that fits now (an earlier paragraph shrank) is read again, as a fresh read would.
  // -> {reads (positions in the whole text), work, skipped}.
  async function schedule(units, memo, whole, readUnit) {
    let work = 0, skipped = 0, more = false;
    const reads = [], cap = Math.max(MEMO_MAX, units.length + 10);  // every paragraph of this message fits, so a re-check reads none again
    for (const u of units) {
      let unit = whole ? null : memo.get(u.key);
      if (unit) remember(memo, u.key, unit, cap);
      else if (work >= PASS_WORK) { more = true; continue; }  // the kept paragraphs after it still count
      else {
        unit = await readUnit(u, whole ? WHOLE_WORK : UNIT_WORK);
        work += unit.work;
        if (!whole) remember(memo, u.key, unit, cap);
      }
      if (unit.abandoned) { skipped++; continue; }
      for (const r of unit.reads) reads.push({ ...r, s: r.s + u.a, e: r.e + u.a });
    }
    return { reads, work, skipped, more };
  }

  // everyday_mlm.propose's `sorted(better, key=lambda x: -x[1])[:20]`: stable, so candidates with exactly the same score stay in the order they
  // came in (Python's dict order: the lexicon's, then the sound-alikes'), not in name order.
  const bestOf = (better) => better.sort((x, y) => y[1] - x[1]).slice(0, BEST);

  // everyday_mlm.variant: two words one VARIANTS rule apart.
  function variant(w, c) {
    return VARIANTS.some(([a, b]) => [[a, b], [b, a]].some(([x, y]) => {
      for (let i = w.indexOf(x); i >= 0; i = w.indexOf(x, i + x.length)) if (w.slice(0, i) + y + w.slice(i + x.length) === c) return true;
      return false;
    }));
  }

  // The lists the check needs beyond spelling.json (mlm.json; nitpicky_model/export_spelling.py --mlm).
  function dataFrom(json) {
    for (const key of ["skip", "sound", "us_only", "gb_only"]) if (!Array.isArray(json?.[key])) throw new Error(`mlm.json: "${key}" is missing or not a list`);
    return { skip: new Set(json.skip), sound: json.sound, us: new Set(json.us_only), gb: new Set(json.gb_only) };
  }

  // everyday_mlm.dialect_swap: a dialect-only word changed to anything outside its dialect, or one member of a US/GB variant pair into the other.
  function dialectSwap(data, w, c) {
    w = w.toLowerCase();
    c = c.toLowerCase();
    const { us, gb } = data;
    return (gb.has(w) && !gb.has(c)) || (us.has(w) && !us.has(c)) || ((us.has(w) || gb.has(w) || us.has(c) || gb.has(c)) && variant(w, c));
  }

  // everyday_mlm.candidates: lexicon words within 2 edits of `w` (OSA), plus w's sound-alikes, with their distance from `w`.
  function candidates(spell, data, w) {
    const found = spell.lexiconNear(w.replaceAll("'", ""), 2);
    for (const group of data.sound) if (group.includes(w)) found.push(...group.filter((c) => !c.includes(" ")));
    const seen = new Set();
    return found.filter((c) => c !== w && !seen.has(c) && seen.add(c)).map((c) => [c, spell.osaWithin(w, c, Math.max(w.length, c.length))]);
  }

  // everyday_mlm.mp_blocks: the precision blocks on a word's best candidate `c` (margin `gap`, `d` edits).
  function mpBlocks(spell, item, gap, c, d, k) {
    const w = item.w.toLowerCase();
    c = c.toLowerCase();
    return (k.acronym > 0 && !/\p{Lu}/u.test(item.w) && cpLen(w) <= k.acronym && !/[aeiouy]/.test(w))
      || w === `${c}es` || (w === `${c}s` && !w.endsWith("ss"))
      || (gap < k.t_risky && spell.risky(w, c))
      || (item.cls === "unknown" && d >= 2 && gap < k.t_d2);
  }

  // everyday_mlm.apply_decisions (no inserts): per word the best candidate by MLM + w_ch * channel, if it beats the original by t_real
  // (t_unknown outside the dictionary; RWD1: `rw_t` from `rw_hi`, nothing below `rw_gate`). (`keep` was applied before reading.)
  // R (rules.js): "real-words" off = no word is replaced (everyday_mlm.apply_decisions' real loop).
  function applyDecisions(spell, data, text, reads, k = BROWSER, R = undefined) {
    const edits = [];
    for (const item of globalThis.NitpickyRules.on(R, "real-words") ? reads : []) {
      let need = item.cls === "unknown" ? k.t_unknown : k.t_real;
      if (item.cls === "real") {
        const rw = item.rw ?? 0;
        if (rw < k.rw_gate) continue;
        if (rw >= k.rw_hi) need = k.rw_t;
      }
      let best = null;
      for (const [c, m, d, ch, f] of item.cands) {
        if (!(f >= k.cand_min && d <= k.max_d && cpLen(item.w) >= k.min_len && !dialectSwap(data, item.w, c))) continue;
        const x = [m + k.w_ch * ch - item.orig, c, d];  // the last of equals wins, as Rust's max_by
        if (!best || x[0] > best[0] || (x[0] === best[0] && (x[1] > best[1] || (x[1] === best[1] && x[2] >= best[2])))) best = x;
      }
      if (best && best[0] >= need && !mpBlocks(spell, item, best[0], best[1], best[2], k)) edits.push([item.s, item.e, best[1]]);
    }
    const curly = text.includes("’") && !text.includes("'");
    const chars = Array.from(text);
    edits.sort((a, b) => b[0] - a[0] || b[1] - a[1]);
    for (const [s, e, r] of edits) chars.splice(s, e - s, ...Array.from(curly ? r.replaceAll("'", "’") : r));
    return chars.join("");
  }

  // everyday_mlm.windowed: `ids` with tokens a..b replaced by `fill`, cut to WINDOW tokens either side in long texts (<s> and </s> kept).
  function windowed(ids, a, b, fill) {
    const seq = [...ids.slice(0, a), ...fill, ...ids.slice(b)];
    if (seq.length <= 512) return seq;
    const lo = Math.max(a - WINDOW, 0, 1), hi = Math.min(seq.length - 1, a + fill.length + WINDOW);
    return [ids[0], ...seq.slice(lo, hi), ids[ids.length - 1]];
  }

  // The check from its files: the two graphs' bytes (fp16 or fp32), mlm.json, mlm-tokenizer.json. `ort`: onnxruntime-web.
  async function create({ ort, mlmBytes, detectorBytes, tokenizer, data }) {
    const options = { executionProviders: ["wasm"], graphOptimizationLevel: "all" };
    const bpe = globalThis.NitpickyBPE.create();
    bpe.load(tokenizer);
    const lists = dataFrom(data);
    const mask = bpe.specialId("<mask>"), pad = bpe.specialId("<pad>"), [cls, sep] = bpe.clsSep();
    if (mask === undefined || pad === undefined) throw new Error("mlm-tokenizer.json has no <mask> or <pad> token");
    const mlm = await ort.InferenceSession.create(mlmBytes, options);
    const detector = await ort.InferenceSession.create(detectorBytes, options).catch(async (error) => { await mlm.release?.(); throw error; });
    let queue = Promise.resolve();  // one run at a time per session
    const serial = (job) => { const r = queue.then(job); queue = r.catch(() => {}); return r; };

    // The MLM's log-probabilities: per job the values asked of it, in order. Sequences are batched by length, BATCH at a time. `rc` (runOn's
    // context): its `alive` throws once a newer check has started, before each model call.
    const run = (jobs, rc) => serial(async () => {
      const order = jobs.map((_, i) => i).sort((a, b) => jobs[a].seq.length - jobs[b].seq.length || a - b), out = jobs.map(() => []);
      const batches = [];
      for (let cur = [], k = 0; k <= order.length; k++) {  // ascending length: the newest job is the widest
        if (k === order.length || (cur.length && (cur.length >= BATCH || (cur.length + 1) * jobs[order[k]].seq.length > BATCH_TOKENS))) { if (cur.length) batches.push(cur); cur = []; }
        if (k < order.length) cur.push(order[k]);
      }
      for (const batch of batches) {
        rc.alive();
        const width = Math.max(...batch.map((i) => jobs[i].seq.length));
        const ids = new BigInt64Array(batch.length * width).fill(BigInt(pad)), att = new BigInt64Array(batch.length * width);
        const rows = [], cols = [], first = [];
        batch.forEach((i, r) => {
          first.push(rows.length);
          jobs[i].seq.forEach((t, c) => {
            ids[r * width + c] = BigInt(t);
            att[r * width + c] = 1n;
            if (t === mask) { rows.push(BigInt(r)); cols.push(BigInt(c)); }
          });
        });
        const m = rows.length;
        const result = await mlm.run({ input_ids: new ort.Tensor("int64", ids, [batch.length, width]), attention_mask: new ort.Tensor("int64", att, [batch.length, width]),
                                       rows: new ort.Tensor("int64", BigInt64Array.from(rows), [m]), cols: new ort.Tensor("int64", BigInt64Array.from(cols), [m]) });
        const value = result.logprobs;
        if (!value || value.dims.length !== 2 || value.dims[0] !== m) throw new Error(`logprobs: shape ${value && value.dims}, expected [${m}, vocabulary]`);
        const vocab = value.dims[1], lp = value.data;
        batch.forEach((i, r) => {
          const masks = (r + 1 < first.length ? first[r + 1] : m) - first[r];
          out[i] = jobs[i].want.map(([j, t]) => {
            if (j >= masks) throw new Error(`a job asked for mask ${j} of ${masks}`);
            return lp[(first[r] + j) * vocab + t];
          });
        });
        value.dispose?.();
      }
      return out;
    });

    // everyday_mlm.rw_probs: the detector's slip probability at each word span's first piece (one forward, 512 pieces at most); spans past
    // the cut are left out. Map "s,e" -> probability.
    const detect = (text, spans, rc) => serial(async () => {
      rc.alive();
      const chars = Array.from(text), enc = rc.enc(text), n = Math.min(enc.ids.length, 510);
      const ids = [cls, ...enc.ids.slice(0, n), sep], at = new Map();
      for (let i = 0; i < n; i++) {
        const [a, b] = enc.offsets[i];
        if (b > a) { const key = chars[a] === " " ? a + 1 : a; if (!at.has(key)) at.set(key, i + 1); }
      }
      const result = await detector.run({ input_ids: new ort.Tensor("int64", BigInt64Array.from(ids, BigInt), [1, ids.length]),
                                          attention_mask: new ort.Tensor("int64", new BigInt64Array(ids.length).fill(1n), [1, ids.length]) });
      const p = result.p;
      if (!p || p.dims.length !== 2 || p.dims[0] !== 1 || p.dims[1] !== ids.length) throw new Error(`p: shape ${p && p.dims}, expected [1, ${ids.length}]`);
      const out = new Map();
      for (const [s, e] of spans) if (at.has(s)) out.set(`${s},${e}`, Math.round(p.data[at.get(s)] * 1e5) / 1e5);
      return out;
    });

    // bm1.pre_class: the word's class if the MLM could still change it, judged before the MLM (propose's classes, apply_decisions'
    // candidate filters and MP1's acronym block), with its candidates; else null.
    function preClass(spell, t, s, e, k, R) {
      const w = t.slice(s, e);
      if (!LOWER.test(w)) return null;
      const cls = spell.known(w) ? "real" : "unknown";
      if (cpLen(w) < Math.max(2, k.min_len) || t.skipped(lists.skip, s, e, R) || (globalThis.NitpickyRules.on(R, "chat-words") && spell.isChat?.(w.toLowerCase())) || spell.term?.(w) || spell.irregular?.(w, R)) return null;
      if (k.acronym > 0 && cpLen(w) <= k.acronym && !/[aeiouy]/.test(w)) return null;
      const cands = cached(candsMemo, w.toLowerCase(), () => candidates(spell, lists, w.toLowerCase()));
      return cands.some(([c, d]) => spell.count(c) >= k.cand_min && d <= k.max_d && !dialectSwap(lists, w, c)) ? [cls, cands] : null;
    }

    // everyday_mlm.propose for the words `read` ([span, class, candidates]; classes and candidates from preClass).
    async function propose(spell, text, read, left, rc) {
      const t = new Text(text), enc = rc.enc(text), ids = [cls, ...enc.ids, sep], offsets = enc.offsets;
      const lead = (i) => i >= 1 && i <= offsets.length && enc.lead[i - 1];  // i: a token's index in `ids`
      const plain = new Map();
      const encode = (s) => { if (!plain.has(s)) plain.set(s, bpe.encodePlain(s)); return plain.get(s); };
      // the word's token span, when the tokens cover exactly the word
      const spanOf = (s, e) => {
        let lo = 0, hi = offsets.length;  // the first token that ends after s
        while (lo < hi) { const mid = (lo + hi) >> 1; if (offsets[mid][1] <= s) lo = mid + 1; else hi = mid; }
        const toks = [];
        for (let i = lo; i < offsets.length && offsets[i][0] < e; i++) if (offsets[i][1] > offsets[i][0] && s < offsets[i][1]) toks.push(i);
        if (!toks.length) return null;
        const a = toks[0], b = toks[toks.length - 1];
        return offsets[a][0] === s && offsets[b][1] === e ? [a + 1, b + 2] : null;
      };
      const jobs = [], real = [];
      for (const [[s, e], wordClass, cands] of read) {
        const span = spanOf(s, e);
        if (!span) continue;
        const [a, b] = span, leadSpace = lead(a) ? " " : "";
        const cs = [];
        for (const [c, d] of cands) { const p = encode(leadSpace + c); if (p.length <= MAX_K) cs.push({ name: c, d, p, at: [0, 0] }); }
        const item = { s, e, w: t.slice(s, e), cls: wordClass, orig: ids.slice(a, b), origAt: [0, 0], cands: cs };
        for (const k of [...new Set([b - a, ...cs.map((c) => c.p.length)])].sort((x, y) => x - y)) {
          const want = [];
          if (k === b - a) { item.origAt = [jobs.length, want.length]; item.orig.forEach((tok, j) => want.push([j, tok])); }
          for (const c of cs.filter((x) => x.p.length === k)) { c.at = [jobs.length, want.length]; c.p.forEach((tok, j) => want.push([j, tok])); }
          jobs.push({ seq: windowed(ids, a, b, new Array(k).fill(mask)), want });
        }
        real.push(item);
      }
      const work = jobs.reduce((n, j) => n + j.seq.length, 0);
      if (work > left) return { reads: [], work, abandoned: true };
      const got = await run(jobs, rc);
      const score = ([job, off], p) => { let sum = 0; for (let i = 0; i < p.length; i++) sum += got[job][off + i]; return sum; };
      const reads = real.map((item) => {
        const orig = score(item.origAt, item.orig), better = [];
        for (const c of item.cands) {
          const m = score(c.at, c.p);
          if (m > orig) better.push([c.name, m, c.d, spell.channelLogp(item.w.toLowerCase(), c.name.toLowerCase()), spell.count(c.name.toLowerCase())]);
        }
        return { s: item.s, e: item.e, w: item.w, cls: item.cls, orig, cands: bestOf(better), rw: null };
      });
      return { reads, work };
    }

    // One unit's reads (positions in `text`): `text` with the free `words` in it. When it would cost more than `left` it is abandoned: no
    // reads, `abandoned`, and `work` as far as it was computed (the pieces' share is known before anything runs, the word reads' once their
    // rows are planned; the same formula as a finished unit's).
    async function readUnit(spell, text, words, k, left, rc) {
      // The first word of a text has no space before it, and in lowercase its pieces are those of a word's middle ("hope": "h", "ope"): read it after a space
      if (/^\p{Ll}/u.test(text)) {
        const unit = await readUnit(spell, ` ${text}`, words.map(([s, e]) => [s + 1, e + 1]), k, left, { ...rc, keep: (t, at) => rc.keep(t.slice(1), at - 1) });
        return { ...unit, reads: unit.reads.map((r) => ({ ...r, s: r.s - 1, e: r.e - 1 })) };
      }
      const fixed = PIECE_WORK * rc.enc(text).ids.length;
      if (fixed > left) return { reads: [], work: fixed, abandoned: true };
      const t = new Text(text), classed = [];
      for (const [s, e] of words) {
        const c = preClass(spell, t, s, e, k, rc.R);
        if (c) classed.push([[s, e], c[0], c[1]]);
      }
      const real = classed.filter((c) => c[1] === "real").map((c) => c[0]);
      const rw = real.length ? await detect(text, real, rc) : new Map();
      const read = [];
      for (const c of classed) {
        const [s, e] = c[0];
        if (c[1] === "real" && ((rw.get(`${s},${e}`) ?? 0) < k.rw_gate || (await rc.keep(text, s)) >= k.keep)) continue;
        read.push(c);
      }
      const done = await propose(spell, text, read, left - fixed, rc);
      if (done.abandoned) return { reads: [], work: done.work + fixed, abandoned: true };
      for (const item of done.reads) if (item.cls === "real") item.rw = rw.get(`${item.s},${item.e}`) ?? 0;
      return { reads: done.reads, work: done.work + fixed };
    }

    const memo = new Map(), candsMemo = new Map();
    let generation = 0;  // one per runOn: a check that finds a newer one started stops before its next model call

    // The check on `merged` (the writer's `original` after the sentence stage). keep(text, start) -> the main tagger's probability that the
    // word at character `start` of `text` needs no change (spell.keep_prob), maybe a promise. With bm1.gate's gates: a word is read only
    // if some candidate could pass apply_decisions' filters, a dictionary word only if the detector gives it `rw_gate` and the tagger
    // keeps it under `keep`. Returns { text, reads, ins, work, skipped, more }, ins always empty here.
    //
    // Cost bounds (Python has none): a message of up to SHORT_MAX pieces is read whole, exactly as Python reads it. A longer one is read
    // paragraph by paragraph (`paragraphs`; the free words are still those of the whole texts), each on its own (own detector pass, windows
    // and keep reads), its result kept in `memo` so an edit runs only the paragraph it is in. One call reads new paragraphs, in text order,
    // until they have cost PASS_WORK MLM input pieces, then says there is `more`. A paragraph that alone would cost over UNIT_WORK
    // (WHOLE_WORK for a message read whole) is left unchanged and remembered as such.
    async function runOn(spell, original, merged, keep, k = BROWSER, R = undefined) {
      // spelling.json without the channel flag has no lexicon, so every word would be read with no candidates and the check would find nothing,
      // silently: off, and said once (mlm.rs does the same)
      if (!spell.flags().channel) {
        globalThis.NitpickyLLM.warnOnce("mlm: no channel", "MLM off: spelling.json has no channel lexicon");
        return { text: merged, reads: [], ins: [], work: 0, skipped: 0, more: false };
      }
      const mine = ++generation, encs = new Map();
      // the run's context: `alive` before every model call (the MLM, the detector, the tagger), and each text encoded once
      const rc = { R, alive: () => { if (mine !== generation) throw stale(); }, enc: (text) => cached(encs, text, () => bpe.encodeText(text), Infinity),
                   keep: async (text, start) => { rc.alive(); return keep(text, start); } };
      const t = new Text(merged), free = freeSpans(original, merged, t);
      const whole = rc.enc(merged).ids.length <= SHORT_MAX;
      const ranges = whole ? [[0, t.chars.length]] : paragraphs(t.chars);
      const units = ranges.map(([a, b]) => {
        const words = free.filter(([s, e]) => a <= s && e <= b).map(([s, e]) => [s - a, e - a]);
        return { a, b, words, key: `${t.slice(a, b)}\u0001${JSON.stringify(words)}\u0001${globalThis.NitpickyRules.rulesHash(R)}` };  // the reads depend on the guards that are on
      });
      const { reads, work, skipped, more } = await schedule(units, memo, whole, (u, most) => readUnit(spell, t.slice(u.a, u.b), u.words, k, most, rc));
      return { text: applyDecisions(spell, lists, merged, reads, k, R), reads, ins: [], work, skipped, more };
    }

    return { runOn };
  }

  return { create, lazy, schedule, paragraphs, remember, cached, bestOf, CANDS_MAX, SHORT_MAX, PASS_WORK, UNIT_WORK, UNIT_CHARS, WHOLE_WORK, PIECE_WORK, MEMO_MAX, applyDecisions, dataFrom, dialectSwap, mpBlocks, windowed, freeSpans, Text, candidates, BROWSER };
})();
