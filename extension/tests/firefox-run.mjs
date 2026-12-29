// The built Firefox add-on in a real, headless Firefox (WebDriver BiDi, no dependency): install, add the Light model, accept a fix in a textarea and in rich text,
// the popup, no dictation offered (it can't record there), and all of it again after a restart. Nothing outside this computer is reached.
//   npm run build:firefox && node tests/firefox-run.mjs <path to firefox.exe> <Light model folder>
// The desktop app must be closed, so the answers are the in-browser model's. The add-on is temporary; prefs keep its storage and address over the restart.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const [exe, model] = process.argv.slice(2);
assert.ok(exe && model, "usage: node tests/firefox-run.mjs <firefox.exe> <Light model folder>");
const built = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".output", "firefox-mv2");
const UUID = "11111111-2222-4333-8444-555555555555", BASE = `moz-extension://${UUID}/`, SAID = "He go to school every day and she dont like it.";
const names = fs.readdirSync(model).filter((n) => !n.endsWith(".md")), sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const server = http.createServer((q, r) => {
  const name = decodeURIComponent(q.url.slice(1));
  r.setHeader("Access-Control-Allow-Origin", "*");
  if (names.includes(name)) return fs.createReadStream(path.join(model, name)).pipe(r);
  r.setHeader("Content-Type", "text/html");
  r.end('<!doctype html><textarea id="ta" rows="4" cols="60"></textarea><div id="ce" contenteditable="true" style="border:1px solid;width:600px;height:80px"></div>');
}).listen(0, "127.0.0.1");
const free = () => new Promise((ok) => { const s = http.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => ok(port)); }); });
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-firefox-"));
fs.writeFileSync(path.join(profile, "user.js"), Object.entries({
  "extensions.webextensions.uuids": JSON.stringify({ "nitpicky@nitpicky-app": UUID }), "extensions.webextensions.keepStorageOnUninstall": true, "extensions.webextensions.keepUuidOnUninstall": true,
  "network.proxy.type": 1, "network.proxy.http": "127.0.0.1", "network.proxy.http_port": 1, "network.proxy.ssl": "127.0.0.1", "network.proxy.ssl_port": 1, "network.proxy.no_proxies_on": "127.0.0.1, localhost",
}).map(([k, v]) => `user_pref(${JSON.stringify(k)}, ${JSON.stringify(v)});`).join("\n"));

let firefox, send;
async function start() {
  const port = await free();
  firefox = spawn(exe, ["--headless", "-no-remote", "-profile", profile, "--remote-debugging-port", String(port), "--remote-allow-system-access"], { stdio: "ignore", env: { ...process.env, MOZ_REMOTE_ALLOW_SYSTEM_ACCESS: "1" } });
  let ws, id = 0;
  for (let i = 0; !ws; i++) {
    const s = new WebSocket(`ws://127.0.0.1:${port}/session`);
    await new Promise((ok, no) => { s.onopen = ok; s.onerror = no; }).then(() => { ws = s; }, async () => { assert.ok(i < 100, "Firefox did not answer"); await sleep(300); });
  }
  const waiting = new Map();
  ws.onmessage = ({ data }) => { const m = JSON.parse(data), w = waiting.get(m.id); if (w) m.type === "error" ? w[1](new Error(m.message)) : w[0](m.result); };
  send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++id, [ok, no]); ws.send(JSON.stringify({ id, method, params })); });
  await send("session.new", { capabilities: {} });
  await send("webExtension.install", { extensionData: { type: "path", path: built } });
}
const quit = async () => { const gone = new Promise((r) => firefox.once("exit", r)); send("browser.close").catch(() => {}); await Promise.race([gone, sleep(10000)]); firefox.kill(); };
const ev = async (context, expression) => {
  const r = await send("script.evaluate", { expression: `(async()=>JSON.stringify(await (${expression})))()`, target: { context }, awaitPromise: true, userActivation: true });
  assert.notEqual(r.type, "exception", r.exceptionDetails?.text);
  return r.result.value === undefined ? undefined : JSON.parse(r.result.value);
};
const open = async (url) => { const { context } = await send("browsingContext.create", { type: "tab" }); await send("browsingContext.navigate", { context, url, wait: "complete" }); return context; };
const chrome = async (expression) => ev((await send("browsingContext.getTree", { "moz:scope": "chrome" })).contexts[0].context, expression);
const chord = (context, ...keys) => send("input.performActions", { context, actions: [{ type: "key", id: "k", actions: [...keys.map((value) => ({ type: "keyDown", value })), ...keys.reverse().map((value) => ({ type: "keyUp", value }))] }] });
// A real click: Firefox answers some requests only from one.
const click = async (context, selector) => {
  const [x, y] = await ev(context, `(()=>{const e=document.querySelector(${JSON.stringify(selector)}); e.scrollIntoView({block:"center"}); const r=e.getBoundingClientRect(); return [Math.round(r.x+r.width/2), Math.round(r.y+r.height/2)]})()`);
  await send("input.performActions", { context, actions: [{ type: "pointer", id: "m", actions: [{ type: "pointerMove", x, y }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }] }] });
};
const until = async (what, check) => { for (let i = 0; i < 120; i++) { if (await check()) return; await sleep(500); } assert.fail(`timed out: ${what}`); };
const frame = `(await browser.runtime.getBackgroundPage()).document.querySelector("iframe").contentWindow`;

async function fixes(label, extension) {
  const status = await ev(extension, `chrome.runtime.sendMessage({type:"nitpicky-status"})`);
  assert.equal(status.desk.present, false, "close the Nitpicky desktop app");
  const page = await open(`http://127.0.0.1:${server.address().port}/`);
  for (const [box, read] of [["ta", "ta.value"], ["ce", "ce.textContent"]]) {
    await ev(page, `(${box}.focus(), 1)`);
    const before = Date.now();
    for (const letter of SAID) await chord(page, letter);
    // Alt+J opens the first suggestion once there is one; Alt+Enter accepts it.
    await until(`a fix in the ${box}`, async () => { await chord(page, "\uE00A", "j"); await sleep(300); await chord(page, "\uE00A", "\uE007"); return (await ev(page, read)) !== SAID; });
    const fixed = await ev(page, read);
    assert.match(fixed, /He goes|doesn't/);
    await chord(page, "\uE009", "z");
    await until(`undo in the ${box}`, async () => (await ev(page, read)) === SAID);
    console.log(`PASS ${label}: ${box} fix accepted and undone (${((Date.now() - before) / 1000).toFixed(1)} s with typing)`);
  }
}

try {
  await start();
  const warnings = await chrome(`(()=>{const e=ChromeUtils.importESModule("resource://gre/modules/ExtensionParent.sys.mjs").ExtensionParent.GlobalManager.getExtension("nitpicky@nitpicky-app"); return [...e.warnings, ...e.errors]})()`);
  assert.deepEqual(warnings, []);
  console.log("PASS installed with no manifest warnings");
  let setup = await open(`${BASE}setup.html#models-light`);
  await until("the setup page", () => ev(setup, `!!document.querySelector("input[type=file]")`));
  // The folder picker can't be driven on an extension page, so the files are handed to its input.
  await ev(setup, `(async()=>{const d=new DataTransfer(); for (const n of ${JSON.stringify(names)}) d.items.add(new File([await (await fetch("http://127.0.0.1:${server.address().port}/"+n)).blob()], n)); const i=document.querySelector("input[type=file]"); i.files=d.files; i.dispatchEvent(new Event("change",{bubbles:true}))})()`);
  await until("the model to copy", () => ev(setup, `document.body.innerText.includes("Added. Nitpicky can use it now.")`));
  console.log("PASS Light model added");
  await fixes("first run", setup);
  const sentence = await ev(setup, `(async()=>{const w=${frame}, t=w.performance.now(); const r=await w.NitpickyGrammar.correct("My brother have two cat in his house.",{doc:[],caps:true}); return [r.content ?? r, Math.round(w.performance.now()-t)]})()`);
  assert.equal(sentence[0], "My brother has two cats in his house.");
  console.log(`PASS the model in this browser answered in ${sentence[1]} ms`);
  for (const hash of ["#step-1", "#step-2", "#models", "#dictation", "#help"]) {
    await ev(setup, `(location.hash = "${hash}", 1)`);
    await sleep(600);
    assert.doesNotMatch(await ev(setup, `document.body.innerText`), /dictat|microphone|the mic\b|what you say/i, hash);
  }
  console.log("PASS setup doesn't offer dictation");
  await chrome(`(()=>{const w=Services.wm.getMostRecentWindow("navigator:browser"), id="nitpicky_nitpicky-app-browser-action"; w.CustomizableUI.addWidgetToArea(id,"nav-bar"); const n=w.document.getElementById(id); (n.querySelector("toolbarbutton.webextension-browser-action")||n).click()})()`);
  await until("the popup", () => ev(setup, `browser.extension.getViews({type:"popup"})[0]?.document.body.innerText.includes("Light")`));
  console.log("PASS popup opens and shows the Light model");
  const popup = await open(`${BASE}popup.html`);
  await until("the popup's settings", () => ev(popup, `(document.querySelector("#tab-settings, [data-tab=settings], [aria-controls=settings]")?.click(), !!document.querySelector("#open-general"))`));
  assert.equal(await ev(popup, `!!document.querySelector("#open-dictation")`), false);
  await ev(popup, `(document.querySelector("#open-general").click(), 1)`);
  await until("the popup's General page", () => ev(popup, `!!document.querySelector("#settings-read")`));
  assert.equal(await ev(popup, `!!document.querySelector("#settings-dictation")`), false);
  console.log("PASS the popup doesn't offer dictation");
  // Share suggestions asks Firefox's own question; the pref answers it yes, because the question itself can't be clicked from here.
  assert.equal(await ev(popup, `NitpickyDataConsent.given()`), false);
  await chrome(`Services.prefs.setBoolPref("extensions.webextOptionalPermissionPrompts", false)`);
  await click(popup, "#shareFeedback");
  await until("Firefox's yes to sharing", () => ev(setup, `browser.runtime.getBackgroundPage().then((bg) => bg.NitpickyDataConsent.given())`));
  assert.equal((await ev(setup, `chrome.storage.local.get("shareFeedback")`)).shareFeedback, true);
  await click(popup, "#shareFeedback");
  console.log("PASS sharing asks Firefox first, and the background page sees the answer");
  await ev(setup, `chrome.storage.local.set({wordLookup:true})`);
  await quit();
  await start();
  setup = await open(`${BASE}setup.html#help`);
  assert.equal((await ev(setup, `chrome.storage.local.get("wordLookup")`)).wordLookup, true);
  console.log("PASS settings kept over a restart");
  const load = await ev(setup, `(async()=>{const bg=await browser.runtime.getBackgroundPage(); await bg.chrome.offscreen.hasDocument() || await bg.chrome.offscreen.createDocument({url:"offscreen.html"}); const w=${frame}, t=w.performance.now(); await w.NitpickyGrammar.correct("She walk to the station yesterday.",{doc:[],caps:true}); return Math.round(w.performance.now()-t)})()`);
  console.log(`     cold start to first sentence: ${load} ms`);
  await fixes("after restart", setup);
} finally {
  if (firefox) await quit();
  server.close();
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}
