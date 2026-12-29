// Drives the demo page in a real browser. Open demo.html?test for results,
// or ?shot=fix, ?shot=rewrite or ?shot=rich to leave that state on screen for a screenshot.
// Three clarity suggestions, which the test engine itself doesn't make.
NitpickyTestRules.push([/\bat this point in time\b/gi, () => "now", '"Now" says the same thing in fewer words.', "clarity"], [/\bin order to\b/gi, () => "to", '"To" says the same thing in fewer words.', "clarity"],
  [/\bdue to the fact that\b/gi, () => "because", '"Because" says the same thing in fewer words.', "clarity"]);
(async () => {
  const shot = new URLSearchParams(location.search).get("shot");
  const results = [];
  const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const FLASH_WAIT = 900, SETTLE_MS = 1500;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  // A check about motion: under reduced motion the same moment must happen without it (`still`).
  const moving = (name, ok, still, detail = "") => check(reduced ? `${name}: not under reduced motion` : name, reduced ? still : ok, detail);
  const ui = document.getElementById("nitpicky-root").shadowRoot;
  const $ = (selector) => ui.querySelector(selector);
  const plain = document.getElementById("plain"), rich = document.getElementById("rich"), scrolling = document.getElementById("scrolling");
  const original = plain.value;

  const clickAt = (el, offset) => {
    el.focus();
    el.setSelectionRange(offset, offset);
    el.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  };
  const button = (name) => $(`.fix-card [data-action="${name}"]`);
  // A dark field gets the "-dark" set of highlights (content.css), so look for either.
  const highlight = (name) => CSS.highlights.get(`nitpicky-${name}`) || CSS.highlights.get(`nitpicky-${name}-dark`);
  // Puts everything where it ends up, because these checks measure positions and animations move things along the way.
  const settle = () => ui.getAnimations().filter((a) => a.animationName !== "underline-draw" && a.effect.getComputedTiming().iterations !== Infinity).forEach((a) => a.finish());  // the voice icons loop for as long as it reads
  const params = new URLSearchParams(location.search);
  if (params.has("dictation")) return;  // demo.html?dictation is dictation-test.js's
  if (params.has("dark")) {
    document.body.style.background = "#14110f";
    document.body.style.color = "#f4ece2";
    for (const el of [plain, rich, scrolling]) { el.style.background = "#201c19"; el.style.color = "#f4ece2"; el.style.borderColor = "#443b34"; }
  }

  // The voice engine is asked to load (warm) when the first box is used with Read aloud on, and never with it off.
  const warms = [];
  NitpickyTools.warmVoice = () => { warms.push(1); return Promise.resolve(); };
  if (params.has("cold")) {
    const browser = globalThis.chrome;
    let release;
    const status = new Promise(resolve => { release = resolve; });
    globalThis.chrome = { runtime: { id: "test", sendMessage: () => status } };
    plain.focus();
    await wait(30);
    check("cold focus shows Checking without provisional fixes", !$(".mirror .fix") && $(".pill-text").textContent.includes("Checking"));
    globalThis.chrome = browser;
    release({ present: false });
    await wait(60);
    check("the checks start once the desktop has answered", !!$(".mirror .fix"));
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  plain.focus();
  await wait(50);
  if (params.has("prefs")) { // demo.html?prefs&theme=dark&wordcount, on a light page
    check("a chosen theme overrides the site's", $(".root").classList.contains("dark"));
    check("the pill always shows words and characters", /\d+ suggestions · \d+ words · \d+ characters/.test($(".pill-text").textContent), $(".pill-text").textContent);
    const before = Number($(".pill-text").textContent.match(/([\d,]+) words/)[1].replace(",", ""));
    plain.setRangeText(" two more", plain.value.length, plain.value.length, "end");
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    check("the word count updates while typing", $(".pill-text").textContent.includes(`${before + 2} words`), $(".pill-text").textContent);
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  if (params.has("feedback")) { // demo.html?feedback: what an accepted or dismissed suggestion hands the service worker, only when sharing is on
    const store = globalThis.__nitpickyStorage, sent = globalThis.__nitpickySent;
    const marks = () => [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent);
    const until = async (ok) => { for (let i = 0; i < 100 && !ok(); i++) await wait(20); return ok(); };
    const open = (word) => { clickAt(plain, plain.value.indexOf(word) + 1); return until(() => !$(".fix-card").hidden && $(".fix-card del").textContent === word); };
    await until(() => marks().length > 0);
    await open("their is");
    button("accept").click();
    await wait(200);
    check("with sharing off (the default), Accept sends nothing", sent.length === 0, JSON.stringify(sent));
    await until(() => marks().includes("could of"));
    await open("could of");
    button("dismiss").click();
    await wait(200);
    check("and Dismiss sends nothing", sent.length === 0, JSON.stringify(sent));
    store.set({ shareFeedback: true });
    await wait(100);
    await until(() => marks().includes("definately"));
    await open("definately");
    button("add-word").click();
    await wait(200);
    check("Add to dictionary is not a report", sent.length === 0, JSON.stringify(sent));
    const before = plain.value;
    await until(() => marks().includes("seperate") || marks().length > 0);
    const word = marks().find((m) => m === "recieve") ? "recieve" : marks()[0];
    await open(word);
    const shown = $(".fix-card del").textContent;
    button("accept").click();
    await until(() => sent.length === 1);
    const a = sent[0] || {};
    check("with sharing on, Accept hands over one message: the sentence, the words, the suggestion, the outcome and the model", sent.length === 1 && a.type === "nitpicky-feedback" && a.outcome === "accepted" && a.original === shown && typeof a.suggestion === "string" && a.sentence.includes(shown) && a.model === "none", JSON.stringify(sent));
    check("and the sentence is the one the words are in, not the whole box", a.sentence.length < before.length / 2, a.sentence);
    check("and nothing else rides along but the rule", Object.keys(a).every((k) => ["type", "sentence", "original", "suggestion", "outcome", "rule", "model"].includes(k)), JSON.stringify(Object.keys(a)));
    await until(() => marks().length > 0);
    const next = marks()[0];
    await open(next);
    button("dismiss").click();
    await until(() => sent.length === 2);
    check("Dismiss hands over a 'rejected' message", sent[1]?.outcome === "rejected" && sent[1].original === next, JSON.stringify(sent[1]));
    // Accept all: one message each
    await until(() => marks().length > 1);
    const left = marks().length;
    plain.focus();
    await wait(30);
    $(".pill").click();
    await wait(100);
    $('[data-action="accept-all"]').click();
    await wait(300);
    check("Accept all hands over one message for each change", left > 1 && sent.length === 2 + left && sent.slice(2).every((m) => m.outcome === "accepted"), `${left} ${sent.length}`);
    store.set({ shareFeedback: false });
    await wait(100);
    const count = sent.length;
    await until(() => marks().length > 0);
    if (marks().length) { await open(marks()[0]); button("dismiss").click(); await wait(200); }
    check("turned off again, nothing more is handed over", sent.length === count, `${count} ${sent.length}`);
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  if (params.has("memory")) { // demo.html?memory, then ?memory&again after a reload: the dictionary and dismissals last across a reload
    const store = globalThis.__nitpickyStorage, again = params.has("again");
    const marks = () => [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent);
    const until = async (ok) => { for (let i = 0; i < 100 && !ok(); i++) await wait(20); return ok(); };
    const open = (word) => { clickAt(plain, plain.value.indexOf(word) + 1); return until(() => !$(".fix-card").hidden && $(".fix-card del").textContent === word); };
    const type = () => { plain.setRangeText(" x", plain.value.length, plain.value.length, "end"); plain.dispatchEvent(new Event("input", { bubbles: true })); };
    await until(() => marks().length > 0);
    if (!again) {
      check("before anything is told: the misspelling and the wrong 'their is' are both marked", marks().includes("definately") && marks().includes("their is"), marks().join("|"));
      check("a spelling card opens", await open("definately"));
      check("a spelling card has Add to dictionary", !!button("add-word") && button("add-word").textContent.includes("Add to dictionary"));
      button("add-word").click();
      check("Add to dictionary removes the underline", await until(() => !marks().includes("definately")), marks().join("|"));
      await until(() => (store.get().dictionary || []).length === 1);
      check("and saves the word", JSON.stringify(store.get().dictionary) === JSON.stringify(["definately"]), JSON.stringify(store.get().dictionary));
      check("a grammar card opens", await open("their is"));
      check("a grammar card has no Add to dictionary", !button("add-word"));
      button("dismiss").click();
      check("Dismiss removes the underline", await until(() => !marks().includes("their is")), marks().join("|"));
      await until(() => (store.get().ignored || []).length === 1);
      const saved = store.get().ignored || [];
      check("and saves the key, the words and what was around them", saved.length === 1 && /^[0-9a-f]{40}$/.test(saved[0].key) && saved[0].original === "their is" && saved[0].replacement === "there is" && saved[0].context.includes("but their is a"), JSON.stringify(saved));
    } else {
      await wait(800);  // the stored words and dismissals arrive a moment after the first check, and the next check applies them
      check("after the reload: the added word stays unmarked", !marks().includes("definately"), marks().join("|"));
      check("and the dismissed suggestion stays hidden", !marks().includes("their is"), marks().join("|"));
      check("while other suggestions are still marked", marks().includes("could of"), marks().join("|"));
      type();
      await wait(400);
      check("typing elsewhere doesn't bring them back", !marks().includes("their is") && !marks().includes("definately"), marks().join("|"));
      // the words around the dismissed one change: it is shown again
      plain.value = plain.value.replace("but their is a problem", "but their is a big problem");
      plain.dispatchEvent(new Event("input", { bubbles: true }));
      check("when the words around a dismissed suggestion change, it is shown again", await until(() => marks().includes("their is")), marks().join("|"));
      plain.value = plain.value.replace("but their is a big problem", "but their is a problem");
      plain.dispatchEvent(new Event("input", { bubbles: true }));
      check("and hidden again when they are back", await until(() => !marks().includes("their is")), marks().join("|"));
      // the settings screen removes entries: the suggestions come back, with no reload
      store.set({ dictionary: [] });
      check("removing the word from the list brings its underline back", await until(() => marks().includes("definately")), marks().join("|"));
      store.set({ ignored: [] });
      check("removing the dismissal from the list brings its suggestion back", await until(() => marks().includes("their is")), marks().join("|"));
    }
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  if (params.has("neverbox")) { // demo.html?neverbox, then ?neverbox&again after a reload: Never check this box, for one box and not its sibling
    const store = globalThis.__nitpickyStorage, again = params.has("again"), host = location.hostname.toLowerCase().replace(/^www\./, "");
    // A box that is checked shows its marks: the textarea through its mirror (hidden when the box is let go of, its old text still inside), a rich box through highlights.
    const marks = () => (document.activeElement === rich || $(".mirror").hidden ? [...(highlight("fix")?.size ? ["rich"] : [])] : [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent));
    const until = async (ok) => { for (let i = 0; i < 100 && !ok(); i++) await wait(20); return ok(); };
    const boxes = () => store.get().neverBoxes || [];
    const focusOn = async (el) => { (document.activeElement === el ? rich : el).focus(); el.focus(); await wait(50); };
    if (!again) {
      await until(() => marks().length > 0);
      clickAt(plain, plain.value.indexOf("definately") + 1);
      await until(() => !$(".fix-card").hidden);
      check("the card has Never check this box", $('.fix-card [data-action="never-box"]')?.textContent === "Never check this box");
      check("a box with an id has no may-not-stick note", !$(".fix-card").textContent.includes("may not stick"));
      $('.fix-card [data-action="never-box"]').click();
      check("it is saved by the site and the box's id", await until(() => boxes().length === 1) && JSON.stringify(boxes()) === JSON.stringify([{ site: host, kind: "id", value: "plain" }]), JSON.stringify(boxes()));
      check("and checking stops in that box at once", await until(() => marks().length === 0 && $(".pill").hidden), marks().join("|"));
      await focusOn(rich);
      check("the box next to it is still checked", await until(() => marks().length > 0), marks().join("|"));
      await focusOn(plain);
      await wait(600);
      check("the skipped box stays unchecked when it is focused again", marks().length === 0 && $(".pill").hidden, marks().join("|"));
      // a box with nothing to know it by: a path, with the note
      const bare = document.createElement("textarea");
      bare.value = "I definately want to go.";
      document.body.append(bare);
      await focusOn(bare);
      await until(() => marks().length > 0);
      $(".pill").click();
      check("a box with no id, name or label says it may not stick", $(".dash-card").hidden === false && $(".dash-card .dash-box").textContent.includes("may not stick"), $(".dash-card .dash-box")?.textContent);
      $('.dash-card [data-action="never-box"]').click();
      check("and is saved by its path, marked unstable", await until(() => boxes().length === 2) && boxes()[1].kind === "path" && boxes()[1].unstable === true, JSON.stringify(boxes()));
      bare.remove();
    } else {
      await wait(800);
      check("after the reload: the skipped box is still unchecked", marks().length === 0 && $(".pill").hidden, marks().join("|"));
      await focusOn(rich);
      check("and its sibling is checked", await until(() => marks().length > 0), marks().join("|"));
      store.set({ neverBoxes: [] });  // undo, from the settings list
      await focusOn(plain);
      check("undo brings checking back, with no reload", await until(() => marks().includes("definately")), marks().join("|"));
    }
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  if (params.has("keys")) { // demo.html?keys: the accept shortcut, wrapped underlines (card at the hovered or clicked line), and the card's Report view
    const store = globalThis.__nitpickyStorage;
    const marks = () => ($(".mirror").hidden ? [] : [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent));
    const until = async (ok, tries = 150) => { for (let i = 0; i < tries && !ok(); i++) await wait(20); return ok(); };
    const press = (el, init) => { const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, composed: true, ...init }); el.dispatchEvent(e); return e; };
    const ALT_ENTER = { key: "Enter", code: "Enter", altKey: true };
    const reset = async (text = original) => { plain.focus(); plain.value = text; plain.dispatchEvent(new Event("input", { bubbles: true })); plain.setSelectionRange(0, 0); await until(() => ["definately", "their is", "could of", "teh"].every((w) => marks().includes(w))); await wait(150); };
    const caret = (at) => { plain.focus(); plain.setSelectionRange(at, at); document.dispatchEvent(new Event("selectionchange")); };
    const cardShown = () => !$(".fix-card").hidden;
    await until(() => marks().length >= 5);
    // Alt+Enter, the default key
    caret(original.indexOf("definately") + 4);
    let e = press(plain, ALT_ENTER);
    check("Alt+Enter with the cursor inside a suggestion applies it", plain.value.startsWith("I definitely want") && e.defaultPrevented, plain.value.slice(0, 30));
    check("and opens no card, and the focus stays in the box", !cardShown() && document.activeElement === plain);
    await until(() => !marks().includes("definately"));
    caret(plain.value.indexOf("want") + 2);
    press(plain, ALT_ENTER);
    check("with the cursor between suggestions it applies the next one after it", plain.value.includes("but there is a problem") && plain.value.includes("could of"), plain.value.slice(0, 60));
    await reset();
    caret(plain.value.length);
    e = press(plain, ALT_ENTER);
    check("with the cursor after the last suggestion nothing changes", plain.value === original && !cardShown(), plain.value.slice(-30));
    await reset();
    caret(original.indexOf("their is"));
    press(plain, ALT_ENTER);
    check("a cursor at the start of a suggestion takes that one", plain.value.includes("but there is a problem"), plain.value.slice(0, 50));
    // an open card (hover, so the focus stays in the box): its suggestion is the one applied, and the focus stays
    await reset();
    const centre = (word) => { const r = [...$(".mirror").querySelectorAll(".fix, .clarity")].find((m) => m.textContent === word).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; };
    const move = ([x, y], target = plain) => target.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, composed: true, clientX: x, clientY: y, pointerType: "mouse" }));
    check("setup: the original text is marked again", await until(() => marks().includes("could of")), marks().join("|"));
    move([2, 2], document.body); move(centre("could of"));
    await until(cardShown, 40);
    check("setup: a hover opens the card for 'could of', the cursor stays in the box", cardShown() && $(".fix-card del").textContent === "could of" && document.activeElement === plain);
    press(plain, ALT_ENTER);
    check("Alt+Enter with a card open applies the card's suggestion", plain.value.includes("I could have asked"), plain.value.slice(0, 80));
    check("and the focus stays in the box", document.activeElement === plain);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); move([2, 2], document.body);
    // a changed key
    await reset();
    store.set({ acceptKey: "Ctrl+Shift+Y" });
    await wait(100);
    caret(original.indexOf("definately") + 4);
    e = press(plain, ALT_ENTER);
    check("with the key changed, Alt+Enter does nothing and is not swallowed", plain.value === original && !e.defaultPrevented);
    e = press(plain, { key: "Y", code: "KeyY", ctrlKey: true, shiftKey: true });
    check("and the new key applies the suggestion", plain.value.startsWith("I definitely want") && e.defaultPrevented, plain.value.slice(0, 30));
    store.set({ acceptKey: "Alt+Enter" });
    // not in a box that isn't checked
    const unchecked = async (name, values, back) => {
      await reset();
      store.set(values);
      await wait(200);
      caret(original.indexOf("definately") + 4);
      const ev = press(plain, ALT_ENTER);
      check(`Alt+Enter is left alone ${name}`, plain.value === original && !ev.defaultPrevented, `${plain.value.slice(0, 30)} ${ev.defaultPrevented}`);
      store.set(back);
      await wait(100);
    };
    await unchecked("on a paused site", { paused: [location.hostname] }, { paused: [] });
    await unchecked("with the extension off", { enabled: false }, { enabled: true });
    await unchecked("on a site that isn't on the list", { siteMode: "only", onlySites: ["not-this-site.example"] }, { siteMode: "all", onlySites: [] });
    await reset();
    caret(original.indexOf("definately") + 4);
    press(plain, ALT_ENTER);
    check("and it works again once the site is checked again", plain.value.startsWith("I definitely want"), plain.value.slice(0, 30));
    await reset();

    // A wrapped suggestion: the card sits by the line that was hovered or clicked, and by the first line for a key.
    const WRAP = "We will leave at this point in time.";
    const phrase = "at this point in time";
    // The card is placed one gap (8 px) under the line, or over it when there is no room: which line it was placed by.
    const placedBy = (r) => { const card = $(".fix-card").getBoundingClientRect(); return Math.abs(card.top - (r.bottom + 8)) < 3 || Math.abs(card.bottom - (r.top - 8)) < 3; };
    const nearer = (r2, r1) => placedBy(r2) && !placedBy(r1);
    const closeAll = async () => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); move([2, 2], document.body); await wait(80); };
    const narrow = document.createElement("textarea");
    narrow.id = "narrow"; narrow.rows = 8; narrow.style.cssText = "display:block;width:96px;font:16px/20px sans-serif";
    narrow.value = WRAP;
    const editable = document.createElement("div");
    editable.id = "narrow-rich"; editable.contentEditable = "true"; editable.style.cssText = "width:96px;font:16px/20px sans-serif";
    editable.textContent = WRAP;
    document.body.append(narrow, editable);
    const lines = {
      textarea: () => [...$(".mirror").querySelectorAll(".fix, .clarity")].find((m) => m.textContent === phrase)?.getClientRects() || [],
      rich: () => [...(highlight("clarity") || [])].concat([...(highlight("fix") || [])]).find((r) => r.toString() === phrase)?.getClientRects() || [],
    };
    for (const [kind, box] of [["textarea", narrow], ["rich", editable]]) {
      const rects = () => [...lines[kind]()].filter((r) => r.width > 1);
      box.scrollIntoView({ block: "center" });
      box.focus();
      await wait(200);  // the scroll's own event comes a frame later and gives up any hover started before it
      await until(() => rects().length >= 2);
      const [r1, r2] = rects();
      check(`${kind}: the underlined phrase wraps over two or more lines`, rects().length >= 2, String(rects().length));
      if (rects().length < 2) continue;
      const at2 = [r2.left + r2.width / 2, r2.top + r2.height / 2];
      move([2, 2], document.body);
      move(at2, box);
      await until(cardShown, 40);
      check(`${kind}: hovering the second line puts the card by the second line`, cardShown() && $(".fix-card del").textContent === phrase && nearer(r2, r1), `${cardShown()} ${JSON.stringify($(".fix-card").getBoundingClientRect())}`);
      await closeAll();
      const wordAt = WRAP.indexOf(phrase) + phrase.length - 2;
      if (kind === "textarea") { box.focus(); box.setSelectionRange(wordAt, wordAt); } else { const t = box.firstChild; box.focus(); getSelection().collapse(t, wordAt); }
      box.dispatchEvent(new MouseEvent("click", { bubbles: true, composed: true, clientX: at2[0], clientY: at2[1] }));
      await until(cardShown, 40);
      check(`${kind}: clicking the second line puts the card by the second line`, cardShown() && nearer(r2, r1), `${cardShown()}`);
      const before = rects()[1].top;
      scrollBy(0, scrollY > 60 ? -40 : 40);
      await wait(250);
      const after = rects()[1];
      check(`${kind}: the card follows that line when the page scrolls`, Math.abs(after.top - before) > 10 && cardShown() && nearer(after, rects()[0]), `${before} -> ${after.top}`);
      await closeAll();
      box.focus();
      if (kind === "textarea") box.setSelectionRange(0, 0); else getSelection().collapse(box.firstChild, 0);
      press(box, { key: "j", code: "KeyJ", altKey: true });
      await until(cardShown, 40);
      check(`${kind}: a key open puts the card by the first line`, cardShown() && $(".fix-card del").textContent === phrase && nearer(rects()[0], rects()[1]), `${cardShown()}`);
      await closeAll();
    }
    narrow.remove(); editable.remove();
    await reset();

    // "Report as wrong": the card shows what will be sent, and only Send report sends it (to the service worker, stood in for here).
    const byHand = [], browser = globalThis.chrome;
    let delivered = false;
    globalThis.chrome = { ...browser, runtime: { sendMessage: async (m) => { byHand.push(m); return delivered; }, getManifest: () => ({ version: "0.1.0" }) } };
    const openReportOn = async (word) => {
      clickAt(plain, plain.value.indexOf(word) + 2);
      await until(() => cardShown() && $(".fix-card del")?.textContent === word, 40);
      $('.fix-card [data-action="report"]')?.click();
      await wait(60);
    };
    clickAt(plain, original.indexOf("recieve") + 2);
    await until(cardShown, 40);
    check("the card offers 'Report as wrong'", $('.fix-card [data-action="report"]')?.textContent === "Report as wrong", $('.fix-card [data-action="report"]')?.textContent);
    await openReportOn("recieve");
    check("the report shows the sentence and the change that will be sent, and sends nothing yet",
      /recieve/.test($(".report-preview")?.textContent) && $(".fix-card del")?.textContent === "recieve" && $(".fix-card ins")?.textContent === "receive" && byHand.length === 0, $(".fix-card").textContent.slice(0, 160));
    $('.fix-card [data-action="report-cancel"]')?.click();
    await wait(60);
    check("Cancel goes back to the suggestion and sends nothing", !$(".report-preview") && $(".fix-card del")?.textContent === "recieve" && !!$('.fix-card [data-action="accept"]') && byHand.length === 0);
    await openReportOn("recieve");
    const should = $(".report-should");
    let heard = 0;
    const listen = () => heard++;
    document.addEventListener("keydown", listen);
    should?.focus();
    if (should) should.value = "received";
    should?.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, composed: true, key: "a" }));
    await wait(300);
    document.removeEventListener("keydown", listen);
    check("typing in the box stays in the card: the page's own shortcuts don't hear it", !!should && cardShown() && heard === 0, `${heard}`);
    $('.fix-card [data-action="report-send"]')?.click();
    await wait(80);
    const m = byHand[0] || {};
    check("Send report sends this sentence, the words, the suggestion, what it should say and the model",
      m.type === "nitpicky-report" && /recieve/.test(m.sentence) && m.original === "recieve" && m.suggestion === "receive" && m.should === "received" && m.model === "none", JSON.stringify(m));
    check("a send that fails says so and keeps what was typed", /Couldn't send/.test($(".report-status")?.textContent) && $(".report-should")?.value === "received" && !$('.fix-card [data-action="report-send"]').disabled, $(".report-status")?.textContent);
    delivered = true;
    $('.fix-card [data-action="report-send"]')?.click();
    await wait(80);
    check("a send that goes says so, with only Done left", $(".report-status")?.textContent === "Sent. Thank you." && !!$('.fix-card [data-action="report-done"]') && !$('.fix-card [data-action="report-send"]'), $(".fix-card").textContent.slice(0, 160));
    $('.fix-card [data-action="report-done"]')?.click();
    await wait(200);
    check("Done dismisses the reported suggestion", !marks().includes("recieve") && byHand.length === 2, `${marks()} ${byHand.length}`);
    await closeAll();
    const modelId = globalThis.NitpickyFeedback.modelId;
    globalThis.NitpickyFeedback.modelId = () => "own";
    await reset();
    clickAt(plain, original.indexOf("their is") + 2);
    await until(cardShown, 40);
    check("a suggestion from the writer's own model has no report: its output isn't ours to collect", cardShown() && !$('.fix-card [data-action="report"]'));
    globalThis.NitpickyFeedback.modelId = modelId;
    await closeAll();

    // The rule's Tip line and the rule id in Report: the test engine's suggestions carry no rule, so each phase gives every suggestion one:
    // "capitals" (a rules.json cardTip), "spelling" (none), then no rule at all
    const engine = globalThis.NitpickyEngine, realCheck = engine.check;
    for (const [n, [rule, tip]] of [["capitals", true], ["spelling", false], [undefined, false]].entries()) {
      let asked = 0;
      engine.check = (text, ...rest) => { asked++; return realCheck.call(engine, text, ...rest).map((x) => ({ ...x, rule })); };
      await reset(n % 2 ? original : original + " ");  // another text each time, so the page checks again
      await until(() => asked > 0, 100);  // the page's own check (it waits for the writer to pause) has run with the stand-in
      await wait(150);
      clickAt(plain, original.indexOf("definately") + 2);
      await until(() => cardShown() && $(".fix-card del")?.textContent === "definately", 40);
      const shown = $(".fix-card .tip")?.textContent || "";
      check(tip ? "a suggestion whose rule has a card tip shows the Tip line (its cardTip, not its settings tip), from rules.json" : `a suggestion ${rule ? "whose rule has no tip" : "with no rule"} shows no Tip line, and the reason stays`,
        cardShown() && $(".fix-card del")?.textContent === "definately" && !!$(".fix-card .reason") && (tip ? /^Tip:/.test(shown) && shown.includes(globalThis.NitpickyRules.CARD_TIPS.capitals) && !shown.includes("Off by default") : !$(".fix-card .tip")), shown);
      $('.fix-card [data-action="report"]')?.click();
      await wait(60);
      byHand.length = 0;
      delivered = false;
      $('.fix-card [data-action="report-send"]')?.click();
      await wait(80);
      check(rule ? `a report names the rule id (${rule})` : "a report on a suggestion with no rule names none", byHand.length === 1 && byHand[0].rule === rule, JSON.stringify(byHand[0]));
      $('.fix-card [data-action="report-cancel"]')?.click();
      await closeAll();
    }
    engine.check = realCheck;
    globalThis.chrome = browser;
    await reset();

    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  if (params.has("rulesync")) { // demo.html?rulesync: the writer's rule overrides reach every check, and a change applies with no reload
    const engine = globalThis.NitpickyEngine, store = globalThis.__nitpickyStorage, asked = [], real = engine.check;
    engine.check = (text, breaks, opts) => { asked.push(JSON.parse(JSON.stringify(opts ?? null))); return real(text, breaks, opts); };
    const rulesOf = (o) => JSON.stringify(globalThis.NitpickyRules.normalize(o?.rules));
    const type = () => { plain.setRangeText(" x", plain.value.length, plain.value.length, "end"); plain.dispatchEvent(new Event("input", { bubbles: true })); };
    const next = async () => { const n = asked.length; type(); for (let i = 0; i < 100 && asked.length === n; i++) await wait(20); return asked.at(-1); };
    check("with no stored rules, a check carries none", rulesOf(await next()) === "{}", rulesOf(asked.at(-1)));
    store.set({ rules: { cap1: false, "removed-long-ago": true, capitals: false } });  // capitals: false is its default, and one id doesn't exist
    check("a changed setting applies on the next check, with no reload", rulesOf(await next()) === JSON.stringify({ cap1: false }), rulesOf(asked.at(-1)));
    const n = asked.length;
    store.set({ rules: { "ai-words": false } });
    for (let i = 0; i < 100 && asked.length === n; i++) await wait(20);
    check("and a change alone, with nothing typed, is checked again soon", asked.length > n && rulesOf(asked.at(-1)) === JSON.stringify({ "ai-words": false }), `${asked.length} ${rulesOf(asked.at(-1))}`);
    store.set({ rules: {} });
    check("a reset goes back to the defaults at once", rulesOf(await next()) === "{}", rulesOf(asked.at(-1)));
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((r) => r.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
    return;
  }
  await document.fonts.load('600 14px "Nitpicky UI"');
  check("the bundled font loads", document.fonts.check('600 14px "Nitpicky UI"') && [...document.fonts].some((f) => f.family.includes("Nitpicky UI") && f.status === "loaded"));
  check("the interface uses the bundled font", getComputedStyle($(".pill-text")).fontFamily.includes("Nitpicky UI"), getComputedStyle($(".pill-text")).fontFamily);
  check("the logo stays still until the pill is clicked", ![$(".logo-nib"), ...ui.querySelectorAll(".logo-dot")].some((el) => el.getAnimations().length));
  const marks =() => [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent);
  check("underlines the errors in a text box", marks().includes("definately") && marks().includes("their is") && marks().includes("could of"), marks().join("|"));
  check("leaves intentional style alone", !marks().some((m) => /honestly|Not my best|And/.test(m)), marks().join("|"));
  check("pill shows the count", /\d+ suggestions/.test($(".pill-text").textContent), $(".pill-text").textContent);
  // What the popup asks the page: its counts and words, and opening the summary.
  const handle = globalThis.__nitpickyHandle || (() => undefined);
  const counted = handle({ type: "nitpicky-counts" });
  check("the popup gets this page's counts and words", JSON.stringify(counted) === JSON.stringify({ fixes: $(".mirror").querySelectorAll(".fix").length, suggestions: $(".mirror").querySelectorAll(".clarity").length, words: NitpickyTools.textStats(plain.value).words, status: NitpickyEngine.status?.() ?? null }), JSON.stringify(counted));
  const reviewed = handle({ type: "nitpicky-review" });
  check("Review all from the popup opens the summary", reviewed?.opened === true && !$(".dash-card").hidden, JSON.stringify(reviewed));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  const mirrorRect = $(".mirror").getBoundingClientRect(), fieldRect = plain.getBoundingClientRect();
  check("mirror sits exactly over the field", Math.abs(mirrorRect.top - fieldRect.top) < 1 && Math.abs(mirrorRect.width - fieldRect.width) < 1);
  // The marks must not change how the text is measured: the page's font (Georgia here), not the interface's, or lines wrap elsewhere and underlines drift.
  const unmarked = $(".mirror").cloneNode(false);
  unmarked.textContent = $(".mirror").textContent;
  $(".mirror").after(unmarked);
  const drift = [...$(".mirror").querySelectorAll("[data-at]")].map((s) => {
    const r = document.createRange(), at = Number(s.dataset.at);
    r.setStart(unmarked.firstChild, at); r.setEnd(unmarked.firstChild, at + s.textContent.length);
    const a = s.getClientRects()[0], b = r.getClientRects()[0];
    return Math.max(Math.abs(a.left - b.left), Math.abs(a.width - b.width));
  });
  unmarked.remove();
  check("underlines sit under their words in the page's own font", drift.length > 0 && drift.every((d) => d < 0.6), drift.map((d) => d.toFixed(2)).join());

  // New underlines draw left to right, in reading order. Pausing partway shows the reveal in progress.
  const drawing = ui.getAnimations().filter((a) => a.animationName === "underline-draw");
  moving("new underlines draw in", drawing.length === marks().length, !drawing.length && marks().length > 0, `${drawing.length} of ${marks().length}`);
  const delays = [...$(".mirror").querySelectorAll(".appear")].map((s) => parseFloat(s.style.animationDelay));
  check("underlines draw in reading order", delays.every((d, i) => i === 0 || d >= delays[i - 1]) && delays[1] > delays[0], delays.join(","));
  drawing.forEach((a) => { a.pause(); a.currentTime = 200; });
  const partway = parseFloat(getComputedStyle($(".mirror .appear")).maskSize);
  moving("the reveal runs from 0 to the full width", partway > 0 && partway < 100, partway === 100, String(partway));
  if (shot === "wipe") return;
  drawing.forEach((a) => a.finish());
  const underlineColor = () => getComputedStyle($(".mirror .fix")).textDecorationColor;
  check("the finished underline is fully visible", getComputedStyle($(".mirror .appear")).maskSize.startsWith("100%"), getComputedStyle($(".mirror .appear")).maskSize);
  check("underline contrasts with a light field", underlineColor() === "rgb(200, 56, 74)", underlineColor());
  check("an error's underline is wavy", getComputedStyle($(".mirror .fix")).textDecorationStyle === "wavy");
  const sampleClarity = document.createElement("span");
  sampleClarity.className = "clarity";
  $(".mirror").append(sampleClarity);
  check("a suggestion's underline is dashed, in amber", getComputedStyle(sampleClarity).textDecorationStyle === "dashed" && getComputedStyle(sampleClarity).textDecorationColor === "rgb(201, 154, 31)", getComputedStyle(sampleClarity).textDecorationColor);
  sampleClarity.remove();
  plain.style.background = "#111";
  plain.dispatchEvent(new Event("scroll"));
  check("underline contrasts with a dark field", underlineColor() === "rgb(232, 104, 122)", underlineColor());
  plain.style.background = "";
  plain.dispatchEvent(new Event("scroll"));

  // Cards follow the site's background, whatever the system theme is.
  const cardColor = () => getComputedStyle($(".fix-card")).backgroundColor;
  const pageBackground = document.body.style.background;
  clickAt(plain, original.indexOf("definately") + 2);
  await wait(30);
  check("card is the light cream surface on a light site", cardColor() === "rgb(255, 250, 240)" && getComputedStyle($(".fix-card")).color === "rgb(27, 26, 23)", cardColor());
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  document.body.style.background = "#14110f";
  plain.dispatchEvent(new Event("scroll"));
  clickAt(plain, original.indexOf("definately") + 2);
  await wait(30);
  check("card is the dark surface, with a light border, on a dark site", cardColor() === "rgb(38, 35, 29)" && getComputedStyle($(".fix-card")).borderTopColor === "rgb(74, 68, 58)", `${cardColor()} ${getComputedStyle($(".fix-card")).borderTopColor}`);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  document.body.style.background = "oklch(0.97 0.01 80)";
  plain.dispatchEvent(new Event("scroll"));
  clickAt(plain, original.indexOf("definately") + 2);
  await wait(30);
  check("theme detection reads modern color formats", cardColor() === "rgb(255, 250, 240)", cardColor());
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  document.body.style.background = pageBackground;
  plain.dispatchEvent(new Event("scroll"));

  // Closing fades a copy that removes itself, leaving exactly one real card behind.
  await wait(200);
  check("closing animation leaves nothing behind", ui.querySelectorAll(".card").length === 5, String(ui.querySelectorAll(".card").length));

  // While typing, underlines stay on their words instead of drifting.
  const typed = "Hello. I definately agree.";
  plain.value = typed;
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  plain.setRangeText("Well ", 0, 0, "end");
  plain.dispatchEvent(new InputEvent("input", { bubbles: true }));
  const shifted = [...$(".mirror").querySelectorAll(".fix")].map((s) => s.textContent);
  check("underlines stay on their word while typing", shifted.length === 1 && shifted[0] === "definately", shifted.join("|"));
  await wait(650);
  plain.value = original;
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  plain.setSelectionRange(0, 0);

  // No card may ever cover the pill, including for words right next to it.
  const clearOfPill = (card) => {
    const a = card.getBoundingClientRect(), b = $(".pill").getBoundingClientRect();
    return a.right <= b.left || a.left >= b.right || a.bottom <= b.top || a.top >= b.bottom;
  };
  const inWindow = (card) => {
    const a = card.getBoundingClientRect();
    return a.top >= 0 && a.left >= 0 && a.bottom <= innerHeight && a.right <= innerWidth;
  };
  clickAt(plain, original.indexOf("definately") + 2);
  const total = marks().length, covered = [];
  for (let i = 0; i < total; i++) {
    $(".fix-card").getAnimations().forEach((a) => a.finish());  // measure where it lands, not mid-glide
    if (!clearOfPill($(".fix-card")) || !inWindow($(".fix-card"))) covered.push($(".fix-card del").textContent);
    button("next").click();
  }
  check("suggestion cards stay clear of the pill", covered.length === 0, covered.join("|"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  const nearPill = "because i dont recieve";
  plain.focus();
  plain.setSelectionRange(original.indexOf(nearPill), original.indexOf(nearPill) + nearPill.length);
  await wait(50);
  $(".rewrite-button").click();
  settle();
  check("the rewrite card stays clear of the pill", clearOfPill($(".rewrite-card")) && inWindow($(".rewrite-card")));
  $('.rewrite-card [data-action="keep"], .rewrite-card [data-action="stop"]').click();
  plain.setSelectionRange(0, 0);
  await wait(50);

  clickAt(plain, original.indexOf("definately") + 2);
  check("clicking an underline opens its card", !$(".fix-card").hidden && $(".fix-card del").textContent === "definately");
  check("card shows the replacement and reason", $(".fix-card ins").textContent === "definitely" && $(".reason").textContent.length > 0);
  check("a click leaves the cursor in the text", document.activeElement === plain);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  plain.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyJ", key: "j", altKey: true, bubbles: true }));
  check("the keyboard shortcut moves focus into the card", ui.activeElement === button("accept"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  clickAt(plain, original.indexOf("definately") + 2);
  if (shot === "fix") { await wait(300); return; }

  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  check("Escape closes the card and returns to the field", $(".fix-card").hidden && document.activeElement === plain);

  // Hover: the timings are desktop/win/src/hover.rs's, pinned by tests/hover-timing-check.mjs.
  {
    const OPEN = 400, CLOSE = 300;
    const centre = (word) => {
      const r = [...$(".mirror").querySelectorAll(".fix, .clarity")].find((m) => m.textContent === word).getBoundingClientRect();
      return [r.left + r.width / 2, r.top + r.height / 2];
    };
    const move = ([x, y], target = plain, pointerType = "mouse") => target.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, composed: true, clientX: x, clientY: y, pointerType }));
    const away = [2, 2], onWord = () => centre("definately"), shown = () => !$(".fix-card").hidden;
    const reset = async () => { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); move(away, document.body); await wait(60); plain.focus(); plain.setSelectionRange(0, 0); };
    await reset();
    move(away, document.body);
    move(onWord());
    await wait(OPEN - 150);
    check("hover: not open before 400 ms", !shown());
    await wait(250);
    check("hover: 400 ms on an underline opens its card", shown() && $(".fix-card del").textContent === "definately", $(".fix-card").textContent);
    check("hover: a mouse open keeps the writer's cursor", document.activeElement === plain && plain.selectionStart === 0);
    move(away, document.body);
    await wait(CLOSE - 120);
    check("hover: the card is still there before 300 ms", shown());
    await wait(220);
    check("hover: leaving closes a hover-opened card after 300 ms", !shown());
    move(onWord());
    await wait(200);
    move(away, document.body);
    await wait(OPEN + 100);
    check("hover: a 200 ms pass opens nothing", !shown());
    move(onWord());
    await wait(OPEN + 100);
    move(onWord(), $(".fix-card"));
    await wait(CLOSE + 150);
    check("hover: the pointer on the card keeps it open", shown());
    move(away, document.body);
    await wait(CLOSE + 150);
    check("hover: and leaving the card closes it", !shown());
    await reset();
    clickAt(plain, original.indexOf("definately") + 2);
    move(onWord());
    move(away, document.body);
    await wait(CLOSE + OPEN + 100);
    check("hover: a click-opened card stays when the mouse leaves", shown());
    await reset();
    move(onWord());
    await wait(OPEN + 100);
    move(onWord(), $(".fix-card"));
    $(".fix-card").dispatchEvent(new MouseEvent("click", { bubbles: true, composed: true }));
    move(away, document.body);
    await wait(CLOSE + 150);
    check("hover: using the card makes it stay, like a click-opened one", shown());
    await reset();
    move(onWord());
    await wait(200);
    document.dispatchEvent(new Event("scroll"));
    await wait(OPEN);
    check("hover: a scroll cancels a pending hover", !shown());
    move(onWord());
    await wait(200);
    plain.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, composed: true, pointerType: "mouse" }));
    await wait(OPEN);
    check("hover: a press cancels a pending hover", !shown());
    move(onWord());
    await wait(200);
    dispatchEvent(new Event("blur"));
    await wait(OPEN);
    check("hover: the window losing focus cancels a pending hover", !shown());
    move(onWord(), plain, "touch");
    await wait(OPEN + 100);
    check("hover: touch never opens a card", !shown());
    move(away, document.body);
    move(onWord());
    await wait(OPEN + 100);
    document.dispatchEvent(new Event("scroll"));
    await wait(60);
    check("hover: a scroll closes a hover-opened card", !shown());
    move(onWord());
    await wait(OPEN + 100);
    plain.setRangeText(" x", plain.value.length, plain.value.length, "end");
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    check("hover: typing closes the card", !shown());
    plain.value = original;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await reset();
    await wait(800);  // the recheck after the restore
  }

  clickAt(plain, original.indexOf("definately") + 2);
  const countBefore = marks().length;
  button("accept").click();
  check("Accept changes the text", plain.value.startsWith("I definitely want"), plain.value.slice(0, 30));
  check("Accept removes that underline", marks().length === countBefore - 1, `${countBefore} -> ${marks().length}`);
  check("Accept moves to the next suggestion", !$(".fix-card").hidden);
  check("Accept shows what changed", !!$(".mirror .flash") && $(".mirror .flash").textContent === "definitely", $(".mirror").innerHTML.slice(0, 120));
  moving("the card glides to the next suggestion", $(".fix-card").classList.contains("gliding"), !$(".fix-card").classList.contains("gliding") && !$(".fix-card").hidden);
  $(".mirror .flash").getAnimations().forEach((a) => a.finish());
  check("the green settle is green", getComputedStyle($(".mirror .flash")).backgroundColor.startsWith("rgba(84, 160, 106"), getComputedStyle($(".mirror .flash")).backgroundColor);
  await wait(FLASH_WAIT);
  check("the green settle stays a moment", !!$(".mirror .flash"));
  await wait(SETTLE_MS - FLASH_WAIT + 150);
  check("then clears itself after about 1.5 s", !$(".mirror .flash"));

  const dismissedWord = $(".fix-card del").textContent;
  button("dismiss").click();
  check("Dismiss leaves the text alone", plain.value.includes(dismissedWord));
  check("Dismiss removes the underline", !marks().includes(dismissedWord));
  check("underlines already shown don't redraw", !ui.getAnimations().some((a) => a.animationName === "underline-draw" && a.playState === "running"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

  // Summary panel from the pill: counts, dismissed items and restoring them.
  const tab = (name) => $(`[data-tab="${name}"]`).click();
  const tabCount = (name) => Number($(`[data-tab="${name}"] .count`)?.textContent || 0);
  check("the pill carries the wordmark with two dots and a nib", !!$(".pill .logo .logo-nib") && ui.querySelectorAll(".pill .logo-dot").length === 2);
  [$(".logo-nib"), ...ui.querySelectorAll(".logo-dot")].forEach((el) => el.getAnimations().forEach((a) => a.finish()));
  check("the nib is hidden at rest", getComputedStyle($(".logo-nib")).opacity === "0");
  // The outline is in the nib's own units and the shadow in the logo's (about 83 to the pixel), so each is measured in pixels before it counts.
  const nibPx = $(".logo").getBoundingClientRect().height / $(".logo").viewBox.baseVal.height, nibStyle = getComputedStyle($(".logo-nib"));
  const nibCtm = $(".logo-nib path").getScreenCTM(), strokePx = parseFloat(nibStyle.strokeWidth) * Math.hypot(nibCtm.a, nibCtm.b);
  check("the nib has an outline of at least two pixels, so it shows on any page", strokePx >= 2, `${strokePx}px`);
  check("the nib has a shadow of at least a pixel", /drop-shadow/.test(nibStyle.filter) && Math.max(...nibStyle.filter.match(/-?[\d.]+(?=px)/g).map(Number)) * nibPx >= 1, nibStyle.filter);
  check("the dots stay after the animation", getComputedStyle($(".logo-dot")).transform === "none");
  const roundDot = $(".logo-dot").getBoundingClientRect();
  check("the pill's i-dots are about 4 pixels and nearly round (the font's own dot)", roundDot.width >= 3.5 && roundDot.width <= 5.5 && Math.abs(roundDot.width / roundDot.height - 1) < .1, `${roundDot.width} x ${roundDot.height}`);
  $(".pill").click();
  const logoAnimations = [$(".logo-nib"), ...ui.querySelectorAll(".logo-dot")].flatMap((el) => el.getAnimations());
  if (reduced) check("under reduced motion the nib stays still", logoAnimations.length === 0, String(logoAnimations.length));
  else {
  check("clicking the pill animates the nib and both dots", logoAnimations.length === 3, String(logoAnimations.length));
  const lasts = logoAnimations.map((a) => a.effect.getComputedTiming().endTime / a.playbackRate);
  check("the pen and the dots are done together, in under a second", Math.max(...lasts) <= 950 && Math.min(...lasts) === Math.max(...lasts), lasts.join(" "));
  // The pen must move smoothly: no sudden jumps or changes of speed from one frame to the next.
  const path = $(".logo-nib").getAnimations()[0].effect.getKeyframes().map((k) => k.transform.match(/-?[\d.]+/g).slice(0, 2).map(Number));
  const unit = $(".logo").viewBox.baseVal.height / 62.5;  // the measures below are in the old 62.5-tall logo's units
  const steps = path.slice(1).map((p, i) => Math.hypot(p[0] - path[i][0], p[1] - path[i][1]) / unit);
  const jolts = steps.slice(1).map((s, i) => Math.abs(s - steps[i]));
  check("the pen never jumps", Math.max(...steps) < 9, String(Math.max(...steps)));
  check("the pen's speed changes gradually", Math.max(...jolts) < 1.2, String(Math.max(...jolts)));
  const replays = logoAnimations[0].currentTime;
  $(".pill").click();
  $(".pill").click();
  check("repeat clicks don't restart the pen", $(".logo-nib").getAnimations()[0] === logoAnimations[0] && logoAnimations[0].currentTime >= replays);
  const pen = () => [$(".logo-nib"), ...ui.querySelectorAll(".logo-dot")].flatMap((el) => el.getAnimations()), still = () => pen().forEach((a) => a.finish());
  still();
  if ($(".dash-card").hidden) { $(".pill").click(); still(); }
  $(".pill").click();
  check("closing the panel doesn't play the pen", $(".dash-card").hidden && pen().length === 0, String(pen().length));
  $(".pill").click();
  check("opening it does", !$(".dash-card").hidden && pen().length === 3, String(pen().length));
  if (shot === "logo") {
    // Enlarged and frozen partway, to check by eye where the nib is and which dots have landed.
    logoAnimations.forEach((a) => { a.pause(); a.currentTime = Number(params.get("t")); });
    Object.assign($(".logo").style, { width: "480px", height: "121px" });
    $(".dash-card").style.opacity = "0";  // still focusable, so the interface stays open
    $(".pill").style.top = "120px";
    return;
  }
  }
  check("the pill opens the summary", !$(".dash-card").hidden && $(".fix-card").hidden);
  check("the tabs count what's in them", tabCount("suggestions") === marks().length && tabCount("history") === 2, `${tabCount("suggestions")},${tabCount("history")}`);
  check("summary splits suggestions by type", /Grammar \d/.test($(".types")?.textContent || ""), $(".types")?.textContent);
  check("keyboard focus starts on Review", ui.activeElement === $('.dash-card [data-action="review"]'));
  check("suggestions come first, with nothing else in the way", $('[data-tab="suggestions"]').getAttribute("aria-selected") === "true" && !$(".dash-body .origin-bar") && !$(".dash-body .stats"));
  const panelHeight = $(".dash-card").getBoundingClientRect().height;
  check("the panel isn't a tall column", panelHeight <= 400, String(panelHeight));
  tab("history");
  check("history lists the dismissed item", $(".dash-card").textContent.includes(dismissedWord));
  check("history lists the recent fix", $(".dash-card").textContent.includes("definitely"));
  check("switching tabs doesn't change the panel's size", $(".dash-card").getBoundingClientRect().height === panelHeight);
  check("focus stays on the chosen tab", ui.activeElement === $('[data-tab="history"]'));
  $('[data-tab="history"]').dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
  check("arrow keys move between tabs", $('[data-tab="suggestions"]').getAttribute("aria-selected") === "true" && ui.activeElement === $('[data-tab="suggestions"]'));
  tab("history");
  settle();
  const dashRect = $(".dash-card").getBoundingClientRect(), pillRect = $(".pill").getBoundingClientRect();
  check("summary doesn't cover the pill", dashRect.bottom <= pillRect.top || dashRect.top >= pillRect.bottom, `${dashRect.top}-${dashRect.bottom} vs ${pillRect.top}-${pillRect.bottom}`);
  if (shot === "dash") { await wait(300); return; }
  $('.dash-card [data-action="restore"]').click();
  check("Restore brings the underline back", marks().includes(dismissedWord), marks().join("|"));
  check("Restore updates the summary", tabCount("history") === 1 && $(".dash-card").textContent.includes("Nothing dismissed."));
  tab("suggestions");
  $('.dash-card [data-action="review"]').click();
  check("Review opens the first suggestion and closes the summary", !$(".fix-card").hidden && $(".dash-card").hidden);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  $(".pill").click();
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  check("Escape closes the summary and returns to the field", $(".dash-card").hidden && document.activeElement === plain);
  $(".pill").click();
  plain.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  check("clicking back in the field closes the summary", $(".dash-card").hidden);

  plain.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyJ", key: "j", altKey: true, bubbles: true }));
  check("Alt+J opens a suggestion from the keyboard", !$(".fix-card").hidden);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

  // Rewrite appears only on selection, and never changes text until asked.
  plain.focus();
  const before = plain.value;
  check("no Rewrite button without a selection", $(".rewrite-button").hidden);
  const phrase = "in order to save time";
  if (before.includes(phrase)) {
    plain.setSelectionRange(before.indexOf(phrase), before.indexOf(phrase) + phrase.length);
    await wait(50);
    check("Rewrite button appears on selection", !$(".rewrite-button").hidden);
    $(".rewrite-button").click();
    check("Rewrite opens a preview without changing text", !$(".rewrite-card").hidden && plain.value === before);
    if (shot === "rewrite") { await wait(300); return; }
    $('.rewrite-card [data-action="keep"], .rewrite-card [data-action="stop"]').click(); // the rewriter's answers have their own block below
  } else {
    check("rewrite phrase was present", false, before);
  }

  // Rich text: underlines use highlights, and accepted edits don't break the markup.
  rich.focus();
  await wait(50);
  check("underlines a rich editor without changing its HTML", highlight("fix")?.size >= 3 && rich.querySelector("b")?.textContent === "seperate", String(highlight("fix")?.size));
  check("rich editor gets no mirror", $(".mirror").hidden);
  const walker = document.createTreeWalker(rich, NodeFilter.SHOW_TEXT);
  walker.nextNode();
  const firstText = walker.currentNode, at = firstText.data.indexOf("cant");
  getSelection().collapse(firstText, at + 1);
  rich.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  check("clicking in a rich editor opens the card", !$(".fix-card").hidden && $(".fix-card del").textContent === "cant");
  if (shot === "rich") return;
  button("accept").click();
  check("Accept edits a rich editor", rich.textContent.includes("We can't"), rich.textContent);
  check("a rich editor gets the green settle too", !!highlight("flash"));
  rich.dispatchEvent(new InputEvent("input", { bubbles: true }));
  check("typing again clears the green settle at once", !highlight("flash"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

  // Scrolling text box: the underline must follow the scrolled text.
  scrolling.focus();
  await wait(50);
  scrolling.scrollTop = 80;
  scrolling.dispatchEvent(new Event("scroll"));
  await wait(50);
  check("underline follows a scrolled field", Math.abs($(".mirror").scrollTop - scrolling.scrollTop) < 2, `${$(".mirror").scrollTop} vs ${scrolling.scrollTop}`);

  // Leaving the field hides everything. Typing rechecks after a pause.
  scrolling.value = "They dont know.";
  scrolling.dispatchEvent(new Event("input", { bubbles: true }));
  check("waits for a pause before checking", marks().length === 0 || !marks().includes("dont"));
  await wait(650);
  check("checks after a pause", marks().includes("dont"), marks().join("|"));
  scrolling.blur();
  await wait(250);
  check("leaving the field hides the interface", $(".pill").hidden && $(".mirror").hidden);

  // HTML in a text box must stay text.
  plain.value = 'I dont <img src=x onerror="window.__hacked=1"> know.';
  plain.focus();
  await wait(50);
  check("HTML in user text is not rendered", !$(".mirror img") && !window.__hacked);

  // The summary shows user text too, and must not render it as HTML.
  plain.value = "Say <img src=x onerror='window.__hacked=2'> <img src=x onerror='window.__hacked=2'> now.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  plain.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyJ", key: "j", altKey: true, bubbles: true }));
  if (!$(".fix-card").hidden) button("dismiss").click();
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  $(".pill").click();
  tab("history");
  check("HTML is not rendered in the summary", !$(".dash-card img") && !window.__hacked);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

  // With nothing to fix, the pill still opens the summary.
  plain.value = "All good here.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  check('the pill says "Looks good"', $(".pill-text").textContent === "Looks good", $(".pill-text").textContent);
  $(".pill").click();
  check("the summary opens when there's nothing to fix", !$(".dash-card").hidden && $(".dash-card").textContent.includes("Nothing to review") && !$('.dash-card [data-action="review"]'));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

  // An empty editor that draws its placeholder as text when it loses focus (chat boxes do). A mouse click on the pill leaves the writer's
  // cursor in the box, so nothing redraws and the summary stays open.
  const hinted = document.createElement("div");
  hinted.contentEditable = "true";
  const hint = () => { hinted.innerHTML = '<p><span contenteditable="false">Write a message</span></p>'; };
  hint();
  hinted.addEventListener("focus", () => { hinted.innerHTML = "<p><br></p>"; });
  hinted.addEventListener("blur", () => { if (!hinted.textContent) hint(); });
  document.body.append(hinted);
  hinted.focus();
  await wait(650);
  const mouse = (el, type) => el.dispatchEvent(new MouseEvent(type, { bubbles: true, composed: true, cancelable: true, detail: 1 }));
  mouse($(".pill"), "click");
  await wait(250);
  check("the summary stays open on an empty editor with a placeholder", !$(".dash-card").hidden && !$(".pill").hidden && document.activeElement === hinted);
  mouse($('.dash-card [data-tab="stats"]'), "click");
  await wait(250);
  check("changing its tab with the mouse keeps it open", !$(".dash-card").hidden && $('[data-tab="stats"]').getAttribute("aria-selected") === "true" && document.activeElement === hinted);
  check("a press on the summary never takes the cursor out of the box", !mouse($(".dash-body"), "mousedown"));
  check("a press on a card's blank part keeps the card", [...ui.querySelectorAll(".card:not(.dash-card):not(.closing)")].every((card) => card.tabIndex === -1 && card.hasAttribute("tabindex")));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  hinted.blur();
  await wait(250);
  hinted.remove();
  // The chip for tight boxes draws its states as icons, never as characters of the page's font.
  const chip = $(".pill-mini");
  plain.focus();
  await wait(650);
  check("the chip's check is an icon", !!chip.querySelector("svg") && chip.textContent === "" && $(".pill").classList.contains("clear"), chip.innerHTML);

  // The test engine leaves these alone.
  const clean = ["And honestly? Not my best idea.", "But it was very, very cold.", "He had had enough.", "They don't care."];
  for (const text of clean) check(`no suggestion on: ${text}`, NitpickyEngine.check(text).length === 0, JSON.stringify(NitpickyEngine.check(text)));

  // The model answers later than the test engine, so the interface has to cope with results arriving at any time.
  const { check: testCheck, status: testStatus } = NitpickyEngine;
  let modelFound = [], modelStatus = "checking";
  NitpickyEngine.check = () => modelFound;
  NitpickyEngine.status = () => modelStatus;
  plain.focus();
  plain.value = "She go home and he go too.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  check("the chip's waiting state is an icon", !!chip.querySelector("svg") && chip.textContent === "", chip.innerHTML);
  check("the pill doesn't claim success while the model reads", $(".pill-text").textContent === "Checking…", $(".pill-text").textContent);
  const { starting: wasStarting } = NitpickyEngine;
  NitpickyEngine.starting = () => true;
  NitpickyEngine.onUpdate();
  check("while the model is still loading, the pill says Starting…", $(".pill-text").textContent === "Starting…", $(".pill-text").textContent);
  NitpickyEngine.starting = wasStarting;
  $(".pill").click();
  check("the summary says it's still checking", $(".dash-card").textContent.includes("Still checking") && !$(".dash-card").textContent.includes("Nothing to review"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  modelStatus = "offline";
  NitpickyEngine.onUpdate();
  check("the pill says when the model isn't running", $(".pill-text").textContent === "Model offline", $(".pill-text").textContent);
  $(".pill").click();
  check("the summary says the text wasn't checked", $(".dash-card").textContent.includes("wasn't checked"));
  {
    const sent = [], runtime = globalThis.chrome.runtime;
    globalThis.chrome.runtime = { ...runtime, sendMessage: async (m) => { sent.push(m); } };
    ui.querySelector('.dash-card [data-action="fix-model"]')?.click();
    globalThis.chrome.runtime = runtime;
    check("and Troubleshoot there opens the model's page", JSON.stringify(sent) === '[{"type":"nitpicky-fix","part":"model"}]' && $(".dash-card").hidden, JSON.stringify(sent));
    $(".pill").click();
  }
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  modelStatus = "nomodel";
  NitpickyEngine.onUpdate();
  check("with no model the pill says so, never Looks good", $(".pill-text").textContent === "No model" && !$(".pill").classList.contains("clear"), $(".pill-text").textContent);
  $(".pill").click();
  check("and the summary says the text isn't checked", $(".dash-card").textContent.includes("isn't checked"), $(".dash-card").textContent);
  {
    const sent = [], runtime = globalThis.chrome.runtime;
    globalThis.chrome.runtime = { ...runtime, sendMessage: async (m) => { sent.push(m); } };
    ui.querySelector('.dash-card [data-action="add-model"]')?.click();
    globalThis.chrome.runtime = runtime;
    check("with a button that adds one", JSON.stringify(sent) === '[{"type":"nitpicky-add-model"}]' && $(".dash-card").hidden, JSON.stringify(sent));
  }
  modelStatus = null;
  const goFix = (start) => ({ start, end: start + 2, replacement: "goes", reason: "The spelling or form of this word looks off.", type: "grammar" });
  modelFound = [goFix(4)];
  NitpickyEngine.onUpdate();
  check("a result that arrives later shows up", marks().join("|") === "go" && $(".pill-text").textContent === "1 suggestion", marks().join("|"));
  clickAt(plain, 5);
  await wait(30);
  modelFound = [goFix(4), goFix(19)];
  NitpickyEngine.onUpdate();
  check("a result doesn't change the list under an open card", $(".pill-text").textContent === "1 suggestion" && !$(".fix-card").hidden, $(".pill-text").textContent);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  check("it appears once the card closes", $(".pill-text").textContent === "2 suggestions", $(".pill-text").textContent);
  check("the pill shows its counts as a dot and a number", $(".pill-counts .fixes")?.textContent.trim() === "2" && $(".pill-counts")?.hidden === false, $(".pill-counts")?.textContent);
  const springs = ui.querySelectorAll(".pill-counts b")[0]?.getAnimations() || [];
  check(reduced ? "the count changes without a spring under reduced motion" : "the count springs to its new value", reduced ? springs.length === 0 : springs.length >= 1, String(springs.length));

  // Part of the text couldn't be checked: never say "Looks good" about it.
  modelFound = [];
  modelStatus = "partial";
  NitpickyEngine.onUpdate();
  check("the pill says when part of the text wasn't checked", $(".pill-text").textContent === "Couldn't check all", $(".pill-text").textContent);
  $(".pill").click();
  check("the summary explains why", $(".dash-card").textContent.includes("may not be error-free") && !$(".dash-card").textContent.includes("Nothing to review"));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  modelStatus = null;

  // The desktop's 12B reads the text again: the pill says so over its counts, and an empty summary too.
  modelFound = [goFix(4)];
  modelStatus = "careful";
  NitpickyEngine.onUpdate();
  check("while the desktop's 12B reads, the pill says so over its counts", $(".pill-text").textContent === "Checking more carefully…" && $(".pill-counts").hidden && !$(".pill").classList.contains("clear"), $(".pill-text").textContent);
  check("and the quick suggestion stays underlined meanwhile", marks().join("|") === "go", marks().join("|"));
  modelStatus = null;
  NitpickyEngine.onUpdate();
  check("its counts come back once it has answered", $(".pill-text").textContent === "1 suggestion" && !$(".pill-counts").hidden, $(".pill-text").textContent);
  modelFound = [];
  modelStatus = "careful";
  NitpickyEngine.onUpdate();
  $(".pill").click();
  check("an empty summary says the 12B is reading", $(".dash-card").textContent.includes("Checking more carefully") && !$(".dash-card").textContent.includes("Nothing to review"), $(".dash-card").textContent);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  modelStatus = null;

  // What the engine isn't sure of waits behind a button in the panel, is drawn like a suggestion once shown, and never goes in with Accept all.
  {
    const wasMaybe = NitpickyEngine.maybe, textBefore = plain.value, second = plain.value.slice(19, 21);
    modelFound = [goFix(4)];
    NitpickyEngine.maybe = () => [{ start: 19, end: 21, replacement: "zz", reason: "Nitpicky isn't sure about this one. Read it before you accept.", type: "maybe", rule: "easy-model" }];
    NitpickyEngine.onUpdate();
    check("an unsure fix isn't counted or underlined by itself", $(".pill-text").textContent === "1 suggestion" && marks().join("|") === "go", marks().join("|"));
    $(".pill").click();
    const ask = () => $('.dash-card [data-action="unsure"]');
    check("the panel offers it", ask()?.textContent.trim() === "Show 1 unsure fix", ask()?.textContent);
    ask().click();
    check("the click shows it at once, in the list and in the text", ui.querySelectorAll(".dash-card .suggestion").length === 2 && $(".dash-card").textContent.includes("Maybe") && $(".mirror").querySelectorAll(".clarity").length === 1 && ask().textContent.trim() === "Hide unsure fixes", $(".dash-card").textContent);
    check("the pill counts it with the amber ones", $(".pill-counts .fixes b").textContent === "1" && $(".pill-counts .suggestions b").textContent === "1", $(".pill-counts").textContent);
    check("Accept says how many it means", $('[data-action="accept-all"]').textContent === "Accept 1", $('[data-action="accept-all"]').textContent);
    $('[data-action="accept-all"]').click();
    check("Accept all leaves it alone", plain.value.includes("goes") && !plain.value.includes("zz"), plain.value);
    plain.value = textBefore;
    modelFound = [];
    NitpickyEngine.onUpdate();
    $(".pill").click();
    check("with only unsure ones shown there is nothing to accept at once", $(".dash-card").querySelectorAll(".suggestion").length === 1 && !$(".dash-card").querySelector('[data-action="accept-all"]') && second === plain.value.slice(19, 21), $(".dash-card").textContent);
    ask().click();
    check("hiding them brings the empty panel back", $(".dash-card").textContent.includes("Nothing to review right now") && ask().textContent.trim() === "Show 1 unsure fix" && marks().length === 0, $(".dash-card").textContent);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    NitpickyEngine.maybe = wasMaybe;
    NitpickyEngine.onUpdate();
    $(".pill").click();
    check("with none there is no button", !$(".dash-card").querySelector('[data-action="unsure"]'), $(".dash-card").textContent);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  }

  // Gmail keeps each line in its own block, and sentences must not run together across them.
  const richSaved = rich.innerHTML;
  let seenBreaks = null;
  NitpickyEngine.check = (text, breaks) => { seenBreaks = [text, breaks]; return []; };
  rich.innerHTML = "<div>She go home.</div><div>I could of gone.<br>Third line.</div><div><br></div><div>Fourth <b>bold</b> line.</div>";
  rich.focus();
  await wait(30);
  NitpickyEngine.onUpdate();
  const [richText, richBreaks] = seenBreaks;
  const richPieces = NitpickyLLM.sentencesOf(richText, richBreaks).map((p) => p.text);
  check("each block and line break starts a new sentence", richPieces.join("|") === "She go home.|I could of gone.|Third line.|Fourth bold line.", richPieces.join("|"));
  rich.innerHTML = richSaved;
  plain.focus();
  await wait(30);
  NitpickyEngine.check = () => modelFound;
  NitpickyEngine.check = testCheck;
  NitpickyEngine.status = testStatus;

  const setPlainText = async (text) => {
    plain.focus();
    plain.value = text;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
  };

  // The summary can list every suggestion, say why, and point to the text.
  plain.focus();
  plain.value = `${"Line one is fine.\n".repeat(30)}She go home and teh dog followed.\nI could of gone.`;
  plain.scrollTop = 0;
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  $(".pill").click();
  await wait(30);
  const rows = () => [...ui.querySelectorAll(".suggestion")];
  const expected = NitpickyEngine.check(plain.value);
  check("the list has a row for every suggestion", rows().length === expected.length && rows().length >= 3, `${rows().length} of ${expected.length}`);
  check("each row says what changes and why", rows().every((r, i) => r.textContent.includes(expected[i].replacement) && r.querySelector(".why").textContent.includes(expected[i].reason)));
  const panelStyle = getComputedStyle($(".dash-body"));
  const lightSite = !$(".root").classList.contains("dark");
  const thumb = () => getComputedStyle($(".dash-body"), "::-webkit-scrollbar-thumb").backgroundColor;
  const quiet = (light) => `color(srgb ${light ? "0.352941 0.329412 0.282353" : "0.701961 0.666667 0.596078"} / 0.28)`; // the muted text colour, faint until it is used
  check("the scrollbar follows the theme", thumb() === quiet(lightSite) && getComputedStyle($(".dash-body"), "::-webkit-scrollbar").width === "10px", thumb());
  $(".root").classList.toggle("dark");
  check("the scrollbar changes with the theme", thumb() === quiet(!lightSite), thumb());
  $(".root").classList.toggle("dark");
  $(".dash-card").getAnimations().forEach((a) => a.finish());
  check("the panel is solid once it has opened", getComputedStyle($(".dash-card")).opacity === "1", getComputedStyle($(".dash-card")).opacity);
  const scrollsWhenLong = $(".dash-card").scrollHeight >= $(".dash-card").clientHeight;
  check("the panel still doesn't cover the pill", scrollsWhenLong && ($(".dash-card").getBoundingClientRect().bottom <= $(".pill").getBoundingClientRect().top || $(".dash-card").getBoundingClientRect().top >= $(".pill").getBoundingClientRect().bottom));
  const hover = (row, type) => row.dispatchEvent(new PointerEvent(type, { bubbles: true, composed: true }));
  const last = rows().length - 1;
  const markBefore = $(`.mirror [data-at="${expected[last].start}"]`);
  hover(rows()[last], "pointerover");
  const focused = () => $(".mirror .focused");
  check("hovering a row highlights its text", focused()?.textContent === plain.value.slice(expected[last].start, expected[last].end), focused()?.textContent);
  check("the highlighted text scrolls into view", plain.scrollTop > 0 && focused().offsetTop >= plain.scrollTop && focused().offsetTop <= plain.scrollTop + plain.clientHeight, `${plain.scrollTop}`);
  check("the mirror scrolls with the field", $(".mirror").scrollTop === plain.scrollTop);
  await wait(50); // lets the scroll event from the jump above run
  check("highlighting and scrolling don't rebuild the underlines", markBefore.isConnected && focused() === markBefore);
  if (shot === "list") { await wait(300); return; }
  hover(rows()[last], "pointerout");
  check("the highlight clears when the pointer leaves", !focused());
  rows()[0].focus();
  check("keyboard focus highlights the text too", focused()?.textContent === plain.value.slice(expected[0].start, expected[0].end));
  rows()[1].click();
  await wait(30);
  check("clicking a row opens that suggestion", !$(".fix-card").hidden && $(".dash-card").hidden && $(".fix-card").textContent.includes(expected[1].replacement) && $(".fix-card").textContent.includes(`2 of ${expected.length}`));
  check("closing the panel clears the highlight", !focused());
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  plain.value = 'Teh <img src=x onerror="window.__hacked=1"> is here.';
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  NitpickyEngine.check = (text) => [{ start: 0, end: 3, replacement: "<img src=x onerror=\"window.__hacked=1\">", reason: "<img src=x onerror=\"window.__hacked=1\">", type: "grammar" }];
  NitpickyEngine.onUpdate();
  $(".pill").click();
  await wait(30);
  check("HTML in a suggestion isn't rendered in the list", !$(".suggestion img") && !window.__hacked && rows().length === 1);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  NitpickyEngine.check = testCheck;

  rich.focus();
  await wait(30);
  rich.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  $(".pill").click();
  await wait(30);
  const richRows = rows();
  check("the list works in a rich text editor", richRows.length > 0, String(richRows.length));
  if (richRows.length) {
    hover(richRows[0], "pointerover");
    check("hovering highlights text in a rich editor", CSS.highlights.has("nitpicky-focus"));
    hover(richRows[0], "pointerout");
    check("the rich editor highlight clears", !CSS.highlights.has("nitpicky-focus"));
  }
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  plain.focus();
  plain.value = "She go home and he go too.";
  plain.scrollTop = 0;
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);

  // Selecting text makes the pill about the selection, and the panel opens scoped to it.
  plain.focus();
  plain.value = "She go home and teh dog followed. I could of gone today.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  const pillText = () => $(".pill-text").textContent;
  const countAll = NitpickyEngine.check(plain.value).length;
  check("the pill counts suggestions when nothing is selected", pillText() === `${countAll} suggestions`, pillText());
  const selectPlain = async (from, to) => {
    plain.focus();
    plain.setSelectionRange(from, to);
    document.dispatchEvent(new Event("selectionchange"));
    await wait(20);
  };
  await selectPlain(0, 11);
  check("the pill shows the selection's words, characters and suggestions", pillText() === "3 words · 11 characters selected · 1 suggestion", pillText());
  check("the pill looks different while selecting", $(".pill").classList.contains("selecting"));
  // A box at the window's edge: the pill grows when text is selected, and must not wrap or stick out.
  const oldStyle = plain.getAttribute("style") ?? "";
  plain.setSelectionRange(0, 0);
  plain.style.position = "relative";
  plain.style.left = `${innerWidth - 8 - plain.getBoundingClientRect().right}px`;
  dispatchEvent(new Event("resize"));
  document.dispatchEvent(new Event("selectionchange"));
  await wait(60);
  await selectPlain(0, 11);
  const edge = $(".pill").getBoundingClientRect();
  check("the longer text stays on one line, inside the box", edge.height <= 34 && edge.right <= plain.getBoundingClientRect().right, `${edge.height} px tall, ends at ${edge.right} of ${plain.getBoundingClientRect().right}`);
  // A word at the window's right edge: its card stops at the page's scrollbar, not under it.
  await selectPlain(0, 0);
  document.documentElement.style.overflowY = "scroll";
  plain.style.left = "0px";
  plain.style.left = `${innerWidth - 150 - plain.getBoundingClientRect().left}px`;
  dispatchEvent(new Event("resize"));
  await wait(60);
  clickAt(plain, plain.value.indexOf("definately") + 2);
  $(".fix-card").getAnimations().forEach((a) => a.finish());
  const cardEnd = $(".fix-card").getBoundingClientRect().right, pageEnd = document.documentElement.clientWidth;
  check("a card at the right edge stops before the scrollbar", !$(".fix-card").hidden && pageEnd < innerWidth && cardEnd <= pageEnd - 7, `card ends at ${cardEnd}, page at ${pageEnd}, window ${innerWidth}`);
  document.documentElement.style.overflowY = "";
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  plain.setAttribute("style", oldStyle);
  dispatchEvent(new Event("resize"));
  await wait(60);
  await selectPlain(16, 19);
  check("one word reads properly", pillText() === "1 word · 3 characters selected · 1 suggestion", pillText());
  await selectPlain(24, 33);
  check("a selection with nothing to fix just counts", pillText() === "1 word · 9 characters selected", pillText());
  await selectPlain(0, 0);
  check("the pill goes back when the selection ends", pillText() === `${countAll} suggestions` && !$(".pill").classList.contains("selecting"), pillText());

  const couldAt = plain.value.indexOf("I could");
  await selectPlain(couldAt, plain.value.length);
  $(".pill").dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  $(".pill").click();
  await wait(30);
  check("the panel opens on the selection's suggestions", ui.querySelectorAll(".suggestion").length === 1 && $(".suggestion").textContent.includes("could have"), $(".dash-body").textContent);
  check("it says how many are selected", $(".dash-body").textContent.includes(`1 of ${countAll} in your selection`), $(".dash-body").textContent);
  check("Accept names how many it'll change", $('[data-action="accept-all"]').textContent === "Accept 1");
  if (shot === "selection") { await wait(300); return; }
  tab("stats");
  const statsText = () => $(".dash-body").textContent.replace(/\s+/g, " ");
  check("stats show the selection and the whole text", statsText().includes("Your selection") && statsText().includes("Whole text"), statsText());
  check("stats include speaking time and characters without spaces", statsText().includes("Min to speak") && statsText().includes("No spaces"));
  if (shot === "selectionstats") { await wait(300); return; }
  tab("suggestions");
  $('[data-action="show-all"]').click();
  await wait(20);
  check("Show all brings back the rest", ui.querySelectorAll(".suggestion").length === countAll && $('[data-action="accept-all"]').textContent === "Accept all");
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await selectPlain(couldAt, plain.value.length);
  $(".pill").click();
  await wait(30);
  $('.dash-card [data-action="review"]').click();
  await wait(30);
  check("Review starts at the selection", $(".fix-card").textContent.includes("could have"), $(".fix-card").textContent);
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await selectPlain(couldAt, plain.value.length);
  $(".pill").click();
  await wait(30);
  $('[data-action="accept-all"]').click();
  await wait(30);
  check("Accept changes only what's selected", plain.value === "She go home and teh dog followed. I could have gone today.", plain.value);
  await selectPlain(0, 0);
  $(".pill").click();
  await wait(30);
  $('[data-action="accept-all"]').click();
  await wait(30);
  check("Accept all fixes the whole text, in the right places", plain.value === "She goes home and the dog followed. I could have gone today.", plain.value);
  check("Accept all closes the panel, with nothing left to review", $(".dash-card").hidden && pillText() === "Looks good" && document.activeElement === plain, pillText());
  const richForAll = rich.innerHTML;
  rich.focus();
  await wait(30);
  rich.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  $(".pill").click();
  await wait(30);
  $('[data-action="accept-all"]').click();
  await wait(30);
  check("Accept all works in a rich text editor", NitpickyEngine.check(rich.textContent).length === 0 && rich.textContent.includes("separate"), rich.textContent);
  const line = document.createRange();
  rich.innerHTML = "<div>One two three.</div><div>Four five.</div>";
  await wait(20);
  rich.focus();
  line.selectNodeContents(rich);
  getSelection().removeAllRanges();
  getSelection().addRange(line);
  document.dispatchEvent(new Event("selectionchange"));
  await wait(20);
  check("words across rich editor lines don't run together", pillText().startsWith("5 words"), pillText());
  getSelection().removeAllRanges();
  rich.innerHTML = richForAll;
  plain.focus();
  plain.value = "She go home and he go too.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);

  // Word count, in the summary.
  const blank = document.createElement("textarea");
  blank.rows = 4;
  blank.cols = 60;
  document.body.prepend(blank);
  const typeBlank = (text, inputType) => {
    blank.setRangeText(text, blank.value.length, blank.value.length, "end");
    blank.dispatchEvent(new InputEvent("input", { bubbles: true, inputType }));
  };
  blank.focus();
  await wait(30);
  typeBlank("One two three four five six seven eight nine ten, then twelve pasted words and one more to make twenty one.", "insertText");
  await wait(650);
  $(".pill").click();
  await wait(30);
  const panel = () => $(".dash-card").textContent.replace(/\s+/g, " ");
  tab("stats");
  check("the stats count the words", /21 ?Words/.test(panel()), panel().slice(0, 300));
  check("the stats give reading time", /<1 ?Min to read/.test(panel()), panel().slice(0, 300));
  if (shot === "stats") { await wait(300); return; }
  check("the summary has three tabs", [...ui.querySelectorAll(".dash-card .tab")].map((t) => t.dataset.tab).join() === "suggestions,stats,history");
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  blank.remove();

  // Find sources: off unless turned on, and only ever on a click.
  let copied = null;
  const realClipboard = navigator.clipboard;
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { copied = t; } } });
  plain.focus();
  plain.value = "Sleep helps people remember what they learned.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  const realFetch = window.fetch;
  const requests = [];
  window.fetch = async (url) => {
    requests.push(String(url));
    return new Response(JSON.stringify({ message: { items: [
      { title: ["Sleep and <i>memory</i>"], DOI: "10.1000/abc.1", issued: { "date-parts": [[2020, 4]] }, "container-title": ["<img src=x onerror=\"window.__hacked=1\">"],
        author: [{ family: "One" }, { family: "Two" }, { family: "Three" }, { family: "Four" }] },
      { title: ["<img src=x onerror=\"window.__hacked=1\">No DOI here"], DOI: "javascript:alert(1)" },
    ] } }));
  };
  const sources = window.fetch;
  plain.setSelectionRange(0, plain.value.length);
  document.dispatchEvent(new Event("selectionchange"));
  await wait(30);
  if (!params.has("citations")) {
    check("Find sources is off by default", !$(".rewrite-button").hidden && getComputedStyle($(".sources-button")).display === "none");
    check("no text was sent anywhere", requests.length === 0);
  } else {
    const before = requests.length;
    await wait(50);
    check("selecting text sends nothing", before === 0 && requests.length === 0);
    check("Find sources appears next to Rewrite", getComputedStyle($(".sources-button")).display !== "none");
    $(".sources-button").click();
    await wait(50);
    check("a click sends the selected text to Crossref only", requests.length === 1 && requests[0].startsWith("https://api.crossref.org/works?") && requests[0].includes("Sleep%20helps"), requests[0]);
    check("sources are listed", ui.querySelectorAll(".source").length === 2 && $(".source-title").textContent === "Sleep and memory", $(".sources-card").textContent);
    check("the note warns to read a source first", $(".sources-card").textContent.includes("Read a source before citing it"));
    check("HTML from a source isn't rendered", !$(".sources-card img") && !window.__hacked);
    const links = [...ui.querySelectorAll(".source a")];
    check("only a real DOI gets a link", links.length === 1 && links[0].href === "https://doi.org/10.1000/abc.1" && links[0].rel.includes("noopener"), links.map((a) => a.href).join());
    $('[data-action="copy-source"]').click();
    await wait(30);
    check("a citation can be copied", copied?.startsWith("One, Two, Three et al. (2020). Sleep and memory.") && copied.endsWith("https://doi.org/10.1000/abc.1"), copied);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    check("Escape closes the sources", $(".sources-card").hidden && document.activeElement === plain);
    window.fetch = async () => { throw new Error("offline"); };
    plain.setSelectionRange(0, plain.value.length);
    document.dispatchEvent(new Event("selectionchange"));
    await wait(30);
    $(".sources-button").click();
    await wait(50);
    await wait(200); // the wait after focus leaves a field, before the interface closes
    check("a failed lookup says so, and stays open", !$(".sources-card").hidden && $(".sources-card").textContent.includes("Couldn't reach Crossref"));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));

    // Add citation: in-text where the selection ends, the full reference at the end of the text.
    window.fetch = sources;
    const findFor = async (select) => {
      select();
      document.dispatchEvent(new Event("selectionchange"));
      await wait(30);
      $(".sources-button").click();
      await wait(50);
    };
    const selectAllPlain = () => plain.setSelectionRange(0, plain.value.length);
    plain.focus();
    await findFor(selectAllPlain);
    if (shot === "sources") { await wait(300); return; }
    $('[data-action="add-source"]').click();
    await wait(30);
    check("Add citation puts it inside the sentence", plain.value.startsWith("Sleep helps people remember what they learned (One et al., 2020)."), plain.value);
    check("Add citation adds the full reference at the end", plain.value.endsWith("\n\nReferences\nOne, Two, Three et al. (2020). Sleep and memory. https://doi.org/10.1000/abc.1"), plain.value);
    check("the sources close after adding one", $(".sources-card").hidden && document.activeElement === plain);
    plain.setSelectionRange(0, 20);
    await findFor(() => plain.setSelectionRange(0, 20));
    $('[data-action="add-source"]').click();
    await wait(30);
    check("the same source isn't listed twice", plain.value.split("https://doi.org/10.1000/abc.1").length === 2, plain.value);
    check("only one References heading", plain.value.match(/^References$/gm).length === 1);
    const richBefore = rich.innerHTML;
    rich.focus();
    await wait(30);
    await findFor(() => {
      const selection = getSelection(), range = document.createRange();
      range.selectNodeContents(rich);
      selection.removeAllRanges();
      selection.addRange(range);
    });
    $('[data-action="add-source"]').click();
    await wait(30);
    check("Add citation works in a rich text editor", rich.innerText.includes("(One et al., 2020)") && rich.innerText.includes("References") && rich.innerText.includes("https://doi.org/10.1000/abc.1"), rich.innerText);
    rich.innerHTML = richBefore;
    plain.focus();
  }
  // Editing has to take effect straight away, however the editor reports it.
  await setPlainText("She go home today.");
  clickAt(plain, 5);
  await wait(30);
  check("clicking an underlined word shows its card", !$(".fix-card").hidden);
  check("and leaves the cursor in the text, ready to type", document.activeElement === plain && plain.selectionStart === 5);
  plain.setRangeText("", 4, 6, "end");
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  check("deleting the word closes its card at once", $(".fix-card").hidden);
  check("and removes its underline at once", marks().length === 0, marks().join("|"));
  await wait(650);
  check("and nothing comes back afterwards", marks().length === 0 && $(".fix-card").hidden, marks().join("|"));

  await setPlainText("Well, she go home and he go too.");
  check("two underlines to start with", marks().length === 2, marks().join("|"));
  plain.setRangeText("So ", 0, 0, "end");
  plain.setSelectionRange(plain.value.length, plain.value.length); // a cursor nowhere near the edit, as a rich editor might report
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  check("an edit earlier on moves the underlines with their words", marks().length === 2 && $(".mirror [data-at]").dataset.at === "9", `${marks().join("|")} ${$(".mirror [data-at]")?.dataset.at}`);
  await wait(650);

  // A text box changed by the page's own code, with no input event at all.
  await setPlainText("She go home today.");
  clickAt(plain, 5);
  await wait(30);
  plain.value = "She went home today.";
  document.dispatchEvent(new Event("selectionchange"));
  check("a change with no input event still closes the card", $(".fix-card").hidden);
  check("and clears the underline", marks().length === 0, marks().join("|"));
  await wait(650);

  // A rich editor changing its own text, with no input event.
  const richBeforeSync = rich.innerHTML;
  rich.focus();
  rich.textContent = "She go home today.";
  rich.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  const hasRichMark = () => highlight("fix")?.size > 0;
  check("a rich editor shows the underline", hasRichMark());
  rich.firstChild.data = "She went home today.";
  await wait(10);
  check("a rich editor's own change is noticed without an input event", !hasRichMark());
  rich.innerHTML = richBeforeSync;
  await wait(650);

  // An editor that rebuilds its box while typing.
  const swappable = document.createElement("div");
  swappable.innerHTML = '<div contenteditable="true" class="old-box">She go home.</div>';
  document.body.prepend(swappable);
  swappable.firstChild.focus();
  await wait(30);
  swappable.firstChild.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  const rebuilt = document.createElement("div");
  rebuilt.contentEditable = "true";
  rebuilt.textContent = "All fine here.";
  swappable.replaceChildren(rebuilt);
  rebuilt.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(30);
  check("a rebuilt text box is picked up, without the old underlines", !hasRichMark() && $(".pill-text").textContent === "Looks good", $(".pill-text").textContent);
  rebuilt.focus();
  swappable.remove();
  document.dispatchEvent(new Event("selectionchange"));
  await wait(30);
  check("a removed text box takes the interface with it", $(".pill").hidden);
  check("with no text box, the popup gets no counts and can't review", handle({ type: "nitpicky-counts" }) === null && handle({ type: "nitpicky-review" })?.opened === false);
  plain.focus();
  await setPlainText("She go home and he go too.");

  // Every popup animates in and out, keeping its size as it closes.
  const openWith = (name) => $(name).getAnimations().map((a) => a.animationName);
  plain.focus();
  await setPlainText("She go home today.");
  clickAt(plain, 5);
  moving("the suggestion card animates in", openWith(".fix-card").includes("card-in"), !openWith(".fix-card").length, openWith(".fix-card").join());
  const grow = $(".fix-card").getAnimations().find((a) => a.animationName === "card-in");
  moving("it grows out of its underline", !!grow && /scale\(0?\.[0-8]/.test(grow.effect.getKeyframes()[0].transform) && /left$/.test($(".fix-card").style.getPropertyValue("--origin")), !grow, grow?.effect.getKeyframes()[0].transform);
  const cardWidth = $(".fix-card").offsetWidth;
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  const closingCopy = ui.querySelector(".fix-card.closing");
  moving("it animates out, the same size as it was", !!closingCopy && closingCopy.getAnimations().length === 1 && closingCopy.offsetWidth === cardWidth, !closingCopy && $(".fix-card").hidden, `${closingCopy?.offsetWidth} vs ${cardWidth}`);
  await wait(200);
  check("the closing copy cleans up after itself", !ui.querySelector(".closing"));
  $(".pill").click();
  moving("the summary animates in", openWith(".dash-card").includes("card-in"), !openWith(".dash-card").length && !$(".dash-card").hidden, openWith(".dash-card").join());
  tab("stats");
  moving("switching tabs animates the contents", $(".dash-body").getAnimations().length > 0, !$(".dash-body").getAnimations().length);
  const dashCopyWidth = $(".dash-card").offsetWidth, dashCopyHeight = $(".dash-card").offsetHeight;
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  const dashCopy = ui.querySelector(".dash-card.closing");
  moving("the summary keeps its size as it closes", !!dashCopy && dashCopy.offsetWidth === dashCopyWidth && dashCopy.offsetHeight === dashCopyHeight, !dashCopy && $(".dash-card").hidden, `${dashCopy?.offsetWidth}x${dashCopy?.offsetHeight}`);
  await wait(200);
  await setPlainText("She go home today.");
  plain.setSelectionRange(0, plain.value.length);
  document.dispatchEvent(new Event("selectionchange"));
  await wait(30);
  moving("the selection buttons pop in", $(".rewrite-button").getAnimations().some((a) => a.animationName === "pop-in"), !$(".rewrite-button").hidden && !$(".rewrite-button").getAnimations().length);
  $(".rewrite-button").click();
  await wait(20);
  moving("the rewrite card animates in", openWith(".rewrite-card").includes("card-in"), !$(".rewrite-card").hidden && !openWith(".rewrite-card").length, openWith(".rewrite-card").join());
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await wait(200);
  plain.setSelectionRange(0, 0);
  document.dispatchEvent(new Event("selectionchange"));
  await setPlainText("Short.");
  const pillTopBefore = $(".pill").getBoundingClientRect().top;
  await setPlainText(`\n\n\n\n${"word ".repeat(40).trim()}`);
  check("the pill glides when it has to move", $(".pill").getBoundingClientRect().top !== pillTopBefore || $(".pill").getAnimations().some((a) => a.id === "glide"));
  $(".pill").getAnimations().forEach((a) => a.finish());
  await setPlainText("She go home and he go too.");

  // Read aloud: off unless turned on, on request only, and always possible to stop.
  const spoken = [], realSpeak = NitpickyTools.speak, realStop = NitpickyTools.stopSpeaking;
  let stops = 0;
  NitpickyTools.speak = async (text) => { spoken.push(text); };
  NitpickyTools.stopSpeaking = async () => { stops++; };
  await setPlainText("She went home today. It was late.");
  plain.setSelectionRange(0, 20);
  document.dispatchEvent(new Event("selectionchange"));
  await wait(30);
  if (!params.has("read")) {
    check("Read aloud is off by default", getComputedStyle($(".read-button")).display === "none");
    check("and the voice engine isn't loaded", warms.length === 0);
  } else {
    check("the Read aloud button appears on a selection", getComputedStyle($(".read-button")).display !== "none");
    rich.focus();
    plain.focus();
    check("the voice engine is asked to load once, when the first box is used", warms.length === 1, String(warms.length));
    await wait(30);
    check("selecting text doesn't start reading", spoken.length === 0);
    const readRects = [$(".rewrite-button"), $(".read-button")].map((b) => b.getBoundingClientRect());
    check("the buttons sit in a row", readRects[1].left >= readRects[0].right, `${readRects[0].right} ${readRects[1].left}`);
    $(".read-button").click();
    // At the click itself, before any reply: the button, the pill and the screen reader already say it is loading.
    check("at the click the button shows the loading icon and offers to stop", !!$(".read-button .voice-loading") && $(".read-button").textContent.trim() === "Loading voice" && $(".read-button").getAttribute("aria-label") === "Stop reading", $(".read-button").outerHTML);
    check("and so does the pill, with no reply yet", !!$(".pill .pill-voice .voice-loading") && getComputedStyle($(".pill .pill-voice")).display !== "none" && getComputedStyle($(".pill .logo")).display === "none");
    check("and a screen reader hears it", $(".status").textContent === "Loading voice", $(".status").textContent);
    moving("the loading arcs pulse", $(".read-button .arc").getAnimations().length > 0, getComputedStyle($(".read-button .arc")).animationName === "none", getComputedStyle($(".read-button .arc")).animationName);
    await wait(20);
    check("it reads what's selected", spoken[0] === "She went home today.", spoken.join("|"));
    check("the pill says it's loading, and how to stop", $(".pill-text").textContent === "Loading voice… click to stop", $(".pill-text").textContent);
    $(".pill").click();
    await wait(20);
    check("clicking the pill stops it", stops === 1 && $(".pill-text").textContent !== "Loading voice… click to stop" && $(".dash-card").hidden);
    check("and the button is the speaker again", !$(".read-button .voice-icon") && $(".read-button").getAttribute("aria-label") === "Read aloud" && getComputedStyle($(".pill .pill-voice")).display === "none");
    // The engine's replies: speaking shows the bars, announced once; a second click on the button stops; a failure shows and then lets go.
    $(".read-button").click();
    const say = (state) => globalThis.__nitpickyHandle({ type: "nitpicky-voice-state", state });
    say("speaking");
    check("speaking shows the bars on the button and the pill", !!$(".read-button .voice-speaking") && !!$(".pill .pill-voice .voice-speaking") && $(".status").textContent === "Reading", $(".status").textContent);
    check("with five bars and a stop square", ui.querySelectorAll(".read-button .bar").length === 5 && !!$(".read-button .stop"));
    moving("the bars rise and fall", $(".read-button .bar").getAnimations().length > 0, getComputedStyle($(".read-button .bar")).animationName === "none", getComputedStyle($(".read-button .bar")).animationName);
    $(".status").textContent = "";
    say("speaking");
    check("a repeated state isn't announced again", $(".status").textContent === "");
    stops = 0;
    $(".read-button").click();
    check("a click on the button while it reads stops it, at once", stops === 1 && !$(".read-button .voice-icon") && $(".read-button").getAttribute("aria-label") === "Read aloud");
    $(".read-button").click();
    say("failed");
    check("a failure after the optimistic state shows the error and the idle speaker", $(".pill-text").textContent === "Voice failed" && !$(".read-button .voice-icon") && $(".status").textContent === "Voice failed", $(".pill-text").textContent + "|" + $(".status").textContent);
    say("idle");
    plain.setSelectionRange(0, 0);
    document.dispatchEvent(new Event("selectionchange"));
    await wait(30);
    $(".pill").click();
    tab("stats");
    $('[data-action="read-text"]').click();
    await wait(20);
    check("the Stats tab can read the whole text", spoken.at(-1) === "She went home today. It was late.", spoken.join("|"));
    $(".pill").click();
    await wait(20);
  }
  NitpickyTools.speak = realSpeak;
  NitpickyTools.stopSpeaking = realStop;
  plain.setSelectionRange(0, 0);
  document.dispatchEvent(new Event("selectionchange"));
  await setPlainText("She go home and he go too.");

  // Popups stack in order of importance, however they were opened.
  const zIndex = (selector) => Number(getComputedStyle($(selector)).zIndex);
  const stacking = [".mirror", ".dash-card", ".fix-card", ".rewrite-card", ".pill", ".word-card"].map(zIndex);
  check("popups stack in order of importance", stacking.every((z, i) => !Number.isNaN(z) && (i === 0 || z > stacking[i - 1])), stacking.join());
  check("Rewrite and Find sources share a level", zIndex(".rewrite-card") === zIndex(".sources-card"));
  check("the selection buttons stay reachable above the pill", zIndex(".rewrite-button") > zIndex(".pill") && zIndex(".sources-button") === zIndex(".rewrite-button"));
  // A real overlap, whichever order they appear in: the definition wins.
  for (const [card, other] of [[".word-card", ".fix-card"], [".word-card", ".dash-card"], [".fix-card", ".dash-card"]]) {
    for (const el of [card, other]) { $(el).hidden = false; Object.assign($(el).style, { left: "100px", top: "100px", width: "300px", height: "200px", maxHeight: "200px" }); }
    const hit = ui.elementFromPoint(250, 200);
    check(`${card} sits above ${other}`, !!hit?.closest(card), hit?.className);
    for (const el of [card, other]) { $(el).hidden = true; Object.assign($(el).style, { left: "", top: "", width: "", height: "", maxHeight: "" }); }
  }

  // Word lookup: off unless turned on, and only ever one word leaves the page.
  const dictionary = { en: [{ partOfSpeech: "Adjective", definitions: [{ definition: 'Feeling <img src=x onerror="window.__hacked=4"> pleasure.', parsedExamples: [{ example: "A happy child." }] }] }] };
  const source = `==English==\n===Pronunciation===\n* {{IPA|en|/ˈhæpi/}}\n* {{audio|en|en-us-happy.ogg}}\n===Adjective===\n# Feeling.\n#: {{syn|en|glad|<b>bad</b>}}\n#: {{ant|en|sad}}\n`;
  const wordRequests = [];
  const savedFetch = window.fetch;
  // The word list (synonyms and opposites) is the extension's own file, so it isn't one of the requests that leave the page.
  const wordTable = { words: { happy: { adjective: [[1, ["glad"], ["sad"]], [2, ["merry"], [], 1]] } }, verb: {}, plural: {}, graded: [], common: "glad merry sad" };
  const wordLabels = ["", "feeling pleasure", "full of fun"];
  let slowReply = null;  // set to the waiting reply of "merry", to answer after the card has moved on
  window.fetch = async (url) => {
    const address = String(url);
    if (address === "/word-list.json") return new Response(JSON.stringify(wordTable));
    if (address === "/word-labels.json") return new Response(JSON.stringify(wordLabels));
    wordRequests.push(address);
    if (address.includes("action=parse")) return new Response(JSON.stringify({ parse: { wikitext: source } }));
    if (/\/(happily|zzzq|zzz)$/.test(address)) return new Response("{}", { status: 404 });
    if (/(\/|page=)sad(&|$)/.test(address) || address.endsWith("/broken")) throw new Error("offline");
    if (address.endsWith("/glad")) return new Response(JSON.stringify({ en: [{ partOfSpeech: "Adjective", definitions: [{ definition: "Pleased about something." }] }] }));
    if (address.endsWith("/merry")) return new Promise((resolve) => { slowReply = () => resolve(new Response(JSON.stringify({ en: [{ partOfSpeech: "Adjective", definitions: [{ definition: "Full of fun." }] }] }))); });
    return new Response(JSON.stringify(dictionary));
  };
  const doubleClick = async (el, from, to) => {
    el.focus();
    await wait(20);
    el.setSelectionRange(from, to);
    el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, composed: true, detail: 2 }));
    await wait(320); // it waits a moment, in case this is the start of a longer selection
  };
  plain.focus();
  plain.value = "Happy days are here.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  // The recording is fetched as the card opens, so the click only plays it (an Audio stand-in sees both).
  const audioMade = [], audioPlayed = [], realAudio = window.Audio;
  let recording;
  window.Audio = function (src) {
    recording = this;
    audioMade.push(src);
    this.play = async () => { audioPlayed.push(src); };
  };
  await doubleClick(plain, 0, 5);
  if (!params.has("words")) {
    check("word lookup is off by default", $(".word-card").hidden && wordRequests.length === 0);
    window.Audio = realAudio;
  } else {
    check("double-clicking a word shows its card", !$(".word-card").hidden);
    const firstLookup = [...wordRequests];
    const opening = $(".word-card").getAnimations().map((a) => a.animationName || a.id);
    moving("the card animates in, and resizes when its contents arrive", opening.includes("card-in") || opening.includes("morph"), opening.length === 0, opening.join());
    if (shot === "word") { await wait(300); return; }

    // Selecting more than one word isn't asking for a definition.
    const longText = "word ".repeat(150).trim();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    plain.value = longText;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
    const requestsBefore = wordRequests.length;
    plain.focus();
    plain.setSelectionRange(0, 4);
    plain.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, composed: true, detail: 2 }));
    await wait(60);
    plain.setSelectionRange(0, plain.value.length); // dragging on after the double-click, or a third click
    document.dispatchEvent(new Event("selectionchange"));
    await wait(320);
    check("extending a double-click into a long selection shows no definition", $(".word-card").hidden, $(".word-card").textContent);
    check("and looks nothing up", wordRequests.length === requestsBefore);
    await doubleClick(plain, 0, 4);
    check("the definition still opens for one word", !$(".word-card").hidden);
    plain.setSelectionRange(0, plain.value.length);
    document.dispatchEvent(new Event("selectionchange"));
    check("selecting more closes an open definition", $(".word-card").hidden);
    await doubleClick(plain, 0, 4);
    document.body.dispatchEvent(new MouseEvent("click", { bubbles: true, composed: true, detail: 3 }));
    check("a third click closes it too", $(".word-card").hidden);
    await doubleClick(plain, 0, 4);
    $(".word-card").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, composed: true }));
    plain.setSelectionRange(0, 0);
    document.dispatchEvent(new Event("selectionchange"));
    check("selecting text inside the card doesn't close it", !$(".word-card").hidden);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    const lookupRequests = wordRequests.length;
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    plain.value = "She go home today.";
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
    clickAt(plain, 5);
    await wait(30);
    check("a click on an underlined word opens its suggestion", !$(".fix-card").hidden);
    await doubleClick(plain, 4, 6);
    check("double-clicking it shows only the definition", $(".fix-card").hidden && !$(".word-card").hidden);
    check("and the cursor stays in the text", document.activeElement === plain && plain.selectionStart === 4 && plain.selectionEnd === 6, `${plain.selectionStart}-${plain.selectionEnd}`);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    wordRequests.length = lookupRequests;
    plain.value = "Happy days are here.";
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
    await doubleClick(plain, 0, 5);
    check("only that one word is sent, and only to Wiktionary", firstLookup.length === 2 && firstLookup[0] === "https://en.wiktionary.org/api/rest_v1/page/definition/happy" && firstLookup[1].startsWith("https://en.wiktionary.org/w/api.php?") && firstLookup[1].includes("page=happy"), firstLookup.join());
    const wordText = () => $(".word-card").textContent.replace(/\s+/g, " ");
    check("the card has the definition, pronunciation, synonyms and opposites", ["pleasure", "/ˈhæpi/", "Synonyms", "glad", "Opposites", "sad", "A happy child"].every((t) => wordText().includes(t)), wordText());
    const senses = () => [...$(".word-card").querySelectorAll(".word-sense")].map((p) => p.textContent).join(" / ");
    check("and the synonyms of each meaning are under its name, a broader word marked", senses() === "feeling pleasure / full of fun (a more general word) / feeling pleasure", senses());
    check("the card credits its source", wordText().includes("Wiktionary") && $(".word-credit a").href === "https://en.wiktionary.org/wiki/happy" && wordText().includes("CC BY-SA 4.0"));
    check("the card doesn't take the cursor", document.activeElement === plain && plain.selectionEnd === 5);
    check("HTML from the dictionary isn't rendered", !$(".word-card img") && !window.__hacked);
    const happy = "https://commons.wikimedia.org/wiki/Special:FilePath/en-us-happy.ogg";
    check("the recording is fetched as the card opens, not on the click", audioMade.join() === happy && audioPlayed.length === 0, audioMade.join());
    $('[data-action="say"]').click();
    check("the play button shows the loading icon at the click, before the recording has started", !!$(".word-play .voice-loading"), $(".word-play").innerHTML);
    await wait(0);
    check("the play button uses the recording", audioPlayed.join() === happy && audioMade.length === 1, audioPlayed.join());
    await wait(30);
    check("the bars stay up while the recording plays", !!$(".word-play .voice-speaking"));
    recording.onended?.();
    check("and is the speaker again when playback ends", !$(".word-play .voice-icon") && !!$(".word-play .icon"));
    window.Audio = realAudio;
    const chip = (word) => $(`button.word-chip[data-word="${word}"]`);
    const replaceLabels = () => [...ui.querySelectorAll(".word-replace")].map((b) => b.textContent.trim()).join();
    chip("glad").click();
    await wait(60);
    check("clicking a synonym shows what it means", wordText().includes("Pleased about something") && $(".word-title strong").textContent === "glad", wordText());
    check("and changes nothing yet", plain.value === "Happy days are here.", plain.value);
    check("Replace shows exactly what goes in, capitals included", replaceLabels() === 'Replace with "Glad"', replaceLabels());
    $(".word-back").click();
    check("Back returns to the word", $(".word-title strong").textContent === "happy" && !!chip("glad"), wordText());
    chip("merry").click();
    await wait(20);
    check("while a synonym is being looked up, Back and Replace are already there", wordText().includes('Looking up "merry"') && !!$(".word-back") && replaceLabels() === 'Replace with "Merry"', wordText());
    $(".word-back").click();
    slowReply?.();
    await wait(40);
    check("a meaning that arrives after Back is not shown", $(".word-title strong").textContent === "happy" && !wordText().includes("Full of fun"), wordText());
    chip("sad").click();
    await wait(60);
    check("a synonym that can't be looked up says so and can still replace", wordText().includes("Couldn't reach the dictionary") && replaceLabels() === 'Replace with "Sad"', wordText());
    $(".word-back").click();
    chip("glad").click();
    await wait(60);
    plain.value = "Hippo days are here.";  // changed under the open card, with no input event to close it
    $(".word-replace").click();
    await wait(30);
    check("Replace does nothing once the word has changed", plain.value === "Hippo days are here.", plain.value);
    plain.value = "Happy days are here.";
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
    await doubleClick(plain, 0, 5);
    chip("glad").click();
    await wait(60);
    $(".word-replace").click();
    await wait(30);
    check("Replace puts the synonym in", plain.value === "Glad days are here.", plain.value);
    check("and the card closes", $(".word-card").hidden);
    await doubleClick(plain, 0, 4);
    check("a repeat lookup is remembered, or asks only for its own word", wordRequests.every((u) => /(\/|page=)(happy|glad|merry|sad|word)(&|$)/.test(u)), wordRequests.join());
    plain.setRangeText("x", plain.value.length, plain.value.length, "end");
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    check("typing closes the card", $(".word-card").hidden);
    await doubleClick(plain, 0, 4);
    document.body.dispatchEvent(new MouseEvent("click", { bubbles: true, composed: true, detail: 1 }));
    check("clicking elsewhere closes it", $(".word-card").hidden);
    await doubleClick(plain, 0, 4);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    check("Escape closes it", $(".word-card").hidden);
    const before = wordRequests.length;
    plain.value = "two words here";
    await doubleClick(plain, 0, 9);
    check("more than one word is never sent", $(".word-card").hidden && wordRequests.length === before);
    plain.value = "The zzz word.";
    await doubleClick(plain, 4, 7);
    check("an unknown word says so", wordText().includes('No dictionary entry for "zzz"'), wordText());
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    plain.value = "The broken word.";
    await doubleClick(plain, 4, 10);
    check("a failed lookup says so", wordText().includes("Couldn't reach the dictionary"), wordText());
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    plain.value = "She is happy today.";
    await doubleClick(plain, 7, 13);
    check("the space Windows selects after a word is ignored", !$(".word-card").hidden && !wordRequests.some((u) => /%20/.test(u)), wordRequests.join());
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    plain.blur();
    await wait(200);
    const heading = document.querySelector("h1");
    const pageRange = document.createRange();
    pageRange.selectNodeContents(heading.firstChild);
    pageRange.setStart(heading.firstChild, 0);
    pageRange.setEnd(heading.firstChild, 3);
    getSelection().removeAllRanges();
    getSelection().addRange(pageRange);
    heading.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, composed: true, detail: 2 }));
    await wait(320);
    check("it works on page text too", !$(".word-card").hidden, $(".word-card").textContent);
    check("page text offers the synonyms to read, with nothing to replace", !!$("button.word-chip") && !$(".word-replace"), $(".word-card").textContent);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    // A dark part of the page, with no text box of its own: the card takes its colour from where the word is.
    const darkOver = async (where, build) => {
      const box = heading.parentElement.appendChild(document.createElement("div"));
      const target = build(box), text = target.firstChild;
      await wait(200);
      getSelection().setBaseAndExtent(text, 0, text, 3);
      target.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, composed: true, detail: 2 }));
      await wait(320);
      const colour = getComputedStyle($(".word-card")).backgroundColor;
      check(`the word card is dark over dark page text${where}`, !$(".word-card").hidden && colour === "rgb(38, 35, 29)", `${$(".word-card").hidden} ${colour}`);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      box.remove();
      getSelection().removeAllRanges();
    };
    const say = (parent, style) => Object.assign(parent.appendChild(document.createElement("div")), { textContent: "Say something.", style });
    await darkOver("", (box) => say(box, "background: #111"));
    await darkOver(", under a faint white layer", (box) => { box.style.background = "#111"; return say(box, "background: rgba(255, 255, 255, .06)"); });
    await darkOver(", inside a dark web component", (box) => { box.style.background = "#111"; return say(box.attachShadow({ mode: "open" }), ""); });
    await darkOver(", slotted into a dark web component", (box) => { box.attachShadow({ mode: "open" }).innerHTML = `<div style="background: #111"><slot></slot></div>`; return say(box, ""); });
  }
  window.fetch = savedFetch;
  plain.focus();
  plain.value = "She go home and he go too.";
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);

  // The pill stays off the writer's words, and out of the way of the page's buttons.
  const overText = () => {
    settle();
    const p = $(".pill").getBoundingClientRect(), f = plain.getBoundingClientRect(), range = document.createRange();
    range.selectNodeContents($(".mirror"));
    return [...range.getClientRects()].some((l) => l.width > 1 && l.bottom > f.top && l.top < f.bottom // lines scrolled out of view don't count
      && p.left < l.right && p.right > l.left && p.top < l.bottom && p.bottom > l.top);
  };
  const setPlain = async (text) => {
    plain.focus();
    plain.value = text;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
  };
  const pillAt = () => { $(".pill").getAnimations().forEach((a) => a.finish()); /* it pops in slightly smaller */ const p = $(".pill").getBoundingClientRect(), f = plain.getBoundingClientRect(); return { inside: p.top >= f.top && p.bottom <= f.bottom, right: Math.abs(f.right - p.right) < 12, bottom: Math.abs(f.bottom - p.bottom) < 12, top: Math.abs(f.top - p.top) < 12 }; };
  await setPlain("Short.");
  const under = (() => { const f = plain.getBoundingClientRect(), p = $(".pill").getBoundingClientRect(); return document.elementsFromPoint(f.right - p.width / 2 - 8, f.bottom - p.height / 2 - 8).slice(0, 5).map((e) => `${e.tagName}.${e.id || e.className}`).join(" > ") + ` pill ${Math.round(p.left)}-${Math.round(p.right)} of field ${Math.round(f.left)}-${Math.round(f.right)} text:${$(".pill-text").textContent}`; })();
  check("with room, the pill sits in the bottom corner", pillAt().inside && pillAt().right && pillAt().bottom && !overText(), JSON.stringify(pillAt()) + under);
  check("with room, the pill is full size", !$(".pill").classList.contains("compact") && !$(".pill").classList.contains("mini"));
  const longLine = "word ".repeat(40).trim();
  await setPlain(`\n\n\n\n${longLine}`);
  const overlapDetail = () => {
    const p = $(".pill").getBoundingClientRect(), r = document.createRange();
    r.selectNodeContents($(".mirror"));
    return `pill ${Math.round(p.left)},${Math.round(p.top)}-${Math.round(p.right)},${Math.round(p.bottom)} class ${$(".pill").className} lines ${[...r.getClientRects()].filter((l) => l.width > 1).slice(0, 6).map((l) => `${Math.round(l.left)},${Math.round(l.top)}-${Math.round(l.right)},${Math.round(l.bottom)}`).join(" ")} scroll ${plain.scrollTop}`;
  };
  check("text in the corner moves the pill off it", !overText(), `${JSON.stringify(pillAt())} ${overlapDetail()}`);
  check("it stays out of the text box's way at the top", pillAt().top || !pillAt().inside, JSON.stringify(pillAt()));
  await setPlain(Array(14).fill(longLine).join("\n"));
  check("a full box still keeps the pill off the text", !overText(), JSON.stringify(pillAt()));
  const pageButton = document.createElement("button");
  pageButton.textContent = "Send";
  const boxRect = plain.getBoundingClientRect();
  pageButton.style.cssText = `position:fixed;left:${boxRect.right - 300}px;top:${boxRect.bottom - 44}px;width:300px;height:80px;z-index:5`;
  document.body.append(pageButton);
  await setPlain("Short.");
  settle();
  const p1 = $(".pill").getBoundingClientRect(), b1 = pageButton.getBoundingClientRect();
  check("the pill doesn't cover a page's button", p1.right <= b1.left || p1.left >= b1.right || p1.bottom <= b1.top || p1.top >= b1.bottom, `${p1.left},${p1.top} vs ${b1.left},${b1.top}`);
  pageButton.remove();
  plain.value = "Short. And";  // a real change: the event alone does nothing, and the last fade may be over on a slow machine
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  check("the pill fades while typing", $(".pill").classList.contains("typing") && getComputedStyle($(".pill")).opacity !== "");
  await wait(1000);
  check("it comes back at a pause", !$(".pill").classList.contains("typing"));
  if (shot === "pillclear") { await setPlain("we are university students in dorms, we plan to study"); await wait(300); return; }

  // Rewriter, default decoding (demo.html?test&rewriter): best of 4, the four tries at once, the checks, Replace only on a click.
  if (params.has("rewriter") && !params.has("fast")) {
    const original = "The meeting starts in the evening, so we can drive there after work and still be on time.";
    const good = "The meeting begins in the evening, which means we can drive over after work and still arrive on time.";
    const calls = [];
    let copyFirst = false;
    window.fetch = async (url, options) => {
      if (String(url).endsWith("/models")) return new Response(JSON.stringify({ data: [{ id: "nitpicky-rewriter-2b.Q8_0" }] }));
      if (String(url).endsWith("/tokenize")) return new Response("", { status: 404 }); // no banlist here: plain decoding, one /completion a try
      const body = JSON.parse(options?.body || "{}");
      calls.push(body);
      return new Response(JSON.stringify({ content: ` ${copyFirst && body.temperature === 0 ? original : good}` }));
    };
    const select = async () => { plain.focus(); plain.setSelectionRange(0, plain.value.length); document.dispatchEvent(new Event("selectionchange")); await wait(30); };
    await setPlain(original);
    await select();
    $(".rewrite-button").click();
    await wait(150);
    check("the default asks for four versions at once: the greedy try and seeds 14, 15, 16", calls.length === 4 && calls.filter((c) => c.temperature === 0).length === 1
      && calls.filter((c) => c.temperature === 0.7).map((c) => c.seed).sort().join() === "14,15,16", JSON.stringify(calls.map((c) => [c.temperature, c.seed])));
    check("the best of them is shown, and the text itself isn't changed", $(".rewrite-card .result")?.textContent === good && plain.value === original, $(".rewrite-card")?.textContent);
    check("it still offers Rewrite more", !!$('.rewrite-card [data-action="more"]'));
    $('.rewrite-card [data-action="keep"]')?.click();
    copyFirst = true; // a greedy try that is only a copy of the text can't win
    calls.length = 0;
    await select();
    $(".rewrite-button").click();
    await wait(150);
    check("a copy among the four doesn't win", calls.length === 4 && $(".rewrite-card .result")?.textContent === good, $(".rewrite-card")?.textContent);
    $('.rewrite-card [data-action="keep"]')?.click();
    window.fetch = realFetch;
  }

  // Rewriter with Fast rewrites (demo.html?test&rewriter&fast): our student on this computer's llama-server, one retry, the checks, Replace only on a click.
  if (params.has("rewriter") && params.has("fast")) {
    const original = "The meeting starts in the evening, so we can drive there after work and still be on time.";
    const good = "The meeting begins in the evening, which means we can drive over after work and still arrive on time.";
    const calls = [];
    let replies = [];
    let modelId = "nitpicky-rewriter-2b.Q8_0"; // the rewriter the fake server lists; the 1.7B takes no Change line
    window.fetch = async (url, options) => {
      if (String(url).endsWith("/models")) return new Response(JSON.stringify({ data: [{ id: modelId }] }));
      if (String(url).endsWith("/tokenize")) return new Response("", { status: 404 }); // no banlist here: plain decoding, one /completion a try
      calls.push([String(url), JSON.parse(options?.body || "{}")]);
      const next = replies.shift();
      if (typeof next === "function") return next();
      if (next instanceof Error) throw next;
      if (next instanceof Response) return next;
      if (next === 404) return new Response("", { status: 404 });
      return new Response(JSON.stringify({ content: ` ${next}` }));
    };
    const selectAll = async () => { plain.focus(); plain.setSelectionRange(0, plain.value.length); document.dispatchEvent(new Event("selectionchange")); await wait(30); };
    const keep = () => $('.rewrite-card [data-action="keep"]')?.click();
    const rewriteNow = async (answers) => { replies = answers; calls.length = 0; await selectAll(); $(".rewrite-button").click(); await wait(80); };
    await setPlain(original);
    await selectAll();
    check("selecting text doesn't call the model", calls.length === 0);
    await rewriteNow([good]);
    check("a click sends the training prompt to this computer", calls.length >= 1 && calls[0][0] === "http://127.0.0.1:8080/completion"
      && calls[0][1].prompt === `Change: mid\nRewrite this text so it reads more clearly, in the writer's own voice: ${original}\nRewritten:` && calls[0][1].temperature === 0, JSON.stringify(calls[0]));
    check("a passing first try needs one call", calls.length === 1, String(calls.length));
    check("the card shows it without changing the text", $(".rewrite-card .result")?.textContent === good && plain.value === original, $(".rewrite-card")?.textContent);
    check("the words that changed are marked", [...$(".rewrite-card .result").querySelectorAll("mark")].length > 0 && [...$(".rewrite-card .result").querySelectorAll("mark")].every((m) => good.includes(m.textContent.trim())), $(".rewrite-card .result").innerHTML);
    check("a rewriter with a Change line offers Rewrite more", !!$('.rewrite-card [data-action="more"]'));
    // Rewrite more: only on a click, Change: high, sampled, the first different version that passes
    const freer = "Tonight the meeting kicks off in the evening, and a drive after work gets us there with time to spare.";
    replies = [freer];
    calls.length = 0;
    $('.rewrite-card [data-action="more"]').click();
    await wait(80);
    check("Rewrite more asks for Change: high with the freer sampler", calls.length === 1 && calls[0][1].prompt.startsWith("Change: high\n") && calls[0][1].temperature === 0.9 && calls[0][1].top_p === 0.95 && calls[0][1].seed === 14, JSON.stringify(calls[0]));
    check("it shows the freer version, marked, and says to check the changes", $(".rewrite-card").dataset.result === freer && !!$(".rewrite-card .result mark") && $(".rewrite-card").textContent.includes("Check the highlighted changes"), $(".rewrite-card").textContent);
    check("the text itself isn't changed", plain.value === original);
    check("words the rewrite dropped show struck through", !!$(".rewrite-card .result del"), $(".rewrite-card .result").innerHTML);
    replies = [original, original, original, original, original, original];
    calls.length = 0;
    $('.rewrite-card [data-action="more"]').click();
    await wait(120);
    check("when nothing different is found it says so and keeps what was shown", calls.length === 6 && $(".rewrite-card").textContent.includes("Couldn't find a different version") && $(".rewrite-card").textContent.includes("Check the highlighted changes") && $(".rewrite-card").dataset.result === freer, `${calls.length} ${$(".rewrite-card").textContent}`);
    keep();
    modelId = "nitpicky-rewriter-1.7b.Q8_0";
    await rewriteNow([good]);
    await wait(300); // the old card is still leaving while the new one is drawn
    check("the 1.7B gets the plain prompt", !calls[0][1].prompt.startsWith("Change:"), calls[0][1].prompt.slice(0, 30));
    check("and no Rewrite more", !$('.rewrite-card [data-action="more"]'), String($('.rewrite-card [data-action="more"]')?.outerHTML));
    modelId = "nitpicky-rewriter-2b.Q8_0";
    keep();
    await rewriteNow([original, good]);
    check("a copy is retried once with sampling", calls.length === 2 && calls[1][1].temperature === 0.7 && calls[1][1].seed === 14
      && $(".rewrite-card .result")?.textContent === good, JSON.stringify(calls.map((c) => c[1].temperature)));
    keep();
    const notably = "Notably, the meeting begins in the evening, so we can drive over after work and still be on time.";
    const semicolon = "The meeting starts in the evening; we can drive there after work and still be on time.";
    await rewriteNow([notably, semicolon]);
    const failed = $(".rewrite-card").textContent;
    check("both tries failing says so", calls.length === 2 && failed.includes("No rewrite passed the checks") && failed.includes("notably")
      && $('.rewrite-card [data-action="replace"]') && !$('.rewrite-card [data-action="replace"]').disabled, failed);
    keep();
    await rewriteNow([404]);
    check("no rewriter says to start the desktop app, with llama-server behind a link", /Rewrites come from the Nitpicky desktop app/.test($(".rewrite-card .reason").textContent) && !$(".rewrite-card .reason").textContent.includes("llama-server") && !$(".rewrite-card details").open && $(".rewrite-card details").textContent.includes("llama-server -m nitpicky-rewriter-2b.Q8_0.gguf"), $(".rewrite-card").textContent);
    $(".rewrite-card summary").click();
    check("the link opens in the card, which stays", $(".rewrite-card details").open && !$(".rewrite-card").hidden);
    keep();
    await rewriteNow([new Error("offline")]);
    check("a server error leaves the text alone", $(".rewrite-card").textContent.includes("The rewriter didn't answer") && plain.value === original, $(".rewrite-card").textContent);
    keep();
    let release = null;
    replies = [() => new Promise((resolve) => { release = () => resolve(new Response(JSON.stringify({ content: ` ${good}` }))); })];
    calls.length = 0;
    await selectAll();
    $(".rewrite-button").click();
    await wait(30);
    const edited = original.replace("evening", "morning"); // the writer changes the very text being rewritten
    plain.value = edited;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    release?.();
    await wait(80);
    const replace = $('.rewrite-card [data-action="replace"]');
    check("Replace uses the text that was rewritten", ($(".rewrite-card").hidden || !replace || replace.disabled) && plain.value === edited, plain.value);
    keep();
    // Typing after the selection leaves the rewritten part as it was, so Replace still fits, and keeps the new typing.
    await setPlain(original);
    replies = [() => new Promise((resolve) => { release = () => resolve(new Response(JSON.stringify({ content: ` ${good}` }))); })];
    await selectAll();
    $(".rewrite-button").click();
    await wait(30);
    plain.value = `${original} Later.`;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    release?.();
    await wait(80);
    $('.rewrite-card [data-action="replace"]')?.click();
    check("typing after the selection survives Replace", plain.value === `${good} Later.`, plain.value);
    // Typing BEFORE the selection moves it without changing it: Replace finds it again and keeps the new typing.
    await setPlain(original);
    replies = [() => new Promise((resolve) => { release = () => resolve(new Response(JSON.stringify({ content: ` ${good}` }))); })];
    await selectAll();
    $(".rewrite-button").click();
    await wait(30);
    plain.value = `Note. ${original}`;
    plain.dispatchEvent(new Event("input", { bubbles: true }));
    release?.();
    await wait(80);
    $('.rewrite-card [data-action="replace"]')?.click();
    check("typing before the selection survives Replace", plain.value === `Note. ${good}`, plain.value);
    // A rewrite runs on when its card goes away, whatever took it away ("if they do that rewriter request is gone forever"): the pill
    // says how far it is and brings the card back. Only Stop, Keep original and Replace end it.
    {
      const card = $(".rewrite-card"), button = (action) => card.querySelector(`[data-action="${action}"]`), pillSays = () => $(".pill-text").textContent;
      const until = async (ok, ms = 3000) => { for (const end = Date.now() + ms; !ok() && Date.now() < end;) await wait(20); return Boolean(ok()); };
      const held = () => () => new Promise((resolve) => { release = () => resolve(new Response(JSON.stringify({ content: ` ${good}` }))); });
      const startHeld = async () => { release = null; await setPlain(original); replies = [held()]; calls.length = 0; await selectAll(); $(".rewrite-button").click(); await until(() => release); };
      const other = document.createElement("textarea");
      other.style.cssText = "width:500px;height:120px";
      plain.after(other);

      await startHeld();
      if (shot === "rewriting") { plain.scrollIntoView({ block: "center" }); return; }
      check("while it runs the card shows a moving bar, Hide and Stop, and no time before any word has come", card.querySelector(".progress-line")?.textContent === "Rewriting…" && !!card.querySelector(".progress.unknown") && !!button("hide") && !!button("stop"), card.textContent);
      button("hide").click();
      check("Hide puts the card away and the pill says how far it is", card.hidden && /^Rewriting…( \d+%)?$/.test(pillSays()), pillSays());
      plain.setSelectionRange(3, 3);
      document.dispatchEvent(new Event("selectionchange"));
      check("losing the selection doesn't end it", /^Rewriting…/.test(pillSays()), pillSays());
      $(".pill").click();
      check("the pill brings the card back", !card.hidden && /Rewriting…/.test(card.textContent) && $(".dash-card").hidden);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      check("Escape while it runs only puts the card away", card.hidden && /^Rewriting…/.test(pillSays()), pillSays());
      await selectAll();
      check("meanwhile the button on a selection says it is busy", !$(".rewrite-button").hidden && $(".rewrite-button").textContent.includes("Rewriting…"), $(".rewrite-button").textContent);
      $(".rewrite-button").click();
      check("and shows the one that runs instead of starting another", !card.hidden && calls.length === 1, String(calls.length));
      button("hide").click();
      other.focus();
      check("going to another box keeps it, with the pill there", await until(() => /^Rewriting…/.test(pillSays()) && !$(".pill").hidden), pillSays());
      release();
      check("the pill says when it is ready", await until(() => pillSays() === "Rewrite ready"), pillSays());
      check("and no card pops up over what the writer is doing now", card.hidden && document.activeElement === other);
      $(".pill").click();
      check("a click shows the rewrite, from the other box", !card.hidden && card.querySelector(".result")?.textContent === good, card.textContent);
      button("replace").click();
      check("Replace puts it where it belongs", plain.value === good && other.value === "", `${plain.value} / ${other.value}`);
      check("and that ends it", card.hidden && !/Rewrit/.test(pillSays()), pillSays());

      // clicking somewhere on the page that isn't a text box
      await startHeld();
      button("hide").click();
      plain.blur();
      await wait(250);
      check("leaving the box keeps the pill and its progress", !$(".pill").hidden && /^Rewriting…/.test(pillSays()), pillSays());
      release();
      await until(() => pillSays() === "Rewrite ready");
      $(".pill").click();
      check("and the result", card.querySelector(".result")?.textContent === good, card.textContent);
      keep();
      check("Keep original ends it and changes nothing", card.hidden && plain.value === original && !/Rewrit/.test(pillSays()), pillSays());

      // typing while the card is open: the result must not take the keyboard
      await startHeld();
      plain.setSelectionRange(plain.value.length, plain.value.length);
      release();
      await until(() => card.querySelector(".result"));
      check("a result that comes in while the writer types doesn't take the keyboard", document.activeElement === plain, document.activeElement?.className);
      keep();

      // the words were changed meanwhile: it can't replace them, but the rewrite isn't lost
      await startHeld();
      plain.value = original.replace("evening", "morning");
      plain.dispatchEvent(new Event("input", { bubbles: true }));
      release();
      await until(() => card.querySelector(".result"));
      check("when the words changed, Copy is still there", !!button("copy-rewrite") && !button("copy-rewrite").disabled && (!button("replace") || button("replace").disabled), card.textContent);
      keep();

      // a box the page took away
      await startHeld();
      button("hide").click();
      other.focus();
      const spot = plain.nextSibling, home = plain.parentNode;
      plain.remove();
      release();
      await until(() => pillSays() === "Rewrite ready");
      $(".pill").click();
      check("the box gone, the rewrite can still be copied", card.querySelector(".result")?.textContent === good && !!button("copy-rewrite"), card.textContent);
      keep();
      home.insertBefore(plain, spot);
      plain.focus();

      await startHeld();
      button("stop").click();
      check("Stop ends it", card.hidden && !/Rewrit/.test(pillSays()), pillSays());
      release();
      await wait(80);
      check("and a late answer shows nothing", card.hidden && !/Rewrit/.test(pillSays()), pillSays());

      // A long text: each part shows as it is done, and "Keep finished parts" stops there with a result that can replace
      const long = `${original}\n\n${original}\n\n${original}`;
      await setPlain(long);
      replies = [good, held()];
      release = null;
      await selectAll();
      $(".rewrite-button").click();
      check("a long rewrite shows the first part while the second runs", await until(() => release && card.querySelector(".live mark")) && card.querySelector(".live").textContent === `${good}\n\n${original}\n\n${original}`, card.textContent);
      check("the part being rewritten is marked, and what comes after it is set apart", card.querySelector(".doing")?.textContent === original && card.querySelector(".todo")?.textContent === `\n\n${original}`, card.querySelector(".live")?.innerHTML);
      check("and its line says which part that is", /^Rewriting part 2 of 3…/.test(card.querySelector(".progress-line").textContent), card.querySelector(".progress-line").textContent);
      if (shot === "live") { plain.scrollIntoView({ block: "center" }); return; }
      button("hide").click();
      $(".pill").click();
      check("the pill brings the parts back too", !!card.querySelector(".live mark") && !!button("keep-parts"), card.textContent);
      button("keep-parts").click();
      check("Keep finished parts stops at once and says what is left", !card.querySelector(".progress") && /Stopped early, so parts 2 to 3 are unchanged\./.test(card.textContent), card.textContent);
      release();
      await wait(80);
      check("the late answer changes nothing", card.querySelector(".result")?.textContent === `${good}\n\n${original}\n\n${original}`, card.textContent);
      button("replace").click();
      check("Replace puts in the finished part and leaves the rest", plain.value === `${good}\n\n${original}\n\n${original}`, plain.value);

      // The rewriter stops answering after the first part: that part stays, and the card says what is unchanged.
      await setPlain(long);
      replies = [good, new Response("", { status: 500 }), new Response("", { status: 500 })];
      await selectAll();
      $(".rewrite-button").click();
      check("an error after a finished part keeps that part", await until(() => /The rewriter stopped answering, so parts 2 to 3 are unchanged\./.test(card.textContent)) && card.querySelector(".result")?.textContent === `${good}\n\n${original}\n\n${original}`, card.textContent);
      keep();

      // "Rewrite more" the same way
      await setPlain(original);
      await rewriteNow([good]);
      replies = [held()];
      release = null;
      button("more").click();
      await until(() => release);
      $(".pill").click();  // the summary
      check("the summary can be opened meanwhile", !$(".dash-card").hidden && card.hidden);
      $(".pill").click();
      $(".pill").click();
      check("Rewrite more shows the first version while it looks", !card.hidden && card.querySelector(".result")?.textContent === good && /Looking for a different version/.test(card.textContent), card.textContent);
      keep();
      other.remove();
      plain.focus();
    }
    window.fetch = realFetch;
    if (shot === "rewriter") { await setPlain(original); await rewriteNow([good]); await wait(300); return; }
  }

  window.fetch = realFetch;
  if (realClipboard) Object.defineProperty(navigator, "clipboard", { configurable: true, value: realClipboard });
  plain.value = "She go home and he go too.";
  plain.setSelectionRange(0, 0);
  plain.dispatchEvent(new Event("input", { bubbles: true }));
  document.dispatchEvent(new Event("selectionchange"));
  await wait(650);

  // Page elements must never cover the interface, however hard they try.
  const host = document.getElementById("nitpicky-root");
  const hostOnTop = (el) => {
    const r = el.getBoundingClientRect();
    return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) === host;
  };
  const cover = document.createElement("div");
  cover.style.cssText = "position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.05)";
  document.body.append(cover);
  check("the pill stays above the highest z-index", !$(".pill").hidden && hostOnTop($(".pill")));
  clickAt(plain, 5);
  await wait(30);
  check("the card stays above the highest z-index", !$(".fix-card").hidden && hostOnTop($(".fix-card")));
  document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  cover.remove();

  const pagePopover = document.createElement("div");
  pagePopover.popover = "manual";
  pagePopover.style.cssText = "position:fixed;inset:0;width:100vw;height:100vh;max-width:none;max-height:none;margin:0;background:rgba(0,0,0,.05)";
  document.body.append(pagePopover);
  pagePopover.showPopover();
  rich.focus();
  rich.dispatchEvent(new FocusEvent("focusin", { bubbles: true, composed: true }));
  await wait(30);
  check("a new field puts the interface above a page's popover", !$(".pill").hidden && hostOnTop($(".pill")), String($(".pill").hidden));
  pagePopover.remove();
  check("the interface doesn't block clicks on the page", host.getBoundingClientRect().width === 0 && host.getBoundingClientRect().height === 0, `${host.getBoundingClientRect().width}`);
  const stillPlain = plain;
  stillPlain.focus();
  stillPlain.value = "She go home.";
  stillPlain.dispatchEvent(new Event("input", { bubbles: true }));
  await wait(650);
  // Accept changes the sentence, so a model reads it again. Until it has, the sentence's other mistakes stay, moved with the text: the card goes on to
  // the next one instead of skipping them (UX audit).
  {
    const E = globalThis.NitpickyEngine, real = { check: E.check, status: E.status };
    const underlined = () => [...$(".mirror").querySelectorAll(".fix, .clarity")].map((s) => s.textContent).join("|");
    stillPlain.value = "I definately like it, but their is a problem and i cant fix it.";
    stillPlain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
    const before = underlined();
    E.check = () => []; E.status = () => "checking";
    clickAt(stillPlain, 4); await wait(50);
    button("accept").click(); await wait(50);
    check("after Accept the sentence's other mistakes stay while it is read again", before.startsWith("definately|") && underlined() === before.slice("definately|".length), `${before} / ${underlined()}`);
    check("and the card goes on to the next one", !$(".fix-card").hidden && $(".fix-card del").textContent === "their is" && stillPlain.value.startsWith("I definitely like it, but their is"), $(".fix-card del")?.textContent);
    // The keyboard focus is on that card's button: Ctrl+Z still takes back the fix in the text (the browser's own undo needs the focus there; Firefox
    // did nothing). Then the fix goes in again.
    const accepted = stillPlain.value;
    button("accept").focus();
    button("accept").dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true, composed: true })); await wait(50);
    check("Ctrl+Z on the card takes back the last fix", stillPlain.value.startsWith("I definately like it") && document.activeElement === stillPlain, stillPlain.value);
    document.execCommand("redo"); await wait(50);
    check("and it can be done again", stillPlain.value === accepted, stillPlain.value);
    E.status = () => null;  // read: nothing more to say about it
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await wait(50);
    E.onUpdate(); await wait(50);
    check("then the new answer replaces them", underlined() === "", underlined());
    Object.assign(E, real);
    stillPlain.value = "She go home.";
    stillPlain.dispatchEvent(new Event("input", { bubbles: true }));
    await wait(650);
  }
  check("the underlines still line up with the field", Math.abs($(".mirror").getBoundingClientRect().top - stillPlain.getBoundingClientRect().top) < 1);

  const pre = document.createElement("pre");
  pre.id = "results";
  const failed = results.filter((r) => r.startsWith("FAIL")).length;
  pre.textContent = `${results.join("\n")}\nSELFTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
  document.body.append(pre);
})().catch((error) => {
  const pre = document.createElement("pre");
  pre.id = "results";
  pre.textContent = `SELFTEST CRASHED: ${error.stack}`;
  document.body.append(pre);
});
