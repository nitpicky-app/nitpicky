// The selection row's buttons (ui/selbarView.ts, which SelBar.svelte and Selection.svelte render), on the
// real extension/public/ui-strings.json: the extension's wording and order. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { extraButtons, rowButtons } from "../ui/selbarView.ts";

const strings = JSON.parse(readFileSync(new URL("../../../extension/public/ui-strings.json", import.meta.url), "utf8"));

test("with every extra off the row is Rewrite alone", () => {
  assert.deepEqual(rowButtons([]), [{ action: "rewrite", label: "Rewrite" }]);
  assert.deepEqual(extraButtons([]), []);
});

test("the extras follow Rewrite in the extension's order, whatever order they come in, each only when on", () => {
  assert.deepEqual(rowButtons(["read", "sources"]).map((b) => b.action), ["rewrite", "sources", "read"]);
  assert.deepEqual(rowButtons(["humanize"]).map((b) => b.action), ["rewrite"], "the removed Humanize shows nothing");
  assert.deepEqual(rowButtons(["read"]).map((b) => b.action), ["rewrite", "read"]);
});

test("the labels are the extension's strings, and a name nobody knows shows nothing", () => {
  assert.deepEqual(
    rowButtons(["sources", "read"]).map((b) => b.label),
    [strings.selection.rewrite, strings.selection.sources, strings.selection.read],
  );
  assert.deepEqual(extraButtons(["delete", "sources"]).map((b) => b.action), ["sources"]);
});

test("content.js builds its row in the same order: Rewrite, Find sources, Read aloud", () => {
  const src = readFileSync(new URL("../../../extension/public/content.js", import.meta.url), "utf8");
  assert.match(src, /for \(const button of \[sourcesButton, readButton\]\)/);
  assert.match(src, /const MIN_REWRITE_WORDS = 3;/);
});

test("the desktop page never reads the clipboard itself: the one copy is Rust's, on the 'Use selected text' click", () => {
  const dir = new URL("../ui/", import.meta.url);
  for (const f of ["SelBar.svelte", "selbarView.ts", "Pill.svelte"]) {
    assert.doesNotMatch(readFileSync(new URL(f, dir), "utf8"), /clipboard|use_selected_text|copy_text/i, f);
  }
  const panel = readFileSync(new URL("Panel.svelte", dir), "utf8");
  assert.equal(panel.match(/invoke\("use_selected_text"\)/g)?.length, 1);
  assert.match(panel, /function useSelected\(\) \{[^}]*await invoke\("use_selected_text"\)/);
  assert.match(panel, /data-button="use-selected"[\s\S]{0,180}onclick=\{useSelected\}/);
});
