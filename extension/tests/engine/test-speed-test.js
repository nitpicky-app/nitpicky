// The browser speed test waits for the grammar checks and gives up, so its 256 MB of buffers and its extra WASM
// runtimes never compete with a check; and the copy buffers are 128 MB each.   node extension/tests/engine/test-speed-test.js
const assert = require("assert");
globalThis.NitpickySpeed = undefined;
require("../../public/speed-test.js");
const S = globalThis.NitpickySpeed;

(async () => {
  // a fake clock: sleeping moves it, so the waits take no time
  const clock = () => { let t = 0; return { now: () => t, sleep: async (ms) => { t += ms; } }; };

  // no check running: it goes at once (after the quiet second)
  let c = clock();
  assert.strictEqual(await S.whenQuiet(() => false, { ...c }), true);
  assert.ok(c.now() <= 1100, `the quiet second: ${c.now()} ms`);

  // a check running for 3 s: it waits it out, and the second after it
  c = clock();
  assert.strictEqual(await S.whenQuiet(() => c.now() < 3000, { ...c }), true);
  assert.ok(c.now() >= 4000 && c.now() < 4300, `waited for the check and the quiet second: ${c.now()} ms`);

  // checks that never stop (a long document): it gives up after the limit and says so, running nothing
  c = clock();
  assert.strictEqual(await S.whenQuiet(() => true, { ...c, limitMs: 10000 }), false);
  assert.ok(c.now() >= 10000 && c.now() < 10300, `gave up at the limit: ${c.now()} ms`);

  // watch(): a check in flight is busy until it ends, by value or by failure
  let release; const slow = S.watch(new Promise((r) => { release = r; }));
  assert.strictEqual(S.busy(), true);
  release("done");
  assert.strictEqual(await slow, "done", "the watched promise's value comes back");
  assert.strictEqual(S.busy(), false, "over: not in flight");
  await assert.rejects(S.watch(Promise.reject(new Error("model failed"))), /model failed/, "its failure comes back too");
  assert.strictEqual(S.busy(), false, "a failed check is over too");

  // the copy test's buffers: two of 128 MB, 8 copies (the same gigabyte moved as the desktop's 4 x 256 MB; this computer's figure is the same within noise)
  assert.deepStrictEqual([S.COPY_BYTES, S.COPIES], [128 * 2 ** 20, 8]);
  console.log("ok test-speed-test");
})().catch((e) => { console.error(e); process.exit(1); });
