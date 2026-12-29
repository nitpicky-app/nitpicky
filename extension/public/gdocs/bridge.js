// Google Docs, page-world bridge. Runs in the page's own world (manifest world MAIN, at document_start), because Docs'
// text and editing are only reachable from there. It does three things:
//   1. sets window._docs_annotate_canvas_by_ext, which Docs reads early to draw its text with readable labels (see layout.js);
//   2. publishes the document's text, the cursor and whether it can be edited, in a hidden node the content script can read (a DOM node is
//      shared by both worlds; page objects are not);
//   3. on request from the content script, replaces one range of the text, by pasting into Docs' own input box. A paste is one undo step.
// Messages are JSON in a string, because a string is what crosses between the worlds without a question.
//
// The approach (Docs' annotated-text hook, a hidden node for the text, and a paste into the text-event iframe for a replacement, with the
// range checked against the text first) follows Harper's Google Docs bridge (github.com/Automattic/harper, Apache License 2.0: chrome-plugin
// googleDocsBootstrap.js and public/google-docs-bridge.js). This is our own code, and stricter: a replacement is only made when the text
// is exactly the one that was checked. It does not look for the words nearby, and it does not move the cursor to measure a position.
(() => {
  const PROTOCOL = "nitpicky-gdocs/v1";
  const NODE_ID = "nitpicky-gdocs-bridge";
  const EVENT_REQUEST = "nitpicky:gdocs:request", EVENT_RESPONSE = "nitpicky:gdocs:response", EVENT_ACTIVE = "nitpicky:gdocs:active";
  const IFRAME = ".docs-texteventtarget-iframe";
  const POLL_MS = 250, PASTE_MS = 600;
  // What Docs puts in its text for structure (the start mark, paragraph ends are \n, soft breaks, table cells): never replaced, never pasted.
  const CONTROL = /[\u0000-\u001f]/;

  // Docs' text starts with \u0003 and ends with \n, which are not the writer's.
  const clean = (raw) => { const s = String(raw ?? ""); const a = s.startsWith("\u0003") ? s.slice(1) : s; return a.endsWith("\n") ? a.slice(0, -1) : a; };
  const lead = (raw) => (String(raw ?? "").startsWith("\u0003") ? 1 : 0);
  const toRaw = (raw, n) => Math.min(String(raw).length, n + lead(raw));
  const toClean = (raw, n) => Math.max(0, n - lead(raw));
  const splitsPair = (text, i) => i > 0 && i < text.length && /[\ud800-\udbff]/.test(text[i - 1]) && /[\udc00-\udfff]/.test(text[i]);

  function endpoints(selection) {
    for (const [a, b] of [["anchor", "focus"], ["base", "extent"], ["start", "end"]]) {
      const start = Number(selection?.[a]), end = Number(selection?.[b]);
      if (Number.isFinite(start) && Number.isFinite(end)) return [start, end];
    }
    return null;
  }

  // `env` is the window (a test gives a stand-in with the same few parts).
  function createBridge(env) {
    const doc = env.document;
    let node = doc.getElementById(NODE_ID), current = null, busy = null, timer = 0, active = true;

    function ensureNode() {
      if (node) return node;
      node = doc.createElement("div");
      node.id = NODE_ID;
      node.setAttribute("aria-hidden", "true");
      node.style.display = "none";
      doc.documentElement.appendChild(node);
      return node;
    }

    const api = () => (typeof env._docs_annotate_getAnnotatedText === "function" ? () => env._docs_annotate_getAnnotatedText(env._docs_annotate_canvas_by_ext) : null);
    const inputBox = () => doc.querySelector(IFRAME)?.contentDocument?.querySelector('[contenteditable="true"]') || null;

    // Publishes text, cursor and whether the document can be edited. One read at a time: a call while one is running returns that one.
    function sync() {
      if (!active) return Promise.resolve();
      if (!busy) busy = read().finally(() => { busy = null; });
      return busy;
    }

    async function read() {
      try {
        const get = api();
        if (!get) return;
        const annotated = await get();
        if (!annotated || typeof annotated.getText !== "function") return;
        current = annotated;
        const raw = annotated.getText(), text = clean(raw), out = ensureNode(), sel = endpoints(annotated.getSelection?.()?.[0]);
        if (sel) { out.setAttribute("data-selection-start", String(toClean(raw, sel[0]))); out.setAttribute("data-selection-end", String(toClean(raw, sel[1]))); }
        else { out.removeAttribute("data-selection-start"); out.removeAttribute("data-selection-end"); }
        out.setAttribute("data-editable", inputBox() ? "1" : "0");
        if (out.textContent !== text) out.textContent = text;
      } catch {
        // the next poll tries again
      }
    }

    // One range replaced, only if the text is exactly the one the check saw. Anything else is a refusal, and nothing is touched.
    async function replaceText(request) {
      const refuse = { kind: "replaceText", applied: false };
      try {
        if (!active) return refuse;
        const get = api();
        if (!get) return refuse;
        const annotated = await get();
        if (!annotated || typeof annotated.setSelection !== "function") return refuse;
        current = annotated;
        const raw = annotated.getText(), text = clean(raw), { start, end, replacementText, expectedText, nativeSnapshot } = request;
        if (typeof replacementText !== "string" || typeof expectedText !== "string" || typeof nativeSnapshot !== "string" || nativeSnapshot !== text
          || !Number.isInteger(start) || !Number.isInteger(end) || start < 0 || end <= start || end > text.length
          || text.slice(start, end) !== expectedText || CONTROL.test(expectedText) || CONTROL.test(replacementText)
          || splitsPair(text, start) || splitsPair(text, end)) return refuse;
        const box = inputBox();
        if (!box) return refuse;

        const before = endpoints(annotated.getSelection?.()?.[0]);
        box.focus?.();
        annotated.setSelection(toRaw(raw, start), toRaw(raw, end));
        const data = new env.DataTransfer();
        data.setData("text/plain", replacementText);
        box.dispatchEvent(new env.ClipboardEvent("paste", { clipboardData: data, cancelable: true, bubbles: true }));
        // Docs may put it in a moment later. Suggesting mode keeps the old words beside the new ones: that is done too.
        const head = raw.slice(0, toRaw(raw, start)), tail = raw.slice(toRaw(raw, end)), done = head + replacementText + tail;
        const suggested = [head + expectedText + replacementText + tail, head + replacementText + expectedText + tail];
        let next = null, now = raw;
        for (const until = Date.now() + PASTE_MS; now === raw && Date.now() < until;) {
          await new Promise((resolve) => env.setTimeout(resolve, 15));
          next = await get();
          now = next ? next.getText() : raw;
        }
        const applied = now === done || suggested.includes(now);
        if (!applied && now === raw && before) try { annotated.setSelection(...before); } catch {}
        // The writer's cursor goes back where it was in their text: moved on by the change if it was after it, to its end if it was inside.
        if (now === done && before) {
          const delta = replacementText.length - (end - start);
          const put = (at) => { const n = toClean(raw, at); return toRaw(next.getText(), n >= end ? n + delta : n > start ? start + replacementText.length : n); };
          try { next.setSelection(put(before[0]), put(before[1])); } catch {}
        }
        if (applied) { current = next; sync(); }
        return { kind: "replaceText", applied };
      } catch {
        return refuse;
      }
    }

    function onRequest(event) {
      let message;
      try { message = JSON.parse(event.detail); } catch { return; }
      const kind = message?.request?.kind;
      if (!message || message.protocol !== PROTOCOL || typeof message.id !== "string" || (kind !== "replaceText" && kind !== "sync")) return;
      // "sync": the content script wants the text and cursor as they are now (a double-click's selection), not as of the last poll.
      const answer = kind === "sync" ? (async () => { if (!active) return { applied: false }; await busy; await sync(); return { applied: true }; })() : replaceText(message.request);
      answer.then((response) => {
        doc.dispatchEvent(new env.CustomEvent(EVENT_RESPONSE, { detail: JSON.stringify({ protocol: PROTOCOL, id: message.id, applied: response.applied }) }));
      });
    }

    // The content script says whether the extension and this site are on: while off, nothing of the document is read (no poll).
    function onActive(event) {
      let message;
      try { message = JSON.parse(event.detail); } catch { return; }
      if (!message || message.protocol !== PROTOCOL || typeof message.on !== "boolean" || message.on === active) return;
      active = message.on;
      env.clearInterval?.(timer);
      timer = 0;
      if (active) { sync(); timer = env.setInterval(sync, POLL_MS); }
    }

    function start() {
      // The flag Docs looks for. Any string turns it on: it is the name of who asked.
      try { env._docs_annotate_canvas_by_ext = "nitpicky"; } catch {}
      doc.addEventListener(EVENT_REQUEST, onRequest);
      doc.addEventListener(EVENT_ACTIVE, onActive);
      ensureNode();  // there from the start, so the content script's watcher has it before the first text
      sync();
      timer = env.setInterval(sync, POLL_MS);
    }

    return { start, stop: () => { env.clearInterval?.(timer); doc.removeEventListener(EVENT_REQUEST, onRequest); doc.removeEventListener(EVENT_ACTIVE, onActive); }, sync, replaceText, current: () => current };
  }

  if (typeof module !== "undefined") module.exports = { createBridge, PROTOCOL, NODE_ID, EVENT_REQUEST, EVENT_RESPONSE, EVENT_ACTIVE };
  else if (!window.__nitpickyGDocsBridge) { window.__nitpickyGDocsBridge = createBridge(window); window.__nitpickyGDocsBridge.start(); }
})();
