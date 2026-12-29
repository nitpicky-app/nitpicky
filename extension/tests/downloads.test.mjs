// The browser's model downloads (lib/downloads.ts) against a real local server and a stand-in for the browser's private storage.
//   node --test extension/tests/downloads.test.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { BROWSER, download, items, megabytes } from "../lib/downloads.ts";
import { GRAMMAR_FILES, THOROUGH_FILES } from "../lib/model-files.ts";

const sha = (b) => createHash("sha256").update(b).digest("hex");
// The parts of FileSystemDirectoryHandle the code uses: a written file is seen only once closed, as in the browser.
function folder(start = {}) {
  const files = new Map(Object.entries(start).map(([n, s]) => [n, Buffer.from(s)]));
  const handle = (n) => ({
    getFile: async () => new Blob([files.get(n)]),
    createWritable: async (o) => { const parts = o?.keepExistingData ? [files.get(n)] : []; return { seek: async () => {}, write: async (b) => { parts.push(b); }, close: async () => { files.set(n, Buffer.concat(parts)); }, abort: async () => {} }; },
    move: async (to) => { files.set(to, files.get(n)); files.delete(n); },
  });
  return { files, text: () => Object.fromEntries([...files].map(([n, b]) => [n, b.toString()]).sort()),
    async *keys() { yield* [...files.keys()]; },
    getFileHandle: async (n, o) => { if (!files.has(n)) { if (!o?.create) throw new DOMException("no", "NotFoundError"); files.set(n, Buffer.alloc(0)); } return handle(n); },
    removeEntry: async (n) => { if (!files.delete(n)) throw new DOMException("no", "NotFoundError"); } };
}
async function serve(routes, run) {
  const asked = [];
  const server = createServer((q, r) => { asked.push(q.url.slice(1) + (q.headers.range ? " " + q.headers.range : "")); const body = routes[q.url.slice(1)]; if (typeof body === "function") return body(r, q.headers.range); r.writeHead(body === undefined ? 404 : 200); r.end(body); });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  try { await run(`http://127.0.0.1:${server.address().port}/`, asked); } finally { server.closeAllConnections(); server.close(); }
}
const file = (base, name, body, sum = sha(body)) => ({ name, url: base + name, sha256: sum, bytes: Buffer.byteLength(body) });
const never = new AbortController().signal, quiet = () => {};

test("the files arrive, others in the folder go, and progress ends at 100", () => serve({ "a.onnx": "new model", "b.json": "{}" }, async (base) => {
  const f = folder({ "a.onnx": "old", "left.onnx": "another model's" }), seen = [];
  await download([{ folder: f, files: [file(base, "a.onnx", "new model"), file(base, "b.json", "{}")] }], "M", (p) => seen.push(p), never);
  assert.deepEqual(f.text(), { "a.onnx": "new model", "b.json": "{}" });
  assert.equal(seen[0], 0); assert.equal(seen.at(-1), 100);
}));
test("a file already there and right isn't fetched again", () => serve({ "b.json": "{}" }, async (base, asked) => {
  const f = folder({ "a.onnx": "same" });
  await download([{ folder: f, files: [file(base, "a.onnx", "same"), file(base, "b.json", "{}")] }], "M", quiet, never);
  assert.deepEqual(asked, ["b.json"]);
}));
// Like the model host: a request for the rest of a file gets the rest. The first `cut` answers send 3 bytes and drop the connection.
const partial = (body, cut = 0) => (r, range) => {
  const from = Number(/bytes=(\d+)-/.exec(range ?? "")?.[1] ?? 0);
  if (from >= body.length) return r.writeHead(416).end();
  r.writeHead(range ? 206 : 200, { "content-length": body.length - from });
  if (cut-- > 0) { r.write(body.slice(from, from + 3)); return setTimeout(() => r.destroy(), 50); }
  r.end(body.slice(from));
};
test("a download that stopped goes on from where it was", () => serve({ "a.onnx": "whole", "b.onnx": partial("abcdefgh", 2) }, async (base, asked) => {
  const f = folder({ "a.onnx": "old" }), files = [file(base, "a.onnx", "whole"), file(base, "b.onnx", "abcdefgh")], seen = [];
  const go = (p = quiet) => download([{ folder: f, files }], "M", p, never);
  await assert.rejects(go(), /the connection stopped/); await assert.rejects(go(), /the connection stopped/);
  assert.equal(f.text()["a.onnx"], "old", "nothing is replaced until every file is here");
  await go((p) => seen.push(p));
  assert.deepEqual(asked, ["a.onnx", "b.onnx", "b.onnx bytes=3-", "b.onnx bytes=6-"]);
  assert.deepEqual(f.text(), { "a.onnx": "whole", "b.onnx": "abcdefgh" });
  assert.ok(seen.every((p, i) => !i || p >= seen[i - 1]) && seen.indexOf(84) === 2, `the bar starts where it stopped: ${seen}`);
}));
test("a server that sends the whole file again is taken from the start", () => { let n = 0; return serve({ "a.onnx": (r) => { r.writeHead(200); if (n++) return r.end("abcdef"); r.write("abc"); setTimeout(() => r.destroy(), 50); } }, async (base) => {
  const f = folder(), files = [file(base, "a.onnx", "abcdef")];
  await assert.rejects(download([{ folder: f, files }], "M", quiet, never), /stopped/);
  await download([{ folder: f, files }], "M", quiet, never);
  assert.deepEqual(f.text(), { "a.onnx": "abcdef" });
}); });
test("what arrived of one model is never continued with another's file of the same name", () => serve({ "s/a.onnx": partial("standard", 1), "l/a.onnx": partial("light!") }, async (base, asked) => {
  const f = folder();
  await assert.rejects(download([{ folder: f, files: [file(base + "s/", "a.onnx", "standard")] }], "M", quiet, never), /stopped/);
  await download([{ folder: f, files: [file(base + "l/", "a.onnx", "light!")] }], "M", quiet, never);
  assert.deepEqual([asked, f.text()], [["s/a.onnx", "l/a.onnx"], { "a.onnx": "light!" }]);
}));
test("a damaged file is fetched again from the start, the good one isn't fetched twice", () => { let bad = true; return serve({ "a.onnx": "new", "b.json": (r) => r.end(bad ? "bad!" : "good") }, async (base, asked) => {
  const f = folder(), files = [file(base, "a.onnx", "new"), file(base, "b.json", "good")];
  await assert.rejects(download([{ folder: f, files }], "M", quiet, never), /b\.json arrived damaged/);
  bad = false;
  await download([{ folder: f, files }], "M", quiet, never);
  assert.deepEqual([asked, f.text()], [["a.onnx", "b.json", "b.json"], { "a.onnx": "new", "b.json": "good" }]);
}); });
const kept = { "a.onnx": "old", "left.onnx": "x" };
const fails = (name, routes, files, why, options = {}, signal = never) => test(name + ", and the folder stays as it was", () => serve(routes, async (base) => {
  const f = folder(kept);
  await assert.rejects(download([{ folder: f, files: files(base) }], "Standard", quiet, signal(), options), (e) => { assert.match(e.message, why); return true; });
  // What a stopped download leaves for the next try never has a model file's own name.
  assert.deepEqual(Object.fromEntries(Object.entries(f.text()).filter(([n]) => !n.endsWith(".part"))), kept);
  if (/cancel/.test(name)) assert.deepEqual(f.text(), kept, "a cancel leaves nothing");
}));
const on = () => never, stuck = (r) => { r.writeHead(200); r.write("abc"); };
fails("a damaged second file is refused", { "a.onnx": "new", "b.json": "bad" }, (b) => [file(b, "a.onnx", "new"), file(b, "b.json", "bad", sha("good"))], /b\.json arrived damaged/, {}, on);
fails("a model that isn't public says so", {}, (b) => [file(b, "a.onnx", "new")], /^Standard isn't available to download yet\.$/, {}, on);
fails("a connection that goes quiet ends", { "a.onnx": stuck }, (b) => [file(b, "a.onnx", "abcdef")], /the connection stopped/, { stall: 200 }, on);
fails("a cancel ends it", { "a.onnx": stuck }, (b) => [file(b, "a.onnx", "abcdef")], /was cancelled/, {}, () => AbortSignal.timeout(150));

test("the list has every file each engine must have, with a size and a checksum", () => {
  for (const id of ["standard", "light"]) for (const n of GRAMMAR_FILES) assert.ok(BROWSER[id].some((f) => f.name === n), `${id} ${n}`);
  assert.deepEqual(BROWSER.thorough.map((f) => f.name).sort(), [...THOROUGH_FILES].sort());
  assert.ok(!BROWSER.standard.some((f) => f.name.startsWith("gap")) && items("standard").some((f) => f.name.startsWith("gap")), "the gap model is the desktop's alone");
  for (const id of ["standard", "light", "thorough", "12b", "rewriter-2b", "rewriter-4b"]) for (const f of items(id)) {
    assert.match(f.url, /^https:\/\/huggingface\.co\/nitpicky-app\/[a-z0-9-]+\/resolve\/main\/[\w.-]+$/); assert.match(f.sha256, /^[0-9a-f]{64}$/); assert.ok(f.bytes > 0);
  }
  assert.deepEqual([megabytes(BROWSER.standard), megabytes(items("12b"))], [948, 7381]);
});
