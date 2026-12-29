<script lang="ts">
  import type { Snippet } from "svelte";
  let { id, kind = "primary", disabled = false, type = "button", label, activity, onclick, children }: {
    id?: string; kind?: "primary" | "outline" | "quiet"; disabled?: boolean; type?: "button" | "submit"; label?: string; activity?: "loading" | "working"; onclick?: (event: MouseEvent) => void; children: Snippet;
  } = $props();
</script>

<button {id} {type} class={kind} {disabled} aria-label={label} data-activity={activity} aria-busy={activity ? true : undefined} {onclick}>{@render children()}</button>

<style>
  button {
    display: inline-flex; align-items: center; gap: var(--space-2); font: inherit; font-size: var(--text-base); font-weight: 700;
    padding: var(--space-2) var(--space-4); border: 0; border-radius: var(--radius-button); cursor: pointer;
    transition: transform var(--t-press) var(--ease-out), background-color .15s;
  }
  button:hover:not(:disabled) { transform: translateY(-1px); }
  button:active:not(:disabled) { transform: translateY(1px) scale(.98); }
  button:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; }
  button:disabled { opacity: .5; cursor: default; }
  .primary { background: var(--teal); color: var(--on-accent); }
  /* An action on its own, beside no primary button: it has to look like one. */
  .outline { background: var(--surface); color: var(--ink); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 30%, transparent); }
  .quiet { background: transparent; color: var(--ink); }
  .outline:hover:not(:disabled), .quiet:hover:not(:disabled) { background: var(--surface-sunk); }
</style>
