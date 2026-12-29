// Opens index.html?model=<repo> in headless Chrome with WebGPU for each model and prints its one result line.
//   node extension/tools/b2-speed/run.mjs onnx-community/Qwen3-0.6B-ONNX onnx-community/Qwen3-1.7B-ONNX ...
// Up to 20 minutes per model (the first run downloads it). One Chrome profile for all models, deleted at the end.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const here = path.dirname(fileURLToPath(import.meta.url));
const page = fs.readFileSync(path.join(here, "index.html"));
const MODELS = path.resolve(here, "..", "..", "..", "data", "models", "b2");  // ?local=1 models, served at /models/
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(req.url.split("?")[0]);
  if (!url.startsWith("/models/")) { res.writeHead(200, { "content-type": "text/html" }); res.end(page); return; }
  const file = path.join(MODELS, url.slice("/models/".length));
  if (!file.startsWith(MODELS) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) { res.writeHead(404); res.end(); return; }
  res.writeHead(200, { "content-type": file.endsWith(".json") ? "application/json" : "application/octet-stream", "content-length": fs.statSync(file).size });
  fs.createReadStream(file).pipe(res);
});
const local = process.argv.includes("--local");
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debugPort = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-b2-"));
const chrome = spawn(CHROME, ["--headless=new", "--enable-unsafe-webgpu", "--ignore-gpu-blocklist", `--remote-debugging-port=${debugPort}`,
  `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    try { target = (await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  if (!target) throw new Error("Chrome did not start");
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  for (const model of process.argv.slice(2).filter((a) => !a.startsWith("--"))) {
    await send("Page.navigate", { url: `http://127.0.0.1:${port}/?model=${encodeURIComponent(model)}${local ? "&local=1" : ""}` });
    let text = "";
    for (let i = 0; i < 2400 && !text; i++) {  // up to 20 min
      await sleep(500);
      const r = await send("Runtime.evaluate", { expression: "document.getElementById('results')?.textContent || ''", returnByValue: true });
      text = r.result?.result?.value || "";
    }
    console.log(text || `TIMED OUT ${model}`);
  }
  ws.close();
} finally {
  try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {}
  server.close();
  try { fs.rmSync(profile, { recursive: true, force: true }); } catch {}
}
