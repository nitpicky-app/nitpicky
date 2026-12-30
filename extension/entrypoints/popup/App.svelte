<script lang="ts">
  import { onMount, tick } from "svelte";
  import { GRAMMAR_FILES, THOROUGH_FILES, filesIn, hasAll } from "../../lib/model-files";
  import { deskName, type Desk } from "../../lib/models";
  import UpdateLine from "../../lib/ui/UpdateLine.svelte";
  import Wordmark from "../../lib/ui/Wordmark.svelte";
  import Home from "./Home.svelte";
  import Settings from "./Settings.svelte";
  import Tabs, { TABS } from "./Tabs.svelte";
  import Tools from "./Tools.svelte";

  const catalog = (globalThis as any).NitpickyCatalog, tools = (globalThis as any).NitpickyTools;
  const DEFAULTS = {
    enabled: true, checkWriting: true, rewriteEnabled: true, paused: [] as string[], engine: "tagger", grammarVariant: "standard", citations: false, rewriteFast: false,
    readAloud: false, voice: catalog.DEFAULT_VOICE, voiceSpeed: 1, wordLookup: false, theme: "site", alwaysWordCount: false, acceptKey: "",
    popupTab: "home", siteMode: "all", onlySites: [] as string[], neverBoxes: [] as unknown[], rules: {} as Record<string, boolean>, dictionary: [] as string[], ignored: [] as unknown[],
    dialect: "us", dialectNote: false, shareFeedback: false, updateCheck: true, sentReports: [] as unknown[], dictation: null as unknown,
  };
  let localReady = $state(false);
  let ready = $state(false), stored = $state<Record<string, any>>({ ...DEFAULTS });
  let tab = $state("home"), settingsPage = $state(""), from = $state<"from-right" | "from-left">("from-right");
  let hostname = $state(""), enabled = $state(true), engine = $state("tagger");
  let sites = $state({ siteMode: "all" as "all" | "only", paused: [] as string[], onlySites: [] as string[] });
  let added = $state({ grammar: false, thorough: false }), counts = $state<{ fixes: number; suggestions: number; words: number } | null>(null), tabId: number | undefined;
  let status = $state<{ running?: boolean; desktop?: boolean; rewriter?: boolean; browserRewriter?: "2b" | "4b" | null } | null>(null), memory = $state<{ capacity: number; free: number } | null>(null);
  // The desktop app's status: present, it provides the model, and the popup shows and changes its choice.
  let desk = $state<Desk>({ present: false });

  // Only a copy from a file needs telling: a store updates its own. (getSelf needs no permission.)
  let fromFile = $state(false);
  void Promise.resolve(chrome.management?.getSelf()).then((me) => { fromFile = me?.installType === "development"; }, () => {});

  let saveError = $state("");
  function save(values: Record<string, unknown>) {
    saveError = "";
    Object.assign(stored, values);
    chrome.storage.local.set(values).catch((e: unknown) => (saveError = String(e)));
  }
  const pausedHere = $derived(!!hostname && !tools.siteAllowed(hostname, sites));
  const chip = $derived<"on" | "paused" | "off">(!enabled ? "off" : pausedHere ? "paused" : "on");  // not "state": that name would shadow the $state rune
  const chipText = $derived({ on: "On", paused: sites.siteMode === "only" ? "Off here" : "Paused here", off: "Off" }[chip]);
  const browserNoModel = $derived(engine === "none" || !(engine === "tagger-thorough" ? added.thorough : added.grammar));
  const noModel = $derived(ready && stored.checkWriting && !desk.present && browserNoModel);
  const summary = $derived(desk.present ? `${deskName(desk.model, desk.ownGrammar)}, in the desktop app` : ready && browserNoModel ? "No model yet. Add one to start checking."
    : engine === "tagger-thorough" ? "Thorough, in this browser" : `${stored.grammarVariant === "light" ? "Light" : "Standard"}, in this browser`);

  function show(name: string) {
    from = TABS.findIndex(([n]) => n === name) >= TABS.findIndex(([n]) => n === tab) ? "from-right" : "from-left";
    tab = name;
    settingsPage = "";  // a tab opens at its top, as the desktop app's does
    save({ popupTab: name });
  }
  // In "only" mode, pausing a site takes it off the list; otherwise it goes on the list.
  function pause(on: boolean) {
    if (on) counts = null;
    const key = sites.siteMode === "only" ? "onlySites" : "paused", addToList = (key === "paused") === on;
    const next = sites[key].filter((s: string) => !tools.siteMatches(hostname, s));
    if (addToList) next.push(tools.bareHost(hostname));
    sites[key] = next;
    save({ [key]: next });
  }
  function setEngine(next: string) { engine = next; save({ engine: next }); }
  function turnOn() { enabled = true; save({ enabled: true }); }
  // Pausing or turning off lets go of the page's text box, so its counts are gone until the writer clicks back into it.
  function setEnabled(on: boolean) { enabled = on; if (!on) counts = null; save({ enabled: on }); }
  // Review all: the page opens its summary, and the popup gets out of the way. False when the page has no text box in use.
  async function review() {
    const reply = tabId === undefined ? null : await chrome.tabs.sendMessage(tabId, { type: "nitpicky-review" }).catch(() => null);
    if (reply?.opened) window.close();
    return !!reply?.opened;
  }
  // "Report a problem": the page is in Settings; Home's link opens it with the box ready. The words go to the background, which masks and posts them.
  async function openReport() {
    show("settings");
    settingsPage = "report";
    await tick();
    document.getElementById("problem")?.focus();
  }
  async function reportProblem(text: string) {
    const model = desk.present ? desk.model : (globalThis as any).NitpickyFeedback.modelId(engine, stored.grammarVariant);
    return (await chrome.runtime.sendMessage({ type: "nitpicky-problem", problem: text, model })) === true;
  }
  async function changeModel() {
    show("settings");
    settingsPage = "model";
    await tick();
    document.getElementById("settings-model")?.focus();
  }

  onMount(async () => {
    const probe = chrome.runtime.sendMessage({ type: "nitpicky-status" }).catch(() => null);
    const [active] = await chrome.tabs.query({ active: true, currentWindow: true });
    try { const url = new URL(active.url); if (/^https?:$/.test(url.protocol)) hostname = url.hostname; } catch {}  // browser pages can't be checked or paused
    await (globalThis as any).NitpickyMemory.ensureDialect().catch(() => {});  // none stored yet: the system language's, noted once in Settings
    stored = { ...DEFAULTS, ...(await chrome.storage.local.get(DEFAULTS)) };
    enabled = stored.enabled;
    sites = { siteMode: stored.siteMode, paused: stored.paused, onlySites: stored.onlySites };
    if (TABS.some(([n]) => n === stored.popupTab)) tab = stored.popupTab;
    const [grammar, large] = await Promise.all([filesIn("grammar"), filesIn("grammar-large")]);
    added = { grammar: hasAll(grammar, GRAMMAR_FILES), thorough: hasAll(grammar, GRAMMAR_FILES) && hasAll(large, THOROUGH_FILES) };
    engine = tools.migrateEngine(stored.engine, added.grammar);  // a removed engine's choice, if the worker hasn't moved it yet
    memory = await catalog.readMemory();
    tabId = active?.id;
    // Counts belong to this page. Don't wait for a desktop probe to show them.
    counts = tabId !== undefined ? await chrome.tabs.sendMessage(tabId, { type: "nitpicky-counts" }).catch(() => null) : null;
    localReady = true;
    status = await probe;
    desk = (status as { desk?: Desk } | null)?.desk ?? { present: false };
    ready = true;
  });
</script>

<div class="popup">
  <header>
    <Wordmark width={92} />
    <div class="right">
      <!-- The state and its switch, on every tab, as the desktop app's header: the switch turns Nitpicky on and off. -->
      <label class="state" class:off={chip !== "on"}>
        <span id="state" role="status" data-activity={ready ? undefined : "loading"}>{chipText}</span>
        <input class="switch" id="enabled" type="checkbox" role="switch" aria-label="Turn on Nitpicky" aria-checked={enabled} checked={enabled} onchange={(e) => setEnabled(e.currentTarget.checked)} />
      </label>
    </div>
  </header>
  {#if saveError}<p role="alert">{saveError}</p>{/if}
  <main class="panels" id="panels">
    {#if localReady}
      {#each TABS as [name, label]}
        <div class="panel {tab === name ? from : ''}" class:stack={name === "settings"} id="panel-{name}" role="tabpanel" aria-labelledby="tab-{name}" hidden={tab !== name}>
          {#if name !== "settings" || !settingsPage}<h1 class="sr">{label}</h1>{/if}
          {#if name === "home"}<Home {ready} checkWriting={stored.checkWriting} {hostname} {counts} {enabled} {pausedHere} {engine} grammarVariant={stored.grammarVariant} {noModel} {browserNoModel} desktop={!!status?.desktop} {desk}
            onturnon={turnOn} onpause={pause} onreview={review} onchangemodel={changeModel} onreport={openReport} />
            <UpdateLine app="extension" version={chrome.runtime.getManifest?.().version ?? ""} on={fromFile && stored.updateCheck} />
          {:else if name === "tools"}<Tools {ready} {stored} {status} {desk} {save} />
          {:else}<Settings {ready} ram={memory?.capacity} ontools={() => show("tools")} bind:page={settingsPage} bind:sites {hostname} {pausedHere} {summary} {fromFile} alert={noModel} {engine} {stored} {status} {added} {desk} {save}
            ondesk={(next: Desk) => (desk = next)} onpause={pause} onengine={setEngine} onreport={reportProblem} />{/if}
        </div>
      {/each}
    {/if}
  </main>
  <Tabs current={tab} alert={noModel} onchange={show} />
</div>

<style>
  :global(html), :global(body) { height: 480px; }
  .popup { display: flex; flex-direction: column; width: 372px; height: 480px; overflow: hidden; }
  header { flex: none; display: flex; align-items: center; justify-content: space-between; padding: var(--space-3) var(--space-4) var(--space-2); }
  .right { display: flex; align-items: center; gap: var(--space-2); }
  .state { display: flex; align-items: center; gap: var(--space-2); font-size: 13px; font-weight: 700; cursor: pointer; }
  .state.off { color: var(--muted); }
  .panels { flex: 1 1 auto; min-height: 0; padding: var(--space-3) var(--space-2) var(--space-4) var(--space-4); overflow: auto; scrollbar-gutter: stable; }
  .panel.stack:not([hidden]) { display: grid; grid-template-columns: minmax(0, 1fr); }
  .panel.from-right { animation: slide-from-right var(--t-tab) var(--ease-out) both; }
  .panel.from-left { animation: slide-from-left var(--t-tab) var(--ease-out) both; }
  @keyframes -global-slide-from-right { from { opacity: 0; transform: translateX(14px); } }
  @keyframes -global-slide-from-left { from { opacity: 0; transform: translateX(-14px); } }
</style>
