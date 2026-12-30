// The list logic behind Customize rules (ui/rules.ts), on the real extension/public/rules.json.
// Run: npm test (node's type stripping reads the .ts).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { GROUPS, changed, effective, grouped, inView, offNote, reset, setRule, shown } from "../ui/rules.ts";

const FILE = new URL("../../../extension/public/rules.json", import.meta.url);
const list = JSON.parse(readFileSync(FILE, "utf8"));
const rule = (id) => list.find((r) => r.id === id);

test("group names are the extension's and the model card's", () => {
  assert.deepEqual(GROUPS.map(([, name]) => name), ["Checks", "Extra fixes", "Keeps your voice"]);
});

test("groups follow rules.json's order, every shown rule once", () => {
  const g = grouped(list, "");
  assert.deepEqual(g.map(([id]) => id), GROUPS.map(([id]) => id));
  assert.deepEqual(g.flatMap(([, rows]) => rows.map((r) => r.id)), GROUPS.flatMap(([id]) => list.filter((r) => r.group === id).map((r) => r.id)));
  assert.equal(g.flatMap(([, rows]) => rows).length, list.length);
});

test("the list opens with the rules about how someone writes, and any that were changed", () => {
  const ids = inView(list, ["dup", "no-such-rule"]).map((r) => r.id);
  assert.equal(ids.length, 20);
  assert.ok(ids.includes("capitals") && ids.includes("ai-words") && ids.includes("dup") && !ids.includes("gate-an"));
  assert.ok(list.filter((r) => !r.default).every((r) => r.main), "a rule that is off by default is always in view");
});

test("search matches the name and the description, any case, and drops empty groups", () => {
  const some = grouped(list, "  CAPITAL ").flatMap(([, rows]) => rows);
  assert.ok(some.length > 0 && some.every((r) => /capital/i.test(r.name + " " + r.description)));
  assert.deepEqual(grouped(list, "zzzz-nothing"), []);
});

test("a row's value is the override or the default; the dot is only for a real change", () => {
  const cap1 = rule("cap1"), off = rule("oxford-comma");
  assert.equal(effective(cap1, {}), true);
  assert.equal(effective(cap1, { cap1: false }), false);
  assert.equal(effective(off, {}), false);
  assert.equal(changed(cap1, {}), false);
  assert.equal(changed(cap1, { cap1: false }), true);
  assert.equal(changed(cap1, { cap1: true }), false, "an override equal to the default is no change");
  assert.equal(changed(off, { "oxford-comma": true }), true);
});

test("toggling stores only non-defaults; toggling back removes the entry", () => {
  let o = setRule(list, {}, "cap1", false);
  assert.deepEqual(o, { cap1: false });
  o = setRule(list, o, "oxford-comma", true);
  assert.deepEqual(o, { cap1: false, "oxford-comma": true });
  o = setRule(list, o, "cap1", true);
  assert.deepEqual(o, { "oxford-comma": true });
  assert.deepEqual(setRule(list, {}, "no-such-rule", false), {}, "unknown id is ignored");
});

test("a stored override for an unknown id is not shown, and is no dot", () => {
  const rows = grouped(list, "").flatMap(([, r]) => r);
  assert.equal(rows.length, list.length);
  assert.equal(shown(list, { "no-such-rule": false, cap1: false }), 1, "only known, changed rules count");
});

test("the off note shows only for a voice rule that is off", () => {
  const guard = rule("lower-guard");
  assert.equal(guard.group, "voice");
  assert.equal(offNote(guard, {}), null);
  assert.equal(offNote(guard, { "lower-guard": false }), guard.off_note);
  assert.equal(offNote(rule("cap1"), { cap1: false }), null, "not a voice rule");
  assert.ok(list.filter((r) => r.group === "voice").every((r) => r.off_note), "every voice rule has its note");
});

test("reset gives no overrides", () => {
  assert.deepEqual(reset(), {});
});

test("extension-only rules are marked", () => {
  const only = [{ ...rule("cap1"), id: "x", apps: ["browser"] }];
  assert.equal(grouped(only, "").flatMap(([, r]) => r)[0].desktop, false);
  assert.ok(grouped(list, "").flatMap(([, r]) => r).every((r) => r.desktop === true), "all of today's rules run on the desktop");
});
