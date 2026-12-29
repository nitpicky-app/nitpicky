// Screenshots of the setup window's pages in light and dark (headless Chrome, the page tests' stand-in for Tauri; see ui-test/welcome-test.ts), and a
// check that nothing is clipped at 100, 125 and 150 percent scaling, in the window's own size and in the shorter one a small screen leaves.
//   npx vite build --config vite.welcome-test.config.ts      (first)
//   node scripts/welcome-shots.mjs <out folder>
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const out = path.resolve(process.argv[2] ?? "welcome-shots");
const dist = fileURLToPath(new URL("../dist-test-welcome", import.meta.url));
const SHOTS = ["welcome", "uses", "uses-open", "uses-writer", "plan", "plan-thorough", "model", "model-compare", "model-missing", "files-missing", "files-ready", "files-12b", "try", "spelling", "spelling-more", "done", "done-nomodel"];
const NAMES = { uses: "2-uses", "uses-open": "2a-uses-fix-and-dictation", "uses-writer": "2b-uses-fix-and-rewrite", plan: "3-plan", "plan-thorough": "3a-plan-thorough", welcome: "0-welcome", model: "1-model-numbers", "model-compare": "1b-model-compare", "model-missing": "1c-model-not-set-up", "files-missing": "2a-files-missing", "files-ready": "2b-files-ready", "files-12b": "2c-files-12b", try: "3-try-it", spelling: "4a-spelling", "spelling-more": "4b-spelling-apps", done: "5a-done", "done-nomodel": "5b-done-no-model" };
const SIZES = [[520, 560], [520, 470]];
const SCALES = [1, 1.25, 1.5];
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".woff2": "font/woff2", ".png": "image/png" };
fs.mkdirSync(out, { recursive: true });
const server = http.createServer((req, res) => {
  const file = path.join(dist, decodeURIComponent(req.url.split("?")[0]));
  fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debug = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-welcome-shots-"));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${debug}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, id = 0, problems = 0;
const waiting = new Map();
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
const value = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result?.result?.value;
async function open(spec, theme, width, height, scale) {
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await send("Page.navigate", { url: `http://127.0.0.1:${port}/welcome-test.html?shot=${spec}&theme=${theme}` });
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    if (await value("document.body.dataset.ready === '1'")) break;
  }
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
  // The shots: the window's own size, twice the pixels.
  for (const theme of ["light", "dark"]) {
    for (const spec of SHOTS) {
      await open(spec, theme, 520, 560, 2);
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${NAMES[spec]}-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(file);
    }
  }
  // The pages with choosers open, in a window tall enough to see every card (the real window scrolls).
  for (const theme of ["light", "dark"]) {
    for (const spec of ["uses-open", "uses-writer"]) {
      await open(spec, theme, 520, 980, 2);
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${NAMES[spec]}-tall-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(file);
    }
  }
  // The fit: each page at each scaling and window size (the shorter one is what a 1366x768 screen at 150% leaves).
  for (const [width, height] of SIZES) {
    for (const scale of SCALES) {
      const bad = [];
      for (const spec of SHOTS) {
        await open(spec, "light", width, height, scale);
        const found = await value("window.__fit()");
        if (found?.length) bad.push(`${spec}: ${found.join("; ")}`);
      }
      problems += bad.length;
      console.log(`${width}x${height} at ${scale * 100}%: ${bad.length ? bad.join(" | ") : "nothing clipped on any page"}`);
    }
  }
} finally {
  try { ws?.close(); } catch {}
  spawn("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" });
  server.close();
  await sleep(1500);
  try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch {}
}
process.exit(problems ? 1 : 0);
