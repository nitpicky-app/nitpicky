<script lang="ts">
  import { onMount } from "svelte";
  // value: 0-100, or null when the number hasn't been measured. The bar fills from empty when it first shows or the value changes.
  let { value, tone, label }: { value: number | null; tone: "find" | "right" | "overall" | "kept"; label: string } = $props();
  let shown = $state(false);
  onMount(() => { requestAnimationFrame(() => { shown = true; }); });
</script>

<!-- Not measured, it is no meter: that role needs a value. -->
<div class="meter" class:na={value === null} {...value === null ? { role: "img", "aria-label": `${label}: not tested` }
  : { role: "meter", "aria-label": label, "aria-valuemin": 0, "aria-valuemax": 100, "aria-valuenow": value, "aria-valuetext": `${value}` }}>
  <i class={tone} style:transform={value === null ? "none" : `scaleX(${shown ? value / 100 : 0})`}></i>
</div>

<style>
  .meter { height: 6px; border-radius: var(--radius-pill); background: var(--line); overflow: hidden; }
  i { display: block; height: 100%; border-radius: var(--radius-pill); transform-origin: left; transition: transform .6s var(--ease-out); }
  .find { background: var(--ink); }
  .right { background: var(--accepted-solid); }
  .overall { background: var(--suggestion); }
  .kept { background: #7fb6c2; }
  .na i { background: repeating-linear-gradient(90deg, var(--line) 0 6px, transparent 6px 10px); }
</style>
