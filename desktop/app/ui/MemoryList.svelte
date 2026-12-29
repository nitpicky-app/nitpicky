<script lang="ts">
  // "Added words" (the personal dictionary) and "Ignored suggestions" (the ones turned down with Dismiss), as the extension's Settings has them: a search
  // box, Remove on every row, Clear all, and import and export as a plain text file. `list` is the saved list and `onchange` gets the new one (Settings
  // saves it at once, and the next check uses it): taking an entry out brings its suggestion back.
  import { fade } from "svelte/transition";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { ignoredRowText, ignoredToText, search, withIgnored, withWords, wordsToText, wordText, type Ignored } from "./memory";

  let { kind, list, disabled = false, onchange, onback }: { kind: "words" | "ignored"; list: (string | Ignored)[]; disabled?: boolean; onchange: (list: (string | Ignored)[]) => void; onback: () => void } = $props();
  const words = $derived(kind === "words");
  let query = $state(""), note = $state(""), confirming = $state(false);
  const shown = $derived(search(list as any[], query, (row: any) => (words ? wordText(row) : ignoredRowText(row))) as (string | Ignored)[]);

  function remove(row: string | Ignored) {
    onchange(list.filter((x) => x !== row));
    note = words ? `Removed ${row}. It will be checked again.` : "Brought back. It shows at the next check.";
  }
  function clear() {
    if (!confirming) { confirming = true; return; }
    confirming = false;
    onchange([]);
    note = words ? "Your words are cleared." : "Ignored suggestions are cleared.";
  }
  function exportFile() {
    const body = words ? wordsToText(list as string[]) : ignoredToText(list as Ignored[]);
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([body], { type: "text/plain" }));
    link.download = words ? "nitpicky-words.txt" : "nitpicky-ignored.txt";
    note = "Starting export…";
    link.click();
    URL.revokeObjectURL(link.href);
    setTimeout(() => { if (note === "Starting export…") note = ""; }, 1500);
  }
  async function importFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement, file = input.files?.[0];
    input.value = "";
    if (!file) return;
    note = "Importing…";
    let body: string;
    try { body = await file.text(); }
    catch (e) { note = String(e); return; }
    const next = words ? withWords(list as string[], body) : withIgnored(list as Ignored[], body);
    onchange(next);
    note = `Added ${next.length - list.length} from ${file.name}.`;
  }
</script>

<div class="top">
  <Button kind="quiet" onclick={onback}><Icon name="arrow-left" size={16} />Back</Button>
</div>
<h1>{words ? "Added words" : "Ignored suggestions"}</h1>
<p class="intro">{words ? "Words here are never marked as mistakes or changed. Add one with Add to dictionary on a spelling suggestion." : "You turned these suggestions down. They stay hidden until the words around them change."}</p>
<input class="search" type="search" placeholder="Search" aria-label={words ? "Search your words" : "Search ignored suggestions"} bind:value={query} spellcheck="false" />

<fieldset {disabled}>
  <div class="group">
    {#each shown as row (words ? row : (row as Ignored).key)}
      <div class="row" transition:fold>
        {#if words}
          <span class="word">{row}</span>
        {:else}
          {@const i = row as Ignored}
          <span class="what"><span class="change"><del>{i.original}</del> <Icon name="arrow-right" size={14} label="change to" /> {i.replacement}</span><small>{i.context}</small></span>
        {/if}
        <Button kind="quiet" onclick={() => remove(row)}>{words ? "Remove" : "Bring back"}</Button>
      </div>
    {:else}
      <p class="empty" role="status" in:fade={{ duration: ms(150) }}>{list.length ? "Nothing matches." : words ? "No words yet." : "Nothing ignored yet."}</p>
    {/each}
  </div>
  <div class="actions">
    <Button kind="quiet" disabled={!list.length} onclick={exportFile}>Export</Button>
    <label class="import"><Button kind="quiet" onclick={() => document.getElementById(`${kind}-import`)?.click()}>Import</Button><input id="{kind}-import" type="file" accept=".txt,text/plain" onchange={importFile} /></label>
    <Button kind="quiet" disabled={!list.length} onclick={clear}>{confirming ? "Click again to clear all" : "Clear all"}</Button>
  </div>
</fieldset>
<p class="note" role="status">{note}</p>

<style>
  .top { display: flex; justify-content: space-between; margin-inline: calc(-1 * var(--space-4)); }
  h1 { margin: var(--space-2) 0 var(--space-2); font-size: var(--text-lg); }
  .intro { margin: 0 0 var(--space-4); color: var(--muted); font-size: var(--text-sm); }
  .search { width: 100%; box-sizing: border-box; font: inherit; padding: var(--space-1-5) var(--space-3); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  fieldset { margin: 0; padding: 0; border: 0; min-width: 0; }
  .group { margin-top: var(--space-3); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); max-height: 300px; overflow-y: auto; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) 0; }
  .row > :global(button) { margin-right: calc(-1 * var(--space-4)); }
  .row + .row { border-top: 1px solid var(--line); }
  .word, .change { font-weight: 600; overflow-wrap: anywhere; }
  .what { display: flex; flex-direction: column; min-width: 0; }
  del { color: var(--muted); }
  small { color: var(--muted); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .actions { margin-left: calc(-1 * var(--space-4)); display: flex; gap: var(--space-2); margin-top: var(--space-3); flex-wrap: wrap; }
  .import { position: relative; }
  .import input { position: absolute; width: 1px; height: 1px; opacity: 0; pointer-events: none; }
  .empty { margin: var(--space-3) 0; color: var(--muted); }
  .note { min-height: 1.2em; margin: var(--space-2) 0; color: var(--muted); font-size: var(--text-sm); }
</style>
