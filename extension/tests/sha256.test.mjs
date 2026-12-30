import test from "node:test";
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { sha256 } from "../lib/sha256.ts";

const right = (b) => createHash("sha256").update(b).digest("hex");
test("the same as the system's, around every block edge", async () => {
  for (const n of [0, 1, 55, 56, 57, 63, 64, 65, 119, 120, 128, 1000]) { const b = randomBytes(n); assert.equal(await sha256(new Blob([b])), right(b), `${n} bytes`); }
});
test("and however the file comes in pieces", async () => {
  const b = randomBytes(5000);
  for (const step of [1, 7, 63, 64, 65, 1000]) {
    const file = { size: b.length, stream: () => new ReadableStream({ start(c) { for (let i = 0; i < b.length; i += step) c.enqueue(new Uint8Array(b.subarray(i, i + step))); c.close(); } }) };
    assert.equal(await sha256(file), right(b), `pieces of ${step}`);
  }
});
test("a big one, in a reasonable time", async () => {
  const b = randomBytes(64 << 20), began = Date.now();
  assert.equal(await sha256(new Blob([b])), right(b));
  console.log(`${Math.round(64000 / (Date.now() - began))} MB/s`);
});
