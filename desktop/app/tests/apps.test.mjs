// The apps list's logic (ui/apps.ts: check new apps by default, on/off rows, search, remove, export).
// Run: npm test (node's type stripping reads the .ts).
import { test } from "node:test";
import assert from "node:assert/strict";
import { appLabel, appRows, appsToText, newAppIsOn, removeApp, setApp } from "../ui/apps.ts";

const s = { check_new_apps: true, never: ["slack.exe", "bank.exe"], apps_on: ["winword.exe"] };

test("one list of every app the writer set, sorted, each on or off", () => {
  assert.deepEqual(appRows(s), [{ app: "bank.exe", on: false }, { app: "slack.exe", on: false }, { app: "winword.exe", on: true }]);
  assert.deepEqual(appRows({ check_new_apps: true, never: [], apps_on: [] }), []);
});

test("with new apps off, an app is on only when it is on the list, and never wins", () => {
  const off = { ...s, check_new_apps: false, apps_on: ["winword.exe", "slack.exe"] };
  assert.deepEqual(appRows(off).map((r) => [r.app, r.on]), [["bank.exe", false], ["slack.exe", false], ["winword.exe", true]]);
  assert.deepEqual(appRows({ ...off, never: [] }).map((r) => r.on), [true, true], "with nothing turned off, slack and word are on");
});

test("search ignores case and the spaces round it, and says nothing for no match", () => {
  assert.deepEqual(appRows(s, "WORD").map((r) => r.app), ["winword.exe"]);
  assert.deepEqual(appRows({ ...s, never: ["code.exe"] }, "vs code").map((r) => r.app), ["code.exe"], "by the name people know");
  assert.deepEqual(appRows(s, " bank ").map((r) => r.app), ["bank.exe"]);
  assert.deepEqual(appRows(s, ".exe").length, 3);
  assert.deepEqual(appRows(s, "zzz"), []);
});

test("turning an app on or off moves it between the lists, and twice is once", () => {
  assert.deepEqual(setApp(s, "slack.exe", true), { never: ["bank.exe"], apps_on: ["winword.exe", "slack.exe"] });
  assert.deepEqual(setApp(s, "winword.exe", false), { never: ["slack.exe", "bank.exe", "winword.exe"], apps_on: [] });
  assert.deepEqual(setApp(s, "notepad.exe", false), { never: ["slack.exe", "bank.exe", "notepad.exe"], apps_on: ["winword.exe"] });
  const once = setApp(s, "slack.exe", true);
  assert.deepEqual(setApp({ ...s, ...once }, "slack.exe", true), once);
});

test("remove takes an app out of both lists", () => {
  assert.deepEqual(removeApp(s, "slack.exe"), { never: ["bank.exe"], apps_on: ["winword.exe"] });
  assert.deepEqual(removeApp(s, "winword.exe"), { never: ["slack.exe", "bank.exe"], apps_on: [] });
  assert.deepEqual(removeApp({ ...s, never: ["a.exe"], apps_on: ["a.exe"] }, "a.exe"), { never: [], apps_on: [] });
});

test("an app added by hand goes the way opposite to the default", () => {
  assert.equal(newAppIsOn({ ...s, check_new_apps: true }), false);
  assert.equal(newAppIsOn({ ...s, check_new_apps: false }), true);
});

test("export is one app a line with on or off, all of them", () => {
  assert.equal(appsToText(appRows(s)), "bank.exe\toff\nslack.exe\toff\nwinword.exe\ton\n");
  assert.equal(appsToText([]), "");
});

test("Home names the app the way people call it ('Word', not 'winword.exe')", () => {
  assert.equal(appLabel("winword.exe"), "Word");
  assert.equal(appLabel("NOTEPAD.EXE"), "Notepad");
  assert.equal(appLabel("msedge.exe"), "Edge");
  assert.equal(appLabel("slack.exe"), "Slack");
  assert.equal(appLabel("my-editor.exe"), "My-editor");
  assert.equal(appLabel(null), null);
});
