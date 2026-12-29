// The list logic behind "Your words" and "Ignored suggestions" (ui/memory.ts): search, remove, clear, import and export as the
// same text files the extension uses. Run: npm test (node's type stripping reads the .ts).
import { test } from "node:test";
import assert from "node:assert/strict";
import { ignoredRowText, ignoredToText, parseIgnored, parseWords, search, cleanWord, withIgnored, withWords, wordText, wordsToText } from "../ui/memory.ts";

const key = (c) => c.repeat(40);
const items = [
  { key: key("a"), original: "their is", replacement: "there is", context: "but their is a problem.", at: 5 },
  { key: key("b"), original: "teh", replacement: "the", context: "saw teh cat on", at: 6 },
];

test("a word is one lowercase word, nothing else", () => {
  assert.equal(cleanWord("  Kubernetes "), "kubernetes");
  assert.equal(cleanWord("don't"), "don't");
  for (const bad of ["", "two words", "x1", "-", "a-b", "tab\tbed"]) assert.equal(cleanWord(bad), "", JSON.stringify(bad));
});

test("the word file round-trips, and an import keeps what was there", () => {
  assert.deepEqual(parseWords("Foo\r\n\n  bar  \nfoo\nnot a word\n# note\nbaz"), ["foo", "bar", "baz"]);
  assert.equal(wordsToText(["b", "a"]), "a\nb\n");
  assert.deepEqual(parseWords(wordsToText(["zed", "alpha", "don't"])).sort(), ["alpha", "don't", "zed"]);
  assert.deepEqual(withWords(["foo"], "bar\nfoo\nbaz"), ["foo", "bar", "baz"]);
});

test("the dismissals file round-trips, skips junk and keeps what was there", () => {
  assert.deepEqual(parseIgnored(ignoredToText(items)), items);
  assert.deepEqual(parseIgnored(`junk\nzz\tq\n${key("c")}\tx\ty\tz`), [{ key: key("c"), original: "x", replacement: "y", context: "z", at: 0 }]);
  assert.deepEqual(parseIgnored(ignoredToText([...items, items[0]])).length, 2, "a key twice is one");
  const merged = withIgnored([items[0]], ignoredToText(items));
  assert.deepEqual(merged.map((i) => i.key), [key("a"), key("b")]);
  assert.equal(merged[0].at, 5, "the one already there stays as it was");
  assert.equal(ignoredToText([{ ...items[0], context: "a\tb\nc" }]).split("\n").length, 2, "a tab or a line break in a field can't split a row");
});

test("search finds a row by any of its words, any case", () => {
  assert.deepEqual(search(["alpha", "beta", "gamma"], " ALP ", wordText), ["alpha"]);
  assert.deepEqual(search(["alpha", "beta"], "", wordText), ["alpha", "beta"], "no query: every row");
  assert.deepEqual(search(items, "there cat", ignoredRowText), [], "every word must be in the one row");
  assert.deepEqual(search(items, "saw the", ignoredRowText).map((i) => i.original), ["teh"]);
});
