// Page test: docspage.html. Selecting text in Google Docs offers Rewrite, Find sources and Read aloud, as everywhere else, and Replace puts a rewrite in. Docs never tells the page
// about a selection (it has no DOM selection there), so they have to follow the selection Docs' own text hook gives.
NitpickyTestRules.push([/\bin order to\b/gi, () => "to", '"To" says the same thing in fewer words.', "clarity"]);  // a suggestion the test engine doesn't make
(async () => {
  const results = [];
  const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  let TEXT = "I am utilizing a pen in order to write.\nA second paragraph is fine.\nThe same line twice.\nThe same line twice.";
  const FIRST = TEXT.indexOf("\n");
  let selection = [8, 8], pastes = 0, copied = null;
  const box = document.querySelector("iframe").contentDocument;
  box.body.innerHTML = '<div contenteditable="true"></div>';
  box.addEventListener("paste", (event) => {  // as Docs does: over its own selection (offsets count its start mark), a moment later
    const [a, b] = selection.map((n) => n - 1), put = event.clipboardData.getData("text/plain");
    pastes++;
    setTimeout(() => { TEXT = TEXT.slice(0, a) + put + TEXT.slice(b); }, 30);
  });
  window._docs_annotate_getAnnotatedText = async () => ({ getText: () => `\u0003${TEXT}\n`, getSelection: () => [{ anchor: selection[0], focus: selection[1] }], setSelection: (a, b) => { selection = [a, b]; } });
  Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t) => { copied = t; } }, configurable: true });
  globalThis.NITPICKY_DEMO = "read&citations";
  const realFetch = window.fetch;
  window.fetch = async (url, options) => {  // the rewriter
    if (String(url).endsWith("/models")) return new Response(JSON.stringify({ data: [{ id: "nitpicky-rewriter-2b.Q8_0" }] }));
    if (String(url).endsWith("/tokenize")) return new Response("", { status: 404 });
    if (String(url).endsWith("/completion")) return new Response(JSON.stringify({ content: " I am using a pen to write." }));
    return realFetch(url, options);
  };
  const run = (code) => { const s = document.createElement("script"); s.textContent = code; document.head.append(s); };
  const source = async (path) => (await fetch(path)).text();
  // What Docs' selection is, from..to in the writer's text (Docs counts its start mark too).
  const select = async (a, b) => { selection = [a + 1, b + 1]; await wait(700); };
  try {
    for (const file of ["/gdocs/bridge.js", "/gdocs/layout.js", "/gdocs/adapter.js"]) run(await source(file));
    const content = await source("/content.js"), gate = 'location.hostname === "docs.google.com" && location.pathname.startsWith("/document/")';
    check("content.js still asks for docs.google.com in one place", content.split(gate).length === 2);
    run(content.replace(gate, "true"));
    await wait(1800);
    const ui = document.getElementById("nitpicky-root").shadowRoot, $ = (selector) => ui.querySelector(selector);
    const shown = (selector) => getComputedStyle($(selector)).display !== "none";
    const at = () => $(".rewrite-button").getBoundingClientRect();
    check("the checker is on the document", shown(".pill"));
    check("a cursor alone offers nothing", !shown(".rewrite-button"));
    await select(FIRST + 1, FIRST + 28);
    check("a selection offers Rewrite", shown(".rewrite-button"));
    check("and Find sources and Read aloud, which are on", shown(".sources-button") && shown(".read-button"));
    check("next to the selected words", Math.abs(at().left - 100) < 12 && at().bottom <= 141 && at().top > 90, JSON.stringify(at()));
    document.querySelector(".kix-appview-editor").scrollTop = 60;
    document.querySelector("svg rect").setAttribute("width", "281");  // Docs redraws as it scrolls
    await wait(300);
    check("it follows the words as the page scrolls", at().top < 80, JSON.stringify(at()));
    document.querySelector(".kix-appview-editor").scrollTop = 0;
    await select(FIRST + 1, FIRST + 9);
    check("two words are too few", !shown(".rewrite-button"));
    await select(FIRST + 29, FIRST + 49);
    check("words it can't place on the page still get the button, by the pill", shown(".rewrite-button") && at().top > 0 && at().bottom < innerHeight, JSON.stringify(at()));
    await select(0, TEXT.length);
    check("the whole document selected: the button is on screen", shown(".rewrite-button") && at().top >= 0 && at().bottom <= innerHeight, JSON.stringify(at()));
    await select(0, FIRST);
    $(".rewrite-button").click();
    await wait(300);
    const card = $(".rewrite-card"), button = (action) => card.querySelector(`[data-action="${action}"]`);
    check("Rewrite opens its card", shown(".rewrite-card") && !shown(".rewrite-button"));
    check("with Replace and Copy", Boolean(button("replace")) && Boolean(button("copy-rewrite")), card.textContent);
    button("copy-rewrite").click();
    await wait(50);
    check("Copy copies the rewrite, and writes nothing in the document", copied && copied === card.dataset.result && pastes === 0, String(copied));
    const before = TEXT, wanted = card.dataset.result;
    button("replace").click();
    await wait(900);
    check("Replace puts it in the document, and only there", TEXT === wanted + before.slice(FIRST) && wanted !== before.slice(0, FIRST), TEXT);
    check("as one paste, so one Ctrl+Z undoes it", pastes === 1, String(pastes));
    check("and the card closes", !shown(".rewrite-card"));
    // the document moves on while the card is open: newer typing is never overwritten
    await select(TEXT.indexOf("A second"), TEXT.indexOf("A second") + 27);
    $(".rewrite-button").click();
    await wait(300);
    card.dataset.result = "Another line.";
    if (button("replace")) button("replace").disabled = false;
    TEXT = `New words. ${TEXT}`;
    button("replace")?.click();
    await wait(900);
    check("words that moved meanwhile are not overwritten", pastes === 1 && TEXT.startsWith("New words. "), TEXT);
    check("and the card says so, on screen", shown(".rewrite-card") && /Copy it/.test(card.textContent), card.textContent);
    button("keep").click();
    await wait(400);
    check("Keep original closes it", !shown(".rewrite-card"));
    await select(8, 8);
    check("the selection gone, so is the button", !shown(".rewrite-button"));
    // Review one by one (the card closed after the first Accept): Docs changes its text itself, and the card then opens on the next one
    TEXT = "I am utilizing a pen in order to write.\nWe will utilize it in order to draw.";
    await wait(1500);
    $(".pill").click();
    await wait(300);
    $('[data-action="review"]')?.click();
    await wait(300);
    const fix = $(".fix-card");
    const label = () => fix.querySelector(".label")?.textContent || "";
    check("Review one by one opens the first suggestion", shown(".fix-card") && /1 of [2-9]/.test(label()), label());
    const total = Number(/of (\d+)/.exec(label())?.[1] || 0), first = TEXT;
    fix.querySelector('[data-action="accept"]').click();
    await wait(2500);
    check("Accept changes the document", TEXT !== first && pastes === 2, TEXT);
    check("and the card opens on the next one", shown(".fix-card") && new RegExp(`1 of ${total - 1}`).test(label()), `${shown(".fix-card")} ${label()}`);
  } catch (error) {
    check("the test ran to the end", false, error.stack);
  }
  const pre = document.createElement("pre");
  pre.id = "results";
  const failed = results.filter((r) => r.startsWith("FAIL")).length;
  pre.textContent = `${results.join("\n")}\nDOCSPAGE ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
  document.body.append(pre);
})();
