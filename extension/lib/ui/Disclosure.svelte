<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  let { label, open = $bindable(false), children }: { label: string; open?: boolean; children: Snippet } = $props();
  const id = `d${Math.random().toString(36).slice(2, 9)}`;
</script>

<button type="button" class="toggle" aria-expanded={open} aria-controls={id} onclick={(event) => { event.stopPropagation(); open = !open; }}>
  {label}<span class="chev"><Icon name="chevron" size={16} /></span>
</button>
<div class="body" class:open {id} inert={!open}><div>{@render children()}</div></div>

<style>
  .toggle {
    display: flex; align-items: center; justify-content: space-between; width: 100%; margin: var(--space-3) 0 0; padding: var(--space-3) 0 var(--space-1);
    font: inherit; font-size: var(--text-sm); font-weight: 700; color: var(--ink); background: none; border: 0; border-top: 1px solid var(--line); cursor: pointer;
  }
  .toggle:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; }
  .chev { display: inline-flex; transform: rotate(90deg); transition: transform var(--t-fold) var(--ease-out); }
  .toggle[aria-expanded="true"] .chev { transform: rotate(270deg); }
  /* Height and opacity open together; closed, it is also hidden (visibility waits for the fade), so nothing in it takes a Tab. */
  .body { display: grid; grid-template-rows: 0fr; opacity: 0; visibility: hidden; transition: grid-template-rows var(--t-fold) var(--ease-out), opacity var(--t-fold) var(--ease-out), visibility 0s linear var(--t-fold); }
  .body.open { grid-template-rows: 1fr; opacity: 1; visibility: visible; transition-delay: 0s; }
  .body > div { overflow: hidden; min-height: 0; }
</style>
