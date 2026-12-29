// The CSV export's cells: anyone can post a report, so a cell must never start a spreadsheet formula.
import { test } from "node:test";
import assert from "node:assert/strict";
import { cell } from "../export.mjs";

test("cells that would start a formula get a leading apostrophe; others are plain or quoted", () => {
  for (const v of ["=HYPERLINK(\"x\")", "+1", "-2", "@SUM(A1)", "\tx", "\rx"]) assert.ok(cell(v).replace(/^"/, "").startsWith("'"), v);
  assert.equal(cell("=cmd|' /C calc'!A0"), "'=cmd|' /C calc'!A0");
  assert.equal(cell("plain words"), "plain words");
  assert.equal(cell('a "quote", here'), '"a ""quote"", here"');
  assert.equal(cell(null), "");
  assert.equal(cell(42), "42");
});
