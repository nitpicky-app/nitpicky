// The pill's mic and its states, the live words, and where the text lands, in a real browser. demo.html?dictation
// (tests/run-page-tests.mjs does, with and without --reduced-motion). No microphone and no speech model: memory-stub.js stands in for storage, and this file for the
// service worker (what the page asks it is in `asked`; the events the offscreen page would send are fed to the page by hand).
(() => {
  const asked = [];
  let startReply = { ok: true, where: "browser", level: "b" };
  Object.assign(globalThis.chrome, {
    runtime: { sendMessage: async (m) => { asked.push(m); return m.type === "nitpicky-dictate" && m.action === "start" ? startReply : {}; }, onMessage: { addListener() {} } },
    extension: { inIncognitoContext: false },
  });
  // The clipboard: headless Chrome may refuse it, so a stand-in that keeps what was copied.
  const copied = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { copied.push(t); } } });

  addEventListener("load", async () => {
    if (globalThis.__dictShots) return;  // a screenshot run drives the page itself
    const wait = (ms) => new Promise((r) => setTimeout(r, ms));
    const until = async (ok, ms = 3000) => { for (let i = 0; i < ms / 20 && !ok(); i++) await wait(20); return ok(); };
    const results = [];
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const ui = document.getElementById("nitpicky-root").shadowRoot, $ = (s) => ui.querySelector(s);
    const pill = $(".pill"), mic = $(".mic-button");
    const plain = document.getElementById("plain"), rich = document.getElementById("rich"), scrolling = document.getElementById("scrolling");
    const store = globalThis.__nitpickyStorage, D = globalThis.__nitpickyDictation;
    const settle = () => ui.getAnimations().forEach((a) => { try { a.finish(); } catch {} });
    const event = (e) => D.event({ id: D.state()?.id, ...e });  // the service worker passes on the dictation's own id with every event
    const caretEnd = (el) => { el.focus(); if (el.setSelectionRange) el.setSelectionRange(el.value.length, el.value.length); else { const r = document.createRange(); r.selectNodeContents(el); r.collapse(false); getSelection().removeAllRanges(); getSelection().addRange(r); } };
    const startsOf = () => asked.filter((m) => m.type === "nitpicky-dictate" && m.action === "start");
    const press = async () => { mic.click(); await until(() => !!D.state()); await wait(30); };
    const live = (mode, level = "b") => store.set({ dictation: { on: true, level, live: mode } });
    const note = () => $(".pill-text").textContent;
    const words = () => [$(".dict-words .settled")?.textContent ?? "", $(".dict-words .guess")?.textContent ?? ""];
    const done = async () => { await until(() => !D.state()); await wait(20); };
    const reset = async () => { if (D.state()) { document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await done(); } asked.length = 0; copied.length = 0; settle(); };
    const original = plain.value;
    // The furthest right the pill's edge gets from the box's, frame by frame until its animations end, and where it rests: 8 px inside the box, or level with its edge when there is only room under it.
    const edge = () => pill.getBoundingClientRect().right - plain.getBoundingClientRect().right;
    const follow = async () => {
      let most = -Infinity;
      for (const end = performance.now() + 600; performance.now() < end;) { most = Math.max(most, edge()); await new Promise(requestAnimationFrame); }
      return { most, rest: edge() };
    };
    const inside = ({ most, rest }) => most < .5 && (Math.abs(rest + 8) < 1 || Math.abs(rest) < 1);

    try {
      plain.focus();
      await until(() => !pill.hidden);
      check("no mic while Dictation is off", mic.hidden);

      store.set({ dictation: { on: true, level: "b", live: "bar" } });
      caretEnd(plain);
      await until(() => !mic.hidden);
      settle();
      check("the mic shows beside the pill with Dictation on", !mic.hidden);
      const m = mic.getBoundingClientRect(), p = pill.getBoundingClientRect();
      check("it sits left of the pill, on its middle line, apart from it", m.right <= p.left && p.left - m.right < 12 && Math.abs(m.top + m.height / 2 - (p.top + p.height / 2)) < 2, JSON.stringify([m, p]));
      check("and is a labelled button", mic.tagName === "BUTTON" && mic.getAttribute("aria-label") === "Dictate");

      // ---- In the bar and small: while it grows, shrinks and changes state, the pill never passes the box's right edge
      for (const mode of ["bar", "type"]) {
        live(mode);
        await wait(60);
        mic.click();
        await until(() => !!D.state());
        await wait(50);
        event({ state: "listening", level: .5, seconds: 0 });  // while the bar is still growing
        const start = await follow();
        check(`${mode}: the bar stays in its corner when listening starts at once`, inside(start), JSON.stringify(start));
        if (mode === "bar") {
          const [bar, box, p, clock, stop] = [pill, $(".dict-words"), $(".dict-words p"), $(".dict-clock"), $(".dict-stop")].map((e) => e.getBoundingClientRect());
          const middle = (r) => r.top + r.height / 2;
          check("with a short line the clock and the stop button are at the bar's right end", bar.right - stop.right < 12 && stop.left - clock.right < 14, `${bar.right} ${stop.right} ${clock.right}`);
          check("and one line sits in the middle of the bar", Math.abs(middle(p) - middle(box)) < 1 && Math.abs(middle(p) - middle(bar)) < 1.5, `${middle(p)} ${middle(box)} ${middle(bar)}`);
          event({ state: "listening", level: .5, seconds: 5, settled: "one more word ".repeat(20), guessing: "" });
          await wait(300);
        }
        event({ state: "writing" });
        await wait(20);
        if (mode === "bar") {
          const [box, p] = [$(".dict-words"), $(".dict-words p")].map((e) => e.getBoundingClientRect());
          check("after scrolled words, Writing… is in the middle at once", $(".dict-words p").textContent === "Writing…" && Math.abs(p.top + p.height / 2 - box.top - box.height / 2) < 1, `${p.top} ${p.height} ${box.top} ${box.height}`);
        }
        await wait(20);
        event({ state: "result", text: "Yes.", level: "b" });
        const end = await follow();
        check(`${mode}: and when the text goes in`, inside(end) && !D.state(), JSON.stringify(end));
        plain.value = original;
        plain.dispatchEvent(new Event("input", { bubbles: true }));
        await wait(700);
        caretEnd(plain);
        await until(() => !mic.hidden);
      }
      live("bar");
      await wait(60);
      await reset();

      // ---- In the bar
      await press();
      const start = startsOf()[0];
      check("clicking the mic asks the service worker to start, with the saved mode and level", startsOf().length === 1 && start.live === "bar" && start.level === "b", JSON.stringify(startsOf()));
      check("the pill becomes the recording bar: wider, with the words, and the mic goes", pill.classList.contains("dictating") && pill.classList.contains("words") && mic.hidden);
      settle();
      check("the bar has a fixed size for the words (no jumps)", pill.getBoundingClientRect().height === 58 && pill.getBoundingClientRect().width > 250, JSON.stringify(pill.getBoundingClientRect()));
      check("the microphone is starting until audio arrives", $(".dict-words .quiet")?.textContent === "Starting…");
      event({ state: "listening", level: 0, seconds: 0 });
      check("it says listening, quietly, until words come", $(".dict-words .quiet")?.textContent === "Listening…");
      event({ state: "listening", level: 0, seconds: 1, liveOff: true });
      check("live words that ended on a slow computer are said", $(".dict-words .quiet")?.textContent === "Too slow to show your words live. The text comes when you stop.");
      event({ state: "listening", level: 0.7, seconds: 3.4, settled: "hello", guessing: "wor" });
      check("the clock follows the recording", $(".dict-clock").textContent === "0:03");
      check("settled words solid, guessed words lighter", words().join("|") === "hello|wor" && getComputedStyle($(".dict-words .guess")).opacity === "0.62", words().join("|") + " " + getComputedStyle($(".dict-words .guess")).opacity);
      check("the label says how to stop", pill.getAttribute("aria-label").includes("Click to stop"), pill.getAttribute("aria-label"));
      const wave = $(".dict-wave");
      if (reduced) {
        check("under reduced motion: no wave, a still dot", getComputedStyle(wave).display === "none" && pill.classList.contains("still") && getComputedStyle($(".dict-rec")).display !== "none");
        check("under reduced motion: nothing runs in the pill", pill.getAnimations({ subtree: true }).length === 0);
      } else {
        await wait(250);
        const heights = [...wave.querySelectorAll("i")].map((b) => parseFloat(b.style.height));
        check("the wave's bars follow the sound", heights.length === 5 && heights.every((h) => h > 4) && getComputedStyle(wave).display !== "none", JSON.stringify(heights));
        event({ state: "listening", level: 0, seconds: 3.5, settled: "hello", guessing: "wor" });
        await wait(600);
        check("and settle back in silence", [...wave.querySelectorAll("i")].every((b) => parseFloat(b.style.height) < 6));
      }
      event({ state: "listening", level: 0.2, seconds: 5, settled: "hello world how are you doing today my friend and then we", guessing: "go to the market to buy some bread and milk" });
      await wait(30);
      const box = $(".dict-words"), line = $(".dict-words p");
      check("only two lines show: the box keeps its height and the older words lift out", box.clientHeight === 36 && line.offsetHeight > 36 && box.classList.contains("scrolled") && line.style.transform.includes("translateY(-"), `${box.clientHeight} ${line.offsetHeight} ${line.style.transform}`);
      event({ state: "writing" });
      check("on release it says Writing…", pill.classList.contains("writing") && $(".dict-words .quiet")?.textContent === "Writing…");
      check("and the pill label says so", pill.getAttribute("aria-label").startsWith("Writing"), pill.getAttribute("aria-label"));
      event({ state: "result", text: "Hello world, how are you?", level: "b" });
      await done();
      check("the cleaned text is typed at the caret, with a space before it", plain.value === `${original} Hello world, how are you?`, plain.value.slice(-60));
      check("the pill goes back to normal", !pill.classList.contains("dictating") && !pill.classList.contains("words"));
      await wait(100);
      check("and the mic comes back", !mic.hidden);

      // a rich editor, a caret in the middle
      await reset();
      rich.focus();
      const text = rich.querySelector("p").firstChild;
      const r = document.createRange(); r.setStart(text, 3); r.collapse(true); getSelection().removeAllRanges(); getSelection().addRange(r);
      await until(() => !mic.hidden);
      await press();
      event({ state: "result", text: "really", level: "b" });
      await done();
      check("in a rich editor it lands at the caret, with a space on each side", rich.textContent.startsWith("We really cant"), rich.textContent.slice(0, 30));

      // ---- end states
      await reset();
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      event({ state: "nothing" });
      await done();
      check("a quiet recording says so and types nothing", note() === "Didn't hear anything." && plain.value === `${original} Hello world, how are you?`, note());
      await wait(3700);
      check("the note goes away by itself", note() !== "Didn't hear anything.");

      await press();
      event({ state: "error", message: "No microphone was found." });
      await done();
      check("an error shows its words in the pill", note() === "No microphone was found.", note());
      check("with Troubleshoot, in its name too", pill.classList.contains("fixable") && getComputedStyle($(".pill-fix")).display !== "none" && pill.getAttribute("aria-label") === "No microphone was found. Troubleshoot.", pill.getAttribute("aria-label"));
      pill.click();
      check("which opens dictation's page", JSON.stringify(asked.at(-1)) === '{"type":"nitpicky-fix","part":"dictation"}' && $(".dash-card").hidden, JSON.stringify(asked.at(-1)));
      check("and the pill is itself again", !pill.classList.contains("fixable"));
      await wait(3700);

      // ---- Escape
      await reset();
      await press();
      event({ state: "listening", level: 0.4, seconds: 1, settled: "abc", guessing: "" });
      const before = plain.value;
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await done();
      check("Escape cancels: the service worker is told, nothing is written", asked.some((m) => m.action === "cancel") && plain.value === before && !pill.classList.contains("dictating"));

      // ---- Type them into the app
      await reset();
      live("type");
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      check("in type mode the pill is the small bar, not the wide one", pill.classList.contains("dictating") && !pill.classList.contains("words") && startsOf()[0].live === "type");
      event({ state: "listening", level: 0.5, seconds: 1, liveOff: true });
      check("in type mode a slow computer's line gets the wide bar", pill.classList.contains("words") && $(".dict-words .quiet")?.textContent.startsWith("Too slow"));
      event({ state: "listening", level: 0.5, seconds: 1 });
      check("and only then", !pill.classList.contains("words"));
      event({ state: "listening", level: 0.5, seconds: 1, settled: "um so good", guessing: "morn" });
      await wait(30);
      check("settled words are typed into the field, fillers dropped, guesses not", plain.value === `${original} so good`, plain.value.slice(-30));
      event({ state: "listening", level: 0.5, seconds: 2, settled: "um so good morning everyone", guessing: "" });
      await wait(30);
      check("and the next settled words follow", plain.value === `${original} so good morning everyone`, plain.value.slice(-40));
      event({ state: "writing" });
      event({ state: "result", text: "So good morning, everyone.", level: "b" });
      await done();
      check("on release the typed span is replaced by the cleaned text", plain.value === `${original} So good morning, everyone.`, plain.value.slice(-40));

      // the field changed under the typed words: they stay, and the pill says so
      await reset();
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "hello there", guessing: "" });
      await wait(30);
      plain.value = plain.value.replace("hello there", "hello THERE");
      plain.dispatchEvent(new Event("input", { bubbles: true }));
      event({ state: "result", text: "Hello there.", level: "b" });
      await done();
      check("a field that changed keeps what was typed and says so, with the cleaned text on the clipboard",
        plain.value === `${original} hello THERE` && note() === "Kept as typed. The cleaned text is on the clipboard." && copied.at(-1) === "Hello there.", plain.value.slice(-30) + " | " + note() + " | " + copied.at(-1));
      await wait(3700);

      // Every message and event has the dictation's id; an event of another dictation is ignored; a watchdog ends a page that goes silent
      await reset();
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      const mine = D.state().id;
      check("the dictation has an id, and the start message carries it", typeof mine === "string" && mine.length >= 8 && startsOf().at(-1).id === mine, JSON.stringify(startsOf().at(-1)));
      D.event({ id: "an-older-dictation", state: "result", text: "stale words", level: "b" });
      D.event({ id: "an-older-dictation", state: "error", message: "stale error" });
      D.event({ state: "cancelled" });
      await wait(60);
      check("events of another dictation (or none) end nothing and type nothing", !!D.state() && plain.value === original, `${JSON.stringify(D.state())} ${plain.value.slice(-20)}`);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await done();
      const cancels = asked.filter((m) => m.type === "nitpicky-dictate" && m.action === "cancel");
      check("Escape's cancel message carries the id too", cancels.length === 1 && cancels[0].id === mine, JSON.stringify(cancels));

      // a page that stops answering (the offscreen document died): the bar ends with a plain error, in "Listening" and in "Writing" alike
      for (const phase of ["listening", "writing"]) {
        await reset();
        D.limits[phase] = 250;
        await press();
        event({ state: "listening", level: 0.5, seconds: 1, settled: "", guessing: "" });
        if (phase === "writing") event({ state: "writing" });
        const began = Date.now();
        await until(() => !D.state(), 3000);
        check(`${phase}: no event for a while ends the dictation with a plain error`, !D.state() && note() === "Dictation stopped answering. Try again." && Date.now() - began < 2500, `${JSON.stringify(D.state())} ${note()}`);
        check(`${phase}: and tells the offscreen page to let the microphone go`, asked.some((m) => m.type === "nitpicky-dictate" && m.action === "cancel"), JSON.stringify(asked.slice(-3)));
        D.limits[phase] = phase === "listening" ? 30_000 : 120_000;
        await wait(3700);
      }

      // focus moves to another field: typing stops, the rest goes to the clipboard, not into the new field
      await reset();
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "first", guessing: "" });
      await wait(30);
      const scrollingBefore = scrolling.value;
      scrolling.focus();
      await wait(250);
      event({ state: "listening", level: 0.5, seconds: 2, settled: "first second", guessing: "" });
      event({ state: "result", text: "First second.", level: "b" });
      await wait(100);
      check("focus moved: nothing goes into the new field", scrolling.value === scrollingBefore);
      check("the rest goes to the clipboard", copied.length === 1 && copied[0].includes("second") && note() === "Copied. Paste it where you want it.", JSON.stringify(copied) + " | " + note());
      check("the old field keeps only what was typed before", plain.value === `${original} first`, plain.value.slice(-30));
      await wait(3700);

      // Escape removes what was typed, through the same check
      await reset();
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "remove me", guessing: "" });
      await wait(30);
      const typed = plain.value !== original;
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await done();
      check("Escape in type mode removes what was typed", typed && plain.value === original, plain.value.slice(-30));

      // level a: the raw words are typed, and nothing is replaced on release
      await reset();
      live("type", "a");
      plain.value = original;
      caretEnd(plain);
      await until(() => !mic.hidden);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "um okay then", guessing: "" });
      await wait(30);
      check("'Exactly as I said it' types the raw settled words", plain.value === `${original} um okay then`, plain.value.slice(-30));
      event({ state: "result", text: "um okay then so", level: "a" });
      await done();
      check("and only adds what came after", plain.value === `${original} um okay then so`, plain.value.slice(-30));

      // type mode with the caret in the middle of a line: the words go in before the rest, joined with a space, and Escape takes the space out too
      await reset();
      plain.value = "We cant go";
      plain.focus();
      plain.setSelectionRange(3, 3);
      await until(() => !mic.hidden);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "really", guessing: "" });
      await wait(30);
      event({ state: "listening", level: 0.5, seconds: 2, settled: "really truly", guessing: "" });
      await wait(30);
      check("typed mid-line: words before the rest, a space between", plain.value === "We really truly cant go", plain.value);
      event({ state: "result", text: "Really, truly.", level: "b" });
      await done();
      check("and replaced there on release", plain.value === "We Really, truly. cant go", plain.value);
      plain.value = "We cant go";
      plain.setSelectionRange(3, 3);
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "really", guessing: "" });
      await wait(30);
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await done();
      check("Escape mid-line puts the text back exactly", plain.value === "We cant go", plain.value);

      // ---- Voice commands and email layout: commands act on the last dictation only, show their note with Undo at once, and Undo is one click or Ctrl+Shift+Z
      const say = async (text, level = "b") => { await press(); event({ state: "result", text, level }); await done(); };
      const undoShown = () => { const u = $(".pill-undo"); return !!u && getComputedStyle(u).display !== "none"; };
      const fresh = async (mode = "bar", layout) => { await reset(); store.set({ dictation: { on: true, level: "b", live: mode, ...(layout ? { layout } : {}) } }); plain.value = ""; caretEnd(plain); await until(() => !mic.hidden); };
      await fresh();
      await say("I love you all.");
      check("commands: the first dictation lands as always", plain.value === "I love you all." && !undoShown(), plain.value);
      await say("Delete everything after love.");
      check("a command edits the last dictation at once, and the note says what changed, with Undo", plain.value === "I love." && note() === "Deleted 'you all'" && undoShown(), plain.value + " | " + note());
      check("the pill says how to undo, for a screen reader too", pill.getAttribute("aria-label").includes("Undo") && pill.getAttribute("aria-label").includes("Ctrl+Shift+Z"), pill.getAttribute("aria-label"));
      pill.click();
      await wait(40);
      check("one click on the pill undoes it, through the checked replacement", plain.value === "I love you all." && note() === "Undone" && !undoShown(), plain.value + " | " + note());
      await say("Replace love with like.");
      check("replace works on the last dictation", plain.value === "I like you all." && note() === "Replaced 'love' with 'like'" && undoShown(), plain.value + " | " + note());
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Z", code: "KeyZ", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
      await wait(40);
      check("Ctrl+Shift+Z undoes it from the keyboard", plain.value === "I love you all." && note() === "Undone", plain.value + " | " + note());
      await say("Delete everything after banana.");
      check("X not found: nothing changes, the note says so, and there is nothing to undo", plain.value === "I love you all." && note() === "Couldn't find 'banana'" && !undoShown(), plain.value + " | " + note());
      await say("New line.");
      check("New line puts a line break at the caret, with no stray space", plain.value === "I love you all.\n" && note() === "New line" && undoShown(), JSON.stringify(plain.value) + " | " + note());
      await say("Delete that.");
      check("after a line break there is no dictation to delete: 'delete that' says so and changes nothing", plain.value === "I love you all.\n" && note() === "Nothing to delete", JSON.stringify(plain.value) + " | " + note());
      await fresh();
      await say("I love you all.");
      await say("Delete that.");
      check("'delete that' said alone removes the last dictation, with Undo", plain.value === "" && note() === "Deleted 'I love you all'" && undoShown(), JSON.stringify(plain.value) + " | " + note());
      pill.click();
      await wait(40);
      check("and Undo brings it back", plain.value === "I love you all.", plain.value);
      // spoken undo
      await fresh();
      await say("I love you all.");
      await say("Delete everything after love.");
      await say("Undo.");
      check("saying 'undo' reverts the last command", plain.value === "I love you all." && note() === "Undone", plain.value + " | " + note());
      await say("Undo.");
      check("'undo' with nothing to undo says so", plain.value === "I love you all." && note() === "Nothing to undo", plain.value + " | " + note());
      // a field changed by hand is never changed by a command
      await fresh();
      await say("Hello there.");
      plain.value += " Okay";
      plain.dispatchEvent(new Event("input", { bubbles: true }));
      caretEnd(plain);
      await until(() => !mic.hidden);
      await say("Delete that.");
      check("text typed by hand after a dictation is never deleted by a command", plain.value === "Hello there. Okay" && note() === "Nothing to delete", plain.value + " | " + note());
      await say("Replace hello with goodbye.");
      check("nor replaced in: the words stay as plain text, and the hand-typed line is untouched", plain.value === "Hello there. Okay Replace hello with goodbye.", plain.value);
      // type-into-the-app mode: the words are typed as said, and the command still lands on the last dictation
      await fresh("type");
      await say("I love you all.");
      await press();
      event({ state: "listening", level: 0.5, seconds: 1, settled: "delete everything after love", guessing: "" });
      await wait(30);
      event({ state: "result", text: "Delete everything after love.", level: "b" });
      await done();
      check("in type mode the typed command words are replaced by the command's effect", plain.value === "I love." && note() === "Deleted 'you all'" && undoShown(), plain.value + " | " + note());
      pill.click();
      await wait(40);
      check("and Undo puts the last dictation back", plain.value === "I love you all.", plain.value);
      // email layout
      await fresh("bar", "always");
      await say("Hi John how are you");
      check("with 'Always', a greeting gets its comma and a blank line", plain.value === "Hi John,\n\nHow are you" && note() === "Laid out as an email" && undoShown(), JSON.stringify(plain.value) + " | " + note());
      pill.click();
      await wait(40);
      check("and Undo puts the words back as said", plain.value === "Hi John how are you", JSON.stringify(plain.value));
      await fresh("bar", "auto");
      await say("Hi John how are you");
      check("with 'Automatic', a site that is not a mail site is left alone", plain.value === "Hi John how are you" && !undoShown(), plain.value);
      await fresh("bar", "off");
      await say("Hi John how are you");
      check("with 'Off', nothing is laid out", plain.value === "Hi John how are you", plain.value);
      // the Undo note lasts 5 s (a plain note 3.5 s)
      await fresh();
      await say("I love you all.");
      await say("Delete everything after love.");
      await wait(3700);
      check("the Undo note is still there after 3.7 s", undoShown() && note() === "Deleted 'you all'", note());
      await wait(1600);
      check("and goes by itself after 5 s, with no Undo", !undoShown() && note() !== "Deleted 'you all'", note());
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Z", code: "KeyZ", ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }));
      await wait(40);
      check("Ctrl+Shift+Z does nothing once the note has gone (it stays the page's redo)", plain.value === "I love.", plain.value);
      await fresh();

      // ---- the gates
      await reset();
      live("bar");
      plain.value = original;
      const pw = document.createElement("textarea");
      pw.setAttribute("autocomplete", "new-password");
      pw.style.cssText = "width:300px;height:60px";
      document.body.append(pw);
      pw.focus();
      await wait(250);
      check("no mic in a password field", mic.hidden);
      pw.remove();
      plain.focus();
      await until(() => !mic.hidden);
      store.set({ paused: [location.hostname] });
      await wait(150);
      await D.start();
      check("no mic on a site turned off, and recording is refused", mic.hidden && !D.state() && startsOf().length === 0, `${mic.hidden} ${JSON.stringify(D.state())} ${startsOf().length}`);
      store.set({ paused: [] });
      plain.blur();
      plain.focus();
      await until(() => !mic.hidden);
      store.set({ dictation: { on: false } });
      await wait(100);
      check("turning Dictation off removes the mic", mic.hidden);
    } catch (error) {
      check("the page test ran to the end", false, String(error?.stack || error));
    }
    const box = document.createElement("pre");
    box.id = "results";
    const bad = results.filter((x) => x.startsWith("FAIL")).length;
    box.textContent = `${results.join("\n")}\nSELFTEST ${bad ? "FAILED" : "PASSED"}: ${results.length - bad}/${results.length}`;
    document.body.append(box);
  });
})();
