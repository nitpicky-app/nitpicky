// The browser grammar model: text in, span edits out, exactly as nitpicky_model/tagger.py's Tagger.correct does.
// Words come from word-split.js, model input from bpe.js, labels are applied by tagger-core.js; the model itself is an ONNX Runtime
// Web session the caller makes (so this file runs the same in the extension and in Node for nitpicky_model/test_engine_parity.py).
globalThis.NitpickyTaggerEngine = (() => {
  const { words: splitWords } = globalThis.NitpickyWordSplit;
  const { encode } = globalThis.NitpickyBPE;
  const { applyLabels, editsBetween } = globalThis.NitpickyTagger;

  // ort: the onnxruntime-web module; session: its InferenceSession on model.onnx; config: the model's config.json; decode: verbs.
  function create({ ort, session, config, decode, maxLength = 80 }) {
    const id2label = config.id2label, keep = config.label2id[config.keep_label], incorrect = config.d_label2id[config.incorrect_label];
    // Scores and (E1, models exported with --hidden) the last hidden layer for the heads, per token list: the newest KEPT, evicted
    // together, so a list that is scored again also gets its hidden vectors back and a long-running page stays bounded.
    const cache = new Map(), hiddenCache = new Map(), KEPT = 64, TOP = 64;

    // Per token list: the highest error probability over its words, and per word the $KEEP probability and the best other label.
    async function scores(batch) {
      const todo = [...new Set(batch.map((t) => JSON.stringify(t)))].filter((k) => !cache.has(k));
      if (todo.length) {
        const encoded = todo.map((k) => encode(JSON.parse(k), maxLength));
        const width = Math.max(...encoded.map((e) => e.ids.length));
        const ids = new BigInt64Array(todo.length * width), mask = new BigInt64Array(todo.length * width);
        encoded.forEach((e, i) => e.ids.forEach((id, j) => { ids[i * width + j] = BigInt(id); mask[i * width + j] = 1n; }));
        const out = await session.run({ input_ids: new ort.Tensor("int64", ids, [todo.length, width]),
                                        attention_mask: new ort.Tensor("int64", mask, [todo.length, width]) });
        const labels = out.logits_labels, detected = out.logits_d, hidden = out.hidden;
        const nLabels = labels.dims[2], nD = detected.dims[2];
        encoded.forEach((e, i) => {
          const first = e.owners.map((w, j) => (w !== null && (j === 0 || e.owners[j - 1] !== w) ? j : -1)).filter((j) => j >= 0);
          let sentenceError = 0;
          const perWord = first.map((j) => {
            const base = (i * width + j) * nLabels;
            let max = -Infinity;
            for (let c = 0; c < nLabels; c++) max = Math.max(max, labels.data[base + c]);
            let sum = 0;
            for (let c = 0; c < nLabels; c++) sum += Math.exp(labels.data[base + c] - max);
            const p = (c) => Math.exp(labels.data[base + c] - max) / sum;
            let other = -1, pOther = -1;
            for (let c = 0; c < nLabels; c++) if (c !== keep && p(c) > pOther) { pOther = p(c); other = c; }
            // the TOP likeliest labels (logit order, ties to the lower id), for the spelling layer's context (spell.py label_probs)
            const top = [];
            for (let c = 0; c < nLabels; c++) {
              const v = labels.data[base + c];
              if (top.length === TOP && v <= top[TOP - 1][1]) continue;
              let at = top.length;
              while (at > 0 && top[at - 1][1] < v) at--;
              top.splice(at, 0, [c, v]);
              if (top.length > TOP) top.pop();
            }
            const dBase = (i * width + j) * nD;
            let dMax = -Infinity, dSum = 0;
            for (let c = 0; c < nD; c++) dMax = Math.max(dMax, detected.data[dBase + c]);
            for (let c = 0; c < nD; c++) dSum += Math.exp(detected.data[dBase + c] - dMax);
            sentenceError = Math.max(sentenceError, Math.exp(detected.data[dBase + incorrect] - dMax) / dSum);
            return [p(keep), other, pOther, new Map(top.map(([c]) => [c, p(c)]))];
          });
          cache.set(todo[i], [first.length ? sentenceError : 0, perWord, first.map((j) => e.owners[j])]);
          if (hidden) {
            const dim = hidden.dims[2];
            hiddenCache.set(todo[i], { data: hidden.data.slice(i * width * dim, (i + 1) * width * dim), owners: e.owners, dim });
          }
        });
        const wanted = new Set(batch.map((t) => JSON.stringify(t)));  // never this call's own lists
        for (const k of cache.keys()) {
          if (cache.size <= KEPT) break;
          if (!wanted.has(k)) { cache.delete(k); hiddenCache.delete(k); }
        }
      }
      return batch.map((t) => cache.get(JSON.stringify(t)));
    }

    async function tag(batch, keepConfidence, minErrorProb) {
      return (await scores(batch)).map(([sentenceError, perWord]) => perWord.map(([pKeep, other, pOther]) => {
        const label = pOther > pKeep + keepConfidence ? id2label[other] : "$KEEP";
        return label !== "$KEEP" && sentenceError >= minErrorProb && pOther >= minErrorProb ? label : "$KEEP";
      }));
    }

    // Edits on each original text; only sentences that changed in a pass are tagged again, as in the original.
    async function correct(texts, { keepConfidence = 0, minErrorProb = 0.6, iterations = 5, batchSize = 32 } = {}) {
      const allWords = texts.map((t) => splitWords(t));
      const states = allWords.map((ws) => [["$START", null], ...ws.map((w, k) => [w[0], k])]);
      let active = states.map((_, k) => k);
      for (let pass = 0; pass < iterations && active.length; pass++) {
        const still = [];
        for (let s = 0; s < active.length; s += batchSize) {
          const chunk = active.slice(s, s + batchSize);
          const tags = await tag(chunk.map((k) => states[k].map(([t]) => t)), keepConfidence, minErrorProb);
          chunk.forEach((k, i) => {
            const next = applyLabels(states[k], tags[i], decode);
            if (next.map(([t]) => t).join("\u0000") !== states[k].map(([t]) => t).join("\u0000")) still.push(k);
            states[k] = next;
          });
        }
        active = still;
      }
      return texts.map((text, k) => editsBetween(text, allWords[k], states[k].map(([t]) => t).filter((t) => t !== "$START")));
    }

    // The hidden vector at the first piece of each word of a token list the model has read (with "$START" first), or null.
    function vectorsFor(tokens) {
      const h = hiddenCache.get(JSON.stringify(tokens));
      if (!h) return null;
      return (pos) => {
        const j = h.owners.findIndex((w) => w === pos + 1);
        return j < 0 ? null : h.data.subarray(j * h.dim, (j + 1) * h.dim);
      };
    }

    // Per word of a token list the model has read ("$START" first, not counted), its TOP likeliest labels as a Map {label id:
    // probability}, missing for words past the model's cut; null if the list wasn't read lately.
    function labelsFor(tokens) {
      const scored = cache.get(JSON.stringify(tokens));
      if (!scored) return null;
      const out = [];
      scored[2].forEach((owner, n) => { if (owner > 0) out[owner - 1] = scored[1][n][3]; });
      return out;
    }

    // The label probabilities (labelsFor) of each token list, the lists not yet read scored now in one batch: keep_rerank puts
    // a word's best candidates into its sentence and reads the $KEEP probability at the word in each.
    async function labelsOf(lists) {
      await scores(lists);
      return lists.map(labelsFor);
    }

    // The hidden vectors of any token list ("$START" first), read now if not yet read: the punctuation head's input.
    async function read(tokens) {
      await scores([tokens]);
      return vectorsFor(tokens);
    }

    // Whether every word of a text reaches the model: past maxLength pieces the rest is cut off and goes unchecked .
    function fits(text) {
      const words = splitWords(text);
      return encode(["$START", ...words.map((w) => w[0])], maxLength).owners.includes(words.length);
    }

    return { correct, vectorsFor, labelsFor, labelsOf, read, fits };
  }

  return { create };
})();
