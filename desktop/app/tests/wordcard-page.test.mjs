// The word card's page tests (ui-test/wordcard-test.ts): built with vite and run in headless Chrome, as popup-page.test.mjs. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("..", import.meta.url));
const runner = fileURLToPath(new URL("../../../extension/tests/run-page-tests.mjs", import.meta.url));
const skip = !existsSync("C:/Program Files/Google/Chrome/Application/chrome.exe") && "Chrome isn't installed";

test("the word card shows a synonym's meaning before replacing anything", { skip, timeout: 240_000 }, () => {
  execFileSync(process.execPath, [fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url)), "build", "--config", "vite.test.config.ts", "--logLevel", "warn"], { cwd: app, stdio: "inherit" });
  let out = "";
  try {
    out = execFileSync(process.execPath, [runner, "--folder", "dist-test", "--timeout", "90", "wordcard-test.html"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
  assert.match(out, /== wordcard-test\.html: PASSED/, out);
});
