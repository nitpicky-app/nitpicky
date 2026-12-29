// The extension's routing table, gates and small text rules, without a browser.
//   node extension/tests/engine/test-dictation.js
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
require("../../public/dictation-route.js");
const R = globalThis.NitpickyDictationRoute;

// settings: what is saved is checked and completed; anything unknown falls back to the default
assert.deepStrictEqual(R.normalize(undefined), { on: false, level: "b", live: "bar", model: "cohere-nano", mic: "default", layout: "auto", fixes: "auto" });
assert.strictEqual(R.normalize({ level: "c" }).level, "b", "Polish it is gone: a saved one is Clean up");
assert.deepStrictEqual(R.normalize({ on: true, level: "a", live: "type", mic: "USB mic" }), { on: true, level: "a", live: "type", model: "cohere-nano", mic: "USB mic", layout: "auto", fixes: "auto" });
assert.strictEqual(R.normalize({ layout: "always" }).layout, "always");
assert.strictEqual(R.normalize({ fixes: "suggest" }).fixes, "suggest", "grammar fixes can be shown as suggestions");
assert.strictEqual(R.normalize({ fixes: "never" }).fixes, "auto", "an unknown choice fixes them, as before");
assert.strictEqual(R.normalize({ layout: "off" }).layout, "off");
assert.strictEqual(R.normalize({ layout: "sometimes" }).layout, "auto", "an unknown layout choice is Automatic");

// "Lay out emails" (Voice commands): Always and Off are the writer's; Automatic means a compose field (a rich-text box or a text area, not a one-line box)
// on a known mail site
const compose = { editable: true, multiline: true }, subject = { editable: false, multiline: false }, area = { editable: false, multiline: true };
for (const host of ["mail.google.com", "outlook.live.com", "outlook.office.com", "mail.yahoo.com", "app.fastmail.com", "mail.proton.me"]) assert.strictEqual(R.layoutOn("auto", host, compose), true, host);
assert.strictEqual(R.layoutOn("auto", "mail.google.com", area), true, "a text area is a compose field");
assert.strictEqual(R.layoutOn("auto", "mail.google.com", subject), false, "the subject line is a one-line box");
assert.strictEqual(R.layoutOn("auto", "example.com", compose), false);
assert.strictEqual(R.layoutOn("auto", "evilmail.google.com.example.org", compose), false);
assert.strictEqual(R.layoutOn("auto", "", compose), false);
assert.strictEqual(R.layoutOn("always", "example.com", subject), true);
assert.strictEqual(R.layoutOn("off", "mail.google.com", compose), false);
assert.deepStrictEqual(R.normalize({ on: "yes", level: "z", live: 5, model: 3, mic: "" }), R.normalize({}), "wrong kinds are ignored");

// the routing table: the desktop's route when its status says dictation.on (with a model), else the browser
const desk = (dictation) => ({ present: true, dictation });
const route = (d, level, rewriter = false) => R.route({ desk: d, level, rewriter });
assert.deepStrictEqual(route(desk({ on: true, model: "cohere-nano" }), "b"), { where: "desktop", level: "b" });
assert.deepStrictEqual(route(desk({ on: true, model: "cohere-nano" }), "a"), { where: "desktop", level: "a" });
assert.deepStrictEqual(route(desk({ on: false, model: "cohere-nano" }), "b"), { where: "browser", level: "b" }, "the desktop's Dictation off: the browser's own model");
assert.deepStrictEqual(route(desk({ on: true, model: null }), "b"), { where: "browser", level: "b" }, "on but no speech model there: the browser's");
assert.deepStrictEqual(route({ present: false }, "b"), { where: "browser", level: "b" }, "no desktop");
assert.deepStrictEqual(route(null, "a"), { where: "browser", level: "a" });
assert.deepStrictEqual(route({ present: true }, "b"), { where: "browser", level: "b" }, "an older desktop with no dictation field");
// the gates: setting on, not incognito, the site allowed, not a password field. null: allowed.
const ok = { settings: { on: true }, incognito: false, siteAllowed: true, field: { type: "textarea" } };
assert.strictEqual(R.gates(ok), null);
assert.strictEqual(R.gates({ ...ok, settings: { on: false } }), "off");
assert.strictEqual(R.gates({ ...ok, settings: undefined }), "off");
assert.strictEqual(R.gates({ ...ok, incognito: true }), "private");
assert.strictEqual(R.gates({ ...ok, siteAllowed: false }), "site");
assert.strictEqual(R.gates({ ...ok, field: { type: "password" } }), "password");
assert.strictEqual(R.gates({ ...ok, field: { type: "text", autocomplete: "current-password" } }), "password");
assert.strictEqual(R.gates({ ...ok, field: { autocomplete: "off new-password" } }), "password");
assert.strictEqual(R.gates({ ...ok, field: { type: "text", autocomplete: "off" } }), null);
assert.strictEqual(R.gates({ ...ok, settings: { on: false }, incognito: true }), "off", "the first reason is the one given");

// a space before dictated words unless the text before the caret already ends in one (or opens a line, or a bracket)
assert.strictEqual(R.spaced("Hello", "world"), " world");
assert.strictEqual(R.spaced("Hello ", "world"), "world");
assert.strictEqual(R.spaced("", "world"), "world");
assert.strictEqual(R.spaced("Hello\n", "world"), "world");
assert.strictEqual(R.spaced("(", "world"), "world");
assert.strictEqual(R.spaced("Hello", ", world"), ", world", "a comma or full stop joins the word before it");
assert.strictEqual(R.spaced("Hello", ""), "");
// and a space after them when more words follow straight on (a caret in the middle of a line)
assert.strictEqual(R.spaced("We ", "really", "cant"), "really ");
assert.strictEqual(R.spaced("We", "really", "cant"), " really ");
assert.strictEqual(R.spaced("We ", "really", " cant"), "really");
assert.strictEqual(R.spaced("We ", "really", ", but"), "really");
assert.strictEqual(R.spaced("We ", "really", ""), "really");
assert.strictEqual(R.spaced("We ", "really", "\n"), "really");
assert.strictEqual(R.joiner("cant"), " ");
assert.strictEqual(R.joiner(" cant"), "");
assert.strictEqual(R.joiner(""), "");
assert.strictEqual(R.joiner(".")," ".slice(1));

// "Show them as suggestions": the clean-up leaves the grammar to the ordinary check, at level b only
assert.strictEqual(R.fixesGrammar("b", "auto"), true);
assert.strictEqual(R.fixesGrammar("b", "suggest"), false);
assert.strictEqual(R.fixesGrammar("b", undefined), true, "an older page that doesn't say");

// what a pill message may carry from the page to the service worker is checked: only the known start options
assert.deepStrictEqual(R.startOptions({ live: "type", level: "a", extra: 1 }, R.normalize({ on: true, mic: "X" })), { live: "type", level: "a", mic: "X", model: "cohere-nano", fixes: "auto" });
assert.deepStrictEqual(R.startOptions({}, R.normalize({ on: true })), { live: "bar", level: "b", mic: "default", model: "cohere-nano", fixes: "auto" });

// A stop or cancel that reaches the service worker while a start is still opening the offscreen page is held, a cancel beats a stop, and what is
// held is given back once, when the start message has gone out
const holds = R.holds();
assert.strictEqual(holds.hold("x", "cancel"), false, "no start under way: nothing to hold");
holds.open("a", 5);
holds.open("b", 6);
assert.strictEqual(holds.hold("a", "stop"), true);
assert.strictEqual(holds.hold("a", "cancel"), true);
assert.strictEqual(holds.hold("a", "stop"), true);
assert.strictEqual(holds.close("a"), "cancel", "cancel wins over a later stop");
assert.strictEqual(holds.close("a"), null, "given back once");
assert.strictEqual(holds.hold("a", "cancel"), false, "and the start is over");
holds.holdTab(6, "cancel");  // the tab went away
assert.strictEqual(holds.close("b"), "cancel");
assert.strictEqual(holds.close("nothing"), null);

// Only a real navigation ends a dictation, not a single-page app changing its address
assert.strictEqual(R.navigated({ url: "https://a.example/next" }, "https://a.example"), false, "pushState on the same origin");
assert.strictEqual(R.navigated({ url: "https://b.example/" }, "https://a.example"), true, "another origin");
assert.strictEqual(R.navigated({ status: "loading" }, "https://a.example"), true, "a new load");
assert.strictEqual(R.navigated({ status: "loading", url: "https://a.example/x" }, "https://a.example"), true);
assert.strictEqual(R.navigated({ status: "complete" }, "https://a.example"), false);
assert.strictEqual(R.navigated({ title: "x" }, "https://a.example"), false);
assert.strictEqual(R.navigated({ url: "https://a.example/x" }, null), true, "no origin known: any address change counts");

// the model list is the shared catalog's extension entries (lib/dictation-models.json, which the desktop app also builds in): a classic script can't import JSON, so this keeps the copy equal
const catalog = JSON.parse(require("fs").readFileSync(require("path").join(PUBLIC, "..", "lib", "dictation-models.json"), "utf8")).filter((m) => m.apps.includes("extension"));
assert.deepStrictEqual(R.MODELS.map((m) => m.id), catalog.map((m) => m.id));
for (const [mine, m] of R.MODELS.map((x, i) => [x, catalog[i]])) {
  assert.deepStrictEqual(
    { name: mine.name, role: mine.role, downloadMb: mine.downloadMb, memoryGb: mine.memoryGb, licence: mine.licence, files: mine.files, secondsPer10s: mine.secondsPer10s, werClean: mine.werClean, werOther: mine.werOther },
    { name: m.name, role: m.role, downloadMb: m.downloadMb, memoryGb: m.memoryGb, licence: m.licence, files: Object.keys(m.files), secondsPer10s: m.secondsPer10s.extension, werClean: Math.round(m.werClean * 10000) / 100, werOther: Math.round(m.werOther * 10000) / 100 },
    `${mine.id} is the catalog's entry`,
  );
}

console.log("test-dictation: all passed");
