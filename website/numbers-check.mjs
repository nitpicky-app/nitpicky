// Every benchmark number on the website must be written in MODEL_CARD.md, so the site can't drift from the measured results.
//   node website/numbers-check.mjs
// Numbers to check are marked data-num in the HTML; each must appear in the card as written (e.g. "72.3", "45.2%").
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const card = readFileSync(join(here, "..", "docs", "MODEL_CARD.md"), "utf8");
// As written, not inside a longer number: "5.6" mustn't pass because the card says "75.6".
const escape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
export const inCard = (n, text = card) => new RegExp(`(?<![\\d.])${escape(n)}(?![\\d])`).test(text);
assert.ok(inCard("5.6", "from 5.6 to 7") && !inCard("5.6", "rose to 75.6") && !inCard("2.4%", "scored 72.4%"), "inCard matches whole numbers only");
let failed = 0, checked = 0;
for (const page of ["index.html", "benchmarks.html"]) {
  const html = readFileSync(join(here, page), "utf8");
  const marked = [...html.matchAll(/<(\w+)[^>]*\bdata-num\b[^>]*>([^<]+)</g)].map((m) => m[2].trim());
  assert.ok(marked.length > 0, `${page} marks no numbers`);
  for (const n of marked) {
    checked++;
    if (!inCard(n)) { failed++; console.log(`FAIL ${page}: ${n} is not in MODEL_CARD.md`); }
  }
}
// The pages load site.css and site.js with ?v=<first 8 hex of sha256(css + js)>, so a visitor's browser can't keep running an older
// copy after a change. A stale tag fails here; fix it by rerunning the tag step (see website/README or this check's message).
const { createHash } = await import("node:crypto");
const version = createHash("sha256").update(Buffer.concat([readFileSync(join(here, "site.css")), readFileSync(join(here, "site.js"))])).digest("hex").slice(0, 8);
for (const page of ["index.html", "benchmarks.html"]) {
  const html = readFileSync(join(here, page), "utf8");
  for (const file of ["site.css", "site.js"]) {
    if (!html.includes(`${file}?v=${version}`)) { failed++; console.log(`FAIL ${page}: ${file} isn't tagged ?v=${version} (the files changed; update the tag)`); }
  }
}
console.log(failed ? `NUMBERS FAILED: ${failed} of ${checked}` : `NUMBERS PASSED: ${checked} numbers, all in MODEL_CARD.md`);
process.exit(failed ? 1 : 0);
