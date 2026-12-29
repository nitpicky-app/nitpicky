// The setup window's page tests (ui-test/welcome-test.ts): built with vite (its own config and folder) and run in headless Chrome against a
// stand-in for Tauri's invoke, by the extension's own page-test runner. Skipped where Chrome isn't installed. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("..", import.meta.url));
const runner = fileURLToPath(new URL("../../../extension/tests/run-page-tests.mjs", import.meta.url));
const chrome = "C:/Program Files/Google/Chrome/Application/chrome.exe";

test("the setup window's pages, Back, Skip, model choice, folder picker, Try it, shortcuts and Finish work against a stand-in for Tauri, and every page fits its window", { skip: !existsSync(chrome) && "Chrome isn't installed", timeout: 240_000 }, () => {
  execFileSync(process.execPath, [fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url)), "build", "--config", "vite.welcome-test.config.ts", "--logLevel", "warn"], { cwd: app, stdio: "inherit" });
  let out = "";
  try {
    out = execFileSync(process.execPath, [runner, "--folder", "dist-test-welcome", "--timeout", "120", "welcome-test.html", "welcome-test.html?published"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
  assert.match(out, /== welcome-test\.html: PASSED/, out);
  assert.match(out, /== welcome-test\.html\?published: PASSED/, out);
  assert.match(out, /\d+ passed/, out);
});
