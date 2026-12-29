<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  // An icon and a short figure ("900 MB"). `label` is what the icon means, said to screen readers ("Download").
  let { icon, label, title, column = false, children }: { icon: IconName; label: string; title?: string; column?: boolean; children: Snippet } = $props();
</script>

<span class="chip" class:column {title}><Icon name={icon} size={16} /><span class="sr">{label}:{" "}</span><span>{@render children()}</span></span>

<style>
  .chip { display: inline-flex; align-items: center; gap: var(--space-1-5); font-variant-numeric: tabular-nums; white-space: nowrap; color: var(--muted); font-size: inherit; font-weight: 560; line-height: 1.2; }
  .chip.column { display: flex; justify-content: flex-end; }
  .chip > span:last-child { color: var(--ink); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
</style>
