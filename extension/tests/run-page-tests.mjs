// Runs the extension's page tests in headless Chrome against the test build (npm run build:test; the release build has no tests in it).
//   node extension/tests/run-page-tests.mjs [--reduced-motion] [--folder <built folder>] [--timeout <s per page, 120>] demo.html?test ...
// Serves the folder over 127.0.0.1 with cross-origin isolation (the WASM engine needs it), opens each page, waits for its
// <pre id="results">, prints every line, and exits 1 if any page fails, crashes or times out.
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { deleteStaleProfiles, PROFILE_PREFIX } from "./profile-cleanup.mjs";

const CHROME = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const args = process.argv.slice(2);
const reduced = args.includes("--reduced-motion");
const folderAt = args.indexOf("--folder"), widthAt = args.indexOf("--width"), timeoutAt = args.indexOf("--timeout");
const width = widthAt >= 0 ? Number(args[widthAt + 1]) : 1280;  // a typical laptop window; --width 390 for a phone
const timeout = timeoutAt >= 0 ? Number(args[timeoutAt + 1]) : 120;  // seconds per page
if (!(width > 0 && timeout > 0)) { console.error("--width and --timeout each need a number above 0"); process.exit(2); }
const folder = path.resolve(folderAt >= 0 ? args[folderAt + 1] : path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".output", "chrome-mv3-test"));
const valued = [folderAt, widthAt, timeoutAt].filter((i) => i >= 0).map((i) => i + 1);
const pages = args.filter((a, i) => !a.startsWith("--") && !valued.includes(i));
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json",
  ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2", ".txt": "text/plain" };

// Chrome puts this in every extension page ahead of the page's own styles; over HTTP it doesn't, so a page that loses its font to it would pass here.
const CHROME_SHEET = `<style>body { font-family: "Segoe UI", Tahoma, sans-serif; font-size: 75%; }</style>`;
const asExtension = folderAt < 0 || fs.existsSync(path.join(folder, "manifest.json"));
const server = http.createServer((req, res) => {
  const file = path.join(folder, decodeURIComponent(req.url.split("?")[0]));
  if (!file.startsWith(path.resolve(folder))) { res.writeHead(403); res.end(); return; }
  fs.readFile(file, (error, data) => {
    if (error) { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": TYPES[path.extname(file)] || "application/octet-stream",
      "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp" });
    res.end(asExtension && file.endsWith(".html") ? data.toString().replace(/<head>/i, (head) => head + CHROME_SHEET) : data);
  });
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = server.address().port;
deleteStaleProfiles();  // folders from earlier runs that were killed
const profile = fs.mkdtempSync(path.join(os.tmpdir(), PROFILE_PREFIX));
const chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let failed = 0;
let cleaned = false;
const cleanup = () => {  // also runs on SIGINT/SIGTERM, so a killed run leaves no profile behind
  if (cleaned) return; cleaned = true;
  try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {}
  try { server.close(); } catch {}
  try { fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }); } catch {}  // Chrome may still hold files for a moment
};
for (const sig of ["SIGINT", "SIGTERM", "SIGBREAK"]) process.on(sig, () => { cleanup(); process.exit(130); });
process.on("exit", cleanup);
try {
  let target;
  for (let i = 0; i < 75 && !target; i++) {
    // Chrome picks a free port and writes it in the profile: a random one of ours could be another run's, and its page would be read as this one's.
    try { target = (await (await fetch(`http://127.0.0.1:${fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]}/json/list`)).json()).find((t) => t.type === "page"); } catch {}
    if (!target) await sleep(200);
  }
  if (!target) throw new Error("Chrome did not start");
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener("open", r, { once: true }));
  let id = 0;
  const waiting = new Map();
  ws.addEventListener("message", (e) => { const m = JSON.parse(e.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } });
  let closed = false;  // a dropped connection fails the run instead of leaving every later request waiting forever
  ws.addEventListener("close", () => { closed = true; for (const r of waiting.values()) r({}); waiting.clear(); });
  const send = (method, params = {}) => new Promise((r, reject) => {
    if (closed) { reject(new Error("Chrome closed the debugging connection")); return; }
    const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params }));
  });
  await send("Emulation.setDeviceMetricsOverride", { width, height: width < 600 ? 844 : 800, deviceScaleFactor: 1, mobile: width < 600 });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });  // a headless page never has focus; the checker waits for a focused field
  if (reduced) await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  for (const page of pages) {
    await send("Page.navigate", { url: `http://127.0.0.1:${port}/${page}` });
    let text = "";
    for (let i = 0; i < timeout * 2 && !text; i++) {  // up to `timeout` s per page
      await sleep(500);
      const r = await send("Runtime.evaluate", { expression: "document.getElementById('results')?.textContent || ''", returnByValue: true });
      text = r.result?.result?.value || "";
    }
    const ok = text && !/FAILED|CRASHED/.test(text);
    if (!ok) failed++;
    console.log(`== ${page}${reduced ? " (reduced motion)" : ""}: ${text ? (ok ? "PASSED" : "FAILED") : "TIMED OUT"}`);
    for (const line of (text || "").split("\n")) if (line.trim()) console.log(`   ${line}`);
  }
  ws.close();
} catch (error) {
  failed++;
  console.log(`FAIL runner: ${error.message}`);
} finally {
  cleanup();
}
process.exit(failed ? 1 : 0);
