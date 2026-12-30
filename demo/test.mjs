// Drives a demo's page, the grammar one or the rewriter's, in headless Chrome, with the real models (it downloads them, so keep the profile):
//   python scripts/push_space.py grammar <folder>   then   node demo/test.mjs <that folder, or a Space's address> <folder for screenshots and the browser's profile>
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { connect, pageHelpers } from "../desktop/setup/tests/harness.mjs";

const [from, shots] = process.argv.slice(2);
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
let url = from;
if (!/^https?:/.test(from)) {  // the headers are the ones in the Space's README
  const server = http.createServer((q, a) => {
    const file = path.join(from, new URL(q.url, "http://x").pathname.replace(/\/$/, "/index.html"));
    a.writeHead(fs.existsSync(file) ? 200 : 404, { "Content-Type": TYPES[path.extname(file)] ?? "application/octet-stream", "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp", "Cross-Origin-Resource-Policy": "cross-origin" });
    if (fs.existsSync(file)) fs.createReadStream(file).pipe(a); else a.end();
  });
  await new Promise((done) => server.listen(4870, "127.0.0.1", done));  // the same port every time: the browser keeps the models per address
  url = "http://127.0.0.1:4870/";
}
const profile = path.resolve(shots, "profile");
fs.mkdirSync(profile, { recursive: true });
const port = 9900 + Math.floor(Math.random() * 90);
const chrome = spawn(process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, "--hide-scrollbars", "about:blank"], { stdio: "ignore" });
const rewriter = (await (await fetch(url)).text()).includes("<title>Nitpicky rewriter");
let failed = 0;
const check = async (name, run) => { try { await run(); console.log("PASS", name); } catch (e) { failed++; console.log("FAIL", name, String(e.message).slice(0, 600)); } };
try {
  const { cdp } = await connect(port), page = pageHelpers(cdp);
  const errors = [];
  const size = (width, height, dark = false) => Promise.all([cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 }), cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }] })]);
  const shot = (name) => page.shot(path.join(shots, `${name}.png`));
  const type = (text) => page.eval(`(() => { const a = document.querySelector("textarea"); a.value = ${JSON.stringify(text)}; a.dispatchEvent(new Event("input")); })()`);
  const done = (model) => page.until(`document.querySelector("output").textContent.startsWith(${JSON.stringify(model + ":")})`, `${model}'s answer`, 120000);
  const open = async () => { await page.until(`ready || !get.hidden && !fetchIt.hidden`, "the page", 30000); if (await page.eval("!ready && !fetchIt.hidden")) { await page.eval("fetchIt.click()"); await page.until("ready || say.classList.contains('bad')", "the model", 900000); } };
  const press = (label) => page.eval(`[...document.querySelectorAll("li button")].find((b) => b.textContent === ${JSON.stringify(label)}).click()`);
  const value = () => page.eval(`document.querySelector("textarea").value`);
  const count = () => page.eval(`document.querySelectorAll("li").length`);
  await cdp("Page.addScriptToEvaluateOnNewDocument", { source: "window.__errors = []; addEventListener('error', (e) => __errors.push(e.message)); addEventListener('unhandledrejection', (e) => __errors.push(String(e.reason)));" });
  await size(1200, 900);
  await cdp("Page.navigate", { url });
  if (!rewriter) {
    await check("Light is asked for, downloaded and checks the example", async () => { await page.until("ready || !fetchIt.hidden", "the page", 60000); await shot("0-first"); await open(); await done("Light"); assert.ok(await count() >= 5); await shot("1-light"); });
    await check("the browser gives it threads", async () => assert.equal(await page.eval("crossOriginIsolated"), true));
    await check("every underline sits on its card's words", async () => assert.deepEqual(await page.eval(`[...document.querySelectorAll("mark")].map((m) => m.textContent)`), await page.eval(`[...document.querySelectorAll("li del")].map((d) => d.textContent)`)));
    await check("the underlines line up with the text", async () => assert.ok(await page.eval(`(() => { const a = document.querySelector("textarea"), m = document.querySelector(".marks"); return Math.abs(a.scrollHeight - m.scrollHeight) < 2 && a.clientWidth === m.clientWidth; })()`)));
    await check("choosing another model checks again with it", async () => { for (const m of ["Standard", "Thorough"]) { const began = Date.now(); await page.eval(`document.querySelector("[value=${m.toLowerCase()}]").click()`); await open(); await done(m); await shot(`1-${m}`); console.log("    ", m, Date.now() - began, "ms", await count(), "suggestions"); } });
    await check("every example fills the box and is checked: mistakes in all but the one without", async () => {
      for (const m of ["Light", "Standard", "Thorough"]) {
        if (!(await page.eval(`document.querySelector("[value=${m.toLowerCase()}]").checked`))) { await page.eval(`document.querySelector("[value=${m.toLowerCase()}]").click()`); await open(); await done(m); }
        for (const title of await page.eval("Object.keys(EXAMPLES).reverse()")) {  // the first one last: the checks below go on with it
          await page.click(title); assert.equal(await value(), await page.eval(`EXAMPLES[${JSON.stringify(title)}]`)); await done(m);
          const n = await count(); console.log("    ", m, title, n, JSON.stringify(await page.eval(`[...document.querySelectorAll("li p:first-child")].map((p) => [...p.childNodes].map((c) => c.textContent.trim()).filter(Boolean).join(">")).join(" | ")`)));
          if (title === "No mistakes") assert.equal(n, 0, `${m}: ${n} in the text without mistakes`); else assert.ok(n >= 4, `${m}, ${title}: ${n}`);
        }
      }
    });
    await check("Accept changes the text", async () => { const n = await count(); await press("Accept"); await done("Thorough"); assert.match(await value(), /^Me and Priya have been/); assert.equal(await count(), n - 1); });
    await check("Dismiss leaves the text and the suggestion stays away", async () => { const before = await value(), n = await count(); await press("Dismiss"); assert.equal(await count(), n - 1); await page.eval("check()"); await done("Thorough"); assert.equal(await value(), before); assert.equal(await count(), n - 1); });
    await check("Accept all", async () => { await page.click("Accept all"); await done("Thorough"); assert.equal(await count(), 0); assert.match(await page.text(), /Nothing to fix here/); await shot("2-accepted"); });
    await check("words after an emoji are the right ones", async () => { await type("The party 🎉🎉 was fun. She go to school every day."); await done("Thorough"); await press("Accept"); await done("Thorough"); assert.equal(await value(), "The party 🎉🎉 was fun. She goes to school every day."); });
    await check("text is shown as text, never as HTML", async () => { await type("She go to <img src=x onerror=__errors.push(1)> school."); await done("Thorough"); assert.equal(await page.eval(`document.querySelectorAll("img").length`), 0); });
    await check("Clear", async () => { await page.click("Clear"); assert.equal(await value(), ""); assert.match(await page.text(), /Your suggestions will be here/); });
    await check("on a phone and in the dark nothing runs past the screen", async () => { await size(375, 800, true); await cdp("Page.navigate", { url }); await page.until("document.querySelectorAll('li').length > 3", "suggestions", 120000); assert.ok(await page.eval("document.documentElement.scrollWidth <= innerWidth")); await shot("3-phone-dark"); await size(1200, 900, true); await shot("4-dark"); });
    await check("nothing typed leaves the browser", async () => assert.deepEqual(await page.eval(`performance.getEntriesByType("resource").map((e) => e.name).filter((n) => !n.startsWith(location.origin) && !n.startsWith("blob:"))`), []));
  } else {
    const ended = () => page.until(`go.textContent === "Rewrite" && (!result.hidden || say.classList.contains("bad"))`, "the rewrite", 240000);
    await check("the model is asked for, downloaded and started", async () => {
      await page.until("ready || !fetchIt.hidden", "the page", 60000); await shot("r0-first");
      if (await page.eval("!fetchIt.hidden")) await page.eval("fetchIt.click()");
      await page.until("ready || say.classList.contains('bad')", "the model", 900000); assert.ok(await page.eval("ready"), await page.text());
    });
    await check("Rewrite: progress, then the rewrite with its changes marked", async () => {
      const began = Date.now();
      await page.click("Rewrite");
      await page.until("bar.value > 0 && bar.hasAttribute('value')", "progress", 120000); await shot("r1-working");
      await ended(); await shot("r2-done"); console.log("    ", Date.now() - began, "ms:", await page.eval("result.textContent"));
      const [own, text, marked] = await page.eval(`[area.value, text, document.querySelectorAll(".result mark, .result del").length]`);
      assert.ok(text && text !== own && marked > 0, text);
      assert.equal(await page.eval(`[...result.childNodes].filter((n) => n.nodeName !== "DEL").map((n) => n.textContent).join("")`), text);
    });
    await check("Use as my text", async () => { await page.click("Use as my text"); assert.equal(await value(), await page.eval("text")); });
    await check("Stop ends it, and the next rewrite isn't held up", async () => {
      await type("My dog has this habit of bringing me a shoe every time that I come home from work, which is kind of weird. ".repeat(5));
      await page.click("Rewrite"); await page.until("bar.value > 0 && bar.hasAttribute('value')", "progress", 120000);
      await page.click("Stop"); assert.match(await page.text(), /Stopped\./);
      await type("I am writing to let you know that the meeting has been moved to 3 pm on Friday."); await page.click("Rewrite"); await ended();
      assert.match(await page.eval("text"), /3 ?pm/); assert.match(await page.eval("text"), /Friday/);
    });
    await check("text is shown as text, never as HTML", async () => { await page.eval(`show({ text: "<img src=x>", parts: [{ text: "<img src=x>", changed: true }], problems: ["It adds a number."] })`); assert.equal(await page.eval(`document.querySelectorAll("img").length`), 0); assert.match(await page.text(), /didn't pass every check: It adds a number/); });
    await check("Clear", async () => { await page.click("Clear"); assert.equal(await value(), ""); assert.ok(await page.eval("go.disabled")); });
    await check("on a phone and in the dark nothing runs past the screen", async () => { await size(375, 800, true); await cdp("Page.navigate", { url }); await page.until("document.querySelectorAll('.examples button').length === 3", "the page"); assert.ok(await page.eval("document.documentElement.scrollWidth <= innerWidth")); await shot("r3-phone-dark"); });
  }
  await check("no errors on the page", async () => assert.deepEqual(await page.eval("window.__errors"), []));
} finally {
  try { execFileSync("taskkill", ["/PID", String(chrome.pid), "/T", "/F"], { stdio: "ignore" }); } catch {}
}
console.log(failed ? `${failed} FAILED` : "DEMO PASSED");
process.exit(failed ? 1 : 0);
