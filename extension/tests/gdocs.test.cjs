// Without Google Docs or a browser: reading a Docs-like page (synthetic fixture), underline rects from offsets, the card's buttons
// (Copy, and Accept only behind the gdocsAccept flag), and Accept through the page-world bridge.   node extension/tests/gdocs.test.cjs
// The DOM is linkedom, a package of WXT's own tree (it is in package-lock.json, not in package.json), with the boxes of the fixture's rects supplied.
const assert = require("assert");
const fs = require("fs");
const path = require("path");
const { parseHTML } = require("linkedom");
const pub = path.join(__dirname, "..", "public");

globalThis.NitpickyTools = undefined;
require(path.join(pub, "writing-tools.js"));
const tools = globalThis.NitpickyTools;
const L = require(path.join(pub, "gdocs", "layout.js"));
const { createBridge } = require(path.join(pub, "gdocs", "bridge.js"));
const { create: createAdapter } = require(path.join(pub, "gdocs", "adapter.js"));

const NATIVE = "Their going to the store tomorow.\nA second paragraph is fine.\nYes.\nA hidden paragraph off screen.\nYes.";

function page() {
  const { window, document } = parseHTML(`<html><body>${fs.readFileSync(path.join(__dirname, "fixtures", "gdocs-synthetic.html"), "utf8")}</body></html>`);
  for (const node of document.querySelectorAll("rect[data-r]")) {
    const [left, top, width, height] = node.getAttribute("data-r").split(",").map(Number);
    node.getBoundingClientRect = () => ({ left, top, width, height, right: left + width, bottom: top + height });
  }
  return { window, document, editor: document.querySelector(".kix-appview-editor") };
}
const near = (a, b, why) => assert.ok(Math.abs(a - b) < 0.01, `${why}: ${a} vs ${b}`);

(async () => {
  // --- Text extraction: the paragraphs that are drawn, with their offsets in the document's own text
  {
    const { editor } = page();
    const read = L.read(editor, NATIVE);
    assert.deepStrictEqual(read.paragraphs.map((p) => [p.start, p.end, p.text]), [
      [0, 33, "Their going to the store tomorow."],
      [34, 61, "A second paragraph is fine."],
    ], "the drawn paragraphs, with offsets; 'Yes.' is in the text twice, so it is not placed; the undrawn one is not there");
    assert.strictEqual(NATIVE.slice(34, 61), read.paragraphs[1].text);
    assert.deepStrictEqual(read.segments.map((s) => [s.start, s.end]), [[0, 18], [19, 33], [34, 61]]);

    // text with nothing drawn, or drawn text that is not in it, is not placed at all
    assert.strictEqual(L.read(editor, "Something else entirely.").segments.length, 0);
    assert.strictEqual(L.read(editor, "").paragraphs.length, 0);
  }

  // --- Underline rects from offsets
  {
    const { editor } = page();
    const read = L.read(editor, NATIVE);
    // "going" is 6..11 of the first run (18 chars, 180 wide): with every character the same width, 10 px each
    let [r] = L.rectsFor(read, 6, 11);
    near(r.left, 160, "left"); near(r.width, 50, "width"); near(r.top, 100, "top"); near(r.height, 16, "height"); near(r.right, 210, "right"); near(r.bottom, 116, "bottom");
    // a span across two runs is a rect in each
    const two = L.rectsFor(read, 15, 24);  // "the store": "the" ends the first run, " store" is the start of the second (100 wide, 15 chars)
    assert.strictEqual(two.length, 2);
    near(two[0].left, 250, "first run left"); near(two[0].right, 280, "first run right");
    near(two[1].left, 280 + 100 / 15, "second run: after its leading space"); near(two[1].right, 320, "second run right");
    // into the second paragraph, and a span that is not drawn
    [r] = L.rectsFor(read, 36, 42);
    near(r.top, 140, "second paragraph"); near(r.left, 100 + 260 * (2 / 27), "second paragraph left");
    assert.deepStrictEqual(L.rectsFor(read, 62, 66), [], "'Yes.' was not placed: no rect, so no underline");
    assert.deepStrictEqual(L.rectsFor(read, 70, 80), [], "off screen");
    // the font measures the text, when the page can: a wide first letter pushes the rest along (zoom doesn't matter, only the ratio)
    const wide = (font, text) => [...text].reduce((w, c) => w + (c === "T" ? 3 : 1), 0);
    [r] = L.rectsFor(read, 0, 1, wide);
    near(r.width, 180 * 3 / 20, "T is 3 of 20");
  }

  // --- The card's buttons: Copy on a Docs page; Accept only behind the flag
  assert.deepStrictEqual(tools.docsCard(true, false), { accept: false, copy: true }, "Docs, flag off: Copy and no Accept");
  assert.deepStrictEqual(tools.docsCard(true, undefined), { accept: false, copy: true }, "the flag is off unless it is true");
  assert.deepStrictEqual(tools.docsCard(true, "yes"), { accept: false, copy: true }, "only true turns it on");
  assert.deepStrictEqual(tools.docsCard(true, true), { accept: true, copy: true }, "flag on: Accept too");
  assert.deepStrictEqual(tools.docsCard(false, false), { accept: true, copy: false }, "everywhere else: Accept as before");

  // --- A rewrite of a selection as changes Docs can take: one a paragraph (a paste over a paragraph break is refused), last first so the offsets
  // before it stay right, and only the words that differ, so the formatting of the rest is kept
  {
    const from = "I goes home now.\nThis line stays.\nShe dont like it at all.", to = "I go home now.\nThis line stays.\nShe doesn't like it.";
    const edits = tools.docsEdits(from, to);
    assert.deepStrictEqual(edits.map((e) => [e.original, e.text]), [["dont like it at all.", "doesn't like it."], ["goes", "go"]]);
    let text = from;
    for (const e of edits) { assert.strictEqual(text.slice(e.start, e.end), e.original); text = text.slice(0, e.start) + e.text + text.slice(e.end); }
    assert.strictEqual(text, to);
    assert.deepStrictEqual(tools.docsEdits("a b c", "a b c"), [], "nothing to change");
    assert.strictEqual(tools.docsEdits("One.\nTwo.", "One. Two."), null, "paragraphs joined: only Copy");
    assert.strictEqual(tools.docsEdits("One.\u000bTwo.", "One.\nTwo."), null, "another kind of break: only Copy");
  }

  // --- The adapter reads the bridge's node and the layout
  function wired({ on = false, text = NATIVE, delay = 0, keepOld = false } = {}) {
    const p = page();
    const { document, window } = p;
    const node = document.getElementById("nitpicky-gdocs-bridge");
    // a stand-in for the Docs text, and for the text-event iframe it takes a paste in
    let docText = "\u0003" + text + "\n", selection = [8, 8];
    const sets = [], pastes = [], timers = [], cleared = [];
    let reads = 0;
    const annotated = {
      getText: () => { reads++; return docText; },
      getSelection: () => [{ anchor: selection[0], focus: selection[1] }],
      setSelection: (a, b) => { selection = [a, b]; sets.push([a, b]); },
    };
    const target = {
      focus() {},
      dispatchEvent(event) {
        pastes.push(event);
        const [a, b] = selection;
        const put = () => { docText = docText.slice(0, a) + (keepOld ? docText.slice(a, b) : "") + event.clipboardData.get("text/plain") + docText.slice(b); };
        if (delay) setTimeout(put, delay).unref(); else put();
        return true;
      },
    };
    Object.defineProperty(document.querySelector(".docs-texteventtarget-iframe"), "contentDocument", { value: { querySelector: () => target }, configurable: true });
    const env = {
      document, DataTransfer: class { constructor() { this.m = new Map(); } setData(k, v) { this.m.set(k, v); } get(k) { return this.m.get(k); } },
      ClipboardEvent: class { constructor(type, init) { this.type = type; Object.assign(this, init); } },
      CustomEvent: window.CustomEvent, setTimeout, clearTimeout, setInterval: (fn) => timers.push(fn), clearInterval: (id) => cleared.push(id), _docs_annotate_getAnnotatedText: async () => annotated,
    };
    const bridge = createBridge(env);
    bridge.start();
    assert.strictEqual(env._docs_annotate_canvas_by_ext, "nitpicky", "Docs is told to draw readable text");
    const adapter = createAdapter({ doc: document, win: env, acceptOn: () => on, timeoutMs: 2000 });
    return { ...p, node, bridge, adapter, sets, pastes, timers, cleared, reads: () => reads, doc: () => docText, setDoc: (t) => { docText = t; }, annotated };
  }

  {
    const w = wired();
    assert.strictEqual(w.adapter.text(), "", "nothing published yet");
    await w.bridge.sync();
    assert.strictEqual(w.node.textContent, NATIVE, "the bridge puts the text in its node, minus Docs' start mark and last newline");
    assert.strictEqual(w.adapter.text(), NATIVE);
    assert.deepStrictEqual(w.adapter.selection(), [7, 7], "the cursor, in the same offsets");
    assert.strictEqual(w.adapter.editable(), true, "the text-event iframe has an editing box");
    assert.strictEqual(w.adapter.editor(), w.editor);
    const rects = w.adapter.rects(6, 11);
    assert.strictEqual(rects.length, 1);
    near(rects[0].top, 100, "top");
    assert.deepStrictEqual(w.adapter.rects(62, 66), []);

    // Accept off (the default): nothing is sent to the page, and the text is as it was
    assert.strictEqual(await w.adapter.replace(0, 5, "There"), false);
    assert.strictEqual(w.pastes.length, 0, "no paste");
    assert.strictEqual(w.sets.length, 0, "the writer's selection is not touched");
  }

  // --- Accept on: through the bridge, one paste, nothing else touched
  {
    const w = wired({ on: true });
    await w.bridge.sync();
    assert.strictEqual(await w.adapter.replace(0, 5, "There"), true, "applied");
    assert.strictEqual(w.pastes.length, 1, "one paste, so one Ctrl+Z undoes it");
    assert.strictEqual(w.pastes[0].type, "paste");
    assert.strictEqual(w.doc(), "\u0003There going to the store tomorow.\nA second paragraph is fine.\nYes.\nA hidden paragraph off screen.\nYes.\n");
    assert.deepStrictEqual(w.sets, [[1, 6], [8, 8]], "Docs' own offsets count its start mark: the word is selected for the paste, then the writer's cursor is put back");
    // a replacement of another length moves the cursor with the text after it; one that held the cursor leaves it at its end
    const v = wired({ on: true });
    await v.bridge.sync();
    assert.strictEqual(await v.adapter.replace(0, 5, "Hey"), true);
    assert.deepStrictEqual(v.sets, [[1, 6], [6, 6]], "the cursor was 2 characters on, and the word is 2 shorter");
    const u = wired({ on: true });
    await u.bridge.sync();
    assert.strictEqual(await u.adapter.replace(5, 11, " going"), true, "the cursor (offset 7) was inside the replaced words");
    assert.deepStrictEqual(u.sets[1], [12, 12], "it goes to the end of the replacement");

    // the text has changed since the check: the old offsets could be anywhere, so nothing is pasted
    await w.bridge.sync();
    const before = w.pastes.length;
    const stale = w.adapter.text();
    w.setDoc("\u0003Hello. " + stale + "\n");
    assert.strictEqual(await w.adapter.replace(0, 5, "There"), false, "stale: the bridge says no");
    assert.strictEqual(w.pastes.length, before, "and pastes nothing");
  }
  {
    // the suggestion's own words guard the change: the text moved under it (the node is up to date, so the snapshot matches), and the words at
    // its offsets are now other ones: refused, nothing pasted. With the words it saw, it goes through.
    const w = wired({ on: true });
    await w.bridge.sync();
    w.setDoc("\u0003Hello. " + w.adapter.text() + "\n");
    await w.bridge.sync();
    assert.strictEqual(w.adapter.text().slice(0, 5), "Hello");
    assert.strictEqual(await w.adapter.replace(0, 5, "There", "Their"), false, "the suggestion was for 'Their', the text there is 'Hello'");
    assert.strictEqual(w.pastes.length, 0, "nothing pasted");
    assert.strictEqual(await w.adapter.replace(0, 5, "Hullo", "Hello"), true, "the words it saw are still there: applied");
  }
  {
    // an insertion and a deletion: Docs can only paste something over something, so a neighbouring character goes along
    const w = wired({ on: true });
    await w.bridge.sync();
    assert.strictEqual(await w.adapter.replace(5, 5, " are", ""), true, "inserted");
    assert.strictEqual(w.doc().slice(1, 20), "Their are going to ");
    await w.bridge.sync();
    assert.strictEqual(await w.adapter.replace(5, 9, "", " are"), true, "deleted");
    assert.strictEqual(w.doc(), "\u0003" + NATIVE + "\n");
    await w.bridge.sync();
    assert.strictEqual(await w.adapter.replace(0, 6, "", "Their "), true, "deleted at the very start");
    await w.bridge.sync();
    assert.strictEqual(await w.adapter.replace(0, 0, "", ""), false, "nothing for nothing");
    assert.strictEqual(await w.adapter.replace(0, 0, "Oh, ", "x"), false, "the words it saw are still checked");
  }
  {
    // Docs puts the paste in a moment later, or as a suggestion (suggesting mode keeps the old words beside the new): both count as done
    const late = wired({ on: true, delay: 120 });
    await late.bridge.sync();
    assert.strictEqual(await late.adapter.replace(0, 5, "There"), true, "late, and still seen");
    const suggesting = wired({ on: true, keepOld: true });
    await suggesting.bridge.sync();
    assert.strictEqual(await suggesting.adapter.replace(0, 5, "There"), true, "as a suggestion");
    const deaf = wired({ on: true, delay: 1e6 });
    await deaf.bridge.sync();
    assert.strictEqual(await deaf.adapter.replace(0, 5, "There"), false, "never taken: no");
  }
  {
    // the content script's applyDocsFix gives the words the check saw (lastText), not the ones read now
    const src = fs.readFileSync(path.join(pub, "content.js"), "utf8");
    const body = src.slice(src.indexOf("async function applyDocsFix"), src.indexOf("function applyFix"));
    assert.ok(/const original = lastText\.slice\(s\.start, s\.end\)/.test(body) && /docs\.replace\(s\.start, s\.end, s\.replacement, original\)/.test(body), "applyDocsFix passes the original words");
  }
  {
    // told the extension or the site is off, the bridge stops reading the document (no timer, no sync); told on again, it starts again
    const w = wired({ on: true });
    assert.strictEqual(w.timers.length, 1, "polling from the start");
    await w.bridge.sync();
    const reads = w.reads();
    w.adapter.setActive(false);
    assert.deepStrictEqual(w.cleared, [1], "the timer is stopped");
    w.setDoc("\u0003Changed text\n");
    await w.bridge.sync();
    assert.strictEqual(w.reads(), reads, "a sync while off reads nothing");
    assert.strictEqual(w.adapter.text(), NATIVE, "and publishes nothing");
    assert.strictEqual((await w.bridge.replaceText({ kind: "replaceText", start: 0, end: 5, replacementText: "There", expectedText: "Their", nativeSnapshot: NATIVE })).applied, false, "no change while off");
    w.adapter.setActive(true);
    assert.strictEqual(w.timers.length, 2, "polling again");
    await w.bridge.sync();
    assert.strictEqual(w.adapter.text(), "Changed text");
  }
  {
    // the bridge's own refusals, whatever the content script sends
    const w = wired({ on: true });
    await w.bridge.sync();
    const send = (over) => w.bridge.replaceText({ kind: "replaceText", start: 0, end: 5, replacementText: "There", expectedText: "Their", nativeSnapshot: NATIVE, ...over });
    assert.strictEqual((await send({ expectedText: "Thier" })).applied, false, "the words are not what the check saw");
    assert.strictEqual((await send({ nativeSnapshot: NATIVE + "x" })).applied, false, "the text is not the one the check saw");
    assert.strictEqual((await send({ start: 5, end: 5 })).applied, false, "empty range");
    assert.strictEqual((await send({ end: 500 })).applied, false, "past the end");
    assert.strictEqual((await send({ replacementText: "Th\nere" })).applied, false, "a replacement with a line break or other control character");
    assert.strictEqual((await send({ start: 33, end: 35, expectedText: "\nA" })).applied, false, "a range over a paragraph break");
    assert.strictEqual((await send({ replacementText: 5 })).applied, false, "not text");
    assert.strictEqual(w.pastes.length, 0, "none of them pasted anything");
    assert.strictEqual((await send({})).applied, true, "and the good one does");
  }
  {
    // a Docs without the editing box (a view-only document): not editable, and a replace is refused
    const w = wired({ on: true });
    Object.defineProperty(w.document.querySelector(".docs-texteventtarget-iframe"), "contentDocument", { value: { querySelector: () => null }, configurable: true });
    await w.bridge.sync();
    assert.strictEqual(w.adapter.editable(), false);
    assert.strictEqual(await w.adapter.replace(0, 5, "There"), false);
    assert.strictEqual(w.pastes.length, 0);
  }
  {
    // a bridge that never answers: the adapter gives up (false) rather than hang
    const { document, window } = page();
    const adapter = createAdapter({ doc: document, win: { CustomEvent: window.CustomEvent, setTimeout, clearTimeout }, acceptOn: () => true, timeoutMs: 30 });
    document.getElementById("nitpicky-gdocs-bridge").textContent = NATIVE;
    assert.strictEqual(await adapter.replace(0, 5, "There"), false);
  }

  // --- A long essay over several pages (the owner's own test text), only some pages drawn: Docs draws the pages near the screen
  const ESSAY = fs.readFileSync(path.join(__dirname, "fixtures", "gdocs-essay.txt"), "utf8").replace(/\n+$/, "");
  const wrap = (p, width = 80) => { const out = []; let line = ""; for (const w of p.split(" ")) { if (line && (line + " " + w).length > width) { out.push(line + " "); line = w; } else line = line ? line + " " + w : w; } out.push(line); return out; };
  // The lines of the essay, each as { text, paragraph }, and the pages as ranges of lines (page 1 holds the first 14, the rest are page 2).
  const LINES = ESSAY.split("\n").flatMap((p, i) => wrap(p).map((text) => ({ text, paragraph: i })));
  const PAGE_BREAK = 14;
  // One drawn page: an svg with a paragraph group for each paragraph's lines on this page. Each line is a rect, 8 px a letter, 20 px apart.
  function pageHtml(from, to, offsetTop) {
    let html = '<div class="kix-page-paginated"><svg>', open = -1, top = offsetTop;
    LINES.slice(from, to).forEach((l) => {
      if (l.paragraph !== open) { if (open >= 0) html += "</g>"; html += '<g role="paragraph">'; open = l.paragraph; }
      html += `<rect aria-label="${l.text.replace(/&/g, "&amp;").replace(/"/g, "&quot;")}" data-r="100,${top},${l.text.length * 8},16"></rect>`;
      top += 20;
    });
    return html + "</g></svg></div>";
  }
  const stub = (root) => { for (const node of root.querySelectorAll("rect[data-r]")) { const [left, top, width, height] = node.getAttribute("data-r").split(",").map(Number); node.getBoundingClientRect = () => ({ left, top, width, height, right: left + width, bottom: top + height }); } };
  const NOWDAYS = ESSAY.indexOf("Nowdays");
  assert.ok(NOWDAYS > 0);

  {
    // layout alone: page 2 not drawn: the underline for "Nowdays" waits; the text is the whole essay and page 1's words are placed
    const { document } = parseHTML(`<html><body><div class="kix-appview-editor">${pageHtml(0, PAGE_BREAK, 100)}</div></body></html>`);
    stub(document);
    const editor = document.querySelector(".kix-appview-editor");
    const first = L.read(editor, ESSAY);
    assert.deepStrictEqual(L.rectsFor(first, NOWDAYS, NOWDAYS + 7), [], "not drawn yet: no rect");
    assert.ok(L.rectsFor(first, 0, 5).length === 1, "page 1 is placed");
    // a paragraph cut by the page break: its drawn lines are placed (only the single match counts), the rest waits
    const cutAt = LINES[PAGE_BREAK - 1].paragraph, cutParagraph = ESSAY.split("\n")[cutAt];
    assert.ok(LINES[PAGE_BREAK].paragraph === cutAt, "the break falls inside a paragraph, as a test of a partly drawn one");
    const cutStart = ESSAY.indexOf(cutParagraph);
    assert.ok(L.rectsFor(first, cutStart, cutStart + 4).length === 1, "the first lines of the cut paragraph are placed");
    const lastWord = cutStart + cutParagraph.length - 5;
    assert.deepStrictEqual(L.rectsFor(first, lastWord, lastWord + 4), [], "its undrawn end waits");
    // page 2 appears
    editor.insertAdjacentHTML("beforeend", pageHtml(PAGE_BREAK, LINES.length, 700));
    stub(document);
    const second = L.read(editor, ESSAY);
    assert.strictEqual(L.rectsFor(second, NOWDAYS, NOWDAYS + 7).length >= 1, true, "drawn now: placed");
    assert.strictEqual(L.rectsFor(second, lastWord, lastWord + 4).length, 1, "and the cut paragraph's end");
  }

  {
    // the adapter: the whole text is read at once; the page drawn later raises the change signal and then has its rects, with no new text
    const { document, window } = parseHTML(`<html><body><div class="kix-appview-editor">${pageHtml(0, PAGE_BREAK, 100)}</div><div id="nitpicky-gdocs-bridge"></div></body></html>`);
    stub(document);
    document.getElementById("nitpicky-gdocs-bridge").textContent = ESSAY;
    const adapter = createAdapter({ doc: document, win: window, timeoutMs: 50, measure: undefined });
    let signals = 0;
    adapter.onChange(() => { signals++; });
    assert.strictEqual(adapter.text(), ESSAY, "the whole essay is read, drawn or not");
    assert.deepStrictEqual(adapter.rects(NOWDAYS, NOWDAYS + 7), []);
    const before = signals;
    document.querySelector(".kix-appview-editor").insertAdjacentHTML("beforeend", pageHtml(PAGE_BREAK, LINES.length, 700));
    stub(document);
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.ok(signals > before, "a page drawn later is a change the content script hears");
    assert.strictEqual(adapter.rects(NOWDAYS, NOWDAYS + 7).length >= 1, true, "its underline can be placed at once");
    adapter.dispose();
  }

  {
    // The change signal must come even if the adapter was started before Docs built its editor and the bridge its node (they come
    // later at a real page load), and if Docs builds either again (the mode changes): the text that arrives then is heard.
    const { document, window } = parseHTML("<html><body></body></html>");
    const polls = [];
    const win = { MutationObserver: window.MutationObserver, CustomEvent: window.CustomEvent, queueMicrotask: window.queueMicrotask.bind(window), setTimeout, clearTimeout, setInterval: (fn) => { polls.push(fn); return polls.length; }, clearInterval() {} };
    const adapter = createAdapter({ doc: document, win, measure: undefined });
    let signals = 0;
    adapter.onChange(() => { signals++; });
    document.body.insertAdjacentHTML("beforeend", `<div class="kix-appview-editor">${pageHtml(0, PAGE_BREAK, 100)}</div><div id="nitpicky-gdocs-bridge"></div>`);
    stub(document);
    polls.forEach((fn) => fn());  // the adapter's own look for them
    await new Promise((resolve) => setTimeout(resolve, 20));
    const base = signals;
    document.getElementById("nitpicky-gdocs-bridge").textContent = ESSAY;
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.ok(signals > base, "the text arriving in a node that did not exist at start is heard");
    const edBase = signals;
    document.querySelector(".kix-appview-editor").insertAdjacentHTML("beforeend", pageHtml(PAGE_BREAK, LINES.length, 700));
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.ok(signals > edBase, "and the page drawn later in an editor that did not exist at start");
    // Docs replaces its editor: the new one is watched too
    document.querySelector(".kix-appview-editor").remove();
    document.body.insertAdjacentHTML("beforeend", `<div class="kix-appview-editor">${pageHtml(0, PAGE_BREAK, 100)}</div>`);
    polls.forEach((fn) => fn());
    await new Promise((resolve) => setTimeout(resolve, 20));
    const swapBase = signals;
    document.querySelector(".kix-appview-editor").insertAdjacentHTML("beforeend", pageHtml(PAGE_BREAK, LINES.length, 700));
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.ok(signals > swapBase, "a replaced editor is watched again");
    adapter.dispose();
  }

  // --- The counter: the whole document and the selection, from the text and the cursor Docs gives
  {
    assert.strictEqual(tools.docsSelection("One two three.\nFour", null), null, "no cursor, no selection");
    assert.strictEqual(tools.docsSelection("One two three.\nFour", [4, 4]), null, "a cursor is not a selection");
    assert.deepStrictEqual(tools.docsSelection("One two three.\nFour", [4, 7]), { start: 4, end: 7, text: "two" });
    assert.strictEqual(tools.docsSelection("One   two", [3, 6]), null, "spaces only");
    assert.strictEqual(tools.docsSelection("abc", [2, 99]), null, "past the end: the cursor is from another text");
    assert.deepStrictEqual(tools.docsSelection("abc def", [7, 4]), { start: 4, end: 7, text: "def" }, "backwards");
    assert.strictEqual(tools.countLabel(tools.textStats(ESSAY)).startsWith(tools.textStats(ESSAY).words.toLocaleString() + " words"), true, "the whole document's count is the same label as elsewhere");
    // a double-click selects a word (Windows takes the space after it too): that is a lookup word, anything longer is not
    assert.deepStrictEqual(tools.docsWord("The Nowdays, before", [4, 11]), { start: 4, end: 11, word: "Nowdays" });
    assert.deepStrictEqual(tools.docsWord("The cat sat", [4, 8]), { start: 4, end: 7, word: "cat" }, "the space after is not part of the word");
    assert.strictEqual(tools.docsWord("The cat sat", [4, 11]), null, "two words are not a lookup");
    assert.strictEqual(tools.docsWord("The cat sat", [5, 5]), null);
    assert.strictEqual(tools.docsWord("It is 42 now", [6, 8]), null, "a number is not a word");
  }

  // --- Word lookup: Docs' keys and clicks go its own way, so a double-click is read from its selection, asked of the bridge afresh
  {
    const w = wired();
    await w.bridge.sync();
    assert.deepStrictEqual(w.adapter.selection(), [7, 7]);
    // the writer double-clicks "going": Docs selects it, and the next poll would not be here for up to 250 ms
    w.annotated.setSelection(7, 12);  // Docs' offsets count its start mark: 6..11 in the text
    assert.deepStrictEqual(w.adapter.selection(), [7, 7], "the node still has the old selection");
    assert.strictEqual(await w.adapter.refresh(), true, "asked for a fresh read, and it came");
    assert.deepStrictEqual(w.adapter.selection(), [6, 11], "now the word is selected, in the text's offsets");
    assert.strictEqual(tools.docsWord(w.adapter.text(), w.adapter.selection()).word, "going");
    // a bridge that is off or silent answers false: nothing is read
    w.adapter.setActive(false);
    assert.strictEqual(await w.adapter.refresh(), false, "off: false");
    const { document, window } = page();
    const silent = createAdapter({ doc: document, win: { CustomEvent: window.CustomEvent, setTimeout, clearTimeout }, timeoutMs: 30 });
    assert.strictEqual(await silent.refresh(), false, "no bridge: false, not a hang");
  }
  {
    // the content script's lookup reads Docs' selection and never offers to replace a word in the document (a replace there is the bridge's, behind gdocsAccept)
    const src = fs.readFileSync(path.join(pub, "content.js"), "utf8");
    assert.ok(/isDocs\(inField\)/.test(src) && /docs\.refresh\(\)/.test(src), "the double-click on Docs asks for a fresh selection");
    assert.ok(/const replaceable = \(spot\) => !!spot\.field && spot\.field === field && !isDocs\(spot\.field\);/.test(src) && /const buttons = !replaceable\(spot\) \? ""/.test(src), "no Replace on Docs");
  }

  console.log("PASS gdocs");
})().catch((error) => { console.error("FAIL", error); process.exit(1); });
