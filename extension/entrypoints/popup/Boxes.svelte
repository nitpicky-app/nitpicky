<script lang="ts">
  // The text boxes turned off with "Never check this box" (chrome.storage.local `neverBoxes`), each with Check again, which is the
  // undo. A box found by its path says it may not stick. The list logic is writing-tools.js (boxRows, removeBox), which a node test runs.
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  const tools = (globalThis as any).NitpickyTools;
  type Row = { box: { site: string; kind: string; value: string }; text: string; note: string };
  let query = $state(""), message = $state("");
  const list = $derived(tools.normalizeBoxes(stored.neverBoxes));
  const rows = $derived<Row[]>(tools.boxRows(list, query));
  function again(row: Row) {
    save({ neverBoxes: tools.removeBox(list, row.box) });
    message = "Checked again. It applies the next time you click into that box.";
  }
</script>

<p class="title" id="box-list-title">Boxes turned off</p>
{#if list.length}<input id="box-search" class="search" type="search" placeholder="Search" aria-label="Search boxes" bind:value={query} />{/if}
<ul id="box-list">
  {#each rows as row (row.text)}
    <li>
      <span class="name">{row.text}{#if row.note}<small>{row.note}</small>{/if}</span>
      <button type="button" class="again" aria-label="Check again: {row.text}" onclick={() => again(row)}>Check again</button>
    </li>
  {/each}
</ul>
<p id="box-empty">{rows.length ? "" : list.length ? "Nothing matches." : "None. Use Never check this box on a suggestion or in the summary."}</p>
<p id="box-message" role="status">{message}</p>

<style>
  .title { margin: var(--space-6) 0 var(--space-2); font-size: var(--text-sm); font-weight: 700; color: var(--muted); }
  .search { width: 100%; box-sizing: border-box; font: inherit; padding: var(--space-1-5) var(--space-3); margin-bottom: var(--space-2); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  ul { margin: 0; padding: 0; list-style: none; max-height: 180px; overflow-y: auto; }
  li { display: flex; align-items: center; gap: var(--space-2); padding: var(--space-3) 0; border-top: 1px solid var(--line); }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .name small { display: block; color: var(--muted); font-size: var(--text-xs); }
  .again { font: inherit; font-weight: 700; padding: var(--space-1) calc(var(--space-1-5) + var(--space-1)); border: 0; border-radius: 8px; background: var(--surface-sunk); color: var(--ink); cursor: pointer; }
  #box-empty, #box-message { margin: var(--space-2) 0; font-size: var(--text-sm); color: var(--muted); min-height: 1em; }
</style>
