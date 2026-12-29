// A real app window, once: starts the built app with --test-pill --open-popup on a temp settings file (never the real one), asks its WebView2 (over
// the DevTools port) which font the popup page really uses, then does the same with the panel's page, and stops only its own process.
//   node scripts/real-window-font.mjs [<screenshot folder>]      (after: cargo build -p nitpicky-app, in desktop/)
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const exe = fileURLToPath(new URL("../../target/debug/nitpicky-app.exe", import.meta.url));
const shots = process.argv[2] && path.resolve(process.argv[2]);
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-real-font-"));
const settings = path.join(dir, "settings.json");
fs.writeFileSync(settings, "{}");
const port = 9700 + Math.floor(Math.random() * 200);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const app = spawn(exe, ["--test-pill", "--open-popup", "--port", "0", "--test-run", "--settings", settings], {
  stdio: "ignore", env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, WEBVIEW2_USER_DATA_FOLDER: path.join(dir, "wv2") },
});
async function targets() { try { return await (await fetch(`http://127.0.0.1:${port}/json/list`)).json(); } catch { return []; } }
async function attach(t) {
  const ws = new WebSocket(t.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0; const wait = new Map();
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && wait.has(m.id)) { wait.get(m.id)(m); wait.delete(m.id); } });
  const send = (method, params = {}) => new Promise((r) => { const n = ++id; wait.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  const ev = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result?.result?.value;
  return { send, ev, close: () => ws.close() };
}
const probe = `(async () => { await document.fonts.ready; const loaded = await document.fonts.load('400 14px "Nitpicky UI"').then((f) => f.map((x) => x.status)).catch((e) => String(e));
  return { url: location.href, family: getComputedStyle(document.querySelector('#app button, #app > *, body')).fontFamily, face: loaded, check: document.fonts.check('14px "Nitpicky UI"'), families: [...new Set([...document.querySelectorAll('#app *')].map((e) => getComputedStyle(e).fontFamily.slice(0, 30)))], sheet: [...document.fonts].map((f) => f.family + ':' + f.status) }; })()`;
try {
  let list = [];
  for (let i = 0; i < 60 && !list.some((t) => /popup\.html/.test(t.url)); i++) { await sleep(500); list = await targets(); }
  console.log("targets:", list.map((t) => t.url).join(" | "));
  const popup = list.find((t) => /popup\.html/.test(t.url));
  const p = await attach(popup);
  await sleep(1500);
  console.log("popup:", JSON.stringify(await p.ev(probe)));
  if (shots) { fs.mkdirSync(shots, { recursive: true }); const r = await p.send("Page.captureScreenshot", { format: "png" }); fs.writeFileSync(path.join(shots, "real-window-popup.png"), Buffer.from(r.result.data, "base64")); }
  // The panel's page in a real window too: the pill's webview is sent to panel.html (its styles are what matter; Rust isn't driving it).
  const pill = list.find((t) => /pill\.html/.test(t.url));
  const q = await attach(pill);
  const base = new URL(pill.url).origin;
  await q.send("Page.navigate", { url: `${base}/panel.html` });
  await sleep(2500);
  console.log("panel:", JSON.stringify(await q.ev(probe)));
  p.close(); q.close();
} finally {
  spawnSync("taskkill", ["/PID", String(app.pid), "/T", "/F"], { stdio: "ignore" });
  await sleep(1500);
  try { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch {}
}
process.exit(0);
