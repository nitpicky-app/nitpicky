// Records demo.gif, the animation in the README, from the real extension (headless Chrome): a sentence typed, checked and fixed.
//   node docs/brand/make-demo.mjs      needs ffmpeg and the test build (`npm run build:test` in extension/)
// The checker is a stand-in with fixed answers, the ones Nitpicky Standard gives, so it needs no model.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch, sleep } from "../../desktop/app/scripts/cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url)), at = (p) => path.join(here, "../..", p);
const TEXT = "The demo went well everyone liked it.\nHowever we still need fix the login page.\nI look forward to hear your thoughts.";
// Each fix: the text before, the wrong part, what replaces it, the text after, the reason and the kind.
const FIXES = [["well", " everyone", ". Everyone", " lik", "These are two sentences, so they need a full stop between them.", "punctuation"],
  ["it.\n", "However", "However,", " we ", "A comma is missing here.", "punctuation"],
  ["ill ", "need", "need to", " fix", "A word looks missing here.", "grammar"],
  [" to ", "hear", "hearing", " you", "This is the right word in the wrong form.", "grammar"]];
// The pointer's three shapes, each with the point that does the clicking. SVG paths in a 24x24 box.
const SHAPES = {
  arrow: [5, 2.5, '<path d="M5 2.5v17l4.6-4.4 3 6.6 3-1.3-3-6.5h6.3z" fill="#1b1a17" stroke="#fff" stroke-width="1.6"/>'],
  hand: [9.5, 3, '<path d="M8 4.6a1.6 1.6 0 0 1 3.2 0V11a1.4 1.4 0 0 1 2.8 0v.6a1.4 1.4 0 0 1 2.8 0v.7a1.3 1.3 0 0 1 2.6 0V17c0 3-2.2 5-5.2 5h-1.4c-2 0-3.3-.9-4.4-2.6l-3-4.7c-.8-1.4.9-2.6 2-1.4L8 14z" fill="#1b1a17" stroke="#fff" stroke-width="1.4"/>'],
  text: [12, 12, '<path d="M8.5 4.5c2 0 3.5.6 3.5 2 0-1.4 1.5-2 3.5-2M12 6.5v11M8.5 19.5c2 0 3.5-.6 3.5-2 0 1.4 1.5 2 3.5 2" fill="none" stroke="#fff" stroke-width="3.6" stroke-linecap="round"/><path d="M8.5 4.5c2 0 3.5.6 3.5 2 0-1.4 1.5-2 3.5-2M12 6.5v11M8.5 19.5c2 0 3.5-.6 3.5-2 0 1.4 1.5 2 3.5 2" fill="none" stroke="#1b1a17" stroke-width="1.6" stroke-linecap="round"/>'],
};
const POINTER = `<div id="arrow" popover="manual">${Object.entries(SHAPES).map(([name, [x, y, path]]) =>
  `<svg data-shape="${name}" viewBox="0 0 24 24" style="left:${(-x * 26) / 24}px;top:${(-y * 26) / 24}px;transform-origin:${(x * 26) / 24}px ${(y * 26) / 24}px">${path}</svg>`).join("")}</div>`;
const W = 800, H = 420;
// The recording ignores an emulated screen, so the window itself has two pixels to a point and is made to fit.
const page = await launch({ dist: at("extension/.output/chrome-mv3-test"), flags: ["--force-device-scale-factor=2", "--window-size=1000,800"] });
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-demo-")), frames = [];
try {
  await page.send("Emulation.clearDeviceMetricsOverride");
  const { windowId } = (await page.send("Browser.getWindowForTarget")).result;
  for (let i = 0; ; i++) {
    const [w, h, fits] = await page.eval(`[outerWidth - innerWidth, outerHeight - innerHeight, innerWidth === ${W} && innerHeight === ${H}]`);
    if (fits) break;
    if (i === 20) throw new Error("the window never got the right size");
    await page.send("Browser.setWindowBounds", { windowId, bounds: { width: W + w, height: H + h } });
    await sleep(300);
  }
  await page.send("Page.navigate", { url: `http://127.0.0.1:${page.port}/demo.html` });
  for (let i = 0; i < 50 && !(await page.eval("!!document.getElementById('nitpicky-root')").catch(() => false)); i++) await sleep(100);
  await page.eval(`(() => {
    const fixes = ${JSON.stringify(FIXES)};
    NitpickyEngine.check = (text) => fixes.flatMap(([before, wrong, replacement, after, reason, type]) => {
      const at = text.indexOf(before + wrong + after), start = at + before.length;
      return at < 0 ? [] : [{ start, end: start + wrong.length, replacement, reason, type }];
    }).sort((a, b) => a.start - b.start);
    const box = document.getElementById("plain");
    for (const el of [...document.body.children]) if (el.id !== "nitpicky-root") el.style.display = "none";
    document.body.insertAdjacentHTML("afterbegin", ${JSON.stringify(`<div id="win"><header>${fs.readFileSync(at("website/icons/google-chrome.svg"), "utf8")}<span>New message</span></header></div>` + "")} + ${JSON.stringify(POINTER)});
    document.getElementById("win").append(box);
    box.value = ""; box.style.display = "block"; box.spellcheck = false;
    document.head.insertAdjacentHTML("beforeend", \`<style>
      html { background: #1b1a17; } body { max-width: none; margin: 0; padding: 0; background: none; overflow: hidden; }
      #win { position: absolute; inset: 28px 40px auto; height: 364px; border-radius: 12px; overflow: hidden; background: #fff; }
      #win header { display: flex; align-items: center; gap: 10px; height: 46px; padding: 0 18px; background: #f1ede4; color: #1b1a17; font: 600 15px "Segoe UI", sans-serif; } #win header svg { width: 18px; height: 18px; }
      #plain { height: 318px; padding: 24px 26px; border: 0; border-radius: 0; background: #fff; color: #1b1a17; font: 21px/1.6 "Segoe UI", sans-serif; resize: none; outline: none; }
      #arrow { position: fixed; inset: 0 auto auto 0; margin: 0; border: 0; padding: 0; width: 0; height: 0; overflow: visible; background: none; pointer-events: none; }
      #arrow svg { position: absolute; width: 26px; height: 26px; display: none; }
      </style>\`);
    const pointer = document.getElementById("arrow");
    document.body.append(pointer);
    pointer.showPopover();
    // Moved the way a hand does it: a slight curve, quick in the middle and slow at both ends, longer for a longer way.
    let at = [610, 315];
    window.point = (x, y) => {
      const ui = document.getElementById("nitpicky-root").shadowRoot, under = ui.elementFromPoint(x, y);
      const shape = under?.closest?.("button, a") ? "hand" : under === box ? "text" : "arrow";
      for (const svg of pointer.children) svg.style.display = svg.dataset.shape === shape ? "block" : "none";
      pointer.style.transform = "translate(" + x + "px," + y + "px)";
      at = [x, y];
    };
    window.glide = (x, y) => new Promise((done) => {
      const [x0, y0] = at, dx = x - x0, dy = y - y0, far = Math.hypot(dx, dy), bend = 0.12 * (dx < 0 ? -1 : 1);
      const cx = x0 + dx / 2 - dy * bend, cy = y0 + dy / 2 + dx * bend, ms = 260 + 130 * Math.log2(far / 40 + 1), start = performance.now();
      const step = (now) => {
        const t = Math.min(1, (now - start) / ms), s = t * t * t * (10 - 15 * t + 6 * t * t), r = 1 - s;
        window.point(r * r * x0 + 2 * r * s * cx + s * s * x, r * r * y0 + 2 * r * s * cy + s * s * y);
        t < 1 ? requestAnimationFrame(step) : done();
      };
      requestAnimationFrame(step);
    });
    window.press = (down) => { for (const svg of pointer.children) svg.style.transform = down ? "scale(.85)" : ""; };
    (function watch() { window.point(...at); requestAnimationFrame(watch); })(); // a card can appear under a pointer that stands still
  })()`);
  // Chrome's own recording: it sends a frame when the page changes. (Asking for screenshots nonstop makes the extension hide its underlines.)
  page.ws.addEventListener("message", (e) => {
    const m = JSON.parse(e.data);
    if (m.method !== "Page.screencastFrame") return;
    const file = path.join(dir, `${frames.length}.png`);
    fs.writeFileSync(file, Buffer.from(m.params.data, "base64"));
    frames.push([file, m.params.metadata.timestamp]);
    page.send("Page.screencastFrameAck", { sessionId: m.params.sessionId });
  });
  await sleep(500);  // or the first frame is still the bare demo page
  await page.send("Page.startScreencast", { format: "png", maxWidth: W * 2, maxHeight: H * 2 });
  const mouse = (type, x, y) => page.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  // Nobody clicks the exact middle, so each click lands a little off it.
  const click = async ([x, y], [dx, dy]) => {
    await page.eval(`glide(${x + dx}, ${y + dy})`);
    await mouse("mouseMoved", x + dx, y + dy); await sleep(230);
    await page.eval("press(true)"); await mouse("mousePressed", x + dx, y + dy); await sleep(90);
    await page.eval("press(false)"); await mouse("mouseReleased", x + dx, y + dy);
  };
  const middle = (find) => page.eval(`(() => { const r = (${find}).getBoundingClientRect(); return r.width ? [r.x + r.width / 2, r.y + r.height / 2] : null; })()`);
  const ui = `document.getElementById("nitpicky-root").shadowRoot`;
  await page.eval(`document.getElementById("plain").focus()`);
  await sleep(500);
  // The extension has just put its cards in the browser's top layer, above any z-index. Whatever enters it last is on top.
  await page.eval(`(() => { const p = document.getElementById("arrow"); p.hidePopover(); p.showPopover(); })()`);
  for (const chunk of TEXT.match(/[\s\S]{1,2}/g)) { await page.send("Input.insertText", { text: chunk }); await sleep(45); }
  await sleep(1700);
  // The first word is where the mirror the extension draws its underlines on has it. Accepting a fix opens the next one.
  await click(await middle(`[...${ui}.querySelectorAll(".mirror .fix")].find((e) => e.textContent === ${JSON.stringify(FIXES[0][1])})`), [3, 2]);
  for (const [i] of FIXES.entries()) {
    await sleep(i ? 500 : 900);  // long enough to see what the first card says, then no dawdling
    await click(await middle(`${ui}.querySelector('.fix-card [data-action="accept"]')`), [[-9, 3], [6, -2], [-3, 2], [11, 1]][i]);
  }
  await sleep(500);
  await page.eval("glide(585, 335)");
  await sleep(2600);
  await page.send("Page.stopScreencast");
  frames.push([null, Date.now() / 1000]);
} finally { await page.close(); }
const list = frames.slice(0, -1).map(([file, t], i) => `file '${file.replaceAll("\\", "/")}'\nduration ${(frames[i + 1][1] - t).toFixed(3)}`).join("\n") + `\nfile '${frames.at(-2)[0].replaceAll("\\", "/")}'\n`;
fs.writeFileSync(path.join(dir, "list.txt"), list);
execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", path.join(dir, "list.txt"), "-fps_mode", "vfr", "-filter_complex",
  "split[a][b];[a]palettegen=max_colors=160:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle", path.join(here, "demo.gif")]);
fs.rmSync(dir, { recursive: true });
console.log(`demo.gif: ${frames.length - 1} frames, ${Math.round(frames.at(-1)[1] - frames[0][1])} s`);
