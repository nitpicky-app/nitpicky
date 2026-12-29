// The extension's choices that need no browser, so one table of tests (test-dictation.js) holds them: the saved settings, which route a
// dictation takes, the gates, and the space before dictated words. Loaded by the content script, the service worker and the popup.
globalThis.NitpickyDictationRoute = (() => {
  // The speech models the extension offers (up to two), kept equal to the shared catalog (lib/dictation-models.json, checked by test-dictation.js): one entry for now, the bake-off's pick (runs/dictation-bakeoff.json: LibriSpeech test-clean and
  // test-other, 300 clips each, our own simple normaliser, so compare between models only). secondsPer10s: in this browser's WASM, headless Chrome on the test machine.
  const MODELS = [{
    id: "cohere-nano", name: "Cohere Transcribe 2 Nano", role: "small", roleLabel: "Small", params: "0.46B", downloadMb: 514, memoryGb: 0.87, licence: "Apache-2.0",
    werClean: 2.31, werOther: 4.42, secondsPer10s: 0.6, link: "https://huggingface.co/joeleaver/cohere-transcribe-2-nano-onnx",
    files: ["encoder.int8.onnx", "decoder.int8.onnx", "vocab.txt"],
  }];
  const DEFAULTS = { on: false, level: "b", live: "bar", model: MODELS[0].id, mic: "default", layout: "auto", fixes: "auto" };
  const LEVELS = ["a", "b"], LIVE = ["bar", "type"], LAYOUT = ["auto", "always", "off"], FIXES = ["auto", "suggest"];
  // "Lay out emails" in Automatic: the mail sites, and only their compose boxes.
  const MAIL_HOSTS = ["mail.google.com", "outlook.live.com", "outlook.office.com", "mail.yahoo.com", "app.fastmail.com", "mail.proton.me"];

  // Whether the dictation's greeting and sign-off are laid out as an email here. `field`: { editable (a rich-text box), multiline } of the box dictated into.
  const layoutOn = (setting, host, field) => (setting === "always" ? true : setting === "off" ? false : MAIL_HOSTS.includes(host) && !!(field?.editable || field?.multiline));

  // What is saved ({on, level, live, model, mic, layout, fixes}), checked and completed: a wrong kind falls back to the default.
  function normalize(saved) {
    const s = saved && typeof saved === "object" ? saved : {};
    return {
      on: s.on === true && !globalThis.NitpickyNoDictation,  // firefox.js
      level: LEVELS.includes(s.level) ? s.level : DEFAULTS.level,
      live: LIVE.includes(s.live) ? s.live : DEFAULTS.live,
      model: MODELS.some((m) => m.id === s.model) ? s.model : DEFAULTS.model,
      mic: typeof s.mic === "string" && s.mic && s.mic.length <= 200 ? s.mic : DEFAULTS.mic,
      layout: LAYOUT.includes(s.layout) ? s.layout : DEFAULTS.layout,
      fixes: FIXES.includes(s.fixes) ? s.fixes : DEFAULTS.fixes,
    };
  }

  // Whether the clean-up fixes grammar itself. With "suggest" it doesn't: the words go in with the ums and repeats gone, and the ordinary check underlines the rest.
  const fixesGrammar = (level, fixes) => !(level === "b" && fixes === "suggest");

  // The desktop's route while its status says Dictation is on there with a speech model; else this browser's own model.
  function route({ desk, level }) {
    const where = desk?.present && desk.dictation?.on === true && desk.dictation.model ? "desktop" : "browser";
    return { where, level };
  }

  // null when dictation may start here, else the first reason: "off" (the setting), "private" (a private window), "site" (turned off here), "password" (a password field).
  function gates({ settings, incognito, siteAllowed, field }) {
    if (settings?.on !== true) return "off";
    if (incognito) return "private";
    if (!siteAllowed) return "site";
    if (field?.type === "password" || /(^|\s)(current|new)-password(\s|$)/.test(field?.autocomplete || "")) return "password";
    return null;
  }

  // The space that follows dictated words when text comes straight after them (a caret in the middle of a line): none before whitespace, punctuation or the end.
  const joiner = (after) => (after && !/^[\s,.;:!?)\]}'"\u201d\u2019]/.test(after) ? " " : "");

  // The words typed between `before` (the text before the caret) and `after`: a space first unless one is there, or the line or a bracket opens, or the words start with
  // punctuation; a space last when more words follow straight on.
  function spaced(before, text, after = "") {
    if (!text) return text;
    const lead = /[\s([{"'\u201c\u2018]$/.test(before) || before === "" || /^[,.;:!?)\]}]/.test(text) ? "" : " ";
    return lead + text + joiner(after);
  }

  // Stops and cancels that reach the service worker while a start is still opening the offscreen page (no page to give them to yet): held, a cancel beats a stop,
  // and given back once, when the start message has gone out (the offscreen page then remembers them for the dictation that is starting).
  function holds() {
    const open = new Map();  // id -> { tab, held }
    const stronger = (a, b) => (a === "cancel" || b === "cancel" ? "cancel" : b);
    return {
      open: (id, tab) => open.set(id, { tab, held: null }),
      hold(id, action) {
        const h = open.get(id);
        if (!h) return false;
        h.held = stronger(h.held, action);
        return true;
      },
      holdTab(tab, action) { for (const h of open.values()) if (h.tab === tab) h.held = stronger(h.held, action); },
      close(id) { const held = open.get(id)?.held ?? null; open.delete(id); return held; },
    };
  }

  // Whether a tab's update is the page really going somewhere (a new load starts, or the address moves to another origin) rather than the same page changing its
  // address by itself (a single-page app's pushState): only the first ends a dictation. `origin`: the dictating page's, or none.
  function navigated(change, origin) {
    if (change?.status === "loading") return true;
    if (!change?.url) return false;
    try { return !origin || new URL(change.url).origin !== origin; } catch { return true; }
  }

  // The start options a page may send the service worker: the known ones only, the rest from the saved settings.
  function startOptions(asked, settings) {
    const s = normalize(settings), a = asked && typeof asked === "object" ? asked : {};
    return { live: LIVE.includes(a.live) ? a.live : s.live, level: LEVELS.includes(a.level) ? a.level : s.level, mic: s.mic, model: s.model, fixes: s.fixes };
  }

  return { MODELS, DEFAULTS, normalize, route, gates, layoutOn, spaced, joiner, startOptions, fixesGrammar, holds, navigated };
})();
