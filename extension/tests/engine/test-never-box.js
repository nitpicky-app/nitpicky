// Without a browser: "Never check this box". How a box is identified (id, name, aria-label, placeholder, else a DOM path marked
// unstable), that two boxes never share an identity, the list's skip, undo and storage round trip.   node extension/tests/engine/test-never-box.js
const assert = require("assert");
globalThis.NitpickyTools = undefined;
require("../../public/writing-tools.js");
const tools = globalThis.NitpickyTools;

// A tiny stand-in for a page: an element has a tag, attributes, an id and children; parents are filled in below.
const el = (tagName, attrs = {}, ...children) => {
  const e = { tagName: tagName.toUpperCase(), id: attrs.id || "", attrs, children, parentElement: null, getAttribute: (n) => (n in attrs ? attrs[n] : null) };
  children.forEach((c) => { c.parentElement = e; });
  return e;
};
const all = (root) => [root, ...root.children.flatMap(all)];
// The page's boxes, and how many of them have the same value for a kind (what content.js asks the real page).
const counter = (boxes) => (kind, value) => boxes.filter((b) => tools.boxValue(b, kind) === value).length;

// --- Each level of identity, in order
const withId = el("textarea", { id: "body", name: "msg", "aria-label": "Message", placeholder: "Write" });
assert.deepStrictEqual(tools.boxIdentity(withId), { kind: "id", value: "body" }, "the id comes first");
assert.deepStrictEqual(tools.boxIdentity(el("textarea", { name: "msg", "aria-label": "Message", placeholder: "Write" })), { kind: "name", value: "msg" }, "then the name");
assert.deepStrictEqual(tools.boxIdentity(el("div", { "aria-label": "Message", placeholder: "Write" })), { kind: "aria-label", value: "Message" }, "then the aria-label");
assert.deepStrictEqual(tools.boxIdentity(el("textarea", { placeholder: "Write" })), { kind: "placeholder", value: "Write" }, "then the placeholder");
assert.deepStrictEqual(tools.boxIdentity(el("textarea", { id: "  ", name: "" })), { kind: "path", value: "textarea", unstable: true }, "blank values count as none, and a lone box's path is marked unstable");

// --- A DOM path when nothing else is there
const first = el("textarea"), second = el("textarea"), note = el("div", { class: "x" });
const page = el("html", {}, el("body", {}, el("form", {}, first, second), note));
assert.deepStrictEqual(tools.boxIdentity(first), { kind: "path", value: "body>form>textarea:nth-of-type(1)", unstable: true });
assert.deepStrictEqual(tools.boxIdentity(second), { kind: "path", value: "body>form>textarea:nth-of-type(2)", unstable: true }, "two unnamed boxes get different paths");

// --- Two boxes never share an identity: a name or id used twice is skipped over, and with nothing else left a box that can't be told apart has none
const a = el("textarea", { name: "msg", placeholder: "Reply" }), b = el("textarea", { name: "msg", placeholder: "Note" });
el("body", {}, a, b);
const boxes = [a, b];
assert.deepStrictEqual(tools.boxIdentity(a, counter(boxes)), { kind: "placeholder", value: "Reply" }, "name msg is on both, so the placeholder is used");
assert.deepStrictEqual(tools.boxIdentity(b, counter(boxes)), { kind: "placeholder", value: "Note" });
const c = el("textarea", { name: "msg" }), d = el("textarea", { name: "msg" });
const twin = el("div", {}, c, d);
assert.notDeepStrictEqual(tools.boxIdentity(c, counter([c, d])), tools.boxIdentity(d, counter([c, d])), "twins with one name still differ (by path)");
assert.strictEqual(tools.boxIdentity(c, counter([c, d])).unstable, true);
assert.strictEqual(tools.boxIdentity(c, (kind) => (kind === "path" ? 2 : 2)), null, "a path two boxes share (a shadow tree) is no identity at all");

// --- The list: a stable box is skipped and its sibling is not
const site = "https://www.Example.com/mail".replace(/^https?:\/\//, "").split("/")[0];
const subject = tools.boxIdentity(el("input", { id: "subject" })), bodyBox = tools.boxIdentity(el("textarea", { id: "body" }));
let list = tools.addBox([], site, bodyBox);
assert.deepStrictEqual(list, [{ site: "example.com", kind: "id", value: "body" }], "the site is the bare host");
assert.ok(tools.boxSkipped(list, "www.example.com", bodyBox), "the box is skipped");
assert.ok(!tools.boxSkipped(list, "www.example.com", subject), "and its sibling is not");
assert.ok(!tools.boxSkipped(list, "other.com", bodyBox), "the same id on another site is another box");
assert.ok(!tools.boxSkipped(list, "mail.example.com", bodyBox), "a subdomain is not the same site for a box");
assert.ok(!tools.boxSkipped(list, "example.com", null), "a box with no identity is never taken for a listed one");
assert.ok(!tools.boxSkipped(list, "example.com", { kind: "name", value: "body" }), "the same text under another kind is another box");
assert.deepStrictEqual(tools.addBox(list, site, bodyBox), list, "twice is once");

// --- The unstable note
const path = tools.boxIdentity(first);
assert.strictEqual(tools.addBox([], site, path)[0].unstable, true, "an unstable box is stored marked");
assert.ok(tools.boxRows(tools.addBox([], site, path))[0].note, "and its row says it may not stick");
assert.strictEqual(tools.boxRows(list)[0].note, "", "a stable box's row has no note");

// --- Rows, search and undo
list = tools.addBox(tools.addBox(list, site, subject), "docs.org", tools.boxIdentity(el("div", { "aria-label": "Editor" })));
assert.deepStrictEqual(tools.boxRows(list).map((r) => r.text), ['docs.org, aria-label "Editor"', 'example.com, id "body"', 'example.com, id "subject"'], "sorted by site, then box");
assert.deepStrictEqual(tools.boxRows(list, " EDITOR ").map((r) => r.site), ["docs.org"], "search ignores case");
const undone = tools.removeBox(list, list.find((b) => b.value === "body"));
assert.ok(!tools.boxSkipped(undone, "example.com", bodyBox), "undo brings checking back");
assert.ok(tools.boxSkipped(undone, "example.com", subject), "and leaves the sibling off");

// --- Storage: what is saved reads back the same, and bad entries are dropped
const saved = JSON.parse(JSON.stringify(list));
assert.deepStrictEqual(tools.normalizeBoxes(saved), list, "a round trip through storage changes nothing");
assert.deepStrictEqual(tools.normalizeBoxes([{ site: "a.com", kind: "id", value: "x" }, { site: "a.com", kind: "id", value: "x" }, { site: "", kind: "id", value: "x" }, { site: "a.com", kind: "nope", value: "x" }, { site: "a.com", kind: "name", value: "" }, null, "x"]), [{ site: "a.com", kind: "id", value: "x" }], "repeats and bad entries go");
assert.deepStrictEqual(tools.normalizeBoxes(undefined), []);
assert.deepStrictEqual(tools.normalizeBoxes([{ site: "A.com", kind: "path", value: "body>textarea" }]), [{ site: "a.com", kind: "path", value: "body>textarea", unstable: true }], "a path is always unstable");
console.log("never-box: ok");
