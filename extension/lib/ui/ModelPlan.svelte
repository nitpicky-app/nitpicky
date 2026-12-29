<script lang="ts">
  import type { Snippet } from "svelte";
  import { size, total, type Pick } from "../uses";
  import Chip from "./Chip.svelte";
  import Icon from "./Icon.svelte";
  let { choices, installed, children }: { choices: Pick[]; installed: (use: Pick["use"]) => boolean; children: Snippet<[Pick]> } = $props();
  const cost = $derived(total(choices));
  const download = $derived(total(choices.filter(m => !installed(m.use))).mb);
  const unmeasured = $derived(choices.filter(m => m.ram === null).map(m => m.name));
</script>

<h1 tabindex="-1">Get the models</h1>
<p class="totals">
  <Chip icon="download" label="To download">{size(download)}</Chip>
  <Chip icon="memory" label="Memory">{cost.ram.toFixed(1)} GB when used together</Chip>
</p>
{#if unmeasured.length}<p class="note">Not counted: the memory of {unmeasured.join(" and ")} hasn't been measured.</p>{/if}
<div class="plan">
  {#each choices as m (m.use)}
    <section class="model-row" data-use={m.use}>
      <span class="badge"><Icon name={m.use} size={22} /></span>
      <div class="info">
        <b><span class="sr">{m.title}:{" "}</span>{m.name}</b>
        <Chip icon="download" label="Download">{size(m.mb)}</Chip>
      </div>
      {@render children(m)}
    </section>
  {/each}
</div>

<style>
  h1 { margin: 0; outline: none; font-size: var(--text-xl); letter-spacing: -.02em; line-height: 1.2; }
  .totals { display: flex; flex-wrap: wrap; gap: var(--space-2) var(--space-5); margin: var(--space-3) 0 0; font-variant-numeric: tabular-nums; font-size: var(--text-base); }
  .note { margin: var(--space-2) 0 0; color: var(--muted); font-size: var(--text-sm); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .plan { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); margin-top: var(--space-6); padding: 0 var(--space-4-5); }
  .model-row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-4) var(--space-2); padding: var(--space-3) 0; }
  .model-row:first-child { padding-top: var(--space-4-5); }
  .model-row:last-child { padding-bottom: var(--space-4-5); }
  .model-row + .model-row { border-top: 1px solid var(--line); }
  .badge { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 12px; background: color-mix(in srgb, var(--teal) 34%, transparent); color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
  .info { display: grid; gap: var(--space-2); font-variant-numeric: tabular-nums; flex: 1 1 150px; min-width: 0; }
  .info b { overflow-wrap: anywhere; }
  .info :global(.chip) { font-size: var(--text-sm); }
  @container setup (min-width: 600px) {
    h1 { font-size: var(--text-2xl); }
    .totals { font-size: 16px; }
    .model-row { padding: var(--space-4-5) 0; }
    .model-row:has(> :global(section)) { display: grid; grid-template-columns: auto minmax(0, 1fr); row-gap: var(--space-5); }
    .model-row > :global(section) { grid-column: 2; }
    .model-row :global(.row) { margin-top: 0; }
    .info b { font-size: var(--text-md); }
    .info :global(.chip) { font-size: var(--text-base); }
  }
</style>
