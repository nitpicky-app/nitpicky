// The tray popup's logic (ui/popupView.ts, ui/shortcuts.ts): what Home says, the Apps row, and the shortcut recorder. Run: npm test.
import { test } from "node:test";
import assert from "node:assert/strict";
import { appsLine, failureRows, hero, otherNotices, rewriterPace, rewriterState, tabAlert } from "../ui/popupView.ts";
import { recordShortcut } from "../ui/shortcuts.ts";

const s = { paused: false, grammar_model: "standard", check_new_apps: true, never: [], apps_on: [] };
const ok = { checking: "On", missing: [] };
const now = { app: "notepad.exe", checked: true, suggestions: 3 };

test("Home says what Nitpicky is doing, in the extension's order: starting, paused, no model, no text box, an app not checked, the counts", () => {
  assert.equal(hero(null, null, now).kind, "starting");
  assert.equal(hero(s, null, now).kind, "starting", "no status yet");
  assert.equal(hero(s, { checking: "Starting", missing: [] }, now).kind, "starting", "the grammar model still loads");
  assert.equal(hero({ ...s, paused: true }, ok, now).kind, "paused");
  assert.equal(hero(s, { ...ok, missing: [["standard", "its files are missing"]] }, now).kind, "nomodel");
  // A model that isn't the chosen one being missing doesn't matter.
  assert.equal(hero(s, { ...ok, missing: [["12b", "x"]] }, now).kind, "counts");
  assert.equal(hero(s, ok, { app: null, checked: false, suggestions: 0 }).kind, "nofield");
  assert.equal(hero(s, ok, { app: "code.exe", checked: false, suggestions: 0 }).kind, "skipped");
  assert.equal(hero(s, ok, { ...now, suggestions: 0 }).kind, "clean");
  const counts = hero(s, ok, now);
  assert.deepEqual([counts.kind, counts.suggestions], ["counts", 3]);
});

test("paused beats a missing model (it explains why nothing is checked), and Resume is the paused hero's button", () => {
  const h = hero({ ...s, paused: true }, { ...ok, missing: [["standard", "x"]] }, now);
  assert.equal(h.kind, "paused");
  assert.equal(h.button, "Resume");
  assert.equal(hero(s, ok, now).button, "Pause");
});

test("the Apps row says where Nitpicky runs, in the extension's words for sites", () => {
  assert.equal(appsLine(s), "Everywhere");
  assert.equal(appsLine({ ...s, never: ["a.exe", "b.exe"], apps_on: ["c.exe"] }), "Everywhere, except 2 apps");
  assert.equal(appsLine({ ...s, never: ["a.exe"] }), "Everywhere, except 1 app");
  assert.equal(appsLine({ ...s, check_new_apps: false, apps_on: ["c.exe", "d.exe", "e.exe"] }), "Only 3 apps");
  assert.equal(appsLine({ ...s, check_new_apps: false, apps_on: ["c.exe"], never: ["c.exe"] }), "Only 0 apps", "never wins");
});

test("the rewriter's status is the model server's word for it", () => {
  assert.equal(rewriterState([["standard", "ready"], ["rewriter", "loading"]]), "loading");
  assert.equal(rewriterState([["standard", "ready"]]), null);
  assert.equal(rewriterState([]), null);
});

test("the Settings tab shows a red dot when the chosen model has no files", () => {
  assert.equal(tabAlert(s, { ...ok, missing: [["standard", "x"]] }), true);
  assert.equal(tabAlert(s, ok), false);
  assert.equal(tabAlert(null, null), false);
});

// --- the shortcut recorder (Settings, Keyboard; the setup's step 3 uses it too)
const press = (o) => { const e = { key: "k", code: "KeyK", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, prevented: false, blurred: false, ...o, preventDefault() { this.prevented = true; }, currentTarget: { blur() { e.blurred = true; } } }; return e; };

test("a shortcut field takes the keys pressed in it: modifiers in order, then the physical key", () => {
  assert.equal(recordShortcut(press({ ctrlKey: true, altKey: true })), "Ctrl+Alt+K");
  assert.equal(recordShortcut(press({ ctrlKey: true, shiftKey: true, code: "Digit7", key: "&" })), "Ctrl+Shift+7");
  assert.equal(recordShortcut(press({ metaKey: true, code: "Unidentified", key: "j" })), "Super+J");
});

test("Tab moves on, Escape leaves it, a bare modifier waits for its key", () => {
  const tab = press({ key: "Tab", code: "Tab" });
  assert.equal(recordShortcut(tab), null);
  assert.equal(tab.prevented, false, "Tab still moves focus");
  const esc = press({ key: "Escape", code: "Escape" });
  assert.equal(recordShortcut(esc), null);
  assert.ok(esc.prevented && esc.blurred, "Escape is not passed on to close the popup, and the field is left");
  assert.equal(recordShortcut(press({ key: "Control", ctrlKey: true, code: "ControlLeft" })), null);
  // Ctrl+Tab is a shortcut, not a move.
  assert.equal(recordShortcut(press({ key: "Tab", code: "Tab", ctrlKey: true })), "Ctrl+Tab");
});

test("the rewriter is one choice: Fast, Normal or Best", () => {
  assert.equal(rewriterPace({ rewriter: "2b", fast_rewrites: true }), "Fast");
  assert.equal(rewriterPace({ rewriter: "2b", fast_rewrites: false }), "Normal");
  assert.equal(rewriterPace({ rewriter: "4b", fast_rewrites: false }), "Best");
  assert.equal(rewriterPace({ rewriter: "4b", fast_rewrites: true }), "Best", "an older file's pair nobody measured");
});

test("a part that didn't start is a row with its reason, and its reason isn't said again as a notice", () => {
  const status = { ...ok, notices: ["The folder is gone.", "Ctrl+Alt+Enter is taken."], failures: [{ part: "server", why: "The folder is gone." }, { part: "grammar", why: "model.onnx isn't there" }] };
  assert.deepEqual(failureRows(status, "clean"), [{ part: "server", title: "Model server didn't start", why: "The folder is gone." }, { part: "grammar", title: "Grammar model didn't load", why: "model.onnx isn't there" }]);
  assert.deepEqual(failureRows(status, "nomodel").map((f) => f.part), ["server"], "with no model at all, the hero says so and how to add one");
  assert.deepEqual(otherNotices(status), ["Ctrl+Alt+Enter is taken."]);
  assert.deepEqual([failureRows(null, "starting"), failureRows(ok, "clean"), otherNotices(null)], [[], [], []], "an older status has no list");
});
