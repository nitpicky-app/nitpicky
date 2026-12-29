// Read aloud's voice (pocket-tts.js) in headless Chrome, as it ships: seconds per line, time to the first sound, and the sound itself for listening.
//   node extension/tests/voice-bench.mjs <out folder> [--voices jane,alba] [--threads 2] [--lines lines.json] [--web]
// The model from data/pocket-tts, the voices from data/pocket-tts/voices; --web downloads both from where the apps do (130 MB). Own Chrome, own temp profile, killed by its own PID; nothing else is touched.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url)), root = path.resolve(here, "..", "..");
const args = process.argv.slice(2), opt = (n, d) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : d);
const out = args[0], linesFile = opt("lines", "");
const lines = linesFile ? JSON.parse(fs.readFileSync(linesFile, "utf8")) : ["Thanks for getting back to me.", "I'll send the revised schedule on Thursday, and we can go over the budget when you're back from Leeds."];
fs.mkdirSync(out, { recursive: true });
const MOUNTS = { "/__model/": path.join(root, "data/pocket-tts"), "/": path.join(root, "extension/public") };
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".wasm": "application/wasm", ".json": "application/json" };
const page = `<!doctype html><meta charset="utf-8"><pre id="results"></pre><script src="/pocket-tts.js"></script><script type="module">
const out = { isolated: crossOriginIsolated, lines: [] };
try {
  const ort = await import("/grammar/ort.wasm.min.mjs");
  ort.env.wasm.wasmPaths = "/grammar/";
  const get = async (name) => (await fetch("/__model/" + name)).arrayBuffer();
  const spent = {}, openSession = ort.InferenceSession.create.bind(ort.InferenceSession);  // seconds in each part of the model
  const timed = { env: ort.env, Tensor: ort.Tensor, InferenceSession: { create: async (bytes, o) => {
    const session = await openSession(bytes, o), part = session.inputNames.length + " inputs";
    return { outputNames: session.outputNames, run: async (feeds) => { const at = performance.now(), result = await session.run(feeds); const s = (spent[part] ??= [0, 0]); s[0] += (performance.now() - at) / 1000; s[1]++; return result; } };
  } } };
  let t = performance.now();
  const graph = async () => new Uint8Array(await (await fetch("/pocket-tts-main.onnx")).arrayBuffer());
  const tts = ${args.includes("--web")} ? await NitpickyPocket.open({ ort: timed, graph, threads: ${Number(opt("threads", "2"))} })
    : await NitpickyPocket.create({ ort: timed, graph, threads: ${Number(opt("threads", "2"))}, file: async (f) => new Uint8Array(await get(f)), voice: (v) => get("voices/" + v + ".safetensors") });
  out.load = +((performance.now() - t) / 1000).toFixed(2);
  for (const voice of ${JSON.stringify(opt("voices", "jane").split(","))}) for (const [i, line] of ${JSON.stringify(lines).replace(/</g, "\\u003c")}.entries()) {
    t = performance.now();
    let first;
    const audio = await tts.speak(line, voice, { onAudio: () => { first ??= performance.now() - t; } });
    const took = (performance.now() - t) / 1000, seconds = audio.length / NitpickyPocket.RATE;
    await fetch("/__save/" + voice + "-" + i + ".wav", { method: "POST", body: NitpickyPocket.wav(audio) });
    out.lines.push([voice, i, "sound " + seconds.toFixed(2) + " s, made in " + took.toFixed(2) + " s, first after " + (first / 1000).toFixed(2) + " s"].join(" "));
  }
  out.spent = Object.fromEntries(Object.entries(spent).map(([k, [s, n]]) => [k, s.toFixed(2) + " s in " + n + " runs"]));
} catch (error) { out.error = String(error?.stack || error); }
document.getElementById("results").textContent = JSON.stringify(out, null, 1);
</script>`;
const server = http.createServer((req, res) => {
  const url = decodeURIComponent(req.url.split("?")[0]);
  if (url.startsWith("/__save/")) { req.pipe(fs.createWriteStream(path.join(out, path.basename(url)))).on("finish", () => { res.writeHead(204); res.end(); }); return; }
  if (url === "/__bench.html") { res.writeHead(200, { "content-type": "text/html", "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" }); res.end(page); return; }
  let file;
  for (const [prefix, dir] of Object.entries(MOUNTS)) if (dir && url.startsWith(prefix)) { file = path.join(dir, url.slice(prefix.length)); break; }
  fs.readFile(file ?? "", (error, data) => {
    if (error) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(file)] || "application/octet-stream", "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" });
    res.end(data);
  });
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debugPort = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-tests-voice-"));
const chrome = spawn("C:/Program Files/Google/Chrome/Application/chrome.exe", ["--headless=new", `--remote-debugging-port=${debugPort}`, `--user-data-dir=${profile}`,
  "about:blank"], { stdio: "ignore" });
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
await send("Page.navigate", { url: `http://127.0.0.1:${port}/__bench.html` });
let text = "";
for (let i = 0; i < 1800 && !text; i++) { await sleep(1000); text = (await send("Runtime.evaluate", { expression: "document.getElementById('results')?.textContent || ''", returnByValue: true })).result?.result?.value || ""; }
console.log(text || "TIMED OUT");
ws.close();
cleanup();
process.exit(text ? 0 : 1);
