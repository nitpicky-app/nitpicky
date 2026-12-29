// Screenshots of the suggestions panel in light and dark (headless Chrome; the page tests' stand-in for Tauri, ui-test/panel-test.ts).
//   node scripts/panel-shots.mjs <out folder>      (after: npx vite build --config vite.panel-test.config.ts)
// "Shots" are the panel alone, in a window as tall as its content (at most 640 px, the work area stand-in); "scenes" put it on a stand-in desktop
// where place.rs puts it.
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const out = path.resolve(process.argv[2] ?? "panel-shots");
const dist = fileURLToPath(new URL("../dist-test-panel", import.meta.url));
const SHOTS = [["1-normal", "normal"], ["2-many-scrolling", "many"], ["3-selection", "selection"], ["4-rewrite", "rewrite"], ["4-rewriting", "rewriting"], ["4-rewriting-parts", "live"], ["5-stats", "stats"], ["6-history", "history"], ["7-nothing-to-fix", "empty"]];
const SCENES = [["8-near-the-bottom", "bottom"], ["9-pill-at-the-right-edge", "right"]];
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".woff2": "font/woff2" };
fs.mkdirSync(out, { recursive: true });
const server = http.createServer((req, res) => {
  const file = path.join(dist, decodeURIComponent(req.url.split("?")[0]));
  fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debug = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-panel-shots-"));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${debug}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, id = 0;
const waiting = new Map();
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true })).result?.result?.value;
async function ready() {
  for (let i = 0; i < 150; i++) {
    await sleep(100);
    if (await evaluate("document.body.dataset.ready === '1'")) return;
  }
  throw new Error("the page never got ready");
}
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    try { target = (await (await fetch(`http://127.0.0.1:${debug}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  for (const theme of ["light", "dark"]) {
    for (const [name, spec] of SHOTS) {
      // Tall first, to read the content's height; then a window of that height (at most 640 px), as Rust sizes it.
      await send("Emulation.setDeviceMetricsOverride", { width: 380, height: 1600, deviceScaleFactor: 2, mobile: false });
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/panel-test.html?shot=${spec}&theme=${theme}` });
      await ready();
      const height = Math.min(Math.ceil(await evaluate("window.__height")), spec === "many" ? 640 : 760);
      await send("Emulation.setDeviceMetricsOverride", { width: 380, height, deviceScaleFactor: 2, mobile: false });
      await sleep(500);
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${name}-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(file, height);
    }
    for (const [name, spec] of SCENES) {
      await send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 720, deviceScaleFactor: 1, mobile: false });
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/panel-test.html?screen=${spec}&theme=${theme}` });
      await ready();
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${name}-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(file, await evaluate("document.body.dataset.side"));
    }
  }
} finally {
  try { ws?.close(); } catch {}
  spawn("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" });
  server.close();
  await sleep(1500);
  try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch {}
}
process.exit(0);
