<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "../../lib/ui/Icon.svelte";
  // "See what's been sent" (opt-in sharing, public/feedback.js): the last 100 reports this browser sent, newest first, kept in chrome.storage.local
  // (`sentReports`, masked as they were sent). Clear list empties it; it does not take anything back from the project's database.
  type Sent = { sentence: string; original: string; suggestion: string; outcome: string; at: number };
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  let list = $state<Sent[]>([]), confirming = $state(false), note = $state("");

  function clear() {
    if (!confirming) { confirming = true; return; }
    confirming = false;
    list = [];
    save({ sentReports: [] });
    note = "The list is cleared.";
  }
  onMount(() => { list = Array.isArray(stored.sentReports) ? stored.sentReports.filter((r: any) => r && typeof r.sentence === "string") : []; });
</script>

<p class="intro">These are the last {list.length || "100"} suggestions you shared or reported from this browser, exactly as they were sent. Clearing the list here does not remove reports already shared.</p>
<div class="group" id="sent-list">
  {#each list as item}
    <div class="item">
      <span class="what"><span class="change"><del>{item.original}</del> <Icon name="arrow-right" size={14} label="change to" /> {item.suggestion || "(removed)"}</span><span class="context">{item.sentence}</span></span>
      <span class="outcome">{item.outcome}</span>
    </div>
  {:else}
    <p class="empty" role="status">Nothing has been sent.</p>
  {/each}
</div>
<div class="actions">
  <button type="button" id="sent-clear" disabled={!list.length} onclick={clear} onblur={() => (confirming = false)}>{confirming ? "Click again to clear the list" : "Clear list"}</button>
</div>
<p class="note" role="status">{note}</p>

<style>
  .intro { margin: var(--space-2) 0 var(--space-3); font-size: var(--text-sm); color: var(--muted); }
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); max-height: 300px; overflow-y: auto; }
  .item { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) 0; }
  .item + .item { border-top: 1px solid var(--line); }
  .what { display: flex; flex-direction: column; min-width: 0; }
  .change { font-weight: 600; overflow-wrap: anywhere; }
  .context { font-size: var(--text-xs); color: var(--muted); overflow-wrap: anywhere; }
  .outcome { flex: none; font-size: var(--text-xs); font-weight: 700; color: var(--muted); }
  .actions { display: flex; gap: var(--space-2); margin-top: var(--space-4); }
  .actions button { font: inherit; font-weight: 700; padding: var(--space-1-5) var(--space-3); border: 0; border-radius: 8px; background: var(--surface-sunk); color: var(--ink); cursor: pointer; }
  .actions button:disabled { opacity: .5; cursor: default; }
  .empty { margin: var(--space-3) 0; font-size: var(--text-sm); color: var(--muted); }
  .note { min-height: 1.2em; margin: var(--space-2) 0; font-size: var(--text-sm); color: var(--muted); }
</style>
