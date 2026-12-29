<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import { fade } from "svelte/transition";
  import Tabs, { TABS } from "../../../extension/entrypoints/popup/Tabs.svelte";
  import { ms, view as swap, type Dir } from "../../../extension/lib/ui/motion";
  import Wordmark from "../../../extension/lib/ui/Wordmark.svelte";
  import BoxesPage from "./BoxesPage.svelte";
  import MemoryList from "./MemoryList.svelte";
  import PopupHome from "./PopupHome.svelte";
  import PopupSettings from "./PopupSettings.svelte";
  import PopupTools from "./PopupTools.svelte";
  import RulesList from "./RulesList.svelte";
  import TroublePage from "./TroublePage.svelte";
  import SentPage from "./SentPage.svelte";
  import { reportProblem, type Sent } from "./feedback";
  import { version } from "../src-tauri/tauri.conf.json";
  import type { Ignored } from "./memory";
  import { tabAlert, type Now, type Page, type Part, type Settings, type Status } from "./popupView";

  // The tray popup (popup.rs): the extension popup's three tabs, Home, Tools and Settings, for the desktop app, and the pages that open over
  // Settings (PopupSettings.svelte, and the long lists). It replaces the tray's native menu and the old settings window.
  // Every change is saved at once, as the extension's popup does: Rust checks it, saves it and applies it, and answers with the notices; a
  // refused change says why and nothing changes.

  let s = $state<Settings | null>(null);
  let status = $state<Status | null>(null);
  let now = $state<Now>({ app: null, checked: false, suggestions: 0 });
  // Opt-in sharing: the reports sent from this computer, newest first (feedback.rs keeps the file; "See what's been sent").
  let sent = $state<Sent[]>([]);
  // The last app Nitpicky checked: the one to offer for the apps list.
  let recent = $state<string | null>(null);
  // A save in progress (a folder or model change waits for a restart): the controls are off meanwhile.
  let busy = $state(false);
  let error = $state<string | null>(null);
  let tab = $state("home");
  let page = $state<Page | "">("");
  // How a view arrives and leaves (motion.ts): a tab slides the way the tab bar goes, a page opened from Settings slides in from the right and
  // Back slides it out to the right, and a view replacing another in place fades.
  let tabDir = $state<Dir>("tab-next");
  let pageDir = $state<Dir>("fade");
  // Whether the popup is showing (popup.rs says): it reads the app's state only then.
  // Hidden at the start (popup.rs makes the window hidden): nothing is polled until the first popup-shown.
  let open = $state(typeof document === "undefined" || document.visibilityState !== "hidden");
  // The window's own motion: `closed` is the hidden look (see below), `entering` runs the open animation, `leaving` the short fade before it hides.
  let closed = $state(typeof document !== "undefined" && document.visibilityState === "hidden");
  let entering = $state(false);
  let leaving = $state(false);
  let box: HTMLElement | undefined;
  // The view in the panel: the tab, or the page over Settings. A change of it (not of the tab: that is the panel's) is what slides.
  const shown = $derived(tab === "home" ? "home" : !s ? "loading" : tab === "tools" ? "tools" : page || "settings");
  // Start with Windows: whether the Run value is there (autostart.rs).
  let autostart = $state(false);
  // Bumped by a refused change, so the controls are drawn again from what is saved (a switch keeps what was clicked until then).
  let epoch = $state(0);

  const chip = $derived(status?.checking ?? "Starting");
  const alert = $derived(tabAlert(s, status));
  const fadeMs = $derived(ms(180));

  // A second click may arrive while a model restarts. Apply it now, persist in order,
  // and only reconcile after the last write so an older answer cannot undo it.
  let writes = Promise.resolve();
  let revision = 0;
  let failed = false;
  function save(change: Partial<Settings>) {
    if (!s) return;
    const mine = ++revision;
    const patch = $state.snapshot(change);
    s = { ...s, ...change };
    if (change.paused !== undefined && (status?.checking === "On" || status?.checking === "Paused")) {
      status = { ...status, checking: change.paused ? "Paused" : "On" };
    }
    if (!busy) error = null;
    busy = true;
    writes = writes.then(async () => {
      try {
        const notices = await invoke<string[]>("save_settings", { change: patch });
        if (mine === revision && status) status = { ...status, notices };
      } catch (e) {
        error = String(e);
        failed = true;
      }
      if (mine !== revision) return;
      const next = await invoke<Settings>("get_settings").catch(() => null);
      if (mine !== revision) return;
      if (next) s = next;
      if (failed) {
        if (status && s) status = { ...status, checking: s.paused ? "Paused" : "On" };
        epoch++;
        failed = false;
      }
      busy = false;
      void refresh().catch(() => {});
    });
    return writes;
  }

  // A graphics card check (GpuSwitch.svelte): the controls stay off while it runs, and the settings are read again after it (Rust saved the switch).
  async function gpuRun<T>(work: () => Promise<T>): Promise<T> {
    busy = true;
    try {
      return await work();
    } finally {
      s = await invoke<Settings>("get_settings").catch(() => s);
      busy = false;
    }
  }

  // Reads everything again. The settings only when they changed (a shortcut's Pause), so a path being typed isn't overwritten.
  let refreshing = 0;
  async function refresh() {
    const generation = ++refreshing;
    const version = revision;
    try {
      const next = await invoke<Settings>("get_settings");
      if (version === revision && generation === refreshing && !busy && JSON.stringify(next) !== JSON.stringify(s)) s = next;
    } catch {
      // Still starting: the next poll tries again.
    }
    recent = await invoke<string | null>("recent_app");
    sent = await invoke<Sent[]>("feedback_sent").catch(() => sent);
    now = await invoke<Now>("now");
    const auto = await invoke<boolean>("get_autostart").catch(() => autostart);
    const current = await invoke<Status>("status");
    if (generation !== refreshing || version !== revision) return;
    if (!starting) autostart = auto;
    if (!busy) status = current;
  }

  let starting = $state(false);
  async function setAutostart(on: boolean) {
    starting = true;
    autostart = on;
    ++refreshing;
    error = null;
    try {
      autostart = await invoke<boolean>("set_autostart", { on });
    } catch (e) {
      autostart = !on;
      error = String(e);
      epoch++;
    } finally { starting = false; ++refreshing; }
  }

  async function show(name: string) {
    if (name === tab && !page) return;
    tabDir = TABS.findIndex(([n]) => n === name) >= TABS.findIndex(([n]) => n === tab) ? "tab-next" : "tab-back";
    pageDir = "fade";
    tab = name;
    page = "";
    await tick();
    document.querySelector<HTMLElement>(".panels")?.scrollTo({ top: 0 });
  }
  // "Report a problem": the page is in Settings; Home's link opens it with the box ready.
  async function openReport() {
    void show("settings");  // sets the tab before its first await
    pageDir = "fade";
    page = "report";
    await tick();
    document.getElementById("problem")?.focus();
  }
  // The page Back returns to, for the lists that open from a page; every other page opens from Settings itself.
  const PARENT: Partial<Record<Page, Page>> = { rules: "yours", words: "yours", ignored: "yours", boxes: "apps", sent: "general" };
  // The keyboard focus goes with the view: to the new page's title, and back to the row it came from.
  async function goto(p: Page | "", from = "") {
    pageDir = from ? "pop" : "push";
    page = p;
    await tick();
    document.querySelector<HTMLElement>(".panels")?.scrollTo({ top: 0 });
    const view = document.querySelector(`[data-view="${p || "settings"}"]`);
    const at = view?.querySelector<HTMLElement>(from ? `#open-${from}` : "h1");
    if (at && !from) at.tabIndex = -1;
    at?.focus({ preventScroll: !from });
  }
  const back = () => (page === "trouble" ? leaveTrouble() : page && goto(PARENT[page] ?? "", page));

  // A part's troubleshooting page (TroublePage.svelte), from its row on Home or from Settings; Back returns to where it was opened.
  let trouble = $state.raw<{ part: Part; from: "home" | "settings" }>({ part: "nothing", from: "settings" });
  async function openTrouble(part: Part, from = trouble.from) {
    trouble = { part, from };
    if (page === "trouble") {
      await tick();
      const title = document.querySelector<HTMLElement>('[data-view="trouble"] h1');
      if (title) { title.tabIndex = -1; title.focus(); }
      return;
    }
    if (tab !== "settings") void show("settings");  // sets the tab before its first await
    await goto("trouble");
  }
  async function leaveTrouble() {
    if (trouble.from === "settings") return goto("", "trouble");
    const part = trouble.part;
    await show("home");
    document.querySelector<HTMLElement>(`.failed[data-part="${part}"] button`)?.focus({ preventScroll: true });
  }
  // The buttons on a failed check: the ids are troubleshoot.rs's. A changed setting is saved, then the page checks again.
  const CHANGE: Record<string, Partial<Settings>> = { "use-standard": { grammar_model: "standard" }, "use-2b": { rewriter: "2b" }, resume: { paused: false }, "turn-on": { checkWriting: true } };
  async function act(id: string) {
    if (id.startsWith("part-")) return openTrouble(id.slice(5) as Part);
    if (id === "open-rewriter") return show("tools");
    if (id.startsWith("open-")) return goto(id.slice(5) as Page);
    if (id === "microphone-settings") return invoke("open_microphone_settings").catch((e) => { error = String(e); });
    const here = trouble;
    await save(CHANGE[id]!);
    if (page === "trouble" && trouble === here) await openTrouble(here.part);
  }

  // Cleared by the app (not saved from here), so a report arriving at the same moment can't bring the old list back; a refusal shows the saved list again.
  async function clearSent() {
    const previous = sent;
    sent = [];
    try { await invoke("feedback_sent_clear"); }
    catch (e) { sent = previous; error = String(e); }
  }
  let leavingFor = $state<"quit_app" | "open_setup" | null>(null);
  let working = $state(false);
  async function leave(command: "quit_app" | "open_setup") {
    if (leavingFor) return;
    leavingFor = command;
    working = false;
    error = null;
    try {
      // Give the webview one paint before the command can hide it.
      if (command === "quit_app") {
        await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
        working = true;
      }
      await invoke(command);
      if (command === "open_setup") leavingFor = null;
    } catch (e) {
      leavingFor = null;
      error = String(e);
    }
  }
  const setup = () => leave("open_setup");
  const quit = () => leave("quit_app");
  // Escape closes the popup, unless something in it took the key (a shortcut field leaving itself).
  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !e.defaultPrevented) invoke("popup_close");
  }

  // The opening: from the tray corner, a quick fade and a small slide up (motion.css's --t-open). The animation restarts each time.
  async function enter() {
    leaving = false;
    entering = false;
    closed = false;
    await tick();
    void box?.offsetWidth;
    entering = true;
  }

  onMount(() => {
    let alive = true;
    // A window that is already showing when the page loads (the dev build) is not "closed".
    const seen = () => { if (document.visibilityState === "visible" && closed) enter(); };
    document.addEventListener("visibilitychange", seen);
    (async () => {
      while (alive) {
        if (open) await refresh().catch(() => {});
        await new Promise((r) => setTimeout(r, !status || status.starting?.length || status.checking === "Starting" ? 500 : 3000));
      }
    })();
    const stops = [
      listen("settings-changed", () => open && refresh()),
      listen("popup-shown", () => {
        open = true;
        leavingFor = null;
        // A troubleshooting page stays: the popup hides while the writer looks elsewhere (Windows' settings, a terminal). Its checks run again.
        if (page === "trouble") void openTrouble(trouble.part);
        else page = "";
        refresh();
        enter();
      }),
      // popup.rs says it will hide in a moment: the content fades first. Then it has hidden: ready for the next opening, invisible until then.
      listen("popup-closing", () => (leaving = true)),
      listen("popup-hidden", () => {
        open = false;
        leaving = false;
        closed = true;
        entering = false;
      }),
    ];
    return () => {
      document.removeEventListener("visibilitychange", seen);
      alive = false;
      stops.forEach((f) => f.then((stop) => stop()));
    };
  });
</script>

<svelte:window onkeydown={keydown} />

<div class="frame">
  <div class="popup" class:closed class:entering class:leaving bind:this={box}>
    <header>
      <Wordmark width={92} />
      <div class="end">
        <!-- The state and its switch, on every tab: the switch pauses and resumes checking (as Pause on Home and Check my writing do). -->
        <label class="state" class:off={chip !== "On" && chip !== "Paused"}>
          <span id="state" role="status" data-activity={leavingFor ? working ? "working" : "loading" : busy ? "working" : undefined}>{leavingFor === "quit_app" ? "Quitting…" : leavingFor ? "Opening…" : chip}</span>
          <input class="switch" id="state-switch" type="checkbox" role="switch" aria-label="Check my writing" aria-checked={!s?.paused} checked={!s?.paused} disabled={!s}
            onchange={async (e) => { const box = e.currentTarget; await save({ paused: !box.checked }); box.checked = !s?.paused; }} />
        </label>
        <!-- Quit on every tab: an exit icon (not a power symbol, which would read as a second on/off), its name in the tooltip. -->
        <button class="quit" id="quit" type="button" aria-label="Quit Nitpicky" title="Quit Nitpicky" disabled={!!leavingFor} onclick={quit}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M6.5 2.5H4a1.25 1.25 0 0 0-1.25 1.25v8.5A1.25 1.25 0 0 0 4 13.5h2.5" /><path d="M10.5 5l3 3-3 3" /><path d="M13.25 8H6.5" /></svg>
        </button>
      </div>
    </header>
    <main class="panels" id="panels">
      {#each TABS as [name, label] (name)}
        {#if tab === name}
          <div class="panel" id="panel-{name}" role="tabpanel" aria-labelledby="tab-{name}" in:swap={() => ({ dir: tabDir })} out:swap={() => ({ dir: tabDir })}>
            {#key shown}
            <div class="view" data-view={shown} in:swap={() => ({ dir: pageDir })} out:swap={() => ({ dir: pageDir })}>
            {#if !page}<h1 class="sr">{label}</h1>{/if}
            {#key epoch}
            {#if name === "home"}
              <PopupHome {s} {status} {now} {open} onpause={(paused) => save({ paused })} onsetup={setup} onreport={openReport} ontrouble={(part) => openTrouble(part, "home")} />
            {:else if !s}
              <p class="muted">Nitpicky is starting…</p>
            {:else if name === "tools"}
              <PopupTools {s} models={status?.models ?? []} {save} run={gpuRun} />
            {:else if page === "rules"}
              <RulesList rules={s.rules ?? {}} disabled={busy} onchange={(rules) => save({ rules })} onback={back} />
            {:else if page === "words" || page === "ignored"}
              {#key page}
                <MemoryList kind={page} list={page === "words" ? (s.dictionary ?? []) : (s.ignored ?? [])} disabled={busy}
                  onchange={(list) => save(page === "words" ? { dictionary: list as string[] } : { ignored: list as Ignored[] })} onback={back} />
              {/key}
            {:else if page === "trouble"}
              {#key trouble}<TroublePage part={trouble.part} onaction={act} onback={back} onreport={openReport} />{/key}
            {:else if page === "sent"}
              <SentPage list={sent} onclear={clearSent} onback={back} />
            {:else if page === "boxes"}
              <BoxesPage boxes={s.boxes ?? []} {save} onback={back} />
            {:else}
              <PopupSettings {s} {page} {recent} {status} {busy} {autostart} {starting} {setAutostart} {save} run={gpuRun} sentCount={sent.length} onreport={(text) => reportProblem(text, s!.grammar_model, version)} onpage={(p) => (p === "trouble" ? openTrouble("nothing", "settings") : goto(p))} onback={back} ontools={() => show("tools")} onsetup={setup} />
            {/if}
            {/key}
            </div>
            {/key}
            {#if error}<p class="error" role="alert" transition:fade={{ duration: fadeMs }}>{error}</p>{/if}
          </div>
        {/if}
      {/each}
    </main>
    <Tabs current={tab} {alert} onchange={show} />
  </div>
</div>

<style>
  :global(html, body) {
    height: 100%;
    margin: 0;
    overflow: hidden;
    /* The window is transparent: the page draws its rounded body and shadow inside the frame (place.rs POPUP_FRAME). */
    background: transparent;
  }
  :global(#app) {
    height: 100%;
  }
  .frame {
    box-sizing: border-box;
    height: 100%;
    padding: 10px;
  }
  .popup {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
    background: var(--page);
    color: var(--ink);
    border: 1px solid var(--line);
    border-radius: 16px;
    box-shadow: var(--shadow-card);
  }
  header {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-3) var(--space-4) var(--space-2);
  }
  .end {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
  }
  .quit {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    padding: 0;
    background: none;
    border: 0;
    border-radius: 50%;
    color: var(--muted);
    cursor: pointer;
    transition: background-color 0.15s, color 0.15s;
  }
  .quit svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .quit:hover {
    background: var(--surface-sunk);
    color: var(--ink);
  }
  .quit:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: 1px;
  }
  .state {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: 13px;
    font-weight: 700;
    cursor: pointer;
  }
  .state.off {
    color: var(--muted);
  }
  /* The window opens with a quick fade and a small slide up from the tray corner, and fades before it hides. Hidden, it is invisible, so the first
     frame of the next opening is never the finished popup. */
  .popup.closed {
    opacity: 0;
    transform: translateY(8px);
  }
  .popup.entering {
    animation: popup-in var(--t-open) var(--ease-out) both;
  }
  .popup.leaving {
    opacity: 0;
    transition: opacity var(--t-close) var(--ease-out);
  }
  @keyframes -global-popup-in {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
  /* The views sit in one grid cell, so a view leaving and the one arriving cross over each other (transitions: extension/lib/ui/motion.ts). */
  .panels {
    flex: 1 1 auto;
    min-height: 0;
    padding: var(--space-3) var(--space-2) var(--space-4) var(--space-4);
    overflow: hidden auto;
    scrollbar-gutter: stable;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(min-content, 1fr);
  }
  .panel {
    grid-area: 1 / 1;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(min-content, 1fr) auto;
  }
  .view {
    grid-area: 1 / 1;
    min-height: 0;
  }
  .panel > .error {
    grid-area: 2 / 1;
  }
  .muted {
    margin: 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .error {
    margin: var(--space-3) 2px 0;
    color: var(--error);
    font-weight: 600;
  }
</style>
