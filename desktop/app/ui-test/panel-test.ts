// The suggestions panel's page tests, in headless Chrome against a stand-in for Tauri's invoke (@tauri-apps/api/mocks): its views, its tabs, the
// counts, Accept, Dismiss, Add to dictionary, Accept all, Never check this box, the selection views and their buttons, History and Restore.
// Run by tests/panel-page.test.mjs (npm test). Prints one line per test into <pre id="results">.
// With ?shot=<name> (and &theme=dark|light) it shows that screen with a fuller fixture and runs no tests: the screenshots (scripts/panel-shots.mjs).
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { flushSync, mount, unmount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../ui/scrollbars.css";
import "../../../extension/styles/motion.css";
import Panel from "../ui/Panel.svelte";
import Pill from "../ui/Pill.svelte";

type Call = [string, any];
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const REDUCED = matchMedia("(prefers-reduced-motion: reduce)").matches;
const rec = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const eq = (a: unknown, b: unknown, what: string) => { if (!rec(a, b)) throw new Error(`${what}: got ${JSON.stringify(a)}, wanted ${JSON.stringify(b)}`); };
const ok = (v: unknown, what: string) => { if (!v) throw new Error(what); };

// --- the stand-in for the Rust side
const TEXT = "She go to school every day. Their is a cat on teh mat, and it purrs. Nobody minds.";
const backend = {
  calls: [] as Call[], text: TEXT as string | null, selection: null as string | null, readAloud: false, ignored: [] as { key: string }[],
  neverRefuses: "", rewrite: null as any, layouts: [] as number[],
  // Read aloud's answer waits for the test (the engine hasn't replied), or fails with this.
  holdRead: null as Promise<null> | null, readFails: "",
  // Replace and Copy likewise: held (no reply yet), or failing with this.
  holdReplace: null as Promise<null> | null, copyFails: "",
};
const calls = (cmd: string) => backend.calls.filter(([c]) => c === cmd).map(([, a]) => a);
mockIPC((cmd, args: any) => {
  backend.calls.push([cmd, args]);
  switch (cmd) {
    case "field_text_now": return { text: backend.text, selection: backend.selection, inside: 0 };
    case "get_settings": return { readAloud: backend.readAloud, ignored: backend.ignored };
    case "save_settings": if (args.change.ignored) backend.ignored = args.change.ignored; return [];
    case "never_box": if (backend.neverRefuses) throw backend.neverRefuses; return null;
    case "layout": backend.layouts.push(args.height); (window as any).__height = args.height; return null;
    case "read_aloud": if (backend.readFails) throw backend.readFails; return backend.holdRead;
    case "rewrite_selection": return backend.rewrite;
    case "replace_selection": return backend.holdReplace;
    case "copy_text": if (backend.copyFails) throw backend.copyFails; return null;
    case "get_theme": return { floating: "light", page: null };
    default: return null;
  }
}, { shouldMockEvents: true });

const entry = (id: number, original: string, replacement: string, kind: string | null = "grammar", reason = "A grammar fix.", over: Record<string, unknown> = {}) =>
  ({ id, original, replacement, reason, kind, rule: null, start: id * 20, key: `key-${id}`, context: "", ...over });
const THREE = () => [entry(1, "She go", "She goes", "grammar", "Subject-verb agreement."), entry(2, "Their is", "There is", "grammar", "Their is a possessive."), entry(3, "teh", "the", "spelling", "Spelling: a common misspelling.")];
const update = (items: any[], over: Record<string, unknown> = {}) => emit("update", { items, status: { Done: { partial: false } }, notice: null, edited: false, stale: [], ...over });

// --- the page
type Mounted = { stop: () => void };
function start(): Mounted {
  backend.calls = []; backend.text = TEXT; backend.selection = null; backend.readAloud = false; backend.ignored = []; backend.neverRefuses = ""; backend.rewrite = null; backend.layouts = []; backend.holdRead = null; backend.readFails = ""; backend.holdReplace = null; backend.copyFails = "";
  const root = document.createElement("div");
  document.getElementById("app")!.append(root);
  const app = mount(Panel, { target: root });
  return { stop: () => { unmount(app); root.remove(); } };
}
async function until<T>(f: () => T | null | undefined | false, what: string, ms = 3000): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() > end) throw new Error(`never saw: ${what}`);
    await sleep(15);
  }
}
const q = <E extends Element = HTMLElement>(sel: string) => document.querySelector<E>(sel);
const qa = (sel: string) => [...document.querySelectorAll<HTMLElement>(sel)];
const byText = (sel: string, text: string | RegExp) => qa(sel).find((e) => (typeof text === "string" ? e.textContent?.trim() === text : text.test(e.textContent ?? ""))) ?? null;
const btn = (name: string, id?: number) => q<HTMLButtonElement>(`[data-button="${name}"]${id === undefined ? "" : `[data-id="${id}"]`} button`);
async function click(el: HTMLElement | null | (() => HTMLElement | null), what: string) {
  const e = typeof el === "function" ? await until(el, what) : el ?? await until(() => null, what);
  e.click();
  await sleep(20);
}
async function open(items: any[] = THREE(), side = "above", selection: any = null) {
  await emit("panel-open", { x: 100, y: 300, side, selection });
  await until(() => q(".panel.open"), "the panel open");
  if (!selection) await update(items);
  await sleep(30);
}
const rows = () => qa(".item");
const chip = () => q("#chip")?.textContent?.trim();
const tabButton = (name: string) => q<HTMLButtonElement>(`[data-tab="${name}"]`)!;
const view = (over: Record<string, unknown> = {}) => ({
  original: "She go to school. Their is a cat.", fixed: "She goes to school. There is a cat.", fixes: 2, notice: null, extras: [], start: null,
  parts: [{ text: "She ", was: null }, { text: "goes", was: "go" }, { text: " to school. ", was: null }, { text: "There is", was: "Their is" }, { text: " a cat.", was: null }], ...over,
});

// --- the tests
const tests: [string, () => Promise<void>][] = [
  ["the grow origin follows the panel when it is resized after opening", async () => {
    await open();
    const panel = q(".panel")!;
    const height = panel.style.height;
    try {
      panel.style.height = "120px";
      const y = parseFloat(getComputedStyle(panel).transformOrigin.split(" ")[1]!);
      ok(y <= panel.offsetHeight, "origin outside the resized panel: " + y);
    } finally { panel.style.height = height; }
  }],
  ["it opens with the header, the count chip, the tabs and one card per suggestion with Accept, Dismiss and Add to dictionary where it applies", async () => {
    await open();
    eq(chip(), "3 suggestions", "the chip");
    eq(qa('[role="tab"]').map((t) => t.firstChild?.textContent?.trim()), ["Suggestions", "Stats", "History"], "the tabs");
    eq(tabButton("suggestions").getAttribute("aria-selected"), "true", "Suggestions is selected");
    eq(rows().length, 3, "the cards");
    ok(q('svg[aria-label="Nitpicky"]'), "the wordmark");
    eq(q(".types")?.textContent, "Grammar 2 · Spelling 1", "the type counts");
    eq(["accept", "dismiss", "word"].map((n) => qa(`[data-button="${n}"]`).length), [3, 3, 1], "Accept and Dismiss on each, Add to dictionary on the spelling one");
    ok(rows()[2]!.textContent!.includes("Add to dictionary"), "Add to dictionary is on the spelling card");
    ok(rows()[0]!.textContent!.includes("She go") && rows()[0]!.textContent!.includes("She goes") && rows()[0]!.textContent!.includes("Subject-verb agreement."), "the change and its reason");
    ok(byText("button", "Accept all"), "Accept all");
    ok(byText("button", "Never check this box"), "Never check this box");
    eq(q("#chip")?.getAttribute("data-dot"), "some", "the dot");
  }],
  ["a rule's Tip line shows its cardTip under the reason, and a rule without one shows none", async () => {
    await open([entry(1, "a", "an", "grammar", "A before a vowel.", { rule: "capitals" })]);
    const tip = q(".tip");
    ok(!!tip && /^Tip:/.test(tip.textContent!.trim()), "a Tip line starts with its label");
    ok(!tip!.textContent!.includes("Off by default"), "the card tip, not the settings tip");
  }],
  ["a rule without a cardTip shows no Tip line", async () => {
    await open([entry(1, "a", "an", "grammar", "A before a vowel.", { rule: "a-an" })]);
    ok(!q(".tip"), "no card tip for a rule without one");
  }],
  ["Accept sends accept with the id, the card collapses out, and the fix is in History", async () => {
    await open();
    await click(btn("accept", 2), "Accept on the second card");
    eq(calls("accept"), [{ id: 2 }], "accept called");
    await until(() => rows().length === 2, "the card gone");
    eq(chip(), "2 suggestions", "the chip follows");
    await click(tabButton("history"), "History");
    await until(() => q("[data-history]"), "History");
    ok(byText(".row", /Their is.*There is/), "the fix in Fixed");
    eq(tabButton("history").querySelector(".count")?.textContent, "1", "the History count");
  }],
  ["Dismiss sends dismiss, the card goes, and History lists it with Restore, which takes it out of the settings' list", async () => {
    await open();
    backend.ignored = [{ key: "key-1" }, { key: "other" }];
    await click(btn("dismiss", 1), "Dismiss on the first card");
    eq(calls("dismiss"), [{ id: 1 }], "dismiss called");
    await until(() => rows().length === 2, "the card gone");
    await click(tabButton("history"), "History");
    await click(() => btn("restore") ?? null, "Restore");
    await until(() => calls("save_settings").length === 1, "the settings saved");
    eq(calls("save_settings")[0], { change: { ignored: [{ key: "other" }] } }, "the list without it");
    await until(() => !byText(".row", /She go/) && q('[role="status"]'), "it left the Dismissed list and says so");
    ok(/Restored/.test(q('[data-history] [role="status"]')!.textContent!), "the note");
  }],
  ["Add to dictionary sends add_word", async () => {
    await open();
    await click(btn("word", 3), "Add to dictionary");
    eq(calls("add_word"), [{ id: 3 }], "add_word called");
    await until(() => rows().length === 2, "the card gone");
  }],
  ["Accept all accepts the last one first, each after the recheck of the one before, and Accept and Dismiss are off meanwhile", async () => {
    await open();
    await click(byText("button", "Accept all"), "Accept all");
    eq(calls("accept"), [{ id: 3 }], "the last in the text first");
    ok(byText("button", "Accept all")?.hasAttribute("disabled") ?? true, "Accept all is off while it runs");
    // The recheck starts and answers with the other two (new ids), then the next goes.
    await update([], { status: "Checking" });
    await update([entry(11, "She go", "She goes"), entry(12, "Their is", "There is")]);
    await until(() => calls("accept").length === 2, "the next accept");
    eq(calls("accept")[1], { id: 12 }, "then the one before it");
    await update([], { status: "Checking" });
    await update([entry(21, "She go", "She goes")]);
    await until(() => calls("accept").length === 3, "the last accept");
    eq(calls("accept")[2], { id: 21 }, "then the first");
    await update([], { status: "Checking" });
    await update([]);
    await sleep(50);
    eq(calls("accept").length, 3, "no more");
  }],
  ["Accept all leaves out a suggestion that wasn't on the list when it was clicked", async () => {
    await open([entry(1, "a", "an"), entry(2, "b", "c")]);
    await click(byText("button", "Accept all"), "Accept all");
    await update([], { status: "Checking" });
    await update([entry(5, "a", "an"), entry(6, "new", "newer")]);
    await until(() => calls("accept").length === 2, "the second accept");
    eq(calls("accept")[1], { id: 5 }, "only the one that was there");
    await update([], { status: "Checking" });
    await update([entry(7, "new", "newer")]);
    await sleep(80);
    eq(calls("accept").length, 2, "the new one is left for the writer");
  }],
  ["what Nitpicky isn't sure of waits behind a button, and Accept all never takes it", async () => {
    await open([], "above");
    ok(!btn("unsure"), "no button without any");
    await update([entry(1, "She go", "She goes"), entry(2, "Their is", "There is")], { unsure: 1, unsure_shown: false });
    eq(btn("unsure")?.textContent?.trim(), "Show 1 unsure fix", "the button");
    await click(btn("unsure"), "Show");
    eq(calls("show_unsure"), [{ on: true }], "asked for");
    eq(btn("unsure")?.textContent?.trim(), "Hide unsure fixes", "the click shows at once");
    const all = [entry(1, "She go", "She goes"), entry(3, "in", "on", "maybe"), entry(2, "Their is", "There is")];
    await update(all, { unsure: 1, unsure_shown: true });
    ok(rows()[1]!.textContent!.includes("Maybe") && rows()[1]!.querySelector(".type.clarity"), "it is amber and says Maybe");
    ok(byText("button", "Accept 2"), "Accept says how many it takes");
    await update([], { status: "Checking" });
    ok(btn("unsure"), "the button stays while the text is rechecked");
    await update(all.slice(1, 2), { unsure: 1, unsure_shown: true });
    await until(() => !btn("accept-all"), "nothing to accept at once");
    await click(btn("unsure"), "Hide");
    eq(calls("show_unsure").at(-1), { on: false }, "hidden again");
    await until(() => rows().length === 0, "gone at once");
  }],
  ["Accept all waits while the text is edited, and a button is off while it is edited or rechecked", async () => {
    await open();
    await update(THREE(), { edited: true });
    ok(btn("accept", 1)!.disabled && btn("dismiss", 1)!.disabled, "buttons off while edited");
    await update(THREE(), { status: "Checking" });
    ok(btn("accept", 1)!.disabled, "buttons off while checking");
    eq(rows().length, 3, "the list is kept meanwhile");
    await update(THREE());
    ok(!btn("accept", 1)!.disabled, "on again");
  }],
  ["Accept all ends when the writer types, and does not resume once the recheck lands", async () => {
    await open();
    await click(byText("button", "Accept all"), "Accept all");
    eq(calls("accept"), [{ id: 3 }], "the first accept");
    await update([], { status: "Checking" });
    await update([entry(11, "She go", "She goes"), entry(12, "Their is", "There is")], { edited: true });
    await sleep(50);
    await update([entry(21, "She go", "She goes"), entry(22, "Their is", "There is")]);
    await sleep(80);
    eq(calls("accept").length, 1, "the writer typed: no more accepts");
    await click(byText("button", "Accept all"), "Accept all again");
    eq(calls("accept").length, 2, "Accept all can be pressed again");
  }],
  ["a card whose words were changed is dimmed", async () => {
    await open();
    await update(THREE(), { edited: true, stale: [2] });
    ok(rows()[1]!.classList.contains("dimmed") && !rows()[0]!.classList.contains("dimmed"), "the second is dimmed");
  }],
  ["Never check this box sends never_box and the panel shrinks away and asks Rust to hide it; a refusal says why and the panel stays", async () => {
    await open();
    backend.neverRefuses = "Nitpicky can't tell this box from the others.";
    await click(byText("button", "Never check this box"), "Never check this box");
    await until(() => q('.foot [role="status"]'), "the reason");
    eq(q('.foot [role="status"]')!.textContent, "Nitpicky can't tell this box from the others.", "says why");
    eq(calls("close_panel").length, 0, "it stays");
    backend.neverRefuses = "";
    await click(byText("button", "Never check this box"), "Never check this box again");
    await until(() => calls("close_panel").length === 1, "close_panel after the shrink");
    eq(calls("never_box").length, 2, "asked twice");
  }],
  ["panel-close shrinks it and then asks Rust to hide the window (at once under reduced motion)", async () => {
    await open();
    await emit("panel-close");
    await until(() => q(".panel.closing") || REDUCED, "closing");
    if (!REDUCED) ok(parseFloat(getComputedStyle(q(".panel")!).animationDuration) <= 0.2, "no longer than 200 ms");
    await until(() => calls("close_panel").length === 1, "close_panel");
  }],
  ["it slides in from the pill's side and fades; under reduced motion it shows with no animation", async () => {
    for (const [side, x, y] of [["above", "0px", "10px"], ["below", "0px", "-10px"], ["right", "-10px", "0px"], ["left", "10px", "0px"]] as const) {
      await emit("panel-open", { x: 100, y: 300, side, selection: null });
      await until(() => q(".panel.open"), "open");
      const panel = q(".panel")!;
      eq([panel.style.getPropertyValue("--from-x"), panel.style.getPropertyValue("--from-y")], [x, y], `${side}: slides from the pill`);
      eq(getComputedStyle(panel).animationName, REDUCED ? "none" : "panel-in", `${side}: the animation`);
      ok(REDUCED || parseFloat(getComputedStyle(panel).animationDuration) <= 0.25, "250 ms at most");
      await emit("panel-close");
      await until(() => calls("close_panel").length > 0 || !q(".panel.open"), "closed");
      backend.calls = [];
    }
  }],
  ["the empty states say what is going on, with plain words", async () => {
    await open([]);
    eq(q(".empty")?.textContent, "Nothing to fix", "nothing to fix");
    eq(chip(), "No suggestions", "the chip");
    eq(q("#chip")?.getAttribute("data-dot"), "none", "the dot");
    await update([], { status: { Done: { partial: true } } });
    ok(/too long/.test(q(".empty")!.textContent!), "partial");
    await update([], { status: { Error: "The model isn't available." } });
    eq(q(".empty")?.textContent, "The model isn't available.", "an error says it");
    await update([], { status: "Careful" });
    ok(byText("p", "Checking more carefully…"), "the careful line");
    await update(THREE(), { notice: "Not all of this text was checked." });
    eq(q(".notice")?.textContent, "Not all of this text was checked.", "the notice");
  }],
  ["Use selected text shows only for a field that can't say what is selected, and asks for the copy on the click", async () => {
    await open();
    ok(!q('[data-button="use-selected"]'), "not offered");
    await emit("selection-state", "unreadable");
    await click(() => btn("use-selected"), "Use selected text");
    eq(calls("use_selected_text").length, 1, "asked");
    ok(byText("p", "Reading selection…"), "the copy has not returned a selection yet");
    ok(byText("p", "Copies the selection to read it."), "says what it does");
  }],
  ["the header and the Stats tab show the word and character counts, and the selection's", async () => {
    await open();
    await until(() => q('[data-counts="text"]'), "the counts");
    eq(q('[data-counts="text"]')!.textContent!.trim(), "18 words · 82 characters", "the header counts");
    await click(tabButton("stats"), "Stats");
    await until(() => q("[data-stats] .tile"), "the tiles");
    eq(qa("[data-stats] .tile").map((t) => [t.querySelector("b")!.textContent, t.textContent!.replace(t.querySelector("b")!.textContent!, "")]), [["18", "Words"], ["82", "Characters"], ["65", "No spaces"], ["3", "Sentences"], ["<1", "Min to read"], ["<1", "Min to speak"]], "the six tiles");
    ok(/A reading level appears once there are at least 30 words/.test(q("[data-stats] .note")!.textContent!), "the grade note for a short text");
    backend.selection = "She go to school";
    await update(THREE());
    await until(() => q(".sel"), "the selection count", 3000);
    eq(q(".sel")!.textContent!.trim(), "4 words · 16 characters selected", "the selection in the header");
    await until(() => qa("[data-stats] .title").length === 2, "the selection tiles");
    eq(qa("[data-stats] .title").map((t) => t.textContent), ["Your selection", "Whole text"], "the selection's tiles above the whole text's");
    eq(qa("[data-stats] .tiles")[0]!.querySelector("b")!.textContent, "4", "the selection's words");
  }],
  ["a long text shows its reading level and the other tiles' numbers", async () => {
    backend.text = "The quick brown fox jumps over the lazy dog. ".repeat(10);
    await open();
    await click(tabButton("stats"), "Stats");
    await until(() => q("[data-stats] .tile"), "the tiles");
    eq(qa("[data-stats] .tile b").map((b) => b.textContent), ["90", "450", "360", "10", "<1", "<1"], "90 words, 10 sentences");
    ok(/Reads at about grade \d+/.test(q("[data-stats] .note")!.textContent!), "a grade");
  }],
  ["Stats with no text says so; Read aloud shows only when that extra is on, and reads the text", async () => {
    backend.text = null;
    await open();
    await click(tabButton("stats"), "Stats");
    await until(() => byText("p", "No text yet."), "no text");
    ok(!q('[data-button="read-text"]'), "no Read aloud");
    await emit("panel-close");
    backend.text = TEXT; backend.readAloud = true;
    await open();
    await click(tabButton("stats"), "Stats");
    await click(() => btn("read-text"), "Read aloud");
    await until(() => calls("read_aloud").length === 1, "read_aloud");
    eq(calls("read_aloud")[0], { text: TEXT }, "reads the text");
  }],
  ["Read aloud on the Stats tab changes in the click itself: loading, then the bars, a click stops it, and a failure after that shows the error", async () => {
    backend.text = TEXT; backend.readAloud = true;
    backend.holdRead = new Promise<null>(() => {});  // the engine never answers: everything below happens before any reply
    await open();
    await click(tabButton("stats"), "Stats");
    const button = () => q<HTMLButtonElement>('[data-button="read-text"] button')!;
    eq(button().textContent!.trim(), "Read aloud", "at rest");
    ok(!q('[data-button="read-text"] .voice-icon'), "no voice icon at rest");
    button().click();
    flushSync();  // Svelte's update, and nothing else: no timer, no reply
    eq(calls("read_aloud").length, 1, "asked once");
    ok(q('[data-button="read-text"] .voice-loading'), "the loading icon, in the click");
    eq([button().textContent!.trim(), button().getAttribute("aria-label")], ["Loading voice", "Stop reading"], "its words, and what a click does");
    eq(q("[data-voice-said]")?.textContent, "Loading voice", "a screen reader hears it");
    const arc = q('[data-button="read-text"] .arc')!;
    eq(getComputedStyle(arc).animationName, REDUCED ? "none" : "voice-warm", REDUCED ? "the arcs hold still under reduced motion" : "the arcs warm up");
    await emit("voice-state", "speaking");
    await until(() => q('[data-button="read-text"] .voice-speaking'), "the bars");
    eq(qa('[data-button="read-text"] .bar').length, 5, "five bars");
    ok(q('[data-button="read-text"] .stop'), "and the stop square for a hover");
    eq([button().textContent!.trim(), q("[data-voice-said]")?.textContent], ["Reading", "Reading"], "its words, heard once");
    eq(getComputedStyle(q('[data-button="read-text"] .bar')!).animationName, REDUCED ? "none" : "voice-bar", "the bars move, or hold still under reduced motion");
    const before = calls("stop_reading").length;
    button().click();
    flushSync();
    eq(calls("stop_reading").length, before + 1, "a click while it reads stops it");
    ok(!q('[data-button="read-text"] .voice-icon') && button().textContent!.trim() === "Read aloud", "and the button is the speaker again at once");
    button().click();
    flushSync();
    await emit("voice-state", "failed");
    await until(() => q("[data-voice]")?.textContent?.includes("Couldn't load the voice"), "the failure");
    ok(!q('[data-button="read-text"] .voice-icon'), "after the failure the button is the speaker again");
  }],
  ["a Read aloud the app refuses (it is off, or there is nothing to read) puts the button back and says why", async () => {
    backend.text = TEXT; backend.readAloud = true; backend.readFails = "Read aloud is off. Turn it on in Settings.";
    await open();
    await click(tabButton("stats"), "Stats");
    q<HTMLButtonElement>('[data-button="read-text"] button')!.click();
    flushSync();
    ok(q('[data-button="read-text"] .voice-loading'), "loading in the click");
    await until(() => q("[data-voice]")?.textContent?.includes("Read aloud is off"), "the reason");
    ok(!q('[data-button="read-text"] .voice-icon'), "the speaker again");
  }],
  ["History with nothing says so, and tabs slide in from the right or the left", async () => {
    await open();
    await click(tabButton("history"), "History");
    await until(() => q("[data-history]"), "History");
    ok(byText("p", "Nothing dismissed.") && byText("p", "Nothing fixed yet."), "the empty lines");
    ok(/clears when Nitpicky restarts/.test(q("[data-history] .note")!.textContent!), "the note");
    await click(tabButton("suggestions"), "Suggestions");
    await until(() => qa(".view").length === 1 && q(".types"), "Suggestions alone after the slide");
  }],
  ["many suggestions scroll inside the panel, which is never taller than the window, with the buttons in view", async () => {
    const many = Array.from({ length: 24 }, (_, i) => entry(i + 1, `word${i}`, `better${i}`, i % 3 ? "grammar" : "spelling", "A reason for the change."));
    await open(many);
    await until(() => backend.layouts.at(-1)! > innerHeight, "a layout taller than the window");
    const panel = q(".panel")!, body = q("[data-scroll]")!;
    ok(panel.getBoundingClientRect().height <= innerHeight - 20 + 1, `the panel (${panel.getBoundingClientRect().height}) fits the window (${innerHeight})`);
    ok(body.scrollHeight > body.clientHeight, "the body scrolls");
    ok(q(".foot")!.getBoundingClientRect().bottom <= innerHeight, "Accept all and Never check this box stay in view");
    // The height Rust gets is the whole content's: the frame plus what scrolls.
    ok(backend.layouts.at(-1)! >= panel.getBoundingClientRect().height + (body.scrollHeight - body.clientHeight) - 2, "the reported height is the content's");
  }],
  ["it reports each button's place and its height (for Rust to size the window)", async () => {
    await open();
    await until(() => calls("layout").length > 0, "a layout");
    const last = calls("layout").at(-1)!;
    ok(last.height > 100, "a height");
    const names = new Set(last.buttons.map((b: any) => b.name));
    for (const n of ["accept", "dismiss", "word", "never-box", "accept-all"]) ok(names.has(n), `${n} reported`);
    eq(last.buttons.filter((b: any) => b.name === "accept").map((b: any) => b.id), [1, 2, 3], "Accept's ids in list order");
  }],
  // --- the selection views
  ["the selection view shows the fixes marked, the selection's counts, and Replace, Copy, Rewrite and Close", async () => {
    await open([], "above", view());
    await until(() => q("[data-scroll] .label"), "the view");
    eq(chip(), "Selection", "the chip");
    eq(q(".label")!.textContent, "2 fixes", "the fix count");
    eq(q('[data-counts="selection"]')!.textContent!.trim(), "8 words · 33 characters selected", "the selection's counts");
    eq(qa(".text ins").map((e) => e.textContent), ["goes", "There is"], "the fixes marked");
    eq(["replace", "copy", "rewrite", "close"].map((n) => qa(`[data-button="${n}"]`).length), [1, 1, 1, 1], "the buttons");
    ok(!q(".tabs"), "no tabs in selection mode");
    await click(btn("replace"), "Replace");
    eq(calls("replace_selection"), [{ text: "She goes to school. There is a cat." }], "Replace sends the fixed text");
    await click(btn("copy"), "Copy");
    eq(calls("copy_text"), [{ text: "She goes to school. There is a cat." }], "Copy sends it");
    await until(() => btn("copy")!.textContent === "Copied", "Copied");
    await click(btn("close"), "Close");
    eq(calls("close_selection").length, 1, "Close");
  }],
  ["Replace and Copy answer in the click itself: Replace says it is replacing, Copy says Copied and takes it back if the copy failed", async () => {
    backend.holdReplace = new Promise<null>(() => {});  // the app never answers
    await open([], "above", view());
    await until(() => q("[data-scroll] .label"), "the view");
    const button = (n: string) => q<HTMLButtonElement>(`[data-button="${n}"] button`)!;
    backend.copyFails = "no clipboard";
    button("copy").click();
    flushSync();
    eq(button("copy").textContent!.trim(), "Copied", "Copy says Copied in the click, before the reply");
    await until(() => button("copy").textContent!.trim() === "Couldn't copy", "the failure is shown after the optimistic Copied");
    button("replace").click();
    flushSync();
    eq(button("replace").textContent!.trim(), "Replacing\u2026", "Replace says what it is doing, in the click");
  }],
  ["Rewrite shows the rewrite in the view, with its changes marked, and Replace and Copy then use it", async () => {
    backend.rewrite = { text: "Off she goes to school.", problems: [], parts: [{ text: "Off she goes", was: "She go" }, { text: " to school.", was: null }], can_more: true, chunks: ["a"], forced: 0 };
    await open([], "above", view({ original: "She go to school.", fixed: "She goes to school.", fixes: 1 }));
    await click(btn("rewrite"), "Rewrite");
    await until(() => byText(".label", "Rewrite"), "the rewrite");
    eq(qa(".text mark").map((m) => m.textContent), ["Off she goes"], "the changed words marked");
    ok(btn("more"), "Rewrite more is offered");
    ok(!btn("rewrite"), "Rewrite is gone");
    await click(btn("replace"), "Replace");
    eq(calls("replace_selection"), [{ text: "Off she goes to school." }], "Replace sends the rewrite");
  }],
  ["a rewrite shows its part, a time only once it has a pace, and a bar, says it comes back, and Close becomes Stop until it ends", async () => {
    let finish = (_: unknown) => {};
    backend.rewrite = new Promise((r) => (finish = r));
    await open([], "above", view());
    await click(btn("rewrite"), "Rewrite");
    ok(q(".working")?.textContent!.includes("Rewriting…"), "it says so in the click");
    eq(btn("close")!.textContent!.trim(), "Stop", "Stop");
    eq(["replace", "copy", "rewrite"].filter((n) => btn(n)), [], "nothing on show that can't be pressed");
    const at = { part: 1, parts: 4, share: 0 };
    await emit("rewrite-progress", at);
    await until(() => q(".progress-line")!.textContent === "Rewriting part 1 of 4…", "no time before there is a pace");
    ok(q(".progress.unknown"), "the bar only moves");
    await emit("rewrite-share", 0.02);
    await until(() => q<HTMLElement>(".progress i")!.style.width === "2%", "the bar follows the words");
    const clock = Date.now;
    Date.now = () => clock() + 10000;
    await emit("rewrite-progress", { ...at, part: 2, share: 0.25 });
    await emit("rewrite-share", 0.29);
    await until(() => q(".progress-line")!.textContent === "Rewriting part 2 of 4… About 30 s left.", "the pace of this rewrite");
    Date.now = clock;
    ok(q(".working")!.textContent!.includes("You can keep writing. This comes back when it's ready."), "that it comes back");
    finish({ text: "Off she goes.", problems: [], parts: [{ text: "Off she goes.", was: "x" }], can_more: true, chunks: ["a"], forced: 0 });
    await emit("rewrite-progress", null);
    await until(() => byText(".label", "Rewrite"), "the result");
    ok(!q(".working"), "no progress once it is done");
    eq(btn("close")!.textContent!.trim(), "Close", "Close again");
  }],
  ["a long rewrite shows each part as it is done, and Keep finished parts stops there with a result Replace can use", async () => {
    backend.rewrite = new Promise(() => {});
    await open([], "above", view());
    await click(btn("rewrite"), "Rewrite");
    const at = { parts: 3 };
    const done = [{ text: "Off she goes", was: "She go" }, { text: " home. ", was: null }];
    const live = (rest: string) => ({ done, doing: rest.slice(0, 7), rest: rest.slice(7), view: { text: `Off she goes home. ${rest}`, problems: [[], [], []], parts: [...done, { text: rest, was: null }], can_more: true, chunks: ["a", "b", "c"], forced: 0 } });
    await emit("rewrite-progress", { ...at, part: 1, share: 0, live: { ...live("She go home. He run. It rain."), done: [] } });
    await until(() => q(".todo"), "the writer's own words, waiting");
    ok(!btn("keep-parts"), "nothing to keep yet");
    await emit("rewrite-progress", { ...at, part: 2, share: 0.4, live: live("He run. It rain.") });
    await until(() => qa(".text mark").length, "the first part");
    eq([qa(".text mark").map((m) => m.textContent), q(".text .doing")!.textContent, q(".text .todo")!.textContent], [["Off she goes"], "He run.", " It rain."], "its changes marked, then the part in work, then the rest");
    ok(q(".working"), "still running");
    await click(btn("keep-parts"), "Keep finished parts");
    await until(() => !q(".working"), "stopped");
    eq(calls("stop_rewrite").length, 1, "Rust is told to stop");
    await until(() => qa(".view").length === 1, "the result alone, after the slide");
    ok(q(".view")!.textContent!.includes("Stopped early, so parts 2 to 3 are unchanged."), "what is left is said");
    eq(btn("close")!.textContent!.trim(), "Close", "Close again");
    await click(btn("replace"), "Replace");
    eq(calls("replace_selection"), [{ text: "Off she goes home. He run. It rain." }], "Replace sends the finished part and the rest as it was");
  }],
  ["a rewriter that stops answering after a part keeps that part", async () => {
    let fail = (_: unknown) => {};
    backend.rewrite = new Promise((_, r) => (fail = r));
    await open([], "above", view());
    await click(btn("rewrite"), "Rewrite");
    const done = [{ text: "Off she goes", was: "She go" }, { text: " home. ", was: null }];
    const text = "Off she goes home. He run. It rain.";
    await emit("rewrite-progress", { part: 2, parts: 3, share: 0.4, live: { done, doing: "He run.", rest: " It rain.", view: { text, problems: [[], [], []], parts: [...done, { text: "He run. It rain.", was: null }], can_more: true, chunks: ["a", "b", "c"], forced: 0 } } });
    await until(() => q(".doing"), "the second part in work");
    await emit("rewrite-progress", null);
    fail("The rewriter didn't answer (the server closed the connection). Your text is unchanged.");
    await until(() => byText(".muted", "The rewriter stopped answering, so parts 2 to 3 are unchanged."), "why it is only a part");
    ok(!q(".error"), "not an error on top of it");
    await click(btn("replace"), "Replace");
    eq(calls("replace_selection"), [{ text }], "Replace sends the finished part");
  }],
  ["a selection with nothing to say shows why and no buttons but Close", async () => {
    await open([], "above", view({ notice: "Select some text first.", fixes: 0, parts: [], original: "", fixed: "" }));
    await until(() => q(".notice"), "the notice");
    eq(q(".notice")!.textContent, "Select some text first.", "why");
    eq(["replace", "copy", "rewrite", "close"].map((n) => qa(`[data-button="${n}"]`).length), [0, 0, 0, 1], "only Close");
  }],
  ["the extras that are on show in the selection view, and Read aloud asks to read the selection", async () => {
    await open([], "above", view({ extras: ["sources", "read"] }));
    eq(["sources", "read"].map((n) => qa(`[data-button="${n}"]`).length), [1, 1], "the two extras");
    backend.holdRead = new Promise<null>(() => {});
    btn("read")!.click();
    flushSync();
    eq(calls("read_aloud"), [{ text: "She go to school. Their is a cat." }], "reads the selection");
    ok(q('[data-button="read"] .voice-loading'), "the loading icon shows in the click, before any reply");
    eq(q('[data-button="read"] button')!.textContent!.trim(), "Loading voice", "with its words");
    await emit("voice-state", "speaking");
    await until(() => q('[data-button="read"] .voice-speaking'), "the bars");
    btn("read")!.click();
    flushSync();
    eq(calls("stop_reading").length, 1, "a click while it reads stops it");
    ok(!q('[data-button="read"] .voice-icon') && q('[data-button="read"] button')!.textContent!.trim() === "Read aloud", "and the button is the speaker again at once");
  }],
  ["a new selection replaces the old one in the same panel", async () => {
    await open([], "above", view());
    await emit("panel-open", { x: 100, y: 300, side: "above", selection: view({ original: "Teh cat.", fixed: "The cat.", fixes: 1, parts: [{ text: "The", was: "Teh" }, { text: " cat.", was: null }] }) });
    await until(() => q(".label")?.textContent === "1 fix" && qa(".view").length === 1, "the new one alone");
    eq(q('[data-counts="selection"]')!.textContent!.trim(), "2 words · 8 characters selected", "its counts");
  }],
  // --- the pill's count (the Always show word and character count setting: Rust gives the pill its wide window, which this page's width stands in for)
  ["the wide pill shows the word and character count after its numbers, and the selection's while text is selected", async () => {
    await sleep(150);
    const root = document.createElement("div");
    document.getElementById("app")!.append(root);
    const pill = mount(Pill, { target: root });
    try {
      await sleep(100);
      await update(THREE(), { typing: false });
      await until(() => root.querySelector(".words"), "the count");
      eq(root.querySelector(".words")!.textContent, "18 words · 82 characters", "the text's count");
      backend.selection = "She go to school";
      await emit("selection-state", "selected");
      await until(() => root.querySelector(".words")?.textContent === "4 words · 16 characters selected", "the selection's count");
      ok(root.querySelector("button")!.getAttribute("aria-label")!.includes("4 words · 16 characters selected"), "said to a screen reader too");
    } finally {
      unmount(pill);
      root.remove();
    }
  }],
];

async function runTests() {
  const out = document.getElementById("results")!;
  // Written once at the end: the runner takes the first text it sees.
  const lines: string[] = [];
  let failed = 0;
  for (const [name, run] of tests) {
    const m = start();
    try {
      await run();
      lines.push(`ok - ${name}`);
    } catch (e) {
      failed++;
      lines.push(`FAILED - ${name}: ${(e as Error).message}`);
    }
    m.stop();
    // The mock's unlisten lands a moment later, and takes listeners by place: let it finish before the next page listens.
    await sleep(150);
  }
  lines.push(failed ? `${failed} FAILED` : `${tests.length} passed`);
  out.textContent = `${lines.join("\n")}\n`;
}

// --- the screenshots: ?shot=normal | many | selection | rewriting | live | rewrite | stats | history | empty
async function shot(spec: string, theme: string | null) {
  if (theme) document.documentElement.dataset.theme = theme;
  if (!params.get("bare")) document.documentElement.style.background = theme === "dark" ? "#c9c4b8" : "#4a4f59";
  start();
  backend.text = "She go to school every day. Their is a cat on teh mat, and it purrs. Nobody minds. ".repeat(12);
  backend.readAloud = true;
  const many = Array.from({ length: 14 }, (_, i) => entry(i + 1, ["teh", "Their is", "in order to", "alot", "its a", "I seen", "recieve"][i % 7]!, ["the", "There is", "to", "a lot", "it's a", "I saw", "receive"][i % 7]!, i % 7 === 2 ? "clarity" : i % 7 === 0 || i % 7 === 3 || i % 7 === 6 ? "spelling" : "grammar", ["Spelling: a common misspelling.", "Their is a possessive; there is is what you want.", "Shorter, same meaning.", "Spelling: two words.", "Its a possessive; it's is it is.", "Past tense: seen needs have.", "Spelling: i before e except after c."][i % 7]));
  const [kind, extra] = spec.split(":");
  const side = new URLSearchParams(location.search).get("side") ?? "above";
  if (kind === "selection" || kind === "rewrite" || kind === "rewriting" || kind === "live") {
    const v = view({ original: "I seen the teh report yesterday and it was alot longer then I expected, in order to read it all I stayed late.", fixed: "I saw the the report yesterday and it was a lot longer than I expected, to read it all I stayed late.", fixes: 4, extras: ["sources", "read"],
      parts: [{ text: "I ", was: null }, { text: "saw", was: "seen" }, { text: " the ", was: null }, { text: "the", was: "teh" }, { text: " report yesterday and it was ", was: null }, { text: "a lot", was: "alot" }, { text: " longer ", was: null }, { text: "than", was: "then" }, { text: " I expected, ", was: null }, { text: "to", was: "in order to" }, { text: " read it all I stayed late.", was: null }] });
    if (kind === "rewrite") backend.rewrite = { text: "Yesterday I read the whole report, and it ran much longer than I expected, so I stayed late.", problems: [], parts: [{ text: "Yesterday I read the whole report, and it ran much longer than I expected, so I stayed late.", was: "I seen the teh report" }], can_more: true, chunks: ["a"], forced: 0 };
    await open([], side, v);
    if (kind === "rewriting" || kind === "live") {
      backend.rewrite = new Promise(() => {});
      await click(btn("rewrite"), "Rewrite");
      const at = { parts: 3 };
      await emit("rewrite-progress", { ...at, part: 1, share: 0 });
      await sleep(1500);
      const doing = "The second half was about the budget. I had alot of questions on it and nobody could answer them.", rest = "\n\nSo we agreed to meet again on friday, and I will send the numbers before that.";
      const done = [{ text: "Yesterday I read the whole report. ", was: "I seen the teh report yesterday " }, { text: "It ran much longer than I expected, so I stayed late to finish it.\n\n", was: null }];
      const live = { done, doing, rest, view: { text: "", problems: [], parts: done, can_more: false, chunks: [], forced: 0 } };
      await emit("rewrite-progress", { ...at, part: 2, share: 0.35, live: kind === "live" ? live : null });
      await emit("rewrite-share", 0.4);
      const clock = Date.now;
      Date.now = () => clock() + 12000;
      await emit("rewrite-share", 0.6);
    }
    if (kind === "rewrite") { await click(btn("rewrite"), "Rewrite"); await until(() => byText(".label", "Rewrite"), "rewrite"); }
  } else {
    await open(kind === "many" ? many : kind === "empty" ? [] : THREE(), side);
    if (kind === "stats" || kind === "history") {
      if (kind === "history") { await click(btn("accept", 1), "Accept"); await click(btn("dismiss", 3), "Dismiss"); }
      await sleep(300);
      await click(tabButton(kind), kind);
    }
    if (extra === "unreadable") await emit("selection-state", "unreadable");
    if (kind === "stats") { backend.selection = "She go to school every day."; await update(THREE()); await sleep(900); }
  }
  await sleep(900);
  document.body.dataset.ready = "1";
}

// --- the screenshots on a stand-in desktop: ?screen=bottom | right | corner (and &theme=). The panel is the real page in an iframe the height of its
// content (as Rust sizes the window), put where place.rs `panel_spot` puts it: spot() below is that function's rules in JavaScript, for the pictures
// only; place.rs's test `the_screenshots_scenes_are_placed_as_the_pictures_show_them` pins the same scenes.
type Box = { left: number; top: number; width: number; height: number };
function spot(pill: Box, content: number, work: Box) {
  const w = 380, right = pill.left + pill.width, bottom = pill.top + pill.height, wr = work.left + work.width, wb = work.top + work.height;
  const shows = (s: string) => Math.max(0, s === "above" ? Math.min(content, pill.top - work.top) : s === "below" ? Math.min(content, wb - bottom) : s === "right" ? (wr - right >= w ? Math.min(content, work.height) : 0) : pill.left - work.left >= w ? Math.min(content, work.height) : 0);
  const order = ["above", "below", "right", "left"];
  const side = order.find((s) => shows(s) === content) ?? [...order].reverse().reduce((best, s) => (shows(s) >= shows(best) ? s : best));
  const height = shows(side) || Math.min(content, work.height);
  const across = pill.left + pill.width / 2 > work.left + work.width / 2 ? right - w : pill.left;
  const at = { above: [across, pill.top - height], below: [across, bottom], right: [right, pill.top], left: [pill.left - w, pill.top] }[side]!;
  return { side, height, x: Math.min(Math.max(at[0], work.left), wr - w), y: Math.min(Math.max(at[1], work.top), wb - height) };
}
async function screen(name: string, theme: string | null) {
  const dark = theme === "dark";
  const W = 1280, H = 720, TASK = 40;
  const work = { left: 0, top: 0, width: W, height: H - TASK };
  const pill = { bottom: { left: 1100, top: 636, width: 62, height: 30 }, right: { left: 1212, top: 300, width: 62, height: 30 }, corner: { left: 1206, top: 630, width: 62, height: 30 } }[name as "bottom"]!;
  document.documentElement.dataset.theme = theme ?? "light";
  document.body.style.cssText = `margin:0;width:${W}px;height:${H}px;position:relative;overflow:hidden;background:${dark ? "#12151b" : "#c9d3e2"};font:14px system-ui`;
  const ink = dark ? "#e8e3d8" : "#1b1a17", paper = dark ? "#26231d" : "#fffaf0";
  document.getElementById("app")!.innerHTML = `
    <div style="position:absolute;left:60px;top:40px;width:${W - 120}px;height:${H - TASK - 80}px;border-radius:10px;background:${paper};color:${ink};box-shadow:0 20px 50px rgba(0,0,0,.35);overflow:hidden">
      <div style="height:34px;background:${dark ? "#1c1a16" : "#fffaf0"};padding:8px 14px;font-weight:600">Notes.txt</div>
      <div style="padding:18px 24px;line-height:1.7;font-size:15px;max-width:700px">She go to school every day. Their is a cat on teh mat, and it purrs. Nobody minds.<br>I seen the report yesterday and it was alot longer then I expected, in order to read it all I stayed late.</div>
    </div>
    <div style="position:absolute;left:0;bottom:0;width:${W}px;height:${TASK}px;background:${dark ? "#0b0d11" : "#e6ebf3"}"></div>
    <div style="position:absolute;left:${pill.left}px;top:${pill.top}px;width:${pill.width}px;height:${pill.height}px;box-sizing:border-box;border:1px solid var(--line);border-radius:999px;background:var(--surface);color:var(--ink);font:600 13px system-ui;display:flex;align-items:center;justify-content:center;gap:6px;box-shadow:0 4px 12px -4px rgba(40,30,10,.5)"><i style="width:8px;height:8px;border-radius:50%;background:var(--suggestion)"></i>3</div>`;
  const frame = document.createElement("iframe");
  frame.style.cssText = "position:absolute;border:0;background:transparent;left:0;top:-2000px;width:380px;height:1600px";
  frame.src = `panel-test.html?shot=${params.get("content") ?? "normal"}&theme=${theme ?? "light"}&bare=1`;
  document.body.append(frame);
  const inner = await until(() => (frame.contentWindow as any)?.document.body.dataset.ready === "1" && (frame.contentWindow as any).__height, "the panel page", 8000);
  const spotAt = spot(pill, Math.ceil(inner), work);
  frame.style.height = `${spotAt.height}px`;
  frame.style.left = `${spotAt.x}px`;
  frame.style.top = `${spotAt.y}px`;
  await sleep(400);
  document.body.dataset.ready = "1";
  document.body.dataset.side = spotAt.side;
}

const params = new URLSearchParams(location.search);
if (params.get("screen")) screen(params.get("screen")!, params.get("theme"));
else if (params.get("shot")) shot(params.get("shot")!, params.get("theme"));
else runTests().catch((e) => { document.getElementById("results")!.textContent += `CRASHED ${e}\n`; });
