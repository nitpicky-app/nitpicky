// Headless Chrome on the built page (dist/) with the mocked backend (mock-backend.js): for the page tests and the screenshots.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const dist = path.join(here, "..", "dist");
const mock = fs.readFileSync(path.join(here, "mock-backend.js"), "utf8");
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".woff2": "font/woff2" };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function start() {
  if (!fs.existsSync(path.join(dist, "index.html"))) throw new Error("dist/ is missing: run `npm run build` in desktop/setup");
  const server = http.createServer((req, res) => {
    const file = path.join(dist, decodeURIComponent(new URL(req.url, "http://x").pathname).replace(/^\/$/, "/index.html"));
    if (!file.startsWith(dist) || !fs.existsSync(file)) { res.writeHead(404).end(); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }).end(fs.readFileSync(file));
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  const base = `http://127.0.0.1:${server.address().port}/`;
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-setup-page-"));
  const port = 9600 + Math.floor(Math.random() * 300);
  const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "about:blank"], { stdio: "ignore" });
  const { cdp, ws } = await connect(port, () => chrome.kill());
  let injected = null;
  /** Opens the page with a scenario; `dark` follows the system's dark mode as WebView2 does. Returns the helpers a test uses. */
  async function open(scenario = {}, { dark = false, width = 520, height = 420 } = {}) {
    if (injected) await cdp("Page.removeScriptToEvaluateOnNewDocument", { identifier: injected });
    injected = (await cdp("Page.addScriptToEvaluateOnNewDocument", { source: `window.__SCENARIO__=${JSON.stringify(scenario)};${mock}` })).identifier;
    await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
    await cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }, { name: "prefers-reduced-motion", value: "reduce" }] });
    await cdp("Page.navigate", { url: base });
    const page = pageHelpers(cdp);
    await page.until("document.querySelector('.window') !== null && document.fonts.status === 'loaded'", "the page to load");
    await sleep(60);
    return page;
  }
  async function stop() { try { ws.close(); } catch {} try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {} server.close(); await sleep(500); try { fs.rmSync(profile, { recursive: true, force: true }); } catch {} }
  return { open, stop };
}

/** A CDP connection to the first page of the browser listening on `port` (Chrome, or a WebView2 started with --remote-debugging-port). */
export async function connect(port, onFail = () => {}, tries = 75) {
  let target;
  for (let i = 0; i < tries && !target; i++) { try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page"); } catch {} if (!target) await sleep(200); }
  if (!target) { onFail(); throw new Error("no page to connect to"); }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener("message", (m) => { const d = JSON.parse(m.data); if (d.id && waiting.has(d.id)) { const [ok, bad] = waiting.get(d.id); waiting.delete(d.id); d.error ? bad(new Error(d.error.message)) : ok(d.result); } });
  const cdp = (method, params = {}) => new Promise((ok, bad) => { waiting.set(++id, [ok, bad]); ws.send(JSON.stringify({ id, method, params })); });
  await cdp("Page.enable");
  await cdp("Runtime.enable");
  return { cdp, ws, target };
}

/** What a test does with a page: evaluate, wait for something, click a control by its words, screenshot. */
export function pageHelpers(cdp) {
  const page = {

    eval: async (expr) => { const r = await cdp("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? "eval failed"); return r.result.value; },
    text: () => page.eval("document.body.innerText"),
    calls: () => page.eval("window.__calls"),
    /** Waits until `fn` (an expression) is truthy. */
    until: async (expr, what = expr, ms = 8000) => { const end = Date.now() + ms; while (Date.now() < end) { try { if (await page.eval(expr)) return; } catch {} await sleep(30); } throw new Error(`timed out waiting for ${what}\n--- page text:\n${await page.text().catch(() => "?")}`); },
    click: (label) => page.eval(`(() => { const el = [...document.querySelectorAll("button, a, label")].find((e) => e.innerText.trim().startsWith(${JSON.stringify(label)})); if (!el) throw new Error("no control: ${label}"); el.click(); return true; })()`),
    shot: async (file) => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, Buffer.from((await cdp("Page.captureScreenshot", { format: "png" })).data, "base64")); },
  };
  return page;
}
