// Renders public/icons/logo.svg (logo-16.svg, drawn for 16 px, at 16) to the PNG sizes Chrome uses (16, 32, 48, 128) and the desktop
// app's (32, 128, 256, 512; icon.ico is made from these by tools/make-ico.py), and docs/brand/org-avatar.svg at 1024, with
// transparent corners, in headless Chrome.
//   node extension/tools/render-icons.mjs
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const icons = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "public", "icons");
const root = path.join(icons, "..", "..", "..");
const read = (f) => fs.readFileSync(f, "utf8");
const desk = path.join(root, "desktop", "app", "src-tauri", "icons");
const logo = read(path.join(icons, "logo.svg")), small = read(path.join(icons, "logo-16.svg"));
const jobs = [
  ...[16, 32, 48, 128].map((size) => [size === 16 ? small : logo, size, path.join(icons, `icon-${size}.png`)]),
  [logo, 32, path.join(desk, "32x32.png")], [logo, 128, path.join(desk, "128x128.png")], [logo, 256, path.join(desk, "128x128@2x.png")], [logo, 512, path.join(desk, "icon.png")],
  [read(path.join(root, "docs", "brand", "org-avatar.svg")), 1024, path.join(root, "docs", "brand", "org-avatar.png")],
];
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-icons-"));
const port = 9500 + Math.floor(Math.random() * 300);
const chrome = spawn("C:/Program Files/Google/Chrome/Application/chrome.exe", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) { try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page"); } catch {} if (!target) await sleep(200); }
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  await send("Emulation.setDefaultBackgroundColorOverride", { color: { r: 0, g: 0, b: 0, a: 0 } });
  await send("Emulation.setDeviceMetricsOverride", { width: 1024, height: 1024, deviceScaleFactor: 1, mobile: false });  // the avatar is wider than the default window
  for (const [svg, size, file] of jobs) {
    const html = `<html><body style="margin:0;background:transparent"><img src="data:image/svg+xml;base64,${Buffer.from(svg).toString("base64")}" width="${size}" height="${size}" style="display:block"></body></html>`;
    await send("Page.navigate", { url: `data:text/html;base64,${Buffer.from(html).toString("base64")}` });
    await sleep(400);
    const shot = await send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width: size, height: size, scale: 1 } });
    fs.writeFileSync(file, Buffer.from(shot.result.data, "base64"));
    console.log(path.relative(root, file));
  }
  ws.close();
} finally {
  try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {}
  try { fs.rmSync(profile, { recursive: true, force: true }); } catch {}  // Chrome may still hold it for a moment
}
