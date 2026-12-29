// Full-page screenshots of the extension's pages in light and dark, to check spacing by eye (plain headless Chrome, chrome.* stubbed).
//   node extension/tests/spacing-shots.mjs <out folder>      (after: npm --prefix extension run build)
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const folder = fileURLToPath(new URL("../.output/chrome-mv3-test", import.meta.url)), out = path.resolve(process.argv[2] ?? "spacing-shots");
fs.mkdirSync(out, { recursive: true });
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2" };
// Chrome puts this in every extension page ahead of the page's own styles; over HTTP it doesn't, so a page that loses its font to it would pass here.
const CHROME_SHEET = `<style>body { font-family: "Segoe UI", Tahoma, sans-serif; font-size: 75%; }</style>`;
const server = http.createServer((req, res) => {
  const file = path.join(folder, decodeURIComponent(req.url.split("?")[0]));
  fs.readFile(file, (e, data) => {
    if (e) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(file)] || "application/octet-stream", "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" });
    res.end(file.endsWith(".html") ? data.toString().replace(/<head>/i, (head) => head + CHROME_SHEET) : data);
  });
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port, debug = 9300 + Math.floor(Math.random() * 600);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-spacing-shots-"));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${debug}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let ws, id = 0;
const waiting = new Map();
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
const value = async (expression) => (await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result?.result?.value;

// The setup, start and demo pages get a small stand-in for chrome.* (the popup's own test file supplies the popup's).
const STUB = `(() => {
  const store = {};
  const get = (d) => (Array.isArray(d) ? Object.fromEntries(d.filter((k) => k in store).map((k) => [k, store[k]])) : typeof d === "string" ? (d in store ? { [d]: store[d] } : {}) : { ...d, ...store });
  globalThis.chrome = {
    runtime: { sendMessage: async (m) => (m.type === "nitpicky-status" ? { where: "browser", running: false, models: [], desk: { present: false } } : { error: true }), onMessage: { addListener() {} }, getURL: (p) => "/" + p },
    storage: { local: { get: (d, done) => (done ? done(get(d)) : Promise.resolve(get(d))), set: async (v) => { Object.assign(store, v); } }, onChanged: { addListener() {} } },
    system: { memory: { getInfo: async () => ({ capacity: 16 * 2 ** 30, availableCapacity: 8 * 2 ** 30 }) } },
  };
  const dirs = new Map();
  const dir = (name) => { if (!dirs.has(name)) { const files = new Map(); dirs.set(name, { files, async *keys() { yield* files.keys(); }, async *entries() { for (const [n, size] of files) yield [n, { kind: "file", getFile: async () => ({ size }) }]; }, getFileHandle: async () => ({ createWritable: async () => ({ write: async () => {}, close: async () => {} }) }), getDirectoryHandle: async (s) => dir(name + "/" + s), removeEntry: async () => {} }); } return dirs.get(name); };
  Object.defineProperty(navigator, "storage", { value: { getDirectory: async () => dir("") } });
})();`;
const click = (sel) => `document.querySelector(${JSON.stringify(sel)}).click()`;
// [file name, url, viewport width, stub?, ready test, steps to run first]
const PAGES = [
  ["popup-home", "popup.html?test#shot=home", 400, false, "document.body.dataset.ready === '1'", []],
  ["popup-tools", "popup.html?test#shot=tools", 400, false, "document.body.dataset.ready === '1'", []],
  ["popup-dictation", "popup.html?test#shot=tools", 400, false, "document.body.dataset.ready === '1'", [click("#dictationOn")]],
  ["popup-settings", "popup.html?test#shot=settings", 400, false, "document.body.dataset.ready === '1'", []],
  ["setup-1-welcome", "setup.html#step-1", 1100, true, "!!document.querySelector('.uses')", []],
  ["setup-2-uses", "setup.html#step-2", 1100, true, "!!document.querySelector('.option')", [click('[data-use="dictation"] .check')]],
  ["setup-3-models", "setup.html#step-3", 1100, true, "!!document.querySelector('.model-row')", []],
  ["setup-4-try", "setup.html#step-4", 1100, true, "!!document.querySelector('.trial')", []],
  ["setup-5-done", "setup.html#done", 1100, true, "!!document.querySelector('.finish')", []],
  ["setup-settings-models", "setup.html#models", 1100, true, "!!document.querySelector('.models')", []],
  ["setup-settings-extras", "setup.html#preferences", 1100, true, "!!document.querySelector('.extras')", []],
  ["setup-settings-dictation", "setup.html#dictation", 1100, true, "!!document.querySelector('.dictation-step')", []],
  ["setup-help", "setup.html#help", 1100, true, "!!document.querySelector('.help')", []],
  ["start", "start.html", 700, true, "!!document.body.textContent.trim()", []],
  ["demo", "demo.html", 1100, true, "!!document.body.textContent.trim()", []],
];
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    try { target = (await (await fetch(`http://127.0.0.1:${debug}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  await send("Page.enable");
  const added = await send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });
  for (const theme of ["light", "dark"]) {
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
    for (const [name, url, width, stub, ready, steps] of PAGES) {
      await send("Page.removeScriptToEvaluateOnNewDocument", { identifier: added.result.identifier }).catch(() => {});
      let identifier;
      if (stub) identifier = (await send("Page.addScriptToEvaluateOnNewDocument", { source: STUB })).result.identifier;
      await send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1.5, mobile: false });
      await send("Page.navigate", { url: "about:blank" });
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/${url}` });
      for (let i = 0; i < 80 && !(await value(ready)); i++) await sleep(100);
      await sleep(500);
      for (const code of steps) { await value(code); await sleep(150); }
      await sleep(500);
      const content = name.startsWith("popup") ? await value("document.querySelector('.panels')?.scrollHeight") : null;  // the popup scrolls inside a fixed window: its content height
      const height = Math.ceil(await value("Math.max(document.documentElement.scrollHeight, document.body.scrollHeight)"));
      await send("Emulation.setDeviceMetricsOverride", { width, height: Math.min(height, 4000), deviceScaleFactor: 1.5, mobile: false });
      await sleep(250);
      const shot = await send("Page.captureScreenshot", { format: "png" });
      const file = path.join(out, `${name}-${theme}.png`);
      fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
      console.log(`${file} (${height}px tall${content ? `, popup content ${content}px` : ""})`);
      if (identifier) await send("Page.removeScriptToEvaluateOnNewDocument", { identifier }).catch(() => {});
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
