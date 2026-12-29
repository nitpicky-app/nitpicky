// The spelling-dialect fix in the browser engine (rules-new.js dialectFix) against the pin everyone shares
// (fixtures/dialect.json, what nitpicky_model/dialect.py gives), and the embedded table against shared/dialect.json.
//   node extension/tests/engine/test-dialect.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
for (const f of ["rules.js", "rules-new.js", "memory.js"]) require(`../../public/${f}`);
const RN = globalThis.NitpickyRulesNew;
const fx = JSON.parse(fs.readFileSync(path.join(PUBLIC, "..", "..", "shared", "fixtures", "dialect.json"), "utf8"));
const on = { "spelling-dialect": true };

// the rule is on as shipped: a US writer gets color; a writer who turns it off gets nothing
assert.strictEqual(RN.dialectFix("The colour of the sky.", "us", undefined), "The color of the sky.");
const alone = { title: false, bracket: false, overreg: false };  // the other text rules need the dictionary
assert.strictEqual(RN.applyText("The colour.", "The colour.", alone, "us"), "The color.");
assert.strictEqual(RN.applyText("The colour.", "The colour.", { ...alone, "spelling-dialect": false }, "us"), "The colour.");
console.log("ok on as shipped, off when switched off");

for (const c of fx.cases) assert.strictEqual(RN.dialectFix(c.text, c.dialect, on), c.out, JSON.stringify(c));
assert.strictEqual(RN.dialectFix("The colour.", undefined, on), "The color.", "no dialect means US");
assert.strictEqual(RN.applyText("The colour.", "The colour.", { ...alone, ...on }, "uk"), "The colour.");
assert.strictEqual(RN.applyText("The colour.", "The colour.", { ...alone, ...on }, "us"), "The color.", "applyText ends with the fix");
console.log(`ok ${fx.cases.length} fixture cases`);

// the embedded table is the Python one
const table = JSON.parse(fs.readFileSync(path.join(PUBLIC, "..", "..", "shared", "dialect.json"), "utf8"));
assert.deepStrictEqual(JSON.parse(RN.dialectJson()), table, "rules-new.js's table differs from shared/dialect.json: run python -m nitpicky_model.export_dialect");
console.log("ok the embedded table is dialect.json");

// a word that is also an Object property is not a pair
assert.strictEqual(RN.dialectFix("The constructor and toString.", "us", on), "The constructor and toString.");
console.log("ok no Object.prototype pairs");

// the system language gives the dialect: one row per locale (the same rows as Python's and Rust's tests)
const NM = globalThis.NitpickyMemory;
for (const [tag, want] of fx.locales) assert.strictEqual(NM.fromLocale(tag), want, tag);
assert.strictEqual(NM.fromLocale(undefined), "us");
assert.strictEqual(NM.fromLocale("en-constructor"), "us", "a region that is an Object property is no region");
console.log(`ok ${fx.locales.length} locale rows`);

// a first run picks it once, from the language; a stored dialect is never overwritten; the note is stored for the next popup open
const stored = {};
globalThis.chrome = { storage: { local: { get: async (d) => ({ ...d, ...stored }), set: async (v) => Object.assign(stored, v) } } };
(async () => {
  assert.deepStrictEqual(await NM.ensureDialect("en-AU"), { dialect: "au", fresh: true });
  assert.deepStrictEqual(stored, { dialect: "au", dialectNote: true });
  assert.deepStrictEqual(await NM.ensureDialect("en-GB"), { dialect: "au", fresh: false }, "a stored dialect is not replaced by the language's");
  stored.dialect = "klingon";
  assert.deepStrictEqual(await NM.ensureDialect("en-IE"), { dialect: "uk", fresh: true }, "a stored dialect that is none is replaced");
  console.log("ok ensureDialect");
})().catch((e) => { console.error(e); process.exit(1); });

// SCOWL's copyright notice ships with the table made from it: a NOTICE file (the extension build copies public/, the desktop installer lists it in
// tauri.conf.json), and a header where the table is embedded (here, and in the Rust include)
{
  const root = path.join(PUBLIC, "..", "..");
  const notice = fs.readFileSync(path.join(PUBLIC, "NOTICE-SCOWL.txt"), "utf8").replace(/\r\n/g, "\n");
  assert.ok(notice.includes("Copyright 2000-2026 by Kevin Atkinson") && notice.includes("=== UKACD") && notice.includes("=== WordNet"), "the notice is SCOWL's whole Copyright file");
  const original = path.join(root, "data", "dialect", "scowl", "Copyright");
  if (fs.existsSync(original)) assert.ok(notice.endsWith(fs.readFileSync(original, "utf8").replace(/\r\n/g, "\n")), "verbatim");
  const js = fs.readFileSync(path.join(PUBLIC, "rules-new.js"), "utf8");
  assert.ok(/SCOWL[^]*Kevin Atkinson[^]*NOTICE-SCOWL\.txt[^]*BEGIN dialect table/.test(js), "rules-new.js: a header comment above the table");
  const rs = fs.readFileSync(path.join(root, "desktop", "engine", "src", "rules_new.rs"), "utf8");
  assert.ok(/SCOWL[^]*Kevin Atkinson[^]*NOTICE-SCOWL\.txt[^]*dialect\.json/.test(rs), "rules_new.rs: a header comment at the include");
  const setup = fs.readFileSync(path.join(root, "desktop", "setup", "scripts", "build-setup.mjs"), "utf8");
  assert.ok(/const files = \[appExe, \.\.\.notices,/.test(setup) && setup.includes('"NOTICE-SCOWL.txt"'), "the setup carries it");
  const check = fs.readFileSync(path.join(PUBLIC, "..", "tests", "manifest-check.mjs"), "utf8");
  assert.ok(check.includes("NOTICE-SCOWL.txt"), "the build check looks for it in the built folder");
  console.log("ok SCOWL notice");
}
