// What the writer told the app (memory.js), without a browser: the dismissal key against the fixture all three languages are held to
// (shared/fixtures/memory-keys.json, written by nitpicky_model/memory_key.py), the dictionary and ignored filter on crafted outputs of every
// layer, the cache hashes, and the list helpers (import and export as text).   node extension/tests/engine/test-memory.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
globalThis.NitpickyMemory = undefined;
require("../../public/memory.js");
const M = globalThis.NitpickyMemory;
const fixture = JSON.parse(fs.readFileSync(path.join(PUBLIC, "..", "..", "shared", "fixtures", "memory-keys.json"), "utf8"));

// SHA-1 against the standard vectors, then the key against the fixture
assert.strictEqual(M.sha1("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
assert.strictEqual(M.sha1(""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
assert.strictEqual(M.sha1("The quick brown fox jumps over the lazy dog"), "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12");
assert.strictEqual(M.sha1("a".repeat(1000) + "é€"), require("crypto").createHash("sha1").update("a".repeat(1000) + "é€", "utf8").digest("hex"));
for (const c of fixture) {
  assert.strictEqual(M.ignoreKey(c.text, c.start, c.end, c.replacement), c.key, c.text);
  assert.strictEqual(M.context(c.text, c.start, c.end), c.context, c.text);
}
console.log(`ok key and context equal the fixture (${fixture.length})`);

// a neighbouring word within 3 changes the key, one 4 away does not; case and spacing don't count; another replacement is another key
const key = (t, r = "the") => M.ignoreKey(t, t.indexOf("teh"), t.indexOf("teh") + 3, r);
const t = "I saw teh cat on the mat today.";
assert.notStrictEqual(key(t), key("He saw teh cat on the mat today."));
assert.notStrictEqual(key(t), key("I saw teh cat on a mat today."));
assert.strictEqual(key(t), key("I saw teh cat on the rug today."));
assert.strictEqual(key("oh so then I saw teh cat"), key("and so then I saw teh cat"));
assert.strictEqual(key(t), key("I  SAW\tteh   cat on THE mat today."));
assert.notStrictEqual(key(t), key(t, "that"));
console.log("ok the key follows its context");

// the filter: crafted outputs of each layer (a suggestion is {start, end, replacement, reason})
const text = "I use Kubernetes and teh cat sat, i think.";
const at = (w) => [text.indexOf(w), text.indexOf(w) + w.length];
const s = (w, replacement, reason = "x") => ({ start: at(w)[0], end: at(w)[1], replacement, reason });
const layers = {
  "spelling": s("Kubernetes", "Kubernetes's"), "the real-word check": s("Kubernetes", "Kubernets"), "the tagger": s("Kubernetes", "kubernetes"),
  "the masked-LM": s("Kubernetes", "Kuberne tes"),
  "the capital rule (a case change)": s("Kubernetes", "kubernetes"), "a joined edit": { start: at("Kubernetes and")[0], end: at("Kubernetes and")[1], replacement: "Kube and", reason: "x" },
};
const mem = { dictionary: ["kubernetes"], ignored: [], dialect: "us" };
for (const [name, sug] of Object.entries(layers)) {
  const out = M.filterSuggestions(text, [sug, s("teh", "the")], mem);
  assert.deepStrictEqual(out.map((e) => e.replacement), ["the"], `${name}: a dictionary word is never changed`);
}
// kept: the word stays as it is in the replacement, or isn't touched
assert.strictEqual(M.filterSuggestions(text, [s("Kubernetes and", "Kubernetes, and")], mem).length, 1);
assert.strictEqual(M.filterSuggestions(text, [s("Kubernetes", "the Kubernetes")], mem).length, 1, "the gap detector adds a word beside it");
assert.strictEqual(M.filterSuggestions(text, [s("teh", "the"), s("i", "I")], mem).length, 2);
assert.strictEqual(M.filterSuggestions(text, [{ start: 3, end: 3, replacement: "x", reason: "insert" }], mem).length, 1, "an insertion has no words to change");
assert.strictEqual(M.filterSuggestions(text, [s("teh", "the")], { dictionary: ["TEH "] }).length, 0, "the list is trimmed and lowercased");
assert.strictEqual(M.filterSuggestions(text, [s("teh", "the")], undefined).length, 1, "no memory: nothing changes");
assert.strictEqual(M.filterSuggestions(text, [s("teh", "the")], { dictionary: [], ignored: [], dialect: "us" }).length, 1);
console.log("ok a dictionary word is never flagged or changed, whichever layer made the edit");

// a dismissed key is hidden until the words around it change
const sug = s("teh", "the"), k = M.ignoreKey(text, sug.start, sug.end, "the");
const withKey = { dictionary: [], ignored: [{ key: k, original: "teh", replacement: "the", context: "and teh cat sat,", at: 1 }] };
assert.deepStrictEqual(M.filterSuggestions(text, [sug, s("i", "I")], withKey).map((e) => e.replacement), ["I"]);
const moved = "I use Kubernetes and teh dog sat, i think.", m2 = { start: moved.indexOf("teh"), end: moved.indexOf("teh") + 3, replacement: "the", reason: "x" };
assert.strictEqual(M.filterSuggestions(moved, [m2], withKey).length, 1, "a neighbouring word changed: shown again");
const elsewhere = "Teh cat sat on it. Later I use Kubernetes and teh cat sat, i think.", e2 = { start: elsewhere.indexOf("teh"), end: elsewhere.indexOf("teh") + 3, replacement: "the", reason: "x" };
assert.strictEqual(M.filterSuggestions(elsewhere, [e2], withKey).length, 0, "the same words in another sentence with the same neighbours are the same suggestion");
const other = "teh cat sat on it.", e3 = { start: 0, end: 3, replacement: "the", reason: "x" };
assert.strictEqual(M.filterSuggestions(other, [e3], withKey).length, 1, "the same pair in a different sentence is shown again");
assert.strictEqual(M.filterSuggestions(text, [sug], { ignored: [k] }).length, 0, "a bare key works too");
console.log("ok a dismissal holds until its context changes");

// normalize, the wire form and the hashes
assert.deepStrictEqual(M.normalize({ dictionary: [" Foo", "foo", "", 3, "bar baz", "ok"], ignored: [{ key: "ZZ" }, { key: k }, k, "short"], dialect: "klingon" }),
  { dictionary: ["foo", "ok"], ignored: [k], dialect: "us" });
assert.strictEqual(M.hash(undefined), "");
assert.strictEqual(M.hash({ dictionary: [], ignored: [], dialect: "us" }), "");
const h1 = M.hash({ dictionary: ["foo"] }), h2 = M.hash({ dictionary: ["foo", "bar"] });
assert.ok(h1 && h2 && h1 !== h2);
assert.strictEqual(M.hash({ dictionary: ["bar", "foo"] }), h2, "the order of the list doesn't matter");
assert.notStrictEqual(M.hash({ ignored: [k] }), "");
assert.strictEqual(M.hash({ ignored: [k] }, { ignored: false }), "", "the sentence route reads no dismissals");
assert.notStrictEqual(M.hash({ dialect: "uk" }), "");
assert.deepStrictEqual(M.wire({ dictionary: ["foo"], ignored: [{ key: k }], dialect: "uk" }, { ignored: false }), { dictionary: ["foo"], dialect: "uk" });
assert.deepStrictEqual(M.wire({ dictionary: ["foo"], ignored: [{ key: k }], dialect: "us" }), { dictionary: ["foo"], ignored: [k] });
assert.strictEqual(M.wire({ dictionary: [], ignored: [] }), undefined, "an empty memory sends nothing");
assert.strictEqual(M.normalize({ dictionary: Array.from({ length: 5000 }, (_, i) => "w" + [...String(i)].map((c) => "abcdefghij"[c]).join("")) }).dictionary.length, M.MAX_WORDS);
console.log("ok normalize, wire and hash");

// the list files
assert.deepStrictEqual(M.parseWords("Foo\r\n\n  bar  \nfoo\nnot a word\n# note\nbaz"), ["foo", "bar", "baz"]);
assert.strictEqual(M.wordsToText(["b", "a"]), "a\nb\n");
const list = [{ key: k, original: "teh", replacement: "the", context: "and teh cat sat,", at: 5 }, { key: "a".repeat(40), original: "", replacement: "x y", context: "", at: 6 }];
assert.deepStrictEqual(M.parseIgnored(M.ignoredToText(list)), list);
assert.deepStrictEqual(M.parseIgnored("junk\nzz\tq\n" + k + "\tteh\tthe\tctx"), [{ key: k, original: "teh", replacement: "the", context: "ctx", at: 0 }]);
console.log("ok list files round-trip");
