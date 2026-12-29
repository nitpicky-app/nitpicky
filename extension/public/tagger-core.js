// The tagger's pure logic for the browser: apply GECToR labels to words and map the result back onto the writer's own
// text as span edits, exactly as nitpicky_model/tagger.py does. nitpicky_model/test_tagger_parity.py keeps the two identical.
// The model itself (ONNX Runtime Web) and word splitting come separately; this file needs only NitpickyLLM.changedRanges (difflib).
globalThis.NitpickyTagger = (() => {
  const NO_SPACE_BEFORE = /^(?:[.,!?;:%)\]}]|'s|'re|'ve|'ll|'d|'m|n't)$/i;
  const NO_SPACE_AFTER = /^[(\[{$]$/;

  // Tokens back into text, attaching punctuation and contractions the way people type them.
  function join(tokens) {
    let out = "";
    for (const t of tokens) {
      if (out && !NO_SPACE_BEFORE.test(t) && !NO_SPACE_AFTER.test(out.split(" ").at(-1))) out += " ";
      out += t;
    }
    return out;
  }

  // Python's str.capitalize: first character upper, the rest lower ("iPhone" -> "Iphone").
  const capitalize = (s) => (s ? s[0].toUpperCase() + s.slice(1).toLowerCase() : s);

  // gector's g_transform_processer. `decode` (a Map) takes "word_FROM_TO" to the verb form (from verb-form-vocab.txt).
  function transform(token, label, decode) {
    if (label === "$TRANSFORM_CASE_LOWER") return token.toLowerCase();
    if (label === "$TRANSFORM_CASE_UPPER") return token.toUpperCase();
    if (label === "$TRANSFORM_CASE_CAPITAL") return capitalize(token);
    if (label === "$TRANSFORM_CASE_CAPITAL_1") return token.length <= 1 ? token : token[0] + capitalize(token.slice(1));
    if (label === "$TRANSFORM_AGREEMENT_PLURAL") return token + "s";
    if (label === "$TRANSFORM_AGREEMENT_SINGULAR") return token.slice(0, -1);
    if (label === "$TRANSFORM_SPLIT_HYPHEN") return token.split("-").join(" ");
    return decode.get(`${token}_${label.slice("$TRANSFORM_VERB_".length)}`);
  }

  // gector's load_verb_dict: lines "go_went:VB_VBD"; the first line for each word and form pair wins.
  function verbDecoder(text) {
    const decode = new Map();  // a Map, so no word can collide with an object's built-in properties
    for (const line of text.split("\n")) {
      if (!line.trim()) continue;
      const [words, tags] = line.split(":");
      const [word1, word2] = words.split("_");
      const [tag1, tag2] = tags.split("_");
      const key = `${word1}_${tag1}_${tag2.trim()}`;
      if (!decode.has(key)) decode.set(key, word2);
    }
    return decode;
  }

  // One pass of labels over [text, origin] tokens. $SPELL and $SPLIT (a dictionary label the shipped model doesn't have) keep the word.
  function applyLabels(tokens, labels, decode) {
    const out = [];
    let skip = false;
    tokens.forEach(([text, origin], k) => {
      if (skip) { skip = false; return; }
      const label = k < labels.length ? labels[k] : "$KEEP";
      if (["$KEEP", "<PAD>", "<OOV>", "$SPELL", "$SPLIT"].includes(label) || (text === "$START" && !label.startsWith("$APPEND_"))) {
        out.push([text, origin]);
      } else if (label.startsWith("$APPEND_")) {
        out.push([text, origin], [label.slice("$APPEND_".length), null]);
      } else if (label.startsWith("$REPLACE_")) {
        // "rely the parents": the model adds "on" and also turns "the" into "on"; the added one is enough
        const word = label.slice("$REPLACE_".length), last = out[out.length - 1];
        out.push([last && last[0] === word && last[1] === null ? text : word, origin]);
      } else if (label === "$DELETE") {
        // dropped
      } else if (label.startsWith("$TRANSFORM_")) {
        out.push([transform(text, label, decode) || text, origin]);
      } else if ((label === "$MERGE_SPACE" || label === "$MERGE_HYPHEN") && k + 1 < tokens.length) {
        out.push([text + (label === "$MERGE_HYPHEN" ? "-" : "") + tokens[k + 1][0], origin]);
        skip = true;
      } else {
        out.push([text, origin]);
      }
    });
    return out;
  }

  // Span edits on `source` that turn its words into `final`. `words` are [text, start, end] with positions in source.
  function editsBetween(source, words, final) {
    const a = words.map((w) => w[0]), b = final, edits = [];
    for (const [i1, i2, j1, j2] of globalThis.NitpickyLLM.changedRanges(a, b)) {
      let replacement = join(b.slice(j1, j2)), start, end;
      if (i1 === i2 && j2 - j1 === 1 && b[j1] === "-" && i1 > 0 && i1 < a.length) {  // a compound's hyphen: "long term" -> "long-term"
        edits.push({ start: words[i1 - 1][2], end: words[i1][1], replacement: "-" });
        continue;
      }
      if (i1 < i2) {
        start = words[i1][1];
        end = words[i2 - 1][2];
        // "we" -> ". We" when a run-on is split: take the space before, so it reads "idea. We".
        if (replacement && NO_SPACE_BEFORE.test(b[j1]) && start > 0 && source[start - 1] === " ") start -= 1;
        // one that starts on an attached token ("'s", "n't", a comma) and opens with a spaced word keeps the space: not "childrenwere"
        else if (replacement && NO_SPACE_BEFORE.test(a[i1]) && !NO_SPACE_BEFORE.test(b[j1]) && start > 0 && source[start - 1] !== " ") replacement = " " + replacement;
      } else {
        start = end = i1 > 0 ? words[i1 - 1][2] : (words.length ? words[0][1] : 0);
        // A plural possessive's apostrophe joins its word ("students" -> "students'"), not "students '" (tagger.py).
        if (i1 > 0 && replacement && !NO_SPACE_BEFORE.test(b[j1]) && !(b[j1] === "'" && /[sS]$/.test(a[i1 - 1]))) replacement = " " + replacement;
        else if (i1 === 0 && replacement) replacement = replacement + " ";
      }
      if (i1 < i2 && !replacement) {  // a deletion: also take the space before it, so no double space is left
        if (start > 0 && source[start - 1] === " ") start -= 1;
        // The space after goes only at the very start: deleting an attached comma ("remember, that") keeps the space after it.
        else if (start === 0 && end < source.length && source.slice(end, end + 1) === " ") end += 1;
      }
      edits.push({ start, end, replacement });
    }
    return edits;
  }

  return { join, transform, verbDecoder, applyLabels, editsBetween };
})();
