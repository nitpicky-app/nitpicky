// Finds the text field in use, underlines suggestions, and offers accept, dismiss and rewrite.
// Everything runs on this device. Through background.js, text goes to the local model server, and to Crossref
// only if the writer turned on Find sources and clicks it.
(() => {
  // Once per page. The flag covers this world; the element covers another copy in another world (the website's Try it box
  // runs the page's own copy while the installed extension runs its own), since both share the page.
  if (globalThis.__nitpickyLoaded || document.getElementById("nitpicky-root")) return;
  globalThis.__nitpickyLoaded = true;

  const engine = globalThis.NitpickyEngine, icon = globalThis.NitpickyIcons.html;
  const PAUSE_MS = 500;
  const PILL_FADE_MS = 900;
  // Hover opens a card after the pointer rests this long on an underline, and closes a hover-opened card this long after it left.
  // The desktop app's card uses the same two (desktop/win/src/hover.rs; tests/hover-timing-check.mjs fails when they differ).
  const HOVER_OPEN_MS = 400;
  const HOVER_CLOSE_MS = 300;
  const MIN_REWRITE_WORDS = 3;
  const MIC_SPACE = 36;  // the dictation mic (30 px) and its gap, left of the pill
  // The fix card's wording is ui-strings.json's (ui-strings.js: its copy for this script), shared with the desktop app's card.
  const CARD = globalThis.NitpickyStrings.card, TYPE_LABEL = CARD.types, DICT = globalThis.NitpickyStrings.dictation;
  const FIELD = 'textarea, [contenteditable=""], [contenteditable="true"], [contenteditable="plaintext-only"]';
  const MIRROR_STYLES = ["fontFamily", "fontSize", "fontWeight", "fontStyle", "letterSpacing", "wordSpacing", "lineHeight",
    "textTransform", "textIndent", "textAlign", "direction", "tabSize", "paddingTop", "paddingRight", "paddingBottom",
    "paddingLeft", "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth"];

  const STYLE = `
    /* No size of its own, so it never blocks the page; the fixed children inside still show. */
    :host { all: initial; position: fixed; top: 0; left: 0; width: 0; height: 0; z-index: 2147483647; }
    * { box-sizing: border-box; font-family: "Nitpicky UI", system-ui, -apple-system, "Segoe UI", sans-serif; }
    .icon { flex: none; width: 1.1em; height: 1.1em; }
    .primary, .secondary, .item button, .source-actions button { display: inline-flex; align-items: center; justify-content: center; gap: var(--space-1-5); }
    .close, .word-play { display: inline-grid; place-items: center; }
    .close .icon { width: 16px; height: 16px; }
    del + .icon { width: .95em; height: .95em; vertical-align: -.12em; }
    .word-play .icon { width: 14px; height: 14px; }
    /* Light and dark follow the site's background (set in applyTheme), or the Theme setting, not the system theme. The tokens of
       styles/tokens.css: the cream surface with ink type on a light site, the dark surface with a light border on a dark one.
       --accent-text is the accent where it is text, an outline or a border, so it shows on the card in both. */
    .root {
      /* Local copies of tokens.css inside the shadow root, independent of the host page. */
      --space-1: 4px; --space-1-5: 6px; --space-2: 8px; --space-3: 12px;
      --paper: #fffaf0; --ink: #1b1a17; --muted: #5a5448; --line: #ddd3c1; --hover: #e9f0ec;
      --accent: #b9d9e0; --accent-ink: #10282d; --accent-text: #1f5d6b; --fix: #c8384a; --amber: #c99a1f; --ok: #3e8f5a;
      --shadow: 0 14px 30px -12px rgba(40, 30, 10, .45); --pill-shadow: 0 4px 12px -4px rgba(40, 30, 10, .4);
      --glide: cubic-bezier(.2, .9, .3, 1); --spring: cubic-bezier(.34, 1.56, .64, 1);
      scrollbar-color: auto;  /* a page's own colour is inherited, and would switch the scrollbar rules below off */
    }
    .root.dark {
      --paper: #26231d; --ink: #f2ece0; --muted: #b3aa98; --line: #4a443a; --hover: #312d26;
      --accent: #7fb6c2; --accent-ink: #0f1f22; --accent-text: #7fb6c2; --fix: #e8687a; --amber: #e0b54a; --ok: #6ebe82;
      --shadow: 0 14px 30px -12px rgba(0, 0, 0, .8); --pill-shadow: 0 4px 12px -4px rgba(0, 0, 0, .7);
    }
    .mirror {
      position: fixed; overflow: hidden; pointer-events: none; color: transparent; border-color: transparent;
      border-style: solid; white-space: pre-wrap; overflow-wrap: break-word; margin: 0; background: none;
    }
    /* Errors wavy red, suggestions dashed amber: told apart by shape as well as colour. */
    .mirror span { font-family: inherit; }  /* the page's font, not the interface's (the * rule above): marked words must measure as they do in the box, or lines wrap elsewhere */
    .mirror .fix { text-decoration: underline wavy #c8384a 1.5px; text-underline-offset: 3px; }
    .mirror .clarity { text-decoration: underline dashed #c99a1f 2px; text-underline-offset: 3px; }
    .mirror.on-dark .fix { text-decoration-color: #e8687a; }
    .mirror.on-dark .clarity { text-decoration-color: #e0b54a; }
    /* The mirror's text is invisible, so masking a span reveals only its underline, drawing it left to right.
       The padding keeps the wavy line inside the masked area without changing the layout. */
    .mirror .appear {
      padding-bottom: 7px;
      -webkit-mask: linear-gradient(#000 0 0) left / 100% 100% no-repeat;
      mask: linear-gradient(#000 0 0) left / 100% 100% no-repeat;
      animation: underline-draw .42s cubic-bezier(.3, .7, .3, 1) backwards;
    }
    /* The green settle under an accepted fix: it fades in, and goes after about 1.5 s or as soon as the writer moves on. */
    .mirror .flash { border-radius: 3px; background: rgba(84, 160, 106, .28); animation: settle-in .18s ease-out; }
    .mirror.on-dark .flash { background: rgba(110, 190, 130, .3); }
    /* Google Docs draws its text itself, so its underlines are marks over the page (renderDocsMarks), clipped to the editor. */
    .docs-marks { position: fixed; overflow: hidden; pointer-events: none; }
    .docs-marks i { position: absolute; display: block; }
    .docs-marks .fix { height: 4px; background: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='6' height='4'%3E%3Cpath d='M0 3L1.5 1L4.5 3L6 1' fill='none' stroke='%23c8384a' stroke-width='1.2'/%3E%3C/svg%3E") repeat-x left bottom; }
    .docs-marks .clarity { height: 2px; border-bottom: 2px dashed #c99a1f; }
    .mirror .focused { border-radius: 3px; background: rgba(200, 56, 74, .22); }
    .mirror.on-dark .focused { background: rgba(232, 104, 122, .3); }
    button {
      font: inherit; cursor: pointer; border-radius: 8px;
      transition: background-color .15s ease, border-color .15s ease, color .15s ease, filter .15s ease, transform .1s ease, box-shadow .15s ease;
    }
    button:focus-visible { outline: 2px solid var(--accent-text); outline-offset: 2px; }
    /* The cards' scrollbars: the rules of styles/scrollbars.css, copied, as a shadow root takes none from the page. */
    ::-webkit-scrollbar { width: 10px; height: 10px; background: transparent; }
    ::-webkit-scrollbar-track, ::-webkit-scrollbar-corner { background: transparent; }
    ::-webkit-scrollbar-button { display: none; }
    ::-webkit-scrollbar-thumb { border: 3px solid transparent; border-radius: 999px; background: color-mix(in srgb, var(--muted) 28%, transparent) padding-box; }
    ::-webkit-scrollbar-thumb:vertical { min-height: 32px; }
    ::-webkit-scrollbar-thumb:horizontal { min-width: 32px; }
    :hover::-webkit-scrollbar-thumb { background-color: color-mix(in srgb, var(--muted) 45%, transparent); }
    ::-webkit-scrollbar-thumb:hover, ::-webkit-scrollbar-thumb:active { border-width: 2px; background-color: color-mix(in srgb, var(--muted) 70%, transparent); }
    @supports not selector(::-webkit-scrollbar) { * { scrollbar-width: thin; scrollbar-color: color-mix(in srgb, var(--muted) 45%, transparent) transparent; } }
    .card { outline: 0; }  /* tabindex -1: a press on a card's blank part keeps the interface open, instead of counting as leaving the field */
    button:active:not([disabled]) { transform: scale(.97); }
    .pill, .rewrite-button {
      position: fixed; display: flex; align-items: center; gap: var(--space-1-5); min-height: 30px; padding: calc(var(--space-1-5) / 2) var(--space-3);
      background: var(--paper); color: var(--ink); border: 1px solid var(--line); border-radius: 999px;
      box-shadow: var(--pill-shadow); font-size: 13px; font-weight: 600;
      animation: pop-in .22s var(--glide) backwards;
    }
    /* The one place the stacking order is set, least important first. Placement keeps cards clear of the pill, and on a
       tiny window where that's impossible, the pill stays on top. A definition goes above it, having just been asked for. */
    .mirror { z-index: 0; }
    .card.closing { z-index: 1; animation: none; pointer-events: none; }
    .sources-button { animation-delay: .04s; }
    .read-button { animation-delay: .12s; }
    .dash-card { z-index: 10; }
    .fix-card { z-index: 20; }
    .rewrite-card, .sources-card { z-index: 30; }
    .pill { z-index: 50; }
    .rewrite-button { z-index: 60; }
    .word-card { z-index: 70; }
    .pill:hover, .rewrite-button:hover { background: var(--hover); box-shadow: var(--shadow); }
    .logo { width: 81.3px; height: 25px; flex: none; margin-right: 2px; overflow: visible; }
    .pill-counts { display: inline-flex; align-items: center; gap: var(--space-2); font-variant-numeric: tabular-nums; }
    .pill-counts > span { display: inline-flex; align-items: center; gap: var(--space-1-5); }
    .pill-counts i { width: 7px; height: 7px; border-radius: 50%; }
    .pill-counts .fixes i { background: var(--fix); }
    .pill-counts .suggestions i { background: var(--amber); }
    .pill-counts b { display: inline-block; font-weight: 700; }
    .pill.counted .pill-text, .pill.mini .pill-counts { display: none; }
    .pill.compact .logo, .pill.mini .logo, .pill.mini .pill-text { display: none; }
    .pill-text, .pill-counts { white-space: nowrap; }  /* its width is measured where the pill was, near the window's edge: wrapped there, it was placed too far right */
    .pill-mini { display: none; }
    .pill-mini .icon { display: block; width: 16px; height: 16px; stroke-width: 3; }
    .pill.clear .pill-mini { color: var(--ok); }
    .pill.mini { min-width: 30px; justify-content: center; padding: 3px 6px; }
    .pill.mini .pill-mini { display: block; }
    .pill { transition: opacity .2s ease, background-color .15s ease, box-shadow .15s ease; }
    .pill.typing:not(:hover):not(:focus-visible):not([aria-expanded="true"]) { opacity: .4; }
    .pill.selecting { border-color: var(--accent-text); }
    .pill.attention { border-color: var(--fix); }
    .pill.rewriting { border-color: var(--accent-text); }
    .progress { height: 4px; margin: 8px 0 4px; border-radius: 2px; background: var(--line); overflow: hidden; }
    .progress i { display: block; height: 100%; border-radius: 2px; background: var(--accent-text); transition: width 1s linear; }
    .progress.unknown i { width: 30%; transition: none; animation: no-number 1.4s ease-in-out infinite alternate; }
    .link { padding: 0; background: none; color: var(--ink); border: 0; font-size: 12px; font-weight: 600; text-decoration: underline; }
    .logo-dot { fill: var(--fix); transform-box: fill-box; transform-origin: center; transition: fill .25s ease; }
    .logo-dot.dot-suggestion { fill: var(--amber); }
    .pill.clear .logo-dot { fill: var(--ok); }
    /* The nib flies over the page, not only over the pill, so it has its own contrast. It is drawn in the pill's ink (dark on a light site, light on
       a dark one) with an outline in the pill's colour, so it stands out from a page of either lightness. The stroke is in the nib's own
       units (about 2.5px for 7); the shadow is set on the logo's, about 83 to the pixel (100 / 150 is 1.2px down, 1.8px soft). */
    .logo-nib { opacity: 0; transform-box: view-box; transform-origin: 0 0; pointer-events: none; stroke: var(--paper); stroke-width: 7; stroke-linejoin: round; paint-order: stroke;
      filter: drop-shadow(0 100px 150px rgba(0, 0, 0, .55)); }
    .card {
      position: fixed; width: 320px; max-width: calc(100vw - 16px); max-height: calc(100vh - 16px); overflow: auto; padding: 14px;
      background: var(--paper); color: var(--ink); border: 1px solid var(--line); border-radius: 12px;
      box-shadow: var(--shadow); font-size: 14px; line-height: 1.45;
      transform-origin: var(--origin, top left);
      animation: card-in .2s var(--spring) backwards;
    }
    /* Only while moving between suggestions, so the card doesn't trail behind when the page scrolls. */
    .card.gliding { transition: left .2s var(--glide), top .2s var(--glide); }
    .label { display: flex; align-items: center; font-variant-numeric: tabular-nums; justify-content: space-between; color: var(--muted); font-size: 12px; font-weight: 600; }
    .change { margin: 8px 0; font-size: 16px; overflow-wrap: anywhere; }
    del { color: var(--muted); }
    ins { text-decoration: none; font-weight: 650; }
    .reason { margin: 0 0 12px; color: var(--muted); }
    .tip { margin: -6px 0 12px; color: var(--muted); font-size: 13px; }
    .actions { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-2); }
    .report-link { margin-top: 8px; padding: 0; background: none; border: 0; color: var(--muted); font-size: 12px; text-decoration: underline; cursor: pointer; }
    .report-link:hover { color: var(--ink); }
    .report-preview { margin: 8px 0 0; font-size: 13px; line-height: 1.45; overflow-wrap: anywhere; max-height: 96px; overflow: auto; }
    .report-field { display: block; margin: 8px 0; font-size: 12px; color: var(--muted); }
    .report-should { box-sizing: border-box; width: 100%; margin-top: 4px; padding: 6px 8px; border: 1px solid var(--line); border-radius: 8px; background: transparent; color: var(--ink); font: inherit; font-size: 13px; }
    .report-note { font-size: 12px; color: var(--muted); }
    .report-status:empty { display: none; }
    .primary, .secondary { min-height: 32px; padding: 5px 12px; font-size: 13px; font-weight: 600; }
    .primary { background: var(--accent); color: var(--accent-ink); border: 1px solid var(--accent); }
    .primary:hover:not([disabled]) { filter: brightness(1.06); }
    .label > span:first-child { display: inline-flex; align-items: center; gap: var(--space-1-5); }
    .label > span:first-child::before { content: ""; width: 7px; height: 7px; border-radius: 50%; background: var(--fix); }
    .fix-card.clarity .label > span:first-child::before { background: var(--amber); }
    .rewrite-card .label > span:first-child::before { background: var(--accent); }
    .secondary { background: transparent; color: var(--ink); border: 1px solid var(--line); }
    .secondary:hover { background: var(--hover); }
    .secondary[aria-pressed="true"] { border-color: var(--accent-text); color: var(--accent-text); }
    .result { margin: 10px 0; padding: 10px; border: 1px solid var(--line); border-radius: 8px; overflow-wrap: anywhere; white-space: pre-wrap; }
    .live { position: relative; max-height: 40vh; overflow: auto; }
    .todo { color: var(--muted); }
    .doing { text-decoration: underline 2px color-mix(in srgb, var(--accent-text) 55%, transparent); text-underline-offset: 4px; }
    .result mark { background: color-mix(in srgb, var(--accent-text) 24%, transparent); color: inherit; border-radius: 3px; padding: 0 1px; }
    .dash-head { display: flex; align-items: center; justify-content: space-between; }
    .dash-head strong { font-size: 15px; }
    .close { width: 28px; height: 28px; padding: 0; background: transparent; color: var(--muted); border: 0; font-size: 18px; line-height: 1; }
    .close:hover { background: var(--hover); color: var(--ink); }
    .stats { display: grid; grid-template-columns: repeat(3, 1fr); gap: 6px; margin: 0; }
    .stat { padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; color: var(--muted); font-size: 12px; }
    .stat b { display: block; font-variant-numeric: tabular-nums; color: var(--ink); font-size: 20px; line-height: 1.2; font-weight: 700; }
    .unsure { margin: var(--space-2) 0 0; text-align: center; }
    .types { margin: 0 0 12px; color: var(--muted); font-size: 12px; }
    .dash-card { display: flex; flex-direction: column; width: 372px; height: 400px; padding: 0; overflow: hidden; }
    .dash-card .dash-head { flex: none; padding: 10px 10px 2px 14px; }
    .tabs { flex: none; display: flex; gap: 2px; padding: 0 8px; border-bottom: 1px solid var(--line); }
    .tab { flex: 1 1 auto; padding: 8px 6px; margin-bottom: -1px; background: transparent; color: var(--muted); border: 0; border-bottom: 2px solid transparent; border-radius: 0; font-size: 13px; font-weight: 600; white-space: nowrap; }
    .tab:hover { color: var(--ink); }
    .tab[aria-selected="true"] { color: var(--ink); border-bottom-color: var(--accent-text); }
    .tab:focus-visible { outline-offset: -2px; }
    .count { display: inline-block; min-width: 18px; padding: 0 5px; background: var(--hover); border-radius: 9px; font-size: 11px; line-height: 18px; text-align: center; }
    .dash-body { flex: 1 1 auto; min-height: 0; padding: 12px 14px; overflow: auto; }
    .dash-foot { flex: none; display: flex; align-items: center; gap: var(--space-2); padding: calc(var(--space-1) + var(--space-1-5)) calc(var(--space-2) + var(--space-1-5)); border-top: 1px solid var(--line); }
    .scope-title { margin: 0 0 6px; color: var(--muted); font-size: 12px; font-weight: 600; }
    .stats + .scope-title { margin-top: 14px; }
    .empty { margin: 48px 16px; color: var(--muted); font-size: 14px; text-align: center; }
    .count { font-variant-numeric: tabular-nums; }
    .sources-card { width: 380px; }
    .source { padding: 9px 0; border-top: 1px solid var(--line); font-size: 13px; }
    .source-title { display: block; color: var(--ink); font-weight: 600; overflow-wrap: anywhere; }
    .source-meta { display: block; margin: 2px 0 6px; color: var(--muted); font-size: 12px; overflow-wrap: anywhere; }
    .source-actions { display: flex; gap: var(--space-2); align-items: center; }
    .source-actions a { color: var(--ink); font-size: 12px; font-weight: 600; }
    .source-actions button { min-height: 26px; padding: 2px 9px; background: transparent; color: var(--ink); border: 1px solid var(--line); font-size: 12px; font-weight: 600; }
    .source-actions button:hover { background: var(--hover); }
    .dash-card .primary, .dash-card .secondary { width: 100%; }
    .dash-body .types { margin-bottom: 8px; }
    .suggestion {
      display: block; width: 100%; padding: 8px; background: transparent; color: var(--ink); text-align: left;
      border: 0; border-top: 1px solid var(--line); border-radius: 0; font-size: 13px;
    }
    .suggestion:hover, .suggestion:focus-visible { background: var(--hover); }
    .suggestion .swap, .suggestion .why { display: block; overflow-wrap: anywhere; }
    .suggestion .why { margin-top: 2px; color: var(--muted); font-size: 12px; }
    .nothing { margin: 0; color: var(--muted); font-size: 13px; }
    h3 { margin: 14px 0 4px; color: var(--muted); font-size: 12px; font-weight: 600; }
    .item { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 34px; padding: 3px 0; border-top: 1px solid var(--line); font-size: 13px; }
    .item .text { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .item button { flex: none; min-height: 26px; padding: 2px 9px; background: transparent; color: var(--ink); border: 1px solid var(--line); font-size: 12px; font-weight: 600; }
    .item button:hover { background: var(--hover); }
    .dash-box { flex: none; padding: 0 14px 10px; }
    .report-link + .report-link { margin-left: 12px; }
  .dash-note { margin: 12px 0 0; color: var(--muted); font-size: 12px; }
    [hidden], .rewrite-button.rewrite-off, .rewrite-button:not(.extra-button)[hidden] ~ .extra-button { display: none !important; }
    .word-card { width: 360px; max-height: min(420px, calc(100vh - 16px)); }
    .word-title { display: flex; align-items: center; gap: 8px; min-width: 0; }
    .word-title strong { font-size: 18px; overflow-wrap: anywhere; }
    .word-phonetic { color: var(--muted); font-size: 13px; }
    .word-play { flex: none; width: 26px; height: 26px; padding: 0; background: transparent; color: var(--ink); border: 1px solid var(--line); border-radius: 50%; font-size: 11px; line-height: 1; }
    .word-play:hover { background: var(--hover); }
    .word-part { margin: 12px 0 2px; color: var(--muted); font-size: 12px; font-style: italic; }
    .word-card ol { margin: 0; padding-left: 20px; font-size: 13px; }
    .word-card li + li { margin-top: 4px; }
    .word-slang { padding: 0 6px; background: var(--hover); border-radius: 999px; color: var(--muted); font-size: 11px; font-weight: 600; }
    .word-example { display: block; color: var(--muted); font-style: italic; }
    .word-related { margin: 8px 0 0; font-size: 12px; }
    .word-related > b { display: block; margin-bottom: 4px; font-weight: 650; }
    .word-sense { margin: 6px 0 3px; color: var(--muted); font-size: 11px; }
    .word-chips { display: flex; flex-wrap: wrap; gap: 4px; }
    .word-chip { padding: 2px 9px; background: var(--hover); color: var(--ink); border: 1px solid transparent; border-radius: 999px; font-size: 12px; cursor: pointer; }
    .word-chip:hover { border-color: var(--accent-text); }
    .word-back { display: inline-flex; align-items: center; gap: 2px; margin: 0 0 6px -4px; padding: 2px 6px 2px 0; background: transparent; color: var(--muted); border: 0; border-radius: 6px; font-size: 12px; cursor: pointer; }
    .word-back:hover { color: var(--ink); }
    .word-back .icon { width: 14px; height: 14px; }
    .word-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 12px; }
    .word-credit { margin: 12px 0 0; color: var(--muted); font-size: 11px; }
    .word-credit a { color: inherit; }
    .problems { margin: 0 0 12px; padding: 8px 10px 8px 26px; border: 1px solid var(--fix); border-radius: 8px; color: var(--ink); font-size: 13px; }
    /* Dictation: a round mic beside the pill (the pill's own look), and while listening the pill itself widens to the wave, the clock and, with "In the bar", two lines
       of live words (settled solid, the ones still being guessed lighter, 62% ink: 55% is under 4.5:1). The words' box has a fixed height, so nothing jumps as they grow. */
    .mic-button {
      position: fixed; z-index: 49; display: grid; place-items: center; width: 30px; height: 30px; padding: 0; background: var(--paper); color: var(--ink);
      border: 1px solid var(--line); border-radius: 50%; box-shadow: var(--pill-shadow); animation: pop-in .22s var(--glide) backwards;
      transition: opacity .2s ease, background-color .15s ease, box-shadow .15s ease, transform .1s ease;
    }
    .mic-button:hover { background: var(--hover); box-shadow: var(--shadow); }
    .mic-button .icon { width: 16px; height: 16px; }
    .mic-button.typing:not(:hover):not(:focus-visible) { opacity: .4; }
    .pill-dictation { display: none; flex: 1 1 auto; align-items: center; gap: 10px; min-width: 0; }
    /* The Undo of a voice command's note: "Deleted 'and see you soon' · Undo". The whole pill is the button; this part only says so. */
    .pill-undo, .pill-fix { display: none; flex: none; font-weight: 600; text-decoration: underline; text-underline-offset: 2px; white-space: pre; }
    .pill.undoable .pill-undo, .pill.fixable .pill-fix { display: inline; }
    .pill.dictating .pill-undo, .pill.mini .pill-undo, .pill.dictating .pill-fix, .pill.mini .pill-fix { display: none; }
    .pill.dictating { border-color: var(--fix); opacity: 1 !important; }
    .pill.dictating .logo, .pill.dictating .pill-text, .pill.dictating .pill-counts, .pill.dictating .pill-mini { display: none; }
    .pill.dictating .pill-dictation { display: flex; }
    .dict-rec { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--fix); animation: rec-pulse 1.6s ease-in-out infinite; }
    .dict-wave { display: flex; align-items: center; gap: 2px; height: 20px; flex: none; }
    .pill.starting:not(.still) .dict-wave { animation: mic-start .7s ease-in-out infinite alternate; }
    @keyframes mic-start { from { opacity: .35; } to { opacity: 1; } }
    .dict-wave i { width: 3px; height: 4px; border-radius: 2px; background: var(--ink); opacity: .88; }
    .pill.dictating.still .dict-wave, .pill.dictating:not(.still) .dict-rec { display: none; }
    .dict-pen { display: none; flex: none; animation: pen-bob 1.1s ease-in-out infinite; }
    .dict-pen .icon { width: 16px; height: 16px; }
    .pill.dictating.writing .dict-wave, .pill.dictating.writing .dict-rec, .pill.dictating.writing .dict-clock, .pill.dictating.writing .dict-stop { display: none; }
    .pill.dictating.writing .dict-pen { display: block; }
    .dict-clock { min-width: 2.3em; font-variant-numeric: tabular-nums; }
    .dict-stop { flex: none; display: grid; place-items: center; width: 22px; height: 22px; background: var(--hover); border: 1px solid var(--line); border-radius: 50%; }
    .dict-stop i { width: 8px; height: 8px; border-radius: 2px; background: var(--ink); }
    .dict-words { display: none; flex: 1 1 auto; min-width: 0; height: 36px; overflow: hidden; text-align: left; font: 500 13px/18px "Nitpicky UI", system-ui, sans-serif; }
    .dict-words.scrolled { -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 45%); mask-image: linear-gradient(to bottom, transparent 0, #000 45%); }
    .dict-words p { flex: none; margin: auto 0; overflow-wrap: anywhere; transition: transform .16s ease-out; }
    .dict-words .guess { opacity: .62; }
    .dict-words .quiet { color: var(--muted); }
    .pill.dictating.words { width: min(340px, calc(100vw - 24px)); height: 58px; padding: 6px 8px 6px 14px; border-radius: 22px; }
    .pill.dictating.words .dict-words { display: flex; flex-direction: column; }  /* one line sits in the middle; more start at the top, for renderDictation to lift */
    @keyframes no-number { from { transform: translateX(-20%); } to { transform: translateX(255%); } }
    @keyframes rec-pulse { 50% { opacity: .35; } }
    @keyframes pen-bob { 50% { transform: translate(2px, -2px) rotate(8deg); } }
    @keyframes card-in { from { opacity: 0; transform: scale(.6); } }
    @keyframes pop-in { from { opacity: 0; transform: scale(.85); } }
    @keyframes underline-draw { from { -webkit-mask-size: 0% 100%; mask-size: 0% 100%; } }
    @keyframes settle-in { from { background-color: transparent; } }
    /* The Read aloud icons (icons.js voiceHtml), the same in the extension and the desktop app. Loading: the speaker's arcs warm up one after the other.
       Speaking: five bars rise and fall out of step. Under a hover or keyboard focus a stop square replaces them. Only transforms and opacity move, only
       while a reading is loading or speaking, and under reduced motion they hold still (arcs faint, bars at their drawn heights). */
    .voice-icon .arc, .voice-icon .bar { transform-box: fill-box; transform-origin: center; }
    .voice-icon .face, .voice-icon .stop { transition: opacity .12s ease-out; }
    .voice-icon .stop { opacity: 0; }
    :is(button, [role="button"]):is(:hover, :focus-visible) .voice-icon .face { opacity: .28; }
    :is(button, [role="button"]):is(:hover, :focus-visible) .voice-icon .stop { opacity: 1; }
    .voice-loading .arc { opacity: .35; animation: voice-warm 1.2s ease-in-out infinite; }
    .voice-loading .a2 { animation-delay: .25s; }
    .voice-speaking .bar { animation: voice-bar .8s ease-in-out infinite alternate; }
    .voice-speaking .b2 { animation-duration: .65s; animation-delay: -.2s; }
    .voice-speaking .b3 { animation-duration: .9s; animation-delay: -.5s; }
    .voice-speaking .b4 { animation-duration: .7s; animation-delay: -.35s; }
    .voice-speaking .b5 { animation-duration: .85s; animation-delay: -.1s; }
    @keyframes voice-warm { 50% { opacity: 1; } }
    @keyframes voice-bar { from { transform: scaleY(.4); } to { transform: scaleY(1); } }
    @media (prefers-reduced-motion: reduce) {
      .voice-icon .arc, .voice-icon .bar { animation: none !important; }
      .voice-icon .face, .voice-icon .stop { transition: none !important; }
    }
    .pill-voice { display: none; }
    .pill.voicing .pill-voice { display: inline-flex; }
    .pill.voicing .logo { display: none; }
    .pill-voice .icon { width: 16px; height: 16px; }
    @media (prefers-reduced-motion: reduce) {
      *, .card, .pill, .mic-button, .rewrite-button, .mirror .appear, .mirror .flash { animation: none !important; transition: none !important; }
    }
  `;

  // The Nitpicky wordmark (Fraunces, the same outlines as icons/wordmark.svg), its i-dots red then amber, with a nib that dots
  // them again when the pill is clicked. tools/logo.py rewrites the lines between the markers.
  /* logo:start */
  const LOGO_VIEW = "-11 -1537 7145 2068";
  const LOGO_LETTERS = "M441.6 -830.6V-233.6Q441.6 -187.4 447 -168.8Q452.4 -150.2 468 -140.4L488.2 -130Q519.4 -106 519.4 -68.4Q519.4 0 454.6 0H113Q79.6 0 60.3 -18.1Q41 -36.2 41 -68.4Q41 -93.4 51.2 -109.5Q61.4 -125.6 81 -139.6L99.6 -148.4Q114.4 -156.6 121 -173.2Q127.6 -189.8 127.6 -233.6V-592.2Q127.6 -628 119.9 -642.7Q112.2 -657.4 94.4 -666.2L70.2 -671Q47.8 -683.8 38.5 -697.8Q29.2 -711.8 29.2 -733.4Q29.2 -758.2 44 -776.2Q58.8 -794.2 96.4 -809.4L258.6 -873.4Q303.6 -891.4 328.9 -897.8Q354.2 -904.2 375.8 -904.2Q408.4 -904.2 425 -883.9Q441.6 -863.6 441.6 -830.6Z M412.4 -585.6 353.8 -656.4 393.4 -697.2Q503.8 -811.6 587.4 -859.2Q671 -906.8 752.4 -906.8Q859.4 -906.8 910.4 -843.5Q961.4 -780.2 973.8 -667.6L1023.6 -233.6Q1028.4 -190.6 1033 -174Q1037.6 -157.4 1051.6 -148.4L1070.2 -139.6Q1089 -124.8 1100 -109.1Q1111 -93.4 1111 -68.4Q1111 -36.2 1091.7 -18.1Q1072.4 0 1039 0H695Q630.2 0 630.2 -68.4Q630.2 -107.6 662.2 -130L682.4 -140.4Q698 -150.2 705.8 -167.2Q713.6 -184.2 708.8 -225.6L668 -547Q659.8 -611.8 637.1 -644Q614.4 -676.2 566.8 -676.2Q537.4 -676.2 507.3 -661.7Q477.2 -647.2 442.6 -614.2Z M1595.6 -830.6V-233.6Q1595.6 -190.6 1602.2 -174Q1608.8 -157.4 1623.6 -148.4L1642.2 -139.6Q1661 -126.4 1671.6 -109.9Q1682.2 -93.4 1682.2 -68.4Q1682.2 -36.2 1662.9 -18.1Q1643.6 0 1610.2 0H1267Q1232.8 0 1213.9 -18.1Q1195 -36.2 1195 -68.4Q1195 -93.4 1205.2 -109.9Q1215.4 -126.4 1235 -139.6L1253.6 -148.4Q1268.4 -157.4 1275 -174Q1281.6 -190.6 1281.6 -233.6V-592.2Q1281.6 -628 1273.9 -642.7Q1266.2 -657.4 1248.4 -666.2L1224.2 -671Q1201.8 -683.8 1192.5 -697.8Q1183.2 -711.8 1183.2 -733.4Q1183.2 -758.2 1198 -776.2Q1212.8 -794.2 1250.4 -809.4L1412.6 -873.4Q1457.6 -891.4 1482.9 -897.8Q1508.2 -904.2 1529.8 -904.2Q1562.4 -904.2 1579 -883.9Q1595.6 -863.6 1595.6 -830.6Z M1769.6 -728.4 1740.4 -737.8Q1714.6 -749.4 1707.4 -768Q1700.2 -786.6 1700.2 -812.2Q1700.2 -844.8 1722.8 -865.8Q1745.4 -886.8 1781.2 -886.8H1810.6Q1826.4 -886.8 1840.7 -898.7Q1855 -910.6 1878 -944.4L1943.6 -1049.6Q1969.6 -1085.2 1996.3 -1103.7Q2023 -1122.2 2052 -1122.2Q2083.2 -1122.2 2101.7 -1102.5Q2120.2 -1082.8 2120.2 -1041.8V-329.4Q2120.2 -269.8 2141.1 -240.8Q2162 -211.8 2205.6 -211.8Q2232 -211.8 2250.9 -223.2Q2269.8 -234.6 2284.4 -249.5Q2299 -264.4 2312.4 -275.8Q2325.8 -287.2 2340 -287.2Q2356 -287.2 2364.5 -273.7Q2373 -260.2 2373 -227.6Q2373 -163.8 2334.9 -107.2Q2296.8 -50.6 2231.7 -15.3Q2166.6 20 2084.2 20Q1945.4 20 1875.8 -50.9Q1806.2 -121.8 1806.2 -275.2V-652.4Q1806.2 -683.8 1800.4 -700.7Q1794.6 -717.6 1769.6 -728.4Z M2006.8 -726.2V-886.8H2306.8Q2341.6 -886.8 2360.3 -871.4Q2379 -856 2379 -827Q2379 -784.2 2343.2 -755.2Q2307.4 -726.2 2225.6 -726.2Z M2846.6 -830.6V-739.2L2860.2 -708V233.4Q2860.2 277.2 2866.7 293.6Q2873.2 310 2888.2 318.6L2913.8 327.4Q2932.6 341.2 2943.2 357.4Q2953.8 373.6 2953.8 398.6Q2953.8 430 2934.5 448.5Q2915.2 467 2881.8 467H2531.6Q2498.2 467 2478.9 448.9Q2459.6 430.8 2459.6 398.6Q2459.6 373.6 2470.2 357.9Q2480.8 342.2 2499.6 327.4L2518.2 318.6Q2533 310.4 2539.6 293.8Q2546.2 277.2 2546.2 233.4V-592.2Q2546.2 -628 2538.5 -642.7Q2530.8 -657.4 2513 -666.2L2488.8 -671Q2466.4 -683.8 2457.1 -697.8Q2447.8 -711.8 2447.8 -733.4Q2447.8 -758.2 2462.6 -775.8Q2477.4 -793.4 2515 -809.4L2656.4 -869.4Q2702.2 -889 2730.3 -896.6Q2758.4 -904.2 2779.2 -904.2Q2812.6 -904.2 2829.6 -883.9Q2846.6 -863.6 2846.6 -830.6Z M2802 -572.8 2748.2 -643Q2819.4 -766.6 2912.4 -836.7Q3005.4 -906.8 3126 -906.8Q3229.6 -906.8 3307.9 -853.1Q3386.2 -799.4 3430.2 -701.1Q3474.2 -602.8 3474.2 -467.6Q3474.2 -310.4 3419.3 -200.2Q3364.4 -90 3268.3 -32.6Q3172.2 24.8 3046.8 24.8Q2942.4 24.8 2863.7 -24.6Q2785 -74 2729.8 -168.8L2814 -278.2Q2850.6 -206.2 2892.7 -176.8Q2934.8 -147.4 2985.2 -147.4Q3033 -147.4 3070.1 -180.3Q3107.2 -213.2 3128.6 -276.6Q3150 -340 3150 -431Q3150 -526.4 3127.5 -588.4Q3105 -650.4 3066.3 -681.3Q3027.6 -712.2 2977 -712.2Q2923.2 -712.2 2879 -678.3Q2834.8 -644.4 2802 -572.8Z M3958.6 -830.6V-233.6Q3958.6 -190.6 3965.2 -174Q3971.8 -157.4 3986.6 -148.4L4005.2 -139.6Q4024 -126.4 4034.6 -109.9Q4045.2 -93.4 4045.2 -68.4Q4045.2 -36.2 4025.9 -18.1Q4006.6 0 3973.2 0H3630Q3595.8 0 3576.9 -18.1Q3558 -36.2 3558 -68.4Q3558 -93.4 3568.2 -109.9Q3578.4 -126.4 3598 -139.6L3616.6 -148.4Q3631.4 -157.4 3638 -174Q3644.6 -190.6 3644.6 -233.6V-592.2Q3644.6 -628 3636.9 -642.7Q3629.2 -657.4 3611.4 -666.2L3587.2 -671Q3564.8 -683.8 3555.5 -697.8Q3546.2 -711.8 3546.2 -733.4Q3546.2 -758.2 3561 -776.2Q3575.8 -794.2 3613.4 -809.4L3775.6 -873.4Q3820.6 -891.4 3845.9 -897.8Q3871.2 -904.2 3892.8 -904.2Q3925.4 -904.2 3942 -883.9Q3958.6 -863.6 3958.6 -830.6Z M4923.8 -641Q4923.8 -567 4881 -525.9Q4838.2 -484.8 4768.2 -484.8Q4696.2 -484.8 4661 -524.9Q4625.8 -565 4625.8 -629V-657.4Q4625.8 -701 4601.7 -724.9Q4577.6 -748.8 4531.4 -748.8Q4487 -748.8 4451.3 -723.4Q4415.6 -698 4395 -649.1Q4374.4 -600.2 4374.4 -529.4Q4374.4 -427.4 4409.5 -358.2Q4444.6 -289 4504.3 -254.3Q4564 -219.6 4638 -219.6Q4708.4 -219.6 4754.1 -241.8Q4799.8 -264 4833.8 -303.8Q4856.8 -324.8 4869.6 -330.7Q4882.4 -336.6 4894.6 -336.6Q4910.4 -336.6 4920.6 -323.7Q4930.8 -310.8 4930.4 -282.8Q4928.2 -202.2 4880.1 -133.4Q4832 -64.6 4745.5 -22.3Q4659 20 4542 20Q4414.8 20 4313.9 -36Q4213 -92 4155.2 -194.3Q4097.4 -296.6 4097.4 -435.2Q4097.4 -568.2 4153.8 -675Q4210.2 -781.8 4314.2 -844.3Q4418.2 -906.8 4559.6 -906.8Q4672.4 -906.8 4754 -870.2Q4835.6 -833.6 4879.7 -773Q4923.8 -712.4 4923.8 -641Z M5060.6 0Q5027.2 0 5007.9 -18.1Q4988.6 -36.2 4988.6 -68.4Q4988.6 -93.4 4998.8 -109.5Q5009 -125.6 5028.6 -139.6L5047.2 -148.4Q5062 -156.6 5068.6 -173.2Q5075.2 -189.8 5075.2 -233.6V-1185.2Q5075.2 -1221 5067.5 -1235.7Q5059.8 -1250.4 5042 -1259.2L5017.8 -1264Q4995.4 -1276.8 4986.1 -1290.8Q4976.8 -1304.8 4976.8 -1326.4Q4976.8 -1351.2 4991.6 -1369.2Q5006.4 -1387.2 5044 -1402.4L5206.2 -1466.4Q5251.2 -1484.4 5276.5 -1490.8Q5301.8 -1497.2 5323.4 -1497.2Q5356 -1497.2 5372.6 -1476.9Q5389.2 -1456.6 5389.2 -1423.6V-233.6Q5389.2 -187.4 5394.6 -168.8Q5400 -150.2 5415.6 -140.4L5435.8 -130Q5467 -106 5467 -68.4Q5467 0 5402.2 0Z M5291.2 -430.2 5616.2 -700Q5630.4 -711.8 5629.9 -723.4Q5629.4 -735 5614.2 -744.6L5590.2 -756.8Q5574.4 -768.4 5567.8 -782.5Q5561.2 -796.6 5561.2 -816Q5561.2 -849 5581.7 -867.9Q5602.2 -886.8 5638.8 -886.8H5935.8Q5969.2 -886.8 5988.5 -868.7Q6007.8 -850.6 6007.8 -818.4Q6007.8 -787.8 5987.6 -762.5Q5967.4 -737.2 5908.2 -729.4Q5874.4 -724.8 5848.6 -713.2Q5822.8 -701.6 5782 -668L5337.2 -302.8Z M5645 -651.6 5926.2 -213.4Q5943 -188.2 5956.5 -174.4Q5970 -160.6 5988 -148.4Q6020.4 -123.6 6031.4 -105.5Q6042.4 -87.4 6042.4 -64.4Q6042.4 -34.6 6023.1 -17.3Q6003.8 0 5970.4 0H5602.2Q5573.6 0 5555.5 -18.5Q5537.4 -37 5537.4 -68.4Q5537.4 -87 5543.6 -99.9Q5549.8 -112.8 5563.8 -124.4L5584 -135.6Q5602.8 -148 5600.3 -166.1Q5597.8 -184.2 5573 -223.2L5412.8 -474.4Z M6724.8 -162 6531 141.4 6181.6 -664.6Q6166.6 -699.6 6156.4 -714Q6146.2 -728.4 6121 -743.2Q6100.4 -760 6092.6 -774.3Q6084.8 -788.6 6084.8 -810.2Q6084.8 -845.8 6104.3 -866.3Q6123.8 -886.8 6156.8 -886.8H6562.4Q6594 -886.8 6611.5 -868.7Q6629 -850.6 6629 -818.2Q6629 -792.8 6616.5 -778.8Q6604 -764.8 6580.8 -750.4L6560 -739.8Q6536.6 -727 6529.3 -700.5Q6522 -674 6538.8 -632.4Z M6480.8 222 6555.2 40.2 6627.8 -112.8 6821.4 -633.6Q6835.6 -671.6 6830.7 -697.9Q6825.8 -724.2 6796.4 -740.6L6774 -750.4Q6750.4 -764.6 6740.9 -778.5Q6731.4 -792.4 6731.4 -818.2Q6731.4 -850.4 6750.6 -868.6Q6769.8 -886.8 6803.4 -886.8H7021.6Q7054.8 -886.8 7074.6 -868.7Q7094.4 -850.6 7094.4 -818.2Q7094.4 -796.6 7085.8 -781.9Q7077.2 -767.2 7055 -749.6Q7028.6 -732.4 7014.4 -710.8Q7000.2 -689.2 6973.2 -624L6640.2 199.6Q6597 306.6 6551.8 370.3Q6506.6 434 6450.8 462.4Q6395 490.8 6319 490.8Q6199.2 490.8 6130.2 420.8Q6061.2 350.8 6061.2 242.4Q6061.2 175.2 6093.3 135.5Q6125.4 95.8 6185.2 95.8Q6225 95.8 6252.9 116.3Q6280.8 136.8 6309.6 203.6L6329.6 251Q6343.2 287.2 6357.5 300.1Q6371.8 313 6394 313Q6411.2 313 6426.1 304.2Q6441 295.4 6454.5 275Q6468 254.6 6480.8 222Z";
  const LOGO_DOTS = ["M1432.2 -957.4Q1345.8 -957.4 1295.5 -1004.9Q1245.2 -1052.4 1245.2 -1132.2Q1245.2 -1212.2 1295.5 -1259.7Q1345.8 -1307.2 1432.2 -1307.2Q1518.6 -1307.2 1568.9 -1259.8Q1619.2 -1212.4 1619.2 -1132.4Q1619.2 -1052.4 1568.9 -1004.9Q1518.6 -957.4 1432.2 -957.4Z", "M3795.2 -957.4Q3708.8 -957.4 3658.5 -1004.9Q3608.2 -1052.4 3608.2 -1132.2Q3608.2 -1212.2 3658.5 -1259.7Q3708.8 -1307.2 3795.2 -1307.2Q3881.6 -1307.2 3931.9 -1259.8Q3982.2 -1212.4 3982.2 -1132.4Q3982.2 -1052.4 3931.9 -1004.9Q3881.6 -957.4 3795.2 -957.4Z"];
  /* logo:end */
  // The nib was drawn for a logo 62.5 units tall; this scales it, and how it moves, to the wordmark's units.
  const LOGO_UNIT = Number(LOGO_VIEW.split(" ")[3]) / 62.5;
  const LOGO = `<svg class="logo" viewBox="${LOGO_VIEW}" aria-hidden="true">
    <path fill="currentColor" d="${LOGO_LETTERS}"/>
    <path class="logo-dot dot-error" d="${LOGO_DOTS[0]}"/>
    <path class="logo-dot dot-suggestion" d="${LOGO_DOTS[1]}"/>
    <g class="logo-nib"><g transform="rotate(40) scale(${(0.95 * LOGO_UNIT).toFixed(3)})" fill="currentColor">
      <path fill-rule="evenodd" d="M0 0C-2.500-7-12-15-12-26C-12-32-8-36-7-41H7C8-36 12-32 12-26C12-15 2.500-7 0 0ZM-1.600-6V-22.300A4 4 0 1 1 1.600-22.300V-6Z"/>
      <rect x="-7" y="-49.500" width="14" height="5.500" rx="1.800"/>
    </g></g>
  </svg>`;

  // UI lives in a shadow root so page styles and ours can't affect each other.
  const host = document.createElement("div");
  host.id = "nitpicky-root";
  const shadow = host.attachShadow({ mode: "open" });
  shadow.innerHTML = `<style>${STYLE}</style><div class="root">
    <div class="mirror" hidden></div>
    <div class="docs-marks" hidden></div>
    <button class="pill" type="button" hidden>${LOGO}<span class="pill-voice" aria-hidden="true"></span><span class="pill-text"></span><span class="pill-undo" aria-hidden="true">· Undo</span><span class="pill-fix" aria-hidden="true">· Troubleshoot</span><span class="pill-counts" aria-hidden="true" hidden><span class="fixes"><i></i><b></b></span><span class="suggestions"><i></i><b></b></span></span><span class="pill-mini" aria-hidden="true"></span><span class="pill-dictation" aria-hidden="true"><i class="dict-rec"></i><span class="dict-wave"><i></i><i></i><i></i><i></i><i></i></span><span class="dict-pen">${icon("pen-line")}</span><span class="dict-words"><p></p></span><span class="dict-clock">0:00</span><span class="dict-stop"><i></i></span></span></button>
    <button class="mic-button" type="button" aria-label="${DICT.mic}" title="${DICT.mic}" hidden>${icon("mic")}</button>
    <button class="rewrite-button" type="button" hidden>${icon("pen-line")}Rewrite</button>
    <button class="rewrite-button extra-button sources-button" type="button" hidden>${icon("book-open")}Find sources</button>
    <button class="rewrite-button extra-button read-button" type="button" hidden>${icon("volume-2")}Read aloud</button>
    <div class="card word-card" tabindex="-1" role="dialog" aria-label="Word lookup" hidden></div>
    <div class="card fix-card" tabindex="-1" role="dialog" aria-label="Suggestion" hidden></div>
    <div class="card rewrite-card" tabindex="-1" role="dialog" aria-label="Rewrite selection" hidden></div>
    <div class="card sources-card" tabindex="-1" role="dialog" aria-label="Find sources" hidden></div>
    <div class="card dash-card" role="dialog" aria-label="Nitpicky summary" hidden></div>
    <div class="status" role="status" style="position:fixed;left:-9999px"></div>
  </div>`;
  document.documentElement.append(host);

  // The browser's top layer sits above every z-index on the page. Whatever entered it last is on top, so
  // this runs again for each new field, in case the field is inside a dialog or popover opened since.
  host.popover = "manual";
  const raiseAbovePage = () => {
    if (!host.showPopover) return; // older browsers still get the z-index above
    if (host.matches(":popover-open")) host.hidePopover();
    host.showPopover();
  };
  raiseAbovePage();
  const $ = (selector) => shadow.querySelector(selector);
  const mirror = $(".mirror"), marks = $(".docs-marks"), pill = $(".pill"), pillCounts = $(".pill-counts"), rewriteButton = $(".rewrite-button"), sourcesButton = $(".sources-button");
  const fixCard = $(".fix-card"), rewriteCard = $(".rewrite-card"), dashCard = $(".dash-card"), sourcesCard = $(".sources-card");
  const tools = globalThis.NitpickyTools, micButton = $(".mic-button");
  const wordCard = $(".word-card"), readButton = $(".read-button");

  const escapeHtml = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const amber = (s) => s.type === "clarity" || s.type === "maybe";  // offered, not a mistake for sure
  const markClass = (s) => (amber(s) ? "clarity" : "fix");
  const keyOf = (s, text) => `${text.slice(s.start, s.end)}\u0000${s.replacement}`;

  // The demo page has no saved settings, so it reads these from its address.
  // Without the extension (the demo page, the website's Try it box): options from the address, or from a page that sets them.
  const demoOptions = new URLSearchParams(tools.demoQuery(globalThis.NITPICKY_DEMO, location, Boolean(globalThis.chrome?.runtime?.id)));
  let settings = {
    enabled: true, paused: [], citations: demoOptions.has("citations"), rewriteFast: demoOptions.has("fast"), readAloud: demoOptions.has("read"), wordLookup: demoOptions.has("words"),
    neverBoxes: [], gdocsAccept: true, theme: demoOptions.get("theme") || "site", alwaysWordCount: demoOptions.has("wordcount"),
  };
  // The writer's rule overrides ("Customize rules"): only the ones that differ from the defaults, kept from the saved setting. Every check
  // gets them, and one that changes asks again at once (the engines' cache keys include them, so an old answer is never served).
  let ruleOverrides = {};
  const rulesChanged = (saved) => { ruleOverrides = globalThis.NitpickyRules.normalize(saved); if (field) scheduleCheck(); };
  // What the writer told the app (memory.js): their dictionary, the suggestions they turned down (kept across reloads) and their dialect. Every check
  // gets it; one that changes checks again at once. Words and dismissals are saved in chrome.storage.local, and the change comes back through
  // onChanged, so another tab has it too.
  const NM = globalThis.NitpickyMemory;
  let memory = { dictionary: [], ignored: [], dialect: "us" };
  const memoryChanged = (next) => {
    memory = { ...memory, ...Object.fromEntries(["dictionary", "ignored", "dialect"].filter((k) => k in next).map((k) => [k, next[k]])) };
    if (field) scheduleCheck();
  };
  // unsure: what the engine isn't sure of in this text (type "maybe"); in the list only while the writer has asked for them in this box (unsureField).
  let unsure = [], unsureField = null;
  let field = null, suggestions = [], openIndex = -1, timer = 0, selectionRange = null;
  let docsNext = null;  // Google Docs: the card to open after an Accept, once the check has Docs' new text (`accept`)
  let hoverOpened = false, hoverPending = -1, hoverOpenTimer = 0, hoverCloseTimer = 0, pointer = null;  // hover: see the section after the card
  let applying = false, flash = null, flashTimer = 0, lastText = "", lastMirror = "";
  let seenMarks = new Set();
  // Kept for this page only, and cleared on reload. Each dismissed key maps to what to show for it.
  const dismissed = new Map();
  const fixed = [];
  // Opt-in sharing (feedback.js): one message to the service worker for each suggestion accepted or dismissed, only with "Share suggestions" on. The worker
  // masks it, checks the gates again (a private window, a site turned off) and sends it; a failure is dropped.
  const share = (text, s, outcome) => {
    const NF = globalThis.NitpickyFeedback;
    if (!settings.shareFeedback || !isActive() || !NF || !globalThis.chrome?.runtime?.sendMessage) return;
    try {
      const sent = chrome.runtime.sendMessage({ type: "nitpicky-feedback", sentence: NF.sentenceAt(text, s.start), original: text.slice(s.start, s.end), suggestion: s.replacement, rule: s.rule, outcome, model: NF.modelId(settings.engine, settings.grammarVariant, globalThis.NitpickyLLM?.shownTier) });
      sent?.catch?.(() => {});
    } catch {}
  };
  const FLASH_MS = 1500;  // the green settle after an accepted fix (a second or two)
  const STAGGER_MS = 45;
  const MAX_STAGGERED = 8;
  const RECENT_FIXES_SHOWN = 5;
  const markKey = (s) => `${s.start}:${s.replacement}`;
  const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

  // Fades out a copy, so the real card's state changes at once and reopening can't race the animation.
  // When an open card's contents change, it grows or shrinks to fit, and the new contents fade in.
  function morphCard(card, change) {
    if (card.hidden || calm()) { change(); return; }
    card.getAnimations().filter((a) => a.id === "morph").forEach((a) => a.cancel());
    const before = card.getBoundingClientRect();
    change();
    const after = card.getBoundingClientRect();
    const grow = card.animate([
      { height: `${before.height}px`, transform: `translateY(${before.top - after.top}px)`, overflow: "hidden" },
      { height: `${after.height}px`, transform: "none", overflow: "hidden" },
    ], { duration: 220, easing: "cubic-bezier(.2, .9, .3, 1)" });
    grow.id = "morph";
    for (const child of card.children) child.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: "ease-out" });
  }

  function animateOut(card) {
    if (card.hidden || calm()) return;
    // Keeps the card's own classes, so its copy stays the same size while it fades.
    const ghost = card.cloneNode(true);
    ghost.classList.add("closing");
    ghost.inert = true;
    ghost.removeAttribute("role");
    ghost.setAttribute("aria-hidden", "true");
    card.after(ghost);
    ghost.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "scale(.6)" }],
      { duration: 150, easing: "ease-in", fill: "forwards" });
    // A timer, because animations stall in background tabs and the copy must still go away.
    setTimeout(() => ghost.remove(), 160);
  }

  // --- Text access. Textareas and rich editors need different handling, but share these operations.

  const textNodes = (root) => {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT), nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    return nodes;
  };

  function rangeAt(root, start, end) {
    const range = document.createRange();
    let pos = 0, started = false;
    for (const node of textNodes(root)) {
      const next = pos + node.length;
      if (!started && start <= next) { range.setStart(node, start - pos); started = true; }
      if (started && end <= next) { range.setEnd(node, end - pos); return range; }
      pos = next;
    }
    return null;
  }

  const isTextarea = (el) => el.tagName === "TEXTAREA";
  // Google Docs: the editor stands for the field, and gdocs/adapter.js reads and (behind gdocsAccept) writes it. Underlines are
  // drawn over the page as marks, a card there has Copy, and Accept only when the flag is on.
  let docs = null;
  const isDocs = (el) => Boolean(docs) && el === docs.editor();
  // Rich editors join text across block elements with no separator, and offsets must match the nodes exactly.
  // So the separators are kept apart, as the offsets in blockBreaks.
  const getText = (el) => (isDocs(el) ? docs.text() : isTextarea(el) ? el.value : textNodes(el).map((n) => n.data).join(""));
  const BLOCK = "ADDRESS,ARTICLE,ASIDE,BLOCKQUOTE,DD,DIV,DL,DT,FIGURE,FOOTER,H1,H2,H3,H4,H5,H6,HEADER,HR,LI,MAIN,NAV,OL,P,PRE,SECTION,TABLE,TD,TH,TR,UL";

  // Where a new line starts in a rich editor: at a <br>, or where the text moves to another block.
  function blockBreaks(el) {
    if (isTextarea(el) || isDocs(el)) return [];
    const breaks = [], nodes = textNodes(el);
    let offset = 0;
    nodes.forEach((node, i) => {
      if (i > 0) {
        const between = document.createRange();
        between.setStartAfter(nodes[i - 1]);
        between.setEndBefore(node);
        const sameBlock = nodes[i - 1].parentElement.closest(BLOCK) === node.parentElement.closest(BLOCK);
        if (!sameBlock || between.cloneContents().querySelector(`br,${BLOCK}`)) breaks.push(offset);
      }
      offset += node.data.length;
    });
    return breaks;
  }

  function getSelectionOffsets(el) {
    if (isDocs(el)) return docs.selection();
    if (isTextarea(el)) return [el.selectionStart, el.selectionEnd];
    const sel = el.getRootNode().getSelection?.() || getSelection();
    if (!sel.rangeCount || !el.contains(sel.anchorNode)) return null;
    const range = sel.getRangeAt(0), before = document.createRange();
    before.selectNodeContents(el);
    before.setEnd(range.startContainer, range.startOffset);
    const start = before.toString().length;
    return [start, start + range.toString().length];
  }

  // insertText keeps the page's undo history and tells editors about the change.
  function replaceText(el, start, end, next, quiet = false) {
    applying = true;
    el.focus();
    if (isTextarea(el)) {
      el.setSelectionRange(start, end);
    } else {
      const range = rangeAt(el, start, end), sel = getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
    }
    const done = next === "" ? document.execCommand("delete") : document.execCommand("insertText", false, next);
    if (!done && isTextarea(el)) {
      el.setRangeText(next, start, end, "end");
      el.dispatchEvent(new InputEvent("input", { bubbles: true }));
    }
    applying = false;
    // Other underlines just moved with the text, so they shouldn't count as new at the next check.
    shiftSuggestions();
    // A brief highlight shows what just changed (not for words typed while speaking: every few words would flash).
    if (quiet) { scheduleCheck(); return; }
    flash = { start, end: start + next.length };
    clearTimeout(flashTimer);
    flashTimer = setTimeout(endSettle, FLASH_MS);
  }

  // The green settle goes after FLASH_MS, or as soon as the writer moves on: typing again, leaving the field (clearField),
  // or the pill shrinking to its chip.
  function endSettle() {
    if (!flash) return;
    flash = null;
    clearTimeout(flashTimer);
    renderMirror();
    renderHighlights();
  }

  // One rect round all of a Docs range's rects, like a Range's own.
  function boxOf(rects) {
    if (!rects.length) return null;
    const left = Math.min(...rects.map((r) => r.left)), top = Math.min(...rects.map((r) => r.top)), right = Math.max(...rects.map((r) => r.right)), bottom = Math.max(...rects.map((r) => r.bottom));
    return { left, top, right, bottom, width: right - left, height: bottom - top };
  }

  function rectFor(el, start, end) {
    if (isDocs(el)) return boxOf(docs.rects(start, end));
    const range = isTextarea(el) ? rangeAt(mirror, start, end) : rangeAt(el, start, end);
    return range && range.getBoundingClientRect();
  }

  // A wrapped suggestion has a rect per line of text.
  function lineRects(el, start, end) {
    if (isDocs(el)) return docs.rects(start, end);
    const range = isTextarea(el) ? rangeAt(mirror, start, end) : rangeAt(el, start, end);
    return range ? [...range.getClientRects()].filter((r) => r.width > 1 && r.height > 1) : [];
  }

  // --- Underlines

  // Underlines sit on the page's colors, so they follow the field's background, not the system theme.
  const swatch = document.createElement("canvas").getContext("2d", { willReadFrequently: true });

  function hasDarkBackground(el) {
    // What the element sits on as drawn: the box a slot puts it in, and out of a web component's shadow root to its host.
    for (let node = el; node; node = node.assignedSlot || node.parentElement || node.getRootNode().host) {
      // Painting the color handles every CSS color format, including oklch() and color().
      swatch.clearRect(0, 0, 1, 1);
      swatch.fillStyle = getComputedStyle(node).backgroundColor;
      swatch.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = swatch.getImageData(0, 0, 1, 1).data;
      if (a >= 128) return 0.299 * r + 0.587 * g + 0.114 * b < 128;  // a faint layer (white at 6%) shows what is behind it
    }
    // Nothing paints a colour, so the page is the browser's canvas: dark if the page asks for it, or lets the system choose and the system is dark.
    const scheme = getComputedStyle(document.documentElement).colorScheme;
    return scheme.includes("dark") && (!scheme.includes("light") || matchMedia("(prefers-color-scheme: dark)").matches);
  }

  // The cards sit on the page around the field, so they match that surface.
  const themeAt = (el) => $(".root").classList.toggle("dark", settings.theme === "site" ? hasDarkBackground(el) : settings.theme === "dark");
  const applyTheme = () => { if (field) themeAt(field.parentElement || field); };

  // A mark for each rect of each suggestion, at the foot of the rect, only inside the editor (the toolbar and the page edge are not drawn over).
  function renderDocsMarks() {
    const box = field.getBoundingClientRect();
    Object.assign(marks.style, { left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px` });
    let html = "";
    for (const s of suggestions) {
      for (const r of docs.rects(s.start, s.end)) {
        if (r.bottom <= box.top || r.top >= box.bottom) continue;
        html += `<i class="${markClass(s)}" style="left:${r.left - box.left}px;top:${r.bottom - box.top - (amber(s) ? 2 : 4)}px;width:${r.width}px"></i>`;
      }
    }
    marks.innerHTML = html;
    marks.hidden = false;
  }

  function renderMirror() {
    marks.hidden = true;
    if (field && isDocs(field)) { mirror.hidden = true; renderDocsMarks(); return; }
    if (!field || !isTextarea(field)) { mirror.hidden = true; return; }
    const style = getComputedStyle(field), rect = field.getBoundingClientRect();
    mirror.classList.toggle("on-dark", hasDarkBackground(field));
    for (const key of MIRROR_STYLES) mirror.style[key] = style[key];
    const scrollbar = field.offsetWidth - field.clientWidth - parseFloat(style.borderLeftWidth) - parseFloat(style.borderRightWidth);
    mirror.style.paddingRight = `${parseFloat(style.paddingRight) + scrollbar}px`;
    Object.assign(mirror.style, { left: `${rect.left}px`, top: `${rect.top}px`, width: `${rect.width}px`, height: `${rect.height}px` });
    const text = field.value;
    const flashed = flash && !suggestions.some((s) => s.start < flash.end && flash.start < s.end) ? [{ ...flash, flash: true }] : [];
    const spans = [...suggestions, ...flashed].sort((a, b) => a.start - b.start);
    let html = "", pos = 0;
    for (const s of spans) {
      const isNew = s.drawDelay !== undefined;
      const cls = s.flash ? "flash" : `${markClass(s)}${isNew ? " appear" : ""}`;
      const delay = isNew ? ` style="animation-delay:${s.drawDelay}ms"` : "";
      html += escapeHtml(text.slice(pos, s.start)) + `<span class="${cls}" data-at="${s.start}"${delay}>${escapeHtml(text.slice(s.start, s.end))}</span>`;
      pos = s.end;
    }
    // A trailing newline needs a character after it, or the mirror ends one line short.
    html += escapeHtml(text.slice(pos)) + "​";
    // Rebuilding on every scroll would restart the animations, so only rebuild when something changed.
    if (html !== lastMirror) {
      mirror.innerHTML = html;
      lastMirror = html;
    }
    mirror.hidden = false;
    mirror.scrollTop = field.scrollTop;
    mirror.scrollLeft = field.scrollLeft;
  }

  function renderHighlights() {
    if (!globalThis.CSS?.highlights) return;
    for (const name of ["fix", "clarity", "flash"]) for (const tone of ["", "-dark"]) CSS.highlights.delete(`nitpicky-${name}${tone}`);
    if (!field || isTextarea(field) || isDocs(field)) return;
    // Highlights can't read the page's colours, so a dark field gets its own set (content.css).
    const tone = hasDarkBackground(field) ? "-dark" : "";
    const flashRange = flash && rangeAt(field, flash.start, flash.end);
    if (flashRange) CSS.highlights.set(`nitpicky-flash${tone}`, new Highlight(flashRange));
    const ranges = { fix: [], clarity: [] };
    for (const s of suggestions) {
      const range = rangeAt(field, s.start, s.end);
      if (range) ranges[markClass(s)].push(range);
    }
    CSS.highlights.set(`nitpicky-fix${tone}`, new Highlight(...ranges.fix));
    CSS.highlights.set(`nitpicky-clarity${tone}`, new Highlight(...ranges.clarity));
  }

  const overlaps = (s, range) => s.start < range.end && s.end > range.start;
  // What's selected in the field, shown live on the pill. Stays put while a card is open, because focus has moved.
  let pillSelection = null;

  function updatePillSelection() {
    if (!field || !fixCard.hidden || !dashCard.hidden || !sourcesCard.hidden || !rewriteCard.hidden) return;
    const offsets = getSelectionOffsets(field);
    let next = null;
    if (isDocs(field)) next = tools.docsSelection(getText(field), offsets);  // Docs gives offsets, not a DOM selection
    else if (offsets && offsets[0] !== offsets[1]) {
      // In a rich editor the browser's own text keeps the line breaks, so words across lines don't run together.
      const text = isTextarea(field) ? field.value.slice(...offsets) : (field.getRootNode().getSelection?.() || getSelection()).toString();
      if (text.trim()) next = { start: offsets[0], end: offsets[1], text };
    }
    if (next?.start === pillSelection?.start && next?.end === pillSelection?.end && next?.text === pillSelection?.text) return;
    pillSelection = next;
    placePill();
  }

  let followingPage = false;

  // Where the pill ends up. Measuring it directly would catch it partway through an animation, and put cards on top of it.
  function pillBox() {
    const left = parseFloat(pill.style.left) || 0, top = parseFloat(pill.style.top) || 0;
    return { left, top, right: left + pill.offsetWidth, bottom: top + pill.offsetHeight };
  }

  // At cold focus the engine may still be finding out whether the desktop is there.
  // Join its first status request once, before drawing any provisional marks.
  let checkedDesk = false, choosing = false;
  const checkStatus = () => settings.checkWriting === false ? null : choosing ? "checking" : engine.status?.();

  function placePill() {
    if (!field) { pill.hidden = micButton.hidden = true; return; }
    const pillBefore = pill.hidden || followingPage || calm() ? null : pill.getBoundingClientRect();
    // Growing into the dictation bar or back: that animates the width, so it stops while the pill is measured and goes on from where it was.
    const growing = pill.getAnimations().find((a) => a.id === "morph"), growLeft = growing ? GROW_MS - growing.currentTime : 0;
    growing?.cancel();
    const rect = field.getBoundingClientRect(), count = suggestions.length;
    const inView = rect.bottom > 0 && rect.top < innerHeight && rect.width > 90 && rect.height > 24;
    pill.hidden = !inView;
    if (pill.hidden) micButton.hidden = true;
    // Never say "Looks good" about text the model hasn't read. The desktop's 12B reading it again shows over the counts too.
    const now = checkStatus(), status = count === 0 || now === "careful" ? now : null;
    pill.classList.toggle("clear", count === 0 && !status);
    const text = status === "careful" ? "Checking more carefully…" : status === "checking" ? (engine.starting?.() ? "Starting…" : "Checking…") : status === "offline" ? "Model offline" : status === "nomodel" ? "No model" : status === "partial" ? "Couldn't check all"
      : count === 0 ? "Looks good" : count === 1 ? "1 suggestion" : `${count} suggestions`;
    pill.classList.toggle("selecting", !!pillSelection);
    let shown = text + (settings.alwaysWordCount ? ` · ${tools.countLabel(tools.textStats(visibleText()))}` : "");
    const voice = VOICE_PILL[voiceState];
    pill.classList.toggle("attention", !!voice || !!dictNote);
    const jobShown = Boolean(job) && rewriteCard.hidden && !dict && !dictNote && !voice;
    pill.classList.toggle("rewriting", jobShown);
    pill.classList.toggle("voicing", reading());
    if (dict) shown = dictLabel();
    else if (dictNote) shown = dictNote;
    else if (voice) shown = voice;
    else if (job && rewriteCard.hidden) shown = jobLabel();
    else if (pillSelection) {
      const inside = suggestions.filter((s) => overlaps(s, pillSelection)).length;
      shown = `${tools.countLabel(tools.textStats(pillSelection.text))} selected${inside ? ` · ${tools.plural(inside, "suggestion")}` : ""}`;
    }
    pill.classList.toggle("dictating", !!dict);
    const undoable = !dict && !!dictNote && dictUndoable;
    const fixable = !dict && !!dictNote && dictFix;
    pill.classList.toggle("undoable", undoable);
    pill.classList.toggle("fixable", fixable);
    pill.querySelector(".pill-text").textContent = shown;
    pill.setAttribute("aria-label", undoable ? `${shown}. ${DICT.undoHint}` : fixable ? `${shown} Troubleshoot.` : jobShown ? `${shown}. Show it.` : `${shown}. Open summary.`);
    pill.setAttribute("aria-expanded", String(!dashCard.hidden));
    // When the pill has nothing else to say, its counts show as a dot and a number each (fixes red, suggestions amber),
    // and a number that changes springs to its new value.
    const fixes = suggestions.filter((s) => !amber(s)).length, counted = shown === text && count > 0 && !status;
    pill.classList.toggle("counted", counted);
    pillCounts.hidden = !counted;
    for (const [part, value] of [["fixes", fixes], ["suggestions", count - fixes]]) {
      const box = pillCounts.querySelector(`.${part}`), number = box.querySelector("b"), before = number.textContent;
      box.hidden = !value;
      if (before === String(value)) continue;
      number.textContent = value;
      if (before && counted && !pill.hidden && !calm()) {
        number.animate([{ transform: "translateY(45%) scale(.7)", opacity: 0 }, { transform: "none", opacity: 1 }], { duration: 300, easing: "cubic-bezier(.34, 1.56, .64, 1)" });
      }
    }
    pill.querySelector(".pill-mini").innerHTML = jobShown ? icon(job.state === "working" ? "ellipsis" : "pen-line") : count || icon(status ? "ellipsis" : "check");
    pill.title = shown;
    if (pill.hidden) return;
    findPillSpot(rect);
    if (pill.classList.contains("mini")) endSettle();
    if (growing && pillBefore) { growPill(pillBefore, growLeft); return; }
    const pillAfter = pillBox();
    // From the edge that moved less: a pill that only got longer grows in its corner, where a slide from its old left edge would carry it past the box.
    const [fromLeft, fromRight] = pillBefore ? [pillBefore.left - pillAfter.left, pillBefore.right - pillAfter.right] : [0, 0];
    const moved = Math.abs(fromRight) < Math.abs(fromLeft) ? fromRight : fromLeft;
    if (pillBefore && (Math.abs(moved) > 1 || Math.abs(pillBefore.top - pillAfter.top) > 1)) {
      pill.getAnimations().filter((a) => a.id === "glide").forEach((a) => a.cancel());
      pill.animate([{ transform: `translate(${moved}px, ${pillBefore.top - pillAfter.top}px)` }, { transform: "none" }],
        { duration: 200, easing: "cubic-bezier(.2, .9, .3, 1)", id: "glide" });
    }
  }

  // Lines of text showing in the field, so the pill can stay off them.
  function textLines(rect) {
    if (isDocs(field)) return [];
    const el = isTextarea(field) ? mirror : field;
    if (el === mirror && mirror.hidden) return [];
    const range = document.createRange();
    range.selectNodeContents(el);
    return [...range.getClientRects()].filter((r) => r.width > 1 && r.height > 1 && r.bottom > rect.top && r.top < rect.bottom);
  }

  const PAGE_CONTROL = 'button,a[href],input,select,textarea,[role="button"],[role="link"],[contenteditable="true"]';

  // Something on the page people click, like a send button, that the pill would cover.
  function coversPageControl(x, y, width, height) {
    const points = [[x + 2, y + 2], [x + width - 2, y + 2], [x + 2, y + height - 2], [x + width - 2, y + height - 2], [x + width / 2, y + height / 2]];
    return points.some(([px, py]) => document.elementsFromPoint(px, py).some((el) => el !== host && el !== field
      && !field.contains(el) && !el.contains(field) && el.closest(PAGE_CONTROL)));
  }

  // Tries each size, biggest first, in each spot. Inside the field is best, then just outside it.
  // If nowhere is clear, a small chip in the corner is the least in the way.
  function findPillSpot(rect) {
    const lines = textLines(rect), gap = 8, mic = micAllowed();
    const sizes = dict ? ["full"] : ["full", "compact"];  // while dictating the pill is the recording bar: one size
    // The mic sits left of the pill and goes with it as one unit. With no room for both, the mic goes first: it never shrinks the pill to its chip.
    const tries = [...(mic ? sizes.map((size) => [size, MIC_SPACE]) : []), ...sizes.map((size) => [size, 0]), ...(dict ? [] : [["mini", 0]])];
    for (const [size, extra] of tries) {
      pill.classList.toggle("compact", size === "compact");
      pill.classList.toggle("mini", size === "mini");
      const width = (pill.offsetWidth || 110) + extra, height = pill.offsetHeight || 30;
      const right = rect.right - width - gap, bottom = rect.bottom - height - gap;
      const spots = [[right, bottom], [right, rect.top + gap], [rect.left + gap, bottom],
        [rect.right - width, rect.bottom + 6], [rect.right - width, rect.top - height - 6], [rect.right + 6, rect.bottom - height]];
      const spot = spots.find(([x, y]) => x >= 4 && y >= 4 && x + width <= innerWidth - 4 && y + height <= innerHeight - 4
        && !lines.some((l) => x < l.right + 4 && x + width > l.left - 4 && y < l.bottom + 2 && y + height > l.top - 2)
        && !coversPageControl(x, y, width, height));
      if (spot) {
        pill.style.left = `${spot[0] + extra}px`;
        pill.style.top = `${spot[1]}px`;
        micButton.hidden = !extra;
        if (extra) { micButton.style.left = `${spot[0]}px`; micButton.style.top = `${spot[1] + (height - 30) / 2}px`; }
        return;
      }
    }
    micButton.hidden = true;
    const width = pill.offsetWidth || 36;
    pill.style.left = `${Math.max(4, Math.min(rect.right - width - 4, innerWidth - width - 4))}px`;
    pill.style.top = `${Math.max(4, Math.min(rect.bottom - (pill.offsetHeight || 30) - 4, innerHeight - 34))}px`;
  }

  // Fades back while the writer types, so it never competes with the words, and returns at a pause or on hover.
  let typingTimer = 0;
  function pillWhileTyping() {
    pill.classList.add("typing");
    micButton.classList.add("typing");
    clearTimeout(typingTimer);
    typingTimer = setTimeout(() => { pill.classList.remove("typing"); micButton.classList.remove("typing"); }, PILL_FADE_MS);
  }

  const refreshPositions = () => {
    applyTheme();
    renderMirror();
    followingPage = true;
    placePill();
    followingPage = false;
    if (openIndex >= 0) placeCard(fixCard, currentRect());
    placeDash();
  };

  // A fix changes its sentence, and the model reads it again. Until that answer is in, the sentence's other suggestions stay ({ text, list }, moved with
  // the text): an open card would otherwise skip them, since new answers wait until it closes.
  let kept = null;

  function runCheck() {
    if (!field) return;
    const text = getText(field);
    lastText = text;
    const caret = getSelectionOffsets(field);  // A stray quote the writer is still typing after isn't shown yet
    if (!checkedDesk && settings.checkWriting !== false && globalThis.chrome?.runtime?.id) {
      checkedDesk = true;
      if (!globalThis.NitpickyLLM?.deskTier && (!settings.engine || settings.engine === "none")) {
        choosing = true;
        Promise.resolve().then(() => chrome.runtime.sendMessage({ type: "nitpicky-desk" })).catch(() => {}).then(() => {
          choosing = false;
          runCheck();
        });
      }
    }
    const off = choosing || settings.checkWriting === false, wanted = (s) => !dismissed.has(keyOf(s, text)) && !tools.strayQuoteAtCaret(text, s, caret);
    suggestions = off ? [] : engine.check(text, blockBreaks(field), { rules: ruleOverrides, memory }).filter(wanted);
    unsure = off ? [] : (engine.maybe?.() ?? []).filter(wanted);
    if (unsureField === field) suggestions = [...suggestions, ...unsure].sort((a, b) => a.start - b.start);
    if (kept && (kept.text !== text || engine.status?.() !== "checking")) kept = null;
    if (kept) suggestions = [...suggestions, ...kept.list.filter((k) => !suggestions.some((s) => s.start <= k.end && k.start <= s.end))].sort((a, b) => a.start - b.start);
    // Decided here, not while drawing: redrawing on scroll must not restart an underline partway through.
    // New underlines draw in reading order, each starting a moment after the last.
    let staggered = 0;
    for (const s of suggestions) {
      if (!seenMarks.has(markKey(s))) s.drawDelay = Math.min(staggered++, MAX_STAGGERED) * STAGGER_MS;
    }
    seenMarks = new Set(suggestions.map(markKey));
    applyTheme();
    renderMirror();
    renderHighlights();
    placePill();
    if (!dashCard.hidden) renderDash();
    if (docsNext && text !== docsNext.text) {
      const { at, until, takeFocus } = docsNext;
      docsNext = null;
      if (Date.now() < until && isDocs(field) && suggestions.length && openIndex < 0) openCard(Math.min(at, suggestions.length - 1), takeFocus);
    }
  }

  const scheduleCheck = () => { clearTimeout(timer); timer = setTimeout(runCheck, PAUSE_MS); };

  // Model results arrive whenever they're ready. An open card or summary is showing the current list,
  // so changing that list under it would make Accept act on the wrong suggestion. Wait until it closes.
  let updateWaiting = false;
  engine.onUpdate = () => {
    if (!field) return;
    if (openIndex >= 0 || !dashCard.hidden) updateWaiting = true;
    else runCheck();
  };
  const applyWaitingUpdate = () => {
    if (!updateWaiting || openIndex >= 0 || !dashCard.hidden) return;
    updateWaiting = false;
    runCheck();
  };

  // While typing, keep underlines on their words until the next check. Any touching the edit are dropped.
  // Compares the text itself to find the edit, because rich editors don't always report the cursor reliably.
  function shiftSuggestions() {
    const text = getText(field), old = lastText, shorter = Math.min(old.length, text.length);
    let editStart = 0, same = 0;
    while (editStart < shorter && old[editStart] === text[editStart]) editStart++;
    while (same < shorter - editStart && old[old.length - 1 - same] === text[text.length - 1 - same]) same++;
    const oldEnd = old.length - same, delta = text.length - old.length;
    lastText = text;
    suggestions = suggestions.flatMap(({ drawDelay, ...s }) => {
      if (s.end < editStart) return [s];
      return s.start > oldEnd ? [{ ...s, start: s.start + delta, end: s.end + delta }] : [];
    });
    seenMarks = new Set(suggestions.map(markKey));
  }

  // --- Suggestion card

  // The card sits by the line of the suggestion that was hovered or clicked (`cardLine`), not under the whole wrapped span.
  let cardLine = 0;
  const currentRect = () => {
    const s = suggestions[openIndex];
    return s && field ? lineRects(field, s.start, s.end)[cardLine] || rectFor(field, s.start, s.end) : null;
  };

  // The window's width without the page's scrollbar, which covers anything placed under it.
  const pageWidth = () => Math.min(innerWidth, document.documentElement.clientWidth || innerWidth);

  function placeCard(card, rect) {
    if (!rect) return;
    const width = card.offsetWidth || 320, height = card.offsetHeight || 170, gap = 8;
    const clampX = (x) => Math.max(gap, Math.min(x, pageWidth() - width - gap));
    const left = clampX(rect.left), below = rect.bottom + gap, above = rect.top - height - gap;
    const onScreen = (y) => y >= gap && y + height <= innerHeight - gap;
    const p = pill.hidden ? null : pillBox();
    // Half the gap as the limit, so a card placed exactly one gap away still counts despite pixel rounding.
    const clear = gap / 2;
    const clearsPill = (x, y) => !p || x + width <= p.left - clear || x >= p.right + clear || y + height <= p.top - clear || y >= p.bottom + clear;
    // Keep the card next to its word if possible, then slide it sideways, then move it clear of the pill.
    const options = [[left, below], [left, above]];
    if (p) {
      options.push([clampX(p.left - width - gap), below], [clampX(p.left - width - gap), above],
        [left, p.top - height - gap], [left, p.bottom + gap]);
    }
    const [x, y] = options.find(([a, b]) => onScreen(b) && clearsPill(a, b)) || [left, Math.max(gap, Math.min(below, innerHeight - height - gap))];
    card.style.left = `${x}px`;
    card.style.top = `${y}px`;
    card.style.setProperty("--origin", y >= rect.bottom ? "top left" : "bottom left");
  }

  // Clicking an underlined word only shows the card. The cursor stays in the text, so the writer can just keep typing.
  // `at`: where the pointer or click was, so a wrapped suggestion opens at that line. A key open (no `at`) takes focus into the card.
  function openCard(index, takeFocus = true, at = null) {
    if (!suggestions.length) return;
    closeDash(false);
    const moving = !fixCard.hidden;
    if (moving && !calm()) {
      fixCard.classList.add("gliding");
      setTimeout(() => fixCard.classList.remove("gliding"), 220);
    }
    openIndex = (index + suggestions.length) % suggestions.length;
    hoverOpened = false;  // only the hover timer below says otherwise, after this call
    const s = suggestions[openIndex], original = getText(field).slice(s.start, s.end);
    const tip = globalThis.NitpickyRules.cardTipFor(s.rule);  // the rule's own card tip in rules.json (never its settings `tip`), if it has one
    const buttons = tools.docsCard(isDocs(field), settings.gdocsAccept);
    cardLine = at ? tools.lineAt(lineRects(field, s.start, s.end), at[0], at[1]) : 0;
    fixCard.classList.toggle("clarity", amber(s));
    fixCard.innerHTML = `
      <div class="label"><span>${TYPE_LABEL[s.type]}</span><span>${CARD.position.replace("{n}", openIndex + 1).replace("{total}", suggestions.length)}</span></div>
      <p class="change"><del>${escapeHtml(original)}</del> ${icon("arrow-right")}
        <span class="status-text" style="position:absolute;left:-9999px">${CARD.changeTo}</span> <ins>${escapeHtml(s.replacement)}</ins></p>
      <p class="reason">${escapeHtml(s.reason)}</p>
      ${tip ? `<p class="tip"><strong>${CARD.tip}:</strong> ${escapeHtml(tip)}</p>` : ""}
      <div class="actions">
        ${buttons.accept ? `<button class="primary" data-action="accept" type="button">${icon("check")}${CARD.accept}</button>` : ""}
        ${buttons.copy && s.replacement ? `<button class="${buttons.accept ? "secondary" : "primary"}" data-action="copy-fix" type="button">${icon("copy")}${CARD.copy}</button>` : ""}
        <button class="secondary" data-action="dismiss" type="button">${icon("x")}${CARD.dismiss}</button>
        ${isSpellingWord(s, original) ? `<button class="secondary" data-action="add-word" type="button">${icon("plus")}${CARD.addWord}</button>` : ""}
        ${suggestions.length > 1 ? `<button class="secondary" data-action="next" type="button">${CARD.next}${icon("arrow-right")}</button>` : ""}
      </div>
      ${reportable() ? `<button class="report-link" data-action="report" type="button">${CARD.report}</button>` : ""}
      ${neverBoxHtml()}`;
    fixCard.hidden = false;
    hideRewrite();
    placeCard(fixCard, currentRect());
    if (moving && !calm()) {
      for (const child of fixCard.children) child.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160, easing: "ease-out" });
    }
    if (takeFocus) fixCard.querySelector(".primary")?.focus();
  }

  function closeCard(returnFocus = true) {
    hoverOpened = false;
    keepHover();
    animateOut(fixCard);
    fixCard.hidden = true;
    openIndex = -1;
    if (returnFocus && field) field.focus();
    updatePillSelection();
    applyWaitingUpdate();
  }

  // The card stays open and glides to the next suggestion, or closes if that was the last one.
  const moveOn = (next, takeFocus = true) => { if (suggestions.length) openCard(next, takeFocus); else closeCard(takeFocus); };

  // Google Docs: the bridge pastes it, once, and Docs' own text change then comes back through the adapter. Only while gdocsAccept is on.
  async function applyDocsFix(s) {
    const original = lastText.slice(s.start, s.end);  // the words the check saw: the bridge changes them only if they are still there
    if (!tools.docsCard(true, settings.gdocsAccept).accept || !(await docs.replace(s.start, s.end, s.replacement, original))) { docsNext = null; announce("Couldn't change that. Copy it instead."); showDictNote("Google Docs didn't take that"); return; }
    share(lastText, s, "accepted");
    fixed.unshift({ original, replacement: s.replacement });
    announce("Change applied.");
  }

  function applyFix(s) {
    if (isDocs(field)) { applyDocsFix(s); return; }
    share(getText(field), s, "accepted");
    fixed.unshift({ original: getText(field).slice(s.start, s.end), replacement: s.replacement });
    replaceText(field, s.start, s.end, s.replacement);
    shiftSuggestions();
    kept = { text: lastText, list: suggestions };
    runCheck();
    announce("Change applied.");
  }

  // Google Docs: after an Accept the card waits for Docs' own text change and the check after it, then opens on the next suggestion (otherwise review one by one
  // stops at the first). `docsNext` (declared with the field's state): { at, text, until, takeFocus }.
  function accept(takeFocus = true) {
    if (isDocs(field)) {  // the text changes first, so the card closes and opens again on the next one once the check has the new text
      const s = suggestions[openIndex], at = openIndex;
      docsNext = { at, text: lastText, until: Date.now() + 5000, takeFocus };
      closeCard(false);
      applyDocsFix(s);
      return;
    }
    const next = openIndex;
    applyFix(suggestions[openIndex]);
    moveOn(next, takeFocus);
  }

  // The accept shortcut (Alt+Enter unless changed in settings), only in a field that is checked: an open card's suggestion, else the one holding
  // the cursor, else the next after it. With no card open nothing opens and focus stays in the field, so the writer keeps typing.
  function acceptByKey() {
    if (openIndex >= 0) { accept(document.activeElement === host); return; } // focus stays in the field if that is where it was
    const offsets = getSelectionOffsets(field), i = tools.pickAccept(suggestions, offsets && offsets[0]);
    if (i >= 0) applyFix(suggestions[i]);
  }

  // The card's "Add to dictionary" is on spelling suggestions for one word: the word is never flagged or changed again, by any layer.
  const isSpellingWord = (s, original) => s.type === "spelling" && Boolean(NM) && NM.normalize({ dictionary: [original] }).dictionary.length === 1;

  function dismiss(quiet) {
    const next = openIndex, s = suggestions[openIndex], text = getText(field);
    const key = NM ? NM.ignoreKey(text, s.start, s.end, s.replacement) : "";
    if (!quiet) share(text, s, "rejected"); // quiet: it was just reported by hand, which already said so
    dismissed.set(keyOf(s, text), { original: text.slice(s.start, s.end), replacement: s.replacement, key });
    // Kept across reloads: the key (the words, the replacement and 3 words either side), with the words for the list in the settings
    if (NM && key) {
      const record = { key, original: text.slice(s.start, s.end), replacement: s.replacement, context: NM.context(text, s.start, s.end), at: Date.now() };
      memoryChanged({ ignored: [...memory.ignored, record] });
      NM.ignore(record);
    }
    runCheck();
    announce("Suggestion dismissed.");
    moveOn(next);
  }

  // "Report as wrong": the card shows what will be sent, and only Send report sends it (feedback.js sendByHand, through the service worker).
  // Not offered for the writer's own model: its output isn't ours to collect.
  const modelNow = () => globalThis.NitpickyFeedback?.modelId(settings.engine, settings.grammarVariant, globalThis.NitpickyLLM?.shownTier);
  const reportable = () => Boolean(globalThis.NitpickyFeedback && globalThis.chrome?.runtime?.sendMessage) && modelNow() !== "own";
  let reporting = null;  // { suggestion, message } while the report view is up
  function showReport() {
    const s = suggestions[openIndex], text = getText(field), NF = globalThis.NitpickyFeedback;
    const message = { type: "nitpicky-report", sentence: NF.sentenceAt(text, s.start), original: text.slice(s.start, s.end), suggestion: s.replacement, rule: s.rule, model: modelNow() };
    const shown = NF.report({ ...message, outcome: "reported", source: "extension", version: chrome.runtime.getManifest?.().version ?? "0.0.0" });  // masked, as it will go
    reporting = { suggestion: s, message };
    fixCard.innerHTML = `
      <div class="label"><span>${CARD.reportTitle}</span></div>
      ${shown ? `<p class="report-preview">${escapeHtml(shown.sentence)}</p>
      <p class="change">${shown.original ? `<del>${escapeHtml(shown.original)}</del> ${icon("arrow-right")} ` : ""}<ins>${escapeHtml(shown.suggestion || CARD.remove)}</ins></p>
      <label class="report-field">${CARD.reportShould}<input class="report-should" type="text" maxlength="300" autocomplete="off"></label>
      <p class="report-note">${CARD.reportSends}</p>` : `<p class="reason">${CARD.reportCant}</p>`}
      <p class="report-status report-note" role="status"></p>
      <div class="actions">
        ${shown ? `<button class="primary" data-action="report-send" type="button">${CARD.reportSend}</button>` : ""}
        <button class="secondary" data-action="report-cancel" type="button">${CARD.reportCancel}</button>
      </div>`;
    const box = fixCard.querySelector(".report-should");
    // The page's own shortcuts (single letters, on many sites) must not hear what is typed here; Escape still closes the card.
    for (const type of ["keydown", "keypress", "keyup"]) box?.addEventListener(type, (event) => {
      if (event.key === "Escape") return;
      event.stopPropagation();
      if (type === "keydown" && event.key === "Enter" && !event.isComposing) sendReport();
    });
    placeCard(fixCard, currentRect());
    (box ?? fixCard.querySelector("button")).focus();
  }
  async function sendReport() {
    const button = fixCard.querySelector('[data-action="report-send"]'), status = fixCard.querySelector(".report-status"), mine = reporting;
    if (!button || button.disabled || !mine) return;
    button.disabled = true;
    button.dataset.activity = "working";
    status.textContent = "";
    const sent = await chrome.runtime.sendMessage({ ...mine.message, should: fixCard.querySelector(".report-should").value }).catch(() => false);
    if (reporting !== mine || !status.isConnected) return;  // the card moved on
    button.disabled = false;
    delete button.dataset.activity;
    status.textContent = sent ? CARD.reportSent : CARD.reportFailed;
    if (sent) fixCard.querySelector(".actions").innerHTML = `<button class="primary" data-action="report-done" type="button">${CARD.reportDone}</button>`;
    if (sent) fixCard.querySelector('[data-action="report-done"]').focus();
    placeCard(fixCard, currentRect());
  }
  function reportAction(action) {
    if (action === "report-send") sendReport();
    else if (action === "report-cancel") openCard(openIndex);
    // Done: the writer says it was wrong, so the suggestion goes, without a second report of a dismissal.
    else if (action === "report-done" && suggestions[openIndex] === reporting?.suggestion) dismiss(true);
    else if (action === "report-done") closeCard();
  }

  function addToDictionary() {
    const next = openIndex, s = suggestions[openIndex], word = getText(field).slice(s.start, s.end);
    const [added] = NM.normalize({ dictionary: [word] }).dictionary;
    if (!added) return;
    memoryChanged({ dictionary: [...memory.dictionary, added] });
    NM.addWord(added);
    runCheck();
    announce("Added to your dictionary.");
    moveOn(next);
  }

  const announce = (text) => { $(".status").textContent = text; };

  // --- Hover: the pointer resting on an underline opens its card, without moving the writer's cursor.
  // Pointer events only, so touch (and a pen) never hover; nothing starts until the pointer moves, so a pointer resting
  // under fresh underlines, or after typing, a scroll or a press, opens nothing.

  // The suggestion whose words are under the pointer (a wrapped one has a rect per line).
  function suggestionAt(x, y) {
    const box = field.getBoundingClientRect();
    if (x < box.left || x > box.right || y < box.top || y > box.bottom) return -1;
    return suggestions.findIndex((s) => {
      const range = isDocs(field) ? null : isTextarea(field) ? rangeAt(mirror, s.start, s.end) : rangeAt(field, s.start, s.end);
      const rects = isDocs(field) ? docs.rects(s.start, s.end) : range ? [...range.getClientRects()] : [];
      return rects.some((r) => x >= r.left && x < r.right && y >= r.top && y < r.bottom);
    });
  }

  function cancelHover() {
    clearTimeout(hoverOpenTimer);
    hoverPending = -1;
  }

  // The pointer has gone away from the underline and the card, or the page moved: a hover card goes after HOVER_CLOSE_MS.
  function hoverLeft() {
    cancelHover();
    if (!hoverOpened || openIndex < 0 || hoverCloseTimer) return;
    hoverCloseTimer = setTimeout(() => { hoverCloseTimer = 0; if (hoverOpened) closeCard(false); }, HOVER_CLOSE_MS);
  }

  const keepHover = () => { clearTimeout(hoverCloseTimer); hoverCloseTimer = 0; };

  const otherCardOpen = () => !dashCard.hidden || !rewriteCard.hidden || !sourcesCard.hidden;

  document.addEventListener("pointermove", (event) => {
    if (event.pointerType !== "mouse" || event.buttons) { cancelHover(); return; }
    if (event.composedPath().includes(host)) { if (hoverOpened) keepHover(); cancelHover(); return; }
    if (!field || !suggestions.length) return;
    pointer = [event.clientX, event.clientY];
    const at = suggestionAt(...pointer);
    // A click-opened card stays as it is; hover only opens, and closes, its own.
    if (at < 0) { hoverLeft(); return; }
    if (hoverOpened && at === openIndex) { keepHover(); cancelHover(); return; }
    if (!fixCard.hidden && !hoverOpened) { cancelHover(); return; }
    if (at === hoverPending) return;  // still resting on the same one: its 400 ms keep counting
    cancelHover();
    if (hoverOpened) hoverLeft();  // the card of the one just left goes, on its own 300 ms
    hoverPending = at;
    hoverOpenTimer = setTimeout(() => {
      hoverPending = -1;
      if (!field || otherCardOpen() || !fixCard.hidden && !hoverOpened || suggestionAt(...pointer) !== at) return;
      openCard(at, false, pointer);
      hoverOpened = true;
    }, HOVER_OPEN_MS);
  }, true);
  // The pointer leaving the window counts as leaving the underline.
  document.documentElement.addEventListener("pointerleave", (event) => { if (event.pointerType === "mouse") hoverLeft(); });
  // A press elsewhere, a scroll and the window losing the front give up on hover: a pending one and a hover-opened card.
  const hoverGiveUp = () => { cancelHover(); if (hoverOpened) closeCard(false); };
  document.addEventListener("pointerdown", (event) => { if (!event.composedPath().includes(host)) hoverGiveUp(); }, true);
  document.addEventListener("scroll", hoverGiveUp, true);
  addEventListener("blur", (event) => { if (event.target === window) hoverGiveUp(); });

  fixCard.addEventListener("click", (event) => {
    hoverOpened = false;  // used, so it stays like a click-opened card
    keepHover();
    const action = event.target.closest("[data-action]")?.dataset.action;
    if (action === "accept") accept();
    if (action === "copy-fix") copyText(suggestions[openIndex].replacement, event.target.closest("button"));
    if (action === "dismiss") dismiss();
    if (action === "add-word") addToDictionary();
    if (action === "next") openCard(openIndex + 1);
    if (action === "report") showReport();
    if (action === "never-box") neverCheckBox();
    if (action?.startsWith("report-")) reportAction(action);
  });

  // --- Summary panel, opened from the pill

  const changeHtml = (item) => `<del>${escapeHtml(item.original)}</del> ${icon("arrow-right")} ${escapeHtml(item.replacement)}`;

  const DASH_TABS = { suggestions: "Suggestions", stats: "Stats", history: "History" };
  let dashTab = "suggestions";

  // Marks one suggestion's text while its row in the list is hovered or focused. This changes the existing
  // mark rather than rebuilding the marks, which would restart their underline animation.
  function clearFocusedText() {
    mirror.querySelector(".focused")?.classList.remove("focused");
    globalThis.CSS?.highlights?.delete("nitpicky-focus");
  }

  function focusText(s) {
    clearFocusedText();
    if (isDocs(field)) return;
    if (isTextarea(field)) {
      const mark = mirror.querySelector(`[data-at="${s.start}"]`);
      if (!mark) return;
      mark.classList.add("focused");
      const top = mark.offsetTop;
      if (top < field.scrollTop || top + mark.offsetHeight > field.scrollTop + field.clientHeight) {
        field.scrollTop = Math.max(0, top - field.clientHeight / 2);
        mirror.scrollTop = field.scrollTop;
      }
      return;
    }
    const range = rangeAt(field, s.start, s.end);
    if (!range) return;
    CSS.highlights?.set("nitpicky-focus", new Highlight(range));
    const node = range.startContainer;
    (node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement)?.scrollIntoView({ block: "nearest" });
  }

  // Rich editors keep paragraphs in separate blocks, and innerText puts the breaks back, so words don't run together.
  const visibleText = () => (isDocs(field) ? docs.text() : isTextarea(field) ? field.value : field.innerText);

  const { plural } = tools;
  // Opening the panel with text selected shows that part first, with the whole text one click away.
  let dashScope = null;
  const inScope = (s) => !dashScope || overlaps(s, dashScope);

  const openFix = (part) => { try { chrome.runtime.sendMessage({ type: "nitpicky-fix", part })?.catch(() => {}); } catch {} };  // its troubleshooting page, in a new tab
  const unsureButton = () => (unsure.length ? `<p class="unsure"><button class="link" data-action="unsure" type="button">${unsureField === field ? "Hide unsure fixes" : `Show ${unsure.length} unsure ${unsure.length === 1 ? "fix" : "fixes"}`}</button></p>` : "");
  const sure = (s) => s.type !== "maybe";  // Accept all never takes one the engine isn't sure of

  function suggestionsTab() {
    if (!suggestions.length) {
      const message = {
        checking: "Still checking.", careful: "Checking more carefully…", offline: "The model isn't available, so this text wasn't checked.", nomodel: "There is no grammar model yet, so this text isn't checked.",
        partial: "Part of this text is too long, or needed too many changes to suggest safely. It may not be error-free. Try shorter sentences.",
      }[checkStatus()];
      const [action, label] = { offline: ["fix-model", "Troubleshoot"], nomodel: ["add-model", "Add a model"] }[checkStatus()] ?? [];
      const fix = action ? `<br><button class="link" data-action="${action}" type="button">${label}</button>` : "";
      return `<p class="empty">${message || "Nothing to review right now."}${fix}</p>${unsureButton()}`;
    }
    const text = getText(field);
    const byType = Object.keys(TYPE_LABEL).map((type) => [TYPE_LABEL[type], suggestions.filter((s) => s.type === type).length])
      .filter(([, n]) => n).map(([label, n]) => `${label} ${n}`).join(" &middot; ");
    const rows = suggestions.map((s, i) => (inScope(s) ? `
      <button class="suggestion" data-action="open" data-index="${i}" type="button">
        <span class="swap">${changeHtml({ original: text.slice(s.start, s.end), replacement: s.replacement })}</span>
        <span class="why">${TYPE_LABEL[s.type]}: ${escapeHtml(s.reason)}</span>
      </button>` : "")).join("");
    if (!dashScope) return `<p class="types">${byType}</p><div class="suggestion-list">${rows}</div>${unsureButton()}`;
    const shown = suggestions.filter(inScope).length;
    return `<p class="types">${shown} of ${suggestions.length} in your selection. <button class="link" data-action="show-all" type="button">Show all</button></p>
      ${rows ? `<div class="suggestion-list">${rows}</div>` : '<p class="empty">No suggestions in your selection.</p>'}`;
  }

  function statsTab() {
    const stats = tools.textStats(visibleText());
    const tile = (value, label) => `<div class="stat"><b>${escapeHtml(String(value))}</b>${label}</div>`;
    const tiles = (s) => `
      <div class="stats">
        ${tile(s.words.toLocaleString(), "Words")}
        ${tile(s.characters.toLocaleString(), "Characters")}
        ${tile(s.charactersNoSpaces.toLocaleString(), "No spaces")}
        ${tile(s.sentences.toLocaleString(), "Sentences")}
        ${tile(tools.shortMinutes(s.minutes), "Min to read")}
        ${tile(tools.shortMinutes(s.speakingMinutes), "Min to speak")}
      </div>`;
    const selection = dashScope ? `<p class="scope-title">Your selection</p>${tiles(tools.textStats(dashScope.text))}<p class="scope-title">Whole text</p>` : "";
    const read = settings.readAloud ? `<button class="secondary" data-action="read-text" type="button" ${voiceLabelAttr()}>${voiceInner()}</button>` : "";
    return `
      ${selection}${tiles(stats)}
      <p class="dash-note">${stats.grade ? `Reads at about grade ${stats.grade}. That's a rough estimate from word and sentence length.` : "A reading level appears once there are at least 30 words."}</p>
      ${read}`;
  }

  function historyTab() {
    const fixedRows = fixed.map((item) => `<div class="item"><span class="text" title="${escapeHtml(item.original)}">${changeHtml(item)}</span></div>`).join("");
    const dismissedRows = [...dismissed.values()].map((item, i) => `
      <div class="item"><span class="text" title="${escapeHtml(item.original)}">${changeHtml(item)}</span>
        <button data-action="restore" data-index="${i}" type="button" aria-label="Restore suggestion for ${escapeHtml(item.original)}">${icon("undo-2")}Restore</button></div>`).join("");
    return `
      <h3>Dismissed</h3>${dismissedRows || '<p class="nothing">Nothing dismissed.</p>'}
      <h3>Fixed</h3>${fixedRows || '<p class="nothing">Nothing fixed yet.</p>'}
      <p class="dash-note">The fixed list clears when you reload. Dismissed suggestions stay hidden until you bring them back here or in Settings.</p>`;
  }

  function renderDash() {
    clearFocusedText();
    const counts = { suggestions: suggestions.length, history: fixed.length + dismissed.size };
    const body = { suggestions: suggestionsTab, stats: statsTab, history: historyTab }[dashTab]();
    const tabs = Object.entries(DASH_TABS).map(([key, label]) => `
      <button class="tab" role="tab" type="button" data-tab="${key}" aria-selected="${key === dashTab}" aria-controls="dash-panel" tabindex="${key === dashTab ? 0 : -1}">${label}${counts[key] ? ` <span class="count">${counts[key]}</span>` : ""}</button>`).join("");
    dashCard.innerHTML = `
      <div class="dash-head"><strong>Nitpicky</strong><button class="close" data-action="close" type="button" aria-label="Close">${icon("x")}</button></div>
      <div class="tabs" role="tablist" aria-label="Summary">${tabs}</div>
      <div class="dash-body" id="dash-panel" role="tabpanel">${body}</div>
      <div class="dash-box">${neverBoxHtml()}</div>
      ${dashTab === "suggestions" && suggestions.some(inScope) ? `<div class="dash-foot">
        <button class="primary" data-action="review" type="button">${icon("list-checks")}Review one by one</button>
        ${isDocs(field) || !suggestions.some((s) => inScope(s) && sure(s)) ? "" : `<button class="secondary" data-action="accept-all" type="button">Accept ${dashScope || !suggestions.every(sure) ? suggestions.filter((s) => inScope(s) && sure(s)).length : "all"}</button>`}
      </div>` : ""}`;
    placeDash();
  }

  function switchTab(key) {
    const focused = dashHasFocus();
    dashTab = key;
    renderDash();
    if (focused) dashCard.querySelector(`[data-tab="${key}"]`).focus();
    // The panel keeps its size between tabs, so only the contents move.
    if (!calm()) {
      dashCard.querySelector(".dash-body").animate([{ opacity: 0, transform: "translateY(6px)" }, { opacity: 1, transform: "none" }],
        { duration: 180, easing: "ease-out" });
    }
  }

  dashCard.addEventListener("keydown", (event) => {
    if (!event.target.closest(".tab") || !["ArrowLeft", "ArrowRight"].includes(event.key)) return;
    event.preventDefault();
    const keys = Object.keys(DASH_TABS), step = event.key === "ArrowRight" ? 1 : -1;
    switchTab(keys[(keys.indexOf(dashTab) + step + keys.length) % keys.length]);
  });

  function placeDash() {
    if (dashCard.hidden || pill.hidden) return;
    const rect = pillBox(), width = dashCard.offsetWidth || 320;
    // Open towards the side with room, and scroll inside the panel rather than cover the pill.
    dashCard.style.maxHeight = "";
    const full = dashCard.offsetHeight || 260, spaceAbove = rect.top - 16, spaceBelow = innerHeight - rect.bottom - 16;
    const up = spaceAbove >= full || spaceAbove >= spaceBelow, height = Math.min(full, up ? spaceAbove : spaceBelow);
    dashCard.style.maxHeight = `${height}px`;
    dashCard.style.left = `${Math.max(8, Math.min(rect.right - width, pageWidth() - width - 8))}px`;
    dashCard.style.top = `${up ? rect.top - height - 8 : rect.bottom + 8}px`;
    dashCard.style.setProperty("--origin", up ? "bottom right" : "top right");
  }

  const focusDash = () => (dashCard.querySelector(".primary") || dashCard.querySelector(`[data-tab="${dashTab}"]`)).focus();

  const dashHasFocus = () => dashCard.contains(shadow.activeElement);

  // With the mouse the cursor stays in the writer's box (takeFocus false): many editors redraw their placeholder when they lose it, which looked like
  // typing and closed the summary at once.
  function openDash(takeFocus = true) {
    closeCard(false);
    hideRewrite();
    rewriteButton.hidden = true;
    dashTab = "suggestions";
    dashScope = pillSelection;
    dashCard.hidden = false;
    renderDash();
    pill.setAttribute("aria-expanded", "true");
    if (takeFocus) focusDash();
  }

  function closeDash(returnFocus = true) {
    if (dashCard.hidden) return;
    clearFocusedText();
    animateOut(dashCard);
    dashCard.hidden = true;
    pill.setAttribute("aria-expanded", "false");
    if (returnFocus && field) field.focus();
    dashScope = null;
    updatePillSelection();
    applyWaitingUpdate();
  }

  // Last to first, so each change leaves the positions of the ones still to come where they were.
  function acceptAll() {
    const picks = suggestions.filter((s) => inScope(s) && sure(s)).sort((a, b) => b.start - a.start), text = getText(field);
    closeDash(false);
    for (const s of picks) {
      share(text, s, "accepted");
      fixed.unshift({ original: text.slice(s.start, s.end), replacement: s.replacement });
      replaceText(field, s.start, s.end, s.replacement);
    }
    pillSelection = null;
    runCheck();
    announce(`${plural(picks.length, "change")} applied. Undo removes them one at a time.`);
  }

  const rowSuggestion = (event) => suggestions[event.target.closest?.(".suggestion")?.dataset.index];
  const showRowText = (event) => { const s = rowSuggestion(event); if (s) focusText(s); };
  const hideRowText = (event) => { if (rowSuggestion(event)) clearFocusedText(); };
  dashCard.addEventListener("mousedown", (event) => event.preventDefault());  // the cursor stays in the box, as with the pill
  dashCard.addEventListener("pointerover", showRowText);
  dashCard.addEventListener("pointerout", hideRowText);
  dashCard.addEventListener("focusin", showRowText);
  dashCard.addEventListener("focusout", hideRowText);

  dashCard.addEventListener("click", (event) => {
    const tab = event.target.closest("[data-tab]");
    if (tab) { switchTab(tab.dataset.tab); return; }
    const button = event.target.closest("[data-action]");
    if (!button) return;
    if (button.dataset.action === "close") closeDash();
    if (button.dataset.action === "fix-model") { closeDash(); openFix("model"); }
    if (button.dataset.action === "add-model") { closeDash(); try { chrome.runtime.sendMessage({ type: "nitpicky-add-model" })?.catch(() => {}); } catch {} }
    if (button.dataset.action === "never-box") neverCheckBox();
    if (button.dataset.action === "review") openCard(Math.max(0, suggestions.findIndex(inScope)));
    if (button.dataset.action === "accept-all") acceptAll();
    if (button.dataset.action === "read-text") {
      const text = dashScope ? dashScope.text : visibleText();
      closeDash();
      toggleReading(text);
    }
    if (button.dataset.action === "unsure") {
      const focused = dashHasFocus();
      unsureField = unsureField === field ? null : field;
      runCheck();
      if (focused) dashCard.querySelector('[data-action="unsure"]')?.focus();
    }
    if (button.dataset.action === "show-all") {
      const focused = dashHasFocus();
      dashScope = null;
      renderDash();
      if (focused) focusDash();
    }
    if (button.dataset.action === "open") {
      // Closing can apply a waiting model update and reorder the list, so find this suggestion again afterwards.
      const s = suggestions[Number(button.dataset.index)];
      closeDash(false);
      openCard(Math.max(0, suggestions.findIndex((o) => o.start === s.start && o.replacement === s.replacement)));
    }
    if (button.dataset.action === "restore") {
      const [key, item] = [...dismissed.entries()][Number(button.dataset.index)];
      dismissed.delete(key);
      if (NM && item.key) {
        memoryChanged({ ignored: memory.ignored.filter((i) => (typeof i === "string" ? i : i?.key) !== item.key) });
        NM.unignore(item.key);
      }
      runCheck();
      announce("Suggestion restored.");
      focusDash();
    }
  });

  // Dotting the i's: the nib glides in, inks each bare i in turn, then lifts away.
  function animateLogo() {
    if (calm()) return;
    const nib = pill.querySelector(".logo-nib"), dots = [...pill.querySelectorAll(".logo-dot")];
    // Let a running animation finish, so repeat clicks don't make the pen jump.
    if (nib.getAnimations().length) return;
    const u = LOGO_UNIT, [a, b] = dots.map((dot) => { const box = dot.getBBox(); return { x: box.x + box.width / 2, y: box.y + box.height / 2 }; });
    const touch = (dot) => ({ x: dot.x + 2.5 * u, y: dot.y - 3.5 * u });
    const [viewLeft, , viewWidth] = LOGO_VIEW.split(" ").map(Number), offPage = viewLeft + viewWidth + 14 * u;
    const start = { x: offPage, y: a.y - 24 * u }, end = { x: offPage, y: a.y - 32 * u };

    // One continuous path, so the pen never changes speed suddenly. It only stops where it touches the page.
    const easeOut = (u) => Math.sin((Math.PI / 2) * u), easeIn = (u) => 1 - Math.cos((Math.PI / 2) * u), easeBoth = (u) => u * u * (3 - 2 * u);
    const moves = [
      { from: 0, to: 760, a: start, b: touch(a), ease: easeOut, arc: 5 },
      { from: 760, to: 980, a: touch(a), b: touch(a), press: true },
      { from: 980, to: 1420, a: touch(a), b: touch(b), ease: easeBoth, arc: 13 },
      { from: 1420, to: 1640, a: touch(b), b: touch(b), press: true },
      { from: 1640, to: 2400, a: touch(b), b: end, ease: easeIn, arc: 7 },
    ];
    const duration = 2400, frame = 16, speed = 2.7;  // the times above, played 2.7 times as fast: 0.9 s in all
    const position = (t) => {
      const move = moves.find((m) => t <= m.to) || moves[moves.length - 1];
      const u = Math.min(1, Math.max(0, (t - move.from) / (move.to - move.from)));
      if (move.press) {
        // The pen settles onto the page, and the tip gives slightly under the pressure.
        const give = Math.sin(Math.PI * u);
        return { x: move.a.x - give * .5 * u, y: move.a.y + give * 1.4 * u, press: give };
      }
      const k = move.ease(u);
      return { x: move.a.x + (move.b.x - move.a.x) * k, y: move.a.y + (move.b.y - move.a.y) * k - Math.sin(Math.PI * k) * move.arc * u, press: 0 };
    };
    const keyframes = [];
    for (let t = 0; t <= duration; t += frame) {
      const here = position(t), next = position(t + frame);
      const speed = Math.min(1, Math.hypot(next.x - here.x, next.y - here.y) / (7 * u));
      // The pen leans into its travel and straightens as it slows.
      const lean = -9 * Math.sin((Math.PI / 2) * speed) + here.press * 2.5;
      const opacity = Math.min(1, t / 260, (duration - t) / 340);
      keyframes.push({ transform: `translate(${here.x.toFixed(2)}px, ${here.y.toFixed(2)}px) rotate(${lean.toFixed(2)}deg)`, opacity: Number(opacity.toFixed(3)), offset: t / duration });
    }
    if (keyframes[keyframes.length - 1].offset !== 1) keyframes.push({ ...keyframes[keyframes.length - 1], offset: 1 });
    nib.animate(keyframes, { duration, easing: "linear" }).playbackRate = speed;

    // The old dots shrink away, then ink spreads from the tip as it touches the page.
    [[dots[0], 780], [dots[1], 1440]].forEach(([dot, ink]) => dot.animate([
      { transform: "scale(1)", offset: 0, easing: "ease-in" },
      { transform: "scale(0)", offset: 200 / duration },
      { transform: "scale(0)", offset: ink / duration, easing: "cubic-bezier(.2, .7, .3, 1)" },
      { transform: "scale(1)", offset: (ink + 300) / duration },
      { transform: "scale(1)", offset: 1 },
    ], { duration }).playbackRate = speed);
  }

  pill.addEventListener("mousedown", (event) => event.preventDefault()); // keeps the writer's selection
  pill.addEventListener("click", (event) => {
    if (dict) { requestStop(); return; }
    if (dictUndoable) { undoDictation(); return; }
    if (dictFix) { showDictNote(""); openFix("dictation"); return; }
    if (dictPending) { copyPending(); return; }
    if (reading()) { stopReading(); return; }
    if (!dashCard.hidden) { closeDash(); return; }
    if (job && rewriteCard.hidden) { showJob(); return; }
    animateLogo();  // on opening only: on every click it got repetitive
    openDash(event.detail === 0);  // detail 0: the keyboard
  });

  // --- Rewrite, only ever on explicit request

  const rewriteLabel = rewriteButton.innerHTML;
  function updateRewriteButton() {
    if (!field || !fixCard.hidden || !rewriteCard.hidden || !dashCard.hidden || !sourcesCard.hidden) { rewriteButton.hidden = true; return; }
    const offsets = getSelectionOffsets(field);
    const selected = offsets ? getText(field).slice(...offsets) : "";
    if (selected.trim().split(/\s+/).length < MIN_REWRITE_WORDS) { rewriteButton.hidden = true; selectionRange = null; return; }
    selectionRange = offsets;
    if (!isDocs(field)) renderMirror();
    // Docs: words that can't be placed on the drawn page (a line that is there twice, or scrolled away) get the buttons by the pill.
    const rect = rectFor(field, ...offsets) || (isDocs(field) ? pillBox() : null);
    if (!rect) return;
    rewriteButton.hidden = false;
    const label = job && job.state !== "failed" ? `${icon("pen-line")}${job.state === "ready" ? "Rewrite ready" : "Rewriting…"}` : rewriteLabel;
    if (rewriteButton.dataset.label !== label) { rewriteButton.dataset.label = label; rewriteButton.innerHTML = label; }
    rewriteButton.classList.toggle("rewrite-off", settings.rewriteEnabled === false);
    rewriteButton.style.left = `${Math.max(4, Math.min(rect.left, innerWidth - 90))}px`;
    rewriteButton.style.top = `${Math.max(4, Math.min(rect.top > 44 ? rect.top - 38 : rect.bottom + 8, innerHeight - 40))}px`;
    // The extra buttons follow Rewrite in a row, and each one is only there if it's turned on.
    sourcesButton.hidden = !settings.citations;
    readButton.hidden = !settings.readAloud;
    let left = parseFloat(rewriteButton.style.left) + (rewriteButton.offsetWidth ? rewriteButton.offsetWidth + 6 : 0);
    for (const button of [sourcesButton, readButton]) {
      if (button.hidden) continue;
      button.style.left = `${left}px`;
      button.style.top = rewriteButton.style.top;
      left += button.offsetWidth + 6;
    }
  }

  function changedShare(before, after) {
    const a = before.split(/\s+/), b = new Set(after.split(/\s+/));
    return Math.round((100 * a.filter((w) => !b.has(w)).length) / Math.max(a.length, 1));
  }

  // The rewrite that runs, or whose result waits for an answer. It belongs to the page, not to its card: the card going away (Escape, another card,
  // leaving the box) only hides it, the pill says how far it is and brings it back. Stop, Keep original and Replace end it.
  // { field, original, range, state: "working" | "ready" | "failed", result, forced, note, missing, began, part, parts, share, first, clock }
  let job = null;
  // The box the words are in; if the page took it away (some editors rebuild theirs), the one in use now.
  const jobBox = () => (job.field.isConnected ? job.field : field);
  const jobRange = () => (jobBox() ? rewriteRangeNow(job.original, job.range, jobBox()) : null);
  const rewriteShell = (body, actions) => `<div class="label"><span>Rewrite selection</span></div>${body}<div class="actions">${actions}</div>`;
  const keepButton = () => `<button class="secondary" data-action="keep" type="button">${icon("undo-2")}Keep original</button>`;
  // The result card's main buttons: Replace where the text can be changed, and Copy in Google Docs, where a paste sometimes can't do it.
  const resultButtons = (original, text, stale = false) => {
    const can = tools.docsCard(isDocs(field), settings.gdocsAccept), unchanged = text === original, noReplace = stale || unchanged;
    if (isDocs(field) && !tools.docsEdits(original, text)) can.accept = false;  // its paragraphs aren't the document's any more
    if (stale) can.copy = true;  // it can't go in, but it isn't lost
    const off = (no) => (no ? 'disabled style="opacity:.5"' : "");
    return `${can.accept ? `<button class="primary" data-action="replace" type="button" ${off(noReplace)}>${icon("check")}Replace</button>` : ""}${
      can.copy ? `<button class="${can.accept ? "secondary" : "primary"}" data-action="copy-rewrite" type="button" ${off(unchanged)}>${icon("copy")}Copy</button>` : ""}`;
  };
  const MISSING_REWRITER = `<p class="reason">Rewrites come from the Nitpicky desktop app, and it isn't running. Start it, then try again. Nothing you write leaves this computer.</p>
    <details class="reason"><summary>Without the desktop app</summary>Run <code>llama-server -m nitpicky-rewriter-2b.Q8_0.gguf --cache-ram 0 --parallel 4 --ctx-size 8192</code> (llama.cpp build 12855 or newer), or use <code>nitpicky-rewriter-4b-rs4d.Q8_0.gguf</code>
    for slower, fuller rewrites.</details>`;
  // The result with the words that changed marked, so the writer can check them (nothing is replaced until Replace).
  const marked = (original, text) => tools.rewriteMarks(original, text).map((p) => (p.removed ? `<del title="Removed from your text">${escapeHtml(p.removed)}</del>` : p.changed ? `<mark>${escapeHtml(p.text)}</mark>` : escapeHtml(p.text))).join("");
  const MORE_BUTTON = `<button class="secondary" data-action="more" type="button">${icon("refresh-cw")}Rewrite more</button>`;
  // The card with a result in it. `note`: a line under the text (already HTML); `forced`: this is a "Rewrite more" version.
  function showRewriteResult(original, result, { stale = false, note = "", forced = false } = {}) {
    const unchanged = result.text === original, failed = result.problems.flat();
    rewriteCard.innerHTML = rewriteShell(`<div class="result">${marked(original, result.text)}</div>
      <p class="reason">${unchanged ? "No change suggested." : `About ${changedShare(original, result.text)}% of your words change.`}</p>
      ${forced ? `<p class="reason">A freer rewrite. Check the highlighted changes: it can change the meaning more often than the first one.</p>` : ""}
      ${note}
      ${failed.length ? `<p class="problems">No rewrite passed the checks: ${escapeHtml(failed[0])} Read it before you use it.</p>` : ""}
      ${stale ? `<p class="reason">The text changed while it was rewriting, so this can't replace it. You can still copy it.</p>` : ""}`,
      `${resultButtons(original, result.text, stale)}${result.canForce && !stale ? MORE_BUTTON : ""}${keepButton()}`);
    rewriteCard.dataset.result = result.text;
  }

  // How far it is, and how long it has left once its own pace is known.
  const jobPercent = () => tools.rewriteProgress(job).percent;
  const jobLabel = () => (job.state === "working" ? `Rewriting…${jobPercent() === null ? "" : ` ${jobPercent()}%`}` : job.state === "ready" ? "Rewrite ready" : "Rewrite failed");
  const jobLine = () => tools.rewriteLine(job, Boolean(job.result));

  function showProgress() {
    if (job?.state !== "working") return;
    if (!rewriteCard.hidden && rewriteCard.querySelector(".progress")) {
      rewriteCard.querySelector(".progress-line").textContent = jobLine();
      rewriteCard.querySelector(".progress").classList.toggle("unknown", jobPercent() === null);
      rewriteCard.querySelector(".progress i").style.width = jobPercent() === null ? "" : `${jobPercent()}%`;
      showLive();
    }
    placePill();
    updateRewriteButton();
  }

  // A text in several parts: each one shows as it is done, its changes marked; then the part now in work, and the writer's own words still to do.
  function showLive() {
    if (job.parts < 2 || job.result || !job.soFar) return;
    let live = rewriteCard.querySelector(".live");
    if (live?.dataset.part === String(job.part)) return;
    if (!live) {
      rewriteCard.querySelector(".progress").insertAdjacentHTML("afterend", `<div class="result live"></div>`);
      live = rewriteCard.querySelector(".live");
    }
    const done = (text) => text.slice(0, text.length - job.rest.length), follow = Math.abs(live.scrollTop - (live.dataset.at || 0)) < 4;
    live.dataset.part = job.part;
    live.innerHTML = `${marked(done(job.original), done(job.soFar.text))}<span class="doing">${escapeHtml(job.rest.slice(0, job.length))}</span><span class="todo">${escapeHtml(job.rest.slice(job.length))}</span>`;
    if (job.part > 1 && !rewriteCard.querySelector('[data-action="keep-parts"]')) {
      rewriteCard.querySelector(".actions").insertAdjacentHTML("beforeend", `<button class="secondary" data-action="keep-parts" type="button">${icon("check")}Keep finished parts</button>`);
    }
    placeJobCard();
    if (follow) {  // the part being rewritten stays in view, unless the writer scrolled somewhere else
      live.scrollTop = live.querySelector(".doing").offsetTop - live.clientHeight / 2;
      live.dataset.at = live.scrollTop;
    }
  }

  function placeJobCard() {
    const range = jobRange();
    placeCard(rewriteCard, (range && jobBox() === field && rectFor(field, ...range)) || pillBox());
  }

  // Stops the rewrite (or it stopped by itself: `why`); the parts done so far become the result. The run it replaces sees another job, so its late
  // answer is dropped.
  function keepParts(why = "Stopped early") {
    const { field: box, range, original, soFar, part, parts, clock } = job;
    clearInterval(clock);
    const note = `${why}, so ${part === parts ? `part ${part} is` : `parts ${part} to ${parts} are`} unchanged.`;
    job = { field: box, range, original, state: "ready", result: soFar, note: `<p class="reason">${note}</p>` };
    showJob();
    announce(note);
    rewriteCard.querySelector(".actions button:not(:disabled)")?.focus();
  }

  // The job's card as it is now: how far it is, the result, or what went wrong.
  function showJob() {
    const bar = () => `<p class="reason progress-line">${jobLine()}</p><div class="progress${jobPercent() === null ? " unknown" : ""}" aria-hidden="true"><i${jobPercent() === null ? "" : ` style="width:${jobPercent()}%"`}></i></div>`;
    if (!rewriteCard.hidden || otherCardOpen() || openIndex >= 0) { closeCard(false); closeDash(false); closeSources(); }
    delete rewriteCard.dataset.result;
    rewriteCard.dataset.original = job.original;
    if (job.result) {
      showRewriteResult(job.original, job.result, { stale: !jobRange(), note: job.note, forced: job.forced });
      if (job.state === "working") {  // "Rewrite more": the version before stays, and can be read, meanwhile
        rewriteCard.querySelector(".reason").insertAdjacentHTML("afterend", bar());
        rewriteCard.querySelectorAll(".actions button").forEach((b) => { if (b.dataset.action !== "keep") b.disabled = true; });
      }
    } else if (job.state === "working") {
      rewriteCard.innerHTML = rewriteShell(`${bar()}<p class="reason">You can keep writing. The pill shows when it's ready.</p>`,
        `<button class="secondary" data-action="hide" type="button">Hide</button><button class="secondary" data-action="stop" type="button">${icon("x")}Stop</button>`);
    } else rewriteCard.innerHTML = rewriteShell(job.missing ? MISSING_REWRITER : `<p class="reason">The rewriter didn't answer. Your text is unchanged.</p>`, keepButton());
    rewriteCard.hidden = false;
    rewriteButton.hidden = true;
    if (job.state === "working") showLive();
    placeJobCard();
    placePill();
  }

  // Ends the rewrite for good. An answer that comes later finds another job, or none, and is dropped.
  function endJob() {
    if (!job) return;
    clearInterval(job.clock);
    job = null;
    placePill();
  }

  // Runs the job: a first rewrite, or ("force") "Rewrite more": the same words again, freer (Change: high, sampled, up to six tries), keeping the
  // passages where nothing different was found. That is opt-in only; if nothing is found the result stays as it was and says so.
  async function runJob(mode) {
    const run = job, again = mode === "force";
    Object.assign(run, { state: "working", note: "", part: 1, parts: 1, share: 0, first: null, began: Date.now() });
    run.clock = setInterval(showProgress, 1000);
    showJob();
    let result = null, error = null;
    try {
      result = await tools.rewriteWithModel(run.original, () => run !== job, (t) => engine.grammarErrors(t, { rules: ruleOverrides }), { mode, fallback: run.result?.chunks,
        onPart: (at) => { if (run === job) { Object.assign(run, at); showProgress(); } },
        onShare: (share) => { if (run === job) { Object.assign(run, tools.rewriteShare(run, share)); showProgress(); } } });
    } catch (e) { error = e; }
    if (run !== job) return;
    if (error && !again && run.part > 1) return keepParts("The rewriter stopped answering");
    clearInterval(run.clock);
    run.state = again || !error ? "ready" : "failed";
    run.missing = Boolean(error?.missing);
    if (again && error) run.note = `<p class="reason">The rewriter didn't answer, so this is still the version above.</p>`;
    else if (again && !result.forced) run.note = `<p class="reason">Couldn't find a different version.</p>`;
    else if (again) Object.assign(run, { result: { ...result, canForce: true }, forced: true });
    else if (!error) run.result = result;
    announce(jobLabel());
    if (rewriteCard.hidden) { placePill(); updateRewriteButton(); return; }
    showJob();
    // The keyboard goes to the result only if the writer is still where they asked for it, not if they went on writing.
    const now = field && getSelectionOffsets(field), still = document.activeElement === host || (run.field === field && now?.[0] === run.range[0] && now?.[1] === run.range[1]);
    if (still) rewriteCard.querySelector(".actions button:not(:disabled)")?.focus();
  }

  function showModelRewrite() {
    // One at a time, and none is lost: while one runs or waits out of sight, the button shows that one.
    if (job && job.state !== "failed" && rewriteCard.hidden) { showJob(); return; }
    endJob();
    const range = [...selectionRange];
    job = { field, range, original: getText(field).slice(...range) };
    runJob(settings.rewriteFast ? "retry" : "best4");
  }

  // Where the rewritten text is now: where it was, or its one place if the writer typed earlier in the box (as jobRange does).
  function rewriteRangeNow(original, range, box) {
    const current = getText(box);
    if (current.slice(...range) === original) return range;
    const at = current.indexOf(original);
    return at >= 0 && current.indexOf(original, at + 1) < 0 ? [at, at + original.length] : null;
  }

  // The card goes away. A rewrite that runs, or waits for an answer, stays with the pill.
  function hideRewrite(returnFocus = false) {
    animateOut(rewriteCard);
    rewriteCard.hidden = true;
    if (returnFocus && field) field.focus();
    if (job) { placePill(); updateRewriteButton(); }
  }

  function closeRewrite(returnFocus = false) {
    endJob();
    hideRewrite(returnFocus);
  }

  // Google Docs: the bridge pastes the changed words, a paragraph at a time, and refuses if the text there is no longer what was rewritten. Then
  // the card stays, says so, and still has Copy.
  async function replaceInDocs(range, button) {
    const original = getText(field).slice(...range), result = rewriteCard.dataset.result, edits = tools.docsEdits(original, result) || [], run = job;
    let done = 0;
    button.disabled = true;
    for (const e of edits) {
      if (done) await docs.refresh();  // the text as the last paste left it
      if (!(await docs.replace(range[0] + e.start, range[0] + e.end, e.text, e.original))) break;
      done++;
    }
    if (!done || done < edits.length) {
      const said = done ? `Google Docs took ${done} of ${edits.length} paragraphs. Press Ctrl+Z in the document to undo them, or copy the rest.` : "Google Docs didn't take that. Copy it instead.";
      announce(said);
      if (run === job && !rewriteCard.hidden) rewriteCard.querySelector(".result").insertAdjacentHTML("afterend", `<p class="reason">${said}</p>`);
      return;
    }
    closeRewrite();
    fixed.unshift({ original, replacement: result });
    selectionRange = null;
    announce("Selection rewritten.");
  }

  rewriteButton.addEventListener("mousedown", (event) => event.preventDefault());
  rewriteButton.addEventListener("click", showModelRewrite);
  rewriteCard.addEventListener("click", (event) => {
    const button = event.target.closest("button");
    if (!button || button.disabled) return;
    if (button.dataset.action === "keep") closeRewrite(true);
    if (button.dataset.action === "stop") closeRewrite(true);
    if (button.dataset.action === "hide") hideRewrite(true);
    if (button.dataset.action === "keep-parts") keepParts();
    if (button.dataset.action === "more" && job?.result?.canForce) runJob("force");
    if (button.dataset.action === "copy-rewrite") copyText(rewriteCard.dataset.result, button);
    if (button.dataset.action === "replace") {
      const range = job ? jobRange() : selectionRange, box = job ? jobBox() : field, result = rewriteCard.dataset.result;
      if (!range) { // the rewritten words were changed meanwhile: never overwrite newer typing, and say so
        button.disabled = true;
        button.style.opacity = ".5";
        rewriteCard.querySelector(".result")?.insertAdjacentHTML("afterend", `<p class="reason">The text changed while it was rewriting, so this can't replace it.</p>`);
        return;
      }
      if (isDocs(field)) { replaceInDocs(range, button); return; }
      closeRewrite();
      if (box !== field) useField(box);  // the writer went to another box meanwhile
      fixed.unshift({ original: getText(field).slice(...range), replacement: result });
      replaceText(field, ...range, result);
      selectionRange = null;
      runCheck();
      announce("Selection rewritten.");
    }
  });

  // --- Read aloud, on this computer. The extension's voice sends its progress back here.

  const VOICE_PILL = { loading: "Loading voice… click to stop", speaking: "Reading… click to stop", failed: "Voice failed" };
  const VOICE_SAID = { loading: "Loading voice", speaking: "Reading", failed: "Voice failed" };
  let voiceWarmed = false, voiceState = "idle", voiceTimer = 0, wordVoice = "idle", voiceForWord = false;
  const voiceIcon = globalThis.NitpickyIcons.voiceHtml, reading = () => voiceState === "loading" || voiceState === "speaking";
  // What the Read aloud buttons show: the speaker, the loading arcs or the bars, and the words with them. A click on one while it reads stops it.
  const voiceInner = () => `${voiceIcon(voiceState)}${reading() ? (voiceState === "loading" ? "Loading voice" : "Reading") : "Read aloud"}`;
  const voiceLabelAttr = () => `aria-label="${reading() ? "Stop reading" : "Read aloud"}"`;

  function setVoiceState(state) {
    const changed = state !== voiceState;
    voiceState = state;
    clearTimeout(voiceTimer);
    // A problem shows for a moment, then the pill goes back to normal.
    if (state === "failed") voiceTimer = setTimeout(() => setVoiceState("idle"), 4000);
    if (voiceForWord) wordVoice = reading() ? state : "idle";
    if (!reading()) voiceForWord = false;
    paintVoice();
    if (changed && VOICE_SAID[state]) announce(VOICE_SAID[state]);
    if (field) placePill();
  }

  // Every Read aloud button, as one moment: set right in the click that starts or stops a reading, never waiting for the engine's reply.
  function paintVoice() {
    for (const button of [readButton, dashCard.querySelector('[data-action="read-text"]')]) {
      if (!button) continue;
      button.innerHTML = voiceInner();
      button.setAttribute("aria-label", reading() ? "Stop reading" : "Read aloud");
    }
    pill.querySelector(".pill-voice").innerHTML = reading() ? voiceIcon(voiceState) : "";
    const play = wordCard.querySelector(".word-play");
    if (play) {
      play.innerHTML = voiceIcon(wordVoice);
      play.setAttribute("aria-label", wordVoice === "idle" ? "Hear " + ((wordSpot?.shown ?? wordSpot?.entry)?.word ?? "word") : wordVoice === "speaking" || voiceForWord ? "Stop reading" : "Loading recording");
    }
  }

  function readAloud(text) {
    setVoiceState("loading");
    tools.speak(text).then((reply) => {
      if (voiceState === "loading" && (reply === null || reply?.ok === false)) setVoiceState("failed");
    });
  }

  function stopReading() {
    tools.stopSpeaking();
    setVoiceState("idle");
  }

  const toggleReading = (text) => (reading() ? stopReading() : readAloud(text));

  // What the popup asks this page. Its Home screen: the field's counts and words (null with no text box in use), and Review all,
  // which opens the summary as a click on the pill does. Also callable directly, so the demo's selftest can check it.
  function handle(message) {
    if (message.type === "nitpicky-recording-ended" && message.playback && message.playback === playback) endWord();
    if (message.type === "nitpicky-voice-state") setVoiceState(message.state);
    if (message.type === "nitpicky-rewrite-words") return { go: tools.rewriteWords(message.id, message.n) };
    if (message.type === "nitpicky-dictation") dictationEvent(message);
    if (message.type === "nitpicky-counts") {
      if (!field) return null;
      return { fixes: suggestions.filter((s) => !amber(s)).length, suggestions: suggestions.filter(amber).length, words: tools.textStats(getText(field)).words, status: checkStatus() ?? null };  // status: as the pill, never "Looks good" about unread text
    }
    if (message.type === "nitpicky-review") {
      if (!field || pill.hidden) return { opened: false };
      openDash();
      return { opened: true };
    }
    return undefined;
  }
  globalThis.__nitpickyHandle = handle;
  if (globalThis.chrome?.runtime?.onMessage) {
    chrome.runtime.onMessage.addListener((message, sender, reply) => {
      const answer = handle(message);
      if (answer !== undefined) reply(answer);
    });
  }

  readButton.addEventListener("mousedown", (event) => event.preventDefault());
  readButton.addEventListener("click", () => { if (pillSelection || reading()) toggleReading(pillSelection?.text); });

  // --- Dictation. The mic beside the pill starts it; the microphone and the speech model are the offscreen page's (background.js decides the
  // route and the gates, and passes its events here). While listening the pill itself widens to the wave and the clock, and with "In the bar" two lines of live
  // words. "Type them into the app" types the settled words into the field they started in; on release the cleaned text goes in, or replaces the typed span
  // only if the field still holds it, unchanged, at that place (else "Kept as typed."). Escape stops and writes nothing.

  const DICT_REFUSED = { off: "Dictation is off.", private: "Dictation is off in private windows.", site: "Nitpicky is off on this site.", password: "Dictation doesn't record into a password field." };
  const DICT_NOTE_MS = 3500, DICT_UNDO_MS = 5000;
  const DR = globalThis.NitpickyDictationRoute;
  let dict = null, dictNote = "", dictNoteTimer = 0, dictPending = "", waveFrame = 0;
  // Voice commands and email layout run at delivery, on the cleaned text, because only here is the field known. lastDictation: the text the last dictation put in, and
  // where (a command may edit that and nothing else). undoRecord: what the last command changed, to put back. undoable: its note is showing with Undo.
  let lastDictation = null, undoRecord = null, dictUndoable = false;
  let dictFix = false;  // the note showing is an error: the pill opens dictation's troubleshooting page
  const useDictation = () => Boolean(DR) && (Boolean(globalThis.chrome?.runtime?.id) || demoOptions.has("dictation"));
  const dictSettings = () => DR.normalize(settings.dictation);
  const dictGate = () => DR.gates({ settings: dictSettings(), incognito: Boolean(globalThis.chrome?.extension?.inIncognitoContext), siteAllowed: isActive(),
    field: field && { type: field.type, autocomplete: field.getAttribute?.("autocomplete") || "" } });
  const micAllowed = () => useDictation() && !!field && !dict && dictGate() === null;
  const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;
  const dictLabel = () => dict.starting ? "Starting dictation. Click to stop." : (dict.state === "writing" ? DICT.writing : `${DICT.listening.replace("…", "")} ${clock(dict.seconds)}. Click to stop.`);
  const holds = (d) => getText(d.field).slice(d.at, d.at + d.typed.length) === d.typed;
  const dictMessage = (action, extra = {}) => { try { chrome.runtime.sendMessage({ type: "nitpicky-dictate", action, id: dict?.id, ...extra })?.catch?.(() => {}); } catch {} };
  // How long the offscreen page may say nothing before the dictation is given up (it died, or the browser closed it): while listening it sends an event every 50 ms; while
  // writing, the desktop route alone may take 90 s. A test shortens them.
  const dictLimits = { listening: 30_000, writing: 120_000 };
  const newId = () => `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;

  // From where the pill was drawn to where it rests now, size and place in one animation: placePill's glide sets the same transform, so the two never run together.
  const GROW_MS = 240;
  function growPill(before, duration = GROW_MS) {
    pill.getAnimations().filter((a) => a.id === "morph" || a.id === "glide").forEach((a) => a.cancel());
    const after = pill.getBoundingClientRect();
    pill.animate([
      { width: `${before.width}px`, height: `${before.height}px`, transform: `translate(${before.left - after.left}px, ${before.top - after.top}px)`, overflow: "hidden" },
      { width: `${after.width}px`, height: `${after.height}px`, transform: "none", overflow: "hidden" },
    ], { duration, easing: "cubic-bezier(.2, .9, .3, 1)" }).id = "morph";
  }

  // The pill growing into the bar and back: the size and place glide, the parts fade in (as a card does when its contents change).
  function morphPill(change) {
    if (pill.hidden || calm()) { change(); return; }
    const before = pill.getBoundingClientRect();
    change();
    if (pill.hidden) return;
    growPill(before);
    for (const child of pill.querySelectorAll(".pill-dictation > *, .pill-text, .pill-undo")) child.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, easing: "ease-out" });
  }

  // The pill's classes and parts for the dictation's state.
  function syncDictation() {
    const on = !!dict;
    pill.classList.toggle("words", on && (dict.mode === "bar" || !!dict.liveOff));  // the small bar grows for the line that says the live words stopped
    pill.classList.toggle("starting", on && dict.starting);
    pill.classList.toggle("writing", on && dict.state === "writing");
    pill.classList.toggle("still", on && calm());
    if (on) renderDictation();
    placePill();
  }

  let shownWords = "";
  function renderDictation() {
    pill.querySelector(".dict-clock").textContent = dict.starting ? "…" : clock(dict.seconds);
    const box = pill.querySelector(".dict-words"), p = box.querySelector("p");
    const text = dict.starting ? "|Starting…" : dict.state === "writing" ? "|" + DICT.writing : dict.settled === undefined ? "|" + (dict.liveOff ? DICT.slow : DICT.listening) : `${dict.settled}|${dict.guessing || ""}`;
    if (text === shownWords) return;
    shownWords = text;
    const [settled, guess] = text.split("|");
    p.replaceChildren();
    const quiet = text.startsWith("|") && (dict.state === "writing" || dict.settled === undefined);
    if (quiet) { const q = document.createElement("span"); q.className = "quiet"; q.textContent = guess; p.append(q); }
    else {
      const a = document.createElement("span"), b = document.createElement("span");
      a.className = "settled"; b.className = "guess";
      a.textContent = settled; b.textContent = guess;
      p.append(a, settled && guess ? " " : "", b);
    }
    // Two lines show: the newest at the bottom, older ones lifted out under a soft fade.
    const lift = Math.max(0, Math.round(p.offsetHeight - box.clientHeight));
    p.style.transition = quiet ? "none" : "";  // Listening… and Writing… are new lines, not the lifted words sliding back
    p.style.transform = `translateY(-${lift}px)`;
    box.classList.toggle("scrolled", lift > 0);
  }

  // The wave: five bars that follow the mic level, each a little behind and with its own shimmer; a frame loop only while listening, never under reduced motion.
  function startWave() {
    cancelAnimationFrame(waveFrame);
    if (calm()) return;
    const bars = [...pill.querySelectorAll(".dict-wave i")], heights = bars.map(() => 4);
    let last = performance.now();
    const frame = (now) => {
      if (!dict) { bars.forEach((bar) => { bar.style.height = ""; }); return; }
      const dt = Math.min((now - last) / 1000, 1 / 30), max = dict.mode === "bar" ? 14 : 20;
      last = now;
      bars.forEach((bar, i) => {
        const middle = 0.45 + 0.55 * Math.sin((Math.PI * (i + 0.5)) / bars.length), shimmer = 0.6 + 0.4 * (0.5 + 0.5 * Math.sin(now / 1000 * 5.1 + i * 1.9));
        const target = 4 + (max - 4) * (dict.starting ? .5 : dict.level01) * middle * shimmer;
        heights[i] += (target - heights[i]) * (1 - Math.exp(-dt * 16));
        bar.style.height = `${heights[i].toFixed(1)}px`;
      });
      waveFrame = requestAnimationFrame(frame);
    };
    waveFrame = requestAnimationFrame(frame);
  }

  function showDictNote(note, undoable = false, fix = false) {
    clearTimeout(dictNoteTimer);
    dictNote = note || "";
    dictUndoable = Boolean(note) && undoable;
    dictFix = Boolean(note) && fix;
    if (dictNote) dictNoteTimer = setTimeout(() => { dictNote = ""; dictPending = ""; dictUndoable = dictFix = false; if (field) placePill(); }, dictUndoable || dictFix ? DICT_UNDO_MS : DICT_NOTE_MS);
    if (field) placePill();
    if (note) announce(dictUndoable ? `${note}. ${DICT.undoHint}` : note);
  }

  function endDictation(note) {
    if (!dict) return;
    clearInterval(dict.watch);
    dict = null;
    shownWords = "";
    cancelAnimationFrame(waveFrame);
    morphPill(() => { pill.classList.remove("words", "writing", "still"); showDictNote(note?.text ?? note, Boolean(note?.undo), Boolean(note?.fix)); });
    if (!note) announce("Dictation finished.");
  }

  async function startDictation() {
    if (dict || !field || dictGate() !== null) return;
    const f = field, text = getText(f), caret = getSelectionOffsets(f), at = caret ? caret[1] : text.length, options = dictSettings();
    // noLive: words can't be typed while speaking here (Google Docs, or the field isn't focused: the mic was clicked by keyboard); the text goes in on release.
    // tail: the space after the typed words when more text follows the caret; it goes in with the first words and stays after them.
    dict = { id: newId(), starting: true, heard: performance.now(), finishing: false, field: f, at, typed: "", tail: DR.joiner(text.slice(at)), tailTyped: false, lead: DR.spaced(text.slice(0, at), "x") === "x" ? "" : " ", mode: options.live, level: options.level, where: "browser", state: "listening",
      level01: 0, seconds: 0, settled: undefined, guessing: undefined, noLive: isDocs(f) || !f.matches(":focus-within"), stopped: false };
    shownWords = "";
    clearTimeout(dictNoteTimer);
    dictNote = dictPending = "";
    dictUndoable = dictFix = false;
    const mine = dict;
    mine.watch = setInterval(() => {  // the offscreen page went silent: end with a plain error and let the microphone go
      if (dict !== mine || mine.finishing || performance.now() - mine.heard < dictLimits[mine.state]) return;
      dictMessage("cancel");
      endDictation({ text: DICT.silent, fix: true });
    }, 500);
    morphPill(syncDictation);
    startWave();
    announce("Starting dictation.");
    let reply = null;
    try { reply = await chrome.runtime.sendMessage({ type: "nitpicky-dictate", action: "start", id: mine.id, live: options.live, level: options.level, field: { type: f.type || "", autocomplete: f.getAttribute?.("autocomplete") || "" } }); } catch {}
    if (dict !== mine) return;  // it ended while the worker answered (an error event came first)
    if (!reply?.ok) {  // refused here, or the offscreen page failed and says why in an event (the timer only covers an event that never comes)
      if (reply?.refused) endDictation(DICT_REFUSED[reply.refused] || "Dictation didn't start.");
      else setTimeout(() => { if (dict === mine && dict.starting) endDictation({ text: "Dictation didn't start.", fix: true }); }, 1500);
      return;
    }
    dict.where = reply.where || "browser";
  }

  // The pill clicked, the mic clicked again, a field that went away, or a hidden tab: the same as the key coming up.
  function requestStop() {
    if (!dict || dict.state === "writing") return;
    dict.starting = false;
    dict.state = "writing";
    dict.heard = performance.now();
    syncDictation();
    dictMessage("stop");
  }

  // Escape: nothing is written. What was typed while speaking is removed through the same check, or left ("Kept as typed.") if the field changed.
  function cancelDictation() {
    const d = dict;
    if (!d) return;
    dictMessage("cancel");
    let note = null;
    if (d.typed) {
      if (field === d.field && d.field.isConnected && holds(d)) {
        const end = d.at + d.typed.length, tail = d.tailTyped && d.tail && getText(d.field).slice(end, end + d.tail.length) === d.tail ? d.tail.length : 0;
        replaceText(d.field, d.at, end + tail, "", true);
      }
      else note = DICT.kept;
    }
    endDictation(note);
  }

  // "Type them into the app": the newly settled words, after the filler clean-up, typed at the end of what this dictation typed, only into the field it started in
  // while that field has focus and still holds what was typed.
  function typeSettled() {
    const d = dict;
    if (!d || d.mode !== "type" || d.noLive || d.stopped || d.settled === undefined) return;
    const f = d.field;
    if (field !== f || !f.isConnected || !f.matches(":focus-within") || !holds(d)) { d.stopped = true; return; }  // focus moved: the rest goes to the clipboard
    const words = d.level === "a" ? d.settled : globalThis.NitpickyDictation.liveTidy(d.settled), wanted = words ? d.lead + words : "";
    if (!wanted.startsWith(d.typed) || wanted.length === d.typed.length) return;  // a later pass changed how the tidy reads: wait
    const delta = wanted.slice(d.typed.length), at = d.at + d.typed.length;
    replaceText(f, at, at, d.tailTyped ? delta : delta + d.tail, true);
    d.typed += delta;
    d.tailTyped = true;
  }

  async function copyOut(text) {
    try { await navigator.clipboard.writeText(text); return true; } catch { return false; }
  }
  async function copyNote(text) {
    if (await copyOut(text)) return DICT.copied;
    dictPending = text;
    return "Couldn't copy. Click here to copy it.";
  }
  async function copyPending() {
    const text = dictPending;
    dictPending = "";
    showDictNote("Copying…");
    showDictNote((await copyOut(text)) ? DICT.copied : "Couldn't copy the text.");
  }

  // --- Voice commands and email layout at delivery. The clean-up's second phase (NitpickyDictation.finish) needs the field: `prev` is the last dictation's
  // text, only while it is still exactly where it was left and only spaces lie between it and the caret (text typed by hand is never a command's); `before` is the text
  // before it, for a greeting. Rich editors keep line breaks as blocks, not characters, so there the field's own text (getText) is the text without them.
  const inField = (f, text) => (isTextarea(f) ? text : text.replace(/\n/g, ""));
  const layoutOnHere = (f) => DR.layoutOn(dictSettings().layout, location.hostname, { editable: !!f.isContentEditable, multiline: isTextarea(f) || !!f.isContentEditable });
  // The words typed between `before` and `after`: spaced as usual, but a line break needs no space.
  const put = (before, text, after) => (/^\s/.test(text) ? text : DR.spaced(before, text, after));
  const compose = (before, prevText, text, rest) => prevText + (text ? put(before + prevText, text, rest) : prevText ? DR.joiner(rest) : "");
  function lastCore(f, caret) {
    const l = lastDictation, all = getText(f);
    if (!l || l.field !== f || !f.isConnected || all.slice(l.at, l.at + l.core.length) !== l.core || l.at + l.core.length > caret || !/^[ \t]*$/.test(all.slice(l.at + l.core.length, caret))) return null;
    return l;
  }
  // What the last dictation is after a change: its own text if it put any (not a bare line break), else what is left of the one before.
  const lastOf = (f, start, prevText, text, whole) => (text.trim()
    ? { field: f, at: start + inField(f, prevText).length + (whole.slice(prevText.length).startsWith(" ") && !text.startsWith(" ") ? 1 : 0), core: inField(f, text) }
    : !text && prevText ? { field: f, at: start, core: inField(f, prevText) } : null);
  const caretOf = (d) => { const o = getSelectionOffsets(d.field); return d.typed ? d.at : Math.min(o ? o[1] : d.at, getText(d.field).length); };
  const finishFor = (d, text, level, caret) => {
    const f = d.field, last = lastCore(f, caret);
    return { last, outcome: globalThis.NitpickyDictation.finish(text, { level, prev: last ? last.core : "", before: getText(f).slice(0, caret), layout: layoutOnHere(f) }) };
  };

  // Puts the outcome in the field in one checked replacement: the last dictation's span too when a command changed it, the dictation's own typed words (type mode) or
  // nothing (the caret) otherwise. `end`: where what is there now ends; `kept`: the space after typed words is already there. Returns the pill's note.
  function land(d, { last, outcome: o }, caret, end, kept) {
    const f = d.field, all = getText(f), changed = !!last && o.prev !== last.core;
    const start = changed ? last.at : caret, prevNew = changed ? o.prev : "", before = all.slice(0, start), rest = kept ? "" : all.slice(end);
    const whole = compose(before, prevNew, o.text, rest), current = all.slice(start, end);
    if (inField(f, whole) !== current) {
      if (!whole.includes("\n") && whole.startsWith(current) && current) replaceText(f, end, end, whole.slice(current.length));
      else replaceText(f, start, end, whole);
    }
    if (o.undo) return { text: undoLast() };
    let record = null;
    if (o.undone && inField(f, whole) !== current) {
      const backPrev = changed ? o.undone.prev : "", back = compose(before, backPrev, o.undone.text, rest);
      record = { field: f, at: start, after: inField(f, whole), before: back, last: changed || o.undone.text ? lastOf(f, start, backPrev, o.undone.text, back) : last };
    }
    if (changed || o.text) lastDictation = lastOf(f, start, prevNew, o.text, whole);
    undoRecord = record;
    const note = o.notes.join(". ");
    return note ? { text: note, undo: !!record } : null;
  }

  // Undo of the last command or layout change (the note's button, the keys, or "undo" said): the same checked replacement; it only runs if the field still holds what the command left.
  function undoLast() {
    const u = undoRecord;
    undoRecord = null;
    if (!u) return DICT.nothingToUndo;
    const f = u.field;
    if (!f.isConnected || getText(f).slice(u.at, u.at + u.after.length) !== u.after) return DICT.undoFailed;
    replaceText(f, u.at, u.at + u.after.length, u.before);
    lastDictation = u.last;
    return DICT.undone;
  }
  function undoDictation() {
    showDictNote(undoLast());
  }

  // Puts the cleaned text where the writer is. Returns the note for the pill (null: nothing to say; or { text, undo } for a command's).
  async function deliverDictation(d, text, level) {
    const f = d.field, here = field === f && f.isConnected;
    if (d.typed) {
      if (d.stopped || !here) { const full = d.lead + text; return copyNote(full.startsWith(d.typed) && full.slice(d.typed.length).trim() ? full.slice(d.typed.length).trim() : text); }
      if (!holds(d)) return (await copyOut(text)) ? DICT.keptCopied : DICT.kept;  // what was typed stays, and the words not typed yet are not lost
      return land(d, finishFor(d, text, level, d.at), d.at, d.at + d.typed.length, d.tailTyped);
    }
    if (d.stopped || !here) return copyNote(text);
    if (isDocs(f)) {  // no checked text to edit in Docs: the commands of this dictation alone, no Undo
      const o = globalThis.NitpickyDictation.finish(text, { level, layout: layoutOnHere(f) }), [at] = docs.selection() || [getText(f).length];
      if (!o.text) return o.notes.length ? { text: o.notes.join(". ") } : null;
      return tools.docsCard(true, settings.gdocsAccept).accept && (await docs.replace(at, at, DR.spaced(getText(f).slice(0, at), o.text, getText(f).slice(at)), "")) ? null : copyNote(o.text);
    }
    const at = caretOf(d);
    return land(d, finishFor(d, text, level, at), at, at, false);
  }

  async function finishDictation(text, level) {
    const d = dict;
    if (!d) return;
    const note = await deliverDictation(d, text, level);
    endDictation(note);
  }

  // What the service worker passes on from the offscreen page: { state: listening | writing | result | nothing | error | cancelled, ... }
  function dictationEvent(e) {
    const d = dict;
    if (!d || e.id !== d.id) return;  // an event of an earlier dictation (a late result) is never delivered to this one
    d.heard = performance.now();
    if (d.starting && e.state === "listening") {
      d.starting = false;
      announce("Listening.");
      syncDictation();
    }
    if (e.state === "listening") {
      if (d.state !== "listening") return;
      Object.assign(d, { level01: Number(e.level) || 0, seconds: Number(e.seconds) || 0, settled: typeof e.settled === "string" ? e.settled : undefined, guessing: typeof e.guessing === "string" ? e.guessing : undefined });
      typeSettled();
      const off = e.liveOff === true;
      if (off !== !!d.liveOff) { d.liveOff = off; if (off) announce(DICT.slow); syncDictation(); }
      else renderDictation();
    } else if (e.state === "writing") {
      d.starting = false;
      d.state = "writing";
      syncDictation();
    } else if (e.state === "result" && typeof e.text === "string") { d.finishing = true; finishDictation(e.text, e.level); }
    else if (e.state === "nothing") endDictation(DICT.nothing);
    else if (e.state === "error") endDictation({ text: typeof e.message === "string" ? e.message : "Dictation didn't work.", fix: true });
    else if (e.state === "cancelled") endDictation(null);
  }

  micButton.addEventListener("mousedown", (event) => event.preventDefault());  // keeps the writer's cursor in the field
  micButton.addEventListener("click", () => startDictation());
  document.addEventListener("visibilitychange", () => { if (document.hidden && dict) requestStop(); });
  addEventListener("pagehide", () => { if (dict) dictMessage("cancel"); });
  globalThis.__nitpickyDictation = { start: startDictation, event: dictationEvent, limits: dictLimits, state: () => (dict ? { ...dict, field: undefined } : null) };

  // --- Word lookup, if turned on. The card never takes the cursor, because double-clicking a word is also how
  // people select it to retype it. Typing, clicking elsewhere or scrolling just closes it.

  // Double-clicking also starts a longer selection, by dragging or a third click. Waiting a moment avoids flashing a
  // definition at someone selecting a whole essay.
  const WORD_OPEN_MS = 260;
  let wordSpot = null, wordRequest = 0, wordTimer = 0, wordCardUsed = false;
  let playback = "";

  function stillSelected(spot) {
    if (spot.field) {
      const offsets = getSelectionOffsets(spot.field);
      return !!offsets && offsets[0] === spot.start && getText(spot.field).slice(...offsets).replace(/\s+$/, "") === spot.word;
    }
    return getSelection().toString().trim() === spot.word;
  }

  function closeWord() {
    clearTimeout(wordTimer);
    wordRequest++; // a reply that arrives later is ignored
    playback = "";
    wordVoice = "idle";
    voiceForWord = false;
    wordSpot = null;
    wordCardUsed = false;
    if (wordCard.hidden) return;
    animateOut(wordCard);
    wordCard.hidden = true;
    applyTheme(); // back to the text box's colours
  }

  const wordRect = (spot) => spot.rect;

  function renderWord(html) {
    morphCard(wordCard, () => {
      wordCard.innerHTML = html;
      wordCard.hidden = false;
      placeCard(wordCard, wordRect(wordSpot));
    });
  }

  // Only a word in the box being edited can be replaced, and only while it's still there. A word in Docs is only changed
  // through the suggestion card's Accept, never from here.
  const replaceable = (spot) => !!spot.field && spot.field === field && !isDocs(spot.field);

  const definitionList = (m) => `
    <p class="word-part">${escapeHtml(m.part)}</p>
    <ol>${m.definitions.map((d) => `<li>${d.slang ? '<span class="word-slang">slang</span> ' : ""}${escapeHtml(d.text)}${d.example ? `<span class="word-example">"${escapeHtml(d.example)}"</span>` : ""}</li>`).join("")}</ol>`;

  const wordHead = (entry, title) => `
    <div class="dash-head">
      <div class="word-title"><strong>${escapeHtml(title)}</strong>
        ${entry?.phonetic ? `<span class="word-phonetic">${escapeHtml(entry.phonetic)}</span>` : ""}
        ${entry ? `<button class="word-play" data-action="say" type="button" aria-label="Hear ${escapeHtml(entry.word)}" title="Hear it">${voiceIcon(wordVoice)}</button>` : ""}
      </div>
      <button class="close" data-action="close-word" type="button" aria-label="Close">${icon("x")}</button>
    </div>`;

  const wordCredit = (source) => `<p class="word-credit">From <a href="${escapeHtml(source)}" target="_blank" rel="noopener noreferrer">Wiktionary</a> (CC BY-SA 4.0) and Open English WordNet (CC BY 4.0).</p>`;

  function wordHtml(entry, spot) {
    // A chip opens the synonym's meaning. `put` is what Replace would put in, one form or two.
    // One row of chips per meaning, under its name, so a word for one meaning isn't taken to fit them all.
    const chips = (part, groups) => groups.map((g) => {
      const name = g.also ? (groups.length > 1 ? "also listed" : "") : [g.label, g.general && "(a more general word)"].filter(Boolean).join(" ");
      return `${name ? `<p class="word-sense">${escapeHtml(name)}</p>` : ""}<div class="word-chips">${g.words.map((s) =>
        `<button class="word-chip" data-word="${escapeHtml(s.word)}" data-part="${escapeHtml(part)}" data-put="${escapeHtml(s.put.join("|"))}" type="button">${escapeHtml(s.word)}</button>`).join("")}</div>`;
    }).join("");
    const meanings = entry.meanings.map((m) => `
      ${definitionList(m)}
      ${m.synonyms.length ? `<div class="word-related"><b>Synonyms</b>${chips(m.part, m.synonyms)}</div>` : ""}
      ${m.antonyms.length ? `<div class="word-related"><b>Opposites</b>${chips(m.part, m.antonyms)}</div>` : ""}`).join("");
    const shownAs = entry.note ? `<p class="dash-note">"${escapeHtml(spot.word)}": ${escapeHtml(entry.note)}.</p>`
      : entry.word.toLowerCase() === spot.word.toLowerCase() ? "" : `<p class="dash-note">Showing the base form of "${escapeHtml(spot.word)}".</p>`;
    return `${wordHead(entry, entry.word)}${shownAs}${meanings}${wordCredit(entry.source)}`;
  }

  // A synonym's own meaning, its part of speech first, with what Replace would put in the writer's text.
  function meaningHtml(chip, spot, entry, line) {
    const meanings = entry ? [...entry.meanings].sort((a, b) => (b.part === chip.part) - (a.part === chip.part)).map(definitionList).join("") : `<p class="nothing">${escapeHtml(line)}</p>`;
    const buttons = !replaceable(spot) ? "" : chip.put.map((form) => {
      const next = tools.matchCapitals(form, spot.word);
      return `<button class="primary word-replace" data-swap="${escapeHtml(next)}" type="button">Replace with "${escapeHtml(next)}"</button>`;
    }).join("");
    return `<button class="word-back" data-action="word-back" type="button" aria-label="Back to ${escapeHtml(spot.entry.word)}">${icon("chevron-left")}${escapeHtml(spot.entry.word)}</button>
      ${wordHead(entry, chip.word)}${meanings}${buttons ? `<div class="word-actions">${buttons}</div>` : ""}${wordCredit(entry?.source ?? spot.entry.source)}`;
  }

  // The speaker belongs to the word on screen, so a change of view stops it.
  function quietWord() {
    playback = "";
    wordVoice = "idle";
    voiceForWord = false;
  }

  async function showMeaning(chip) {
    const request = ++wordRequest, spot = wordSpot;
    if (!spot.shown) spot.scroll = wordCard.scrollTop;
    quietWord();
    const render = (entry, line) => { spot.shown = entry || spot.entry; renderWord(meaningHtml(chip, spot, entry, line)); wordCard.scrollTop = 0; };
    render(null, `Looking up "${chip.word}".`);
    let entry;
    try {
      entry = await tools.lookupWord(chip.word);
    } catch {
      if (request === wordRequest) render(null, "Couldn't reach the dictionary. Check your connection and try again.");
      return;
    }
    if (request !== wordRequest) return;
    if (entry?.audio) tools.prefetchRecording(entry.audio);
    render(entry, `No dictionary entry for "${chip.word}".`);
  }

  function showWordAgain() {
    wordRequest++; // a meaning still on its way is ignored
    quietWord();
    wordSpot.shown = null;
    renderWord(wordHtml(wordSpot.entry, wordSpot));
    wordCard.scrollTop = wordSpot.scroll;
  }

  function openWordSoon(spot) {
    closeWord();
    wordTimer = setTimeout(() => { if (stillSelected(spot)) showWord(spot); }, WORD_OPEN_MS);
  }

  async function showWord(spot) {
    const request = ++wordRequest;
    wordSpot = spot;
    // A word in page text has no text box to take light or dark from: the card takes it from where the word is.
    if (spot.at) themeAt(spot.at); else applyTheme();
    renderWord(`<p class="nothing">Looking up "${escapeHtml(spot.word)}".</p>`);
    let entry;
    try {
      entry = await tools.lookupWord(spot.word);
      if (entry) entry = await tools.wordOffers(spot.word, entry);  // the synonyms and opposites, with what each would go in as
    } catch {
      if (request === wordRequest) renderWord(`<p class="nothing">Couldn't reach the dictionary. Check your connection and try again.</p>`);
      return;
    }
    if (request !== wordRequest) return;
    wordSpot.entry = entry;
    if (entry?.audio) tools.prefetchRecording(entry.audio);  // so the click on the speaker only plays it
    renderWord(entry ? wordHtml(entry, spot) : `<p class="nothing">No dictionary entry for "${escapeHtml(spot.word)}".</p>`);
  }

  // A person's recording if there is one. The browser's own voice is a last resort, because it sounds robotic.
  function endWord() {
    playback = "";
    wordVoice = "idle";
    paintVoice();
  }
  async function sayWord(entry) {
    if (voiceForWord && reading()) { stopReading(); return; }
    if (wordVoice === "speaking") {
      tools.stopSpeaking();
      if (entry.audio) tools.stopRecording(entry.audio);
      globalThis.speechSynthesis?.cancel();
      endWord();
      return;
    }
    if (wordVoice === "loading") return;
    const mine = playback = newId();
    const ended = () => { if (playback === mine) endWord(); };
    wordVoice = "loading";
    paintVoice();
    const recorded = entry.audio && await tools.playRecording(entry.audio, ended, mine);
    if (playback !== mine) return;
    if (recorded) { wordVoice = "speaking"; paintVoice(); return; }
    if (settings.readAloud) { playback = ""; voiceForWord = true; readAloud(entry.word); return; }
    if (!globalThis.speechSynthesis) { ended(); announce("Couldn't play this word."); return; }
    speechSynthesis.cancel();
    const word = new SpeechSynthesisUtterance(entry.word);
    word.lang = "en-US";
    word.onstart = () => { if (playback === mine) { wordVoice = "speaking"; paintVoice(); } };
    word.onend = word.onerror = ended;
    speechSynthesis.speak(word);
  }

  // Keeps the selection and the cursor in the writer's text.
  wordCard.addEventListener("mousedown", (event) => { if (event.target.closest("button")) event.preventDefault(); });
  // Selecting text inside the card to copy it moves the selection, and shouldn't close the card.
  wordCard.addEventListener("pointerdown", () => { wordCardUsed = true; });
  document.addEventListener("selectionchange", () => {
    if (wordSpot && !wordCardUsed && !stillSelected(wordSpot)) closeWord();
  });
  wordCard.addEventListener("click", (event) => {
    const button = event.target.closest("button");
    if (!button || !wordSpot) return;
    if (button.dataset.action === "close-word") closeWord();
    if (button.dataset.action === "say" && wordSpot.entry) sayWord(wordSpot.shown || wordSpot.entry);
    if (button.dataset.action === "word-back") showWordAgain();
    if (button.dataset.word) showMeaning({ word: button.dataset.word, part: button.dataset.part, put: button.dataset.put.split("|").filter(Boolean) });
    if (button.dataset.swap) {
      const { start, end, word, field: spotField } = wordSpot;
      closeWord();
      // Only if the word is still exactly where it was.
      if (spotField !== field || getText(field).slice(start, end) !== word) return;
      const next = tools.matchCapitals(button.dataset.swap, word);
      fixed.unshift({ original: word, replacement: next });
      replaceText(field, start, end, next);
      runCheck();
      announce(`Replaced with ${next}. Undo restores it.`);
    }
  });

  // Docs' keys and clicks go to its own iframe, and its selection is not a DOM selection: the double-click's word is read from the selection it
  // publishes, asked of the bridge afresh (its last poll may be 250 ms old) and again a moment later if the word isn't selected yet.
  async function lookupInDocs() {
    if (openIndex >= 0) closeCard();  // the double-click's first click opens a suggestion on an underlined word
    const target = field;
    for (let attempt = 0; attempt < 3; attempt++) {
      if (!(await docs.refresh()) || field !== target) return;
      const sel = docs.selection();
      if (sel && sel[0] !== sel[1]) {
        const picked = tools.docsWord(getText(field), sel);
        if (picked) openWordSoon({ word: picked.word, field, start: picked.start, end: picked.end, rect: rectFor(field, picked.start, picked.end) || field.getBoundingClientRect() });
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 120));
    }
  }

  document.addEventListener("dblclick", (event) => {
    if (!settings.wordLookup || !isActive() || event.composedPath().includes(host)) return;
    const inField = eventField(event);
    if (inField && inField === field && isDocs(inField)) { lookupInDocs(); return; }
    if (inField && inField === field) {
      const offsets = getSelectionOffsets(field);
      if (!offsets || offsets[0] === offsets[1]) return;
      const word = getText(field).slice(...offsets);
      const clean = word.replace(/\s+$/, ""); // Windows selects the space after a double-clicked word
      if (!tools.isLookupWord(clean)) return;
      const end = offsets[0] + clean.length;
      // The double-click's first click opens a suggestion on an underlined word, which isn't what was asked for.
      if (openIndex >= 0) closeCard();
      openWordSoon({ word: clean, field, start: offsets[0], end, rect: rectFor(field, offsets[0], end) || field.getBoundingClientRect() });
      return;
    }
    const selection = getSelection(), clean = selection.toString().trim();
    if (!selection.rangeCount || !tools.isLookupWord(clean)) return;
    // The element double-clicked, also inside a web component, where the selection's own range points at the component.
    openWordSoon({ word: clean, rect: selection.getRangeAt(0).getBoundingClientRect(), at: event.composedPath()[0] });
  }, true);

  // --- Find sources, only on request and only if turned on, because the selected text leaves this device

  const copies = new WeakMap();
  async function copyText(text, button, message = "Copied.") {
    if (button.disabled) return;
    const last = copies.get(button);
    clearTimeout(last?.timer);
    const label = last?.label ?? button.innerHTML;
    button.disabled = true;
    button.textContent = "Copying…";
    try {
      await navigator.clipboard.writeText(text);
      button.innerHTML = `${icon("check")}Copied`;
      announce(message);
    } catch {
      button.textContent = "Couldn't copy";
      announce("Couldn't copy.");
    }
    button.disabled = false;
    const timer = setTimeout(() => {
      copies.delete(button);
      if (button.isConnected) button.innerHTML = label;
    }, 1500);
    copies.set(button, { label, timer });
  }

  const SOURCES_NOTE = "Found by matching your words, so these may not support your point. Read a source before citing it.";
  let shownSources = [], sourcesRequest = 0;

  function closeSources(returnFocus = false) {
    sourcesRequest++; // a reply that arrives later is ignored
    if (sourcesCard.hidden) return;
    animateOut(sourcesCard);
    sourcesCard.hidden = true;
    if (returnFocus && field) field.focus();
  }

  function renderSources(body) {
    morphCard(sourcesCard, () => {
      sourcesCard.innerHTML = `
        <div class="dash-head"><strong>Find sources</strong><button class="close" data-action="close-sources" type="button" aria-label="Close">${icon("x")}</button></div>
        ${body}`;
      sourcesCard.hidden = false;
      placeCard(sourcesCard, selectionRange && rectFor(field, ...selectionRange));
    });
    // Replacing the contents drops focus to the page, which would read as leaving the field and close everything.
    sourcesCard.querySelector(".close").focus();
  }

  async function showSources() {
    const text = getText(field).slice(...selectionRange), request = ++sourcesRequest;
    rewriteButton.hidden = true;
    renderSources('<p class="nothing">Searching Crossref.</p>');
    let found;
    try {
      found = await tools.findSources(text);
    } catch {
      if (request === sourcesRequest) renderSources('<p class="nothing">Couldn\'t reach Crossref. Check your connection and try again.</p>');
      return;
    }
    if (request !== sourcesRequest) return;
    shownSources = found;
    const rows = found.map((s, i) => `
      <div class="source">
        <span class="source-title">${escapeHtml(s.title)}</span>
        <span class="source-meta">${escapeHtml([tools.authorLine(s.authors), s.year, s.venue].filter(Boolean).join(" · "))}</span>
        <span class="source-actions">
          ${isDocs(field) ? "" : `<button data-action="add-source" data-index="${i}" type="button">${icon("plus")}Add citation</button>`}
          <button data-action="copy-source" data-index="${i}" type="button">${icon("copy")}Copy</button>
          ${s.doi ? `<a href="${escapeHtml(tools.doiLink(s.doi))}" target="_blank" rel="noopener noreferrer">Open</a>` : ""}
        </span>
      </div>`).join("");
    renderSources(found.length ? `${rows}<p class="dash-note">${SOURCES_NOTE}</p>` : '<p class="nothing">No sources found for this text.</p>');
    announce(`${found.length} sources found.`);
  }

  sourcesButton.addEventListener("mousedown", (event) => event.preventDefault());
  sourcesButton.addEventListener("click", showSources);
  sourcesCard.addEventListener("click", (event) => {
    const button = event.target.closest("[data-action]");
    if (button?.dataset.action === "close-sources") closeSources(true);
    if (button?.dataset.action === "copy-source") copyText(tools.citation(shownSources[Number(button.dataset.index)]), button);
    if (button?.dataset.action === "add-source") addCitation(shownSources[Number(button.dataset.index)]);
  });

  // The reference goes in first, because it's later in the text and so can't move where the citation belongs.
  function addCitation(source) {
    const [start, end] = selectionRange, text = getText(field);
    const spot = start + tools.citationSpot(text.slice(start, end));
    const reference = tools.referenceAddition(visibleText(), source);
    closeSources();
    if (reference) replaceText(field, text.length, text.length, reference);
    replaceText(field, spot, spot, ` ${tools.inTextCitation(source)}`);
    selectionRange = null;
    runCheck();
    announce("Citation added. Undo removes it.");
  }

  // --- Page events

  function clearField() {
    if (dict) requestStop();  // the field is gone (focus left it): the microphone never keeps listening without the pill; the text goes to the clipboard
    fieldWatcher.disconnect();
    closeSources();
    pillSelection = dashScope = null;
    animateOut(fixCard);
    animateOut(rewriteCard);
    animateOut(dashCard);
    dashCard.hidden = true;
    field = null;
    suggestions = [];
    selectionRange = null;
    flash = null;
    lastMirror = "";
    seenMarks = new Set();
    fixCard.hidden = rewriteCard.hidden = rewriteButton.hidden = pill.hidden = mirror.hidden = marks.hidden = true;
    openIndex = -1;
    hoverOpened = false;
    cancelHover();
    keepHover();
    renderHighlights();
  }

  // The setup page's practice box always works, whichever sites are chosen.
  const isActive = () => settings.enabled && (location.protocol.endsWith("-extension:") || tools.siteAllowed(location.hostname, settings));

  // Never check this box: the writer's turned-off boxes for this site. A box is known by tools.boxIdentity; the count of boxes with
  // the same value is asked of this page's text boxes, so one box is never taken for another. Without any for this site nothing is looked up.
  const boxIdentityOf = (box) => tools.boxIdentity(box, (kind, value) => [...document.querySelectorAll(FIELD)].filter((f) => tools.boxValue(f, kind) === value).length);
  const boxOff = (box) => {
    const here = tools.bareHost(location.hostname);
    return settings.neverBoxes.some((b) => b.site === here) && tools.boxSkipped(settings.neverBoxes, here, boxIdentityOf(box));
  };
  // The card's and the panel's link, and what to say when this box may not be found again (no id, name or label) or can't be told from another.
  function neverBoxHtml() {
    if (!field) return "";
    const id = boxIdentityOf(field);
    if (!id) return `<p class="dash-note">${CARD.neverBoxNone}</p>`;
    return `<button class="report-link" data-action="never-box" type="button">${CARD.neverBox}</button>${id.unstable ? `<p class="dash-note">${CARD.neverBoxMaybe}</p>` : ""}`;
  }
  function neverCheckBox() {
    const id = field && boxIdentityOf(field);
    if (!id) return;
    const next = tools.addBox(settings.neverBoxes, location.hostname, id);
    settings.neverBoxes = next;
    globalThis.chrome?.storage?.local?.set({ neverBoxes: next });
    clearField();
    announce(CARD.neverBoxDone);
  }

  function eventField(event) {
    const target = event.composedPath()[0];
    const box = (docs?.editable() && docs.editor()?.contains(target) ? docs.editor() : target?.closest?.(FIELD)) || null;
    return box && !boxOff(box) ? box : null;
  }

  // Loaded from the extension's own files, and only once a text field is in use. A font in a shadow root has
  // to be registered on the page's document; bytes rather than a URL mean a page's security rules can't block it.
  // If it fails, the system font takes over.
  let fontRequested = false;
  async function loadFont() {
    if (fontRequested || !globalThis.chrome?.runtime?.getURL) return;
    fontRequested = true;
    try {
      const response = await fetch(chrome.runtime.getURL("fonts/atkinson-hyperlegible-next-latin.woff2"));
      const face = new FontFace("Nitpicky UI", await response.arrayBuffer(), { weight: "200 800" });
      document.fonts.add(await face.load());
    } catch {}
  }

  // Rich editors can change their text without an input event, so this watches the text itself.
  const fieldWatcher = new MutationObserver(() => syncField());

  function useField(next) {
    loadFont();
    clearField();
    raiseAbovePage();
    field = next;
    if (settings.readAloud && !voiceWarmed) { voiceWarmed = true; tools.warmVoice(); }
    if (!isTextarea(field) && !isDocs(field)) fieldWatcher.observe(field, { subtree: true, childList: true, characterData: true });
    runCheck();
  }

  document.addEventListener("focusin", (event) => {
    const next = eventField(event);
    if (!next || !isActive() || next === field) return;
    useField(next);
  }, true);

  document.addEventListener("focusout", () => {
    // Focus moving into our own card isn't leaving the field.
    setTimeout(() => {
      const active = document.activeElement;
      if (field && !isDocs(field) && job?.field !== field && active !== host && active !== field && !field.contains(active)) clearField();  // a box with a rewrite keeps its pill
    }, 150);
  }, true);

  // Everything that goes stale when the text changes, however the change happened.
  function textChanged() {
    endSettle();
    cancelHover();
    if (openIndex >= 0) closeCard(false);
    closeDash(false);
    closeSources();
    closeWord();
    pillWhileTyping();
    shiftSuggestions();
    renderMirror();
    renderHighlights();
    placePill();
    scheduleCheck();
  }

  // For when no input event came. A field the page has since removed takes its interface with it.
  function syncField() {
    if (!field || applying) return;
    if (!field.isConnected) { clearField(); return; }
    if (getText(field) !== lastText) textChanged();
  }

  document.addEventListener("input", (event) => {
    if (applying) return;
    const from = eventField(event);
    if (!from) return;
    if (from !== field) {
      // Some editors rebuild their text box while typing, which leaves us watching the old one.
      if (isActive()) useField(from);
      return;
    }
    endSettle();  // typing again, even a keystroke that changes nothing yet
    if (getText(field) !== lastText) textChanged();
  }, true);
  document.addEventListener("keyup", syncField, true);
  document.addEventListener("selectionchange", syncField);

  document.addEventListener("click", (event) => {
    if (event.composedPath().includes(host)) return;
    closeDash(false);
    closeSources();
    if (event.detail !== 2) closeWord(); // the second click of a double-click isn't "clicking elsewhere", but a third is
    if (!field || eventField(event) !== field) { if (openIndex >= 0) closeCard(false); return; }
    const offsets = getSelectionOffsets(field);
    // Docs reports its cursor a moment after the click, so the click's own place says which underline.
    if (!isDocs(field) && (!offsets || offsets[0] !== offsets[1])) return;
    const index = isDocs(field) ? suggestionAt(event.clientX, event.clientY) : suggestions.findIndex((s) => s.start <= offsets[0] && offsets[0] <= s.end);
    if (index >= 0) openCard(index, false, [event.clientX, event.clientY]); else if (openIndex >= 0) closeCard(false);
  }, true);

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && dict) { event.preventDefault(); event.stopPropagation(); cancelDictation(); }
    // While a command's note shows Undo, Ctrl+Shift+Z (Cmd on a Mac) is its keyboard; at any other time it is the page's own redo.
    else if (dictUndoable && event.shiftKey && (event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "z") { event.preventDefault(); event.stopPropagation(); undoDictation(); }
    else if (event.key === "Escape" && !fixCard.hidden) { event.stopPropagation(); closeCard(); }
    else if (event.key === "Escape" && !rewriteCard.hidden) { event.stopPropagation(); if (job?.state === "working") hideRewrite(true); else closeRewrite(true); }
    else if (event.key === "Escape" && !dashCard.hidden) { event.stopPropagation(); closeDash(); }
    else if (event.key === "Escape" && !sourcesCard.hidden) { event.stopPropagation(); closeSources(true); }
    else if (event.key === "Escape" && !wordCard.hidden) { event.stopPropagation(); closeWord(); }
    else if (field && isActive() && suggestions.length && tools.docsCard(isDocs(field), settings.gdocsAccept).accept && tools.keyMatches(event, settings.acceptKey)) { event.preventDefault(); event.stopPropagation(); acceptByKey(); }
    // Ctrl+Z with the focus on a card (it stays open after Accept, on the next mistake): the undo is the text's.
    else if ((event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "z" && field && !isDocs(field) && shadow.activeElement && !shadow.activeElement.matches("input, textarea")) {
      event.preventDefault(); event.stopPropagation(); field.focus(); document.execCommand("undo");
    }
    // Alt+J reaches suggestions from the keyboard while typing.
    else if (event.altKey && event.code === "KeyJ" && field && suggestions.length) { event.preventDefault(); openCard(openIndex + 1); }
  }, true);

  document.addEventListener("selectionchange", () => { updateRewriteButton(); updatePillSelection(); });
  document.addEventListener("scroll", refreshPositions, true);
  document.addEventListener("scroll", closeWord, true); // it can't follow a word that scrolls away
  addEventListener("resize", refreshPositions);

  // Field scrolling and CSS resizing aren't always covered by the events above.
  new ResizeObserver(refreshPositions).observe(document.documentElement);

  // --- Google Docs. The page-world bridge (gdocs/bridge.js) publishes the text; the adapter (gdocs/adapter.js) reads it and the
  // drawn page. Docs has no input events here, so the adapter's change signal (the text, the cursor, the page redrawn) drives everything: the first
  // text starts the check, later ones are text changes or a redraw (scroll, zoom) that moves the underlines. Edit mode only: no editing box, no field.
  if (location.hostname === "docs.google.com" && location.pathname.startsWith("/document/")) {
    let frame = 0;
    const docsChanged = () => {
      if (!docs || !isActive()) return;
      if (!docs.editable()) { if (field && isDocs(field)) clearField(); return; }
      if (!field) { if (docs.text() && !boxOff(docs.editor())) useField(docs.editor()); return; }
      if (!isDocs(field)) return;
      if (getText(field) !== lastText) textChanged();
      updatePillSelection();  // the selection's count on the pill follows Docs' cursor, which arrives with the adapter's signal
      if (!frame) frame = requestAnimationFrame(() => { frame = 0; if (field && isDocs(field)) { refreshPositions(); updateRewriteButton(); } });
    };
    const startDocs = () => {
      if (docs || !globalThis.NitpickyGDocs) return;
      docs = globalThis.NitpickyGDocs.create({ acceptOn: () => settings.gdocsAccept === true });
      docs.setActive(isActive());
      docs.onChange(docsChanged);
      docsChanged();
    };
    // The adapter's script is a separate content script, loaded after this one.
    if (globalThis.NitpickyGDocs) startDocs(); else document.addEventListener("nitpicky:gdocs-loaded", startDocs, { once: true });
  }

  // --- Settings

  function applySettings(next) {
    settings = { ...settings, ...next };
    if ("neverBoxes" in next) settings.neverBoxes = tools.normalizeBoxes(next.neverBoxes);
    if ("rules" in next) rulesChanged(next.rules);
    if (["dictionary", "ignored", "dialect"].some((k) => k in next)) memoryChanged(next);
    docs?.setActive(isActive());  // Google Docs: the bridge reads the document only while the extension and this site are on
    if (dict && dictGate()) cancelDictation();  // turned off while listening: the microphone stops
    if (!isActive()) { endJob(); clearField(); return; }
    // A box just turned off in the popup, or from another tab: let go of it now. One turned back on is picked up when it is next focused.
    if (field && boxOff(field)) { clearField(); return; }
    if (field && "checkWriting" in next) { closeCard(false); runCheck(); }
    if (field && ("rewriteEnabled" in next || "readAloud" in next)) updateRewriteButton();
    if (field) { applyTheme(); placePill(); }
  }

  if (globalThis.chrome?.storage?.local) {
    chrome.storage.local.get(["enabled", "checkWriting", "rewriteEnabled", "paused", "siteMode", "onlySites", "citations", "rewriteFast", "readAloud", "wordLookup", "theme", "alwaysWordCount", "acceptKey", "gdocsAccept", "neverBoxes", "rules", "dictionary", "ignored", "dialect", "engine", "grammarVariant", "shareFeedback", "dictation"], (stored) => applySettings(stored));
    chrome.storage.onChanged.addListener((changes) => {
      const next = tools.settingsFrom(changes);  // null: a sent report alone, which changes no setting
      if (next) applySettings(next);
    });
  }
})();
