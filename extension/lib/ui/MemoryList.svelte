<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  // "Your words" (the personal dictionary) and "Ignored suggestions" (the ones turned down with Dismiss). Each has a search box,
  // Remove on every row, Clear all, and import and export as a plain text file. Both lists live in chrome.storage.local (`dictionary`, `ignored`);
  // removing an entry brings its suggestion back at the next check. The text format and the cleaning are public/memory.js's (NitpickyMemory).
  type Ignored = { key: string; original: string; replacement: string; context: string; at: number };
  let { kind, stored, save }: { kind: "words" | "ignored"; stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  const NM = (globalThis as any).NitpickyMemory;
  const words = $derived(kind === "words");
  let list = $state<any[]>([]), query = $state(""), note = $state(""), confirming = $state(false);

  const text = (item: any) => (words ? item : `${item.original} ${item.replacement} ${item.context}`).toLowerCase();
  const terms = $derived(query.toLowerCase().split(/\s+/).filter(Boolean));
  const shown = $derived(list.filter((item) => terms.every((t) => text(item).includes(t))));
  const field = $derived(words ? "dictionary" : "ignored");
  const store = (next: any[]) => { list = next; save({ [field]: next }); };

  function remove(item: any) {
    store(list.filter((i) => i !== item));
    note = words ? `Removed ${item}. It will be checked again.` : "Brought back. It will show at the next check.";
  }
  function clear() {
    if (!confirming) { confirming = true; return; }
    confirming = false;
    store([]);
    note = words ? "Your words are cleared." : "Ignored suggestions are cleared.";
  }
  function exportFile() {
    const body = words ? NM.wordsToText(list) : NM.ignoredToText(list);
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
    const before = list.length;
    const next = words ? NM.normalize({ dictionary: [...list, ...NM.parseWords(body)] }).dictionary
      : [...list, ...NM.parseIgnored(body).filter((i: Ignored) => !list.some((o) => o.key === i.key))].slice(-NM.MAX_IGNORED);
    store(next);
    note = `Added ${next.length - before} from ${file.name}.`;
  }

  onMount(() => {
    const saved = stored[field];
    list = !Array.isArray(saved) ? [] : words ? NM.normalize({ dictionary: saved }).dictionary
      : saved.filter((i: any) => i && typeof i === "object" && typeof i.key === "string");
  });
</script>

<p class="intro">{words ? "Words here are never marked as mistakes or changed." : "You turned these suggestions down. They stay hidden until the words around them change."}</p>
<div class="tools">
  <input id="{kind}-search" type="search" placeholder="Search" aria-label={words ? "Search your words" : "Search ignored suggestions"} bind:value={query} />
</div>
<div class="group" id="{kind}-list">
  {#each shown as item (words ? item : item.key)}
    <div class="item">
      {#if words}
        <span class="word">{item}</span>
      {:else}
        <span class="what"><span class="change"><del>{item.original}</del> <Icon name="arrow-right" size={14} label="change to" /> {item.replacement}</span><span class="context">{item.context}</span></span>
      {/if}
      <button type="button" class="remove" aria-label={words ? `Remove ${item}` : `Bring back ${item.original} to ${item.replacement}`} onclick={() => remove(item)}>{words ? "Remove" : "Bring back"}</button>
    </div>
  {:else}
    <p class="empty" role="status">{list.length ? "Nothing matches." : words ? "No words yet. Choose Add to dictionary on a spelling suggestion." : "Nothing ignored yet."}</p>
  {/each}
</div>
<div class="actions">
  <button type="button" id="{kind}-export" disabled={!list.length} onclick={exportFile}>Export</button>
  <label class="import">Import<input id="{kind}-import" type="file" accept=".txt,text/plain" onchange={importFile} /></label>
  <button type="button" id="{kind}-clear" disabled={!list.length} onclick={clear} onblur={() => (confirming = false)}>{confirming ? "Click again to clear all" : "Clear all"}</button>
</div>
<p class="note" role="status">{note}</p>

<style>
  .intro { margin: var(--space-2) 0 var(--space-3); font-size: var(--text-sm); color: var(--muted); }
  .tools { margin-bottom: var(--space-2); }
  input[type="search"] { width: 100%; box-sizing: border-box; font: inherit; padding: var(--space-1-5) var(--space-2); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); max-height: 260px; overflow-y: auto; }
  .item { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) 0; }
  .item + .item { border-top: 1px solid var(--line); }
  .word { font-weight: 600; overflow-wrap: anywhere; }
  .what { display: flex; flex-direction: column; min-width: 0; }
  .change { font-weight: 600; overflow-wrap: anywhere; }
  .context { font-size: var(--text-xs); color: var(--muted); overflow-wrap: anywhere; }
  .remove, .actions button, .import { font: inherit; font-weight: 700; padding: var(--space-1-5) var(--space-3); border: 0; border-radius: 8px; background: var(--surface-sunk); color: var(--ink); cursor: pointer; flex: none; }
  .actions { display: flex; gap: var(--space-2); margin-top: var(--space-4); flex-wrap: wrap; }
  .actions button:disabled { opacity: .5; cursor: default; }
  .import { position: relative; overflow: hidden; }
  .import input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .empty { margin: var(--space-3) 0; font-size: var(--text-sm); color: var(--muted); }
  .note { min-height: 1.2em; margin: var(--space-2) 0; font-size: var(--text-sm); color: var(--muted); }
</style>
