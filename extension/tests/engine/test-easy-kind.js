// The run-on split rule (easy_merge.lone_stop, EK1; SPLIT_STOPS is on by default), ported from nitpicky_eval/test_easy_kind.py's on-block.
// node extension/tests/engine/test-easy-kind.js   (no models; nothing is started)
const assert = require("assert");
require("../../public/rules.js");
require("../../public/grammar-engine.js");
const { easyKind, lastWord, caseMember } = globalThis.NitpickyGrammar;

// the shapes the easy tagger's splits really arrive in: a stop added to the word before a capital, or a comma turned into a stop
assert.ok(easyKind("problem", "problem.", "same", " I think it works."));
assert.ok(easyKind(",", ".", "before", " Think of all this."));
assert.ok(easyKind("problem,", "problem.", "same", " I think it works."));
assert.ok(easyKind("odd", "odd?", "so", " Why would it."));
assert.ok(easyKind(", we", ". We", "idea", " are searching"));  // the old shape still counts
// not splits: the end of the text, a lowercase or non-word follower, abbreviations, initials, small numbers, another change
assert.ok(!easyKind("problem", "problem.", "same", ""));
assert.ok(!easyKind("problem", "problem.", "same", " and so on"));
assert.ok(!easyKind("problem", "problem.", "same", " (see below)"));
assert.ok(!easyKind("Mr", "Mr.", "met", " Smith came."));
assert.ok(!easyKind("J", "J.", "Homer", " Smith came."));
assert.ok(!easyKind("10", "10.", "item", " Apples"));
assert.ok(!easyKind("problem", "issue.", "same", " I think it works."));
assert.ok(!easyKind("problem", "problem,", "same", " I think it works."));
assert.ok(!easyKind(",", ".", "", " I"));  // no word in front to end a sentence
// a non-ASCII word before the stop is a word too
assert.ok(easyKind("café", "café.", "same", " I think it works."));

// Python's \s (easy_merge.lone_stop's `re.match(r"\s[A-Z]", after)`), every code point: tab..CR, FS..US, space, NEL, NBSP, Ogham space,
// the en/em/thin spaces, line and paragraph separators, narrow NBSP, medium math space, ideographic space. Not U+FEFF, not U+180E.
const PY_SPACE = [0x9, 0xa, 0xb, 0xc, 0xd, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000];
for (let c = 0x2000; c <= 0x200a; c++) PY_SPACE.push(c);
const wrong = [];
for (let c = 0; c <= 0x10ffff; c++) {
  if (c >= 0xd800 && c <= 0xdfff) continue;
  if (easyKind("problem", "problem.", "same", String.fromCodePoint(c) + "I think") !== PY_SPACE.includes(c)) wrong.push(c.toString(16));
}
assert.deepStrictEqual(wrong, []);
// `before` is the last run of Python's [\w']: Unicode letters and digits count, marks and dashes do not
const LAST = [["the né", "né"], ["Zoë's ok", "ok"], ["日本語 x", "x"], ["x_1 ", "x_1"], ["a — ", "a"], ["", ""],
  ["Привет мир", "мир"], ["x²", "x²"], ["é ", "e"],
  ["İstanbul ", "İstanbul"], ["abⅧ ", "abⅧ"], ["don't ", "don't"]];
for (const [text, want] of LAST) assert.strictEqual(lastWord(text), want, text);
// a comma turned into a stop reads its word from `before`: "né" is two letters, so the stop counts
assert.ok(easyKind(",", ".", lastWord("the né"), " I think it works."));
// agree_case: the head's member takes the edit's first-letter case (Title, lower, ALL CAPS, mixed)
assert.strictEqual(caseMember("Were", "were"), "Were");
assert.strictEqual(caseMember("were", "were"), "were");
assert.strictEqual(caseMember("WERE", "were"), "Were");
assert.strictEqual(caseMember("wERE", "were"), "were");

console.log("test-easy-kind ok");

// The quote guard's one exception, a lone quote run after a stop and whitespace may go
{
  const { dropsTrailingQuote } = globalThis.NitpickyGrammar;
  const gone = (src, start, end, replacement) => dropsTrailingQuote(src, { start, end, replacement });
  assert.ok(gone('she says. "', 9, 11, ""));                   // the lone quote after the stop goes
  assert.ok(gone('she says. "', 8, 11, "."));                  // an edit that spans the stop too
  assert.ok(gone('He said "go. "', 12, 14, ""));               // the case from the cut tests: an open quote earlier in the sentence
  assert.ok(gone("he left! \u201d\u201d", 8, 11, ""));         // a run of marks, curly ones too
  assert.ok(!gone('she says."', 9, 10, ""));                   // a quote against the stop closes a quotation
  assert.ok(!gone('she says. "', 0, 3, "He"));                 // another edit is not the exception
  assert.ok(!gone('He said "go. no', 7, 8, ""));               // a quote inside the sentence
  assert.ok(!gone("she says, \"", 9, 11, ""));                 // no stop before the gap
}
console.log("easy-kind: quote exception ok");
