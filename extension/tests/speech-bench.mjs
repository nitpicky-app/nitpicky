// Seconds per 10 s of speech for the in-browser Nano, in headless Chrome (WASM, and WebGPU where it works).
//   node extension/tests/speech-bench.mjs [--backend wasm|webgpu] [--threads 4] [--runs 2] [--ort <folder with ort.webgpu.min.mjs>] clip-id ...
// Serves extension/public (the engine and onnxruntime-web, as they ship), the model from data/onnx/speech/cohere-nano and the clips from data/dictation-clips/bakeoff20.
// Prints the page's JSON. Own Chrome, own temp profile, killed by its own PID; nothing else is touched.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url)), root = path.resolve(here, "..", "..");
const args = process.argv.slice(2), opt = (n, d) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : d);
const backend = opt("backend", "wasm"), threads = opt("threads", "4"), runs = opt("runs", "2"), ortFolder = opt("ort", "");
const valued = ["--backend", "--threads", "--runs", "--ort"].flatMap((f) => (args.includes(f) ? [args.indexOf(f), args.indexOf(f) + 1] : []));
const clips = args.filter((a, i) => !a.startsWith("--") && !valued.includes(i));
const MOUNTS = { "/__model/": path.join(root, "data/onnx/speech/cohere-nano"), "/__clips/": path.join(root, "data/dictation-clips/bakeoff20"), "/__ortgpu/": ortFolder, "/": path.join(root, "extension/public") };
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm", ".json": "application/json", ".wav": "audio/wav", ".txt": "text/plain" };
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(req.url.split("?")[0]);
  let file;
  if (url === "/__bench.html") file = path.join(here, "speech-bench.html");
  else for (const [prefix, dir] of Object.entries(MOUNTS)) if (dir && url.startsWith(prefix)) { file = path.join(dir, url.slice(prefix.length)); break; }
  fs.readFile(file ?? "", (error, data) => {
    if (error) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(file)] || "application/octet-stream", "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" });
    res.end(data);
  });
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debugPort = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-tests-bench-"));
const chrome = spawn("C:/Program Files/Google/Chrome/Application/chrome.exe", ["--headless=new", `--remote-debugging-port=${debugPort}`, `--user-data-dir=${profile}`,
  ...(backend === "webgpu" ? ["--enable-unsafe-webgpu", "--enable-features=WebGPU,Vulkan", "--use-angle=vulkan"] : []), "about:blank"], { stdio: "ignore" });
const cleanup = () => { try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {} try { server.close(); } catch {} try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch {} };
process.on("exit", cleanup);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let target;
for (let i = 0; i < 75 && !target; i++) { try { target = (await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json()).find((t) => t.type === "page"); } catch {} if (!target) await sleep(200); }
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let id = 0; const waiting = new Map();
ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
await send("Page.navigate", { url: `http://127.0.0.1:${port}/__bench.html?backend=${backend}&threads=${threads}&runs=${runs}&clips=${clips.join(",")}` });
let text = "";
for (let i = 0; i < 1800 && !text; i++) { await sleep(1000); text = (await send("Runtime.evaluate", { expression: "document.getElementById('results')?.textContent || ''", returnByValue: true })).result?.result?.value || ""; }
console.log(text || "TIMED OUT");
ws.close();
cleanup();
process.exit(text ? 0 : 1);
