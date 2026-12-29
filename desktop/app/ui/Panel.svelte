<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, tick } from "svelte";
  import { prefersReducedMotion } from "svelte/motion";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Wordmark from "../../../extension/lib/ui/Wordmark.svelte";
  import { fold, view as slideView } from "../../../extension/lib/ui/motion";
  import Item from "./Item.svelte";
  import PanelHistory from "./PanelHistory.svelte";
  import PanelStats from "./PanelStats.svelte";
  import Selection, { type View } from "./Selection.svelte";
  import { neverBoxWords } from "./cardView";
  import { VOICE_STATUS } from "./extras";
  import { reading } from "./voiceView";
  import {
    ACCEPT_ALL_WAIT_MS, TABS, chipText, countLabel, emptyLine, nextToAccept, remember, spent, statsOf, sure, tabDir, typeCounts, unsureLabel,
    type Change, type Dismissed, type Entry, type Status, type Tab,
  } from "./panelView";

  // The suggestions panel, the window the pill opens (commands.rs `Panel`): the extension's summary card for the desktop, with its tabs
  // (Suggestions, Stats, History), the counts in its header, Accept all, and the selection view when text is selected. Rust opens and closes
  // it (panel-open / panel-close) and places it by the pill on the side that has room; the page grows it out of the pill, shrinks it back, then
  // asks Rust to hide the window (close_panel), and reports its height so Rust sizes the window to the content, as high as the work area allows
  // (past that the body scrolls).
  type Update = { items: Entry[]; status: Status; notice: string | null; edited: boolean; stale: number[]; unsure?: number; unsure_shown?: boolean };
  type Side = "above" | "below" | "left" | "right";

  // The events from Rust; let go of when the page goes (the page tests mount it again and again).
  const stops: Promise<() => void>[] = [];
  const on = <T,>(event: string, handler: (payload: T) => void) => stops.push(listen<T>(event, (e) => handler(e.payload)));
  onDestroy(() => stops.forEach((stop) => stop.then((f) => f())));

  // Keyed so an item still there after a recheck keeps its place: each recheck gives every item a new id, so a new item takes
  // the key of a shown one saying the same (original and replacement), else a fresh key.
  let items = $state<(Entry & { k: number })[]>([]);
  let status = $state<Status>("Idle");
  let careful = $state(false);
  let notice = $state<string | null>(null);
  // While the text is rechecked the session has no items: the kept list shows with its buttons off.
  let checking = $state(false);
  // The writer changed the text since these items' check (an Accept would be refused): buttons off until the recheck answers;
  // the items whose words changed (`stale`, by id) are dimmed at once.
  let edited = $state(false);
  let stale = $state<number[]>([]);
  // How many fixes Nitpicky isn't sure of, and whether they are in the list: only once the writer has asked.
  let unsure = $state(0);
  let unsureShown = $state(false);
  const sures = $derived(items.filter(sure).length);
  function showUnsure() {
    unsureShown = !unsureShown;
    if (!unsureShown) items = items.filter(sure);
    invoke("show_unsure", { on: unsureShown }).catch((e) => (actionNote = String(e)));
  }
  // An Accept waiting for its recheck: no "Nothing to fix" meanwhile (if nothing is left the panel shrinks away instead).
  let pending = $state(false);
  let fresh = 0;

  function keyed(list: Entry[]) {
    const shown = [...items];
    return list.map((item) => {
      const same = shown.findIndex((s) => s.original === item.original && s.replacement === item.replacement);
      return { ...item, k: same >= 0 ? shown.splice(same, 1)[0].k : fresh++ };
    });
  }

  // closed: the window is hidden (or about to show); open: grown; closing: shrinking, then hidden.
  let phase = $state<"closed" | "open" | "closing">("closed");
  // Where the pill is, so the panel grows out of it: clamped to the panel's edge so the grow isn't cut off by the window.
  let origin = $state("0px 0px");
  let side = $state<Side>("above");
  // The panel slides in from the pill's side: the pill is under it when the panel is above, and so on.
  const from = $derived({ above: [0, 10], below: [0, -10], right: [-10, 0], left: [10, 0] }[side]);
  let frame: HTMLElement;
  let card: HTMLElement;

  // The check shortcut's selection mode (Rust sends what to show), or null for the field's suggestions.
  let selection = $state<View | null>(null);

  // The tabs, and which way the last change went.
  let tab = $state<Tab>("suggestions");
  let dir = $state<"tab-next" | "tab-back">("tab-next");
  function show(next: Tab) {
    if (next === tab) return;
    dir = tabDir(tab, next);
    tab = next;
    scroller()?.scrollTo({ top: 0 });
  }

  // History (the extension's): this session's fixes and dismissals. A dismissal is kept in the settings; Restore takes it back from there.
  let fixed = $state<Change[]>([]);
  let dismissed = $state<Dismissed[]>([]);
  let historyNote = $state("");

  // The text the counts come from: what Nitpicky last read of the field, and the selection in it when the field can say. Stats are read
  // 0.5 s after the last update, never per keystroke.
  let fieldText = $state<{ text: string | null; selection: string | null } | null>(null);
  let readTimer: ReturnType<typeof setTimeout> | undefined;
  async function readText() {
    try {
      fieldText = await invoke("field_text_now");
    } catch {
      fieldText = null;
    }
  }
  const wanted = () => {
    clearTimeout(readTimer);
    if (phase === "open" && !selection) readTimer = setTimeout(readText, 500);
  };
  const whole = $derived(fieldText?.text ? statsOf(fieldText.text) : null);
  const picked = $derived(fieldText?.selection ? statsOf(fieldText.selection) : null);
  const selected = $derived(selection ? statsOf(selection.original) : null);
  let readAloud = $state(false);
  let voice = $state("idle");
  // Why a reading didn't start (the app refused it), until the next click.
  let voiceError = $state("");
  const voiceNote = $derived(voiceError || (voice === "failed" ? (VOICE_STATUS[voice] ?? "") : ""));
  on<string>("voice-state", (payload) => (voice = payload));
  // The click changes the button at once (loading, or back to the speaker); the engine's reports take over from there.
  function readOrStop() {
    voiceError = "";
    if (reading(voice)) {
      voice = "idle";
      invoke("stop_reading").catch((e) => (voiceError = String(e)));
      return;
    }
    voice = "loading";
    invoke("read_aloud", { text: fieldText?.text ?? "" }).catch((e) => {
      voice = "idle";
      voiceError = String(e);
    });
  }

  // Accept all: one Accept at a time, each once the recheck of the one before has answered (an Accept only holds for the text it was
  // checked on). `todo` is what was on the list when it was clicked, spent one by one; it ends when none is left, or when nothing
  // changes for a while (`wait` is true from an Accept until the recheck starts).
  let chain = $state<{ todo: Change[]; wait: boolean } | null>(null);
  let chainTimer: ReturnType<typeof setTimeout> | undefined;
  function endChain() {
    chain = null;
    clearTimeout(chainTimer);
  }
  function acceptAll() {
    if (chain || !sures) return;
    chain = { todo: items.filter(sure).map(({ original, replacement }) => ({ original, replacement })), wait: false };
    step();
  }
  function step() {
    if (!chain || chain.wait || checking || edited) return;
    const next = nextToAccept(chain.todo, items);
    if (!next) return endChain();
    chain = { todo: spent(chain.todo, next), wait: true };
    act("accept", next.id);
  }

  on<Update>("update", (payload) => {
    // While the text is rechecked the session sends 0 items: keep showing the last ones until the answer comes.
    checking = payload.status === "Checking";
    edited = payload.edited;
    stale = payload.stale;
    status = payload.status;
    if (!checking) {
      items = keyed(payload.items);
      unsure = payload.unsure ?? 0;
    }
    unsureShown = payload.unsure_shown ?? false;
    // The Accept's recheck is over with items left, or ended some other way (an error, another field, a pause): nothing waits.
    const rechecking = checking || payload.status === "Careful" || (typeof payload.status === "object" && "Done" in payload.status);
    if (items.length || !rechecking) pending = false;
    careful = payload.status === "Careful";
    notice = payload.notice;
    // The writer typed: the chain ends (they can press Accept all again), it does not carry on when the recheck lands.
    if (chain && payload.edited) endChain();
    if (chain) {
      if (checking) chain.wait = false;
      clearTimeout(chainTimer);
      chainTimer = setTimeout(endChain, ACCEPT_ALL_WAIT_MS);
      step();
    }
    wanted();
  });
  // The field can't say what is selected without a copy (cards.rs `selection-state`): the panel offers "Use selected text", whose
  // click is the ask for that copy.
  let unreadable = $state(false);
  on<string>("selection-state", (payload) => {
    unreadable = payload === "unreadable";
    wanted();
  });

  on<{ x: number; y: number; side?: Side; selection: View | null }>("panel-open", (payload) => {
    // The webview can finish resizing after panel-open. Resolve against the live panel box.
    origin = `clamp(0px, ${payload.x}px, 100%) clamp(0px, ${payload.y}px, 100%)`;
    side = payload.side ?? "above";
    selection = payload.selection;
    tab = "suggestions";
    phase = "open";
    action = null;
    actionNote = "";
    historyNote = "";
    pending = false;
    endChain();
    fieldText = null;
    if (!payload.selection) readText();
    invoke<{ readAloud?: boolean }>("get_settings").then((s) => (readAloud = !!s?.readAloud)).catch(() => {});
    report();
  });
  // The selection panel again after it was hidden mid-rewrite (the writer went elsewhere): as it was left, the rewrite's result
  // or its progress in it.
  on<{ x: number; y: number; side?: Side }>("panel-back", (payload) => {
    origin = `clamp(0px, ${payload.x}px, 100%) clamp(0px, ${payload.y}px, 100%)`;
    side = payload.side ?? "above";
    phase = "open";
    report();
  });
  on("panel-close", () => {
    phase = "closing";
    endChain();
    clearTimeout(readTimer);
    // No shrink to wait for.
    if (prefersReducedMotion.current) closed();
  });

  // The item collapses at once; Rust's next update says what is left.
  function act(command: "accept" | "dismiss" | "add_word", id: number) {
    const item = items.find((i) => i.id === id);
    if (item && command === "accept") fixed = remember(fixed, { original: item.original, replacement: item.replacement });
    if (item?.key && command === "dismiss") dismissed = remember(dismissed, { original: item.original, replacement: item.replacement, key: item.key });
    items = items.filter((i) => i.id !== id);
    pending ||= command === "accept";
    invoke(command, { id }).catch((e) => {
      pending = false;
      actionNote = String(e);
      endChain();
    });
  }

  // Restore: takes the dismissal out of the settings' list (as Settings' Ignored suggestions does); it shows again at the next check.
  async function restore(d: Dismissed) {
    dismissed = dismissed.filter((x) => x.key !== d.key);
    historyNote = "Restoring…";
    try {
      const s = await invoke<{ ignored: { key: string }[] }>("get_settings");
      await invoke("save_settings", { change: { ignored: s.ignored.filter((i) => i.key !== d.key) } });
      historyNote = "Restored. It shows again at the next check.";
    } catch (why) {
      dismissed = remember(dismissed, d);
      historyNote = String(why);
    }
  }

  // Never check this box: Rust keeps the box in the settings and stops checking it, and the panel goes; a box it can't tell apart says why.
  let actionNote = $state("");
  let action = $state<"selection" | "box" | null>(null);
  async function useSelected() {
    action = "selection";
    actionNote = "Reading selection…";
    try { await invoke("use_selected_text"); }
    catch (why) { action = null; actionNote = String(why); }
  }

  async function neverBox() {
    action = "box";
    actionNote = "Saving…";
    try {
      await invoke("never_box");
      phase = "closing";
      if (prefersReducedMotion.current) closed();
    } catch (why) {
      action = null;
      actionNote = String(why);
    }
  }

  function closed() {
    if (phase !== "closing") return;
    phase = "closed";
    invoke("close_panel");
  }

  // The element that scrolls (the field view's body, or the selection view's), and what is in it.
  const scroller = () => frame?.querySelector<HTMLElement>("[data-scroll]");
  // The height the window needs (the card's whole content, even while it scrolls), and each button's centre (for
  // --test-report-layout), on every change.
  function report() {
    if (!frame) return;
    const buttons = [...frame.querySelectorAll<HTMLElement>("[data-button]")].map((b) => {
      const r = b.getBoundingClientRect();
      return { name: b.dataset.button, id: Number(b.dataset.id), x: r.left + r.width / 2, y: r.top + r.height / 2 };
    });
    const dimmed = items.filter((i) => stale.includes(i.id)).map((i) => i.id);
    const body = scroller();
    invoke("layout", { height: frame.offsetHeight + (body ? body.scrollHeight - body.clientHeight : 0), buttons, dimmed });
  }
  // Also when the list or its dimming changes at the same height (--test-report-layout's buttons and dims).
  $effect(() => {
    void [items, stale, tab, selection, fieldText, notice, careful, actionNote];
    if (phase === "open") tick().then(report);
  });
  // The frame, and what is inside the scroller: its content growing past the window changes no frame.
  $effect(() => {
    void [tab, selection];
    const watch = new ResizeObserver(report);
    watch.observe(frame);
    tick().then(() => {
      const inner = scroller()?.firstElementChild;
      if (inner) watch.observe(inner);
    });
    return () => watch.disconnect();
  });

  function ended(e: AnimationEvent) {
    if (e.target === e.currentTarget && phase === "closing") closed();
    // Buttons settle in place once the grow ends.
    else report();
  }

  const counts = $derived({ suggestions: items.length, stats: 0, history: fixed.length + dismissed.length });
  const dot = $derived(checking || careful ? "busy" : items.length ? "some" : "none");
</script>

<div class="frame" bind:this={frame}>
  <div
    class="panel"
    bind:this={card}
    class:open={phase === "open"}
    class:closing={phase === "closing"}
    style="transform-origin: {origin}; --from-x: {from[0]}px; --from-y: {from[1]}px"
    onanimationend={ended}
    role="dialog"
    aria-label={selection ? "Selection" : "Suggestions"}
  >
    <header>
      <Wordmark width={84} />
      <span class="chip" data-dot={selection ? "some" : dot} id="chip" role="status">{selection ? "Selection" : chipText(items.length, status)}</span>
    </header>
    <!-- The counts the extension's pill and Stats tab give: the whole text, and the selection in it. -->
    {#if selected}
      <p class="counts" data-counts="selection">{countLabel(selected)} selected</p>
    {:else if whole}
      <p class="counts" data-counts="text">{countLabel(whole)}{#if picked}<span class="sel">{countLabel(picked)} selected</span>{/if}</p>
    {/if}

    {#if selection}
      <!-- Keyed: a new selection (the shortcut again) starts over and slides in. -->
      {#key selection}
        <div class="stage" in:slideView={() => ({ dir: "fade" })}><Selection view={selection} /></div>
      {/key}
    {:else}
      <div class="tabs" role="tablist" aria-label="Panel">
        {#each TABS as [name, label] (name)}
          <button type="button" role="tab" id="ptab-{name}" data-tab={name} aria-selected={tab === name} aria-controls="pbody" onclick={() => show(name)}>
            {label}{#if counts[name]}<span class="count">{counts[name]}</span>{/if}
          </button>
        {/each}
      </div>
      <div class="stage">
        <div class="body" id="pbody" role="tabpanel" aria-labelledby="ptab-{tab}" data-scroll>
          <div class="stack">
            {#key tab}
              <div class="view" in:slideView={() => ({ dir })} out:slideView={() => ({ dir })}>
                {#if tab === "suggestions"}
                  {#if notice}<p class="notice" transition:fold>{notice}</p>{/if}
                  {#if items.length}<p class="types">{typeCounts(items)}</p>{/if}
                  <!-- Always there, so the last item collapses away like the others. -->
                  <ul>
                    {#each items as item (item.k)}
                      <Item {item} disabled={checking || edited || !!chain} dimmed={stale.includes(item.id)} onaccept={() => act("accept", item.id)} ondismiss={() => act("dismiss", item.id)} onword={() => act("add_word", item.id)} />
                    {/each}
                  </ul>
                  {#if !items.length && !pending}<p class="empty">{emptyLine(status)}</p>{/if}
                  {#if unsure}<div class="use" data-button="unsure"><Button kind="quiet" disabled={checking || edited || !!chain} onclick={showUnsure}>{unsureLabel(unsure, unsureShown)}</Button></div>{/if}
                  {#if careful}<p class="careful">Checking more carefully…</p>{/if}
                  {#if unreadable}
                    <!-- No selection pattern: reading the selection means copying it (Ctrl+C in the app), so it is only ever on this click. -->
                    <div class="use" data-button="use-selected"><Button kind="quiet" disabled={action === "selection"} activity={action === "selection" ? "loading" : undefined} onclick={useSelected}>Use selected text</Button></div>
                    <p class="hint">Copies the selection to read it.</p>
                  {/if}
                {:else if tab === "stats"}
                  <PanelStats stats={whole} selection={picked} {readAloud} {voice} {voiceNote} onread={readOrStop} />
                {:else}
                  <PanelHistory {fixed} {dismissed} note={historyNote} onrestore={restore} />
                {/if}
              </div>
            {/key}
          </div>
        </div>
        <div class="foot">
          <div class="foot-row">
            <span data-button="never-box"><Button kind="quiet" disabled={action === "box"} activity={action === "box" ? "working" : undefined} onclick={neverBox}>{neverBoxWords.link}</Button></span>
            {#if tab === "suggestions" && sures > 1}
              <span data-button="accept-all" transition:fold><Button disabled={checking || edited || !!chain} onclick={acceptAll}>Accept {sures === items.length ? "all" : sures}</Button></span>
            {/if}
          </div>
          {#if actionNote}<p class="hint" role="status" transition:fold>{actionNote}</p>{/if}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  :global(html, body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
  }
  :global(*) {
    box-sizing: border-box;
  }
  /* Room for the card's shadow inside the window (place.rs PANEL_WIDTH: 10 px all round, as the tray popup's). */
  .frame {
    padding: 10px;
    color: var(--ink);
    font: var(--text-base) / 1.45 var(--font);
    -webkit-font-smoothing: antialiased;
  }
  /* The tray popup's body: the page colour, a 1 px line, 16 px corners and the card shadow. The window is at most the work area's height
     (Rust); past that the body scrolls (the wheel works without focus). */
  .panel {
    display: flex;
    flex-direction: column;
    max-height: calc(100vh - 20px);
    overflow: hidden;
    background: var(--page);
    border: 1px solid var(--line);
    border-radius: 16px;
    box-shadow: var(--shadow-card);
    opacity: 0;
  }
  /* Out of the pill's side: a short slide and a fade (motion.css's open and close times, its ease, no bounce). */
  .panel.open {
    opacity: 1;
    animation: panel-in var(--t-open) var(--ease-out) backwards;
  }
  .panel.closing {
    animation: panel-out var(--t-close) var(--ease-out) forwards;
  }
  @keyframes -global-panel-in {
    from {
      opacity: 0;
      transform: translate(var(--from-x), var(--from-y)) scale(0.97);
    }
  }
  @keyframes -global-panel-out {
    to {
      opacity: 0;
      transform: translate(var(--from-x), var(--from-y)) scale(0.97);
    }
  }
  header {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: 14px 16px 6px;
  }
  .chip {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 11px;
    border: 1px solid var(--line);
    border-radius: var(--radius-pill);
    background: var(--surface);
    font-size: 13px;
    font-weight: 700;
  }
  .chip::before {
    content: "";
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accepted-solid);
    transition: background-color 0.25s ease;
  }
  .chip[data-dot="some"]::before {
    background: var(--suggestion);
  }
  .chip[data-dot="busy"]::before {
    background: var(--muted);
  }
  .counts {
    flex: none;
    margin: 0;
    padding: 0 16px 6px;
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .sel {
    display: block;
    color: var(--ink);
  }
  .tabs {
    flex: none;
    display: flex;
    gap: 2px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    flex: 1 1 auto;
    margin-bottom: -1px;
    padding: 8px 6px;
    background: transparent;
    color: var(--muted);
    border: 0;
    border-bottom: 2.5px solid transparent;
    font: inherit;
    font-size: var(--text-base);
    font-weight: 700;
    white-space: nowrap;
    cursor: pointer;
    transition: color 0.15s ease, border-color var(--t-tab) var(--ease-out);
  }
  .tabs button:hover,
  .tabs button[aria-selected="true"] {
    color: var(--ink);
  }
  .tabs button[aria-selected="true"] {
    border-bottom-color: var(--ink);
  }
  .tabs button:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: -3px;
    border-radius: 8px;
  }
  .count {
    display: inline-block;
    min-width: 18px;
    margin-left: 5px;
    padding: 0 5px;
    background: var(--surface-sunk);
    border: 1px solid var(--line);
    border-radius: 9px;
    font-size: 11px;
    line-height: 16px;
    text-align: center;
  }
  /* The part under the header: the scrolling body, and the foot that stays in view. */
  .stage {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1 1 auto;
    min-height: 0;
    padding: 12px 10px 14px 16px;
    overflow: hidden auto;
    scrollbar-gutter: stable;
  }
  /* The tab leaving and the tab arriving share one cell while they cross. */
  .stack {
    display: grid;
  }
  .stack > :global(*) {
    grid-area: 1 / 1;
    min-width: 0;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  p {
    margin: 0;
  }
  .types {
    margin-bottom: var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .notice {
    margin-bottom: var(--space-3);
    padding: var(--space-2) var(--space-3);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
    font-size: var(--text-sm);
  }
  .empty {
    margin: var(--space-5) 0;
    color: var(--muted);
    text-align: center;
  }
  .careful {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .use {
    margin-top: var(--space-2);
  }
  .hint {
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .foot {
    flex: none;
    padding: 8px 20px 10px 16px; /* the cards' edges above: the body's padding and its scrollbar's gutter */
    background: var(--surface);
    border-top: 1px solid var(--line);
  }
  /* A quiet button's words start where the cards do. */
  .foot-row > [data-button="never-box"] {
    margin-left: -12px;
  }
  .foot-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .foot-row :global(button) {
    padding: 8px 12px;
    font-size: var(--text-sm);
  }
  .foot .hint {
    margin-top: var(--space-1);
  }
</style>
