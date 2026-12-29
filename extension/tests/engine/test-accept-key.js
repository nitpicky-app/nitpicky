// The accept shortcut (default Alt+Enter, changeable), the suggestion it picks, and the line a card opens at
// for a wrapped underline.   node extension/tests/engine/test-accept-key.js
const assert = require("assert");
globalThis.NitpickyTools = undefined;
require("../../public/writing-tools.js");
const t = globalThis.NitpickyTools;

// --- The setting: a saved combination, or the default. Anything that would take a plain key from the writer's typing is refused.
assert.strictEqual(t.ACCEPT_KEY, "Alt+Enter");
assert.strictEqual(t.acceptKey(undefined), "Alt+Enter", "nothing saved");
assert.strictEqual(t.acceptKey("Ctrl+Shift+K"), "Ctrl+Shift+K");
assert.strictEqual(t.acceptKey("shift+ctrl+k"), "Ctrl+Shift+K", "kept in one order, whatever the case");
assert.strictEqual(t.acceptKey("Enter"), "Alt+Enter", "no Ctrl, Alt or Super: it would swallow typing");
assert.strictEqual(t.acceptKey("Shift+K"), "Alt+Enter");
assert.strictEqual(t.acceptKey("Alt+"), "Alt+Enter", "no key");
assert.strictEqual(t.acceptKey("Ctrl+Alt"), "Alt+Enter", "only modifiers");
assert.strictEqual(t.acceptKey(42), "Alt+Enter");

// --- What the recorder in the settings saves, from a key event (the name is the physical key, as in the desktop's settings)
const ev = (o) => ({ ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, code: "", key: "", ...o });
assert.strictEqual(t.keyFromEvent(ev({ altKey: true, code: "Enter", key: "Enter" })), "Alt+Enter");
assert.strictEqual(t.keyFromEvent(ev({ ctrlKey: true, shiftKey: true, code: "KeyK", key: "K" })), "Ctrl+Shift+K");
assert.strictEqual(t.keyFromEvent(ev({ altKey: true, code: "Digit1", key: "1" })), "Alt+1");
assert.strictEqual(t.keyFromEvent(ev({ altKey: true, code: "", key: "ö" })), "Alt+Ö", "no code: the key itself");
assert.strictEqual(t.keyFromEvent(ev({ altKey: true, code: "AltLeft", key: "Alt" })), null, "a modifier alone is not a combination yet");

// --- Matching a key press against the setting
assert.ok(t.keyMatches(ev({ altKey: true, code: "Enter", key: "Enter" }), undefined), "the default");
assert.ok(!t.keyMatches(ev({ code: "Enter", key: "Enter" }), undefined), "Enter alone is typing");
assert.ok(!t.keyMatches(ev({ altKey: true, shiftKey: true, code: "Enter", key: "Enter" }), undefined), "extra modifiers don't match");
assert.ok(!t.keyMatches(ev({ altKey: true, code: "KeyJ", key: "j" }), undefined), "Alt+J is the next-card key, not this one");
assert.ok(t.keyMatches(ev({ ctrlKey: true, shiftKey: true, code: "KeyK", key: "K" }), "Ctrl+Shift+K"));
assert.ok(!t.keyMatches(ev({ altKey: true, code: "Enter", key: "Enter" }), "Ctrl+Shift+K"), "a changed setting replaces the default");

// --- Which suggestion: the one holding the cursor, else the next one after it; none when there isn't one or the cursor is unknown
const s = (start, end) => ({ start, end, replacement: "x" });
const list = [s(30, 35), s(5, 8), s(12, 12 + 3)];
assert.strictEqual(t.pickAccept(list, 6), 1, "inside");
assert.strictEqual(t.pickAccept(list, 5), 1, "at its start");
assert.strictEqual(t.pickAccept(list, 8), 1, "at its end (just typed it)");
assert.strictEqual(t.pickAccept(list, 9), 2, "between: the next one after the cursor, whatever the list's order");
assert.strictEqual(t.pickAccept(list, 0), 1);
assert.strictEqual(t.pickAccept(list, 16), 0);
assert.strictEqual(t.pickAccept(list, 36), -1, "nothing after the cursor: nothing happens");
assert.strictEqual(t.pickAccept([], 3), -1, "no suggestions");
assert.strictEqual(t.pickAccept(list, null), -1, "no cursor");

// --- A wrapped underline is one rect per line: the card opens at the line under the pointer (or the click), else the first line
const lines = [{ left: 300, right: 400, top: 10, bottom: 26 }, { left: 0, right: 60, top: 30, bottom: 46 }];
assert.strictEqual(t.lineAt(lines, 350, 15), 0);
assert.strictEqual(t.lineAt(lines, 20, 40), 1, "the second line");
assert.strictEqual(t.lineAt(lines, 999, 999), 0, "pointer elsewhere (a key open): the first line");
assert.strictEqual(t.lineAt(lines, undefined, undefined), 0);
assert.strictEqual(t.lineAt([], 1, 1), 0);

console.log("accept key: all pass");
