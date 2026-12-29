// The suggestions panel's page tests (ui-test/panel-test.ts): built with vite and run in headless Chrome against a stand-in for Tauri's invoke, by the
// extension's own page-test runner, once as it is and once with the system asking for reduced motion. Skipped where Chrome isn't installed. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const app = fileURLToPath(new URL("..", import.meta.url));
const runner = fileURLToPath(new URL("../../../extension/tests/run-page-tests.mjs", import.meta.url));
const chrome = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const skip = !existsSync(chrome) && "Chrome isn't installed";

function build() {
  execFileSync(process.execPath, [fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url)), "build", "--config", "vite.panel-test.config.ts", "--logLevel", "warn"], { cwd: app, stdio: "inherit" });
}
function run(...flags) {
  try {
    return execFileSync(process.execPath, [runner, ...flags, "--folder", "dist-test-panel", "--timeout", "120", "panel-test.html"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
}

test("the suggestions panel's cards, tabs, counts, Accept, Dismiss, Accept all, Never check this box, History and selection views work against a stand-in for Tauri", { skip, timeout: 240_000 }, () => {
  build();
  const out = run();
  assert.match(out, /== panel-test\.html: PASSED/, out);
  assert.match(out, /\d+ passed/, out);
});

test("under reduced motion the panel's views change instantly and it hides at once", { skip, timeout: 240_000 }, () => {
  build();
  const out = run("--reduced-motion");
  assert.match(out, /== panel-test\.html \(reduced motion\): PASSED/, out);
});
