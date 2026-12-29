// Run-on fixer: the browser copy of nitpicky_model/runons.py. A stretch of 25+ words with no , . ; : ! ?
// is scored by the run-on model (distilroberta, data/onnx/runons); sure marks (full stop or question 0.7+, comma 0.9+) are applied,
// and any 25+ stretch still left is flagged with the model's best spot, for the writer to accept, never applied by itself.
// The ONNX session and tokenizer are injected, so this runs the same in the extension and in Node
// (nitpicky_model/test_runons_parity.py).
globalThis.NitpickyRunOns = (() => {
  const LONG = 25, SIGN = { 1: ",", 2: ".", 3: "?" };
  const MARK = /[,.;:!?]/, PLAIN = /^[A-Za-z0-9][A-Za-z0-9']*$/, PLAIN_START = /^[A-Za-z0-9]/, TRAIL = /[^\p{L}\p{N}_]+$/u;

  // ort: onnxruntime-web; session: on model.int8.onnx; bpe: NitpickyBPE.create() loaded with the model's tokenizer.json.
  // scorer: words -> per word [p(none), p(comma), p(full stop), p(question)], in place of the old model (E1: the punctuation head on the
  // browser model, heads.js punctScorer). flagMin: flag a leftover stretch only if some spot in it has at least this probability of a mark.
  function create({ ort, session, bpe, threshold = 0.7, commaThreshold = 0.9, scorer = null, flagMin = 0 }) {
    async function scores(words) {
      if (scorer) return scorer(words);
      const { ids, owners } = bpe.encode(words, 512);
      const t = (a) => new ort.Tensor("int64", BigInt64Array.from(a, BigInt), [1, a.length]);
      const out = await session.run({ input_ids: t(ids), attention_mask: t(ids.map(() => 1)) });
      const logits = out.logits.data, n = 4, first = new Map();
      owners.forEach((w, k) => {
        if (w === null || first.has(w)) return;
        const row = Array.from(logits.slice(k * n, k * n + n)), top = Math.max(...row);
        const e = row.map((x) => Math.exp(x - top)), sum = e.reduce((a, b) => a + b, 0);
        first.set(w, e.map((x) => x / sum));
      });
      return words.map((_, k) => first.get(k) ?? [1, 0, 0, 0]);
    }

    const best = (p) => [1, 2, 3].reduce((a, c) => (p[c] > p[a] ? c : a), 1);

    // text -> { text, flags: [{ at, mark }] }; flags' "at" is the character offset in the returned text where the mark would go.
    // R: the writer's rule overrides (rules.js): "run-ons" off = the sure marks are found (they decide what is flagged) but not applied;
    // "long-sentences" off = no flag. Python's twin: runons.py.
    async function fix(text, R) {
      const words = text.split(/\s+/).filter(Boolean);
      const runs = [];
      let start = 0;
      words.forEach((w, k) => { if (MARK.test(w)) { runs.push([start, k + 1, true]); start = k + 1; } });
      if (start < words.length) runs.push([start, words.length, false]);
      const found = new Map(), flagged = new Map(), on = globalThis.NitpickyRules.on;
      for (const [a, b, closed] of runs) {
        if (b - a < LONG) continue;
        const last = closed ? b - 1 : b;
        const probs = await scores(words.slice(a, b).map((w) => w.replace(TRAIL, "") || w));
        const ok = words.map((w, k) => PLAIN.test(w) && (k + 1 >= words.length || PLAIN_START.test(words[k + 1])));
        for (let k = a; k < last; k++) {
          const p = probs[k - a], c = best(p);
          if (ok[k] && p[c] >= (c === 1 ? commaThreshold : threshold) && 1 - p[0] >= threshold) found.set(k, c);
        }
        const forced = new Map();
        for (;;) {  // any stretch still 25+ words long: the model's best spot
          const cuts = [a - 1, ...[...new Set([...found.keys(), ...forced.keys()])].filter((k) => a <= k && k < b - 1).sort((x, y) => x - y), b - 1];
          const long = cuts.slice(1).map((y, i) => [cuts[i], y]).filter(([x, y]) => y - x >= LONG);
          if (!long.length) break;
          const [x, y] = long[0];
          let spots = [];
          for (let k = x + 1; k < y; k++) if (ok[k]) spots.push(k);
          if (!spots.length) for (let k = x + 1; k < y; k++) spots.push(k);
          const k = spots.reduce((m, s) => (1 - probs[s - a][0] > 1 - probs[m - a][0] ? s : m), spots[0]);
          forced.set(k, best(probs[k - a]));
        }
        const strongest = Math.max(0, ...probs.slice(0, b - 1 - a).map((p) => 1 - p[0]));
        if (on(R, "long-sentences") && strongest >= flagMin) forced.forEach((c, k) => flagged.set(k, c));
      }
      const marks = on(R, "run-ons") ? found : new Map();
      const out = [...words];
      for (const [k, c] of marks) {
        out[k] += SIGN[c];
        if (c > 1 && k + 1 < out.length && /^\p{Ll}/u.test(out[k + 1])) out[k + 1] = out[k + 1][0].toUpperCase() + out[k + 1].slice(1);
      }
      if (marks.size && runs.some(([a, b]) => a === 0 && b - a >= LONG) && /^\p{Ll}/u.test(out[0])) out[0] = out[0][0].toUpperCase() + out[0].slice(1);
      const ends = [];
      let pos = 0;
      out.forEach((w, k) => { pos += (k ? 1 : 0) + w.length; ends.push(pos); });
      const flags = [...flagged].sort((x, y) => x[0] - y[0]).map(([k, c]) => ({ at: ends[k], mark: SIGN[c] }));
      return { text: marks.size || flags.length ? out.join(" ") : text, flags };
    }

    return { fix, scores };
  }

  return { create, LONG };
})();
