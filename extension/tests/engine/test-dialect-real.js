// The browser engine's dialect fix on the real dev texts, against Python's: runs/ship.desk.<set>.json (final outputs, read only) through
// rules-new.js's dialectFix must give exactly runs/dialect.desk.<set>.<dialect>.json (nitpicky_eval/dialect_score.py wrote it from dialect.py).
//   node extension/tests/engine/test-dialect-real.js [runs folder] [folder of the Python outputs]      (skipped when the files are not there)
// The final outputs are rebuilt now and then, so compare against outputs made from the same finals: python -m nitpicky_eval.dialect_score
// (run from a folder with runs/ and data/) writes them next to the finals.
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
for (const f of ["rules.js", "rules-new.js"]) require(`../../public/${f}`);
const runs = process.argv[2] || path.join(PUBLIC, "..", "..", "runs"), expected = process.argv[3] || runs;
const on = { "spelling-dialect": true };
let texts = 0, changed = 0;
for (const set of ["dev", "casual-real-dev", "kinds-dev", "conll14", "bea19-dev"]) {
  const base = path.join(runs, `ship.desk.${set}.json`);
  if (!fs.existsSync(base)) { console.log(`skip ${set}: no ${base}`); continue; }
  const finals = JSON.parse(fs.readFileSync(base, "utf8"));
  for (const d of ["us", "uk", "ca", "au"]) {
    const want = JSON.parse(fs.readFileSync(path.join(expected, `dialect.desk.${set}.${d}.json`), "utf8"));
    assert.strictEqual(want.length, finals.length);
    finals.forEach((t, i) => {
      const got = globalThis.NitpickyRulesNew.dialectFix(t, d, on);
      if (got !== want[i]) assert.fail(`${set} ${d} #${i}: ${JSON.stringify(t.slice(0, 120))}\n  js:     ${JSON.stringify(got.slice(0, 120))}\n  python: ${JSON.stringify(want[i].slice(0, 120))}`);
      texts++;
      if (got !== t) changed++;
    });
  }
  console.log(`ok ${set}: JS equals Python for all four dialects`);
}
console.log(`${texts} texts checked, ${changed} changed by the fix, 0 differ from Python`);
