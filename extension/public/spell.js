// The spelling layer in the extension: a port of nitpicky_model/spell.py's candidates() and
// nitpicky_eval/easy_merge.py's spelling_edits(), with their data and settings from spelling.json (nitpicky_model/export_spelling.py).
// Only sure fixes are applied, as in the Python tier; lists of choices are the writer's call. Ties between candidates can order
// differently than Python (its sets have no fixed order), which only ever affects lists, never a sure fix.
// spelling.json's `flags` turn on spell.py's adopted FLAGS (none without them):
// skip (inline code, chat abbreviations, words drawn out at the end), quoted (a word alone in quotes), channel (every lexicon word
// within 2 edits, 3 from LONG_EDITS_AT letters, ranked by its `channel` error model, web counts and, with context, the main tagger's
// label probabilities), and spell_first and lower_guard, which grammar-engine.js applies. Context is ported with skip only.
// spelling.json's `sp` / `sp_browser` (spell.SP1 / spell.SP_BROWSER: "common", "vowelless", "foreign_text", "listed_caps", "real", "starts", "used", "listed"), `sp_common`,
// `sp_foreign_min` and `bf` (agree_case, keep_rerank, rerank_order, and the rerank's k, w, clamp) switch those parts on; a file without
// them has them off. The tier picks the set: the extension's is `sp_browser` (SP1 minus "common", since its MLM is the lighter one),
// globalThis.NITPICKY_TIER = "desk" picks the desktop's `sp` (the parity tests do). keep_rerank reads the main tagger on the top k
// candidates put into the sentence: edits() takes `keep(sentences, start) -> [$KEEP probability at start in each]`, editsAsync()'s may be async.
globalThis.NitpickySpell = (() => {
  const LETTERS = "abcdefghijklmnopqrstuvwxyz";
  const QUOTES = ["\"", "'", "\u201c", "\u201d", "\u2018", "\u2019"];  // easy_merge.QUOTES
  let words = null, lower = null, counts = null, pairs = null, misspellings = null, S = null, informal = null;
  let F = {}, chat = new Set(), channel = null, lexicon = null, buckets = null, masks = null;
  let SP = new Set(), BF = {}, spCommon = 10, spForeignMin = 2, foreignLast = null, USE = {}, listed = new Map(), minedFixes = new Map();
  // Rule toggles (rules.js): `R` is the writer's override map, passed down from NitpickyGrammar.correct; none = the rules as shipped.
  const on = (R, id) => globalThis.NitpickyRules.on(R, id);

  function load(doc, tier = globalThis.NITPICKY_TIER) {
    words = new Set(doc.words);
    lower = new Set(doc.words.map((w) => w.toLowerCase()));
    counts = new Map(Object.entries(doc.counts));
    pairs = new Map(Object.entries(doc.pairs));
    misspellings = new Set(doc.misspellings);
    S = doc.settings;
    informal = new Set(doc.informal);
    F = doc.flags || {};
    chat = new Set(doc.chat || []);
    const parts = tier === "desk" ? doc.sp : doc.sp_browser;
    SP = new Set(Object.keys(parts || {}).filter((p) => parts[p]));
    spCommon = doc.sp_common ?? 10;
    spForeignMin = doc.sp_foreign_min ?? 2;
    BF = doc.bf || {};
    listed = new Map(Object.entries(doc.listed || {}));
    minedFixes = new Map(Object.entries(doc.mined || {}));
    USE = Object.fromEntries(Object.entries(doc.use || {}).map(([k, list]) => [k, ` ${list} `]));  // searched as text: a Map of 310,000 words would take far more memory
    foreignLast = null;  // the memo of foreignText belongs to the data it was asked of
    channel = lexicon = buckets = masks = null;
    if (F.channel) {
      channel = { edits: new Map(Object.entries(doc.channel.edits)), chars: new Map(Object.entries(doc.channel.chars)), drops: 0 };
      for (const [key, n] of channel.edits) if (key.startsWith("del|") && key.endsWith("|'")) channel.drops += n;
      // spell.py lexicon(): dictionary words seen in web text that the dictionary has in lowercase (a name it has only
      // capitalized, "Emma", is never offered), ASCII, under their key without apostrophes; keys by length
      lexicon = new Map();
      buckets = [];
      for (const w of words) {
        if (w !== w.toLowerCase() || count(w) < S.LEXICON_MIN || !/^[\x00-\x7f]*$/.test(w)) continue;
        const key = w.replaceAll("'", "");
        if (!lexicon.has(key)) { lexicon.set(key, []); (buckets[key.length] ||= []).push(key); }
        lexicon.get(key).push(w);
      }
      masks = buckets.map((keys) => keys && Int32Array.from(keys, letterMask));
    }
  }

  const known = (w) => words.has(w) || lower.has(w.toLowerCase());
  const count = (w) => counts.get(w) || 0;
  const inUse = (list, w) => !!USE[list] && USE[list].includes(` ${w} `);  // spell.py uses(): "slips", "used" and "starts"
  const pairCount = (p) => pairs.get(p) || 0;
  const opensSentence = (before) => !/[\p{L}\p{N}_]/u.test(before) || /[.!?]["')\]]*\s+$/.test(before);  // spelling_edits' `start`
  // spell.py after_title: a title, an abbreviation or an initial and its full stop, so a Capitalized word next is a name ("Dr. Failey").
  const NO_STOP = new Set("al approx capt cf cmdr col dr e.g etc fig gen gov hon i.e jr lt maj messrs mr mrs ms mx ph.d pres prof rep rev sen sgt sr st vs".split(" "));
  function afterTitle(before) {
    const word = before.match(/(?<![\p{L}\p{N}_.])([\p{L}\p{N}_.]*)\.["')\]]*\s+$/u)?.[1];
    return word !== undefined && (NO_STOP.has(word.toLowerCase()) || /^(?:\p{L}\.)*\p{L}$/u.test(word));
  }
  const isAlpha = (w) => /^\p{L}+$/u.test(w);
  const isLower = (w) => /\p{Ll}/u.test(w) && !/\p{Lu}|\p{Lt}/u.test(w);
  const isUpper = (w) => /\p{Lu}/u.test(w) && !/\p{Ll}/u.test(w);

  function oneEdit(word) {
    const out = new Set();
    for (let i = 0; i <= word.length; i++) {
      const a = word.slice(0, i), b = word.slice(i);
      if (b) out.add(a + b.slice(1));
      if (b.length > 1) out.add(a + b[1] + b[0] + b.slice(2));
      for (const c of LETTERS) {
        if (b) out.add(a + c + b.slice(1));
        out.add(a + c + b);
      }
    }
    out.delete(word);
    return out;
  }

  const LONG_WORD = 20;  // letters (spell.py)
  function twoEdits(word) {
    const out = new Set();
    for (const w1 of oneEdit(word)) for (const w2 of oneEdit(w1)) if (lower.has(w2)) out.add(w2);
    out.delete(word);
    return out;
  }

  function sameCase(source, word) {
    if (isUpper(source) && source.length > 1) return word.toUpperCase();
    return /^\p{Lu}/u.test(source) ? word[0].toUpperCase() + word.slice(1) : word;
  }

  function soundKey(word) {
    let w = word.toLowerCase().replaceAll("'", "");
    for (const [a, b] of [["ph", "f"], ["ck", "k"], ["tion", "shn"], ["ssion", "shn"], ["sion", "shn"], ["cion", "shn"], ["th", "0"], ["wh", "w"],
                          ["qu", "kw"], ["x", "ks"]]) w = w.replaceAll(a, b);
    w = w.replace(/c(?=[eiy])/g, "s").replaceAll("c", "k").replaceAll("q", "k").replaceAll("z", "s");
    w = w.replace(/(.)\1+/g, "$1");
    return w.slice(0, 1) + w.slice(1).replace(/[aeiouy]/g, "");
  }

  function split(word) {
    if (known(word)) return null;
    const digits = word.match(/^([A-Za-z]+)(\d+)$|^(\d+)([A-Za-z]+)$/);
    if (digits) {
      const [a, b] = digits.slice(1).filter(Boolean);
      return known(a) || known(b) ? `${a} ${b}` : null;
    }
    if (!isAlpha(word)) return null;
    const options = [];
    for (let i = 1; i < word.length; i++) {
      const a = word.slice(0, i), b = word.slice(i);
      if (known(a) && known(b) && (a.length > 1 || "aAI".includes(word[0])) && (b.length > 1 || "aAI".includes(b))) options.push([a, b]);
    }
    if (!options.length) return null;
    // Python: max by (the rarer half's count, the pair itself) — ties go to the later pair in string order.
    const key = ([a, b]) => Math.min(count(a.toLowerCase()), count(b.toLowerCase()));
    const best = options.reduce((m, o) => (key(o) > key(m) || (key(o) === key(m) && `${o}` > `${m}`) ? o : m));
    return `${best[0]} ${best[1]}`;
  }

  // nitpicky_model/spell.py candidates(): up to k ranked fixes, and whether the first is sure; null if it isn't a misspelling.
  // context (flag 4, with flag 13): options -> {option: score} from the main tagger's label probabilities (contextFor).
  // where: [sentence, start, end] of the word, for keep_rerank (only with context): the answer may then be {ask, finish}, the
  // sentences whose keep probability is wanted and the function that finishes the choice with them (edits() drives it).
  // start: the word opens a sentence (SP "starts": a Capitalized one is checked there when its use says it is a slip).
  function candidates(word, left = "", right = "", k = 3, margin = 2.0, context = null, where = null, R = undefined, start = false) {
    // rule "names": off = a capitalized word ("Cach") is checked anywhere, not only where the dictionary lacks it in lowercase (spell.py's `title`)
    const capital = /^\p{Lu}/u.test(word) && isLower(word.slice(1));
    // SP "listed_caps": a listed misspelling is no name, even Capitalized ("Nowdays" opening a sentence); only the listed words
    const title = capital && (!on(R, "names") || SP.has("listed_caps") && misspellings.has(word.toLowerCase()));
    const opens = capital && !title && start && SP.has("starts") && word.length > 3;
    if (irregular(word, R)) return null;
    if (!isAlpha(word) || known(word) || word.length < 3 || !(isLower(word) || title || opens) || informal.has(word)) return null;
    if (F.skip && on(R, "chat-words") && (chat.has(word.toLowerCase()) || /(.)\1\1$/.test(word))) return null;  // "yasss", "sooo": drawn out on purpose
    const w = word.toLowerCase();
    if (mined(w)) return { words: [sameCase(word, mined(w))], sure: true };
    left = left.toLowerCase();
    right = right.toLowerCase();
    const apostrophe = [];
    for (let i = 1; i < w.length; i++) {
      const c = w.slice(0, i) + "'" + w.slice(i);
      if (lower.has(c) && count(c) >= S.APOSTROPHE_MIN) apostrophe.push(c);
    }
    if (apostrophe.length) return { words: [sameCase(word, apostrophe.reduce((m, c) => (count(c) > count(m) ? c : m)))], sure: true };
    const viaChannel = F.channel && on(R, "channel"), withContext = F.context && on(R, "context");
    const minLen = viaChannel ? S.CHANNEL_COMMON_MIN_LEN : S.COMMON_MIN_LEN;
    if (S.COMMON_RULE && w.length >= minLen && count(w) >= S.COMMON_UNKNOWN && !misspellings.has(w) && !(SP.has("real") && inUse("slips", w))) return null;
    if (viaChannel) {
      // SP "listed": the list's one correction where the layer isn't sure. SP "used": a word of its own ("submachine" is no "submarine") is left.
      const settle = (c) => {
        if (SP.has("listed") && !opens && !(c && c.sure) && listed.has(w)) return { words: [sameCase(word, listed.get(w))], sure: true };
        return SP.has("used") && c && !misspellings.has(w) && inUse("used", w) && !spSame(word, c.words[0]) ? null : c;
      };
      const c = channelPick(word, w, withContext ? context : null, withContext && context ? where : null, R, opens);
      return c && c.ask ? { ask: c.ask, finish: (keeps) => settle(c.finish(keeps)) } : settle(c);
    }
    const found = new Map();
    // Two-letter edits grow with the square of the length: skipped above LONG_WORD letters (spell.py), so a keysmash can't stall.
    if ([...w].length <= LONG_WORD) for (const c of twoEdits(w)) if (soundKey(c) === soundKey(w)) found.set(c, 2);
    for (const c of oneEdit(w)) if (lower.has(c) && !(S.FIRST_LETTER_RULE && c === w.slice(1) && w[0] !== w[1])) found.set(c, 1);
    const s = split(w);
    if (s && s.includes(" ") && pairCount(s) >= S.SPLIT_PAIR_MIN) found.set(s, 1);
    if (!found.size) return null;
    const ln = (x) => Math.log(x + 1);
    const score = (c) => {
      const parts = c.split(" "), first = parts[0], last = parts[parts.length - 1];
      let v = ln(count(first)) + 2 * ln(pairCount(`${left} ${first}`)) + 2 * ln(pairCount(`${last} ${right}`));
      if (parts.length === 2) v = Math.min(v, ln(count(last)) + 2 * ln(pairCount(`${first} ${last}`)) + 2 * ln(pairCount(`${last} ${right}`)));
      return v - 2.0 * (found.get(c) - 1) + (soundKey(c.replaceAll(" ", "")) === soundKey(w) ? S.SOUND_BONUS : 0);
    };
    const ranked = [...found.keys()].sort((a, b) => score(b) - score(a));
    if (count(ranked[0].split(" ")[0]) < S.RATIO_MIN * Math.max(count(w), 1)) return null;
    const need = margin + (found.get(ranked[0]) === 2 ? S.TWO_EDIT_EXTRA : 0);
    const sure = (ranked.length === 1 || score(ranked[0]) - score(ranked[1]) >= need)
      && !(found.get(ranked[0]) === 2 && count(ranked[0].split(" ")[0]) < S.TWO_EDIT_MIN_COUNT);
    const shown = ranked.filter((c) => count(c.split(" ")[0]) >= S.CHOICE_MIN_COUNT).slice(0, k);
    const cased = (c) => (c.includes(" ") ? sameCase(word, c.split(" ")[0]) + " " + c.split(" ")[1] : sameCase(word, c));
    return { words: (sure ? ranked.slice(0, 1) : (shown.length ? shown : ranked.slice(0, 1))).map(cased), sure };
  }

  // Optimal string alignment distance (letter swaps count one) if it is at most `max`, else max + 1: a DP over the band
  // |i - j| <= max, stopped once two rows in a row are past `max` (a swap can step over one row). rapidfuzz's OSA.distance.
  const BIG = 1 << 20, ROWS = [new Int32Array(128), new Int32Array(128), new Int32Array(128)];
  function osaWithin(a, b, max) {
    const n = a.length, m = b.length;
    if (Math.abs(n - m) > max) return max + 1;
    if (m + 2 > ROWS[0].length) for (let r = 0; r < 3; r++) ROWS[r] = new Int32Array(m + 2);
    let [prev2, prev, cur] = ROWS;
    for (let j = 0; j <= Math.min(m, max) + 1 && j <= m; j++) prev[j] = j;
    if (max + 1 <= m) prev[max + 1] = BIG;
    let prevMin = 0;
    for (let i = 1; i <= n; i++) {
      const lo = Math.max(1, i - max), hi = Math.min(m, i + max);
      cur[lo - 1] = lo === 1 ? i : BIG;
      let rowMin = lo === 1 ? i : BIG;
      for (let j = lo; j <= hi; j++) {
        let v = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a.charCodeAt(i - 1) === b.charCodeAt(j - 1) ? 0 : 1));
        if (i > 1 && j > 1 && a.charCodeAt(i - 1) === b.charCodeAt(j - 2) && a.charCodeAt(i - 2) === b.charCodeAt(j - 1)) v = Math.min(v, prev2[j - 2] + 1);
        cur[j] = v;
        if (v < rowMin) rowMin = v;
      }
      if (hi + 1 <= m) cur[hi + 1] = BIG;
      if (rowMin > max && prevMin >= max) return max + 1;
      prevMin = rowMin;
      const spare = prev2;
      prev2 = prev;
      prev = cur;
      cur = spare;
    }
    return Math.min(prev[m], max + 1);
  }

  // The letters a-z a word has, as bits. A letter one string has and the other lacks costs an edit, and a substitution covers at
  // most one of each side, so OSA distance >= the larger count: an exact filter before the scan's DP.
  function letterMask(w) {
    let m = 0;
    for (let i = 0; i < w.length; i++) { const c = w.charCodeAt(i) - 97; if (c >= 0 && c < 26) m |= 1 << c; }
    return m;
  }
  function bits(x) {
    x -= (x >>> 1) & 0x55555555;
    x = (x & 0x33333333) + ((x >>> 2) & 0x33333333);
    return (((x + (x >>> 4)) & 0x0f0f0f0f) * 0x01010101) >>> 24;
  }

  // spell.py align(): how a typist turned `word` into `typo`, as an optimal string alignment's edits ("^": the word's start).
  function align(typo, word) {
    const n = word.length, m = typo.length, w = "^" + word;
    const d = Array.from({ length: n + 1 }, (_, i) => Array.from({ length: m + 1 }, (_, j) => (i * j ? 0 : i + j)));
    const swap = (i, j) => i > 1 && j > 1 && word[i - 1] === typo[j - 2] && word[i - 2] === typo[j - 1] && word[i - 1] !== word[i - 2];
    for (let i = 1; i <= n; i++) {
      for (let j = 1; j <= m; j++) {
        d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (word[i - 1] !== typo[j - 1] ? 1 : 0), swap(i, j) ? d[i - 2][j - 2] + 1 : n + m);
      }
    }
    const ops = [];
    let i = n, j = m;
    while (i || j) {
      if (i && j && word[i - 1] === typo[j - 1] && d[i][j] === d[i - 1][j - 1]) { i--; j--; }
      else if (swap(i, j) && d[i][j] === d[i - 2][j - 2] + 1) { ops.push(["trans", word[i - 2], word[i - 1]]); i -= 2; j -= 2; }
      else if (i && j && d[i][j] === d[i - 1][j - 1] + 1) { ops.push(["sub", word[i - 1], typo[j - 1]]); i--; j--; }
      else if (i && d[i][j] === d[i - 1][j] + 1) { ops.push(["del", w[i - 1], word[i - 1]]); i--; }
      else { ops.push(["ins", w[i], typo[j - 1]]); j--; }
    }
    return ops;
  }

  // spell.py channel_logp(): log P(typo | word) under the error model; a word's apostrophe the typo lacks is one drop.
  function channelLogp(typo, word) {
    const { edits: E, chars: C } = channel;
    if (word.includes("'") && !typo.includes("'")) {
      const rate = Math.log((channel.drops + 0.5) / ((C.get("'") || 0) + 15));
      return (word.split("'").length - 1) * rate + channelLogp(typo, word.replaceAll("'", ""));
    }
    let sum = 0;
    for (const [op, a, b] of align(typo, word)) {
      sum += Math.log(((E.get(`${op}|${a}|${b}`) || 0) + 0.5) / ((C.get(op === "del" || op === "trans" ? a + b : a) || 0) + 15));
    }
    return sum;
  }

  // spell.py channel_pick's order: the higher rank first, ties in string order (the same candidates always come out the same way).
  const order = (r) => (a, b) => (r.get(a) > r.get(b) ? -1 : r.get(a) < r.get(b) ? 1 : a < b ? -1 : a > b ? 1 : 0);
  // keep_rerank's re-sort: the k best get w times the logit of their keep probability (clamped to +-clamp) added to their rank, and
  // are sorted again; the rest follow in their order. Returns the list and the new ranks.
  function rerankTop(ranked, rank, keeps, k, w, clamp) {
    const again = new Map(rank), top = ranked.slice(0, k);
    top.forEach((c, i) => {
      const p = Math.min(Math.max(keeps[i], 1e-6), 1 - 1e-6);
      again.set(c, again.get(c) + w * Math.max(-clamp, Math.min(clamp, Math.log(p / (1 - p)))));
    });
    return { list: [...top].sort(order(again)).concat(ranked.slice(k)), rank: again };
  }

  // spell.py same_word(): the same first letters (3 or more), then an ending each
  const FORM_ENDINGS = new Set(["", "s", "es", "d", "ed", "ing", "r", "er", "ly", "y", "ies", "ied", "e", "n", "'s", "al", "ion", "or"]), INFLECT_GAP = 12;
  function sameWord(a, b) {
    let n = 0;
    while (n < a.length && a[n] === b[n]) n++;
    return a !== b && n >= 3 && FORM_ENDINGS.has(a.slice(n)) && FORM_ENDINGS.has(b.slice(n));
  }
  // spell.py keep_ending() (SP "inflect"): of two forms of one word, the one with the typo's last two letters goes first ("senarios": "scenarios", not "scenario")
  function keepEnding(w, list, rank, k = BF.k) {
    const first = list[0], end = w.slice(-2), away = (c) => osaWithin(w.replaceAll("'", ""), c.replaceAll("'", ""), 3);
    if (first.includes(" ") || first.slice(-2) === end) return list;
    const other = list.slice(1, k).find((c) => !c.includes(" ") && c.slice(-2) === end && sameWord(c, first) && away(c) <= away(first)
      && rank.get(first) - rank.get(c) <= INFLECT_GAP);
    return other ? [other, ...list.filter((c) => c !== other)] : list;
  }

  // spell.py rare_use(): slips of the dictionary words in reach more than explain how often w is seen.
  function rareUse(w, found) {
    const near = [...found].filter((c) => !c.includes(" "));
    return near.length > 0 && !inUse("used", w) && !inUse("starts", w)
      && Math.log(4) - Math.max(...near.map((c) => Math.log(100 * Math.max(count(c), 1)) + channelLogp(w, c))) < S.START_USE;
  }

  // spell.py channel_pick() (flag 13): every lexicon word within 2 edits (3 from LONG_EDITS_AT letters) or a common two-word split,
  // ranked by log P(typo | word) + FREQ_WEIGHT log count + CONTEXT_WEIGHT context. CHANNEL_MARGIN is 0, so the first is always sure.
  // opens: a Capitalized word that opens a sentence, checked only when slips more than explain its use.
  function channelPick(word, w, context, where, R, opens = false) {
    const cut = w.length < S.LONG_EDITS_AT ? 2 : 3, found = new Set();
    const mine = letterMask(w);
    for (let n = Math.max(1, w.length - cut); n <= w.length + cut; n++) {
      const keys = buckets[n] || [], m = masks[n];
      for (let i = 0; i < keys.length; i++) {
        if (bits(m[i] & ~mine) > cut || bits(mine & ~m[i]) > cut || osaWithin(w, keys[i], cut) > cut) continue;
        for (const c of lexicon.get(keys[i])) found.add(c);
      }
    }
    found.delete(w);
    if (S.FIRST_LETTER_RULE && w[0] !== w.slice(1, 2)) found.delete(w.slice(1));
    const s = split(w);
    if (s && s.includes(" ") && pairCount(s) >= S.SPLIT_PAIR_MIN) found.add(s);
    if (F.affix && on(R, "affix")) for (const c of [...found]) if (!keepsAffix(w, c)) found.delete(c);  // Affixes, risky fixes and other languages
    if (!found.size || (opens && !rareUse(w, found))) return null;
    const cased = (c) => (c.includes(" ") ? sameCase(word, c.split(" ")[0]) + " " + c.split(" ")[1] : sameCase(word, c));
    const model = context ? context([...found].map(cased)) : {};
    const rank = new Map([...found].map((c) => [c, channelLogp(w, c) + S.FREQ_WEIGHT * Math.log(count(c.split(" ")[0]) + 1)
      + S.CONTEXT_WEIGHT * (model[cased(c)] ?? 0)]));
    const ranked = [...found].sort(order(rank));
    // spell.py channel_pick's decide(): the first of `list` if it is commoner than the word by RATIO_MIN
    const decide = (list, r) => {
      if (count(list[0].split(" ")[0]) < S.RATIO_MIN * Math.max(count(w), 1)) return null;
      // "risky": a new first letter or 3+ changes must beat a runner-up by RISKY_GAP; otherwise the writer gets a list
      if (F.risky && on(R, "risky") && risky(w, list[0]) && !(list.length > 1 && r.get(list[0]) - r.get(list[1]) >= S.RISKY_GAP)) {
        const shown = list.filter((c) => count(c.split(" ")[0]) >= S.CHOICE_MIN_COUNT).slice(0, 3);
        return { words: (shown.length ? shown : list.slice(0, 1)).map(cased), sure: false };
      }
      return { words: [cased(list[0])], sure: true };
    };
    const before = decide(ranked, rank);
    if (!BF.keep_rerank || !where) return before;
    if (BF.rerank_order && !(before && before.sure)) return before;  // the reading picks WHICH word, never WHETHER
    // "keep_rerank": the k best are put in the sentence and the main tagger reads each in place; its keep probability (as a
    // logit clamped to +-clamp) is added at weight w ("motives denigy the": density 0.54, deny 0.999).
    const top = ranked.slice(0, BF.k), [sentence, start, end] = where;
    return { ask: top.map((c) => sentence.slice(0, start) + cased(c) + sentence.slice(end)), finish: (keeps) => {
      const again = rerankTop(ranked, rank, keeps, BF.k, BF.w, BF.clamp);
      return decide(SP.has("inflect") ? keepEnding(w, again.list, again.rank) : again.list, again.rank);
    } };
  }

  // everyday_mlm.candidates' search (mlm.js): the lexicon words whose key (without apostrophes) is within `cut` OSA edits of `key`.
  function lexiconNear(key, cut) {
    const mine = letterMask(key), found = [];
    for (let n = Math.max(1, key.length - cut); n <= key.length + cut; n++) {
      const keys = buckets[n] || [], m = masks[n];
      for (let i = 0; i < keys.length; i++) {
        if (bits(m[i] & ~mine) > cut || bits(mine & ~m[i]) > cut || osaWithin(key, keys[i], cut) > cut) continue;
        found.push(...lexicon.get(keys[i]));
      }
    }
    return found;
  }

  // spell.py's affix and foreign-text helpers.
  // risky(): the fix changes the word's first letter or 3+ letters (apostrophes and spaces aside).
  function risky(w, c) {
    const a = w.replaceAll("'", ""), b = c.replaceAll("'", "").replaceAll(" ", "");
    return a[0] !== b[0] || osaWithin(a, b, 2) > 2;
  }
  // keepsAffix(): false when old is one unknown word made of a productive affix on a lexicon word (4+ letters) and new drops it.
  const PREFIXES = ["un", "re", "dis", "pre", "non", "mis", "over", "under", "out", "co", "anti", "de", "sub", "super", "inter"];
  const SUFFIXES = ["ly", "ish", "ness"];
  function keepsAffix(old, neu) {
    const w = old.toLowerCase(), c = neu.toLowerCase();
    if (!isAlpha(w) || !isAlpha(c) || known(w)) return true;
    const stem = (s) => s.length >= 4 && lexicon.has(s);
    return !(PREFIXES.some((p) => w.startsWith(p) && stem(w.slice(p.length)) && !c.startsWith(p))
             || SUFFIXES.some((x) => w.endsWith(x) && stem(w.slice(0, -x.length)) && !c.endsWith(x)));
  }
  // foreign(): 3+ of the sentence's lowercase words (links, handles, tags left out) missing from the dictionary, a quarter of its
  // words or more; chat words and contractions without their apostrophe don't count, words with letters outside ASCII do.
  function foreign(text, minimum = S.FOREIGN_MIN, share = S.FOREIGN_SHARE) {
    const found = text.replace(/\S*[@#/:]\S*/g, " ").match(/[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu) || [];
    const contraction = (w) => [...Array(w.length).keys()].slice(1).some((i) => known(w.slice(0, i) + "'" + w.slice(i)));
    const odd = (w) => !/^[\x00-\x7f]*$/.test(w) || (isLower(w) && !known(w) && !chat.has(w) && !contraction(w));
    const n = found.filter(odd).length;
    return n >= minimum && n >= share * found.length;
  }

  // "foreign_text": the whole message asked with sp_foreign_min, remembered for the last message (one message, many sentences) until the
  // spelling data is loaded again.
  function foreignText(message) {
    if (!foreignLast || foreignLast[0] !== message) foreignLast = [message, foreign(message, spForeignMin)];
    return foreignLast[1];
  }

  // spell.py sp_leave(): a word missing from the dictionary that is the writer's term, name or abbreviation, so no edit may change
  // it: "common" (3+ letters seen sp_common+ times in web text, not a listed misspelling: "gow", "vid"), "vowelless" (a lowercase word
  // without a, e, i, o, u: "rlly", "pfp"). "derived" and "repeat" were measured, not adopted.
  // "terms": a technical word or name that human editors never correct ("ldap"), left by every part
  const term = (word) => SP.has("terms") && inUse("terms", word.toLowerCase());
  // spell.py irregular() (SP "irregular"): "teached" is left to the grammar model and the table of rule "overreg", which runs last
  const irregular = (word, R) => SP.has("irregular") && on(R, "overreg") && globalThis.NitpickyRulesNew.irregularTable().has(word.toLowerCase()) && !known(word);
  // spell.py mined() (SP "mined"): the correction editors agree on for this typo, or undefined
  const mined = (word) => (SP.has("mined") ? minedFixes.get(word.toLowerCase()) : undefined);
  // spell.py own_ending(): the layer's fix is one letter from the typed word and keeps its last two letters, the model's word is further away and doesn't;
  // SP "closer": the endings don't matter
  function ownEnding(word, model, fix) {
    const [w, m, f] = [word, model, fix].map((x) => x.toLowerCase());
    if (m !== f && f === mined(w)) return true;
    return [w, m, f].every((x) => /^[a-z]+$/.test(x)) && (SP.has("closer") || SP.has("ending") && f.slice(-2) === w.slice(-2) && m.slice(-2) !== w.slice(-2))
      && osaWithin(w, f, 1) === 1 && osaWithin(w, m, 1) > 1;
  }
  function spLeave(word, R) {
    const w = word.toLowerCase();
    if (!SP.size || !/^[a-z]+$/.test(w) || known(w) || mined(w)) return false;
    if (term(w)) return true;
    if (SP.has("common") && on(R, "web-words") && w.length >= 3 && count(w) >= spCommon && !misspellings.has(w)
      && !(SP.has("real") && w.length > 3 && inUse("slips", w))) return true;  // rule "web-words" (the desktop's set only)
    return SP.has("vowelless") && on(R, "abbreviations") && word === w && !/[aeiou]/.test(w);
  }
  // spell.py sp_same(): the word's letters survive in the replacement (an apostrophe, a space or a capital: "thats" -> "That's"),
  // so only respellings are blocked. A negative's agreement fix ("dont" -> "doesn't") and a dropped plural s ("informations" -> "information")
  // are fixes too (the meaning guard plan).
  const spSame = (word, replacement) => {
    const w = word.toLowerCase().replaceAll("'", ""), next = replacement.toLowerCase().replaceAll("’", "'");
    return next.replace(/[^a-z]/g, "").includes(w) || (w.endsWith("nt") && /n't\b/.test(next))
      || (w.endsWith("s") && NO_PLURAL.has(w.slice(0, -1)) && (next.match(/[a-z]+/g) || []).includes(w.slice(0, -1)));
  };
  // spell.py NO_PLURAL: nouns that take no -s, so "informations" -> "information" is a fix (not "thats" -> "that")
  const NO_PLURAL = new Set("information feedback advice equipment furniture homework luggage baggage knowledge software research evidence children women men people".split(" "));

  // spell.py context_scores() (flag 4): per option, log of the main tagger's probability at the misspelled word of replacing it
  // with the option's first token (as the tagger splits it: "don't" -> "do"). `words`: the tagger's [text, start, end]; `top`: per
  // word its 64 likeliest labels as a Map {label id: probability} (tagger-engine.js labelsFor), missing past the model's cut.
  function contextFor(words, top, label2id) {
    return (start, options) => {
      const k = words.findIndex(([, a, b]) => a <= start && start < b), at = k >= 0 && top ? top[k] : null;
      const out = {};
      for (const option of options) {
        if (!at) { out[option] = 0; continue; }
        let token = option.split(" ")[0];
        token = token.endsWith("n't") ? token.slice(0, -3) : token.split("'")[0];
        const id = label2id["$REPLACE_" + token] ?? label2id["$REPLACE_" + token.toLowerCase()];
        out[option] = Math.log((id === undefined ? 0 : at.get(id) || 0) + S.CONTEXT_FLOOR);
      }
      return out;
    };
  }

  const WORD = /[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu;
  const isDigit = (ch) => /^\p{Nd}$/u.test(ch);
  const isAlnum = (ch) => /^[\p{L}\p{N}]$/u.test(ch);

  // nitpicky_eval/easy_merge.py document(): a text's word counts and the words it ever capitalizes.
  function documentOf(text) {
    const counts = new Map(), capitalized = new Set();
    for (const m of text.matchAll(WORD)) {
      const w = m[0].toLowerCase();
      counts.set(w, (counts.get(w) || 0) + 1);
      if (m[0] !== w) capitalized.add(w);
    }
    return { counts, capitalized };
  }

  // nitpicky_eval/easy_merge.py spelling_edits(): sure fixes on words no other edit touches. doc: documentOf(the whole text), so a
  // word repeated anywhere counts as repeated (a name or term); guard: a repeated word is still fixed when the fix is sure and the
  // word is never capitalized in the document (learners repeat their typos; names are capitalized).
  // context: (start, options) -> scores (contextFor). keep (keep_rerank, only with context): (sentences, start) -> the main
  // tagger's $KEEP probability at start in each sentence; without it no rerank happens.
  function* walk(src, taken, doc, guard, context, rerank, R) {
    const found = [...src.matchAll(WORD)];
    const { counts: seen, capitalized } = doc || documentOf(src);
    const code = F.skip && on(R, "inline-code") ? [...src.matchAll(/`[^`]*`/g)].map((c) => [c.index, c.index + c[0].length]) : [];  // flag 8: the writer's code
    const out = [];
    for (const [k, m] of found.entries()) {
      const start = m.index, end = start + m[0].length;
      if (code.some(([a, b]) => a <= start && start < b)) continue;
      if (F.quoted && on(R, "quoted") && start > 0 && QUOTES.includes(src[start - 1]) && QUOTES.includes(src[end])) continue;  // a mention, as in: nor "cach"
      const before = src.slice(Math.max(0, start - 1), start), after = src.slice(end, end + 2);
      if (on(R, "identifiers") && ((before && ("@#/\\.:_-".includes(before) || isDigit(before))) || (after[0] && isDigit(after[0])) || after[0] === "_"
          || (after[0] && "@/.-".includes(after[0]) && after[1] && isAlnum(after[1])))) continue;
      if (taken.some(([a, b]) => start < b && a < end) || !/^[\x00-\x7f]*$/.test(m[0])) continue;
      if (on(R, "dropped-g") && ["'", "’"].includes(src[end])) continue;
      if (on(R, "names") && /^[A-Z]/.test(m[0]) && afterTitle(src.slice(0, start))) continue;
      const w = m[0].toLowerCase();
      const name = capitalized.has(w) && !(SP.has("listed_caps") && misspellings.has(w));  // SP listed_caps: a listed misspelling is no name
      if (seen.get(w) > 1 && on(R, "repeated-terms") && !(guard && !name)) continue;
      let c = candidates(m[0], k ? found[k - 1][0] : "", k + 1 < found.length ? found[k + 1][0] : "", 3, 2.0,
        context && ((options) => context(start, options)), rerank ? [src, start, end] : null, R, opensSentence(src.slice(0, start)));
      if (c && c.ask) c = c.finish(yield { sentences: c.ask, start });
      // A term or abbreviation the writer uses is left, unless the fix keeps its letters ("thats" -> "that's")
      if (c && c.sure && SP.size && !spSame(m[0], c.words[0]) && spLeave(m[0], R)) continue;
      if (c && c.sure) out.push({ start, end, replacement: c.words[0] });
    }
    return out;
  }

  function edits(src, taken, doc = null, guard = false, context = null, keep = null, R = undefined) {
    const run = walk(src, taken, doc, guard, context, !!(keep && BF.keep_rerank), R);
    let step = run.next();
    while (!step.done) step = run.next(keep(step.value.sentences, step.value.start));
    return step.value;
  }

  // Runs `walk(keep)` twice: first with a keep that only records the asks (and answers 0), then, after `batch(asks)` has answered them all in one
  // call (a list of answers, one per ask: [{sentences, start}]), with those answers. Which words a walk asks about does not depend on earlier
  // answers (only on the text and `taken`), so the second run asks the same things in the same order. A walk that asks nothing runs once.
  async function batched(batch, walk) {
    const asks = [];
    const first = await walk(async (sentences, start) => { asks.push({ sentences, start }); return sentences.map(() => 0); });
    if (!asks.length) return first;
    const answers = await batch(asks);
    if (answers.length !== asks.length) throw new Error(`the tagger answered ${answers.length} of ${asks.length} keep reads`);
    let next = 0;
    return walk(async (sentences, start) => {
      const a = asks[next];
      if (!a || a.start !== start || a.sentences.join("\n") !== sentences.join("\n")) throw new Error("the spelling walk asked a different keep read the second time");
      return answers[next++];
    });
  }

  // edits() with an async keep, for the engine's tagger reads. A keep with a `batch` (asks -> answers) reads all the sentence's unknown words
  // in one tagger batch (batched); one without answers word by word.
  async function editsAsync(src, taken, doc = null, guard = false, context = null, keep = null, R = undefined) {
    const drive = async (ask) => {
      const run = walk(src, taken, doc, guard, context, !!(ask && BF.keep_rerank), R);
      let step = run.next();
      while (!step.done) step = run.next(await ask(step.value.sentences, step.value.start));
      return step.value;
    };
    return keep && keep.batch && BF.keep_rerank ? batched(keep.batch, drive) : drive(keep);
  }

  return { load, candidates, irregular, keepEnding, edits, editsAsync, documentOf, soundKey, known, exact: (w) => words.has(w), isInformal: (w) => informal.has(w), count, channelLogp, lexiconNear, risky, isChat: (w) => chat.has(w), contextFor, osaWithin, keepsAffix, foreign, foreignText, spLeave, spSame, term, ownEnding, rerankTop, batched,
           flags: () => F, sp: () => SP, bf: () => BF, spForeignMin: () => spForeignMin };
})();
