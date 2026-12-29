<script lang="ts">
  import Button from "./Button.svelte";
  // The line under a model list that compares this computer with ours, with "Test again" beside it (lib/speed.ts compareLine).
  // The model cards' own note stays under it (children).
  import type { Snippet } from "svelte";
  let { line, busy = false, onagain, children }: { line: string; busy?: boolean; onagain: () => void; children?: Snippet } = $props();
</script>

{#if line}
  <div class="speed-note">
    <p class="compare" id="speed-compare">{line}</p>
    <Button kind="quiet" disabled={busy} activity={busy ? "working" : undefined} onclick={onagain}>{busy ? "Testing…" : "Test again"}</Button>
    {#if children}{@render children()}{/if}
  </div>
{/if}

<style>
  .speed-note { margin: var(--space-3) 0 0; }
  .compare { margin: 0 0 var(--space-2); font-size: var(--text-sm); color: var(--muted); line-height: 1.4; overflow-wrap: anywhere; }
</style>
