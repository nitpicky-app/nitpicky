// Records a page frame by frame at 60 a second. The browser's clock only moves when a frame is asked for, so nothing is dropped, however slow the
// computer is. The pointer isn't in the recording: where it was in each frame is saved beside it, and the video draws it.
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

const FPS = 60, FRAME = 1000 / FPS;
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** @param find turns an address into a file path or { html }, @param width the page's width in CSS pixels (the recording is always 1920x1080) */
export async function open({ shell, find, url, width, out }) {
  const height = (width * 9) / 16;
  const server = http.createServer((req, res) => {
    const at = decodeURIComponent(req.url.split("?")[0]), file = find(at);
    if (file.html !== undefined) { res.writeHead(200, { "content-type": "text/html" }); res.end(file.html); return; }
    fs.readFile(file, (e, data) => (e ? (res.writeHead(404), res.end()) : (res.writeHead(200, { "content-type": TYPES[path.extname(file)] ?? "application/octet-stream" }), res.end(data))));
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-video-"));
  const chrome = spawn(shell, ["--remote-debugging-port=0", `--user-data-dir=${profile}`, "--enable-begin-frame-control", "--run-all-compositor-stages-before-draw",
    "--disable-threaded-animation", `--force-device-scale-factor=${1920 / width}`, "--disable-lcd-text", "--disable-threaded-scrolling", "--disable-checker-imaging", "--font-render-hinting=none", "about:blank"], { stdio: "ignore" });
  const waiting = new Map(), once = new Map();
  let id = 0, session, ws;
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    waiting.set(++id, (m) => (m.error ? reject(new Error(`${method}: ${m.error.message}`)) : resolve(m.result)));
    ws.send(JSON.stringify({ id, method, params, sessionId: session }));
  });
  const event = (name) => new Promise((r) => once.set(name, r));
  const close = async () => {
    try { ws?.close(); } catch {}
    chrome.kill();
    server.close();
    await sleep(800);
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 8, retryDelay: 300 });
  };
  try {
    let port;
    for (let i = 0; i < 60 && !port; i++) { await sleep(150); try { port = fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n")[0]; } catch {} }
    ws = new WebSocket((await (await fetch(`http://127.0.0.1:${port}/json/version`)).json()).webSocketDebuggerUrl);
    await new Promise((r) => ws.addEventListener("open", r, { once: true }));
    ws.addEventListener("message", (e) => {
      const m = JSON.parse(e.data);
      if (m.id) { waiting.get(m.id)?.(m); waiting.delete(m.id); return; }
      if (m.method === "Runtime.exceptionThrown") console.log("PAGE ERROR", m.params.exceptionDetails.exception?.description);
      if (m.method === "Inspector.targetCrashed") { console.log("the page crashed"); process.exit(1); }
      once.get(m.method)?.(m.params); once.delete(m.method);
    });
    const { targetId } = await send("Target.createTarget", { url: "about:blank", width, height, enableBeginFrameControl: true });
    session = (await send("Target.attachToTarget", { targetId, flatten: true })).sessionId;
    await send("Page.enable"); await send("Runtime.enable");
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1920 / width, mobile: false });
    await send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const loaded = event("Page.loadEventFired");
    await send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}${url}` });
    await loaded;
    await sleep(600);
    let ticks = (await send("Emulation.setVirtualTimePolicy", { policy: "pause" })).virtualTimeTicksBase;

    const ev = async (expression) => {
      const r = await send("Runtime.evaluate", { expression, returnByValue: true });
      if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? expression);
      return r.result.value;
    };
    let at = [width * 0.7, height * 0.8], pressed = false, film = null, last = null;
    const point = () => ({ x: at[0], y: at[1] });
    // Not awaited: the page answers input only when its clock moves.
    const mouse = (type, more = {}) => void send("Input.dispatchMouseEvent", { type, ...point(), button: pressed || type !== "mouseMoved" ? "left" : "none", buttons: pressed ? 1 : 0, clickCount: 0, ...more });
    const SHAPE = `((x, y) => { let e = document.elementFromPoint(x, y);
      while (e) { if (e.shadowRoot) { const u = e.shadowRoot.elementFromPoint(x, y); if (!u || u === e) break; e = u; }
        else if (e.tagName === "IFRAME") { const r = e.getBoundingClientRect(); x -= r.x; y -= r.y; e = e.contentDocument.elementFromPoint(x, y); } else break; }
      return e?.closest?.("button, a, [data-hand]") ? "hand" : e?.closest?.("textarea, [data-text]") ? "text" : "arrow"; })`;
    async function step(n = 1) {
      for (let i = 0; i < n; i++) {
        const spent = event("Emulation.virtualTimeBudgetExpired");
        await send("Emulation.setVirtualTimePolicy", { policy: "advance", budget: FRAME });
        await spent;
        ticks += FRAME;
        const { screenshotData } = await send("HeadlessExperimental.beginFrame", { frameTimeTicks: ticks, interval: FRAME, ...(film ? { screenshot: { format: "png" } } : {}) });
        if (!film) continue;
        if (screenshotData) last = Buffer.from(screenshotData, "base64");
        if (!last) continue;
        const shape = await ev(`${SHAPE}(${at[0]}, ${at[1]})`);
        film.pointer.push([+(at[0] / width).toFixed(5), +(at[1] / height).toFixed(5), { arrow: 0, hand: 1, text: 2 }[shape], pressed ? 1 : 0]);
        if (!film.ffmpeg.stdin.write(last)) await new Promise((r) => film.ffmpeg.stdin.once("drain", r));
      }
    }
    const seconds = (s) => step(Math.round(s * FPS));
    // The way a hand moves: a slight curve, quick in the middle and slow at both ends, longer for a longer way. `speed` above 1 is quicker.
    async function glide(x, y, speed = 1) {
      const [x0, y0] = at, dx = x - x0, dy = y - y0, far = Math.hypot(dx, dy);
      if (far < 1) return;
      const bend = 0.1 * (dx < 0 ? -1 : 1), cx = x0 + dx / 2 - dy * bend, cy = y0 + dy / 2 + dx * bend;
      const n = Math.max(8, Math.round((240 + 125 * Math.log2(far / 40 + 1)) / speed / FRAME));
      for (let i = 1; i <= n; i++) {
        const t = i / n, s = t * t * t * (10 - 15 * t + 6 * t * t), r = 1 - s;
        at = [r * r * x0 + 2 * r * s * cx + s * s * x, r * r * y0 + 2 * r * s * cy + s * s * y];
        mouse("mouseMoved");
        await step();
      }
    }
    async function press(count = 1) { pressed = true; mouse("mousePressed", { clickCount: count }); await step(5); }
    async function release(count = 1) { mouse("mouseReleased", { clickCount: count }); pressed = false; await step(1); }
    /** Goes to a point, waits a moment as people do, and clicks. */
    async function click([x, y], { speed = 1, rest = 0.16 } = {}) { await glide(x, y, speed); await seconds(rest); await press(); await release(); }
    async function doubleClick([x, y]) { await glide(x, y); await seconds(0.2); await press(); await release(); await step(4); await press(2); await release(2); }
    const place = (x, y) => { at = [x, y]; mouse("mouseMoved"); };
    /** Types at an uneven pace, as fast as a quick typist shown at double speed. */
    async function type(text, perKey = 2) {
      let i = 0;
      for (const c of text) {
        void send("Input.insertText", { text: c });
        await step(perKey + ([0, 1, 0, -1, 0, 2, -1][i++ % 7] && c === " " ? 1 : 0));
      }
    }
    const waitFor = async (what, limit = 10) => { for (let i = 0; i < limit * FPS; i++) { const v = await ev(what); if (v) return v; await step(); } throw new Error(`never came: ${what}`); };
    return {
      ev, step, seconds, glide, click, doubleClick, press, release, place, type, waitFor, close,
      async start(name) {
        await step(2);
        const ffmpeg = spawn("ffmpeg", ["-v", "error", "-y", "-f", "image2pipe", "-framerate", String(FPS), "-c:v", "png", "-i", "-", "-vf", "scale=1920:1080:out_color_matrix=bt709:out_range=tv,format=yuv420p",
          "-c:v", "libx264", "-preset", "fast", "-crf", "8", "-g", "30", "-threads", "4", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", path.join(out, `${name}.mp4`)], { stdio: ["pipe", "inherit", "inherit"] });
        film = { name, ffmpeg, pointer: [], marks: {}, done: new Promise((r) => ffmpeg.on("close", r)) };
      },
      /** Remembers this frame under a name, for the video's cuts. */
      mark(name) { film.marks[name] = film.pointer.length; },
      async stop() {
        const { name, ffmpeg, pointer, marks, done } = film;
        ffmpeg.stdin.end();
        await done;
        fs.writeFileSync(path.join(out, `${name}.json`), JSON.stringify({ frames: pointer.length, marks, pointer }));
        console.log(`${name}: ${pointer.length} frames, ${(pointer.length / FPS).toFixed(1)} s`, JSON.stringify(marks));
        film = last = null;
      },
    };
  } catch (e) { await close(); throw e; }
}
