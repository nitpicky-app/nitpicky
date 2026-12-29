// Light's wide easy gate : the cases of shared/fixtures/easy_wide_cases.json, which nitpicky_model/easy_wide.py and
// grammar.rs's wide_kind answer the same, and the switch: easyKind takes the gate only when the folder's config.json says easy_wide (Light's).
// node extension/tests/engine/test-easy-wide.js   (no models; nothing is started)
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
require("../../public/rules.js");
require("../../public/spell.js");
require("../../public/grammar-engine.js");
const { wideKind, easyKind, setEasyWide } = globalThis.NitpickyGrammar;

const fixture = JSON.parse(fs.readFileSync(path.join(PUBLIC, "../../shared/fixtures/easy_wide_cases.json"), "utf8"));
const known = new Set(fixture.known);
for (const c of fixture.cases) assert.strictEqual(wideKind(c.old, c.new, (w) => known.has(w)), c.want, JSON.stringify(c));

// the switch: off by default (Standard, Thorough), on for a folder whose config says so; the dictionary here is the fixture's words
globalThis.NitpickySpell.load({ words: fixture.known, counts: {}, pairs: {}, misspellings: [], settings: {}, informal: [], flags: {} });
assert.ok(!easyKind("paris", "Paris", "in", " is nice."), "off by default");
setEasyWide(true);
assert.ok(easyKind("paris", "Paris", "in", " is nice."), "on: a capitals-only change");
assert.ok(easyKind("form", "from", "the", " is nice."), "on: a real-word swap, both words known");
assert.ok(!easyKind("form", "formx", "the", " is nice."), "on: the new word is not known");
assert.ok(!easyKind("problem", "issue", "same", " is nice."), "on: other changes still need their own kind");
setEasyWide(false);
assert.ok(!easyKind("paris", "Paris", "in", " is nice."), "off again");
console.log(`easy_wide: ${fixture.cases.length} cases and the switch ok`);
