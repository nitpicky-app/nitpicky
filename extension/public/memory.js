// What the writer told the app. A personal dictionary (words that are never flagged or changed, by any layer), the suggestions
// they turned down (kept across reloads, hidden until the words around them change) and their spelling dialect. One shape in both apps:
//   { dictionary: [word], ignored: [{ key, original, replacement, context, at }], dialect }
// kept in chrome.storage.local under those three keys; the desktop keeps the same in its settings file and gets them in each request (`wire`).
// The twins are desktop/engine/src/memory.rs (Rust) and nitpicky_model/memory_key.py (the key, in Python); fixtures/memory-keys.json pins all three.
//   ignoreKey(text, start, end, replacement)   SHA-1 hex of: 3 words before, the original, the replacement, 3 words after (lowercased, spaces collapsed)
//   filterSuggestions(text, suggestions, memory)   drops what changes a dictionary word and what was dismissed, after every layer has run
//   normalize / hash / wire                    the cleaned lists, a short hash for cache keys ("" for nothing), what a request to the desktop carries
//   load / save / addWord / ignore / unignore  chrome.storage.local
//   parseWords, wordsToText, parseIgnored, ignoredToText   the lists as plain text files (import and export)
globalThis.NitpickyMemory = (() => {
  const NEAR = 3, MAX_WORDS = 2000, MAX_IGNORED = 1000, DIALECTS = ["us", "uk", "ca", "au"];
  // The spelling dialect a system language gives (nitpicky_model/dialect.py from_locale, fixtures/dialect.json): en-GB and en-IE UK,
  // en-CA Canada, en-AU and en-NZ Australia, anything else US. Never read from the text.
  const REGIONS = { gb: "uk", ie: "uk", ca: "ca", au: "au", nz: "au" };
  const fromLocale = (tag) => {
    const [lang, region] = String(tag ?? "").trim().toLowerCase().split(/[-_]/);
    return lang === "en" && Object.hasOwn(REGIONS, region) ? REGIONS[region] : "us";
  };
  const SPACE = /[ \t\n\r\u00a0]+/;  // an explicit set, as memory_key.py and memory.rs: each language's idea of whitespace differs at the edges
  const WORD = /[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu, ONE_WORD = /^[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?$/u, KEY = /^[0-9a-f]{40}$/;
  const words = (s) => s.split(SPACE).filter(Boolean);
  const norm = (s) => words(s).join(" ").toLowerCase();

  // SHA-1, synchronous (crypto.subtle is async, and the filter runs inside a check)
  function sha1(text) {
    const bytes = new TextEncoder().encode(text), n = bytes.length, total = (((n + 8) >> 6) + 1) << 4, w = new Uint32Array(total);
    for (let i = 0; i < n; i++) w[i >> 2] |= bytes[i] << (24 - (i % 4) * 8);
    w[n >> 2] |= 0x80 << (24 - (n % 4) * 8);
    w[total - 1] = (n * 8) >>> 0;
    w[total - 2] = Math.floor((n * 8) / 4294967296);
    let [h0, h1, h2, h3, h4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    const rol = (x, k) => (x << k) | (x >>> (32 - k)), x = new Uint32Array(80);
    for (let i = 0; i < total; i += 16) {
      for (let t = 0; t < 16; t++) x[t] = w[i + t];
      for (let t = 16; t < 80; t++) x[t] = rol(x[t - 3] ^ x[t - 8] ^ x[t - 14] ^ x[t - 16], 1);
      let [a, b, c, d, e] = [h0, h1, h2, h3, h4];
      for (let t = 0; t < 80; t++) {
        const [f, k] = t < 20 ? [(b & c) | (~b & d), 0x5a827999] : t < 40 ? [b ^ c ^ d, 0x6ed9eba1] : t < 60 ? [(b & c) | (b & d) | (c & d), 0x8f1bbcdc] : [b ^ c ^ d, 0xca62c1d6];
        const next = (rol(a, 5) + f + e + k + x[t]) >>> 0;
        [e, d, c, b, a] = [d, c, rol(b, 30) >>> 0, a, next];
      }
      [h0, h1, h2, h3, h4] = [(h0 + a) >>> 0, (h1 + b) >>> 0, (h2 + c) >>> 0, (h3 + d) >>> 0, (h4 + e) >>> 0];
    }
    return [h0, h1, h2, h3, h4].map((v) => v.toString(16).padStart(8, "0")).join("");
  }

  const around = (text, start, end) => [words(text.slice(0, start)).slice(-NEAR), words(text.slice(end)).slice(0, NEAR)];
  const ignoreKey = (text, start, end, replacement) => {
    const [before, after] = around(text, start, end);
    return sha1([norm(before.join(" ")), norm(text.slice(start, end)), norm(replacement), norm(after.join(" "))].join("\u0001"));
  };
  // The words before, the original and the words after, as the list of ignored suggestions shows them
  const context = (text, start, end) => {
    const [before, after] = around(text, start, end);
    return [...before, text.slice(start, end), ...after].join(" ").trim();
  };

  const wordOf = (w) => (typeof w === "string" && ONE_WORD.test(w.trim().toLowerCase()) ? w.trim().toLowerCase() : "");
  const keyOf = (i) => (typeof i === "string" ? i : i?.key);
  // The cleaned lists: words (lowercase, one word each, no repeats, the newest MAX_WORDS), dismissal keys (the newest MAX_IGNORED), a known dialect
  function normalize(memory) {
    const dictionary = [...new Set((Array.isArray(memory?.dictionary) ? memory.dictionary : []).map(wordOf).filter(Boolean))].slice(-MAX_WORDS);
    const ignored = [...new Set((Array.isArray(memory?.ignored) ? memory.ignored : []).map(keyOf).filter((k) => typeof k === "string" && KEY.test(k)))].slice(-MAX_IGNORED);
    return { dictionary, ignored, dialect: DIALECTS.includes(memory?.dialect) ? memory.dialect : "us" };
  }

  // A short hash of what a cached answer depended on ("" for an empty memory, so the keys are what they were). ignored: false leaves the
  // dismissals out, for the routes that can't read them (a sentence has no text around it).
  function hash(memory, { ignored = true } = {}) {
    const m = normalize(memory);
    const text = [m.dictionary.length ? `d:${[...m.dictionary].sort().join(",")}` : "", ignored && m.ignored.length ? `i:${[...m.ignored].sort().join(",")}` : "", m.dialect !== "us" ? `l:${m.dialect}` : ""].filter(Boolean).join("|");
    if (!text) return "";
    let h = 0x811c9dc5;
    for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
    return h.toString(16).padStart(8, "0");
  }

  // What a request to the desktop carries, or undefined for nothing: the dictionary, the dismissal keys (not their words) and a dialect that isn't US
  function wire(memory, { ignored = true } = {}) {
    const m = normalize(memory), out = {};
    if (m.dictionary.length) out.dictionary = m.dictionary;
    if (ignored && m.ignored.length) out.ignored = m.ignored;
    if (m.dialect !== "us") out.dialect = m.dialect;
    return Object.keys(out).length ? out : undefined;
  }

  // An edit changes a dictionary word when the original has one and the replacement doesn't keep it exactly (a case change counts)
  const changesWord = (original, replacement, dictionary) => {
    const kept = replacement.match(WORD) || [];
    return (original.match(WORD) || []).some((w) => dictionary.has(w.toLowerCase()) && !kept.includes(w));
  };

  // The suggestions that are left once the dictionary and the dismissals have had their say. Runs on the final list, after every layer
  // (the sentence answers, the text stage, the masked-LM, the gap detector, the new rules): nothing has to be told about them one by one.
  function filterSuggestions(text, suggestions, memory) {
    const m = normalize(memory);
    if (!m.dictionary.length && !m.ignored.length) return suggestions;
    const dictionary = new Set(m.dictionary), ignored = new Set(m.ignored);
    return suggestions.filter((s) => !(dictionary.size && changesWord(text.slice(s.start, s.end), s.replacement, dictionary))
      && !(ignored.size && ignored.has(ignoreKey(text, s.start, s.end, s.replacement))));
  }

  // --- The lists as plain text files
  const parseWords = (text) => [...new Set(String(text).split(/\r?\n/).map((l) => l.trim()).filter((l) => l && !l.startsWith("#")).map(wordOf).filter(Boolean))];
  const wordsToText = (list) => [...list].sort().map((w) => `${w}\n`).join("");
  // key TAB original TAB replacement TAB context TAB time, one per line; a tab or a line break inside a field is a space
  const field = (s) => String(s ?? "").replace(/[\t\r\n]+/g, " ");
  const ignoredToText = (list) => list.map((i) => `${i.key}\t${field(i.original)}\t${field(i.replacement)}\t${field(i.context)}\t${Number(i.at) || 0}\n`).join("");
  function parseIgnored(text) {
    const seen = new Set(), out = [];
    for (const line of String(text).split(/\r?\n/)) {
      const [key, original = "", replacement = "", context = "", time = ""] = line.split("\t");
      if (!KEY.test(key) || seen.has(key)) continue;
      seen.add(key);
      out.push({ key, original, replacement, context, at: Number(time) || 0 });
    }
    return out;
  }

  // --- chrome.storage.local
  const store = () => globalThis.chrome?.storage?.local;
  const load = () => new Promise((resolve) => (store() ? store().get({ dictionary: [], ignored: [], dialect: "us" }, resolve) : resolve({ dictionary: [], ignored: [], dialect: "us" })));
  const save = (patch) => new Promise((resolve) => (store() ? store().set(patch, resolve) : resolve()));
  // The stored dialect; when there is none yet (a first run, or an install from before the setting) the system language's, saved with `dialectNote`
  // so the next popup or settings open says it once. `language` is for tests.
  const ensureDialect = async (language = globalThis.navigator?.language) => {
    const got = store() ? await store().get({ dialect: null }) : { dialect: null };  // the promise form (the callback form hangs in a stand-in that ignores it)
    if (DIALECTS.includes(got.dialect)) return { dialect: got.dialect, fresh: false };
    const dialect = fromLocale(language);
    await store()?.set({ dialect, dialectNote: true });
    return { dialect, fresh: true };
  };
  const addWord = async (word) => {
    const w = wordOf(word);
    if (!w) return false;
    const { dictionary } = await load();
    if (!dictionary.includes(w)) await save({ dictionary: [...dictionary, w].slice(-MAX_WORDS) });
    return true;
  };
  const removeWord = async (word) => save({ dictionary: (await load()).dictionary.filter((w) => w !== word) });
  const ignore = async (record) => {
    const { ignored } = await load();
    if (KEY.test(record.key) && !ignored.some((i) => keyOf(i) === record.key)) await save({ ignored: [...ignored, { at: Date.now(), ...record }].slice(-MAX_IGNORED) });
  };
  const unignore = async (key) => save({ ignored: (await load()).ignored.filter((i) => keyOf(i) !== key) });

  return { NEAR, MAX_WORDS, MAX_IGNORED, DIALECTS, fromLocale, ensureDialect, sha1, ignoreKey, context, normalize, hash, wire, filterSuggestions, changesWord,
    parseWords, wordsToText, parseIgnored, ignoredToText, load, save, addWord, removeWord, ignore, unignore };
})();
