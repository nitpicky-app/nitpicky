// One switch for the release: until the models are on Hugging Face the pages must not say downloads work; after, they must say where.
//   node --test extension/tests/release.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { MODELS_PUBLISHED, MODELS_HOME, folderNote } from "../lib/release.ts";

test("before the release the note says the model is not published", () => {
  assert.match(folderNote(false), /isn't published yet/);
  assert.doesNotMatch(folderNote(false), /huggingface/);
});
test("after the release the note says where to download, and never 'not published'", () => {
  assert.match(folderNote(true), new RegExp(MODELS_HOME.replace(/\./g, "\\.")));
  assert.doesNotMatch(folderNote(true), /isn't published/);
});
test("the pages take the sentence from the one place, not from literals", () => {
  for (const f of ["../../desktop/app/ui/ModelFiles.svelte", "../entrypoints/setup/GetModel.svelte", "../entrypoints/setup/Dictation.svelte"]) {
    const src = readFileSync(new URL(f, import.meta.url), "utf8");
    assert.match(src, /folderNote/, f);
    assert.doesNotMatch(src, /isn't published/, f);
  }
  assert.equal(typeof MODELS_PUBLISHED, "boolean");
});
