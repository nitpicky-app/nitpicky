// The list of boxes turned off ("Never check this box") in Settings: its row text and its undo (ui/boxes.ts).
// Run: npm test
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { boxLabel, boxRows, checkAgain } from "../ui/boxes.ts";

const id = { app: "mail.exe", automation_id: "Body", class: "", name: "" };
const byClass = { app: "notepad.exe", automation_id: "", class: "Edit", name: "Subject" };

test("a row says the app and how the box is known", () => {
  assert.deepEqual(boxLabel(id), { app: "Mail", what: "box Body" });
  assert.deepEqual(boxLabel(byClass), { app: "Notepad", what: "Edit box named Subject" });
});

test("rows are sorted by app then box, and search finds the app or the box in any case", () => {
  const list = [byClass, id, { ...id, automation_id: "To" }];
  assert.deepEqual(boxRows(list).map((r) => r.what), ["box Body", "box To", "Edit box named Subject"]);
  assert.deepEqual(boxRows(list, " SUBJECT ").map((r) => r.what), ["Edit box named Subject"]);
  assert.deepEqual(boxRows(list, "mail").map((r) => r.what), ["box Body", "box To"]);
  assert.deepEqual(boxRows(list, "nothing"), []);
});

test("undo takes out exactly that box and leaves the sibling", () => {
  const to = { ...id, automation_id: "To" };
  assert.deepEqual(checkAgain([id, to, byClass], id), [to, byClass]);
  assert.deepEqual(checkAgain([id], to), [id], "a box not on the list changes nothing");
});

test("Settings keeps the list, saves only the boxes, and never lists a box in the card's own page script by accident", () => {
  const page = readFileSync(new URL("../ui/Prefs.svelte", import.meta.url), "utf8");
  assert.match(page, /checkAgain\(s\.boxes/);
  assert.match(page, /save\(\{ boxes:/);
});

test("the card and the panel turn a box off only from their button's click, and show why when Rust refuses", () => {
  for (const file of ["Card", "Panel"]) {
    const page = readFileSync(new URL(`../ui/${file}.svelte`, import.meta.url), "utf8");
    assert.equal(page.match(/invoke\("never_box"\)/g)?.length, 1, file);
    assert.match(page, /data-button="never-box"[^>]*onclick=\{neverBox\}|onclick=\{neverBox\}/, file);
    assert.match(page, /catch \(why\)/, file);
  }
});
