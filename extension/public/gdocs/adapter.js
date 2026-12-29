// Google Docs, the adapter to the field the content script works with. It gives content.js what a text box gives it:
// the text, the cursor, screen rects for a range, and a replace that goes through the page-world bridge (bridge.js). Reading is always on;
// replace does nothing unless gdocsAccept is on (the `acceptOn` function), so with it off the page is never written to.
//
// The shape of this (a client that talks to a page-world bridge by DOM events, and a layout that turns offsets into rects) follows Harper's
// Google Docs support (github.com/Automattic/harper, Apache License 2.0: GoogleDocsBridgeClient.ts, googleDocsAdapter.ts). Our own code.
(() => {
  const NODE_ID = "nitpicky-gdocs-bridge", PROTOCOL = "nitpicky-gdocs/v1";
  const EVENT_REQUEST = "nitpicky:gdocs:request", EVENT_RESPONSE = "nitpicky:gdocs:response", EVENT_ACTIVE = "nitpicky:gdocs:active";
  const WATCH_MS = 1000;
  const BREAK = /[\u0000-\u001f]/;  // paragraph ends and Docs' own marks: never pasted over (bridge.js CONTROL)
  const Layout = typeof module !== "undefined" ? require("./layout.js") : globalThis.NitpickyGDocsLayout;

  // A width measured by the canvas, for the run's font. Without a canvas (or a font) every character counts the same.
  function canvasMeasure(doc) {
    let ctx = null;
    try { ctx = doc.createElement("canvas").getContext("2d"); } catch {}
    return ctx ? (font, text) => { if (font) ctx.font = font; return ctx.measureText(text).width; } : undefined;
  }

  // doc: the page's document. win: what has the page's CustomEvent and timers (the window). acceptOn: whether replace may write.
  function create({ doc = document, win = window, acceptOn = () => false, timeoutMs = 2000, measure = canvasMeasure(doc) } = {}) {
    const node = () => doc.getElementById(NODE_ID);
    const editor = () => doc.querySelector(".kix-appview-editor");
    const text = () => node()?.textContent || "";
    const listeners = new Set(), pending = new Map();
    let layout = null, layoutFor = null;

    // Read afresh for each frame of work: the page's layout moves with scroll, zoom and typing.
    function current() {
      const ed = editor(), native = text();
      if (!ed || !native) return null;
      if (!layout) {
        layout = Layout.read(ed, native);
        layoutFor = native;
        (win.queueMicrotask || ((fn) => win.setTimeout(fn, 0)))(() => { layout = null; });
      }
      return layoutFor === native ? layout : null;
    }

    function onResponse(event) {
      let message;
      try { message = JSON.parse(event.detail); } catch { return; }
      const waiting = message && message.protocol === PROTOCOL && pending.get(message.id);
      if (!waiting) return;
      pending.delete(message.id);
      win.clearTimeout(waiting.timer);
      waiting.resolve(message.applied === true);
    }
    doc.addEventListener(EVENT_RESPONSE, onResponse);

    // Anything changing in the drawn page or the text in the bridge's node: the text, the cursor, scrolling, zoom, a page drawn later.
    // Docs builds its editor, and the bridge its node, after this script starts (and builds them again when its mode changes), so what is
    // watched is looked up again every WATCH_MS: a node or editor that appears later is watched from then on, and its arrival is a change.
    const Observer = win.MutationObserver || globalThis.MutationObserver;
    let watcher = null, poll = 0, watchedNode = null, watchedEditor = null;
    const changed = () => { for (const fn of listeners) fn(); };
    function attach() {
      const n = node(), ed = editor();
      if (n === watchedNode && ed === watchedEditor) return;
      watcher.disconnect();
      if (n) watcher.observe(n, { subtree: true, childList: true, characterData: true, attributes: true });
      if (ed) watcher.observe(ed, { subtree: true, childList: true, attributes: true, attributeFilter: ["style", "class", "aria-label", "x", "y", "width", "height", "transform"] });
      watchedNode = n;
      watchedEditor = ed;
      if (n || ed) changed();
    }
    function watch() {
      if (watcher || !Observer) return;
      // The blinking cursor and the selection's overlay change style all the time and mean nothing here.
      watcher = new Observer((records) => { if (!records.every((r) => r.target.closest?.(".kix-cursor, .kix-cursor-caret, .kix-selection-overlay"))) changed(); });
      attach();
      poll = win.setInterval(attach, WATCH_MS);
    }

    // True only if the bridge answered that it did it. A bridge that is off, or silent for timeoutMs, is false.
    function ask(request) {
      const id = `g${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
      return new Promise((resolve) => {
        const timer = win.setTimeout(() => { pending.delete(id); resolve(false); }, timeoutMs);
        pending.set(id, { resolve, timer });
        doc.dispatchEvent(new win.CustomEvent(EVENT_REQUEST, { detail: JSON.stringify({ protocol: PROTOCOL, id, request }) }));
      });
    }

    return {
      editor,
      text,
      // Docs is edited only where its text box exists; a document opened to read has none.
      editable: () => node()?.getAttribute("data-editable") === "1",
      selection: () => {
        const n = node(), a = Number(n?.getAttribute("data-selection-start")), b = Number(n?.getAttribute("data-selection-end"));
        return n?.hasAttribute("data-selection-start") && Number.isFinite(a) && Number.isFinite(b) ? [Math.min(a, b), Math.max(a, b)] : null;
      },
      rects(start, end) {
        const read = current();
        return read ? Layout.rectsFor(read, start, end, measure) : [];
      },
      // The extension or the site was turned off (false) or on (true): the bridge stops reading the document while off.
      setActive(on) { doc.dispatchEvent(new win.CustomEvent(EVENT_ACTIVE, { detail: JSON.stringify({ protocol: PROTOCOL, on: on === true }) })); },
      // True only if the page applied it. Off (the default), or anything doubtful: false, and nothing is sent. `original` is the words the
      // check saw at start..end: the bridge changes them only if they are still there (without it, the words read now, which guards only the offsets).
      replace(start, end, replacement, original) {
        const native = text();
        if (acceptOn() !== true || !native || !(end >= start) || start < 0 || end > native.length || (typeof original === "string" && native.slice(start, end) !== original)) return Promise.resolve(false);
        // An insertion has nothing to paste over and a deletion nothing to paste, so the character beside it goes along, unchanged.
        if (start === end || !replacement) {
          if (start === end && !replacement) return Promise.resolve(false);
          const before = [...native.slice(Math.max(0, start - 2), start)].pop(), after = [...native.slice(end, end + 2)][0];
          if (before && !BREAK.test(before)) { start -= before.length; replacement = before + replacement; }
          else if (after && !BREAK.test(after)) { end += after.length; replacement += after; }
          else return Promise.resolve(false);
        }
        return ask({ kind: "replaceText", start, end, replacementText: replacement, expectedText: native.slice(start, end), nativeSnapshot: native });
      },
      // The text and cursor as they are now, not as of the bridge's last poll (up to 250 ms ago): a double-click's selection. Resolves true when the
      // node has been updated, false when the bridge is off or silent.
      refresh: () => ask({ kind: "sync" }),
      onChange(fn) { listeners.add(fn); watch(); return () => listeners.delete(fn); },
      dispose() { doc.removeEventListener(EVENT_RESPONSE, onResponse); watcher?.disconnect(); watcher = null; win.clearInterval?.(poll); watchedNode = watchedEditor = null; listeners.clear(); },
    };
  }

  const api = { create };
  if (typeof module !== "undefined") module.exports = api;
  else { globalThis.NitpickyGDocs = api; document.dispatchEvent(new Event("nitpicky:gdocs-loaded")); }
})();
