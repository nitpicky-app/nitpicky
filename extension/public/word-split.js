// Splits text into words exactly as the tagger's spaCy tokenizer does, so the browser model sees the words it was tested on.
// The rules come from spaCy (tokenizer-rules.json, written by nitpicky_model/export_tokenizer.py); the algorithm is the one spaCy
// documents for its tokenizer. nitpicky_model/test_wordsplit_parity.py checks it against spaCy itself.
globalThis.NitpickyWordSplit = (() => {
  let rules = null, prefix, suffix, infix, url;

  function load(json) {
    rules = json.rules;
    prefix = new RegExp(json.prefix, "u");
    suffix = new RegExp(json.suffix, "u");
    infix = new RegExp(json.infix, "gu");
    url = new RegExp(json.url, "u");
  }

  // One whitespace-free chunk into its pieces, as spaCy's tokenizer pseudo-code does.
  function splitChunk(substring) {
    const tokens = [], suffixes = [];
    const special = (s) => Object.prototype.hasOwnProperty.call(rules, s);
    while (substring) {
      if (special(substring)) { tokens.push(...rules[substring]); substring = ""; break; }
      let stop = false;
      while (prefix.test(substring) || suffix.test(substring)) {
        if (special(substring)) { tokens.push(...rules[substring]); substring = ""; stop = true; break; }
        const p = substring.match(prefix);
        if (p) {
          const split = p.index + p[0].length;
          tokens.push(substring.slice(0, split));
          substring = substring.slice(split);
          if (special(substring)) continue;
        }
        const s = substring.match(suffix);
        if (s) {
          suffixes.push(substring.slice(s.index));
          substring = substring.slice(0, s.index);
        }
      }
      if (stop || !substring) break;
      if (url.test(substring)) { tokens.push(substring); substring = ""; }
      else if (special(substring)) { tokens.push(...rules[substring]); substring = ""; }
      else {
        const found = [...substring.matchAll(infix)];
        if (found.length) {
          let offset = 0;
          for (const m of found) {
            if (offset === 0 && m.index === 0) continue;
            tokens.push(substring.slice(offset, m.index), m[0]);
            offset = m.index + m[0].length;
          }
          if (substring.slice(offset)) tokens.push(substring.slice(offset));
        } else {
          tokens.push(substring);
        }
        substring = "";
      }
    }
    return rejoin(tokens.concat(suffixes.reverse()).filter((t) => t !== ""));
  }

  // spaCy's last step: a special case that affix splitting broke apart (":)" from "time:)", "St." from "Minneapolis/St.", "''") is
  // put back together, longest first.
  function rejoin(tokens) {
    const out = [];
    for (let i = 0; i < tokens.length;) {
      let matched = false;
      for (let j = Math.min(tokens.length, i + 6); j >= i + 2; j--) {
        const joined = tokens.slice(i, j).join("");
        if (Object.prototype.hasOwnProperty.call(rules, joined)) {
          out.push(...rules[joined]);
          i = j;
          matched = true;
          break;
        }
      }
      if (!matched) out.push(tokens[i++]);
    }
    return out;
  }

  // Words with their positions in the text: [text, start, end], like Tagger.words in nitpicky_model/tagger.py.
  function words(text) {
    if (!rules) throw new Error("tokenizer rules not loaded");
    const out = [];
    for (const m of text.matchAll(/\S+/gu)) {
      let at = m.index;
      for (const piece of splitChunk(m[0])) {
        const start = text.indexOf(piece, at);
        out.push([piece, start, start + piece.length]);
        at = start + piece.length;
      }
    }
    return out;
  }

  return { load, words, splitChunk };
})();
