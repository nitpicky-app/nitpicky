<script lang="ts">
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { fold } from "../../../extension/lib/ui/motion";
  import { historyNote, type Change, type Dismissed } from "./panelView";

  // The History tab (the extension's): what was dismissed, each with Restore, and what was fixed, newest first.
  let { fixed, dismissed, note, onrestore }: { fixed: Change[]; dismissed: Dismissed[]; note: string; onrestore: (d: Dismissed) => void } = $props();
</script>

{#snippet change(c: Change)}
  <span class="text" title={c.original}>{#if c.original}<del>{c.original}</del> <Icon name="arrow-right" size={14} label="change to" />{" "}{/if}<ins>{c.replacement || "(remove)"}</ins></span>
{/snippet}

<div class="history" data-history>
  <h3>Dismissed</h3>
  {#each dismissed as d (d.key)}
    <div class="row" transition:fold>
      {@render change(d)}
      <span data-button="restore" data-key={d.key}><Button kind="quiet" onclick={() => onrestore(d)}>Restore</Button></span>
    </div>
  {:else}
    <p class="nothing">Nothing dismissed.</p>
  {/each}
  <h3>Fixed</h3>
  {#each fixed as f, i (i)}
    <div class="row">{@render change(f)}</div>
  {:else}
    <p class="nothing">Nothing fixed yet.</p>
  {/each}
  {#if note}<p class="note" role="status" transition:fold>{note}</p>{/if}
  <p class="note">{historyNote}</p>
</div>

<style>
  h3 {
    margin: var(--space-4) 0 var(--space-1);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 700;
  }
  h3:first-child {
    margin-top: 0;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: 38px;
    padding: 3px 0;
    border-top: 1px solid var(--line);
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  del {
    color: var(--muted);
  }
  ins {
    text-decoration: none;
    font-weight: 700;
  }
  .row :global(button) {
    padding: 5px 10px;
    font-size: var(--text-sm);
  }
  .nothing,
  .note {
    margin: 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .note {
    margin-top: var(--space-3);
  }
</style>
