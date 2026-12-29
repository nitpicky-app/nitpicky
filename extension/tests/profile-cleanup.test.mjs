// Chrome profile cleanup, pure part.   node extension/tests/profile-cleanup.test.mjs
import assert from "node:assert";
import { staleProfiles, PROFILE_PREFIX, MAX_AGE_MS } from "./profile-cleanup.mjs";

const now = 1_000_000_000_000, h = 3600_000;
const e = (name, ageH) => ({ name, mtimeMs: now - ageH * h });
assert.equal(PROFILE_PREFIX, "nitpicky-tests-");
assert.equal(MAX_AGE_MS, 6 * h);
const got = staleProfiles([
  e("nitpicky-tests-old1", 7), e("nitpicky-tests-fresh", 1), e("nitpicky-tests-edge", 6),
  e("nitpicky-tests-edge2", 6.01), e("other-nitpicky-tests-x", 99), e("nitpicky-tests", 99), e("Nitpicky-Tests-x", 99), e("nitpicky-testsx", 99),
  e("nitpicky-tests-future", -5),
], now);
assert.deepEqual(got, ["nitpicky-tests-old1", "nitpicky-tests-edge2"]);
assert.deepEqual(staleProfiles([], now), []);
console.log("profile-cleanup: 3 checks passed");
