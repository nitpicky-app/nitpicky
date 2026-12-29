<script lang="ts">
  import { deskCards, deskName, MODELS, type Desk } from "../../lib/models";
  import Count from "../../lib/ui/Count.svelte";
  import Meter from "../../lib/ui/Meter.svelte";
  // Home: this page first. The hero says what Nitpicky is doing here, in the spec's priority
  // order (off, paused, no model, no text box, the counts); below it, the model in use with its three bars.
  // With the desktop app present, its model; without it and with no browser model, a link that starts it (start.html, its own tab).
  let { ready, checkWriting, hostname, counts, enabled, pausedHere, engine, grammarVariant, noModel, browserNoModel, desktop, desk, onturnon, onpause, onreview, onchangemodel, onreport }: {
    ready: boolean; checkWriting: boolean; hostname: string; counts: { fixes: number; suggestions: number; words: number; status?: string | null } | null; enabled: boolean; pausedHere: boolean;
    engine: string; grammarVariant: string; noModel: boolean; browserNoModel: boolean; desktop: boolean; desk: Desk;
    onturnon: () => void; onpause: (on: boolean) => void; onreview: () => Promise<boolean>; onchangemodel: () => void; onreport: () => void;
  } = $props();
  const tools = (globalThis as any).NitpickyTools;
  let note = $state("");
  const mode = $derived(  // not "state": that name would shadow the $state rune
    !enabled ? "off" : pausedHere ? "paused" : noModel ? "nomodel" : !counts ? "nofield" : "counts");
  const clean = $derived(!!counts && counts.fixes + counts.suggestions === 0);
  // As the pill says it: nothing found yet isn't "Looks good" while the model is reading, offline, or couldn't read it all.
  const WAIT: Record<string, [string, string]> = { checking: ["Checking…", "The model is reading this text box."], careful: ["Checking more carefully…", "The desktop app is reading this text box."], offline: ["Model offline", "It will try again in a moment."], nomodel: ["No model", "This text box isn't checked."], partial: ["Couldn't check all", "Part of this text box is too long to check."] };
  const waiting = $derived(clean && !ready && browserNoModel ? WAIT.checking : clean && counts?.status ? WAIT[counts.status] ?? null : null);
  const model = $derived(!checkWriting ? null : desk.present ? deskCards(true).find((m) => m.id === desk.running)! : browserNoModel ? null : MODELS.find((m) => m.id === (engine === "tagger-thorough" ? "thorough" : grammarVariant === "light" ? "light" : "standard"))!);
  const bars = $derived(model ? ([["Finds mistakes", "recall", model.cweb?.recall ?? null, "find"], ["Its fixes are right", "precision", model.cweb?.precision ?? null, "right"], ["Style kept", "voice", model.kept, "kept"]] as const) : []);
  let opening = $state(false);
  async function review() {
    if (opening) return;
    opening = true;
    note = "";
    try {
      if (!(await onreview())) note = "Click into a text box on this page first, then Review all.";
    } catch (e) {
      note = String(e);
    } finally {
      opening = false;
    }
  }
</script>

<!-- Report a problem sits on the top line, where it shows without scrolling. -->
<div class="top-row">
  <div class="site"><span>{hostname || "This page"}</span>{#if counts && mode === "counts"}<span class="words">{tools.plural(counts.words, "word")}</span>{/if}</div>
  <button class="report" id="report-problem" type="button" onclick={onreport}>Report a problem</button>
</div>

<section class="hero" data-state={mode}>
  <p class="sr" aria-live="polite">{mode === "counts" && counts && !clean ? `${counts.fixes} ${counts.fixes === 1 ? "fix" : "fixes"}, ${counts.suggestions} ${counts.suggestions === 1 ? "suggestion" : "suggestions"}` : ""}</p>
  {#if mode === "off"}
    <p class="say">Nitpicky is off</p>
    <p class="sub">It isn't checking anything until you turn it on.</p>
    <div class="btns"><button class="btn primary" id="turn-on" type="button" onclick={onturnon}>Turn on</button></div>
  {:else if mode === "paused"}
    <p class="say">Paused on {hostname}</p>
    <p class="sub">Your writing here isn't being checked.</p>
    <div class="btns"><button class="btn primary" id="pause-here" type="button" onclick={() => onpause(false)}>Resume here</button></div>
  {:else if mode === "nomodel"}
    <p class="say">Add a model to start checking</p>
    <p class="sub">It takes a minute, and stays in this browser.</p>
    <div class="btns"><a class="btn primary" id="add-model" href="setup.html#models" target="_blank">Add a model</a></div>
  {:else if mode === "nofield"}
    <p class="say">Click into a text box on this page</p>
    <p class="sub">Its fixes and suggestions show up here.</p>
    {#if hostname}<div class="btns"><button class="btn ghost" id="pause-here" type="button" onclick={() => onpause(true)}>Pause on this site</button></div>{/if}
  {:else if counts}
    {#if waiting}<p class="say" data-activity={counts.status === "checking" || counts.status === "careful" ? "working" : undefined}>{waiting[0]}</p><p class="sub">{waiting[1]}</p>
    {:else if clean}<p class="say">Looks good</p><p class="sub">Nothing to fix in this text box.</p>
    {:else}
      <div class="big" aria-hidden="true">
        <div class="fixes" data-value={counts.fixes}><b><Count value={counts.fixes} /></b><span><i></i>{counts.fixes === 1 ? "fix" : "fixes"}</span></div>
        <div class="suggestions" data-value={counts.suggestions}><b><Count value={counts.suggestions} /></b><span><i></i>{counts.suggestions === 1 ? "suggestion" : "suggestions"}</span></div>
      </div>
    {/if}
    {#if note}<p class="note">{note}</p>{/if}
    <div class="btns">
      {#if waiting === WAIT.offline}<a class="btn primary" id="fix-model" href="setup.html#fix-model" target="_blank">Troubleshoot</a>
      {:else}<button class="btn primary" id="review" type="button" disabled={clean || opening} data-activity={opening ? "loading" : undefined} onclick={review}>{opening ? "Opening…" : "Review all"}</button>{/if}
      <button class="btn ghost" id="pause-here" type="button" disabled={!hostname} onclick={() => onpause(true)}>Pause on this site</button>
    </div>
  {/if}
</section>
{#if ready}
{#if desk.present}<p class="desktop" id="desk-line">Using the desktop app: <b>{deskName(desk.model, desk.ownGrammar)}</b></p>
{:else if checkWriting && desktop && !browserNoModel}<p class="desktop" id="desktop-line">Checking with the desktop app (its grammar model)</p>{/if}
{#if desk.notice}<p class="desktop notice" id="desk-notice">{desk.notice}</p>
{:else if checkWriting && !desk.present && !desktop && browserNoModel}
  <div class="start"><a class="btn ghost-line" id="start-desktop" href="start.html" target="_blank">Start the desktop app</a></div>
{/if}

{#if model}
  <section class="home-model card" aria-label="Model in use">
    <div class="head">
      <b>{model.name}</b><span class="tag">In use</span>
      <button class="link" id="change-model" type="button" onclick={onchangemodel}>Change model</button>
    </div>
    {#if bars.every(([, , value]) => value == null)}<p class="sub dark">Its accuracy hasn't been scored on the test the other models' bars show.</p>{:else}
    {#each bars as [label, term, value, tone]}
      <div class="metric">
        <div class="lbl"><span>{label} <em>{term}</em></span><b class:na={value == null}>{value == null ? "not tested" : `${value.toFixed(1)}%`}</b></div>
        <Meter {value} {tone} {label} />
      </div>
    {/each}
    {/if}
  </section>
{/if}
{/if}
<style>
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; margin: 0; }
  .top-row { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); margin: 0 0 var(--space-2); font-size: 12.5px; font-weight: 600; color: var(--muted); }
  .site { display: flex; min-width: 0; margin: 0; }
  .site span:first-child { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .words { flex: none; font-variant-numeric: tabular-nums; }
  .words::before { content: "\00b7"; margin: 0 var(--space-1-5); }
  .report { flex: none; padding: 0; background: none; border: 0; font: inherit; color: var(--muted); text-decoration: underline; text-underline-offset: 3px; cursor: pointer; }
  .report:hover { color: var(--ink); }
  .desktop { margin: calc(-1 * var(--space-1)) 2px var(--space-3); font-size: var(--text-sm); color: var(--muted); animation: fade-in var(--t-tab) var(--ease-out) both; }
  .desktop b { color: var(--ink); }
  .start { margin: calc(-1 * var(--space-1)) 0 var(--space-3); }
  .ghost-line { width: 100%; flex: none; background: var(--surface); color: var(--ink); border: 1px solid var(--line); }
  .ghost-line:hover:not(:disabled) { background: var(--surface-sunk); }
  @keyframes fade-in { from { opacity: 0; } }
  /* The light theme draws this card as the desktop app's (desktop/app/ui/theme.css): the cream surface with ink type; dark keeps the dark card. */
  @media (prefers-color-scheme: light) { :global(:root:not([data-theme="dark"])) .hero { --card: var(--surface); --card-ink: var(--ink); } }
  :global(:root[data-theme="light"]) .hero { --card: var(--surface); --card-ink: var(--ink); }
  .hero { background: var(--card); color: var(--card-ink); border-radius: var(--radius-card); padding: var(--space-4-5); margin-bottom: var(--space-4); box-shadow: var(--shadow-card); }
  .say { margin: 0; font-size: 19px; font-weight: 800; letter-spacing: -.01em; }
  .sub { margin: var(--space-2) 0 0; font-size: var(--text-sm); color: color-mix(in srgb, var(--card-ink) 70%, transparent); }
  .sub.dark { color: var(--muted); }
  .big, .btns { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: var(--space-2); }
  .big b { display: block; font-size: 38px; line-height: 1; font-weight: 800; letter-spacing: -.02em; font-variant-numeric: tabular-nums; }
  .big span { display: flex; align-items: center; gap: var(--space-2); margin-top: var(--space-1); font-size: 12.5px; color: color-mix(in srgb, var(--card-ink) 70%, transparent); }
  .big i { width: 8px; height: 8px; border-radius: 50%; }
  .fixes i { background: #e8687a; } .suggestions i { background: #e0b54a; }
  .note { margin: var(--space-2) 0 0; font-size: var(--text-sm); color: #e0b54a; }
  .btns { margin-top: var(--space-4); }
  .btn { display: inline-flex; align-items: center; justify-content: center; padding: var(--space-2) 0; border-radius: var(--radius-button); font: inherit; font-size: 13px; font-weight: 700; text-decoration: none; cursor: pointer; transition: transform var(--t-press) var(--ease-out), filter .15s; }
  .btn:active:not(:disabled) { transform: translateY(1px) scale(.98); }
  .btn:disabled { opacity: .45; cursor: default; }
  .primary { background: var(--teal); color: var(--on-accent); border: 0; }
  .primary:hover:not(:disabled) { filter: brightness(1.05); }
  .ghost { background: transparent; color: var(--card-ink); border: 1px solid color-mix(in srgb, var(--card-ink) 25%, transparent); }
  .card { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-4-5); }
  .head { display: flex; align-items: center; gap: var(--space-2); margin-bottom: var(--space-2); font-size: 15px; }
  .head .link { margin-left: auto; }
  .tag { font-size: var(--text-xs); font-weight: 700; padding: calc(var(--space-1) / 2) var(--space-2); border-radius: var(--radius-pill); background: var(--teal); color: var(--on-accent); }
  .metric + .metric { margin-top: var(--space-2); }
  .lbl { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); font-size: var(--text-sm); margin-bottom: var(--space-1); }
  .lbl em { font-style: normal; color: var(--muted); font-size: var(--text-xs); }
  .lbl b { font-variant-numeric: tabular-nums; } .na { color: var(--muted); font-style: italic; font-weight: 400; }
  .link { padding: 0; background: none; border: 0; font: inherit; font-size: 13px; font-weight: 700; color: var(--ink); text-decoration: underline; text-underline-offset: 3px; cursor: pointer; }
</style>
