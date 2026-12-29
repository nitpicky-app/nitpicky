<script lang="ts">
  // "See what's been sent" (opt-in sharing, ui/feedback.ts): the last 100 reports this computer sent, newest first, exactly as sent (masked). Clear list
  // empties the saved list; it does not take anything back from the project's database.
  import ListPage from "../../../extension/lib/ui/ListPage.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import type { Sent } from "./feedback";

  let { list, onclear, onback }: { list: Sent[]; onclear: () => void; onback: () => void } = $props();
  let confirming = $state(false), note = $state("");
  function clear() {
    if (!confirming) { confirming = true; return; }
    confirming = false;
    onclear();
    note = "The list is cleared.";
  }
</script>

<ListPage title="What's been sent" intro="The last suggestions you shared or reported from this computer, exactly as they were sent. Clearing the list here does not remove reports already shared." {onback}>
  <div class="group" id="sent-list">
    {#each list as item}
      <div class="item">
        <span class="what"><span class="change"><del>{item.original}</del> <Icon name="arrow-right" size={14} label="change to" /> {item.suggestion || "(removed)"}</span><small>{item.sentence}</small></span>
        <span class="outcome">{item.outcome}</span>
      </div>
    {:else}
      <p class="empty" role="status">Nothing has been sent.</p>
    {/each}
  </div>
  <div class="actions"><button type="button" id="sent-clear" disabled={!list.length} onclick={clear} onblur={() => (confirming = false)}>{confirming ? "Click again to clear the list" : "Clear list"}</button></div>
  <p class="note" role="status">{note}</p>
</ListPage>

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); max-height: 300px; overflow-y: auto; }
  .item { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) 0; }
  .item + .item { border-top: 1px solid var(--line); }
  .what { display: flex; flex-direction: column; min-width: 0; }
  .change { font-weight: 600; overflow-wrap: anywhere; }
  del { color: var(--muted); }
  small { color: var(--muted); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .outcome { flex: none; color: var(--muted); font-size: var(--text-xs); font-weight: 700; }
  .actions { margin-top: var(--space-3); }
  .actions button { font: inherit; font-weight: 700; padding: var(--space-1-5) var(--space-3); border: 0; border-radius: var(--radius-button); background: transparent; color: var(--ink); cursor: pointer; }
  .actions button:hover:not(:disabled) { background: var(--surface-sunk); }
  .actions button:disabled { opacity: 0.5; cursor: default; }
  .empty { margin: var(--space-3) 0; color: var(--muted); }
  .note { min-height: 1.2em; margin: var(--space-2) 0; color: var(--muted); font-size: var(--text-sm); }
</style>
