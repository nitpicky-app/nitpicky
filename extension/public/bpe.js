// The browser model's tokenizer (DeBERTa's GPT-2 byte-level BPE) for words already split by word-split.js. Matches
// Hugging Face's tokenizer with is_split_into_words and add_prefix_space: each word gets a leading space, GPT-2's pattern splits it,
// and its bytes are merged by rank. "$START" is a special token. nitpicky_model/test_bpe_parity.py checks it against Hugging Face.
// create() makes another tokenizer (the run-on model's RoBERTa vocabulary); the global itself is the browser model's.
globalThis.NitpickyBPE = (function create() {
  // GPT-2's pre-tokenizer pattern (Hugging Face's ByteLevel with use_regex).
  const PIECE = /'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+/gu;
  let vocab = null, ranks = null, special = null, byteChar = null;
  // The same pattern with Unicode white space, as Hugging Face's byte-level pre-tokenizer has it, for whole texts (encodeText).
  const TEXT_PIECE = /'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\p{White_Space}\p{L}\p{N}]+|\p{White_Space}+(?![^\p{White_Space}])|\p{White_Space}+/gu;
  const SPACE = "\u0120";  // GPT-2's character for the byte 0x20
  const cache = new Map();

  // GPT-2's map from each byte to a printable character.
  function byteChars() {
    const bs = [];
    for (let b = 33; b <= 126; b++) bs.push(b);
    for (let b = 161; b <= 172; b++) bs.push(b);
    for (let b = 174; b <= 255; b++) bs.push(b);
    const cs = [...bs];
    let n = 0;
    for (let b = 0; b < 256; b++) if (!bs.includes(b)) { bs.push(b); cs.push(256 + n++); }
    const map = new Array(256);
    bs.forEach((b, i) => { map[b] = String.fromCodePoint(cs[i]); });
    return map;
  }

  // tokenizer.json from the model folder.
  function load(json) {
    vocab = new Map(Object.entries(json.model.vocab));  // a Map: a plain object would answer "constructor" itself
    ranks = new Map(json.model.merges.map((m, i) => [Array.isArray(m) ? m.join(" ") : m, i]));
    special = new Map(json.added_tokens.map((t) => [t.content, t.id]));
    byteChar = byteChars();
    cache.clear();
  }

  // One pre-tokenized piece (byte characters) merged by rank into its parts.
  function merge(piece) {
    if (cache.has(piece)) return cache.get(piece);
    let parts = Array.from(piece);
    while (parts.length > 1) {
      let best = -1, bestRank = Infinity;
      for (let i = 0; i < parts.length - 1; i++) {
        const r = ranks.get(parts[i] + " " + parts[i + 1]);
        if (r !== undefined && r < bestRank) { bestRank = r; best = i; }
      }
      if (best < 0) break;
      const a = parts[best], b = parts[best + 1], merged = [];
      for (let i = 0; i < parts.length;) {  // merge every occurrence of the pair, left to right
        if (i < parts.length - 1 && parts[i] === a && parts[i + 1] === b) { merged.push(a + b); i += 2; }
        else merged.push(parts[i++]);
      }
      parts = merged;
    }
    cache.set(piece, parts);
    return parts;
  }

  const idOf = (p) => vocab.get(p) ?? special.get("[UNK]") ?? special.get("<unk>");
  const bpe = (piece) => merge(piece).map(idOf);

  function wordIds(word) {
    if (special.has(word)) return [special.get(word)];
    const ids = [];
    for (const m of (" " + word).matchAll(PIECE)) {
      const mapped = Array.from(new TextEncoder().encode(m[0]), (b) => byteChar[b]).join("");
      ids.push(...bpe(mapped));
    }
    return ids;
  }

  // A whole text as Hugging Face's RoBERTa tokenizer cuts it (add_prefix_space off, trim_offsets on, no special tokens), as bpe.rs encode_text
  // does: ids, each piece's span in characters (code points; a leading space is outside it) and whether it starts a word with a space ("Ġword").
  // A token inside a multi-byte character spans the whole character.
  function encodeText(text) {
    const out = { ids: [], offsets: [], lead: [] }, encoder = new TextEncoder();
    let charAt = 0;  // the code point index the current match starts at
    for (const m of text.matchAll(TEXT_PIECE)) {
      const chars = Array.from(m[0]), bytes = encoder.encode(m[0]);
      const charOf = [];  // per byte of the match, its character's index in the text
      chars.forEach((c, i) => { for (let k = encoder.encode(c).length; k > 0; k--) charOf.push(charAt + i); });
      let at = 0;
      for (const part of merge(Array.from(bytes, (b) => byteChar[b]).join(""))) {
        const n = Array.from(part).length;  // one character per byte
        let start = charOf[at], end = charOf[at + n - 1] + 1;
        const cs = Array.from(part);
        let before = 0, after = 0;
        while (before < cs.length && cs[before] === SPACE) before++;
        while (after < cs.length && cs[cs.length - 1 - after] === SPACE) after++;
        start = Math.min(start + before, end);
        if (after > 0 && end >= after) end = Math.max(end - after, start);
        out.ids.push(idOf(part) ?? 0);
        out.offsets.push([start, end]);
        out.lead.push(part.startsWith(SPACE));
        at += n;
      }
      charAt += chars.length;
    }
    return out;
  }

  // The ids of a string cut as encodeText does (Hugging Face's encode(add_special_tokens=False)).
  const encodePlain = (text) => encodeText(text).ids;
  // An added token's id ("<mask>", "<pad>"), and the ids of [CLS] / <s> and [SEP] / </s>.
  const specialId = (content) => special.get(content);
  const clsSep = () => [special.get("[CLS]") ?? special.get("<s>"), special.get("[SEP]") ?? special.get("</s>")];

  // Words to model input: [CLS] pieces [SEP], cut to maxLength pieces in all, and each piece's word index (null for [CLS]/[SEP]).
  // RoBERTa's vocabulary calls them <s> and </s>.
  function encode(words, maxLength = 80) {
    const cls = special.get("[CLS]") ?? special.get("<s>"), sep = special.get("[SEP]") ?? special.get("</s>");
    const ids = [cls], owners = [null];
    words.forEach((w, k) => { for (const id of wordIds(w)) { ids.push(id); owners.push(k); } });
    ids.length = Math.min(ids.length, maxLength - 1);
    owners.length = ids.length;
    ids.push(sep);
    owners.push(null);
    return { ids, owners };
  }

  return { load, encode, wordIds, encodeText, encodePlain, specialId, clsSep, create };
})();
