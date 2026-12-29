// The dictation bar's page tests (ui-test/dictation-test.ts): built with vite and run in headless Chrome against a stand-in for Tauri, by the extension's own
// page-test runner (the same two runs as the popup: as it is, and with the system asking for reduced motion). Skipped where Chrome isn't installed. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("..", import.meta.url));
const runner = fileURLToPath(new URL("../../../extension/tests/run-page-tests.mjs", import.meta.url));
const chrome = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const skip = !existsSync(chrome) && "Chrome isn't installed";

function run(reduced) {
  execFileSync(process.execPath, [fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url)), "build", "--config", "vite.test.config.ts", "--logLevel", "warn"], { cwd: app, stdio: "inherit" });
  try {
    return execFileSync(process.execPath, [runner, ...(reduced ? ["--reduced-motion"] : []), "--folder", "dist-test", "--timeout", "90", "dictation-test.html"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
}

test("the dictation bar shows each state, its live words, and passes the contrast checks, against a stand-in for Tauri", { skip, timeout: 240_000 }, () => {
  const out = run(false);
  assert.match(out, /== dictation-test\.html: PASSED/, out);
  assert.match(out, /\d+ passed/, out);
});

test("under reduced motion the dictation bar stays still and every state still shows", { skip, timeout: 240_000 }, () => {
  assert.match(run(true), /== dictation-test\.html \(reduced motion\): PASSED/);
});
