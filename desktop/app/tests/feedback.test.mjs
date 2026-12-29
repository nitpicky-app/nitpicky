// Opt-in sharing, the desktop's half (ui/feedback.ts): the `feedback` event Rust sends for an accepted or dismissed suggestion becomes a masked report, sent
// once and kept in the list "See what's been sent" shows. Every fetch here is a stand-in: nothing reaches the network. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { deliver, reportProblem } from "../ui/feedback.ts";

const event = { sentence: "I seen 3 dogs, mail a@b.co.", original: "seen", suggestion: "saw", rule: "verb-form", outcome: "accepted", model: "standard", version: "0.1.0" };
const stand = (status = 201) => {
  const sent = [], saved = { list: [], writes: 0 };
  return { sent, saved, deps: {
    fetch: async (url, init) => { sent.push([url, JSON.parse(init.body)]); return { status }; },
    add: async (report) => { saved.list = [report, ...saved.list]; saved.writes++; },
  } };
};

test("an accepted suggestion is masked, sent once as the desktop's, and listed", async () => {
  const { sent, saved, deps } = stand();
  assert.equal(await deliver(event, deps), true);
  assert.equal(sent.length, 1);
  assert.equal(sent[0][0], "https://nitpicky-feedback.nitpicky-app.workers.dev/report");
  assert.deepEqual(sent[0][1], { sentence: "I seen [number] dogs, mail [email].", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", source: "desktop", version: "0.1.0" });
  assert.deepEqual(saved.list, [sent[0][1]], "the list gets what was sent (the app stamps and keeps it)");
});

test("a dismissal is a 'rejected' report, and a suggestion with no rule has none", async () => {
  const { sent, deps } = stand();
  await deliver({ ...event, outcome: "rejected", rule: null }, deps);
  assert.equal(sent[0][1].outcome, "rejected");
  assert.equal("rule" in sent[0][1], false);
});

test("a refusal or a failure is dropped: no retry, nothing listed, no error", async () => {
  for (const status of [400, 429, 500]) {
    const { sent, saved, deps } = stand(status);
    assert.equal(await deliver(event, deps), false);
    assert.deepEqual([sent.length, saved.writes], [1, 0], String(status));
  }
  const { saved, deps } = stand();
  assert.equal(await deliver(event, { ...deps, fetch: async () => { throw new TypeError("offline"); } }), false);
  assert.equal(saved.writes, 0);
  assert.equal(await deliver(event, { ...deps, add: async () => { throw new Error("no file"); } }), false);
});

test("a report the server would refuse (an insertion, a sentence too long once masked) is never sent", async () => {
  const { sent, deps } = stand();
  assert.equal(await deliver({ ...event, original: "" }, deps), false);
  assert.equal(await deliver({ ...event, sentence: "7 ".repeat(200).trim() }, deps), false);
  assert.equal(sent.length, 0);
});

test("Accept all: every report reaches the list", async () => {
  const { saved, deps } = stand();
  await Promise.all(Array.from({ length: 10 }, (_, i) => deliver({ ...event, original: `w${i}` }, deps)));
  assert.equal(saved.list.length, 10);
});

test("the list is written by the app's own add and clear, never read and written back by a page (a Clear can't be undone by a report in flight)", () => {
  const rs = readFileSync(new URL("../src-tauri/src/commands.rs", import.meta.url), "utf8"), page = readFileSync(new URL("../ui/overlay.ts", import.meta.url), "utf8");
  assert.match(page, /feedback_sent_add/);
  assert.doesNotMatch(page, /feedback_sent_save|feedback_sent["']/);
  assert.match(rs, /fn feedback_sent_add/);
  assert.match(rs, /fn feedback_sent_clear/);
  assert.doesNotMatch(rs, /fn feedback_sent_save/);
});

test("the feedback server is the one host the pages may reach for this, and the page that listens is the overlay", () => {
  const csp = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
  assert.match(csp["connect-src"], /(^| )https:\/\/nitpicky-feedback\.nitpicky-app\.workers\.dev( |$)/);
  assert.match(readFileSync(new URL("../ui/overlay.ts", import.meta.url), "utf8"), /feedback/);
});

test("a problem typed by the writer is masked and posted as the desktop's; an empty one isn't sent, and a refusal is told", async () => {
  const { sent, deps } = stand();
  assert.equal(await reportProblem("It missed teh, ask a@b.co.", "standard", "0.1.0", deps.fetch), true);
  assert.deepEqual(sent[0][1], { problem: "It missed teh, ask [email].", model: "standard", source: "desktop", version: "0.1.0" });
  assert.equal(await reportProblem("  ", "standard", "0.1.0", deps.fetch), false);
  assert.equal(sent.length, 1);
  assert.equal(await reportProblem("Broken.", "own", "0.1.0", stand(500).deps.fetch), false);
});
