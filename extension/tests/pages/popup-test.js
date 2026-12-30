// Checks the popup in a real browser with a stand-in for Chrome's extension APIs. Open popup.html?test.
(() => {
  // Phases, each a fresh load of the popup with its own stand-ins (sessionStorage carries the results across reloads):
  // "page" is the main run; "oldtab" a popupTab saved by the old five-tab popup.
  // "nopage": a page the content script can't reach; "clean": a text box with nothing to fix; "none": no model yet, as after installing;
  // "nomodel": the grammar model chosen but not added.
  // "checking": the model hasn't read the text yet.
  // "desktop": the desktop app answered the last sentence check, so Home says the desktop app's model is checking.
  // "careful": the desktop runs its 12B, and an old desktopCareful is still stored: no careful toggle (the desktop's model decides).
  // The desktop's status (nitpicky-status's desk) stubbed, with no browser model:
  // "deskpresent": the desktop on Standard (its Thorough unusable): its line, its four cards, a pick saved through it, a refusal;
  // "deskfallback": Thorough saved but Standard running, so its notice; "desknomodel": it answers but has no model to run;
  // "deskstart": no desktop: Start the desktop app opens the start page in a tab of its own (start-test.js checks that page);
  // "deskold": an older desktop (no status route) answered the last sentence: no Start button.
  // Settings > Your words and Ignored suggestions (MemoryList.svelte), with three stored words and two dismissals.
  // No dialect stored and a British browser language: Settings > Spelling shows UK once, with a one-click change.
  // Settings > Keyboard (the accept shortcut: record, refuse, reset) and Sites > Boxes turned off (search, Check again).
  // Settings > Customize rules (RulesList.svelte), with two stored overrides and one for a rule that no longer exists.
  // Speed for this computer, from stand-in machine details: "speed" (no desktop, the browser's details), "speeddesk"
  // (the desktop present and giving its own details: "from the desktop app"), "speedfox" (no desktop, no chrome.system.cpu and no test: no name, no clock, no memory type, so no estimate).
  // Opt-in sharing, "feedback": Settings > Share suggestions (off by default, what it says), and the list of what was sent (two stored reports, newest first, Clear list).
  // Dictation (Tools > Dictation, DictationSection.svelte): "dictation" with no desktop and no rewriter, the speech model added; "deskdictation" with the desktop's own dictation on.
  const PHASES = ["page", "oldtab", "nopage", "clean", "checking", "offline", "none", "nomodel", "desktop", "careful", "deskpresent", "deskfallback", "desknomodel", "deskown", "deskdeberta", "deskstart", "deskold", "rules", "memory", "dialect", "keys", "feedback", "speed", "speeddesk", "speedfox", "dictation", "deskdictation", "update", "updatestore"];
  const phase = sessionStorage.getItem("popup-test-phase") || "page";
  const deskPhase = (phase.startsWith("desk") && phase !== "desktop") || phase === "speeddesk";
  if (sessionStorage.getItem("popup-test-phase") === "dialect") Object.defineProperty(navigator, "language", { value: "en-GB", configurable: true });
  const store = { engine: phase === "none" || deskPhase ? "none" : "tagger", grammarVariant: "standard", ...(phase === "oldtab" ? { popupTab: "general" } : {}), ...(phase === "careful" ? { desktopCareful: true } : {}),
    ...(phase === "keys" ? { neverBoxes: [{ site: "example.com", kind: "id", value: "plain" }, { site: "example.com", kind: "path", value: "body > div > textarea:nth-child(2)", unstable: true }] } : {}),
    ...(phase === "rules" ? { rules: { "removed-long-ago": false, "lower-guard": false, "oxford-comma": true } } : {}),
    ...(phase === "feedback" ? { sentReports: [{ sentence: "I seen [number] dogs.", original: "seen", suggestion: "saw", outcome: "accepted", rule: "verb-form", model: "standard", source: "extension", version: "0.2.0", at: 9 }, { sentence: "Their is a cat.", original: "Their is", suggestion: "There is", outcome: "rejected", model: "light", source: "extension", version: "0.2.0", at: 9 }] } : {}),
    ...(phase === "memory" ? { dictionary: ["alpha", "kubernetes", "zed"], ignored: [{ key: "a".repeat(40), original: "their is", replacement: "there is", context: "but their is a problem.", at: 5 }, { key: "b".repeat(40), original: "teh", replacement: "the", context: "saw teh cat on", at: 6 }] } : {}) };
  let reviewReply = { opened: true }, sentReview = null, closed = false;
  // "A new version is out": "update" is a copy from a file, "updatestore" one a store installed (the store updates it). As after the release (release.ts).
  const updateAsked = [];
  if (phase.startsWith("update")) {
    history.replaceState(null, "", location.href.replace("?test", "?test&published"));
    localStorage.removeItem("nitpicky-update");
    const realFetch = window.fetch;
    window.fetch = async (url, ...rest) => (String(url).includes("version.json") ? (updateAsked.push(url), { ok: true, json: async () => ({ extension: "9.0.0", desktop: "0.0.1" }) }) : realFetch(url, ...rest));
  }
  window.close = () => { closed = true; };
  // Every hero state the page ever shows, from before the popup mounts: it must never flash a wrong one while loading.
  const heroStates = [];
  new MutationObserver(() => { const s = document.querySelector(".hero")?.dataset.state; if (s && heroStates.at(-1) !== s) heroStates.push(s); })
    .observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-state"] });
  let sentVoice = null;
  const messageListeners = [];  // what the page listens for from the extension (the voice's progress)
  const DESK_WHY = "model.onnx isn't in the Thorough model's folder";  // the desktop's status names no paths
  const deskModels = ["light", "standard", "thorough", "12b"].map((id) => ({ id, usable: id !== "thorough", why: id === "thorough" ? DESK_WHY : null }));
  const DESK = (model = "standard", running = model, notice = null) => ({ present: true, model, running, careful: false, models: deskModels, notice });
  const desks = { deskpresent: DESK(), deskdictation: { ...DESK(), dictation: { on: true, model: "Parakeet TDT v3" } }, speeddesk: DESK(), deskfallback: DESK("thorough", "standard", "The desktop app is using Standard: Thorough couldn't start."),
    desknomodel: { present: false, model: "standard", running: null, careful: false, models: deskModels, notice: "The desktop app is running but has no grammar model set up." } };
  desks.deskown = { ...DESK("own"), careful: true, models: [...deskModels, { id: "own", usable: true, why: null }], ownGrammar: "Gemma <b>4</b> E4B", ownRewriter: "Qwen3.5-4B" };
  desks.deskdeberta = { ...DESK("deberta-large"), models: [...deskModels, { id: "deberta-large", usable: true, why: null }] };
  const replies = { "nitpicky-status": { running: true, models: [], desk: desks[phase] || { present: false }, ...(phase === "desktop" || phase === "deskold" ? { desktop: true } : {}), ...(phase === "careful" ? { desktop: true, desk: { present: true, model: "12b", running: "12b", careful: true, models: [], notice: null } } : {}) } };
  // The machine as the background reports it (background.js machineInfo): half our threads, so half our speed by the hardware alone.
  const ours = { cpu: "Intel Core i5-8250U", cores: 4, threads: 8, baseMhz: 2900, ramGb: 8, memType: "DDR4", memMhz: 2400 };
  const machines = { dictation: { source: "browser", machine: { cpu: "Test CPU", cores: null, threads: 8, baseMhz: null, ramGb: 16, memType: null, memMhz: null }, bench: { single: 289, multi: 906, memGbps: 21 } }, speed: { source: "browser", machine: { cpu: "Test CPU", cores: null, threads: 8, baseMhz: null, ramGb: 16, memType: null, memMhz: null }, bench: { single: 289, multi: 906, memGbps: 21 } },
    speeddesk: { source: "desktop", machine: ours, bench: null },
    speedfox: { source: "browser", machine: { cpu: null, cores: null, threads: 8, baseMhz: null, ramGb: 16, memType: null, memMhz: null }, bench: null } };
  // "Report a problem" (lib/ui/ReportProblem.svelte): what the popup asked the background to send, and its answer.
  const problems = [];
  let problemReply = true;
  let answerStatus;
  const pendingStatus = phase === "deskpresent" && !location.hash ? new Promise((resolve) => { answerStatus = resolve; }) : null;
  const machineAsked = [];
  // nitpicky-desk-model's answer waits for the test (deskReply), as the desktop's restart does.
  const deskAsked = [];
  let deskReply = null;
  // The extension's private storage: the grammar slot holds a model; the thorough slot is empty.
  const slot = (names) => ({ async *entries() { for (const n of names) yield [n, { kind: "file", getFile: async () => ({ size: 1000 }) }]; } });
  const slots = { grammar: slot(["none", "nomodel"].includes(phase) ? [] : ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"]), "grammar-large": slot([]), speech: { getDirectoryHandle: async () => slot(phase === "dictation" ? ["encoder.int8.onnx", "decoder.int8.onnx", "vocab.txt"] : []) } };
  if (phase === "dictation") Object.defineProperty(navigator, "mediaDevices", { value: { enumerateDevices: async () => [{ kind: "audioinput", deviceId: "default", label: "Default - Built-in" }, { kind: "audioinput", deviceId: "mic-2", label: "USB headset" }, { kind: "videoinput", deviceId: "cam", label: "Camera" }] }, configurable: true });
  Object.defineProperty(navigator, "storage", { value: { getDirectory: async () => ({ getDirectoryHandle: async () => ({ getDirectoryHandle: async (n) => slots[n] }) }) } });
  globalThis.chrome = {
    tabs: { query: async () => [{ id: 7, url: phase === "nopage" ? "chrome://extensions/" : "https://example.com/" }], sendMessage: async (id, m) => {
      if (phase === "nopage") throw new Error("Could not establish connection. Receiving end does not exist.");
      if (m.type === "nitpicky-counts") return phase === "clean" ? { fixes: 0, suggestions: 0, words: 5, status: null } : phase === "checking" || phase === "offline" ? { fixes: 0, suggestions: 0, words: 5, status: phase } : { fixes: 3, suggestions: 1, words: 812, status: null };
      if (m.type === "nitpicky-review") { sentReview = [id, m]; return reviewReply; }
    }, create: () => {} },
    storage: { local: { get: async (defaults) => ({ ...defaults, ...store }), set: async (values) => Object.assign(store, values) } },
    runtime: { sendMessage: async (message) => {
      if (message.type === "nitpicky-status" && pendingStatus) await pendingStatus;
      if (message.type === "nitpicky-voice") sentVoice = message;
      if (message.type === "nitpicky-problem") { problems.push(message); return problemReply; }
      if (message.type === "nitpicky-machine") { machineAsked.push(message); return machines[phase] ?? { source: "browser", machine: null, bench: null }; }
      if (message.type === "nitpicky-desk-model") { deskAsked.push(message); return new Promise((resolve) => { deskReply = resolve; }); }
      return replies[message.type];
    }, getManifest: () => ({ version: "0.2.0" }), onMessage: { addListener(listener) { messageListeners.push(listener); } } },
    management: { getSelf: async () => ({ installType: phase === "updatestore" ? "normal" : "development" }) },
    system: { memory: { getInfo: async () => ({ capacity: 32 * 2 ** 30, availableCapacity: 8 * 2 ** 30 }) } },
  };

  addEventListener("load", async () => {
    await new Promise((resolve) => setTimeout(resolve, 100));
    // popup.html?test#shot=<tab>: that tab, as the screenshots show it (tests/spacing-shots.mjs); no tests run.
    const shotTab = location.hash.startsWith("#shot=") ? location.hash.slice(6) : null;
    if (shotTab) {
      document.querySelector(`[data-tab="${shotTab}"]`)?.click();
      await new Promise((resolve) => setTimeout(resolve, 600));
      document.body.dataset.ready = "1";
      return;
    }
    const results = [];
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    try {
    const tabOf = (name) => document.querySelector(`[data-tab="${name}"]`), panelOf = (name) => document.getElementById(`panel-${name}`);
    const tick = () => new Promise((resolve) => setTimeout(resolve, 20));  // Svelte updates the page just after an interaction
    // Settings is a list of pages, as the desktop app's: open one by its row (the tab first, which shows the list).
    const openPage = async (id) => { tabOf("settings").click(); await tick(); await new Promise((r) => setTimeout(r, 30)); document.getElementById(`open-${id}`).click(); await tick(); await new Promise((r) => setTimeout(r, 60)); };
    const titleFocused = () => document.activeElement?.tagName === "H1";
    const hero = () => document.querySelector(".hero"), heroState = () => hero()?.dataset.state, heroText = () => hero()?.textContent.replace(/\s+/g, " ") || "";
    if (phase === "oldtab") {
      check("a tab saved by the old popup opens Home", !panelOf("home").hidden && tabOf("home").getAttribute("aria-selected") === "true");
      throw "done";
    }
    if (phase === "nopage") {
      check("on a page it can't reach, Home asks for a text box, without an error", heroState() === "nofield" && heroText().includes("Click into a text box on this page"), heroText());
      check("and a browser page can't be paused, nor named as a site", !document.getElementById("pause-here") && document.querySelector(".site")?.textContent.trim() === "This page", document.querySelector(".site")?.textContent);
      throw "done";
    }
    if (phase === "clean") {
      check("nothing to fix reads Looks good, with Review all off", heroState() === "counts" && heroText().includes("Looks good") && document.getElementById("review").disabled, heroText());
      throw "done";
    }
    if (phase === "offline") {
      const link = document.getElementById("fix-model");
      check("a model that isn't there: Home says so, with a link to find out why", heroText().includes("Model offline") && link?.textContent.trim() === "Troubleshoot" && link.getAttribute("href") === "setup.html#fix-model" && link.target === "_blank", heroText());
      check("and no Review all, which has nothing to show", !document.getElementById("review"));
      throw "done";
    }
    if (phase === "checking") {
      check("while the model is still reading, Home doesn't claim Looks good", heroText().includes("Checking") && !heroText().includes("Looks good"), heroText());
      throw "done";
    }
    if (phase === "careful") {
      tabOf("settings").click(); await tick();
      check("no careful toggle, even with the desktop on its 12B and an old setting stored", !document.getElementById("desktopCareful") && !document.body.textContent.includes("Careful check"));
      throw "done";
    }
    if (phase === "desktop") {
      tabOf("settings").click(); await tick();
      check("no careful toggle", !document.getElementById("desktopCareful"));
      tabOf("home").click(); await tick();
      check("when the desktop app answered lately, Home says the desktop app's model is checking", document.getElementById("desktop-line")?.textContent === "Checking with the desktop app (its grammar model)" && heroState() === "counts", document.getElementById("desktop-line")?.textContent);
      throw "done";
    }
    const deskLine = () => document.getElementById("desk-line")?.textContent.replace(/\s+/g, " ").trim() || "", startButton = () => document.getElementById("start-desktop");
    if (phase === "rules") {
      const catalog = await (await fetch("rules.json")).json(), wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
      const sets = () => [...new Set(Object.keys(store.rules || {}))].sort().join();
      await openPage("yours");
      check("Settings > Your words has a Customize rules row, and the list is closed", document.getElementById("open-rules")?.textContent.includes("Customize rules") && !document.getElementById("rules-back"));
      document.getElementById("open-rules").click(); await tick(); await wait(150);
      check("it opens the list, and focus moves to its title", !!document.getElementById("rules-back") && titleFocused(), document.activeElement?.outerHTML);
      const rows = () => [...document.querySelectorAll(".rule")], row = (id) => document.querySelector(`.rule[data-id="${id}"]`);
      const groups = () => [...document.querySelectorAll(".rule-group")], text = (el) => el?.textContent.replace(/\s+/g, " ").trim();
      check("three groups, in order, with plain titles", groups().map((g) => g.querySelector("h3").textContent.trim()).join("|") === "Checks|Extra fixes|Keeps your voice", groups().map((g) => g.querySelector("h3")?.textContent).join("|"));
      const main = catalog.filter((r) => r.main).map((r) => r.id), more = () => document.getElementById("rules-all");
      check("the list opens with the 19 rules about how someone writes", main.length === 19 && rows().map((r) => r.dataset.id).join() === main.join(), rows().map((r) => r.dataset.id).join());
      check("Show all says how many there are", text(more()) === `Show all ${catalog.length} rules` && more().getAttribute("aria-expanded") === "false", text(more()));
      more().click(); await tick();
      check("every rule of rules.json is listed once, in the file's order, in its group", rows().map((r) => r.dataset.id).join() === catalog.map((r) => r.id).join()
        && catalog.every((r) => row(r.id).closest(".rule-group").dataset.group === r.group), `${rows().length} of ${catalog.length}`);
      const bad = [];
      for (const r of catalog) {
        const el = row(r.id), box = el.querySelector("input.switch"), leaves = r.example.on === r.example.text;
        const example = leaves ? `Leaves alone: ${r.example.text}` : `${r.example.text} ${r.example.on}`;
        if (text(el.querySelector(".label")) !== r.name) bad.push(`${r.id} name`);
        if (text(el.querySelector(".desc")) !== r.description) bad.push(`${r.id} description`);
        if (text(el.querySelector(".example")) !== text({ textContent: example })) bad.push(`${r.id} example ${text(el.querySelector(".example"))}`);
        if (!box || box.type !== "checkbox") bad.push(`${r.id} toggle`);
      }
      check("each row has its toggle, name, description and example (before to after, or leaves alone)", !bad.length, bad.slice(0, 5).join("; "));
      const shown = (id) => row(id).querySelector("input.switch").checked, dots = () => rows().filter((r) => r.querySelector(".dot")).map((r) => r.dataset.id).join();
      check("a stored override shows in its toggle (lower-guard off, oxford-comma on); the others are as shipped", !shown("lower-guard") && shown("oxford-comma") && shown("cap1") && !!catalog.length, `${shown("lower-guard")} ${shown("oxford-comma")}`);
      check("a rule changed from its default shows the dot, and only those", dots() === "oxford-comma,lower-guard", dots());
      check("an override for a rule that no longer exists is not shown, and causes no error", !document.querySelector('[data-id="removed-long-ago"]') && !text(document.body).includes("removed-long-ago"));
      check("a voice rule that is off shows what will now change", text(row("lower-guard").querySelector(".off-note")) === catalog.find((r) => r.id === "lower-guard").off_note, text(row("lower-guard").querySelector(".off-note")));
      check("and one that is on shows no such line", !row("final-stop").querySelector(".off-note") && !row("oxford-comma").querySelector(".off-note"));
      check("a rule with a tip shows it", text(row("cap1").querySelector(".tip")) === catalog.find((r) => r.id === "cap1").tip && !row("spelling").querySelector(".tip"));
      const desk = catalog.filter((r) => !r.apps.includes("browser")).map((r) => r.id);
      check("rules only the desktop app has say so, and their toggles are off limits", desk.length === 2 && desk.every((id) => text(row(id).querySelector(".desk-only")) === "Desktop app only" && row(id).querySelector("input.switch").disabled)
        && !row("cap1").querySelector(".desk-only") && !row("cap1").querySelector("input.switch").disabled, desk.join());
      row("web-words").querySelector("input.switch").click(); await tick();
      check("and a click on one changes nothing", !("web-words" in store.rules) && shown("web-words"), JSON.stringify(store.rules));
      // toggling
      row("cap1").querySelector("input.switch").click(); await tick();
      check("a toggle saves the override, with the dot", store.rules.cap1 === false && !!row("cap1").querySelector(".dot"), JSON.stringify(store.rules));
      check("and the save drops the stored id that no longer exists", !("removed-long-ago" in store.rules), JSON.stringify(store.rules));
      row("oxford-comma").querySelector("input.switch").click(); await tick();
      check("putting a rule back to its default removes its override and its dot", !("oxford-comma" in store.rules) && !row("oxford-comma").querySelector(".dot"), JSON.stringify(store.rules));
      row("dup").querySelector("input.switch").click(); await tick();
      more().click(); await tick();
      check("Show fewer goes back to the short list, and keeps a changed rule in view", text(more()).startsWith("Show all") && rows().length === 20 && !!row("dup"), rows().map((r) => r.dataset.id).join());
      row("dup").querySelector("input.switch").click(); await tick();
      check("which stays there once it is changed back", !!row("dup") && !("dup" in store.rules));
      row("final-stop").querySelector("input.switch").click(); await tick();
      check("turning a voice rule off shows its line at once", text(row("final-stop").querySelector(".off-note")) === catalog.find((r) => r.id === "final-stop").off_note && store.rules["final-stop"] === false);
      // search
      const search = document.getElementById("rules-search"), type = async (v) => { search.value = v; search.dispatchEvent(new Event("input", { bubbles: true })); await tick(); };
      check("a search box is there", search?.type === "search");
      await type("capital");
      const found = rows().map((r) => r.dataset.id);
      check("search looks through all of them, and hides Show all", !more());
      check("search keeps the rules whose name or description has the words, and hides the rest", found.includes("cap1") && found.includes("capitals") && !found.includes("spelling") && found.length < 15, found.join());
      check("and a group with nothing left is hidden", groups().length < 3 && groups().every((g) => g.querySelector(".rule")), groups().length);
      await type("QUOT");
      check("search ignores capitals in what is typed", !!row("quoted") && !!row("quote-marks") && !row("spelling"), rows().map((r) => r.dataset.id).join());
      await type("zzzzqq");
      check("a search with no match says so", !rows().length && /No rules match/.test(text(document.getElementById("rules-empty"))), text(document.getElementById("rules-empty")));
      await type("");
      check("clearing the search brings the short list back", rows().length === 20 && !document.getElementById("rules-empty"));
      // reset
      check("changes are stored: cap1 and final-stop and lower-guard", sets() === "cap1,final-stop,lower-guard", sets());
      document.getElementById("rules-reset").click(); await tick();
      check("Reset to defaults clears the stored overrides and every dot", sets() === "" && !dots() && !document.querySelector(".off-note"), `${sets()} ${dots()}`);
      more().click(); await tick();
      check("and every toggle is as shipped", catalog.every((r) => shown(r.id) === r.default), catalog.filter((r) => shown(r.id) !== r.default).map((r) => r.id).join());
      document.getElementById("rules-back").click(); await tick(); await wait(300);  // the page slides out first (motion.ts), so Settings is alone a moment later
      check("Back returns to Your words, and focus to the Customize rules row", !!document.getElementById("open-words") && !document.getElementById("rules-back") && document.activeElement?.id === "open-rules", document.activeElement?.id);
      throw "done";
    }
    if (phase === "dialect") {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), pressed = () => [...document.querySelectorAll("#dialect-group .seg button")].filter((b) => b.getAttribute("aria-pressed") === "true").map((b) => b.id).join();
      check("with no dialect stored, the browser language (en-GB) gives UK, and it is saved with a note", store.dialect === "uk", JSON.stringify(store.dialect));
      await openPage("yours");
      check("Settings > Your words > Spelling has the four choices, UK pressed", document.querySelectorAll('#dialect-group [id^="dialect-"][aria-pressed]').length === 4 && pressed() === "dialect-uk,comma-as", pressed());
      check("the note says it was picked from the language settings, once", /Picked from your language settings/.test(document.getElementById("dialect-note")?.textContent || "") && store.dialectNote === false, `${document.getElementById("dialect-note")?.textContent} ${store.dialectNote}`);
      document.getElementById("dialect-au").click(); await tick();
      check("one click changes it, and saves it", pressed() === "dialect-au,comma-as" && store.dialect === "au", `${pressed()} ${store.dialect}`);
      document.getElementById("comma-always").click(); await tick();
      check("the comma before the last and: Always turns its rule on", pressed() === "dialect-au,comma-always" && store.rules?.["oxford-comma"] === true, JSON.stringify(store.rules));
      document.getElementById("comma-never").click(); await tick();
      check("Never swaps it for the other rule", pressed() === "dialect-au,comma-never" && store.rules?.["no-oxford-comma"] === true && !("oxford-comma" in store.rules), JSON.stringify(store.rules));
      document.getElementById("comma-as").click(); await tick();
      check("As I write it clears both", pressed() === "dialect-au,comma-as" && !("oxford-comma" in (store.rules || {})) && !("no-oxford-comma" in (store.rules || {})), JSON.stringify(store.rules));
      check("the suggestion toggle is on as shipped, with no override", document.getElementById("dialect-rule").checked === true && !("spelling-dialect" in (store.rules || {})), JSON.stringify(store.rules));
      document.getElementById("dialect-rule").click(); await tick();
      check("turning it off stores the rule override", store.rules?.["spelling-dialect"] === false, JSON.stringify(store.rules));
      document.getElementById("dialect-rule").click(); await tick();
      check("and turning it on again drops the override", !("spelling-dialect" in (store.rules || {})), JSON.stringify(store.rules));
      const comma = () => ["as", "always", "never"].filter((c) => document.getElementById(`comma-${c}`).getAttribute("aria-pressed") === "true").join();
      check("the comma before the last \"and\" is as the writer writes it, as shipped", comma() === "as", comma());
      document.getElementById("comma-always").click(); await tick();
      check("always turns its rule on", comma() === "always" && store.rules?.["oxford-comma"] === true && !("no-oxford-comma" in store.rules), JSON.stringify(store.rules));
      document.getElementById("comma-never").click(); await tick();
      check("never turns the other on, and the first off", comma() === "never" && store.rules?.["no-oxford-comma"] === true && !("oxford-comma" in store.rules), JSON.stringify(store.rules));
      document.getElementById("comma-as").click(); await tick();
      check("as I write it leaves no override", comma() === "as" && !Object.keys(store.rules || {}).length, JSON.stringify(store.rules));
      throw "done";
    }
    if (phase === "keys") {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), keyBox = () => document.getElementById("acceptKey"), reset = () => [...document.querySelectorAll("button")].find((b) => /^Reset to /.test(b.textContent));
      const press = async (init) => { keyBox().dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })); await tick(); };
      await openPage("general");
      check("Settings > General > Shortcuts shows Alt+Enter as the accept shortcut, with no Reset", keyBox()?.value === "Alt+Enter" && !reset(), keyBox()?.value);
      await press({ key: "y", code: "KeyY", ctrlKey: true, shiftKey: true });
      check("pressing a combination in the box records it and saves it", keyBox().value === "Ctrl+Shift+Y" && store.acceptKey === "Ctrl+Shift+Y", `${keyBox().value} ${store.acceptKey}`);
      check("and Reset to Alt+Enter appears", !!reset() && reset().textContent.trim() === "Reset to Alt+Enter", reset()?.textContent);
      await press({ key: "k", code: "KeyK" });
      check("a key with no Ctrl, Alt or Windows key is refused, with a reason, and nothing changes", store.acceptKey === "Ctrl+Shift+Y" && /Use Ctrl, Alt or the Windows key/.test(panelOf("settings").querySelector(".hint")?.textContent || ""), `${store.acceptKey} ${panelOf("settings").querySelector(".hint")?.textContent}`);
      await press({ key: "K", code: "KeyK", shiftKey: true });
      check("Shift alone is refused too", store.acceptKey === "Ctrl+Shift+Y", store.acceptKey);
      await press({ key: "Shift", code: "ShiftLeft", shiftKey: true });
      check("a modifier pressed alone records nothing", store.acceptKey === "Ctrl+Shift+Y", store.acceptKey);
      await press({ key: "Enter", code: "Enter", altKey: true });
      check("Alt+Enter can be recorded again", store.acceptKey === "Alt+Enter" && keyBox().value === "Alt+Enter", `${store.acceptKey} ${keyBox().value}`);
      await press({ key: "j", code: "KeyJ", ctrlKey: true });
      reset().click(); await tick();
      check("Reset goes back to Alt+Enter and goes away", store.acceptKey === "Alt+Enter" && keyBox().value === "Alt+Enter" && !reset(), `${store.acceptKey} ${keyBox().value}`);
      // Sites > Boxes turned off
      await openPage("sites");
      const rows = () => [...document.querySelectorAll("#box-list li .name")].map((n) => n.textContent.replace(/\s+/g, " ").trim());
      check("Sites lists the boxes turned off, an id and a path", rows().length === 2 && rows().some((r) => r.includes('id "plain"')) && rows().some((r) => r.includes("box at body")), rows().join("|"));
      check("a path row says it may not stick", rows().some((r) => r.includes("May not stick")), rows().join("|"));
      const find = document.getElementById("box-search"); find.value = "plain"; find.dispatchEvent(new Event("input", { bubbles: true })); await tick();
      check("search narrows the list", rows().length === 1 && rows()[0].includes('id "plain"'), rows().join("|"));
      find.value = "zzz"; find.dispatchEvent(new Event("input", { bubbles: true })); await tick();
      check("a search with no match says so", !rows().length && /Nothing matches/.test(document.getElementById("box-empty").textContent));
      find.value = ""; find.dispatchEvent(new Event("input", { bubbles: true })); await tick();
      [...document.querySelectorAll("#box-list .again")].find((b) => b.getAttribute("aria-label").includes('"plain"')).click(); await tick();
      check("Check again takes the box out of the list and out of storage, and says when it applies", rows().length === 1 && store.neverBoxes.length === 1 && store.neverBoxes[0].kind === "path" && /next time you click/.test(document.getElementById("box-message").textContent), `${rows().join("|")} ${JSON.stringify(store.neverBoxes)}`);
      document.querySelector("#box-list .again").click(); await tick();
      check("the last one leaves an empty list that says what to do", !rows().length && store.neverBoxes.length === 0 && /Never check this box/.test(document.getElementById("box-empty").textContent), document.getElementById("box-empty").textContent);
      throw "done";
    }
    if (phase === "dictation" || phase === "deskdictation") {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), text = (el) => el?.textContent.replace(/\s+/g, " ").trim();
      await openPage("dictation");
      const box = document.getElementById("dictationOn"), saved = () => JSON.stringify(store.dictation);
      check("Settings > Dictation, as the desktop app's, has its section with its switch off and its choices hidden", !!box && !box.checked && !document.getElementById("dictation-level-b") && store.dictation === undefined);
      check("and the privacy line", text(document.querySelector("#dictation-section .privacy")) === "Dictation runs on your computer; your voice is never sent or saved.", text(document.querySelector("#dictation-section .privacy")));
      box.click(); await tick();
      check("turning it on saves it and shows the choices, Clean up and In the bar chosen", store.dictation?.on === true && document.getElementById("dictation-level-b").checked && document.getElementById("dictation-live-bar").checked, saved());
      if (phase === "deskdictation") {
        check("with the desktop's dictation on, its model is named and the list hides", text(document.getElementById("dictation-desk")) === "Using the desktop app's dictation (Parakeet TDT v3)" && !document.querySelector("#dictation-section [data-model]"), text(document.getElementById("dictation-desk")));
        throw "done";
      }
      check("grammar fixes are made for you by default", document.getElementById("dictation-fixes-auto")?.checked === true);
      document.getElementById("dictation-fixes-suggest")?.click(); await tick();
      check("Show them as suggestions saves", store.dictation.fixes === "suggest", saved());
      document.getElementById("dictation-fixes-auto")?.click(); await tick();
      document.getElementById("dictation-level-a").click(); await tick();
      check("a clean-up choice saves", store.dictation.level === "a", saved());
      await wait(400);
      check("and with no clean-up there are no fixes to choose about", !document.getElementById("dictation-fixes-auto"));
      document.getElementById("dictation-live-type").click(); await tick();
      check("a live-words choice saves", store.dictation.live === "type" && store.dictation.level === "a", saved());
      const mic = document.getElementById("dictation-mic");
      check("the microphone list is Default first, then the devices by name, no cameras", [...mic.options].map((o) => o.textContent).join("|") === "Default|USB headset", [...mic.options].map((o) => o.textContent).join("|"));
      mic.value = "mic-2"; mic.dispatchEvent(new Event("change", { bubbles: true })); await tick();
      check("the microphone choice saves", store.dictation.mic === "mic-2" && store.dictation.on === true, saved());
      const layout = document.getElementById("dictation-layout");
      check("Lay out emails is a choice: Automatic, Always, Off, Automatic chosen", !!layout && [...layout.options].map((o) => o.textContent).join("|") === "Automatic|Always|Off" && layout.value === "auto", layout && [...layout.options].map((o) => o.textContent).join("|"));
      check("and it is named for the writer", /Lay out emails/.test(text(layout.closest("label"))), text(layout.closest("label")));
      layout.value = "always"; layout.dispatchEvent(new Event("change", { bubbles: true })); await tick();
      check("the layout choice saves", store.dictation.layout === "always" && store.dictation.mic === "mic-2", saved());
      check("Dictation section saves each choice, in the shape the extension reads", JSON.stringify(store.dictation) === JSON.stringify({ on: true, level: "a", live: "type", model: "cohere-nano", mic: "mic-2", layout: "always", fixes: "auto" }), saved());
      check("there are two clean-ups: Clean up and Exactly as I said it", [...document.querySelectorAll('input[name="dictation-level"]')].map((r) => r.value).join() === "b,a");
      const card = document.querySelector("#dictation-section [data-model='cohere-nano']");
      check("the speech model's card names it, its size, memory and word errors", /Cohere Transcribe 2 Nano/.test(text(card)) && /Small/.test(text(card)) && /514 MB/.test(text(card)) && /0\.87 GB/.test(text(card)) && /2\.31%/.test(text(card)), text(card));
      check("with its speed for this computer in the shared wording", /About [\d.]+ s for 10 s of speech \(estimate for this computer\)/.test(text(card)), text(card));
      check("and that it is added", /Added\./.test(text(card)), text(card));
      throw "done";
    }
    if (phase.startsWith("update")) {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), line = () => document.getElementById("update-line");
      await wait(150);
      history.replaceState(null, "", location.href.replace("&published", ""));
      if (phase === "updatestore") {
        check("a copy a store installed never asks for the newest version", updateAsked.length === 0 && !line(), String(updateAsked));
        await openPage("general");
        check("and has no switch for it", !document.getElementById("updateCheck"));
        throw "done";
      }
      check("Home says a new version is out, with a link to it", /Nitpicky 9\.0\.0 is out/.test(line()?.textContent) && line().querySelector("a")?.href === "https://github.com/nitpicky-app/nitpicky/releases/latest" && line().querySelector("a").target === "_blank", line()?.textContent);
      check("it asked once", updateAsked.length === 1, String(updateAsked));
      await openPage("general");
      const toggle = document.getElementById("updateCheck"), about = toggle?.closest("label")?.textContent || "";
      check("Settings has the switch, on, and says what is asked and what isn't sent", toggle?.checked && /once a day/.test(about) && /GitHub/.test(about) && /never installs/.test(about), about);
      toggle.click(); await tick();
      check("turned off, that is saved and the line goes", store.updateCheck === false && !line());
      throw "done";
    }
    if (phase === "feedback") {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), text = (el) => el?.textContent.replace(/\s+/g, " ").trim();
      await openPage("general");
      const toggle = document.getElementById("shareFeedback");
      check("Settings > General has Share suggestions to help improve Nitpicky, off by default", !!toggle && !toggle.checked && text(toggle?.closest("label")).startsWith("Share suggestions to help improve Nitpicky"), text(toggle?.closest("label")));
      const about = text(toggle?.closest("label")) || "";
      check("and says what is sent, what is masked, where nothing is sent, and that reports stay private", /sentence/.test(about) && /accepted or rejected/.test(about) && /rule and model/.test(about) && /app and version/.test(about) && /emails, links, @handles and numbers are masked/i.test(about) && /password boxes, private windows/.test(about) && /sites Nitpicky doesn't check/.test(about) && /kept private/.test(about) && !/public domain|CC0/.test(about), about);
      check("nothing is stored until it is turned on", store.shareFeedback === undefined);
      toggle.click(); await tick();
      check("turning it on saves it", store.shareFeedback === true);
      toggle.click(); await tick();
      check("and turning it off saves that", store.shareFeedback === false);
      globalThis.NitpickyDataConsent = { ask: async () => false };  // Firefox's own question, answered no
      toggle.click(); await tick(); await wait(20);
      check("Firefox's question answered no turns it off again", store.shareFeedback === false && !toggle.checked);
      delete globalThis.NitpickyDataConsent;
      check("See what's been sent says how many", text(document.getElementById("open-sent")) === "See what's been sent (2)", text(document.getElementById("open-sent")));
      document.getElementById("open-sent").click(); await tick(); await wait(50);
      const items = () => [...document.querySelectorAll("#sent-list .item")];
      check("the list opens, focus moves to its title, newest first", items().length === 2 && titleFocused() && text(items()[0]).includes("seen") && text(items()[1]).includes("Their is"), `${items().map(text).join("|")} ${document.activeElement?.id}`);
      check("each shows the sentence, the change and the outcome", text(items()[0]).includes("I seen [number] dogs.") && text(items()[0]).includes("seen saw") && items()[0].querySelector(".change svg")?.getAttribute("aria-label") === "change to" && /accepted/i.test(text(items()[0])) && /rejected/i.test(text(items()[1])), items().map(text).join("|"));
      document.getElementById("sent-clear").click(); await tick();
      check("Clear list asks again first", items().length === 2 && store.sentReports.length === 2 && /Click again/.test(document.getElementById("sent-clear").textContent));
      document.getElementById("sent-clear").click(); await tick();
      check("and the second click empties the list and the stored copy", !items().length && store.sentReports.length === 0 && /Nothing has been sent/.test(document.getElementById("sent-list").textContent), JSON.stringify(store.sentReports));
      check("the list says it holds reports too", /shared or reported/.test(panelOf("settings").textContent));

      // Report a problem: from Home, or from its row in Settings.
      tabOf("home").click(); await tick();
      const link = document.getElementById("report-problem");
      check("Home has a Report a problem link", text(link) === "Report a problem", text(link));
      const inView = (el) => !!el && el.getBoundingClientRect().bottom <= document.getElementById("panels").getBoundingClientRect().bottom && el.getBoundingClientRect().height > 0;
      await wait(400);
      check("and it is in view without scrolling", inView(link), `${link?.getBoundingClientRect().bottom} > ${document.getElementById("panels").getBoundingClientRect().bottom}`);
      link?.click(); await tick(); await wait(80);
      const box = () => document.getElementById("problem"), sendBtn = () => document.getElementById("problem-send"), said = () => text(document.getElementById("problem-status"));
      const type = async (value) => { box().value = value; box().dispatchEvent(new Event("input", { bubbles: true })); await tick(); };
      check("it opens the report page with the box ready to type in", !panelOf("settings").hidden && text(panelOf("settings").querySelector('[data-view="report"] h1')) === "Report a problem" && document.activeElement === box(), `${[...panelOf("settings").querySelectorAll("h1")].map(text)} | ${document.activeElement?.id}`);
      check("which says what is hidden and that there's no reply", /Emails, links and numbers are hidden/.test(panelOf("settings").textContent) && /can't reply/.test(panelOf("settings").textContent));
      check("the box takes what the server takes", box()?.maxLength === 2000, box()?.maxLength);
      check("Send is off with nothing typed", sendBtn()?.disabled === true);
      await type("   ");
      check("or only spaces", sendBtn()?.disabled === true);
      await wait(400);
      check("Send is in view without scrolling", inView(sendBtn()));
      await type("It missed a typo"); sendBtn()?.click(); await tick(); await wait(30);
      check("Send asks the background to send it, with the model in use", problems.length === 1 && problems[0].type === "nitpicky-problem" && problems[0].problem === "It missed a typo" && problems[0].model === "standard", JSON.stringify(problems));
      check("then says so and empties the box", said() === "Sent. Thank you." && box().value === "", `${said()} | ${box()?.value}`);
      problemReply = false;
      await type("It broke");
      check("typing again clears the last answer", said() === "", said());
      sendBtn()?.click(); await tick(); await wait(30);
      check("a send that fails says so and keeps the words", said() === "Couldn't send. Check your connection and try again." && box().value === "It broke", `${said()} | ${box()?.value}`);
      document.getElementById("page-back")?.click(); await tick(); await wait(60);
      check("Back returns to the Settings list, which has the row", text(document.getElementById("open-report"))?.startsWith("Report a problem") && document.activeElement?.id === "open-report", `${text(document.getElementById("open-report"))} ${document.activeElement?.id}`);
      throw "done";
    }
    if (phase === "memory") {
      const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms)), text = (el) => el?.textContent.replace(/\s+/g, " ").trim();
      await openPage("yours");
      check("Settings > Your words has Added words and Ignored suggestions rows, with their counts", text(document.getElementById("open-words")) === "Added words (3)" && text(document.getElementById("open-ignored")) === "Ignored suggestions (2)", `${text(document.getElementById("open-words"))}|${text(document.getElementById("open-ignored"))}`);
      document.getElementById("open-words").click(); await tick(); await wait(50);
      const rows = () => [...document.querySelectorAll("#words-list .item .word")].map((w) => w.textContent);
      check("Added words opens, focus moves to its title, and the words are listed", rows().join() === "alpha,kubernetes,zed" && titleFocused(), `${rows().join()} ${document.activeElement?.id}`);
      const search = document.getElementById("words-search"), type = async (v) => { search.value = v; search.dispatchEvent(new Event("input", { bubbles: true })); await tick(); };
      await type("KUB");
      check("search narrows the list, any case", rows().join() === "kubernetes", rows().join());
      await type("nothing");
      check("a search with no match says so", !rows().length && /Nothing matches/.test(document.getElementById("words-list").textContent));
      await type("");
      [...document.querySelectorAll("#words-list .remove")].find((b) => b.getAttribute("aria-label") === "Remove kubernetes").click(); await tick();
      check("Remove takes the word out of the list and out of storage", rows().join() === "alpha,zed" && store.dictionary.join() === "alpha,zed", `${rows().join()} ${store.dictionary.join()}`);
      // export and import as a plain text file
      const NM = globalThis.NitpickyMemory;
      check("the export is one word a line", NM.wordsToText(store.dictionary) === "alpha\nzed\n");
      const file = (name, body) => { const dt = new DataTransfer(); dt.items.add(new File([body], name, { type: "text/plain" })); return dt.files; };
      const input = document.getElementById("words-import");
      input.files = file("words.txt", "Kubernetes\nZed\nnot a word\n# note\nomega\n"); input.dispatchEvent(new Event("change", { bubbles: true })); await wait(100);
      check("Import adds the words of a text file, once each, lowercase", store.dictionary.join() === "alpha,zed,kubernetes,omega", store.dictionary.join());
      document.getElementById("words-clear").click(); await tick();
      check("Clear all asks again first", store.dictionary.length === 4 && /Click again/.test(document.getElementById("words-clear").textContent));
      document.getElementById("words-clear").click(); await tick();
      check("and the second click empties the list and storage", !rows().length && store.dictionary.length === 0, JSON.stringify(store.dictionary));
      document.getElementById("memory-back").click(); await tick(); await wait(300);  // the page slides out first (motion.ts), so Settings is alone a moment later
      check("Back returns to Your words, focus on the row", !!document.getElementById("open-rules") && document.activeElement?.id === "open-words", document.activeElement?.id);
      // the dismissals
      document.getElementById("open-ignored").click(); await tick(); await wait(50);
      const items = () => [...document.querySelectorAll("#ignored-list .item")];
      check("Ignored suggestions lists each with its words and what was around them", items().length === 2 && text(items()[0]).includes("their is") && text(items()[0]).includes("there is") && text(items()[0]).includes("but their is a problem."), items().map(text).join("|"));
      const find = document.getElementById("ignored-search"); find.value = "cat"; find.dispatchEvent(new Event("input", { bubbles: true })); await tick();
      check("search looks in the context too", items().length === 1 && text(items()[0]).includes("teh"), items().map(text).join("|"));
      find.value = ""; find.dispatchEvent(new Event("input", { bubbles: true })); await tick();
      items()[0].querySelector(".remove").click(); await tick();
      check("Bring back removes the dismissal from the list and storage, so its suggestion shows at the next check", items().length === 1 && store.ignored.length === 1 && store.ignored[0].original === "teh", `${items().length} ${JSON.stringify(store.ignored.map((i) => i.original))}`);
      const exported = NM.ignoredToText(store.ignored);
      check("the export is one line a dismissal, and reads back the same", NM.parseIgnored(exported).length === 1 && JSON.stringify(NM.parseIgnored(exported)) === JSON.stringify(store.ignored), exported);
      const imp = document.getElementById("ignored-import");
      imp.files = file("ignored.txt", NM.ignoredToText([{ key: "a".repeat(40), original: "their is", replacement: "there is", context: "x", at: 9 }, store.ignored[0]])); imp.dispatchEvent(new Event("change", { bubbles: true })); await wait(100);
      check("Import adds dismissals it doesn't have and keeps the ones it does", store.ignored.length === 2 && store.ignored.filter((i) => i.original === "teh").length === 1, JSON.stringify(store.ignored.map((i) => i.original)));
      document.getElementById("ignored-clear").click(); await tick(); document.getElementById("ignored-clear").click(); await tick();
      check("Clear all empties the list and storage", !items().length && store.ignored.length === 0);
      throw "done";
    }
    if (phase === "deskpresent") {
      check("Home shows counts during a slow probe without claiming there is no model or offering Start", heroState() === "counts" && !document.querySelector(".home-sample") && !startButton());
      check("local settings and the extras remain available during the probe", !!document.getElementById("enabled") && !!document.getElementById("readAloud"));
      check("the browser model list waits for the desktop", !document.querySelector(".model-choice"));
      answerStatus?.();
      await tick();
      check("with the desktop present, Home says which of its models is in use", deskLine() === "Using the desktop app: Standard" && !startButton() && heroState() === "counts", deskLine());
      check("and no fallback notice", !document.getElementById("desk-notice"));
      check("and the model in use is the desktop's", document.querySelector(".home-model")?.textContent.includes("Standard") && !document.querySelector(".home-sample"));
      await openPage("model");
      const card = (id) => panelOf("settings").querySelector(`.model-card[data-model='${id}'] .pick`), chosen = () => [...panelOf("settings").querySelectorAll(".pick[aria-checked='true']")].map((c) => c.closest(".model-card").dataset.model).join();
      check("Settings shows the desktop's four models, in its order", [...panelOf("settings").querySelectorAll(".model-card")].map((c) => c.dataset.model).join() === "light,standard,thorough,12b");
      check("with its saved model selected", chosen() === "standard", chosen());
      check("and no Add or remove models", !document.getElementById("add-models"));
      check("Settings says the desktop app's model is in use", document.getElementById("model-summary").textContent === "Standard, in the desktop app", document.getElementById("model-summary").textContent);
      const thorough = card("thorough").closest(".model-choice");
      check("a model the desktop can't use says so, with its reason", thorough.textContent.includes("Not set up in the desktop app: model.onnx isn't in the Thorough model's folder"), thorough.textContent);
      const reason = card("thorough").getAttribute("aria-describedby");
      check("the unavailable radio describes the reason at full contrast", card("thorough").getAttribute("aria-disabled") === "true" && document.getElementById(reason)?.textContent.includes(DESK_WHY) && getComputedStyle(card("thorough")).opacity === "1");
      card("thorough").click(); await tick();
      check("and can't be chosen", !deskAsked.length && chosen() === "standard", chosen());
      card("light").click(); await tick();
      check("choosing Light asks the desktop", deskAsked.length === 1 && deskAsked[0].model === "light", JSON.stringify(deskAsked));
      check("Light is selected while the desktop switches", card("light").closest(".model-choice").textContent.includes("Switching…") && chosen() === "light", chosen());
      deskReply({ ok: true, desk: DESK("light") }); await tick();
      check("then Light is selected, from the desktop's answer", chosen() === "light" && !panelOf("settings").textContent.includes("Switching…"), chosen());
      card("12b").click(); await tick();
      deskReply({ ok: false, error: "The 12B's files aren't on this computer." }); await tick();
      check("a refusal keeps the old selection and shows its reason", chosen() === "light" && document.getElementById("desk-error")?.textContent.includes("The 12B's files aren't on this computer."), document.getElementById("desk-error")?.textContent);
      tabOf("home").click(); await tick();
      check("and Home follows the desktop's answer", deskLine() === "Using the desktop app: Light", deskLine());
      throw "done";
    }
    if (phase === "deskdeberta") {
      check("DeBERTa-large in use: Home names it", deskLine() === "Using the desktop app: DeBERTa-large", deskLine());
      await openPage("model");
      const card = panelOf("settings").querySelector(".model-card[data-model='deberta-large']");
      check("Settings has its card, chosen, with whose it is and its limits", card?.querySelector(".pick")?.getAttribute("aria-checked") === "true" && /Not by us/.test(card.textContent) && /Non-commercial use only/.test(card.parentElement.textContent), card?.parentElement.textContent);
      throw "done";
    }
    if (phase === "deskown") {
      check("with the writer's own model in use, Home names it, as text, and shows no scores", deskLine() === "Using the desktop app: Your own model (Gemma <b>4</b> E4B)" && !document.querySelector(".home-model"), deskLine());
      await openPage("model");
      const row = document.getElementById("own-model");
      check("Settings has it as a fifth choice, chosen, not tested by Nitpicky", row?.getAttribute("aria-checked") === "true" && /Your own model/.test(row.textContent) && row.textContent.includes("Gemma <b>4</b> E4B") && /Not tested by Nitpicky/.test(row.textContent), row?.textContent);
      check("with none of our cards chosen, and no scores of its own", !panelOf("settings").querySelector(".pick[aria-checked='true']") && !row.querySelector(".metric"));
      check("and the Settings row says so", document.getElementById("model-summary").textContent === "Your own model (Gemma <b>4</b> E4B), in the desktop app", document.getElementById("model-summary").textContent);
      row.click(); await tick();
      check("choosing it again asks nothing", !deskAsked.length);
      panelOf("settings").querySelector(".model-card[data-model='light'] .pick").click(); await tick();
      deskReply({ ok: true, desk: { ...desks.deskown, model: "light", running: "light", careful: false } }); await tick();
      check("another can be chosen", row.getAttribute("aria-checked") === "false", row.getAttribute("aria-checked"));
      row.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); await tick();
      check("and it again, by keyboard, through the desktop", deskAsked.length === 2 && deskAsked[1].model === "own", JSON.stringify(deskAsked));
      deskReply({ ok: true, desk: desks.deskown }); await tick();
      tabOf("tools").click(); await tick();
      check("Tools names the writer's own rewriter", /Your own model \(Qwen3\.5-4B\).*Not tested by Nitpicky/.test(document.getElementById("rewriter-hint").textContent), document.getElementById("rewriter-hint").textContent);
      throw "done";
    }
    const nap = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const here = (id) => panelOf("settings").querySelector(`.model-card[data-model='${id}'] .here`)?.textContent, compareText = () => document.getElementById("speed-compare")?.textContent;
    if (phase === "speed") {
      await openPage("model");
      check("speed from the browser: each card says its time for this computer", here("standard") === "About 0.14 s a sentence (estimate for this computer)" && here("light") === "About 0.08 s a sentence (estimate for this computer)", `${here("standard")} | ${here("light")}`);
      check("and its tile shows the same number", panelOf("settings").querySelector(".model-card[data-model='standard'] .cost div:nth-child(3) b")?.textContent === "0.14 s");
      check("a line compares this computer with ours", compareText() === "Your computer: Test CPU, 8 threads, 16 GB. Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H. Speed test: 1× ours (compute), 1× (memory).", compareText());
      check("Test again asks for a new test", !machineAsked.some((m) => m.again));
      [...document.querySelectorAll("#speed-compare ~ button, .speed-note button")].find((b) => /Test again/.test(b.textContent))?.click(); await tick();
      check("and does", machineAsked.some((m) => m.again === true), JSON.stringify(machineAsked));
      throw "done";
    }
    if (phase === "speeddesk") {
      await openPage("model");
      check("speed from the desktop: its figures say so", here("standard") === "About 0.27 s a sentence (from the desktop app)" && here("light") === "About 0.09 s a sentence (from the desktop app)", `${here("standard")} | ${here("light")}`);
      check("the 12B, memory-bound, is scaled too (rounded to whole seconds above 3)", here("12b") === "About 7 s a sentence (from the desktop app)", here("12b"));
      check("the comparison names the desktop's details", compareText() === "Your computer: Intel Core i5-8250U, 4 cores, 2.9 GHz, 8 GB DDR4-2400. Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H.", compareText());
      throw "done";
    }
    if (phase === "speedfox") {
      await openPage("model");
      check("speed without the desktop, the cpu API or a test: no estimate (nothing separates it from ours), so the card keeps the figure measured on our machine", here("standard") === undefined && /0\.14 s/.test(panelOf("settings").querySelector(".model-card[data-model='standard']")?.textContent ?? ""), here("standard"));
      check("and the comparison has no clock, no memory type and no processor name", compareText() === "Your computer: 8 threads, 16 GB. Ours: 32 GB DDR5 RAM and an Intel Core Ultra 9 285H.", compareText());
      throw "done";
    }
    if (phase === "deskfallback") {
      check("after a fallback, Home shows the saved choice and the desktop's notice", deskLine() === "Using the desktop app: Thorough" && document.getElementById("desk-notice")?.textContent === "The desktop app is using Standard: Thorough couldn't start.", `${deskLine()} | ${document.getElementById("desk-notice")?.textContent}`);
      throw "done";
    }
    if (phase === "desknomodel") {
      check("a desktop with no grammar model: Home says so, and offers no Start button", document.getElementById("desk-notice")?.textContent === "The desktop app is running but has no grammar model set up." && !deskLine() && !startButton(), document.getElementById("desk-notice")?.textContent);
      await openPage("model");
      check("and Settings is as without the desktop", [...panelOf("settings").querySelectorAll(".model-card")].map((c) => c.dataset.model).join() === "standard,light,thorough");
      throw "done";
    }
    if (phase === "deskstart") {
      check("no desktop and no browser model: Home offers Start the desktop app", startButton()?.textContent.trim() === "Start the desktop app" && !deskLine(), startButton()?.textContent);
      // Its own tab: the writer's tab is never navigated, and the start survives the popup closing at Chrome's prompt.
      check("which opens the start page in a new tab", startButton()?.getAttribute("href") === "start.html" && startButton()?.getAttribute("target") === "_blank", startButton()?.outerHTML);
      throw "done";
    }
    if (phase === "deskold") {
      check("an older desktop answering sentences: no Start button", !startButton());
      throw "done";
    }
    if (phase === "nomodel" || phase === "none") {
      check("nothing on it speaks of sample checks", !/sample/i.test(document.body.textContent));
      check("with no model added, Home asks for one, and shows no model as in use", heroState() === "nomodel" && document.getElementById("add-model")?.getAttribute("href") === "setup.html#models" && !document.querySelector(".home-model"), heroState());
      throw "done";
    }

    // Home: this page.
    check("with no desktop and a browser model, there's no Start button", !document.getElementById("start-desktop"));
    check("with no desktop app answering, Home says nothing about it", !document.getElementById("desktop-line") && !panelOf("home").textContent.includes("desktop app"), document.getElementById("desktop-line")?.textContent);
    check("Home shows this page's site and words", document.querySelector(".site")?.textContent.includes("example.com") && document.querySelector(".site .words")?.textContent === "812 words", document.querySelector(".site")?.textContent);
    check("Home opens straight on the counts, never flashing another state", heroStates.join() === "counts", heroStates.join());
    check("a screen reader hears one summary, not the numbers counting up", !hero().hasAttribute("aria-live") && document.querySelector(".hero [aria-live]")?.textContent.trim() === "3 fixes, 1 suggestion" && hero().querySelector(".big")?.getAttribute("aria-hidden") === "true", document.querySelector(".hero [aria-live]")?.textContent);
    check("and its two counts, large", heroState() === "counts" && hero().querySelector(".fixes")?.dataset.value === "3" && hero().querySelector(".suggestions")?.dataset.value === "1", heroText());
    const homeModel = document.querySelector(".home-model");
    check("the model in use, with its three bars", !!homeModel && homeModel.textContent.includes("Standard") && [...homeModel.querySelectorAll("[role='meter']")].map((m) => m.getAttribute("aria-valuenow")).join() === "33.9,62.6,96", homeModel?.textContent);
    let openReview;
    reviewReply = new Promise((resolve) => { openReview = resolve; });
    document.getElementById("review").click();
    await tick();
    check("Review all shows progress before the page answers", document.getElementById("review").disabled && document.getElementById("review").textContent.includes("Opening"));
    openReview({ opened: true });
    await tick();
    check("Review all asks this tab to open its summary, then closes the popup", sentReview?.[0] === 7 && sentReview[1].type === "nitpicky-review" && closed);
    reviewReply = { opened: false }; closed = false;
    document.getElementById("review").click();
    await tick();
    check("if the page has no text box any more, it says so and stays open", heroText().includes("Click into a text box on this page first") && !closed, heroText());
    document.getElementById("pause-here").click();
    await tick();
    check("Pause on this site pauses it, and offers Resume", heroState() === "paused" && store.paused.includes("example.com") && document.getElementById("pause-here").textContent.includes("Resume"), heroText());
    tabOf("settings").click(); await tick();
    document.getElementById("enabled").click(); await tick();
    tabOf("home").click(); await tick();
    check("Off wins over paused", heroState() === "off" && heroText().includes("Nitpicky is off"), heroState());
    document.getElementById("turn-on").click(); await tick();
    check("Turn on turns it back on", store.enabled === true && heroState() === "paused");
    document.getElementById("pause-here").click(); await tick();
    check("and Resume here resumes, asking for the text box again rather than showing old counts", heroState() === "nofield" && !store.paused.includes("example.com"), heroState());
    document.getElementById("change-model").click(); await tick(); await tick();
    check("Change model opens Settings > Model", !panelOf("settings").hidden && document.activeElement?.id === "settings-model" && !!panelOf("settings").querySelector(".model-card"), document.activeElement?.id);
    tabOf("home").click(); await tick();
    check("the bottom bar has Home, Tools and Settings, each with its icon", [...document.querySelectorAll("nav.bar [data-tab]")].map((t) => t.dataset.tab).join() === "home,tools,settings" && document.querySelectorAll("nav.bar [data-tab] svg").length === 3 && tabOf("tools").textContent.trim() === "Tools");
    check("with the new wordmark", !!document.querySelector("header svg[aria-label='Nitpicky'] .dot-error"));
    check("it opens on Home, with the others closed", !panelOf("home").hidden && ["tools", "settings"].every((n) => panelOf(n).hidden));
    check("the on switch is in the header, as the desktop app's", !!document.querySelector("header #enabled") && !panelOf("settings").querySelector("#enabled"));
    await openPage("model");
    check("Model has the models and Manage models", !!panelOf("settings").querySelector(".model-card") && !!panelOf("settings").querySelector("#open-setup"));
    tabOf("settings").click(); await tick(); await nap(40);
    check("Settings is the desktop app's list: General, Model, Dictation, Sites, Your words, and Help", [...panelOf("settings").querySelectorAll(".list .row")].map((r) => r.id).join() === "open-general,open-model,open-dictation,open-sites,open-yours,open-report" && !!panelOf("settings").querySelector("#open-help"));
    check("Tools has the extras", panelOf("tools").querySelector("#readAloud") && panelOf("tools").querySelector("#citations") && panelOf("tools").querySelector("#wordLookup"));
    await openPage("general");
    check("General has the look, the shortcut and the uses", panelOf("settings").querySelector("#theme") && panelOf("settings").querySelector("#alwaysWordCount") && panelOf("settings").querySelector("#acceptKey"));
    check("Settings > General shows switches for all uses", ["checkWriting","rewriteEnabled","settings-dictation","settings-read"].every(id => panelOf("settings").querySelector("#"+id)));
    const themeRow = panelOf("settings").querySelector("#theme");  // the desktop's Theme setting, with the site where it says the app
    check("Theme has the desktop's three choices and wording", [...themeRow.options].map((o) => `${o.value}:${o.textContent}`).join() === "site:Match the site,light:Light,dark:Dark" && themeRow.closest("label").querySelector("small").textContent === "For the pill, cards and these pages. Match the site takes the light or dark of the site you write in.", themeRow.closest("label").textContent);
    tabOf("settings").click();
    await tick();
    check("clicking an item opens its screen", !panelOf("settings").hidden && panelOf("home").hidden && tabOf("settings").getAttribute("aria-selected") === "true" && tabOf("home").getAttribute("aria-selected") === "false");
    check("the screen slides in from the side you moved towards", getComputedStyle(panelOf("settings")).animationName === (matchMedia("(prefers-reduced-motion: reduce)").matches ? "none" : "slide-from-right"), getComputedStyle(panelOf("settings")).animationName);
    for (let i = 0; i < 50 && panelOf("settings").querySelectorAll(".view").length > 1; i++) await nap(20);  // the page left behind slides out
    check("each screen has one main heading, its page's name", panelOf("home").querySelector("h1")?.textContent === "Home" && panelOf("tools").querySelector("h1")?.textContent === "Tools" && panelOf("settings").querySelectorAll("h1").length === 1, [...document.querySelectorAll("h1")].map((h) => h.textContent).join());
    await tick();
    check("the screen is remembered for next time", store.popupTab === "settings");
    const tabLine = document.getElementById("tab-line");
    check("the line moves above the chosen item", tabLine.style.transform === `translateX(${tabOf("settings").offsetLeft + 12}px)` && parseFloat(tabLine.style.width) === tabOf("settings").offsetWidth - 24, `${tabLine.style.transform} ${tabLine.style.width}`);
    tabOf("settings").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    await tick();
    check("arrow keys move between screens", !panelOf("tools").hidden && document.activeElement === tabOf("tools") && tabOf("tools").tabIndex === 0 && tabOf("settings").tabIndex === -1);
    tabOf("tools").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await tick();
    tabOf("settings").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await tick();
    check("and wrap around at the end", !panelOf("home").hidden);
    tabOf("settings").click(); await tick(); await nap(40);
    check("Settings links to help, and its Model row says which model is in use", document.getElementById("open-help").getAttribute("href") === "setup.html#help" && document.getElementById("open-model").textContent.includes("Standard, in this browser"), document.getElementById("open-model")?.textContent);
    await openPage("model");
    check("Model links to setup and says which model is in use", document.getElementById("open-setup").getAttribute("href") === "setup.html#models" && document.getElementById("model-summary").textContent === "Standard, in this browser", document.getElementById("model-summary").textContent);
    const stateChip = document.getElementById("state");
    check("the header says it's on", stateChip.textContent === "On");
    document.getElementById("enabled").click();
    await tick();
    check("or off", stateChip.textContent === "Off");
    document.getElementById("enabled").click();
    await tick();
    check("and back on again", stateChip.textContent === "On" && store.enabled === true);
    const text = (el) => el.textContent.replace(/\s+/g, " ");
    await openPage("model");
    const cards = [...panelOf("settings").querySelectorAll(".model-card")];
    check("Settings lists the three grammar models", cards.map((c) => c.dataset.model).join() === "standard,light,thorough", cards.map((c) => c.dataset.model).join());
    check("in their compact form, with More performance", cards.every((c) => c.classList.contains("compact") && c.querySelector("button[aria-expanded]")));
    const opened = panelOf("settings").querySelector(".model-card[data-model='standard'] button[aria-expanded]");
    opened.click();
    await new Promise((resolve) => setTimeout(resolve, 40));
    // Words and numbers side by side keep at least 8px apart (the same check as the setup page's).
    const boxes = [], walk = document.createTreeWalker(panelOf("settings").querySelector(".model-card[data-model='standard'] .more-table"), NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) if (n.textContent.trim()) { const r = document.createRange(); r.selectNodeContents(n); boxes.push(r.getBoundingClientRect()); }
    const least = Math.min(...boxes.flatMap((a) => boxes.filter((b) => b !== a && Math.abs(a.top - b.top) < 4 && b.left >= a.left).map((b) => b.left - a.right)));
    check("More performance's numbers don't crowd each other", boxes.length >= 12 && least >= 8, `${boxes.length} pieces, closest ${Math.round(least)}px apart`);
    opened.click();
    await new Promise((resolve) => setTimeout(resolve, 40));
    check("the model in use is selected", panelOf("settings").querySelector(".model-card[data-model='standard'] .pick").getAttribute("aria-checked") === "true");
    check("and it is as easy to read as the others", [...panelOf("settings").querySelectorAll(".model-card")].every((c) => getComputedStyle(c).opacity === "1"));
    // A settings page opens at its top, wherever the list was scrolled to.
    tabOf("settings").click(); await tick(); await new Promise((r) => setTimeout(r, 60));
    const panels = document.querySelector(".panels");
    panels.scrollTop = 40;
    const scrolled = panels.scrollTop;
    document.getElementById("open-sites").click(); await tick(); await new Promise((r) => setTimeout(r, 400));
    check("a settings page opens at its top, with Back in view", scrolled > 0 && panels.scrollTop === 0, `${scrolled} ${panels.scrollTop}`);
    const [first, second] = [document.getElementById("paused"), document.getElementById("new-sites")].map((e) => e.closest(".group").getBoundingClientRect());
    check("the two cards on Sites don't touch", second.top - first.bottom >= 8, String(second.top - first.bottom));
    await openPage("model");
    check("a model that isn't added says so", text(panelOf("settings").querySelector(".model-card[data-model='thorough']").closest(".model-choice")).includes("Not added"));
    check("the old LLM checkers and llama-server are gone", !/\.gguf|llama-server|Nitpicky v1|Your own model/.test(text(panelOf("settings"))), text(panelOf("settings")));
    check("only models can be chosen", !document.querySelector('input[name="engine"]') && panelOf("settings").querySelectorAll(".model-card").length === 3);
    delete store.engine;
    panelOf("settings").querySelector(".model-card[data-model='standard'] .pick").click();
    await new Promise((resolve) => setTimeout(resolve, 40));
    check("choosing an added model's card switches to it", store.engine === "tagger" && document.getElementById("model-summary").textContent === "Standard, in this browser");
    check("Settings links to the setup page for adding models", document.getElementById("add-models").getAttribute("href") === "setup.html#models");
    tabOf("tools").click();
    await tick();
    const headings = [...panelOf("tools").querySelectorAll("h2")].map((h) => h.firstChild.textContent.trim()).join();
    check("Tools is the desktop app's: Rewriter, then Extras (Word lookup, Find sources, Read aloud)", headings === "Rewriter,Extras" && [...panelOf("tools").querySelectorAll("input.switch")].map((b) => b.id).join() === "rewriteFast,wordLookup,citations,readAloud", headings);
    check("Humanize is gone from Tools", !document.getElementById("humanizer") && !document.getElementById("humanizer-card") && !document.getElementById("humanizeRetries"));
    check("the rewriter says it isn't added, what it downloads, and links to its page", text(document.getElementById("rewriter-state")) === "Not added" && /a 2 GB download, once. It runs in this browser/.test(text(document.getElementById("rewriter-hint"))) && document.getElementById("add-rewriter")?.getAttribute("href") === "setup.html#rewriter" && !panelOf("tools").textContent.includes("desktop app"), text(document.getElementById("rewriter-hint")));
    const fast = document.getElementById("rewriteFast");
    check("Fast rewrites are off by default (best of 4), and the switch saves", fast && !fast.checked && !document.getElementById("rewriteThorough") && (fast.click(), await new Promise((resolve) => setTimeout(resolve, 20)), store.rewriteFast === true), String(store.rewriteFast));
    check("read aloud is off by default, and its voice choices show only once it is on", !document.getElementById("readAloud").checked && !document.getElementById("voice"));
    sentVoice = null;
    document.getElementById("readAloud").click();
    await nap(40);
    check("turning Read aloud on saves it and starts loading the voice engine", store.readAloud === true && sentVoice?.action === "warm", JSON.stringify(sentVoice));
    const voice = document.getElementById("voice");
    check("every voice can be chosen", voice?.options.length === 9, String(voice?.options.length));
    check("voices are grouped by accent", [...voice.querySelectorAll("optgroup")].map((g) => g.label).join() === "British,American");
    check("the default voice is selected", voice.value === "alba");
    voice.value = "george";
    voice.dispatchEvent(new Event("change", { bubbles: true }));  // real events bubble; Svelte listens at the root
    await new Promise((resolve) => setTimeout(resolve, 20));
    check("choosing a voice saves it, and plays a sample in it", store.voice === "george" && sentVoice?.voice === "george" && sentVoice.action === "say", JSON.stringify(sentVoice));
    const speed = document.getElementById("voiceSpeed");
    speed.value = "1.3";
    speed.dispatchEvent(new Event("input", { bubbles: true }));
    speed.dispatchEvent(new Event("change", { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 20));
    check("the reading speed can be changed", store.voiceSpeed === 1.3 && text(panelOf("tools")).includes("1.3×"));

    // The Sites tab.
    const chip = document.getElementById("state"), listed = () => [...document.querySelectorAll("#site-list .name")].map((name) => name.textContent);
    const addSite = async (value) => {
      document.getElementById("site-input").value = value;
      document.getElementById("site-form").requestSubmit();
      await wait(10);
    };
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const pauseBox = () => document.getElementById("paused"), newSites = () => document.getElementById("new-sites");
    tabOf("settings").click();
    await tick();
    check("the Sites row says everywhere", document.getElementById("open-sites").textContent.includes("Everywhere"), document.getElementById("open-sites").textContent);
    document.getElementById("open-sites").click();
    await tick();
    await nap(60);
    check("keyboard focus moves to the Sites page's title", titleFocused(), document.activeElement?.outerHTML);
    check("and opens the sites editor, with new sites checked by default", !!document.getElementById("sites-back") && newSites().checked && document.getElementById("site-list-title").textContent === "Sites");
    check("an empty list says so calmly", document.getElementById("site-empty").textContent.includes("No sites") && !document.getElementById("site-empty").classList.contains("warn"));
    await addSite("not a site");
    check("something that isn't a site is refused", document.getElementById("site-message").textContent.includes("doesn't look like") && !listed().length);
    await addSite("https://www.Foo.com/page");
    check("pasting a full address adds just the site", listed().join() === "foo.com" && store.paused.join() === "foo.com" && document.getElementById("site-input").value === "");
    await addSite("foo.com");
    check("the same site isn't added twice", listed().length === 1 && document.getElementById("site-message").textContent.includes("already"));
    check("another site doesn't pause this one", chip.textContent === "On" && !pauseBox().checked);
    document.getElementById("add-current").click();
    await wait(10);
    check("this site can be added in one click", store.paused.includes("example.com") && chip.textContent === "Paused here" && pauseBox().checked && document.getElementById("add-current").hidden);
    pauseBox().click();
    await wait(10);
    check("and the pause switch stays in step with the list", !store.paused.includes("example.com") && !listed().includes("example.com") && chip.textContent === "On");
    document.querySelector("#site-list button").click();
    await wait(10);
    check("sites can be removed", !listed().length && !store.paused.length);

    newSites().click();
    await wait(10);
    check("turning new sites off saves it, and this site turns off", store.siteMode === "only" && !newSites().checked && chip.textContent === "Off here" && pauseBox().checked);
    check("it warns when it won't run anywhere", document.getElementById("site-empty").classList.contains("warn"));
    document.getElementById("add-current").click();
    await wait(10);
    check("adding this site turns it back on", store.onlySites.join() === "example.com" && chip.textContent === "On" && !pauseBox().checked && !document.getElementById("site-empty").textContent);
    pauseBox().click();
    await wait(10);
    check("in this mode, pausing takes it off the list", !store.onlySites.length && chip.textContent === "Off here");
    pauseBox().click();
    await wait(10);
    check("and unpausing puts it back", store.onlySites.join() === "example.com" && chip.textContent === "On");
    await addSite("bar.org");
    newSites().click();
    await wait(10);
    check("turning new sites back on keeps the list, with these two on", listed().join() === "bar.org,example.com" && chip.textContent === "On" && store.onlySites.join() === "example.com,bar.org" && newSites().checked);
    // The list's search, switch, remove and export.
    const search = (value) => { const box = document.getElementById("site-search"); box.value = value; box.dispatchEvent(new Event("input", { bubbles: true })); return wait(10); };
    const rowSwitch = (site) => [...document.querySelectorAll("#site-list li")].find((li) => li.querySelector(".name").textContent === site).querySelector("input.switch");
    await search("BAR");
    check("search narrows the list, ignoring case", listed().join() === "bar.org");
    await search("zzz");
    check("and says when nothing matches", !listed().length && document.getElementById("site-empty").textContent.includes("Nothing matches"));
    await search("");
    check("clearing it brings the list back", listed().length === 2);
    rowSwitch("bar.org").click();
    await wait(10);
    check("a row's switch turns that site off: it moves to the off list", store.paused.join() === "bar.org" && store.onlySites.join() === "example.com" && !rowSwitch("bar.org").checked);
    check("and the export saves both, on and off", !document.getElementById("sites-export").disabled);
    document.querySelector("#site-list button").click();
    await wait(10);
    check("Remove takes a site out of both lists", listed().join() === "example.com" && !store.paused.length && store.onlySites.join() === "example.com");
    document.getElementById("sites-back").click();
    await tick();
    await wait(300);  // the page slides out first (motion.ts), so Settings is alone a moment later
    check("Back returns to Settings, which counts the sites", !document.getElementById("sites-back") && !!document.getElementById("open-general") && document.getElementById("open-sites").textContent.includes("Everywhere"));
    check("and focus returns to the Sites row", document.activeElement?.id === "open-sites", document.activeElement?.id);
    } catch (error) {
      if (error !== "done") check("the test ran to the end", false, error.stack);
    }
    const next = PHASES[PHASES.indexOf(phase) + 1];
    const all = JSON.parse(sessionStorage.getItem("popup-test-results") || "[]").concat(results.map((r) => (phase === "page" ? r : `${r} [${phase}]`)));
    if (next) {
      sessionStorage.setItem("popup-test-results", JSON.stringify(all));
      sessionStorage.setItem("popup-test-phase", next);
      location.reload();
      return;
    }
    sessionStorage.removeItem("popup-test-results");
    sessionStorage.removeItem("popup-test-phase");
    results.splice(0, results.length, ...all);
    const failed = results.filter((r) => r.startsWith("FAIL")).length;
    const pre = document.createElement("pre");
    pre.id = "results";
    pre.textContent = `${results.join("\n")}\nPOPUPTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
    pre.style.display = "none";
    document.body.append(pre);
  });
})();
