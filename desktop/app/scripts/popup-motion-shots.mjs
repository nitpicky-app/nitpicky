// Key frames and a short capture of the tray popup's motion, and the custom controls in light and dark, default and focused (headless Chrome, scripts/cdp.mjs).
//   node scripts/popup-motion-shots.mjs <out folder>      (after: npx vite build --config vite.test.config.ts)
// The animations run at a tenth of their speed (the DevTools Animation domain) so a screenshot loop can catch them; the video is those frames, so it plays slowed down.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { launch, sleep } from "./cdp.mjs";

const out = path.resolve(process.argv[2] ?? "popup-motion-shots");
fs.mkdirSync(out, { recursive: true });
const page = await launch({ width: 392, height: 500, scale: 2 });
const frames = [];
let record = true;
let n = 0;
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-motion-frames-"));
const slow = (rate) => page.send("Animation.setPlaybackRate", { playbackRate: rate });
// Grabs frames as fast as Chrome gives them for `ms` of real time; returns their files (the video gets all of them).
async function grab(ms) {
  const files = [], end = Date.now() + ms;
  while (Date.now() < end) {
    const file = path.join(tmp, `f${String(n++).padStart(5, "0")}.png`);
    await page.shot(file);
    files.push(file);
  }
  if (record) frames.push(...files);
  return files;
}
const pick = (files, count) => Array.from({ length: count }, (_, i) => files[Math.round((i * (files.length - 1)) / (count - 1))]);
// Evenly across the animation itself (the first 2 s of a slowed 0.2 s one), not the settled frames after it.
const keep = (files, name, count = 5) => pick(files.slice(0, Math.ceil(files.length * 0.75)), count).forEach((f, i) => fs.copyFileSync(f, path.join(out, `${name}-${i + 1}.png`)));
const hold = async (ms = 400) => { await slow(1); await sleep(ms); await grab(ms / 4); await slow(0.1); };
try {
  await page.send("Animation.enable");
  for (const theme of ["light", "dark"]) {
    record = theme === "light";
    await page.goto(`shot=home&theme=${theme}`);
    await slow(0.1);

    // 1. The window opening: hidden (invisible), then shown.
    await page.eval('window.__emit("popup-hidden")');
    await sleep(100);
    await page.eval('window.__emit("popup-shown")');
    let f = await grab(2600);
    keep(f, `open-${theme}`);
    await hold();
    // 2. Tabs: Home to Tools to Settings, the line gliding under the active one.
    await page.click("#tab-tools");
    f = await grab(2600);
    keep(f, `tab-switch-${theme}`);
    await hold();
    await page.click("#tab-settings");
    f = await grab(2600);
    await hold();
    // 3. A list page pushed in from the right and Back sliding it out.
    await page.click("#open-apps");
    f = await grab(2600);
    keep(f, `page-push-${theme}`);
    await hold();
    await page.click("#panel-settings button.back, #panel-settings .top button");
    f = await grab(2600);
    keep(f, `page-back-${theme}`);
    await hold();
    // 4. A disclosure opening: height and opacity together.
    await page.click("#tab-home");
    await hold(900);
    await page.click(".home button[aria-expanded]");
    f = await grab(2600);
    keep(f, `disclosure-${theme}`);
    await hold();
    // 5. A switch: the knob slides.
    await page.click("#tab-tools");
    await hold(900);
    await page.click("#wordLookup");
    f = await grab(1800);
    keep(f, `switch-${theme}`);
    await hold();
    await slow(1);
  }

  // The controls: default, hovered and focused (real Tab key presses, so :focus-visible shows), light and dark.
  for (const theme of ["light", "dark"]) {
    await page.goto(`shot=controls&theme=${theme}`);
    await page.eval("document.documentElement.style.background = 'var(--page)'");
    await sleep(300);
    await page.shot(path.join(out, `controls-default-${theme}.png`));
    await page.eval("document.querySelector('#c-slider').value = '1.3'; document.querySelector('#c-slider').dispatchEvent(new Event('input', { bubbles: true }))");
    await page.shot(path.join(out, `controls-slider-moved-${theme}.png`));
    await page.eval("document.querySelector('#c-slider').value = '1'; document.querySelector('#c-slider').dispatchEvent(new Event('input', { bubbles: true })); document.body.focus()");
    await page.hover("#c-slider");
    await sleep(250);
    await page.shot(path.join(out, `controls-hover-${theme}.png`));
    await page.eval("document.activeElement?.blur()");
    // Tab order: switch, switch on, checkbox, checkbox checked, (checkbox disabled skipped), radio group once, slider.
    for (const [name, tabs] of [["switch", 1], ["checkbox", 2], ["radio", 2], ["slider", 1]]) {
      for (let i = 0; i < tabs; i++) await page.key("Tab", "Tab", 9);
      await sleep(250);
      await page.shot(path.join(out, `controls-focus-${name}-${theme}.png`));
    }
    await page.eval("document.activeElement?.blur()");
    // In place: the Tools tab, down to the Extras (the reading-speed slider, the switches, the radios).
    await page.goto(`shot=tools&theme=${theme}&scroll=0`);
    await page.shot(path.join(out, `tools-radios-${theme}.png`));
    await page.eval("document.querySelector('#voiceSpeed').scrollIntoView({ block: 'center' })");
    await sleep(300);
    await page.shot(path.join(out, `tools-slider-${theme}.png`));
    await page.eval("document.querySelector('#voiceSpeed').focus()");
    await sleep(250);
    await page.shot(path.join(out, `tools-slider-focused-${theme}.png`));
  }
  const list = path.join(tmp, "list.txt");
  fs.writeFileSync(list, frames.map((f) => `file '${f.replaceAll("\\", "/")}'\nduration 0.045`).join("\n"));
  const r = spawnSync("ffmpeg", ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", list, "-vf", "scale=392:-2,format=yuv420p", "-r", "30", path.join(out, "popup-motion-slowed-10x.mp4")], { stdio: "inherit" });
  console.log(`${frames.length} frames, ffmpeg exit ${r.status}`);
} finally {
  await page.close();
  try { fs.rmSync(tmp, { recursive: true, force: true }); } catch {}
}
process.exit(0);
