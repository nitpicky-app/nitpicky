// The latency of one-retry against best of 4 with the JS port, on this computer's llama-server.
//   node extension/tools/rewrite-latency.mjs [model.gguf] [--passages runs/port/latency-passages.json] [--out runs/port/latency.json] [--port 18083]
// The GGUF is the first argument (default data/models/nitpicky-rewriter-2b.Q8_0.gguf, the rewriter the apps ship).
// The passages come from `random.Random(1130).sample(dev rows, 100)` . The tool starts its own
// llama-server (b12855, CPU only with --device none, never port 8080) and stops it when it ends.
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url)), root = path.resolve(here, "..", "..");
const arg = (name, fallback) => { const i = process.argv.indexOf(`--${name}`); return i >= 0 ? process.argv[i + 1] : fallback; };
const passagesFile = path.resolve(root, arg("passages", "runs/port/latency-passages.json"));
const outFile = path.resolve(root, arg("out", "runs/port/latency.json"));
const port = Number(arg("port", "18083"));
if (port === 8080) throw new Error("never port 8080");
const modelArg = process.argv[2] && !process.argv[2].startsWith("--") ? process.argv[2] : "data/models/nitpicky-rewriter-2b.Q8_0.gguf";
const SERVER = path.join(root, "data", "llama-b12855", "llama-server.exe"), MODEL = path.resolve(root, modelArg);

const require = createRequire(import.meta.url);
for (const f of ["ai-tells.js", "rules.js", "rules-new.js", "llm-engine.js", "writing-tools.js"]) require(path.join(here, "..", "public", f));
const T = globalThis.NitpickyTools;

const median = (a) => { const s = [...a].sort((x, y) => x - y); return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2; };
const mean = (a) => a.reduce((x, y) => x + y, 0) / a.length;
const p90 = (a) => [...a].sort((x, y) => x - y)[Math.floor(0.9 * (a.length - 1))];

function start(parallel) {
  const child = spawn(SERVER, ["-m", MODEL, "--port", String(port), "-t", "12", "--device", "none", "--parallel", String(parallel), "-c", String(2048 * parallel), "--reasoning-format", "none"], { stdio: "ignore" });
  return child;
}
async function ready(child) {
  for (let i = 0; i < 180; i++) {
    if (child.exitCode !== null) throw new Error(`llama-server exited with ${child.exitCode}`);
    try { if ((await fetch(`http://127.0.0.1:${port}/health`)).ok) return; } catch { /* not yet */ }
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error("llama-server didn't get ready");
}
const post = async (route, body) => {
  const response = await fetch(`http://127.0.0.1:${port}${route}`, { method: "POST", body: JSON.stringify(body) });
  if (!response.ok) throw new Error(`${route}: ${response.status}`);
  return response.json();
};
async function timed(text, mode) {
  const began = performance.now();
  const done = await T.rewriteWithModel(text, () => false, null, { mode, amount: "mid", post });
  return { s: (performance.now() - began) / 1000, out: done.text, tries: done.tries, passes: T.rewritePasses(text, done.text) };
}
async function workingSetMb(pid) { // the server's memory, from the OS (PowerShell), in MB
  const { execFileSync } = await import("node:child_process");
  const out = execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process -Id ${pid}).WorkingSet64 / 1MB`]).toString();
  return Number(out.trim());
}
const summarize = (rows, key = "s") => {
  const per100 = rows.map((r) => (r[key] / r.words) * 100);
  return { median: median(per100), mean: mean(per100), p90: p90(per100), passes: rows.filter((r) => r.passes).length / rows.length };
};

const passages = JSON.parse(fs.readFileSync(passagesFile, "utf8")).map((p) => ({ ...p, words: p.text.split(/\s+/).filter(Boolean).length }));
const result = { build: 12855, passages: passages.length, order: "alternating", arms: {} };
let server = start(4);
try {
  await ready(server);
  await timed(passages[0].text, "retry"); await timed(passages[1].text, "best4"); // warm-up, not counted
  const retry = [], best4 = [];
  for (const [i, p] of passages.entries()) {
    const order = i % 2 === 0 ? ["retry", "best4"] : ["best4", "retry"];
    for (const mode of order) {
      const r = { id: p.id, words: p.words, ...(await timed(p.text, mode)) };
      (mode === "retry" ? retry : best4).push(r);
    }
    if ((i + 1) % 10 === 0) console.log(`${i + 1}/${passages.length}: retry ${median(retry.map((r) => (r.s / r.words) * 100)).toFixed(1)} s/100w, best4 ${median(best4.map((r) => (r.s / r.words) * 100)).toFixed(1)} s/100w`);
  }
  result.arms.retry = { ...summarize(retry), mean_tries: mean(retry.map((r) => r.tries)) };
  result.arms.best4 = { ...summarize(best4), mean_tries: mean(best4.map((r) => r.tries)) };
  result.ratio_median = result.arms.best4.median / result.arms.retry.median;
  result.rule = "best4 is the default if the ratio is <= 1.6";
  result.best4_is_default = result.ratio_median <= 1.6;
  result.working_set_mb = await workingSetMb(server.pid);
  result.rows = { retry, best4 };
} finally {
  server.kill();
}
// Reported: best of 4 when the server has one slot, so its four requests queue (25 of the same passages).
await new Promise((r) => setTimeout(r, 2000));
server = start(1);
try {
  await ready(server);
  await timed(passages[0].text, "retry");
  const queued = [];
  for (const p of passages.slice(0, 25)) queued.push({ id: p.id, words: p.words, ...(await timed(p.text, "best4")) });
  const same = result.rows.best4.slice(0, 25);
  result.parallel1 = { passages: 25, median_best4_one_slot: summarize(queued).median, median_best4_four_slots_same_passages: summarize(same).median };
} finally {
  server.kill();
}
fs.mkdirSync(path.dirname(outFile), { recursive: true });
fs.writeFileSync(outFile, JSON.stringify(result, null, 1));
console.log(JSON.stringify({ ...result, rows: undefined }, null, 1));
