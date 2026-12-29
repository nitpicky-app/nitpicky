<script lang="ts">
  import type { Snippet } from "svelte";
  let { checked = $bindable(false), label, name, id, disabled = false, onchange, children }: {
    checked?: boolean; label: string; name?: string; id?: string; disabled?: boolean; onchange?: (checked: boolean) => void; children?: Snippet;
  } = $props();
</script>

<label class="toggle">
  <span class="text"><span class="label">{label}</span>{#if children}<small>{@render children()}</small>{/if}</span>
  <input class="switch" type="checkbox" {id} {name} bind:checked {disabled} onchange={() => onchange?.(checked)} />
</label>

<style>
  .toggle { display: flex; align-items: center; justify-content: space-between; gap: var(--space-4); min-height: 44px; padding: var(--space-3) 0; cursor: pointer; }
  .text { display: flex; flex-direction: column; }
  .label { font-size: var(--text-base); }
  small:empty { margin-top: 0; }
  small { margin-top: var(--space-1); color: var(--muted); font-size: var(--text-sm); line-height: 1.35; }
</style>
