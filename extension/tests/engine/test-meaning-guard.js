// The meaning guard: the cases of shared/fixtures/meaning_guard_cases.json, which
// edits.py's suggestions() and edits.rs's suggestions_with answer the same: the model's output through the voice filters, applied.
// node extension/tests/engine/test-meaning-guard.js   (no models; nothing is started)
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
for (const f of ["ai-tells.js", "rules.js", "rules-new.js", "llm-engine.js"]) require("../../public/" + f);
const { suggestions } = globalThis.NitpickyLLM;

const fixture = JSON.parse(fs.readFileSync(path.join(PUBLIC, "../../shared/fixtures/meaning_guard_cases.json"), "utf8"));
const apply = (src, edits) => edits.reduceRight((t, e) => t.slice(0, e.start) + e.replacement + t.slice(e.end), src);
for (const c of fixture.cases) assert.strictEqual(apply(c.src, suggestions(c.src, c.hyp, undefined, c.owners)), c.want, JSON.stringify(c));
console.log(`meaning guard: ${fixture.cases.length} cases ok`);
