// The comma before the last item of a list (rules-new.js oxford) against the pin everyone shares (fixtures/oxford.json, what nitpicky_model/oxford.py gives).
//   node extension/tests/engine/test-oxford.js [another file of the same shape]
const assert = require("assert"), fs = require("fs"), path = require("path");
for (const f of ["rules.js", "rules-new.js"]) require(`../../public/${f}`);
const RN = globalThis.NitpickyRulesNew;
const { rows } = JSON.parse(fs.readFileSync(process.argv[2] || path.join(__dirname, "..", "..", "..", "shared", "fixtures", "oxford.json"), "utf8"));
for (const [text, withIt, without] of rows) assert.deepStrictEqual([RN.oxford(text, true), RN.oxford(text, false)], [withIt, without], JSON.stringify(text));
const alone = { title: false, bracket: false, overreg: false, "spelling-dialect": false }, list = "We had eggs, milk and bread.", comma = "We had eggs, milk, and bread.";
for (const text of [list, comma]) assert.strictEqual(RN.applyText(text, text, alone), text, "off as shipped");
assert.strictEqual(RN.applyText(list, list, { ...alone, "oxford-comma": true }), comma);
assert.strictEqual(RN.applyText(comma, comma, { ...alone, "no-oxford-comma": true }), list);
console.log(`ok ${rows.length} rows`);
