// Chrome profile folders the page-test runner leaves behind when it is killed.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

export const PROFILE_PREFIX = "nitpicky-tests-";
export const MAX_AGE_MS = 6 * 3600_000;

// Pure: names (with mtimeMs) that start with the exact prefix and are older than the limit.
export function staleProfiles(entries, now, maxAgeMs = MAX_AGE_MS) {
  return entries.filter((e) => e.name.startsWith(PROFILE_PREFIX) && now - e.mtimeMs > maxAgeMs).map((e) => e.name);
}

// Deletes stale profile folders in the OS temp dir; returns how many were removed.
export function deleteStaleProfiles(dir = os.tmpdir(), now = Date.now()) {
  const entries = [];
  for (const d of fs.readdirSync(dir, { withFileTypes: true })) {
    if (!d.isDirectory() || !d.name.startsWith(PROFILE_PREFIX)) continue;
    try { entries.push({ name: d.name, mtimeMs: fs.statSync(path.join(dir, d.name)).mtimeMs }); } catch {}
  }
  let n = 0;
  for (const name of staleProfiles(entries, now)) {
    try { fs.rmSync(path.join(dir, name), { recursive: true, force: true }); n++; } catch {}
  }
  return n;
}
