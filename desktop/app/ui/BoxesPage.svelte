<script lang="ts">
  import { fade } from "svelte/transition";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import ListPage from "../../../extension/lib/ui/ListPage.svelte";
  import { boxRows, checkAgain, type Box } from "./boxes";

  // Settings, Boxes: the text boxes turned off with "Never check this box", each with Check again, which is the undo.
  let { boxes, save, onback }: { boxes: Box[]; save: (change: { boxes: Box[] }) => void; onback: () => void } = $props();
  let query = $state("");
  const rows = $derived(boxRows(boxes, query));
  const fadeMs = $derived(ms(150));
</script>

<ListPage title="Boxes turned off" intro="Text boxes you chose not to check. Check again brings one back at its next check." {onback}>
  {#if boxes.length}<input class="search" in:fade={{ duration: fadeMs }} type="search" placeholder="Search" aria-label="Search boxes" bind:value={query} spellcheck="false" />{/if}
  <div class="group">
    <ul>
      {#each rows as { app, what, box } (`${app} ${what}`)}
        <li transition:fold>
          <span>{app}, {what}</span>
          <Button kind="quiet" onclick={() => save({ boxes: checkAgain(boxes, box) })}>Check again</Button>
        </li>
      {/each}
    </ul>
    {#if !rows.length}<p class="empty" role="status" in:fade={{ duration: fadeMs }}>{boxes.length ? "Nothing matches." : "None. Use Never check this box on a suggestion."}</p>{/if}
  </div>
</ListPage>

<style>
  .search {
    width: 100%;
    box-sizing: border-box;
    margin-bottom: var(--space-2);
    font: inherit;
    padding: var(--space-1-5) var(--space-3);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
  }
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding-block: var(--space-3);
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-2);
    min-height: 40px;
  }
  li > :global(button) {
    margin-right: calc(-1 * var(--space-4));
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  li span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .empty {
    margin: 0;
    padding: var(--space-3) 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
</style>
