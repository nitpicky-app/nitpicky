// The feedback Worker against a real SQLite database (node:sqlite) behind a stand-in for D1's prepare / bind / run / first.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import worker from "../src/worker.js";
import { LIMIT, check, senderKey } from "../src/report.js";

const schema = readFileSync(new URL("../schema.sql", import.meta.url), "utf8");

function d1() {
  const db = new DatabaseSync(":memory:");
  db.exec(schema);
  return {
    db,
    prepare(sql) {
      const stmt = db.prepare(sql);
      const bound = (args) => ({ run: async () => stmt.run(...args), first: async () => stmt.get(...args) ?? null });
      return { bind: (...args) => bound(args), ...bound([]) };
    },
  };
}

const env = (over = {}) => ({ DB: d1(), SALT: "test-salt", ...over });
const good = { sentence: "Nowdays I trust no one.", original: "Nowdays", suggestion: "Nowadays", outcome: "accepted", rule: "spelling", model: "standard", source: "desktop", version: "0.1.0" };
const post = (body, ip = "203.0.113.7", raw) =>
  new Request("https://feedback.example/report", { method: "POST", headers: { "content-type": "application/json", "cf-connecting-ip": ip }, body: raw ?? JSON.stringify(body) });
const rows = (e) => e.DB.db.prepare("SELECT * FROM reports").all();

test("a valid report is stored with the time it arrived, and nothing about the sender", async () => {
  const e = env();
  const res = await worker.fetch(post(good), e);
  assert.equal(res.status, 201);
  assert.equal(res.headers.get("access-control-allow-origin"), "*");
  const [row] = rows(e);
  assert.deepEqual({ ...row, id: undefined, at: undefined }, { ...good, edited: null, id: undefined, at: undefined });
  assert.ok(Date.now() - Date.parse(row.at) < 60_000, row.at);
  const everything = JSON.stringify([rows(e), e.DB.db.prepare("SELECT * FROM senders").all()]);
  assert.ok(!everything.includes("203.0.113.7"), "the address is never stored");
});

test("a report the app would never send is refused and nothing is stored", async () => {
  const bad = [
    { ...good, outcome: "maybe" },
    { ...good, sentence: "" },
    { ...good, sentence: "x".repeat(1001) },
    { ...good, original: "x".repeat(301) },
    { ...good, source: "website" },
    { ...good, version: "latest" },
    { ...good, model: "Standard Model!" },
    { ...good, rule: "<script>" },
    { ...good, edited: "Nowadays" },                       // edited text without outcome edited
    { ...good, outcome: "edited" },                         // outcome edited without the edited text
    { ...good, extra: "field" },
    (({ suggestion, ...rest }) => rest)(good),
    [good],
  ];
  const e = env();
  for (const body of bad) assert.equal((await worker.fetch(post(body), e)).status, 400, JSON.stringify(body).slice(0, 120));
  assert.equal((await worker.fetch(post(null, undefined, "{not json"), e)).status, 400, "not JSON");
  assert.equal((await worker.fetch(post(null, undefined, JSON.stringify({ ...good, sentence: "y".repeat(9000) })), e)).status, 400, "too large");
  assert.equal(rows(e).length, 0);
});

test("an edited outcome keeps what the writer typed, and the rule may be left out", async () => {
  const e = env();
  const { rule, ...noRule } = good;
  assert.equal((await worker.fetch(post({ ...noRule, outcome: "edited", edited: "These days" }), e)).status, 201);
  const [row] = rows(e);
  assert.equal(row.edited, "These days");
  assert.equal(row.rule, null);
});

test("each sender gets LIMIT reports an hour; the next is 429 and another sender is not affected", async () => {
  const e = env();
  for (let i = 0; i < LIMIT; i++) assert.equal((await worker.fetch(post(good), e)).status, 201, `report ${i}`);
  assert.equal((await worker.fetch(post(good), e)).status, 429);
  assert.equal((await worker.fetch(post(good, "198.51.100.1"), e)).status, 201);
  assert.equal(rows(e).length, LIMIT + 1);
});

test("the sender's hash depends on the secret salt, so it can't be worked back to an address", async () => {
  const a = env(), b = env({ SALT: "another-salt" });
  await worker.fetch(post(good), a);
  await worker.fetch(post(good), b);
  const hash = (e) => e.DB.db.prepare("SELECT hash FROM senders").get().hash;
  assert.notEqual(hash(a), hash(b));
  assert.match(hash(a), /^[0-9a-f]{64}$/);
});

test("without the salt secret nothing is stored", async () => {
  const e = env({ SALT: "" });
  assert.equal((await worker.fetch(post(good), e)).status, 500);
  assert.equal(rows(e).length, 0);
});

test("the browser's preflight is answered, and other methods and paths are not served", async () => {
  const e = env();
  const pre = await worker.fetch(new Request("https://feedback.example/report", { method: "OPTIONS" }), e);
  assert.equal(pre.status, 204);
  assert.equal(pre.headers.get("access-control-allow-origin"), "*");
  assert.match(pre.headers.get("access-control-allow-methods"), /POST/);
  assert.match(pre.headers.get("access-control-allow-headers"), /content-type/i);
  assert.equal((await worker.fetch(new Request("https://feedback.example/report"), e)).status, 405);
  assert.equal((await worker.fetch(new Request("https://feedback.example/"), e)).status, 404);
  assert.equal((await worker.fetch(new Request("https://feedback.example/reports", { method: "POST", body: "{}" }), e)).status, 404);
});

test("the clean-up drops the hourly counts older than a day", async () => {
  const e = env();
  const now = Math.floor(Date.now() / 3_600_000);
  e.DB.db.prepare("INSERT INTO senders VALUES ('old', ?, 1), ('new', ?, 1)").run(now - 25, now - 2);
  await worker.scheduled({}, e);
  assert.deepEqual(e.DB.db.prepare("SELECT hash FROM senders").all().map((r) => r.hash), ["new"]);
});

test("the Worker masks again before storing, so a report from an app with older masking is still covered", async () => {
  const e = env();
  const res = await worker.fetch(post({ ...good, sentence: "Nowdays see example.com/reset?token=abc and ask jo@münchen.de.", original: "Nowdays 3" }), e);
  assert.equal(res.status, 201);
  const [row] = rows(e);
  assert.equal(row.sentence, "Nowdays see [link] and ask [email].");
  assert.equal(row.original, "Nowdays [number]");
});

test("a report's keys are its own: names every object has (constructor, __proto__) are no fields", () => {
  assert.equal(check({ ...good, constructor: "x" }), null);
  assert.equal(check({ ...good, toString: "x" }), null);
  assert.equal(check(JSON.parse(`{"__proto__": "x", "sentence": "a"}`)), null);
  assert.deepEqual(check(good), good);
});

test("an IPv6 sender is its /64: the addresses of one network share one allowance, another network doesn't", async () => {
  assert.equal(senderKey("2001:db8:1:2::1"), senderKey("2001:db8:1:2:ffff:0:0:9"));
  assert.notEqual(senderKey("2001:db8:1:2::1"), senderKey("2001:db8:1:3::1"));
  assert.equal(senderKey("2001:DB8:0:0::5"), senderKey("2001:db8::7"), "case and zero runs don't matter");
  assert.equal(senderKey("::ffff:203.0.113.7"), "203.0.113.7", "an IPv4 address in IPv6 dress is the IPv4 one");
  assert.equal(senderKey("203.0.113.7"), "203.0.113.7");
  const e = env();
  for (let i = 0; i < LIMIT; i++) assert.equal((await worker.fetch(post(good, `2001:db8:1:2::${i.toString(16)}`), e)).status, 201, `report ${i}`);
  assert.equal((await worker.fetch(post(good, "2001:db8:1:2:aaaa:bbbb:cccc:dddd"), e)).status, 429, "a new address in the same /64");
  assert.equal((await worker.fetch(post(good, "2001:db8:1:3::1"), e)).status, 201, "another /64");
});

test("a body that says it is too large is refused before it is read", async () => {
  let read = false;
  const request = { url: "https://feedback.example/report", method: "POST", headers: new Headers({ "content-length": "9000", "cf-connecting-ip": "203.0.113.7" }), text: async () => { read = true; return "{}"; } };
  assert.equal((await worker.fetch(request, env())).status, 400);
  assert.equal(read, false);
});

test("sender rows are not kept past a day: the clean-up runs every hour", async () => {
  const cron = /^crons = \["([^"]+)"\]/m.exec(readFileSync(new URL("../wrangler.toml", import.meta.url), "utf8"))?.[1];
  assert.match(cron, /^\d+ \* \* \* \*$/, `the schedule is hourly, not ${cron}`);
});

// Reports the writer sends by hand, from inside the apps.
test("a reported suggestion is stored, with what it should say when the writer gave it", async () => {
  const e = env();
  assert.equal((await worker.fetch(post({ ...good, outcome: "reported", edited: "Nowadays," }), e)).status, 201);
  assert.equal((await worker.fetch(post({ ...good, outcome: "reported" }), e)).status, 201, "the box is optional");
  assert.equal((await worker.fetch(post({ ...good, outcome: "reported", original: "", suggestion: "," }), e)).status, 201, "a reported insertion has no words");
  assert.equal((await worker.fetch(post({ ...good, original: "" }), e)).status, 400, "a shared one still needs them");
  assert.deepEqual(rows(e).map((r) => [r.outcome, r.edited, r.original]), [["reported", "Nowadays,", "Nowdays"], ["reported", null, "Nowdays"], ["reported", null, ""]]);
});

test("a problem report is stored in its own table, masked, and nothing else gets in", async () => {
  const e = env(), problem = { problem: "It missed 'teh'. Mail me at jo@example.com", model: "standard", source: "extension", version: "0.1.0" };
  assert.equal((await worker.fetch(post(problem), e)).status, 201);
  const [row] = e.DB.db.prepare("SELECT * FROM problems").all();
  assert.deepEqual({ ...row, id: undefined, at: undefined }, { ...problem, problem: "It missed 'teh'. Mail me at [email]", id: undefined, at: undefined });
  for (const bad of [{ ...problem, problem: "" }, { ...problem, problem: "x".repeat(2001) }, { ...problem, extra: 1 }, { ...problem, source: "web" }, (({ model, ...rest }) => rest)(problem)])
    assert.equal((await worker.fetch(post(bad), e)).status, 400, JSON.stringify(bad).slice(0, 80));
  assert.equal(rows(e).length, 0);
  assert.equal(e.DB.db.prepare("SELECT COUNT(*) AS n FROM problems").get().n, 1);
});

test("the hourly cap counts problem reports with the rest", async () => {
  const e = env(), problem = { problem: "Broken.", model: "standard", source: "desktop", version: "0.1.0" };
  for (let i = 0; i < LIMIT; i++) await worker.fetch(post(good), e);
  assert.equal((await worker.fetch(post(problem), e)).status, 429);
});
