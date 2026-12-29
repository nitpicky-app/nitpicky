// The page's own tests: loaded only for index.html?test and benchmarks.html?test (test-hook.js). Run by extension/tests/run-page-tests.mjs --folder.
(() => {
  const one = (s, r = document) => r.querySelector(s), all = (s, r = document) => [...r.querySelectorAll(s)];
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const results = [], check = (name, ok) => results.push((ok ? "PASS " : "FAIL ") + name);
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  // What Nitpicky Standard says about the title with the mistake put in it (engine CLI `check`): mistake, fix, reason.
  const TITLE = ["you're", "your", "“Your” means belonging to you."];
  const card = () => one(".hero > .card"), slip = () => one("h1 button.slip"), plain = (e) => e.textContent.replace(/\s+/g, " ").trim();
  const until = async (ok) => { for (let i = 0; i < 80 && !ok(); i++) await wait(50); return !!ok(); };

  const rule = (sel) => [...document.styleSheets].flatMap((x) => [...x.cssRules]).flatMap((r) => r.cssRules ? [r, ...r.cssRules] : [r]).find((r) => r.selectorText === sel)?.style.animationName ?? "";
  async function home() {
    const source = new DOMParser().parseFromString(await (await fetch("index.html")).text(), "text/html");
    check("the title as sent has no mistake", plain(one("h1", source)) === "The grammar checker that leaves your voice alone");
    check("the title's mistake is one the engine catches, with its reason", JSON.stringify(all("[data-wrong]", source).filter((n) => !n.closest(".window")).map((n) => [n.dataset.wrong, n.textContent, n.dataset.why])) === JSON.stringify([TITLE]));
    check("no count of mistakes in the bar, and none planted down the page", !one(".count, .tally, .game") && all("button.slip").every((b) => b.closest("h1, .window")) && !/mistakes? left|on this page/.test(document.body.innerText));
    check("the first card is open and takes no focus", seen(card()) && document.activeElement === document.body && slip().getAttribute("aria-expanded") === "true");
    const box = card().getBoundingClientRect(), pad = one("h1").getBoundingClientRect().left;
    check("the card keeps to the page's margins", box.left >= pad - 1 && box.right <= document.documentElement.clientWidth - pad + 1);
    check("the card covers none of the title", all("h1 br").length === 2 && box.top >= slip().getBoundingClientRect().bottom - 2);

    slip().focus(); slip().click();
    check("a second click closes it", card().hidden && document.activeElement === slip());
    slip().click();
    check("a click opens it on Accept", !card().hidden && document.activeElement === one(".yes", card()));
    document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    check("Escape closes it and goes back to the word", card().hidden && document.activeElement === slip());
    slip().click(); one(".yes", card()).click();
    check("Accept puts the right word in, in the same frame", plain(one("h1")) === "The grammar checker that leaves your voice alone" && one("h1 .done") && one("#say").textContent.startsWith("Fixed."));
    one(".yes", card()).click();
    check("and it can be tried again", plain(slip()) === "you're" && !card().hidden);
    const heroHigh = one(".hero").offsetHeight; one(".no", card()).click();
    check("Dismiss keeps the word and moves nothing", plain(one("h1 .kept")) === "you're" && one(".hero").offsetHeight === heroHigh);
    one(".yes", card()).click();
    const over_ = (a, b) => { const p = a.getBoundingClientRect(), q = b.getBoundingClientRect(); return p.left < q.right && q.left < p.right && p.top < q.bottom && q.top < p.bottom; };
    check("the title's card doesn't cover the text under it", !over_(card(), one(".what")));
    check("Install is on the first screen", innerHeight < 620 || one(".hero .btn").getBoundingClientRect().bottom + scrollY <= innerHeight - 16);
    if (innerWidth <= 920) {
      one(".menu").click(); const sheet_ = one("#menu").getBoundingClientRect();
      check("the open menu covers the whole width, and the page behind it stays put", sheet_.left === 0 && sheet_.right === document.documentElement.clientWidth && getComputedStyle(document.documentElement).overflowY === "hidden");
      one(".menu").click(); check("and lets go of it when closed", getComputedStyle(document.documentElement).overflowY !== "hidden");
    }
    const forced = [...document.styleSheets].flatMap((x) => [...x.cssRules]).filter((r) => /forced-colors/.test(r.conditionText)).map((r) => r.cssText).join();
    check("high contrast mode shows which switches are on and which button is chosen", /aria-checked/.test(forced) && /aria-pressed/.test(forced));
    document.activeElement.blur();

    const gh = all('a[href^="https://github.com"]');
    check("every link to GitHub carries its icon", gh.length >= 7 && gh.every((a) => { const s = getComputedStyle(a, "::before"); return /github\.svg/.test(s.maskImage || s.webkitMaskImage) && parseFloat(s.width) >= 14 && s.backgroundColor !== "rgba(0, 0, 0, 0)"; }));
    check("and nothing else does", all("a").filter((a) => !gh.includes(a)).every((a) => !/github/.test(getComputedStyle(a, "::before").maskImage)));

    const underBar = one("header").offsetHeight, end = () => scrollY + innerHeight >= document.documentElement.scrollHeight - 2;
    check("a link in the bar puts its section right under the bar", all("main > section").slice(1).every((x) => { x.scrollIntoView({ behavior: "instant" }); return Math.abs(x.getBoundingClientRect().top - underBar) < 1 || end(); }));

    // No section is stretched: what shows starts near its top and ends near its bottom.
    // (The crossed-out line keeps its place while the text is as written, so a rewrite is put up first.)
    all("#rewrite .tabs button")[1].click();
    const loose = all("main > section, footer").slice(1).map((x) => {
      const box = x.getBoundingClientRect(), inside = all("*", x).filter((e) => (e.matches("canvas, img") || [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim())) && !e.closest("[inert], svg, [hidden]") && seen(e) && e.checkVisibility({ visibilityProperty: true })).map((e) => e.closest(".window, .stage, button, a") || e).map((e) => e.getBoundingClientRect());
      return [x.id || "footer", Math.round(Math.min(...inside.map((r) => r.top)) - box.top), Math.round(box.bottom - Math.max(...inside.map((r) => r.bottom)))];
    }).filter(([, top, bottom]) => top > 90 || bottom > 90);
    check("every section is as tall as what is in it" + loose.map((x) => " " + x.join(" ")).join(), !loose.length);
    check("the 500 sentences come first, then why some mistakes stay", all("main > section").map((x) => x.id).slice(0, 3).join() === "top,books,voice");
    const count = (m) => one(`.who [data-model=${m}] b`).textContent;
    check("the 500 sentences say what came out, before the table of names", new RegExp(`Standard, the model you start with, still changed ${count("standard")}\\b.*CoEdIT-large changed ${count("coedit")}\\b`).test(plain(one(".blurb p"))));
    check("every mistake shown comes with a real reason", all("[data-why]", source).length >= 7 && all("[data-why]", source).every((n) => !/looks off|isn't in the dictionary/.test(n.dataset.why)));
    check("the footer's name is about the size of the bar's", one("footer .wordmark").getBoundingClientRect().width <= 170 && one("footer").offsetHeight <= (innerWidth > 760 ? 260 : 420));

    const p = one("#private"), free = /non-commercial use only/;
    check("the first screen says it is open source and private", /open source/.test(plain(one(".what"))) && /private/.test(plain(one(".what"))) && /your own computer/.test(plain(one(".what"))));
    check("and one section says why, with the code a click away", /open source/i.test(plain(p)) && /Apache 2\.0/.test(plain(p)) && one('a.btn[href="https://github.com/nitpicky-app/nitpicky"]', p) && all('nav a[href="#private"]').length === 1);
    check("the models' own terms stand beside it and beside the models", free.test(plain(one(".own", p))) && free.test(plain(one("#models .side"))));
    check("the proof is one the visitor can do, not a switch we drew", !one("[role=switch]", p) && /Wi-Fi/.test(plain(one(".own", p))) && all("button.slip", p).length === 2);
    one("summary", p).click(); await wait(calm ? 30 : 500);
    check("the whole list of what goes online is still there", ["Hugging Face", "GitHub", "Wiktionary", "Crossref", "Share suggestions"].every((w) => p.innerText.includes(w)) && all("li", p).length === 5 && ["account", "analytics", "Password", "memory"].every((w) => p.innerText.includes(w)));
    one("summary", p).click(); await wait(calm ? 30 : 500);

    const asked = one("#questions").offsetHeight, rows_ = all("#questions .faq > details");
    check(`the questions stay small (${asked}px)`, asked <= (innerWidth > 1100 ? 330 : 420) && rows_.length === 3 && rows_.every((d) => !d.open));
    one("summary", rows_[0]).click(); await wait(calm ? 30 : 500); one("summary", rows_[1]).click(); await wait(calm ? 30 : 500);
    check("a question opens, and closes the one before it", !rows_[0].open && rows_[1].open && parseFloat(getComputedStyle(one("p", rows_[1])).fontSize) >= 16 && seen(one("p", rows_[1])));
    one("summary", rows_[1]).click();
    const ways = all("#install .ways article"), can = ways.map((w) => all(".can li", w).map(plain).join("|")), setup = plain(one("#install .setup"));
    check("installing says how big the download is, what it takes, and what it doesn't run on", /1\.1 GB/.test(setup) && /2\.9 GB of memory/.test(setup) && /349 MB/.test(setup) && /0\.7 GB/.test(setup) && /Mac or Linux/.test(setup));
    check("each version says what it does and what it needs", can.length === 2 && can.every((c) => /grammar/i.test(c) && /rewrit/i.test(c) && /dictation/i.test(c)) && /Windows app is open/.test(can[1]));
    check("adding it to the browser is three steps, and Firefox isn't offered", all("li", all("ol", ways[1])[0]).length === 3 && !/firefox/i.test(document.body.innerText));
    const root = document.documentElement, wasTouch = root.classList.contains("touch"), send = one("#install .send"), sendBtn = one("button", send), gone = (e) => !e.checkVisibility();
    root.classList.add("touch");
    check("on a phone there is a way to send the page on, and no downloads that can't run", seen(send) && all("#install .ways .btn, #install .ways ol").every(gone) && /on a computer/.test(one(".for").innerText));
    let shared; const stub = (k, value) => Object.defineProperty(navigator, k, { value, configurable: true });
    stub("share", async (d) => { shared = d; }); sendBtn.click(); check("it shares the page's address", shared?.url === location.origin + location.pathname);
    let copied; stub("share", undefined); stub("clipboard", { writeText: async (t) => { copied = t; } }); sendBtn.click(); await wait(20); check("or copies it, and says so", copied === location.origin + location.pathname && /copied/i.test(plain(send)));
    delete navigator.share; delete navigator.clipboard;
    root.classList.remove("touch"); check("on a computer it is the other way round", gone(send) && all("#install .ways .btn, #install .ways ol").every(seen) && !/on a computer/.test(one(".for").innerText));
    root.classList.toggle("touch", wasTouch);
    check("the red line isn't drawn again when the mouse leaves it", rule(".hero.draw button.slip::after") === "draw" && rule(".hero.draw button.slip:hover::after") === "draw, ripple");

    const w = one(".browser .field"), pill = one(".pill", w);
    const over = (a, b) => { const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); return x.left < y.right && y.left < x.right && x.top < y.bottom && y.top < x.bottom; };
    check("the window's card covers neither its words nor its count", !over(one(".card", w), pill) && (innerWidth > 1100 || !over(one(".card", w), one("p", w))));
    check("the window has its own three marks, card and count", all("button.slip", w).length === 3 && seen(one(".card", w)) && pill.textContent.trim() === "3");
    for (let i = 0; i < 3; i++) { if (one(".card", w).hidden || !one(".no", w)) pill.click(); one(".yes", w).click(); }
    check("and is right once they are fixed", one("p", w).textContent === "I could have sworn I left my keys on the counter, but they're not there. Maybe the dog took them again." && pill.textContent.trim() === "Nothing to fix");

    one(".letters").scrollIntoView({ behavior: "instant" });
    const tabs = all(".letters .tabs button"), stet = await (await fetch("stet.json")).json(), straight = (s) => s.replace(/[\u201c\u201d]/g, '"');
    const sets = [".letter", ".reason", ".same .case"].map((s) => all(s)), up = (e) => e.checkVisibility({ visibilityProperty: true });
    const without = (e, cut) => { const c = e.cloneNode(true); all(cut, c).forEach((x) => x.remove()); return straight(plain(c)); };
    check("four texts, each with its reasons and its comparison", tabs.length === 4 && sets.every((s) => s.length === 4 && s.map((e) => +up(e)).join() === "1,0,0,0"));
    check("the dots are drawn once the text is seen", await until(() => all(".letter:not([hidden]) .stet").every((m) => parseFloat(getComputedStyle(m).backgroundSize.split(" ")[1]) > 0)));
    const COLUMNS = ["standard", "gector-2024", "coedit-large"], high = one("#voice").offsetHeight; let swaps = true, true_ = true, still = true;
    for (const [i, name] of ["huck", "friend", "weekend", "argument"].entries()) {
      tabs[i].click(); const answers = stet[name];
      swaps &&= tabs[i].getAttribute("aria-pressed") === "true" && sets.every((s) => s.every((e, j) => up(e) === (i === j)));
      still &&= innerWidth <= 1100 || one("#voice").offsetHeight === high;
      true_ &&= without(sets[0][i], "ins") === answers.said && without(sets[0][i], "del") === answers.standard && all(".stet", sets[0][i]).every((m) => answers.standard.includes(plain(m)));
      const cells = all("td", sets[2][i]).map((c) => straight(plain(c)));
      true_ &&= cells.length === 3 && cells.every((c, j) => answers[COLUMNS[j]].includes(c) && (j === 0 || !answers.said.includes(c) && !answers.standard.includes(c)));
    }
    check("each button swaps the text, the reasons and the comparison, in the same frame", swaps);
    check("and nothing below moves", still);  // on a narrower screen a row of the comparison may wrap
    check("every answer shown is the one the model gave", true_);
    check("one line for each text and one short note, no more", all(".same .case").every((c) => all("tr", c).length === 1) && all(".same tbody").length === 4 && plain(one("#voice .fair")).length < 185 && (innerWidth < 1400 || one("#voice .fair").offsetHeight < 40));
    // The measured effect is under 2 points in 100, so the home page makes no claim about AI detectors.
    check("the note says the changes aren't wrong, and claims nothing about AI detectors", /aren't wrong/.test(plain(one("#voice .fair"))) && !/detector|like AI|flagged/i.test(plain(one("main"))));
    // A claim a reader might doubt links to what backs it (not every claim, the ones that need it).
    const bench = new DOMParser().parseFromString(await (await fetch("benchmarks.html")).text(), "text/html"), proofs = all("main a.proof");
    const to = (section) => one(`${section} a.proof`)?.getAttribute("href");
    check("the claims that need backing link to it", to("#voice .fair") === "benchmarks.html#voice" && to("#books") === "benchmarks.html#voice" && /tools\/dictation_count\.py$/.test(to("#talk")) && to("#questions") === "benchmarks.html#bea" && /csp\.test\.mjs$/.test(to("#private")) && one('.reason a[href="https://www.gutenberg.org/ebooks/76"]'));
    check("every one lands on a section of the benchmarks page", proofs.length >= 4 && proofs.map((a) => a.getAttribute("href")).filter((h) => h.startsWith("benchmarks")).every((h) => bench.querySelector(`main section[id="${h.split("#")[1]}"] h2`)));
    check("and says which test it opens, also to a screen reader", new Set(proofs.map(plain)).size === proofs.length && proofs.every((a) => /^See the /.test(plain(a)) && plain(a).length > 14));
    check("both of Grammarly's models are shown with their publisher, on a phone too", ["GECToR-2024 (by Grammarly)", "CoEdIT-large (by Grammarly)"].every((name, i) => plain(all(".same th")[i + 1]) === name && all(".same .case").every((c) => all("td", c)[i + 1].dataset.label === name)));
    check("pointing at the dots doesn't blank them", !rule(".stet:hover"));
    tabs[1].click();
    check("the editor's marks are written", await until(() => all(".letter:not([hidden]) .fix ins").length === 3 && all(".letter:not([hidden]) .fix ins").every((m) => getComputedStyle(m).opacity === "1")));
    check("the pressed button's ground is under it", await until(() => { const t = one(".letters .tabs"), g = tabs[1].getBoundingClientRect(), r = t.getBoundingClientRect(), v = (k) => parseFloat(t.style.getPropertyValue(k)); return Math.abs(v("--x") - (g.left - r.left)) < 1 && Math.abs(v("--w") - g.width) < 1; }));

    const versions = all("#rewrite .tabs button"), up_ = (e) => e.checkVisibility({ visibilityProperty: true }), drafts = all(".drafts > div", source).map((d) => all("p", d).map(plain)), shown = () => plain(one("#rewrite .passage p"));
    check("three sentences, each as written and rewritten twice", drafts.length === 3 && drafts.every((d) => d.length === 3));
    let right = true;
    for (const d of drafts) {
      for (const [i, text] of d.entries()) { versions[i].click(); right &&= shown() === text && versions.every((v, j) => parseInt(one("b", v).textContent) === d[j].split(" ").length) && versions[i].getAttribute("aria-pressed") === "true"; }
      one("#rewrite .another").click();
    }
    check("each button shows its text and its true number of words, in the same frame", right && shown() === drafts[0][2] || shown() === drafts[0][0]);
    versions[0].click(); check("the text as written has nothing marked as new or cut", !one("#rewrite .passage .new") && !one("#rewrite .cuts del") && !up_(one("#rewrite .cuts")));
    const wasHigh = one("#rewrite").offsetHeight; versions[1].click(); check("the words the rewrite added are marked", all("#rewrite .passage .new").map(plain).join(" ") === "possible");
    check("and the ones it cut are crossed out where they stood", plain(one("#rewrite .cuts")) === drafts[0][0] && all("#rewrite .cuts del").map(plain).join(" ") === "in the process of we we possibly can");
    check("and nothing below moves", innerWidth <= 760 || one("#rewrite").offsetHeight === wasHigh);
    await wait(calm ? 30 : 1400);
    check("nothing is left behind after the words move", !one("#rewrite .ghost") && all("#rewrite .passage span, #rewrite .cuts span").every((e) => getComputedStyle(e).opacity === "1" && !e.getAnimations().length));

    const said = await (await fetch("dictation.json")).json();
    one("#talk").scrollIntoView({ behavior: "instant" });
    const typedAll = () => all(".typed .word").length > 0 && all(".typed .word").every((w) => w.classList.contains("on"));
    check("the first message types itself when it comes into view", await until(() => "ready" in one("#wave").dataset) && await until(typedAll));
    const heard = () => all(".heard span").map((e) => [plain(e), e.classList.contains("cut")]);
    let talk = true;
    for (const c of said) {
      const cut = c.words.filter((w) => w[3]).map((w) => w[0]).join(" ");
      talk &&= heard().map((h) => h[0]).join(" ") === c.words.map((w) => w[0]).join(" ") && heard().filter((h) => h[1]).map((h) => h[0]).join(" ") === cut && all(".typed .line").map(plain).filter(Boolean).join("|") === c.typed.split(/\n+/).join("|");
      one("#talk .another").click();
    }
    check("each message shows what was said, what was cut and what the engine typed", talk && said.length === 3);
    one("#talk .another").click(); one("#talk .another").click();
    check("the correction it missed is owned up to", /missed/.test(one("#talk .note").textContent) && one(".typed").textContent.includes("twelfth. No, the fourteenth"));
    one("#talk .another").click();
    const rows = all(".heard span").map((e) => e.getBoundingClientRect());
    check("no word lies on the next", rows.every((r, i) => !i || r.left >= rows[i - 1].right - .5 || r.top >= rows[i - 1].bottom - .5) && rows.every((r) => r.right <= document.documentElement.clientWidth));
    if (calm) check("without motion the whole message is there at once", typedAll());
    else {
      check("another message starts from an empty window, in the same frame", all(".typed .on").length === 0);
      check("half way, half of it is typed", await until(() => { const n = all(".typed .on").length; return n > 3 && n < 13; }));
      check("and then all of it", await until(typedAll));
    }
    check("nothing on the page makes a sound", !one("audio,video") && !all("button,a").some((e) => /play|recording|listen/i.test(plain(e) + (e.ariaLabel ?? ""))) && !performance.getEntriesByType("resource").some((r) => /\.(mp3|ogg|wav)/.test(r.name)));

    const picks = all("#small .picks button"), scenes = all("#small .scene"), stage = one("#small .stage"), text = (s) => plain(one(".said", s));
    const press = (n, act) => all(`[data-act=${act}]`, scenes[n])[0].click();
    one("#small").scrollIntoView({ behavior: "instant" });
    check("the smaller things have a heading and no more words around it", !one("#small .side p"));
    check("five smaller things, the first one shown, and no shortcuts sold as features", picks.length === 5 && scenes.length === 5 && scenes.every((s, i) => s.inert === (i > 0)) && !/keyboard|text box/i.test(plain(one("#small"))));
    const tall = stage.offsetHeight; let steady = true, inside = true;
    for (const [i, b] of picks.entries()) {
      b.click(); steady &&= stage.offsetHeight === tall && scenes.every((s, j) => s.inert === (i !== j)) && b.getAttribute("aria-pressed") === "true";
      await wait(calm ? 0 : 450);  // it slides in
      const home = stage.getBoundingClientRect(); inside &&= all(".said, .card, .how, .tools", scenes[i]).filter(seen).every((e) => { const r = e.getBoundingClientRect(); return r.left >= home.left && r.right <= home.right && r.bottom <= home.bottom + 12; });
    }
    check("each one opens its own example and the page stays where it is", steady);
    check("every example fits its place", inside);
    picks[0].click(); all("[data-act=swap]", scenes[0]).find((b) => plain(b) === "nit-picky").click();
    check("a synonym is swapped in", text(scenes[0]) === "My editor is nit-picky about commas." && scenes[0].contains(document.activeElement));
    picks[0].click(); check("choosing it again starts it over", text(scenes[0]) === "My editor is pedantic about commas.");
    picks[1].click(); press(1, "cite"); check("a citation is added", text(scenes[1]) === "Most adults read about 240 words per minute (Brysbaert, 2019).");
    picks[2].click(); check("reading aloud is shown, not played", one(".tools", scenes[2]).textContent.includes("Reading") && !one("button", scenes[2]));
    picks[3].click(); check("an unsure fix waits to be asked for", one(".maybe", scenes[3]).hidden && !one(".doubt.on", scenes[3]));
    press(3, "show"); check("then it says it isn't sure", !one(".maybe", scenes[3]).hidden && one(".doubt.on", scenes[3]) && one(".maybe", scenes[3]).textContent.includes("isn't sure about this one"));
    press(3, "yes"); check("and is taken only when accepted", text(scenes[3]) === "I am writing to you because the lift is still broken.");
    // Standard's own answers to this sentence with each rule on and off (engine-cli check, NITPICKY_RULES)
    picks[4].click(); const marked = () => all(".wave", scenes[4]).map(plain).join(), rules = all('[role="switch"]', scenes[4]), states = () => rules.map((b) => b.getAttribute("aria-checked")).join();
    check("the rules start as the app ships them", rules.length === 3 && states() === "true,true,false" && marked() === "but,colour" && rules.every((b) => b.offsetHeight >= 44));
    rules[1].click(); check("a rule turned off takes its underline with it, in the same frame", states() === "true,false,false" && marked() === "but");
    rules[2].click(); check("one turned on adds its own", states() === "true,false,true" && marked() === "but,gmail" && text(scenes[4]) === "but I like the colour of the new gmail logo. It looks friendlier.");
    check("and it names a few more settings", /British or American/.test(one(".how", scenes[4]).textContent) && /your own words/.test(one(".how", scenes[4]).textContent));
    const was = stage.offsetHeight; picks[3].click(); press(3, "show"); press(3, "no"); check("an answer doesn't shrink the page", stage.offsetHeight === was);
    picks[0].click();

    scrollTo({ top: one("#books").offsetTop, behavior: "instant" });
    for (let i = 0; i < 40 && !("ready" in one("#page").dataset); i++) await wait(50);
    const books = await (await fetch("books.json")).json();
    check("five hundred sentences, 22 books, 17 authors", books.sentences.length === 500 && books.books.length === 22 && new Set(books.books.map((b) => b[1])).size === 17);
    check("each model's count is the number of its changed sentences", all(".who button").every((b) => +one("b", b).textContent === Object.keys(books.changed[b.dataset.model]).length));
    await wait(calm ? 50 : 1700);
    const red = () => { const c = one("#page"), d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] > 150 && d[i + 1] < 130 && d[i + 3] > 200) n++; return n; };
    const ours = red(); all(".who button").at(-1).click(); await wait(calm ? 50 : 1700);
    check("more sentences changed, more red", ours > 50 && red() > ours * 4);
    const first = one(".quote .line").textContent; one(".quote .next").click();
    check("Next one it changed goes on, and shows the change", one(".quote .line").textContent !== first && one(".quote del, .quote ins"));
    all(".who button")[3].click();
    const c = one("#page").getBoundingClientRect(), before = one(".quote .line").textContent;
    one("#page").dispatchEvent(new PointerEvent("pointermove", { clientX: c.left + c.width * .3, clientY: c.top + c.height * .5, bubbles: true }));
    check("pointing at the page reads that sentence", one(".quote .line").textContent !== before && books.sentences.some(([, t]) => t === one(".quote .line").textContent) || !!one(".quote del, .quote ins"));

    scrollTo({ top: 0, behavior: "instant" });
  }
  async function benchmarks() {
    check("only tests that compare models: no AI detector, no dictation", !one("#ai") && !one("#dictation") && !/detector|pangram/i.test(plain(one("main"))));
    const seen = (id) => all(`[data-table="${id}"] tbody tr`).filter((r) => r.offsetHeight), metrics = (id) => seen(id).map((r) => all("td", r).map((c) => c.dataset.metric).join());
    check("CoNLL-2014 shows its score, BEA-2019 its test score and the correct sentences changed", metrics("conll").length === 10 && metrics("conll").every((m) => m === "conll") && metrics("bea").length === 10 && metrics("bea").every((m) => m === "beaTest,devChanged"));
    const lead = plain(one(".mast p"));
    check("the page opens with the result, in plain words", /12B has the best score/.test(lead) && /Standard/.test(lead) && /trails/.test(lead) && !/F0\.5|ERRANT|M2/.test(lead));
    const flips = all('[role="switch"]'), on = () => flips.every((b) => b.getAttribute("aria-checked") === "true"), off = () => flips.every((b) => b.getAttribute("aria-checked") === "false");
    const both = ["conll", "bea", "wiki", "web", "voice"], names = (id) => seen(id).map((r) => plain(r.cells[0])), mine = (id) => names(id).filter((n) => n.startsWith("Nitpicky "));
    const apps = () => both.every((id) => mine(id).length === 4 && mine(id).every((n) => n.endsWith("Whole app"))), alone = () => both.every((id) => mine(id).length === 4 && !mine(id).some((n) => n.includes("Whole app")));
    const place = () => all("main section").map((x) => Math.round(x.getBoundingClientRect().top + scrollY)).join(), was = place(), note = () => all(".view span").filter((x) => getComputedStyle(x).visibility === "visible").map(plain);
    check("one switch for the whole page, on at first: our rows are the whole app", flips.length === 1 && on() && apps() && flips.every((b) => /Whole Nitpicky app/.test(plain(b)) && b.offsetHeight >= 44));
    check("and the page says the other rows are models on their own", note().length === 1 && note().every((n) => /others are models on their own/i.test(n)));
    const outside = both.map((id) => names(id).filter((n) => !n.startsWith("Nitpicky ")).sort().join()).join("|");
    flips[0].click();
    check("a click turns them all off in the same frame: every row is one model on its own", off() && alone() && note().length === 1 && note().every((n) => /^Every row is one model on its own/.test(n)));
    check("the outside models stay, and nothing on the page moves", outside === both.map((id) => names(id).filter((n) => !n.startsWith("Nitpicky ")).sort().join()).join("|") && place() === was);
    flips[0].click(); check("and on again", on() && apps());
    let near = true, still = true, slid = true;
    for (const id of both) {
      seen(id).at(-1).scrollIntoView({ block: "end", behavior: "instant" });
      const b = flips[0], box = b.getBoundingClientRect(), at = scrollY, spot = (r) => r.getBoundingClientRect().top, who = (r) => one("td", r).dataset.model.replace("-model", "");
      near &&= box.top >= one("header").getBoundingClientRect().bottom - 1 && b.contains(document.elementFromPoint(box.left + 10, box.top + box.height / 2));
      const from = new Map(seen(id).map((r) => [who(r), spot(r)])); b.click();
      still &&= scrollY === at;
      const now = seen(id), going = now.map((r) => r.getAnimations().length), start = now.map(spot); now.forEach((r) => r.getAnimations().forEach((a) => a.cancel()));
      slid &&= now.every((r, j) => calm ? !going[j] : Math.abs(start[j] - from.get(who(r))) < 2 && !!going[j] === Math.abs(spot(r) - from.get(who(r))) >= 1);
    }
    one("#speed").scrollIntoView({ behavior: "instant" });
    check("the switch stays in view down to the last row of every table it changes", near);
    check("and is gone at the table it doesn't", flips[0].getBoundingClientRect().bottom <= one("header").getBoundingClientRect().bottom + 1);
    check("a click there doesn't scroll the page", still);
    check(calm ? "without motion the rows are in place at once" : "each row slides from its old place to its new one", slid);
    if (!on()) flips[0].click();
    const fill = (r) => getComputedStyle(r).backgroundColor, ours = all(".metrics tr.ours"), others = all(".metrics tbody tr:not(.ours)");
    check("our rows stand out with a background, the others have none", ours.length > 20 && ours.every((r) => fill(r) === fill(ours[0]) && fill(r) !== "rgba(0, 0, 0, 0)") && others.every((r) => fill(r) === "rgba(0, 0, 0, 0)"));
    const range = document.createRange(), words = (c) => { const walk = document.createTreeWalker(c, 4), nodes = []; while (walk.nextNode()) nodes.push(walk.currentNode); return nodes; };
    const broken = all(".metrics td, .metrics th").filter((c) => c.offsetHeight).flatMap(words).flatMap((n) => [...n.data.matchAll(/[^\s-]+-?/g)].filter((m) => { range.setStart(n, m.index); range.setEnd(n, m.index + m[0].length); return range.getClientRects().length > 1; }).map((m) => " " + m[0]));
    check("no name, figure or heading breaks inside a word" + broken, !broken.length);
    check("no table is wider than the page", all(".metrics").every((t) => t.scrollWidth <= t.parentElement.clientWidth + 1 && t.getBoundingClientRect().right <= document.documentElement.clientWidth));
    check("precision and recall are out of 100% too", all(".metrics td small").length > 20 && all(".metrics td small").every((e) => /^P [\d.]+% · R [\d.]+%$/.test(plain(e))));
    const hidden = all("main > section, main section").filter((x) => { x.scrollIntoView({ behavior: "instant" }); const top = one("h2", x).getBoundingClientRect().top - (x.closest(".tests") ? flips[0] : one("header")).getBoundingClientRect().bottom; return top < 8 || top > 120; });
    check("a link to a section shows its heading under the bar" + hidden.map((x) => " " + x.id), !hidden.length);
  }
  async function shared() {
    const bar = getComputedStyle(document.documentElement, "::-webkit-scrollbar"), thumb = getComputedStyle(document.documentElement, "::-webkit-scrollbar-thumb");
    check(`the scrollbar is thin and quiet (${bar.width})`, parseFloat(bar.width) <= 12 && parseFloat(thumb.borderRadius) >= 5);
    check("the display face is for headings, the reading face for the rest", all("h1,h2,h3").every((e) => getComputedStyle(e).fontFamily.startsWith("Besley")) && all("main p:not(.line)").every((e) => getComputedStyle(e).fontFamily.includes("Atkinson")) && document.fonts.check("600 40px Besley") && document.fonts.check('18px "Atkinson Hyperlegible Next"'));
    check("everything loads from this site", performance.getEntriesByType("resource").every((e) => new URL(e.name).origin === location.origin));
    const wide = document.documentElement.clientWidth, past = document.documentElement.scrollWidth <= wide ? [] : all("body *").filter((e) => e.getBoundingClientRect().right > wide + .5);
    check("no sideways scroll" + past.slice(0, 4).map((e) => ` ${e.tagName}.${e.getAttribute("class")} ${Math.round(e.getBoundingClientRect().right - wide)}px`), !past.length && document.documentElement.scrollWidth <= wide);
    const outside = (list, box) => list.filter(seen).filter((e) => { const r = e.getBoundingClientRect(); return r.left < box.left - .5 || r.right > box.right + .5; }).map((e) => " " + e.textContent.trim().slice(0, 20));
    const off = outside(all("a:not(.skip), button"), { left: 0, right: wide }).concat(all(".window").flatMap((w) => outside(all(".card, .pill", w), w.getBoundingClientRect())));
    check("every control is on the screen and in its window" + off, !off.length);
    const words = (c) => { const range = document.createRange(); range.selectNodeContents(c); return range.getBoundingClientRect(); };
    const touching = all(".sizes tbody tr").filter((r) => [...r.cells].some((c, i) => { const a = words(c), b = r.cells[i + 1] && words(r.cells[i + 1]); return b && a.top < b.bottom && b.top < a.bottom && b.left - a.right < 8; }));
    check("no number in the model table runs into the next", !touching.length);
    check("one h1, and links inside the page resolve", all("h1").length === 1 && all('a[href^="#"]').every((a) => one(a.getAttribute("href"))));
    const rgb = (c) => c.match(/[\d.]+/g).map(Number), light = ([r, g, b]) => [r, g, b].map((v) => (v /= 255) <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4).reduce((s, v, i) => s + v * [.2126, .7152, .0722][i], 0);
    const ground = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.length < 4 || c[3] === 1) return c; } return [255, 255, 255]; };
    const faint = all("a, button").filter(seen).filter((e) => { e.focus({ preventScroll: true, focusVisible: true }); const s = getComputedStyle(e), a = light(rgb(s.outlineColor)), b = light(ground(e.parentElement)); return document.activeElement === e && (s.outlineStyle === "none" || (Math.max(a, b) + .05) / (Math.min(a, b) + .05) < 3); });
    document.activeElement.blur(); scrollTo({ top: 0, behavior: "instant" });
    check("every focus ring stands out" + faint.slice(0, 5).map((e) => " " + e.textContent.trim().slice(0, 16)), !faint.length);
    check("every button has a name that holds its words", all("button").filter((b) => !b.closest("[inert]")).every((b) => { const label = b.getAttribute("aria-label"), text = b.innerText.trim().replace(/\s+/g, " ").toLowerCase(); return label ? label.toLowerCase().includes(text) || /^\d/.test(text) : text; }));
    check("pictures have alt text", all("img").every((i) => i.hasAttribute("alt")) && (await Promise.all(all("img").map((i) => { i.loading = "eager"; return i.decode().then(() => true, () => false); }))).every(Boolean));
    check("no long dashes", !/[—–]/.test(document.body.innerText));
    if (seen(one(".menu"))) {
      one(".menu").click(); check("the menu opens", seen(one("#menu a")) && one(".menu").getAttribute("aria-expanded") === "true");
      check("and nothing behind it takes the focus", one("main").inert && one("footer").inert);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })); check("Escape closes the menu", !seen(one("#menu")) && !one("main").inert && document.activeElement === one(".menu"));
      one(".menu").blur();
    }
    for (const t of all(".metrics")) for (const body of t.tBodies) {
      const at = one("th[aria-sort]", t).cellIndex, down = one("th[aria-sort]", t).ariaSort === "descending", n = [...body.rows].slice(1).map((r) => parseFloat(r.cells[at].textContent));
      check(`${t.dataset.table} runs from best to worst`, n.length > 3 && n.every((v, i) => !i || (down ? v <= n[i - 1] : v >= n[i - 1])));
    }
  }
  addEventListener("load", async () => {
    try { await document.fonts.ready; await wait(200); await shared(); await (one(".hero") ? home() : benchmarks()); } catch (e) { results.push("FAIL crashed: " + (e.stack || e)); }
    const failed = results.filter((r) => r.startsWith("FAIL")).length;
    document.body.append(Object.assign(document.createElement("pre"), { id: "results", textContent: results.join("\n") + `\n${failed ? "SOME FAILED: " + failed : "ALL PASSED"} (${results.length})` }));
  });
})();
