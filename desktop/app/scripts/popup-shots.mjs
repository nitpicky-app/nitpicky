// Screenshots of the tray popup's screens in light and dark (headless Chrome, the page tests' stand-in for Tauri; see ui-test/popup-test.ts).
//   node scripts/popup-shots.mjs <out folder> [only the shots starting with this]      (after: npx vite build --config vite.test.config.ts)
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const out = path.resolve(process.argv[2] ?? "popup-shots");
const dist = fileURLToPath(new URL("../dist-test", import.meta.url));
const SHOTS = [["home", "home"], ["starting", "home&starting=1"], ["tools", "tools"], ["settings", "settings"], ["settings-general", "settings:general"], ["settings-model", "settings:model"], ["settings-yours", "settings:yours"], ["settings-general-more", "settings:general&scroll=theme"], ["settings-general-keys", "settings:general&scroll=autostart"], ["settings-model-more", "settings:model&scroll=get-models"], ["settings-yours-more", "settings:yours&scroll=open-words"], ["settings-apps-more", "settings:apps&scroll=open-boxes"], ["rules", "settings:rules"], ["words", "settings:words"], ["apps", "settings:apps"], ["boxes", "settings:boxes"], ["dictation", "settings:dictation"], ["dictation-more", "settings:dictation&scroll=dictation-fixes"],
  ["deberta", "settings:model&deberta&scroll=330"], ["own-closed", "tools&scroll=140"], ["own-open", "settings:model&own=grammar:open"], ["own-found", "tools&own=rewriter:found"], ["own-files", "tools&own=rewriter:files"], ["own-used", "tools&own=rewriter:used"],
  ["gpu-grammar", "settings:model&gpu=grammar:passed"], ["gpu-grammar-slower", "settings:model&gpu=grammar:slower"], ["gpu-grammar-refused", "settings:model&gpu=grammar:different"], ["gpu-grammar-failed", "settings:model&gpu=grammar:failed"],
  ["gpu-grammar-dropdown", "settings:model&gpu=grammar:menu"], ["gpu-grammar-toobig", "settings:model&gpu=grammar:toobig"], ["gpu-rewriter", "tools&gpu=rewriter:passed"], ["gpu-dictation", "settings:dictation&gpu=dictation:passed"]];
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json" };
fs.mkdirSync(out, { recursive: true });
const server = http.createServer((req, res) => {
  const file = path.join(dist, decodeURIComponent(req.url.split("?")[0]));
  fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debug = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-popup-shots-"));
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
  await send("Emulation.setDeviceMetricsOverride", { width: 392, height: 500, deviceScaleFactor: 2, mobile: false });
  for (const theme of ["light", "dark"]) {
    for (const [name, spec] of SHOTS.filter(([n]) => !process.argv[3] || n.startsWith(process.argv[3]))) {
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/popup-test.html?shot=${spec}&theme=${theme}` });
      for (let i = 0; i < 100; i++) {
        await sleep(100);
        const r = await send("Runtime.evaluate", { expression: "document.body.dataset.ready === '1'", returnByValue: true });
        if (r.result?.result?.value) break;
      }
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
