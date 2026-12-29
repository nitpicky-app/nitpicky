// public/firefox.js: Firefox's chrome.* as the extension's code expects it. node --test tests/firefox.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../public/firefox.js", import.meta.url), "utf8");
function run(pathname) {
  const frames = [];
  const document = {
    createElement: () => ({ addEventListener(name, call) { this[name] = call; } }),
    documentElement: { append: (frame) => frames.push(frame) },
  };
  const context = vm.createContext({ browser: { runtime: { id: "x", getURL: (path) => `moz-extension://x/${path}` } }, chrome: { callbacks: true }, document, location: { pathname }, frames });
  vm.runInContext(source, context);
  return { context, frames };
}

test("chrome is Firefox's promise API, everywhere", () => {
  for (const path of ["/popup.html", "/_generated_background_page.html"]) assert.equal(run(path).context.chrome.runtime.id, "x");
  assert.equal(run("/popup.html").context.chrome.offscreen, undefined);
});

test("the background page holds the offscreen page in a frame, once, and waits for it to load", async () => {
  const { context, frames } = run("/_generated_background_page.html");
  assert.equal(context.importScripts("a.js", "b.js"), undefined);  // the manifest lists them
  assert.equal(await context.chrome.offscreen.hasDocument(), false);
  let open = false;
  const opening = context.chrome.offscreen.createDocument({ url: "offscreen.html" }).then(() => { open = true; });
  await Promise.resolve();
  assert.equal(frames.length, 1);
  assert.equal(frames[0].src, "moz-extension://x/offscreen.html");
  assert.equal(open, false);
  assert.equal(await context.chrome.offscreen.hasDocument(), false);  // still loading: a message to it would be lost
  frames[0].load();
  await opening;
  assert.equal(await context.chrome.offscreen.hasDocument(), true);
});

// Firefox always refuses a recording asked for by the background page or a frame in it (WebRTCParent.sys.mjs), even once the writer has allowed the microphone.
test("dictation is off in Firefox, whatever was saved, on pages and in the background", () => {
  for (const path of ["/article", "/_generated_background_page.html"]) {
    const { context } = run(path);
    load(context, "dictation-route.js");
    const route = context.NitpickyDictationRoute, settings = route.normalize({ on: true });
    assert.equal(settings.on, false, path);
    assert.equal(route.gates({ settings, incognito: false, siteAllowed: true, field: null }), "off", path);
  }
});

// Firefox leaves sender.tab.url out without the "tabs" permission or a host permission for the page (content_scripts matches don't count there).
// The content script runs in the top page only, so sender.url is that page's address.
const load = (context, ...files) => { for (const f of files) vm.runInContext(readFileSync(new URL(`../public/${f}`, import.meta.url), "utf8"), context); };
const sender = { tab: { id: 1 }, url: "http://example.com/page" };

test("dictation isn't refused as an off site when the tab's address is left out", async () => {
  const sent = [], nothing = { addListener() {} };
  let listener;
  const chrome = {
    runtime: { onInstalled: nothing, onMessage: { addListener: (f) => { listener = f; } }, sendMessage: async (m) => { sent.push(m); return { ok: true }; } },
    storage: { local: { get: async (keys) => ({ ...keys, dictation: { on: true } }) }, session: { get: async (keys) => keys, set: async () => {} } },
    tabs: { onRemoved: nothing, onUpdated: nothing }, offscreen: { hasDocument: async () => true },
  };
  const context = vm.createContext({ chrome, importScripts: () => {}, fetch: async () => { throw new Error("no desktop"); }, URL, AbortSignal, setTimeout, clearTimeout });
  load(context, "writing-tools.js", "dictation-route.js", "background.js");
  const reply = await new Promise((resolve) => listener({ type: "nitpicky-dictate", action: "start", id: "1" }, sender, resolve));
  assert.equal(reply.refused, undefined);
  assert.equal(sent.at(-1)?.action, "start");
});

test("a shared suggestion still names its site when the tab's address is left out", async () => {
  const context = vm.createContext({ URL, AbortSignal, setTimeout, clearTimeout });
  load(context, "writing-tools.js", "feedback.js");
  let asked = 0;
  const storage = { get: async (keys) => ({ ...keys, shareFeedback: true }), set: async () => {} };
  const message = { sentence: "He go home.", original: "go", suggestion: "goes", outcome: "accepted", rule: "grammar", model: "light" };
  const shared = await context.NitpickyFeedback.handle(message, sender, { storage, fetch: async () => { asked++; return { status: 201 }; }, version: "0.2.0" });
  assert.deepEqual([shared, asked], [true, 1]);
});

test("Firefox: nothing is shared until its own question about sharing data is answered yes, and that is asked for by the switch", async () => {
  let given = [], asked = null, sent = 0;
  const browser = { permissions: { getAll: async () => ({ permissions: [], data_collection: given }), request: async (p) => { asked = p; return false; } }, runtime: {} };
  const context = vm.createContext({ browser, location: { pathname: "/popup.html" }, document: {}, URL, AbortSignal, setTimeout, clearTimeout });
  load(context, "firefox.js", "writing-tools.js", "feedback.js");
  const consent = context.NitpickyDataConsent;
  const storage = { get: async (keys) => ({ ...keys, shareFeedback: true }), set: async () => {} };
  const message = { sentence: "He go home.", original: "go", suggestion: "goes", outcome: "accepted", rule: "grammar", model: "light" };
  const share = () => context.NitpickyFeedback.handle(message, sender, { storage, consent, fetch: async () => { sent++; return { status: 201 }; }, version: "0.2.0" });
  assert.deepEqual([await share(), sent], [false, 0]);
  given = ["websiteContent"];
  assert.deepEqual([await share(), sent], [true, 1]);
  assert.equal(await consent.ask(), false);
  assert.equal(JSON.stringify(asked), '{"data_collection":["websiteContent"]}');
});
