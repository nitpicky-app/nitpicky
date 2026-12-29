// Headless Chrome for the popup's own scripts (popup-shots.mjs, popup-motion-shots.mjs, tests/controls.test.mjs): serves dist-test/ and drives a page
// over the DevTools protocol, with real mouse and keyboard input (a page script's synthetic events do not move a range input or toggle a checkbox).
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml" };
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function launch({ width = 392, height = 500, scale = 2, reduced = false, flags = [], dist = fileURLToPath(new URL("../dist-test", import.meta.url)) } = {}) {
  const server = http.createServer((req, res) => {
    const file = path.join(dist, decodeURIComponent(req.url.split("?")[0]));
    fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const port = server.address().port;
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-popup-cdp-"));
  const chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", ...flags, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    // The port Chrome picked, from its profile: a random one of ours could be another run's (see extension/tests/run-page-tests.mjs).
    try { target = (await (await fetch(`http://127.0.0.1:${fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  if (reduced) await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  const api = {
    send, port, ws,
    async eval(expression) {
      const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? "evaluation failed");
      return r.result?.result?.value;
    },
    async goto(query) {
      await send("Page.navigate", { url: `http://127.0.0.1:${port}/popup-test.html?${query}` });
      for (let i = 0; i < 150; i++) { await sleep(100); if (await api.eval("document.body?.dataset.ready === '1'").catch(() => false)) return; }
      throw new Error(`the page never got ready: ${query}`);
    },
    async shot(file, clip) {
      const r = await send("Page.captureScreenshot", { format: "png", ...(clip ? { clip: { ...clip, scale: 1 } } : {}) });
      fs.writeFileSync(file, Buffer.from(r.result.data, "base64"));
    },
    async rect(sel) {
      await api.eval(`document.querySelector(${JSON.stringify(sel)}).scrollIntoView({ block: "center" })`);
      return api.eval(`(() => { const r = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; })()`);
    },
    async click(sel, at = 0.5) {
      const r = await api.rect(sel), x = r.x + r.w * at, y = r.y + r.h / 2;
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
      await send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      await sleep(60);
    },
    async hover(sel) { const r = await api.rect(sel); await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.x + r.w / 2, y: r.y + r.h / 2 }); },
    async key(key, code = key, vk = 0) {
      await send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: vk, text: key.length === 1 ? key : undefined });
      await send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
      await sleep(60);
    },
    async focus(sel) { await api.eval(`document.querySelector(${JSON.stringify(sel)}).focus()`); },
    close() {
      try { ws.close(); } catch {}
      spawn("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" });
      server.close();
      return sleep(1500).then(() => { try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 }); } catch {} });
    },
  };
  return api;
}
