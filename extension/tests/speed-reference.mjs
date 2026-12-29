// Not a test: the browser speed test's numbers for extension/lib/speed-reference.json (GPU and speed plan).
//   node extension/tests/speed-reference.mjs [runs, 3] [--folder <built folder>]
// Runs speed-test.html?test in the page runner's own headless Chrome once per run (a fresh browser each time), reads the page's BENCH line,
// and prints every run plus the median of each score as a `Bench` (the shape of speed-reference.json's bench.extension). Run it on an idle
// computer, plugged in, with nothing else running: it measures the machine.
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const folderAt = args.indexOf("--folder");
const runs = Number(args.find((a, i) => !a.startsWith("--") && i !== folderAt + 1) || 3);
const runner = path.join(path.dirname(fileURLToPath(import.meta.url)), "run-page-tests.mjs");
const pass = folderAt >= 0 ? ["--folder", args[folderAt + 1]] : [];
const benches = [];
for (let i = 0; i < runs; i++) {
  const out = execFileSync("node", [runner, ...pass, "speed-test.html?test"], { encoding: "utf8" });
  const line = out.split("\n").find((l) => l.includes("BENCH "));
  if (!line) throw new Error(`no BENCH line in:\n${out}`);
  const bench = JSON.parse(line.slice(line.indexOf("BENCH ") + 6, line.lastIndexOf(" threads")));
  console.log(`run ${i + 1}: ${JSON.stringify(bench)} ${line.slice(line.lastIndexOf("threads"))}`);
  benches.push(bench);
}
const median = (key) => { const v = benches.map((b) => b[key]).sort((a, b) => a - b); return v[Math.floor(v.length / 2)]; };
console.log(`median: ${JSON.stringify({ single: median("single"), multi: median("multi"), memGbps: median("memGbps") })}`);
