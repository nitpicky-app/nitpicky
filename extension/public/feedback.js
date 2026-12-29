// What the apps send to the project's own server (feedback/, a Cloudflare Worker with a D1 database; its rules are feedback/src/report.js, and
// this module holds to them). One module for both apps: the extension's service worker and the in-page script load it, the desktop's pages import it.
// Two ways anything goes: "Share suggestions to help improve Nitpicky" (off by default; when it is on, each suggestion the writer accepts or
// rejects becomes one report, sent quietly), and the writer pressing Send on a report of their own ("Report as wrong", "Report a problem").
//   mask(text)                       emails, links, @handles and numbers replaced by [email] [link] [@handle] [number]; the Worker masks again
//   sentenceAt(text, start)          the sentence a suggestion is in;  modelId(engine, variant, desk): "light", "standard", "thorough", "12b", "none"
//   report(fields)                   the masked report, or null when the server would refuse it (a field too long once masked, a shared insertion with no
//                                    words...) or when the flagged words are inside an email or link in the sentence
//   problem(fields)                  the masked problem report, or null (empty, or too long)
//   send(report, fetch)              one POST; true only for the 201; a failure is dropped (no retry, no queue)
//   remember(list, report, at)       the list "See what's been sent" shows: newest first, the last 100
//   handle(message, sender, deps)    the extension's service worker, sharing: the gates (off, a private window, a site turned off), then report, send, remember
//   sendByHand(message, sender, deps) the same for the writer's own Send (nitpicky-report, nitpicky-problem): no gate but the press itself
// "Edited by hand" is a valid outcome of a report (outcome "edited" with the writer's words in `edited`), but nothing in either app knows when a writer
// retyped flagged words, so only accepted and rejected are sent.
globalThis.NitpickyFeedback = (() => {
  const ENDPOINT = "https://nitpicky-feedback.nitpicky-app.workers.dev/report", KEPT = 100;
  const sentences = new Intl.Segmenter("en", { granularity: "sentence" });

  // One pass, the first kind that matches at a place wins: links with a scheme or www. (one can hold an @), emails (before bare domains and @handles),
  // bare domains (a known ending, lower case, so "there.Then" and "Node.js" stay), @handles, numbers: a run of digits with , . : / - inside
  // (3,000, 12.5, 10:30). Letters and digits of any script.
  const PATH = String.raw`(?:/[^\s<>"]*[^\s<>"'.,;:!?)\]}])?`;
  const KINDS = [
    ["[link]", String.raw`\b(?:[a-zA-Z][a-zA-Z0-9+.-]*://|[wW]{3}\.)[^\s<>"]*[^\s<>"'.,;:!?)\]}]`],
    ["[email]", String.raw`[\p{L}\p{N}._%+-]+@[\p{L}\p{N}-]+(?:\.[\p{L}\p{N}-]+)*`],
    ["[link]", String.raw`(?<![\p{L}\p{N}_.-])(?:[\p{L}\p{N}-]+\.)+(?:com|org|net|edu|gov|io|uk|de|fr|ca|au|info|biz|app|dev|ai|ly|tv|xyz|ru|jp|cn|nl|es|eu|ch|se|pl|nz|gg|sh|cc|site|online|tech|blog|store|shop)(?![\p{L}\p{N}-])` + PATH],
    ["[@handle]", String.raw`(?<![\p{L}\p{N}_])@[\p{L}\p{N}_]+`],
    ["[number]", String.raw`\p{Nd}(?:[\p{Nd},.:/-]*\p{Nd})?`],
  ];
  const ANY = new RegExp(KINDS.map(([, re]) => `(${re})`).join("|"), "gu");
  const mask = (text) => String(text).replace(ANY, (...m) => KINDS[m.slice(1, KINDS.length + 1).findIndex((g) => g !== undefined)][0]);
  // Where mask would hide something, as [start, end) in the text.
  const hidden = (text) => [...String(text).matchAll(ANY)].map((m) => [m.index, m.index + m[0].length]);
  // True when the words touch something mask hides anywhere in the sentence: a fix to "jonh" in jonh.smith@example.com would send a piece of it.
  function insideHidden(sentence, words) {
    const spans = words ? hidden(sentence) : [];
    for (let i = spans.length ? sentence.indexOf(words) : -1; i >= 0; i = sentence.indexOf(words, i + 1))
      if (spans.some(([a, b]) => i < b && i + words.length > a)) return true;
    return false;
  }

  const sentenceAt = (text, start) => {
    for (const part of sentences.segment(text)) if (part.index <= start && start < part.index + part.segment.length) return part.segment.trim();
    return text.trim();
  };
  // The tiers of the grammar model, as the apps name them (the desktop's grammar_model is already one).
  // desk: the desktop tier that answered the extension (NitpickyLLM.shownTier: "std", "thorough", "12b"), which wins over the extension's own choice.
  const DESK = { std: "standard", thorough: "thorough", "12b": "12b", own: "own" };
  const modelId = (engine, variant, desk) => DESK[desk] ?? (engine === "none" ? "none" : engine === "tagger-thorough" ? "thorough" : variant === "light" ? "light" : "standard");

  // The server's limits (feedback/src/report.js), checked after masking: a masked number is longer than a digit.
  const within = (v, max, min = 1) => typeof v === "string" && v.length >= min && v.length <= max;
  const fromApp = (source, version) => (source === "extension" || source === "desktop") && typeof version === "string" && /^\d+\.\d+\.\d+$/.test(version);
  const named = (model) => typeof model === "string" && /^[a-z0-9._-]{1,40}$/.test(model);
  // Masking makes a number longer. What the writer pressed Send on is cut to the server's limit (no half of an emoji at the end), not dropped.
  const cutTo = (v, max) => v.slice(0, max).replace(/[\ud800-\udbff]$/, "");
  function report({ sentence, original, suggestion, outcome, edited, rule, model, source, version }) {
    if (model === "own") return null; // the writer's own model: not ours to learn from, and its license may not allow it
    if (insideHidden(String(sentence ?? ""), String(original ?? ""))) return null;
    const reported = outcome === "reported";
    let text = String(sentence ?? "");
    // A report by hand isn't dropped for a long sentence: the part around the words goes (no half of an emoji at either end).
    if (reported && text.length > 600) {
      const at = Math.max(0, text.indexOf(original ?? ""));
      text = text.slice(Math.max(0, at - 300), at + 300).replace(/^[\udc00-\udfff]|[\ud800-\udbff]$/g, "").trim();
    }
    const r = { sentence: mask(text), original: mask(original ?? ""), suggestion: mask(suggestion ?? ""), outcome, model, source, version };
    if (outcome === "edited") r.edited = mask(edited ?? "");
    else if (reported) {
      r.sentence = cutTo(r.sentence, 1000);
      if (String(edited ?? "").trim()) r.edited = cutTo(mask(String(edited).trim()), 300);
    }
    else if (edited !== undefined) return null;
    if (typeof rule === "string" && /^[a-z0-9_-]{1,40}$/.test(rule)) r.rule = rule;
    const ok = within(r.sentence, 1000) && within(r.original, 300, reported ? 0 : 1) && within(r.suggestion, 300, 0)
      && (outcome === "accepted" || outcome === "rejected" || (outcome === "edited" && within(r.edited, 300)) || (reported && (r.edited === undefined || within(r.edited, 300))))
      && named(model) && fromApp(source, version);
    return ok ? r : null;
  }

  function problem({ problem: text, model, source, version }) {
    const typed = String(text ?? "").trim();
    const r = { problem: cutTo(mask(typed), 2000), model, source, version };
    return within(typed, 2000) && named(model) && fromApp(source, version) ? r : null;
  }

  // Fire and forget: nothing waits on it, and nothing is retried or queued.
  async function send(r, doFetch = globalThis.fetch) {
    try {
      const response = await doFetch(ENDPOINT, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(r) });
      return response.status === 201;
    } catch {
      return false;
    }
  }

  const remember = (list, r, at) => [{ ...r, at }, ...list].slice(0, KEPT);

  // One at a time: "Accept all" sends many, and each adds to the stored list.
  let chain = Promise.resolve(false);
  async function run(message, sender, { storage, fetch: doFetch, version, consent }) {
    const { sentence, original, suggestion, outcome, rule, model } = message;  // only these: a page can't make the worker send anything else
    const tab = sender?.tab;
    if (!tab || tab.incognito) return false;
    let host;
    try { const url = new URL(tab.url || sender.url); if (/^https?:$/.test(url.protocol)) host = url.hostname; } catch {}  // Firefox leaves tab.url out
    if (!host) return false;  // the setup page's practice box, a browser page
    const stored = await storage.get({ shareFeedback: false, enabled: true, siteMode: "all", paused: [], onlySites: [], sentReports: [] });
    if (!stored.shareFeedback || !stored.enabled || !globalThis.NitpickyTools?.siteAllowed(host, stored)) return false;
    if (consent && !(await consent.given())) return false;  // Firefox: its own yes too, which the writer can take back in about:addons
    const r = report({ sentence, original, suggestion, outcome, rule, model, source: "extension", version });
    if (!r || !(await send(r, doFetch))) return false;
    await storage.set({ sentReports: remember(Array.isArray(stored.sentReports) ? stored.sentReports : [], r, Date.now()) });
    return true;
  }
  const handle = (message, sender, deps) => (chain = chain.then(() => run(message, sender, deps)).catch(() => false));

  // The writer pressed Send, so there is no switch or site list to ask: that press is the yes. A private window's report goes, and nothing of it is kept.
  async function byHand(message, sender, { storage, fetch: doFetch, version, consent }) {
    // ponytail: Firefox's own permission still has to be given already (Firefox isn't offered yet); ask for it on the press if it is.
    if (consent && !(await consent.given())) return false;
    const { sentence, original, suggestion, should, rule, model } = message; // only these, as above
    const r = message.type === "nitpicky-problem"
      ? problem({ problem: message.problem, model, source: "extension", version })
      : report({ sentence, original, suggestion, outcome: "reported", edited: should, rule, model, source: "extension", version });
    if (!r || !(await send(r, doFetch))) return false;
    if (r.outcome && !sender?.tab?.incognito) {
      const { sentReports } = await storage.get({ sentReports: [] });
      await storage.set({ sentReports: remember(Array.isArray(sentReports) ? sentReports : [], r, Date.now()) });
    }
    return true;
  }
  const sendByHand = (message, sender, deps) => (chain = chain.then(() => byHand(message, sender, deps)).catch(() => false));

  return { ENDPOINT, KEPT, mask, sentenceAt, modelId, report, problem, send, remember, handle, sendByHand };
})();
