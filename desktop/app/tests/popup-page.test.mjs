// The tray popup's page tests (ui-test/popup-test.ts): built with vite and run in headless Chrome against a stand-in for Tauri's invoke, by the
// extension's own page-test runner. Skipped where Chrome isn't installed. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { launch, sleep } from "../scripts/cdp.mjs";

const app = fileURLToPath(new URL("..", import.meta.url));
const runner = fileURLToPath(new URL("../../../extension/tests/run-page-tests.mjs", import.meta.url));
const chrome = "C:/Program Files/Google/Chrome/Application/chrome.exe";
const skip = !existsSync(chrome) && "Chrome isn't installed";

test("the popup's tabs, toggles, list pages, Back, Escape and Quit work against a stand-in for Tauri, and every setting is saved by its control", { skip, timeout: 240_000 }, () => {
  execFileSync(process.execPath, [fileURLToPath(new URL("../node_modules/vite/bin/vite.js", import.meta.url)), "build", "--config", "vite.test.config.ts", "--logLevel", "warn"], { cwd: app, stdio: "inherit" });
  let out = "";
  try {
    out = execFileSync(process.execPath, [runner, "--folder", "dist-test", "--timeout", "120", "popup-test.html", "popup-test.html?published"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
  assert.match(out, /== popup-test\.html: PASSED/, out);
  assert.match(out, /== popup-test\.html\?published: PASSED/, out);
  assert.match(out, /\d+ passed/, out);
});

// The same page with the system asking for reduced motion: every change still shows, instantly (the tests check there is no animation).
test("under reduced motion the popup's views change instantly and no transition runs", { skip, timeout: 240_000 }, () => {
  let out = "";
  try {
    out = execFileSync(process.execPath, [runner, "--reduced-motion", "--folder", "dist-test", "--timeout", "120", "popup-test.html"], { cwd: app, encoding: "utf8" });
  } catch (e) {
    assert.fail(`${e.stdout ?? ""}${e.stderr ?? ""}`);
  }
  assert.match(out, /== popup-test\.html \(reduced motion\): PASSED/, out);
});

// The custom controls with real mouse and keyboard input (scripts/cdp.mjs): a page script's synthetic events cannot move a range or toggle a checkbox.
const SPACE = [" ", "Space", 32], RIGHT = ["ArrowRight", "ArrowRight", 39], LEFT = ["ArrowLeft", "ArrowLeft", 37], DOWN = ["ArrowDown", "ArrowDown", 40], UP = ["ArrowUp", "ArrowUp", 38];
const HOME = ["Home", "Home", 36], END = ["End", "End", 35];

async function withPage(query, run) {
  const page = await launch();
  try {
    await page.goto(query);
    await run(page);
  } finally {
    await page.close();
  }
}
const checked = (page, sel) => page.eval(`document.querySelector(${JSON.stringify(sel)}).checked`);
const value = (page, sel) => page.eval(`document.querySelector(${JSON.stringify(sel)}).value`);
const lastChange = (page) => page.eval("window.__backend.calls.filter(([c]) => c === 'save_settings').at(-1)?.[1].change");

test("the switch, checkbox, radio and slider change by mouse and by keyboard", { skip, timeout: 120_000 }, () =>
  withPage("shot=controls", async (page) => {
    for (const id of ["#c-switch", "#c-check"]) {
      assert.equal(await checked(page, id), false);
      await page.click(id);
      assert.equal(await checked(page, id), true, `${id}: a click turns it on`);
      await page.click(id);
      assert.equal(await checked(page, id), false, `${id}: and off`);
      await page.focus(id);
      await page.key(...SPACE);
      assert.equal(await checked(page, id), true, `${id}: Space turns it on`);
      await page.key(...SPACE);
      assert.equal(await checked(page, id), false, `${id}: and off`);
    }
    assert.equal(await page.eval("document.querySelector('#c-check-off').disabled"), true);
    await page.click("#c-check-off");
    assert.equal(await checked(page, "#c-check-off"), false, "a disabled checkbox stays as it is");

    await page.click("#c-radio-b");
    assert.equal(await checked(page, "#c-radio-b"), true, "a click picks the radio");
    assert.equal(await checked(page, "#c-radio-a"), false);
    await page.focus("#c-radio-b");
    await page.key(...UP);
    assert.equal(await checked(page, "#c-radio-a"), true, "Up moves to the one before");
    await page.key(...DOWN);
    assert.equal(await checked(page, "#c-radio-b"), true, "Down moves to the next");

    await page.focus("#c-slider");
    await page.key(...RIGHT);
    assert.equal(await value(page, "#c-slider"), "1.1", "Right adds one step");
    assert.equal(await page.eval("window.__changed"), 1.1, "and the change is reported");
    assert.equal(await page.eval("document.querySelector('#c-out').textContent"), "1.1×");
    await page.key(...LEFT);
    await page.key(...LEFT);
    assert.equal(await value(page, "#c-slider"), "0.9", "Left takes one step off");
    await page.key(...END);
    assert.equal(await value(page, "#c-slider"), "1.5");
    await page.key(...HOME);
    assert.equal(await value(page, "#c-slider"), "0.7");
    assert.equal(await page.eval("document.querySelector('#c-slider').getAttribute('aria-label')"), "Reading speed", "a screen reader hears its name");
    await page.click("#c-slider", 0.5);
    const mid = Number(await value(page, "#c-slider"));
    assert.ok(mid >= 1.0 && mid <= 1.2, `a click in the middle lands in the middle (${mid})`);
    assert.equal(await page.eval("document.querySelector('#c-slider').parentElement.style.getPropertyValue('--p') !== ''"), true, "the fill follows");
  }));

test("in the popup, the real controls save what the writer chose, by mouse and by keyboard", { skip, timeout: 120_000 }, () =>
  withPage("shot=tools", async (page) => {
    await page.click("#citations");
    assert.deepEqual(await lastChange(page), { citations: true }, "a click on a switch");
    await page.focus("#wordLookup");
    await page.key(...SPACE);
    await sleep(100);
    assert.deepEqual(await lastChange(page), { wordLookup: false }, "Space on a switch (it started on)");
    await page.click('input.radio[name="rewriter"][value="best"]');
    assert.deepEqual(await lastChange(page), { rewriter: "4b" }, "a click on a radio");
    await page.key(...DOWN);
    await sleep(100);
    assert.deepEqual(await lastChange(page), { rewriter: "4b" }, "Down to a model of one's own saves nothing before there is one");
    assert.equal(await page.eval(`!!document.querySelector('.own .panel') && document.querySelector('input[name="rewriter"][value="best"]').checked`), true, "its panel opens, and Best stays");
    await page.key(...DOWN);
    await sleep(100);
    assert.deepEqual(await lastChange(page), { rewriter: "2b", fast_rewrites: true }, "Down moves the radio (round to the first) and saves it");
    await page.click("#voiceSpeed", 0.99);
    assert.deepEqual(await lastChange(page), { voiceSpeed: 1.5 }, "a click at the end of the slider");
    await page.focus("#voiceSpeed");
    await page.key(...LEFT);
    await sleep(100);
    assert.deepEqual(await lastChange(page), { voiceSpeed: 1.4 }, "Left on the slider is one step");
  }));
