// Screenshots of the dictation bar's states in both live modes, light and dark (headless Chrome, the page tests' stand-in for Tauri; see ui-test/dictation-test.ts).
//   node scripts/dictation-shots.mjs <out folder>      (after: npx vite build --config vite.test.config.ts)
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const out = path.resolve(process.argv[2] ?? "dictation-shots");
const dist = fileURLToPath(new URL("../dist-test", import.meta.url));
// [file name, state, live mode]
const SHOTS = [
  ["bar-listening", "listening", "bar"], ["bar-live-words", "words", "bar"], ["bar-writing", "writing", "bar"], ["bar-kept", "kept", "bar"], ["bar-copied", "copied", "bar"], ["bar-nothing", "nothing", "bar"], ["bar-error", "error", "bar"],
  ["type-listening", "listening", "type"], ["type-writing", "writing", "type"], ["type-kept", "kept", "type"], ["type-copied", "copied", "type"], ["type-nothing", "nothing", "type"],
];
const SIZE = { bar: [420, 92], type: [236, 52] };
// The pill's mic (ui-test/pill-test.ts): [file name, shot, window width]; the windows are place.rs's sizes, 30 px tall.
const PILL = [["pill-rest", "rest", 96], ["pill-dot", "dot", 62], ["pill-mic-hover", "hover", 112], ["pill-mic-dot-hover", "dot-hover", 78], ["pill-mic-listening", "listening", 112], ["pill-mic-writing", "writing", 112]];
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json" };
fs.mkdirSync(out, { recursive: true });
const server = http.createServer((req, res) => {
  const file = path.join(dist, decodeURIComponent(req.url.split("?")[0]));
  fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debug = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-dictation-shots-"));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${debug}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, id = 0;
const waiting = new Map();
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    try { target = (await (await fetch(`http://127.0.0.1:${debug}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  const grab = async (page, name, theme, w, h) => {
    await send("Emulation.setDeviceMetricsOverride", { width: w + 40, height: h + 40, deviceScaleFactor: 4, mobile: false });
    await send("Page.navigate", { url: page });
    for (let i = 0; i < 100; i++) {
      await sleep(100);
      const r = await send("Runtime.evaluate", { expression: "document.body.dataset.ready === '1'", returnByValue: true });
      if (r.result?.result?.value) break;
    }
    await send("Runtime.evaluate", { expression: `document.body.style.margin='20px';document.body.style.background='${theme === "dark" ? "#c9c4b8" : "#4a4f59"}'` });
    const shot = await send("Page.captureScreenshot", { format: "png" });
    const file = path.join(out, `${name}-${theme}.png`);
    fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
    console.log(file);
  };
  for (const theme of ["light", "dark"]) {
    for (const [name, shot, width] of PILL) await grab(`http://127.0.0.1:${port}/pill-test.html?shot=${shot}&theme=${theme}`, name, theme, width, 30);
    for (const [name, state, live] of SHOTS) {
      const [w, h] = SIZE[live];
      // a margin round the window, so the capsule's shadow shows
      await send("Emulation.setDeviceMetricsOverride", { width: w + 40, height: h + 40, deviceScaleFactor: 3, mobile: false });
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/dictation-test.html?shot=${state}&live=${live}&theme=${theme}` });
      for (let i = 0; i < 100; i++) {
        await sleep(100);
        const r = await send("Runtime.evaluate", { expression: "document.body.dataset.ready === '1'", returnByValue: true });
        if (r.result?.result?.value) break;
      }
      await send("Runtime.evaluate", { expression: `document.body.style.margin='20px';document.body.style.background='${theme === "dark" ? "#c9c4b8" : "#4a4f59"}'` });
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${name}-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(file);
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
