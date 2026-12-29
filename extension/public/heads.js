// The heads on the fixed encoder in the extension: small two-layer networks (768 -> 256 -> k, GELU) that read the browser model's
// last hidden layer, from the same model pass as the tags. Weights and settings come from nitpicky_model/export_heads.py
// (head-<name>.json next to the model). The sound-alike head here matches nitpicky_model/soundalike.py's candidates; which candidates
// are applied (per-set thresholds, no capitalized word inside a sentence, no hyphen-joined word, nothing another edit touches) matches
// nitpicky_eval/easy_merge.py.
globalThis.NitpickyHeads = (() => {
  function floats(b64) {
    const bin = atob(b64), bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    return new Float32Array(bytes.buffer);
  }

  // erf by Abramowitz and Stegun 7.1.26 (error under 1.5e-7): PyTorch's GELU is the exact, erf-based one.
  function erf(x) {
    const s = Math.sign(x), a = Math.abs(x), t = 1 / (1 + 0.3275911 * a);
    const y = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-a * a);
    return s * y;
  }
  const gelu = (x) => 0.5 * x * (1 + erf(x / Math.SQRT2));

  // A head's logits for one hidden vector (Float32Array of the model's width).
  function network(doc) {
    const [d, h, k] = doc.shape, w1 = floats(doc.w1), b1 = floats(doc.b1), w2 = floats(doc.w2), b2 = floats(doc.b2);
    return (vec) => {
      const mid = new Float32Array(h);
      for (let i = 0; i < h; i++) {
        let s = b1[i];
        for (let j = 0; j < d; j++) s += w1[i * d + j] * vec[j];
        mid[i] = gelu(s);
      }
      const out = new Float32Array(k);
      for (let i = 0; i < k; i++) {
        let s = b2[i];
        for (let j = 0; j < h; j++) s += w2[i * h + j] * mid[j];
        out[i] = s;
      }
      return out;
    };
  }

  function softmax(values) {
    const top = Math.max(...values), e = values.map((v) => Math.exp(v - top)), sum = e.reduce((a, b) => a + b, 0);
    return e.map((v) => v / sum);
  }

  // Sound-alike head: every confusion-set word (longest member first, as nitpicky_data/soundalike.find) where the head prefers
  // another member of its set, with that member's probability and the set.
  function soundalike(doc) {
    const run = network(doc), members = doc.members, sets = doc.sets;
    const setOf = new Map();
    sets.forEach((s, k) => s.forEach((m) => setOf.set(m, k)));
    const byLength = members.map((m, i) => [m, i]).sort((a, b) => b[0].length - a[0].length);
    const thresholds = new Map(Object.entries(doc.thresholds || {}).map(([k, v]) => [Number(k), v]));

    function find(tokens) {
      const low = tokens.map((t) => t.toLowerCase()), out = [];
      for (let k = 0; k < tokens.length; k++) {
        for (const [m, id] of byLength) {
          if (m.every((t, i) => low[k + i] === t)) {
            out.push([k, id]);
            k += m.length - 1;
            break;
          }
        }
      }
      return out;
    }

    // words: [[text, start, end]]; vectorAt(position) -> the hidden vector at the word's first piece, or null.
    function candidates(text, words, vectorAt) {
      const found = [];
      for (const [pos, shown] of find(words.map((w) => w[0]))) {
        const vec = vectorAt(pos);
        if (!vec) continue;
        const k = setOf.get(shown), allowed = sets[k], logits = run(vec);
        const probs = softmax(allowed.map((m) => logits[m]));
        let bestAt = 0;
        probs.forEach((p, i) => { if (p > probs[bestAt]) bestAt = i; });
        const best = allowed[bestAt];
        if (best === shown) continue;
        const start = words[pos][1], end = words[pos + members[shown].length - 1][2];
        let replacement = members[best].map((t, n) => (t.startsWith("'") ? t : (n ? " " + t : t))).join("");
        if (/^[A-Z]/.test(text.slice(start, end))) replacement = replacement[0].toUpperCase() + replacement.slice(1);
        found.push({ start, end, replacement, p: probs[bestAt], set: k });
      }
      return found;
    }

    // Candidates above their set's threshold that are safe to apply (easy_merge.sound_ok), as span edits.
    // R (rules.js): rule "names" off = a capitalized word in the middle of a sentence may be swapped too (sound_ok's capital guard).
    function edits(text, cands, R) {
      const names = globalThis.NitpickyRules.on(R, "names");
      return cands.filter((c) => {
        if (c.p < (thresholds.get(c.set) ?? 1.01)) return false;
        if (text[c.start - 1] === "-" || text[c.end] === "-") return false;
        const before = text.slice(0, c.start).trimEnd();
        const mid = before.length > 0 && !".!?:\"'“‘(".includes(before[before.length - 1]) && !before.endsWith("...");
        return !(names && /^[A-Z]/.test(text.slice(c.start, c.end)) && mid);
      }).map(({ start, end, replacement }) => ({ start, end, replacement }));
    }

    // a set's threshold (1.01: never), for agree_case
    return { candidates, edits, find, threshold: (set) => thresholds.get(set) ?? 1.01 };
  }

  // Possessive head (nitpicky_model/possessive.py): for each -s word, keep / 's / s' from the hidden vector at its first piece.
  // edits() applies the sure ones with the Python guards: no capitalized word or inner capital (names ending in -s), the word and its
  // singular in the spelling dictionary, and a next word that could start the owned noun (not a function word or an inflected verb).
  // known: NitpickySpell.known; inflected: Set of verb forms other than the base, from verb-form-vocab.txt.
  function possessive(doc, known, inflected) {
    const run = network(doc), stop = new Set(doc.stop), fn = new Set(doc.function), threshold = doc.threshold ?? 1.01;
    const candidate = (w) => /^\p{L}+$/u.test(w) && w.length >= 3 && w.toLowerCase().endsWith("s") && !stop.has(w.toLowerCase())
      && !(/\p{Lu}/u.test(w) && !/\p{Ll}/u.test(w));

    function candidates(text, words, vectorAt) {
      const out = [];
      words.forEach(([word, start, end], pos) => {
        if (!candidate(word) || ["'", "’"].includes(text[end])) return;
        const vec = vectorAt(pos);
        if (!vec) return;
        const [pKeep, pS, pSp] = softmax(Array.from(run(vec)));
        out.push({ start, end, word, pKeep, pS, pSp });
      });
      return out;
    }

    function plausible(text, c, best) {
      if (!known(c.word) || (best === 1 && !known(c.word.slice(0, -1)))) return false;
      const after = text.slice(c.end).match(/^\s+([A-Za-z][A-Za-z'-]*)/);
      if (!after) return false;
      const next = after[1].toLowerCase();
      return !fn.has(next) && !inflected.has(next);
    }

    function edits(text, cands) {
      const out = [];
      for (const c of cands) {
        if (/\p{Lu}/u.test(c.word.slice(1)) || /^\p{Lu}/u.test(c.word)) continue;
        const best = c.pS >= c.pSp ? 1 : 2;
        if (Math.max(c.pS, c.pSp) < threshold || !plausible(text, c, best)) continue;
        if (text[c.start - 1] === "-" || text[c.end] === "-") continue;  // easy_merge.merge: not inside a hyphen-joined word
        out.push({ start: c.start, end: c.end, replacement: best === 1 ? c.word.slice(0, -1) + "'s" : c.word + "'" });
      }
      return out;
    }

    return { candidates, edits };
  }

  // The punctuation head as the run-on scorer (nitpicky_model/punct_head.py): per word [p(none), p(comma), p(full stop), p(question)],
  // read in overlapping windows of 60 words, each word scored in the window where it sits furthest from an edge.
  // read(tokens) -> (position -> vector): tagger-engine.js's read.
  function punctScorer(doc, read, window = 60, overlap = 15) {
    const run = network(doc);
    async function probs(words) {
      const at = await read(["$START", ...words]);
      return words.map((_, k) => { const v = at && at(k); return v ? Array.from(softmax(Array.from(run(v)))) : [1, 0, 0, 0]; });
    }
    return async (words) => {
      if (words.length <= window) return probs(words);
      const out = new Array(words.length).fill(null);
      for (let start = 0; start < words.length; start += window - overlap) {
        const part = await probs(words.slice(start, start + window));
        part.forEach((p, k) => { if (out[start + k] === null || k >= Math.floor(overlap / 2)) out[start + k] = p; });
        if (start + window >= words.length) break;
      }
      return out;
    };
  }

  return { network, softmax, soundalike, possessive, punctScorer, floats };
})();
