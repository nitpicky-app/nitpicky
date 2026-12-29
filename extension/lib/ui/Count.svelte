<script lang="ts">
  import { Spring, prefersReducedMotion } from "svelte/motion";
  // A number that springs to its new value when it changes (the pill's and the popup header's counts).
  let { value }: { value: number } = $props();
  const spring = new Spring(0, { stiffness: 0.18, damping: 0.55 });
  $effect(() => { spring.set(value, { instant: prefersReducedMotion.current }); });
</script>

<span class="count" data-value={value}>{Math.round(spring.current)}</span>

<style>
  .count { font-variant-numeric: tabular-nums; }
</style>
