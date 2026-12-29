<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { prefersReducedMotion } from "svelte/motion";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { amber, buttons, changeText, commandFor, label, neverBoxWords, position, reportWords, cardTipFor, tipLabel, typeLabel, type Action, type CardFix } from "./cardView";
  import { deliver, preview, type FeedbackEvent } from "./feedback";

  // The suggestion card beside an underline (the extension's fix card). Rust decides when it opens and closes (hover.rs,
  // cards.rs): `card-open` brings the fix to show, the page reports its height (`card_layout`), Rust places and shows the
  // window and says where to grow from (`card-shown`); `card-close` shrinks it, and the page then calls `card_hidden`.
  // The window never takes focus, so the writer's keys keep going to the app. The wording is ui-strings.json's.
  let fix = $state<CardFix | null>(null);
  let phase = $state<"closed" | "open" | "closing">("closed");
  let origin = $state("0px 0px");
  let frame: HTMLElement;

  // "Report as wrong": what would go is shown first, masked as it will go; nothing is sent until Send report. The card never takes the keyboard,
  // so there is no box to type a correction in (the extension's card has one).
  let facts = $state<{ model: string | null; version: string } | null>(null);  // model: null when the suggestion's model isn't ours
  let report = $state<{ event: FeedbackEvent; shown: ReturnType<typeof preview>; sent: boolean } | null>(null);
  let note = $state("");
  let pending = $state("");

  async function run(name: string, work: () => Promise<void>) {
    if (pending) return;
    const id = fix?.id;
    pending = name;
    note = "";
    try { await work(); }
    catch (why) { if (fix?.id === id) note = String(why); }
    finally { if (fix?.id === id) pending = ""; }
  }

  listen<CardFix>("card-open", ({ payload }) => {
    pending = "";
    fix = payload;
    report = null;
    note = "";
    facts = null;
    invoke<{ model: string | null; version: string }>("report_facts").then((f) => fix?.id === payload.id && (facts = f), () => {});
  });
  listen<{ x: number; y: number }>("card-shown", ({ payload }) => {
    const clamp = (v: number, max: number) => Math.min(Math.max(v, 0), max);
    origin = `${clamp(payload.x, innerWidth)}px ${clamp(payload.y, innerHeight)}px`;
    phase = "open";
  });
  listen("card-close", () => {
    phase = "closing";
    // No shrink to wait for.
    if (prefersReducedMotion.current) hidden();
  });

  // The window's height (the card and its frame), on every change of the content.
  $effect(() => {
    const watch = new ResizeObserver(() => fix && invoke("card_layout", { id: fix.id, height: frame.offsetHeight }));
    watch.observe(frame);
    return () => watch.disconnect();
  });
  $effect(() => {
    if (fix) invoke("card_layout", { id: fix.id, height: frame.offsetHeight });
  });

  function ended(e: AnimationEvent) {
    if (e.target === e.currentTarget && phase === "closing") hidden();
  }

  function hidden() {
    if (phase !== "closing") return;
    phase = "closed";
    invoke("card_hidden");
  }

  // Never check this box: Rust keeps the box in the settings and stops checking it; a box it can't tell apart says why here.
  function neverBox() {
    return run("neverBox", async () => {
      const id = fix?.id;
      await invoke("never_box");
      if (id === fix?.id) await invoke("card_close");
    });
  }

  function showReport() {
    if (!fix || !facts?.model) return;
    const event: FeedbackEvent = { sentence: fix.sentence, original: fix.original, suggestion: fix.replacement, rule: fix.rule ?? null, outcome: "reported", model: facts.model, version: facts.version };
    note = "";
    report = { event, shown: preview(event), sent: false };
  }

  async function sendReport() {
    if (!report) return;
    const id = fix?.id, event = report.event;
    note = "";
    const sent = await deliver(event, { add: (r) => invoke("feedback_sent_add", { report: r }) });
    if (id !== fix?.id || !report) return;
    report.sent = sent;
    note = sent ? reportWords.sent : reportWords.failed;
  }

  // Done: the writer says it was wrong, so the suggestion goes. `quiet`: with sharing on, no second report of a dismissal.
  async function reportDone() {
    const id = fix?.id;
    if (id === undefined) return;
    await invoke("dismiss", { id, quiet: true });
    if (id === fix?.id) await invoke("card_close");
  }

  async function act(action: Action) {
    if (!fix) return;
    const { command, args } = commandFor(action, fix);
    const id = fix.id;
    await invoke(command, args);
    // Accept and Dismiss are the panel's commands; the card then goes (Next opens the next one in its place).
    if (action !== "next" && id === fix?.id) await invoke("card_close");
  }
</script>

<div class="frame" bind:this={frame}>
  {#if fix}
    {@const change = changeText(fix)}
    {#if report}
    <div class="card" class:open={phase === "open"} class:closing={phase === "closing"} style="transform-origin: {origin}" onanimationend={ended} role="dialog" aria-label={reportWords.title}>
      <div class="label"><span>{reportWords.title}</span></div>
      {#if report.shown}
        <p class="preview">{report.shown.sentence}</p>
        <p class="change">
          {#if report.shown.original}<del>{report.shown.original}</del> <Icon name="arrow-right" size={14} />{/if}
          <ins>{report.shown.suggestion || change.to}</ins>
        </p>
        <p class="reason">{reportWords.sends}</p>
      {:else}
        <p class="reason">{reportWords.cant}</p>
      {/if}
      <p class="reason" role="status">{note}</p>
      <div class="actions">
        {#if report.sent}
          <span data-button="report-done"><Button kind="primary" disabled={!!pending} activity={pending === "reportDone" ? "working" : undefined} onclick={() => run("reportDone", reportDone)}>{reportWords.done}</Button></span>
        {:else}
          {#if report.shown}<span data-button="report-send"><Button kind="primary" disabled={!!pending} activity={pending === "sendReport" ? "working" : undefined} onclick={() => run("sendReport", sendReport)}>{reportWords.send}</Button></span>{/if}
          <span data-button="report-cancel"><Button kind="quiet" disabled={!!pending} onclick={() => (report = null)}>{reportWords.cancel}</Button></span>
        {/if}
      </div>
    </div>
    {:else}
    <div class="card" class:open={phase === "open"} class:closing={phase === "closing"} class:clarity={amber(fix.kind)} style="transform-origin: {origin}" onanimationend={ended} role="dialog" aria-label={label}>
      <div class="label"><span class="type">{typeLabel(fix.kind)}</span><span>{position(fix.index, fix.total)}</span></div>
      <p class="change">
        {#if change.from}<del>{change.from}</del> <Icon name="arrow-right" size={14} /><span class="sr">{change.aria}</span>{/if}
        <ins>{change.to}</ins>
      </p>
      {#if fix.reason}<p class="reason">{fix.reason}</p>{/if}
      {#if cardTipFor(fix.rule)}<p class="reason tip"><strong>{tipLabel}:</strong> {cardTipFor(fix.rule)}</p>{/if}
      <div class="actions">
        {#each buttons(fix) as b (b.action)}
          <span data-button={b.action} data-id={fix.id}><Button kind={b.primary ? "primary" : "quiet"} disabled={!!pending} activity={pending === b.action ? "working" : undefined} onclick={() => run(b.action, () => act(b.action))}>{b.label}</Button></span>
        {/each}
      </div>
      {#if facts?.model}<button class="report-link" type="button" data-button="report" disabled={!!pending} onclick={showReport}>{reportWords.link}</button>{/if}
      <button class="report-link never" type="button" data-button="never-box" disabled={!!pending} data-activity={pending === "neverBox" ? "loading" : undefined} onclick={neverBox}>{neverBoxWords.link}</button>
      {#if note}<p class="reason" role="status">{note}</p>{/if}
    </div>
    {/if}
  {/if}
</div>

<style>
  :global(html, body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
  }
  /* Room for the card's shadow inside the window (place.rs CARD_FRAME). */
  .frame {
    padding: 4px 8px 20px;
  }
  /* The extension's in-page card: the dark card in both themes, its own light ink (as the panel). */
  .card {
    --ink: var(--card-ink);
    --line: var(--card-line);
    --muted: color-mix(in srgb, var(--card-ink) 65%, var(--card));
    --surface-sunk: color-mix(in srgb, var(--card-ink) 8%, var(--card));
    box-sizing: border-box;
    width: 320px;
    padding: 14px;
    background: var(--card);
    color: var(--ink);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: var(--shadow-card);
    font: var(--text-base) / 1.45 var(--font);
    opacity: 0;
  }
  /* The extension card's spring (content.js card-in) out of its underline, and back into it. */
  .card.open {
    opacity: 1;
    animation: card-in var(--t-open) cubic-bezier(0.34, 1.56, 0.64, 1) backwards;
  }
  .card.closing {
    animation: card-out var(--t-close) ease-in forwards;
  }
  p {
    margin: 0;
  }
  .label {
    display: flex;
    justify-content: space-between;
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
  }
  .type::before {
    content: "";
    display: inline-block;
    width: 7px;
    height: 7px;
    margin-right: 6px;
    border-radius: 50%;
    background: var(--error);
    vertical-align: 1px;
  }
  .clarity .type::before {
    background: var(--suggestion);
  }
  .type:empty::before {
    display: none;
  }
  .change {
    margin: 8px 0;
    font-size: 16px;
    overflow-wrap: anywhere;
  }
  del {
    color: var(--muted);
  }
  ins {
    text-decoration: none;
    font-weight: 650;
  }
  .sr {
    position: absolute;
    left: -9999px;
  }
  .reason {
    margin: 0 0 12px;
    color: var(--muted);
  }
  .report-link {
    margin: 8px 0 0;
    padding: 0;
    background: none;
    border: 0;
    color: var(--muted);
    font: inherit;
    font-size: 12px;
    text-decoration: underline;
    cursor: pointer;
  }
  .never {
    margin-left: 12px;
  }
  .report-link:hover {
    color: var(--ink);
  }
  .preview {
    max-height: 120px;
    margin: 8px 0;
    padding: 8px;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    font-size: 13px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  @keyframes card-in {
    from {
      opacity: 0;
      transform: scale(0.6);
    }
  }
  @keyframes card-out {
    from {
      opacity: 1;
    }
    to {
      opacity: 0;
      transform: scale(0.6);
    }
  }
</style>
