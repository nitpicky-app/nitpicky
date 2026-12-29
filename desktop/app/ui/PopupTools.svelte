<script lang="ts">
  import Extras from "../../../extension/lib/ui/Extras.svelte";
  import GpuSwitch from "./GpuSwitch.svelte";
  import OwnModel from "./OwnModel.svelte";
  import type { GpuChoice } from "./gpu";
  import { rewriterPace, rewriterState, type OwnModel as Own } from "./popupView";
  import Download from "../../../extension/lib/ui/Download.svelte";
  import { MODELS_PUBLISHED } from "../../../extension/lib/release";
  import { downloadModel } from "./modelDownload";

  // Tools (the extension's Tools tab): the rewriter (which one, and whether it is running), then the optional extras: Word lookup, Find
  // sources and Read aloud. `save` is the popup's: only the field changed.
  let { s, models, save, run }: {
    run: <T>(work: () => Promise<T>) => Promise<T>;
    s: { rewriterGpu: GpuChoice; rewriter: string; ownRewriter?: Own | null; fast_rewrites: boolean; citations: boolean; readAloud: boolean; wordLookup: boolean; voice: string; voiceSpeed: number };
    models: [string, string][]; save: (change: Record<string, unknown>) => void;
  } = $props();

  import { catalog, size } from "../../../extension/lib/uses";
  // One choice: how much time a rewrite may take. Fast and Normal are the 2B (one try and a retry, or four versions and the best of them), Best is the 4B's four.
  const { REWRITER, REWRITER_4B } = catalog;
  const PACES = [
    { name: "Fast", model: REWRITER, rewriter: "2b", fast_rewrites: true, seconds: REWRITER.secondsPer100Words, what: "One version, with fewer good rewrites." },
    { name: "Normal", model: REWRITER, rewriter: "2b", fast_rewrites: false, seconds: REWRITER.secondsPer100WordsBest4, what: "The best of four versions." },
    { name: "Best", model: REWRITER_4B, rewriter: "4b", fast_rewrites: false, seconds: REWRITER_4B.secondsPer100WordsBest4, what: "The best of four from a larger model." },
  ];
  const pace = $derived(rewriterPace(s));
  function choose({ rewriter, fast_rewrites }: (typeof PACES)[number]) {  // only what changes: naming the rewriter again would load it again
    save({ ...(rewriter !== s.rewriter && { rewriter }), ...(fast_rewrites !== s.fast_rewrites && { fast_rewrites }) });
  }
  const running = $derived(rewriterState(models));
  let note = $state("");
</script>

<h2>Rewriter <small id="rewriter-state" data-activity={running === "loading" ? "loading" : undefined}>{!running || running === "not loaded" ? "Starts when you use it" : running === "loading" ? "Starting…" : running === "ready" ? "Ready" : running === "failed" ? "Couldn't start" : running}</small></h2>
<div class="group" role="radiogroup" aria-label="Rewriter">
  {#each PACES as p (p.name)}
    <label class="choice">
      <span><b>{p.name}{p.name === "Normal" ? " · Default" : ""}</b>
        <small>{p.what} {p.seconds} s per 100 words.</small>
        <small>{p.model.size} model, {size(p.model.downloadGb * 1000)} download{p.model.memoryGb ? `, ${p.model.memoryGb} GB of memory when used` : ""}</small>
      </span>
      <input class="radio" type="radio" name="rewriter" value={p.name.toLowerCase()} checked={pace === p.name} onchange={() => choose(p)} />
    </label>
  {/each}
  <OwnModel job="rewriter" {s} {run} />
  <GpuSwitch section="rewriter" choice={s.rewriterGpu} watch={s.rewriter + (s.ownRewriter?.path ?? "")} {run} {save} />
</div>
{#if MODELS_PUBLISHED && !running && s.rewriter !== "own"}
  <!-- The chosen rewriter isn't one of the model server's: its file may not be there. One that is there isn't fetched again. -->
  <p class="get"><Download label="Download the {s.rewriter.toUpperCase()} rewriter" bind:note start={(progress, signal) => downloadModel(s.rewriter, progress, signal)} /></p>
  {#if note}<p class="hint" role="alert">{note}</p>{/if}
{/if}

<h2>Extras</h2>
<Extras {s} {save} />

<style>
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  .group > :global(* + *) {
    border-top: 1px solid var(--line);
  }
  h2 {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin: var(--space-6) 0 var(--space-3);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  h2:first-child {
    margin-top: var(--space-1);
  }
  h2 small {
    text-transform: none;
    letter-spacing: 0;
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .choice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: 48px;
    padding: var(--space-3) 0;
    cursor: pointer;
  }
  .choice span {
    font-variant-numeric: tabular-nums;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .choice small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .choice input {
    flex: none;
  }
  .hint {
    margin: var(--space-2) 0 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
</style>
