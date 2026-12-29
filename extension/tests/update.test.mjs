// "A new version is out" (lib/update.ts): one request a day at most, nothing about the writer in it. Run: node --test tests/update.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ask, newer, VERSION_FILE } from "../lib/update.ts";

const store = (o = {}) => ({ getItem: (k) => o[k] ?? null, setItem: (k, v) => { o[k] = v; }, o });
const answers = (body, calls = []) => Object.assign(async (...a) => { calls.push(a); return { ok: true, json: async () => body }; }, { calls });
const DAY = 86_400_000;

test("a newer version is newer number by number, and anything odd is not", () => {
  for (const [a, b, want] of [["0.3.0", "0.2.0", true], ["0.10.0", "0.9.9", true], ["1.0.0", "0.9.0", true], ["0.2.0", "0.2.0", false], ["0.1.9", "0.2.0", false], ["", "0.2.0", false], ["<b>9.9.9", "0.2.0", false], ["9.9", "0.2.0", false]]) assert.equal(newer(a, b), want, `${a} ${b}`);
});

test("it asks once a day at most, for a plain file, and sends nothing with it", async () => {
  const kept = store(), get = answers({ extension: "0.3.0", desktop: "0.4.0" });
  const at = (now, app = "extension") => ask(app, { kept, get, now, published: true });
  assert.equal(await at(1000), "0.3.0");
  assert.equal(await at(1000 + DAY - 1), "0.3.0", "remembered");
  assert.equal(get.calls.length, 1);
  await at(1000 + DAY);
  assert.equal(get.calls.length, 2);
  const [url, options] = get.calls[0];
  assert.equal(url, VERSION_FILE);
  assert.ok(!url.includes("?"));
  assert.deepEqual([options.credentials, options.referrerPolicy, options.method, options.body, options.headers], ["omit", "no-referrer", undefined, undefined, undefined]);
  assert.equal(await ask("desktop", { kept: store(), get, now: 5, published: true }), "0.4.0", "each app has its own number");
});

test("no connection, a missing file or a strange answer says nothing, keeps what was known, and isn't tried again until the next day", async () => {
  const kept = store({ "nitpicky-update": JSON.stringify({ at: 0, latest: "0.3.0" }) });
  let calls = 0;
  const get = async () => { calls++; throw new TypeError("offline"); };
  assert.equal(await ask("extension", { kept, get, now: DAY, published: true }), "0.3.0");
  assert.equal(await ask("extension", { kept, get, now: DAY + 5, published: true }), "0.3.0");
  assert.equal(calls, 1);
  for (const body of [null, {}, { extension: 3 }, { extension: "<img src=x>" }]) assert.equal(await ask("extension", { kept: store(), get: answers(body), now: 1, published: true }), "");
  assert.equal(await ask("extension", { kept: store(), get: async () => ({ ok: false, json: async () => ({ extension: "9.9.9" }) }), now: 1, published: true }), "");
  assert.equal(await ask("extension", { kept: store({ "nitpicky-update": "{broken" }), get: answers({ extension: "0.3.0" }), now: 1, published: true }), "0.3.0");
});

test("a clock set back doesn't stop it for good", async () => {
  const get = answers({ extension: "0.3.0" });
  await ask("extension", { kept: store({ "nitpicky-update": JSON.stringify({ at: 9e15, latest: "" }) }), get, now: 1000, published: true });
  assert.equal(get.calls.length, 1);
});

test("before the release there is nothing to ask, so nothing is", async () => {
  const get = answers({ extension: "9.9.9" });
  assert.equal(await ask("extension", { kept: store(), get, now: 1, published: false }), "");
  assert.equal(get.calls.length, 0);
});

test("version.json never names a version newer than the code beside it", () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), "utf8");
  const file = JSON.parse(read("../../shared/version.json"));
  const mine = { extension: read("../wxt.config.ts").match(/version: "([\d.]+)"/)[1], desktop: JSON.parse(read("../../desktop/app/src-tauri/tauri.conf.json")).version };
  assert.deepEqual(Object.keys(file).sort(), ["desktop", "extension"]);
  for (const app of Object.keys(mine)) {
    assert.match(file[app], /^\d+\.\d+\.\d+$/);
    assert.ok(!newer(file[app], mine[app]), app);
  }
});
