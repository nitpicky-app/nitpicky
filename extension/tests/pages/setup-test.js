// Checks the setup page in a real browser with stand-ins for Chrome's extension APIs and the browser's storage.
// Open setup.html?test (tests/run-page-tests.mjs does, with and without --reduced-motion).
(() => {
  const store = { engine: "none" }, onChanged = [];
  // Scenarios after the main run (set before a reload): the desktop app present, or its status answered with no model there.
  const deskMode = sessionStorage.getItem("setup-test-desk");
  const desks = {
    present: { present: true, model: "thorough", running: "thorough", careful: false, models: [], notice: null },
    fallback: { present: true, model: "thorough", running: "standard", careful: false, models: [], notice: "The desktop app is using Standard: Thorough couldn't start." },
    notice: { present: false, notice: "The desktop app is running but has no grammar model set up." },
  };
  const get = (defaults) => (Array.isArray(defaults) ? Object.fromEntries(defaults.filter((k) => k in store).map((k) => [k, store[k]])) : typeof defaults === "string" ? (defaults in store ? { [defaults]: store[defaults] } : {}) : { ...defaults, ...store });
  globalThis.chrome = {
    runtime: { sendMessage: async (m) => (m.type === "nitpicky-machine" ? { source: "browser", machine: { cpu: "Test CPU", cores: null, threads: 8, baseMhz: null, ramGb: 16, memType: null, memMhz: null }, bench: { single: 289, multi: 906, memGbps: 21 } } : m.type === "nitpicky-status" ? { where: "browser", running: false, models: [], ...(deskMode ? { desk: desks[deskMode] } : {}) } : { error: true }), onMessage: { addListener() {} }, getURL: (p) => `/${p}` },
    storage: {
      local: {
        get: (defaults, done) => (done ? done(get(defaults)) : Promise.resolve(get(defaults))),
        set: async (values) => { Object.assign(store, values); onChanged.forEach((f) => f(Object.fromEntries(Object.entries(values).map(([k, newValue]) => [k, { newValue }])))); },
      },
      onChanged: { addListener: (f) => onChanged.push(f) },
    },
    system: { memory: { getInfo: async () => ({ capacity: 32 * 2 ** 30, availableCapacity: 16 * 2 ** 30 }) } },
  };
  // A stand-in for the browser's private storage: models/grammar and models/grammar-large hold whatever is written to them.
  const dirs = new Map();
  // The microphone, asked from the Dictation step: what getUserMedia was given, and how many streams were let go.
  const micAsked = []; let micStopped = 0;
  Object.defineProperty(navigator, "mediaDevices", { value: { getUserMedia: async (constraints) => { micAsked.push(constraints); return { getTracks: () => [{ stop: () => { micStopped += 1; } }] }; } }, configurable: true });
  const dir = (name) => {
    if (!dirs.has(name)) {
      const files = new Map();
      dirs.set(name, {
        files,
        async *keys() { yield* files.keys(); },
        async *entries() { for (const [n, size] of files) yield [n, { kind: "file", getFile: async () => ({ size }) }]; },
        // as in the browser, a file that isn't there is an error unless it is to be made
        getFileHandle: async (n, o) => {
          if (!files.has(n)) { if (!o?.create) throw new DOMException("not there", "NotFoundError"); files.set(n, 0); }
          return { getFile: async () => new Blob([new Uint8Array(files.get(n))]), createWritable: async () => ({ write: async (f) => { files.set(n, f.size ?? 0); }, close: async () => {}, abort: async () => {} }) };
        },
        getDirectoryHandle: async (sub) => dir(`${name}/${sub}`),
        removeEntry: async (n) => { files.delete(n); dirs.delete(`${name}/${n}`); },
      });
    }
    return dirs.get(name);
  };
  Object.defineProperty(navigator, "storage", { value: { getDirectory: async () => dir("") } });
  globalThis.__setupTestDirs = dirs;
  // Phase 2 (after a reload onto #help): a returning user with both models added who chose Thorough.
  const phase1 = sessionStorage.getItem("setup-test-phase1");
  if (phase1) {
    Object.assign(store, { engine: "tagger-thorough", grammarVariant: "standard" });
    for (const n of ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"]) dir("/models/grammar").files.set(n, 10);
    for (const n of ["model.onnx", "config.json", "tokenizer.json"]) dir("/models/grammar-large").files.set(n, 10);
  }

  // setup.html?test&published: the pages as they are once the models are on Hugging Face, with Download buttons. Nothing leaves the machine: fetch is a stand-in.
  if (location.search.includes("published")) {
    const results = [], asked = [], wait = (ms) => new Promise((r) => setTimeout(r, ms)), $ = (q) => document.querySelector(q);
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ": " + detail}`);
    const button = (words) => [...document.querySelectorAll("button")].find((b) => words.test(b.textContent)), status = () => $(".get-model .status")?.textContent;
    const until = async (f) => { for (let i = 0; i < 60 && !f(); i++) await wait(50); return !!f(); };
    let reply = () => new Response("", { status: 404 });
    const real = fetch;
    globalThis.fetch = async (url, o) => (String(url).startsWith("https://huggingface.co/") ? (asked.push(String(url)), reply(o)) : real(url, o));
    addEventListener("load", async () => {
      try {
        location.hash = "#step-3";
        check("Download is offered, with the folder as the other way", await until(() => button(/^Download Standard$/)) && !!button(/Choose the Standard model folder/) && /Choose the folder they are in/.test($("main").textContent), $("main").textContent);
        button(/^Download Standard$/).click();
        check("a model that isn't public yet says so", await until(() => /Standard isn't available to download yet/.test(status())), status());
        check("and links to its troubleshooting page, in another tab so the setup stays", $(".get-model .status a")?.getAttribute("href") === "#fix-download" && $(".get-model .status a")?.target === "_blank", $(".get-model .status")?.innerHTML);
        check("the file asked for is in our own repo", /^https:\/\/huggingface\.co\/nitpicky-app\/grammar-standard\/resolve\/main\//.test(asked[0]), asked[0]);
        check("Download is there again", await until(() => button(/^Download Standard$/) && !button(/^Download Standard$/).disabled));
        reply = (o) => new Response(new ReadableStream({ start(c) { c.enqueue(new Uint8Array(150e6)); o.signal.addEventListener("abort", () => c.error(o.signal.reason)); } }));
        button(/^Download Standard$/).click();
        check("the button shows how far it is, with Cancel beside it", await until(() => button(/Downloading… 15%/)) && !!button(/^Cancel$/), $(".get-model .row")?.textContent);
        check("no folder can be chosen meanwhile", button(/Choose the Standard model folder/).disabled);
        button(/^Cancel$/).click();
        check("Cancel stops it", await until(() => /was cancelled/.test(status())) && !button(/^Cancel$/), status());
        check("a cancelled one isn't a failure: no link", !$(".get-model .status a"));
        check("a stopped download leaves no files", !(dirs.get("/models/grammar")?.files.size), [...(dirs.get("/models/grammar")?.files.keys() ?? [])].join());
      } catch (e) { check("ran to the end", false, e.stack); }
      const failed = results.filter((r) => r.startsWith("FAIL")).length, pre = document.createElement("pre");
      pre.id = "results"; pre.style.display = "none";
      pre.textContent = `${results.join("\n")}\nSETUPTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
      document.body.append(pre);
    });
    return;
  }
  // setup.html?test&fix#fix-model: the troubleshooting pages. `say` is what the worker answers, by message type; every message is kept in `sent`.
  if (location.search.includes("fix")) {
    const results = [], sent = [], copied = [], wait = (ms) => new Promise((r) => setTimeout(r, ms)), $ = (q) => document.querySelector(q);
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ": " + detail}`);
    const until = async (f) => { for (let i = 0; i < 80 && !f(); i++) await wait(50); return !!f(); };
    const button = (words) => [...document.querySelectorAll("button")].find((b) => words.test(b.textContent)), at = (id) => $(`[data-check="${id}"]`)?.dataset.at, title = () => $(".fix h2")?.textContent;
    const say = { "nitpicky-status": { desk: { present: false } }, "nitpicky-desk": { present: false }, "nitpicky-try-engine": { ok: false, error: "no available backend found" }, "nitpicky-tag": { content: "She goes to school every day." }, "nitpicky-problem": true,
      "nitpicky-find-desk": [8080, 18080, 28080].map((port) => ({ port, at: port === 8080 ? "other" : "none" })) };
    chrome.runtime.sendMessage = async (m) => { sent.push(m); return say[m.type]; };
    chrome.runtime.getManifest = () => ({ version: "0.1.0" });
    let microphone = "prompt";
    Object.defineProperty(navigator, "permissions", { value: { query: async () => ({ state: microphone }) }, configurable: true });
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t) => { copied.push(t); } }, configurable: true });
    Object.assign(store, { engine: "tagger", grammarVariant: "standard", setupComplete: true });
    dir("/models/grammar").files.set("model.onnx", 10);
    const theme = new URLSearchParams(location.hash.split("?")[1]).get("theme");
    if (theme) document.documentElement.dataset.theme = theme;  // a screenshot
    addEventListener("load", async () => {
      try {
        location.hash = "#fix-model";
        check("#fix-model is its page, with Help as the current one", await until(() => title() === "The model didn't load") && $(".pages [aria-current]")?.textContent === "Help", title());
        check("its checks run at once: what is missing, by name, and the engine's own error", await until(() => at("files") === "failed" && at("engine") === "failed" && at("wasm") === "passed")
          && /config\.json, tokenizer\.json, verb-form-vocab\.txt/.test($('[data-check="files"]').textContent) && $('[data-check="engine"]').textContent.includes("no available backend found"), $(".fix")?.textContent);
        $("#trouble-copy") || button(/^Details/).click();
        await until(() => $("#trouble-copy"));
        $("#trouble-copy").click();
        check("Copy details copies the text it shows", await until(() => copied.length === 1) && copied[0] === $("#trouble-details").textContent && copied[0].startsWith("Nitpicky 0.1.0\nThe model didn't load"), copied[0]);
        $("#trouble-report").click();
        check("Report a problem opens the popup's box here, ready to type in", await until(() => document.activeElement === $("#problem")));
        $("#problem").value = "It never loads."; $("#problem").dispatchEvent(new Event("input", { bubbles: true })); await wait(20);
        $("#problem-send").click();
        check("and Send sends the same message", await until(() => sent.some((m) => m.type === "nitpicky-problem")) && JSON.stringify(sent.find((m) => m.type === "nitpicky-problem")) === '{"type":"nitpicky-problem","problem":"It never loads.","model":"standard"}', JSON.stringify(sent.at(-1)));
        [...$('[data-check="files"]').querySelectorAll("button")].find((b) => b.textContent === "Add the model").click();
        check("Add the model opens the models", await until(() => $(".get-model")) && location.hash === "#models", location.hash);
        location.hash = "#fix-nope";
        check("an unknown page is Help", await until(() => $(".help")) && !$(".fix"));
        const list = [...document.querySelectorAll(".help .fixes a")].map((a) => a.getAttribute("href")).join();
        check("Help starts with the five pages", list === "#fix-nothing,#fix-model,#fix-desktop,#fix-download,#fix-dictation", list);
        location.hash = "#fix-desktop";
        check("the desktop's page has the command to look with", await until(() => $('[data-check="ports"] code')) && $('[data-check="ports"] code').textContent.startsWith("Get-NetTCPConnection"), $(".fix")?.textContent);
        location.hash = "#fix-dictation";
        await until(() => at("allowed") === "failed");
        microphone = "granted";
        button(/^Allow the microphone$/).click();
        check("Allow the microphone asks, lets it go, and the checks run again", await until(() => at("allowed") === "passed") && micAsked.length >= 1 && micStopped === micAsked.length, `${at("allowed")} ${micAsked.length} ${micStopped}`);
        store.checkWriting = false;
        location.hash = "#fix-nothing";
        await until(() => at("on") === "failed");
        button(/^Turn on$/).click();
        check("Turn on turns checking on, and the page says so", await until(() => at("on") === "passed") && store.checkWriting === true, String(store.checkWriting));
        check("the title has the focus for a keyboard or a screen reader", document.activeElement === $(".fix h2"), document.activeElement?.outerHTML.slice(0, 80));
      } catch (e) { check("ran to the end", false, e.stack); }
      const failed = results.filter((r) => r.startsWith("FAIL")).length, pre = document.createElement("pre");
      pre.id = "results"; pre.style.display = "none";
      pre.textContent = `${results.join("\n")}\nSETUPTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
      document.body.append(pre);
    });
    return;
  }
  addEventListener("load", async () => {
    if (phase1 || deskMode) return;
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    await wait(400);
    const results = [];
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    const $ = (sel) => document.querySelector(sel);
    const $$ = (sel) => [...document.querySelectorAll(sel)];
    const text = (sel) => $(sel)?.textContent || "";
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    // Words and numbers side by side in a table keep at least 8px apart, so they never read as one: [ok, detail].
    const crowding = (table) => {
      const boxes = [], walk = document.createTreeWalker(table, NodeFilter.SHOW_TEXT);
      for (let n = walk.nextNode(); n; n = walk.nextNode()) if (n.textContent.trim()) { const r = document.createRange(); r.selectNodeContents(n); boxes.push(r.getBoundingClientRect()); }
      const gaps = boxes.flatMap((a) => boxes.filter((b) => b !== a && Math.abs(a.top - b.top) < 4 && b.left >= a.left).map((b) => b.left - a.right));
      const least = Math.min(...gaps);
      return [boxes.length >= 12 && least >= 8, `${boxes.length} pieces, closest ${Math.round(least)}px apart`];
    };
    try {
      check("Welcome is one local introduction", text("h1")==="Welcome to Nitpicky" && text(".lead").includes("this computer") && !$(".model-card"));
      check("Welcome has the two-sentence lead and the four uses, each an icon, a title and one plain line", /leaves your style alone\. It can also rewrite a sentence/.test(text(".lead")) && $$(".uses li").length === 4 && $$(".uses li b").map(e => e.textContent).join() === "Fix my writing,Rewrite on request,Dictation,Read aloud" && $$(".uses li .badge svg").length === 4 && $$(".uses li .text span").every(e => e.textContent.length > 10));
      const advance = async () => { $(".nav .next").click(); await wait(90); };
      const toggle = async use => { $(`[data-use="${use}"] input`).click(); await wait(35); };
      await advance();
      check("the second step asks about uses", text("h1")==="What will you use Nitpicky for?" && $$(".option").length===4);
      check("only writing starts checked", $$(".option .check:checked").map(el => el.closest("[data-use]").dataset.use).join()==="grammar");
      check("all cards show download and memory when used and a diagram", $$(".option").length === 4 && $$(".option").every(el=>el.textContent.includes("when used") && el.querySelector(".diagram") && el.querySelector(".cost")));
      check("Rewrite explains what runs it", /desktop app.*llama-server/.test(text('[data-use="rewrite"]')));
      check("cards have an icon and the diagram, with no description paragraph, and the description is for screen readers", $$(".option").every(el => el.querySelector(".badge svg") && el.querySelector(".diagram") && !el.querySelector(".desc") && el.querySelector(".sr")?.textContent.length > 40) && $$(".option .chip").length >= 8);
      check("the rewrite card's one chip says the desktop app, and the long sentence is in its tooltip", text('[data-use="rewrite"] .needs').includes("Uses the desktop app") && /llama-server/.test($('[data-use="rewrite"] .needs .chip').title));
      // The model chooser: only the grammar card has one here (the extension doesn't download a rewriter, dictation and the voice are one model each).
      const chooser = (use) => $(`[data-use="${use}"] .chooser`), radios = (use) => $$(`[data-use="${use}"] .chooser input[type="radio"]`);
      const openNow = (use) => !!chooser(use)?.classList.contains("open") && !chooser(use).inert;
      check("only Fix my writing has a chooser, and it is open because the card starts ticked", $$(".chooser").length === 1 && openNow("grammar") && !chooser("rewrite") && !chooser("dictation") && !chooser("read"));
      check("it lists Standard, Light and Thorough, from the catalog, with Standard recommended", radios("grammar").map(r => r.value).join() === "standard,light,thorough" && text('[data-use="grammar"] .tag') === "Recommended" && !!$('[data-use="grammar"] .row .tag')?.closest(".row").querySelector('input[value="standard"]'));
      check("each row says its download and memory, and the group is named for the card", /948 MB.*2\.9 GB when used/.test(text('[data-use="grammar"] .row')) && $('[data-use="grammar"] [role="radiogroup"]')?.getAttribute("aria-label") === "Model for Fix my writing");
      check("the page is in our font at its own size, not Chrome's 75% Segoe UI for extension pages", /^"?Nitpicky UI/.test(getComputedStyle(document.body).fontFamily) && getComputedStyle(document.body).fontSize === "14px", getComputedStyle(document.body).fontFamily + " " + getComputedStyle(document.body).fontSize);
      const gaps = () => $$('[data-use="grammar"] .row').map(r => { const [dl, mem] = [...r.querySelectorAll(".chip")]; return Math.round(mem.querySelector("svg").getBoundingClientRect().left - dl.lastElementChild.getBoundingClientRect().right); });
      const ours = gaps(); document.body.style.fontFamily = "Verdana"; const wide = gaps(); document.body.style.fontFamily = "";
      check("a row's download and memory never touch, in our font or a wider one", ours.length === 3 && [...ours, ...wide].every(g => g >= 8), `${ours} / ${wide}`);
      await wait(300);
      const mid = (el) => { const b = el.getBoundingClientRect(); return b.left + b.width / 2; }, notch = $('[data-use="grammar"] .notch'), key = $('[data-use="grammar"] .key');
      check("each model says what it is for, and a screen reader hears it with the choice", $$('[data-use="grammar"] .row').length === 3 && $$('[data-use="grammar"] .row').every(r => { const line = r.querySelector(".suits"); return line?.textContent.length > 20 && r.querySelector("input").getAttribute("aria-describedby").split(" ").includes(line.id); }), text('[data-use="grammar"] .chooser'));
      check("the open card has a notch, and the chooser's point sits inside it, centred", !!notch && !!key && Math.abs(mid(notch) - mid(key)) < 1 && key.getBoundingClientRect().top < $('[data-use="grammar"] .option').getBoundingClientRect().bottom - 4, notch && key && `${mid(notch)} ${mid(key)}`);
      check("the radios are outside the card's label, so choosing never ticks or unticks the card", radios("grammar").every(r => !r.closest("label.face")) && $(`[data-use="grammar"] .check`).checked);
      check("with the chooser open, the cost row is folded away", $('[data-use="grammar"] .costwrap').classList.contains("folded") && $('[data-use="dictation"] .costwrap') && !$('[data-use="dictation"] .costwrap').classList.contains("folded"));
      radios("grammar").find(r => r.value === "thorough").click(); await wait(35);
      check("choosing Thorough keeps the card ticked and moves the card's name, download and memory", $(`[data-use="grammar"] .check`).checked && /Thorough/.test(text('[data-use="grammar"] .model')) && text('[data-use="grammar"] .cost').includes("1.8 GB") && text('[data-use="grammar"] .cost').includes("5.3 GB"), text('[data-use="grammar"] .cost'));
      await advance();
      check("the plan lists Thorough with its size", /Thorough/.test(text(".model-row")) && /1\.8 GB/.test(text(".model-row .chip")) && text(".totals").includes("1.8 GB") && text(".totals").includes("5.3 GB"), text(".model-row") + text(".totals"));
      check("and asks for the Thorough folder, then Standard's too", /Choose the Thorough model folder/.test(text(".get-model")) && /Choose the Standard model folder too/.test(text(".get-model")));
      check("Next waits for it, and nothing is installed yet", $(".nav .next").disabled && !dirs.get("/models/grammar-large")?.files.size);
      $(".nav .back").click(); await wait(90);
      radios("grammar").find(r => r.value === "standard").click(); await wait(35);
      check("choosing Standard again goes back to the default card", /Standard/.test(text('[data-use="grammar"] .model')) && $(`[data-use="grammar"] .check`).checked);
      await toggle("grammar");
      check("unticking the card closes its chooser and takes it out of reach", !openNow("grammar") && chooser("grammar").inert);
      await wait(300);
      check("unticked, the card shows its cost row again, and open the chooser's rows carry the numbers instead", !$('[data-use="grammar"] .costwrap').classList.contains("folded") && !$('[data-use="rewrite"] .costwrap').classList.contains("folded") && text('[data-use="grammar"] .cost').includes("948 MB"));
      check("closed, it is hidden and takes no height", getComputedStyle(chooser("grammar")).visibility === "hidden" && chooser("grammar").getBoundingClientRect().height < 1, getComputedStyle(chooser("grammar")).visibility);
      await toggle("grammar");
      check("ticking it again opens the chooser with the same choice", openNow("grammar") && radios("grammar").find(r => r.value === "standard").checked);
      await toggle("grammar");
      check("no pick blocks Next", $(".nav .next").disabled);
      await toggle("dictation"); await toggle("read"); await advance();
      check("several picks get only those models", $$(".model-row").map(el=>el.dataset.use).join()==="dictation,read" && !$(".model-card"));
      const d = NitpickyDictationRoute.MODELS[0], v = NitpickyCatalog.READER;
      check("catalog totals match the two picks", text(".totals").includes((d.downloadMb+Math.round(v.downloadGb*1000))+" MB") && text(".totals").includes((d.memoryGb+v.memoryGb).toFixed(1)+" GB") && text(".totals").includes("when used"));
      check("no unasked-for microphone or grammar install", micAsked.length===0 && !store.grammarVariant && !store.readAloud);
      $(".nav .back").click(); await wait(90);
      await toggle("dictation"); await toggle("read"); await toggle("grammar"); await advance();
      check("writing alone offers only the default model", $$(".model-row").length===1 && text(".model-row").includes("Standard") && !/Thorough|12B/.test(text("main")) && !$(".model-card"));
      location.hash = "#help"; await wait(110);
      // The hero: the three proof numbers and the small print, the swashes sweeping in once.
      const hero = text(".hero");
      check("the hero shows the benchmark numbers", ["72.1", "72.8", "53.5", "39.4"].every((n) => hero.includes(n)), hero.slice(0, 200));
      check("and names no commercial tool", !/Grammarly/.test(document.body.textContent));
      check("with the small print", hero.includes("higher is better") && hero.includes("paper reports higher numbers"));
      check("style kept is compared with GECToR too", /4 in 100[\s\S]*12 in 100 for GECToR-2024/.test(hero), hero);
      check("no tagline above the heading, and no Help link at the bottom", !hero.includes("Free. Private. Open source.") && !document.querySelector("footer a[href='#help']"));
      const swash = $(".hero .swash i");
      check(reduced ? "the swashes don't move under reduced motion" : "the swashes sweep in", !!swash && getComputedStyle(swash).animationName === (reduced ? "none" : "sweep"), swash ? getComputedStyle(swash).animationName : "missing");
      location.hash = "#models"; await wait(110);
      const cards = $$(".model-card");
      check("three model cards", cards.length === 3 && cards.map((c) => c.dataset.model).join() === "standard,light,thorough");
      check("Standard is selected", $(".model-card[data-model='standard'] .pick")?.getAttribute("aria-checked") === "true");
      await new Promise((resolve) => setTimeout(resolve, 100));  // the machine's details arrive
      check("each card says its speed for this computer", text(".model-card[data-model='standard'] .here") === "About 0.14 s a sentence (estimate for this computer)" && text(".model-card[data-model='thorough'] .here").includes("estimate for this computer"), text(".model-card[data-model='standard'] .here"));
      check("and a line compares this computer with ours, with Test again", text("#speed-compare") === "Your computer: Test CPU, 8 threads, 16 GB. Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H. Speed test: 1× ours (compute), 1× (memory)." && $$(".speed-note button").some((b) => b.textContent.includes("Test again")), text("#speed-compare"));
      const action = () => text(".get-model .primary-action");
      check("the main button names the selected model", action().includes("Standard"), action());
      $(".model-card[data-model='light'] .pick").click();
      await wait(30);
      check("choosing another card moves the selection and the button", $(".model-card[data-model='light'] .pick").getAttribute("aria-checked") === "true" && action().includes("Light"), action());
      check("no button sits inside a card's radio", !!$(".pick[role='radio']") && !$("[role='radio'] button"));
      check("an untested meter says so without claiming a value", $$(".meter").every((m) => m.getAttribute("role") === "meter" ? m.hasAttribute("aria-valuenow") : m.getAttribute("aria-label").includes("not tested")));
      check("Settings has a main heading", $$("h1").map((h) => h.textContent).join() === "Settings", $$("h1").map((h) => h.textContent).join());
      check("Light shows its scores too", !text(".model-card[data-model='light']").includes("not tested") && text(".model-card[data-model='light']").includes("51.8"));
      check("each card says what it suits and what it costs", cards.every((c) => c.querySelector(".suits")?.textContent.length > 20 && c.querySelectorAll(".cost > div").length === 3));
      const std = $(".model-card[data-model='standard']");
      check("accuracy is in plain words with the technical terms", ["Finds mistakes", "recall", "Its fixes are right", "precision", "Overall", "F0.5", "Style kept", "voice", "33.9%", "62.6%", "53.5", "96.0%"].every((w) => std.textContent.includes(w)), std.textContent.slice(0, 300));
      const more = std.querySelector("button[aria-expanded]");
      check("More performance starts closed", more?.getAttribute("aria-expanded") === "false");
      const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
      more?.dispatchEvent(enter);
      await wait(30);
      check("Enter on More performance is its own, and doesn't choose the card", !enter.defaultPrevented && $(".model-card[data-model='light'] .pick").getAttribute("aria-checked") === "true");
      more?.click();
      await wait(30);
      const table = std.querySelector(".more-table")?.textContent || "";
      check("and opens to GMEG and BEA-2019", more?.getAttribute("aria-expanded") === "true" && ["GMEG", "90.0", "69.1", "BEA-2019", "79.4", "72.1"].every((w) => table.includes(w)), table);
      check("the numbers in it don't crowd each other", ...crowding(std.querySelector(".more-table")));
      check("opening it doesn't change the selection", $(".model-card[data-model='light'] .pick").getAttribute("aria-checked") === "true");
      std.querySelector('.pick').focus();
      std.querySelector('.pick').dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      await wait(30);
      check("Enter on a focused card selects it", std.querySelector('.pick').getAttribute("aria-checked") === "true" && action().includes("Standard"));
      location.hash = "#step-3"; await wait(110);
      check("Next waits for a model and says why", $(".nav .next").disabled && text(".nav .hint").includes("skip"));
      $(".nav .skip").click();
      await wait(60);
      check("Skip moves on without a model", location.hash === "#step-4" && !!$(".try-it"));
      check("with no model there is nothing to try: the step says to add one, with a link back", !$("#practice") && text(".try-it .note").includes("Add a grammar model first") && $(".try-it .note a")?.getAttribute("href") === "#step-3", text(".try-it"));
      check("and no sample checks are left", !globalThis.NitpickyTestRules && NitpickyEngine.check("I definately want to go.").length === 0 && NitpickyEngine.status() === "nomodel", String(NitpickyEngine.status()));
      $(".nav .back").click();
      await wait(600);
      check("Back returns to the model step", location.hash === "#step-3" && !!$(".get-model"));

      // A folder without the model says which files are missing.
      const input = $(".get-model input[type='file']");
      const partial = new DataTransfer();
      partial.items.add(new File(["x"], "config.json"));
      input.files = partial.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await wait(200);
      check("a folder without the model names what's missing", text(".get-model .status").includes("model.onnx") && !text(".get-model .status").startsWith("Added. Nitpicky can use it"), text(".get-model .status"));
      // Choosing the model folder copies the files, ticks the step and switches the engine to the grammar model.
      const dt = new DataTransfer();
      for (const name of ["model.fp16.onnx", "model.int8.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt", "head-soundalike.json", "spelling.json", "easy.fp16.onnx"]) dt.items.add(new File(["x".repeat(10)], name));
      input.files = dt.files;
      input.dispatchEvent(new Event("change", { bubbles: true }));
      await wait(200);
      const grammar = dirs.get("/models/grammar")?.files || new Map();
      check("the folder's files are copied, fp16 for Standard", ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt", "easy.onnx"].every((n) => grammar.has(n)), [...grammar.keys()].join());
      check("the chosen model is marked Added and Next opens", text(".model-row").includes("Added") && !$(".nav .next").disabled);
      location.hash = "#models"; await wait(110);

      check("the engine is the grammar model", store.engine === "tagger", String(store.engine));
      check("the installed files are listed under Advanced", text(".advanced").includes("model.onnx"));

      location.hash = "#step-3"; await wait(110);

      $(".nav .next").click();
      await wait(60);
      check("Next goes to Try it", location.hash === "#step-4" && !!$(".try-it"));
      check("and with a model the practice box is there, with no note", !!$("#practice") && !$(".try-it .note"));
      check("only writing has a practice box", document.querySelectorAll(".trial").length === 1 && !store.dictation.on && !store.rewriteEnabled && !store.readAloud);
      location.hash = "#preferences"; await wait(110);
      for (const key of ["wordLookup", "citations", "readAloud"]) check(`${key} is off until chosen`, !$(`.extras input[name='${key}']`)?.checked);
      $(".extras input[name='wordLookup']").click();
      await wait(30);
      check("choosing an extra saves it", store.wordLookup === true);
      check("each extra says what it sends or keeps", $$(".extras .rows small").length >= 3 && $$(".extras .rows small").every((s) => /Wiktionary|Crossref|computer|server/.test(s.textContent)));
      // The spelling dialect shows what was picked (the browser's language: en-US here, so US, saved with its note) and changes in one click
      const pressed = () => $$("#dialect-group .seg button[aria-pressed='true']").map((b) => b.id).join();
      check("the setup shows the dialect picked from the browser language, US here, and saved it", pressed() === "dialect-us" && store.dialect === "us", `${pressed()} ${store.dialect}`);
      check("with the note that says where it came from", /Picked from your language settings/.test(text("#dialect-note")), text("#dialect-note"));
      $("#dialect-uk").click();
      await wait(30);
      check("one click changes it to UK, and saves it", pressed() === "dialect-uk" && store.dialect === "uk", `${pressed()} ${store.dialect}`);
      check("naming the four dialects and no 'any'", $$("#dialect-group .seg button").map((b) => b.textContent).join() === "US,UK,Canada,Australia");
      location.hash = "#dictation"; await wait(110);
      // The Dictation step: the switch, the microphone asked once, the speech model's folder, the practice box.
      check("Settings opens Dictation, with its switch off", location.hash === "#dictation" && !!$(".dictation-step") && !$("#dictation-on").checked && !store.dictation.on);
      $("#dictation-on").click(); await wait(30);
      check("turning it on saves it, in the shape the extension reads", JSON.stringify(store.dictation) === JSON.stringify({ on: true, level: "b", live: "bar", model: "cohere-nano", mic: "default" }) || (store.dictation?.on === true && store.dictation.level === "b"), JSON.stringify(store.dictation));
      const allowButton = () => $$(".dictation-step button").find((b) => /microphone/i.test(b.textContent));
      check("the microphone is not asked for until the button", micAsked.length === 0 && allowButton().textContent === "Allow the microphone");
      allowButton().click(); await wait(60);
      check("the Dictation step asks for the mic once, and lets the stream go", micAsked.length === 1 && micAsked[0].audio === true && micStopped === 1, `${micAsked.length} ${micStopped}`);
      check("then says it is allowed, and the button can't ask again", allowButton().textContent === "Microphone allowed" && allowButton().disabled);
      allowButton().click(); await wait(30);
      check("a second click asks nothing", micAsked.length === 1);
      const speechFiles = () => dirs.get("/models/speech/cohere-nano")?.files || new Map();
      check("the speech model isn't added yet, and the step says so", !speechFiles().size && /huggingface\.co\/nitpicky-app/.test(text(".dictation-step")));
      const folder = $(".dictation-step input[type=file]");
      const wanted = ["encoder.int8.onnx", "decoder.int8.onnx", "vocab.txt"].map((n) => new File([new Uint8Array(4)], n));
      Object.defineProperty(folder, "files", { value: wanted, configurable: true });
      folder.dispatchEvent(new Event("change", { bubbles: true })); await wait(100);
      check("choosing the model folder copies the three files into the speech slot", [...speechFiles().keys()].sort().join() === "decoder.int8.onnx,encoder.int8.onnx,vocab.txt", [...speechFiles().keys()].join());
      check("and says it can be used", /Added\. Dictation can use it now/.test(text("#dictation-status")), text("#dictation-status"));
      check("the practice box is there, with the privacy line", !!$("#dictation-practice") && text(".dictation-step").includes("your voice is never sent or saved"));
      location.hash = "#step-4"; await wait(110);
      check("Try it has Finish and no Skip", text(".nav .next").includes("Finish") && !$(".nav .skip"));
      await advance();
      check("pinning and shortcuts are on Done", store.setupComplete && /pin/i.test(text(".finish")) && text(".finish").includes("Alt+J"));
      check("finishing says Nitpicky is ready", text(".finish").includes("Nitpicky is ready"), text(".finish") + location.hash);
      // Thorough end to end, with Standard's files already there: its folder fills its own slot, and only then is the engine the Thorough one.
      const standardFiles = [...(dirs.get("/models/grammar")?.files.keys() ?? [])].join();
      location.hash = "#step-2"; await wait(110);
      radios("grammar").find(r => r.value === "thorough").click(); await wait(35);
      location.hash = "#step-3"; await wait(110);
      check("with Thorough chosen and not added, the row waits and offers only Thorough's folder", /Thorough/.test(text(".model-row")) && !text(".model-row").includes("Added") && $(".nav .next").disabled && $$(".get-model input[type='file']").length === 1);
      const large = $(".get-model input[type='file']"), largeFiles = new DataTransfer();
      for (const name of ["model.fp16.onnx", "config.json", "tokenizer.json"]) largeFiles.items.add(new File(["x".repeat(10)], name));
      large.files = largeFiles.files;
      large.dispatchEvent(new Event("change", { bubbles: true })); await wait(200);
      check("Thorough's files go to its own slot and leave Standard's alone", [...(dirs.get("/models/grammar-large")?.files.keys() ?? [])].sort().join() === "config.json,model.onnx,tokenizer.json" && [...(dirs.get("/models/grammar")?.files.keys() ?? [])].join() === standardFiles);
      check("the engine is the Thorough one, the row is Added and Next opens", store.engine === "tagger-thorough" && text(".model-row").includes("Added") && !$(".nav .next").disabled, String(store.engine));
      location.hash = "#help";
      await wait(60);
      const help = text(".help");
      await chrome.storage.local.set({ theme: "dark" });
      await wait(30);
      const darkTheme = document.documentElement.dataset.theme;
      await chrome.storage.local.set({ theme: "site" });
      await wait(30);
      check("the Theme setting reaches this page: Dark sets it, Match the site follows the system", darkTheme === "dark" && document.documentElement.dataset.theme === undefined, `${darkTheme} ${document.documentElement.dataset.theme}`);
      check("Help is its own view and covers the features", ["checking", "suggestions", "Rewriting", "Word lookup", "Read aloud", "privacy"].every((w) => help.includes(w)), help.slice(0, 200));
      check("Your privacy carries the dictation line", help.includes("Dictation runs on your computer; your voice is never sent or saved."), help.match(/Your privacy[^]{0,300}/)?.[0]);
      check("every control can be reached by keyboard", $$("button, input, [role='radio'], a[href]").every((el) => el.tabIndex >= 0 || el.disabled || el.closest("[inert]")));
    } catch (error) {
      check("the test ran to the end", false, error.stack);
    }
    // Phase 2 runs after a reload onto #help, as a returning user opening Help from the popup.
    sessionStorage.setItem("setup-test-phase1", JSON.stringify(results));
    location.reload();
  });

  addEventListener("load", async () => {
    if (!phase1) return;
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    await wait(400);
    sessionStorage.removeItem("setup-test-phase1");
    const results = JSON.parse(phase1);
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    check("opening Help keeps the engine you chose (Thorough)", store.engine === "tagger-thorough" && location.hash === "#help", `${store.engine} ${location.hash}`);
    location.hash = "#models"; await wait(110);
    check("the models page opens on the model in use, and names it", document.querySelector(".model-card.selected")?.dataset.model === "thorough" && document.querySelector(".get-model .intro").textContent.includes("Thorough is in use now."), document.querySelector(".model-card.selected")?.dataset.model);
    location.hash = "#help"; await wait(60);
    // Then the desktop scenarios, each a reload with the status stubbed differently.
    sessionStorage.setItem("setup-test-results", JSON.stringify(results));
    sessionStorage.setItem("setup-test-desk", "present");
    location.hash = "#step-3";
    location.reload();
  });

  addEventListener("load", async () => {
    if (!deskMode) return;
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    await wait(400);
    const results = JSON.parse(sessionStorage.getItem("setup-test-results"));
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    const $ = (sel) => document.querySelector(sel);
    const text = (sel) => $(sel)?.textContent || "";
    try {
      if (deskMode === "present") {
        const t = text(".get-model");
        check("with the desktop app, Get the models says it provides the models, named", t.includes("The desktop app is providing your models (Thorough). Nothing to add here."), t.slice(0, 200));
        check("and where to change the model", t.includes("Change the model in the popup or in the desktop app's settings."));
        check("no folder buttons or model cards", !$(".get-model input[type='file']") && !$(".get-model .primary-action") && !$(".model-card"));
        check("Next is enabled without a model", !$(".nav .next").disabled && !text(".nav .hint").includes("Choose a model folder"), text(".nav .hint"));
        check("the step is ticked", $(".dots .on")?.getAttribute("aria-current") === "step" && !!$(".model-row"));
        $(".nav .next").click(); await wait(60);
        check("with the desktop app's model the practice box is there, with a name for screen readers and no note", !!$("#practice")?.getAttribute("aria-label") && !$(".try-it .note"), text(".try-it .note"));
        $(".nav .next").click(); await wait(80);
        check("Finish says Nitpicky is ready", location.hash === "#done" && text(".finish").includes("Nitpicky is ready"), text(".finish"));
        sessionStorage.setItem("setup-test-desk", "fallback");
        sessionStorage.setItem("setup-test-results", JSON.stringify(results));
        location.hash = "#step-3";
        location.reload();
        return;
      }
      if (deskMode === "fallback") {
        const t = text(".get-model");
        check("with the desktop on a fallback model, Get the models names it and shows the notice", t.includes("providing your models (Standard)") && t.includes("The desktop app is using Standard: Thorough couldn't start."), t.slice(0, 200));
        check("and Next is enabled", !$(".nav .next").disabled);
        sessionStorage.setItem("setup-test-desk", "notice");
        sessionStorage.setItem("setup-test-results", JSON.stringify(results));
        location.reload();
        return;
      }
      const t = text(".get-model");
      check("when the desktop answered with no model, its notice shows above the usual folder choice", t.includes("The desktop app is running but has no grammar model set up.")
        && !!$(".get-model input[type='file']") && !!($(".get-model .notice")?.compareDocumentPosition($(".get-model input")) & Node.DOCUMENT_POSITION_FOLLOWING), t.slice(0, 200));
      check("and Next still waits for a model", $(".nav .next").disabled);
    } catch (error) {
      check("the desktop scenario ran to the end", false, error.stack);
    }
    sessionStorage.removeItem("setup-test-desk");
    sessionStorage.removeItem("setup-test-results");
    const failed = results.filter((r) => r.startsWith("FAIL")).length;
    const pre = document.createElement("pre");
    pre.id = "results";
    pre.textContent = `${results.join("\n")}\nSETUPTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
    pre.style.display = "none";
    document.body.append(pre);
  });
})();
