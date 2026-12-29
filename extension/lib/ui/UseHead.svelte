<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";
  // A use's icon in its tinted badge, then its name: the heading of a Try it block.
  let { use, title, level = 2 }: { use: IconName; title: string; level?: 2 | 3 } = $props();
</script>

<svelte:element this={"h" + level} class="head"><span class="badge"><Icon name={use} size={20} /></span>{title}</svelte:element>

<style>
  .head { display: flex; align-items: center; gap: var(--space-2); margin: 0 0 var(--space-3); font-size: var(--text-md); line-height: 1.2; }
  .badge { flex: none; display: grid; place-items: center; width: 34px; height: 34px; border-radius: 10px; background: color-mix(in srgb, var(--teal) 34%, transparent); color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
</style>
