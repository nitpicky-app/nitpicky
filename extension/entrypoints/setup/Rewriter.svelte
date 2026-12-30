<script lang="ts">
  import { removeRewriter, type RewriterId } from "../../lib/model-files";
  import { downloadRewriter } from "../../lib/downloads";
  import { isRecommended, memoryNote, options, size, type Pick } from "../../lib/uses";
  import Button from "../../lib/ui/Button.svelte";
  import Chip from "../../lib/ui/Chip.svelte";
  import Download from "../../lib/ui/Download.svelte";
  // The rewriter's step in setup (one Download button, for the one chosen there), and its page in Settings (both, to add, switch and remove).
  // server: a rewriter answers outside the browser, the desktop app's ("desk") or the writer's own llama-server; that one is used while it does.
  let { setup = "", added, inUse = null, server = "", ram = null, busy = $bindable(false), onchanged }: {
    setup?: RewriterId | ""; added: Record<RewriterId, boolean>; inUse?: RewriterId | null; server?: "" | "desk" | "own"; ram?: number | null; busy?: boolean; onchanged: () => Promise<void>;
  } = $props();
  const list = options("extension", "rewrite") as (Pick & { id: RewriterId })[];
  let status = $state(""), failed = $state(false), removing = $state("");

  const fetching = (m: (typeof list)[number]) => async (progress: (percent: number) => void, signal: AbortSignal) => {
    await downloadRewriter(m.id, m.name, progress, signal);
    await chrome.storage.local.set({ rewriter: m.id, rewriteEnabled: true });
    await onchanged();
    status = "Added. Select some text and choose Rewrite.";
  };
  async function use(id: RewriterId) {
    await chrome.storage.local.set({ rewriter: id });
    await onchanged();
    status = "";
  }
  async function remove(id: RewriterId) {
    busy = true;
    removing = id;
    failed = false;
    try {
      await removeRewriter(id);
      chrome.runtime.sendMessage({ type: "nitpicky-offscreen-rewriter-off" }).catch(() => {});  // it may still be in memory
      await onchanged();
      status = "Removed.";
    } catch (e) {
      status = `Couldn't remove it: ${(e as Error).message}`;
    } finally {
      busy = false;
      removing = "";
    }
  }
</script>

<!-- A closed tab loses what has arrived since the download began: the browser asks first. -->
<svelte:window onbeforeunload={(e) => { if (busy) e.preventDefault(); }} />

{#snippet get(m: (typeof list)[number], label: string)}
  <Download {label} kind={m.id === (setup || "2b") ? "primary" : "outline"} bind:busy bind:note={status} bind:failed start={fetching(m)} disabled={busy} />
{/snippet}

<section class="rewriter" class:setup>
  {#if setup}
    <div class="row">{@render get(list.find((m) => m.id === setup)!, "Download the rewriter")}</div>
  {:else}
    <h2 tabindex="-1">Rewriter</h2>
    <p class="intro">Select text on a page and choose Rewrite for a clearer version that still sounds like you. The model stays in this browser once added, and you can switch any time.</p>
    {#if server}<p class="notice" id="rewriter-server">{server === "desk" ? "The desktop app is open, so its rewriter is used." : "A rewriter runs on this computer's llama-server, so that one is used."} The ones here are for when it isn't running.</p>{/if}
    <div class="list">
      {#each list as m (m.id)}
        {@const note = memoryNote(m, ram)}
        <div class="model" class:used={inUse === m.id} data-rewriter={m.id}>
          <p class="name"><b>{m.name}</b>{#if inUse === m.id}<span class="tag">In use</span>{:else if isRecommended(m)}<span class="tag quiet">Recommended</span>{/if}</p>
          <p class="suits">{m.suits}</p>
          <p class="chips"><Chip icon="download" label="Download">{size(m.mb)}</Chip><Chip icon="memory" label="Memory">{m.ram} GB when used</Chip></p>
          {#if note}<p class="warn">{note}</p>{/if}
          <div class="row">
            {#if !added[m.id]}{@render get(m, `Download the ${m.id.toUpperCase()}`)}
            {:else}
              {#if inUse !== m.id}<Button disabled={busy} onclick={() => use(m.id)}>Use this one</Button>{/if}
              <Button kind="outline" disabled={busy} activity={removing === m.id ? "working" : undefined} onclick={() => remove(m.id)}>{removing === m.id ? "Removing…" : "Remove"}</Button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}
  <p class="status" role="status">{busy && !removing ? "Keep this tab open until the download is done." : status}{#if failed}{" "}<a href="#fix-download" target="_blank">Troubleshoot</a>{/if}</p>
</section>

<style>
  .setup { flex: 1 1 100%; }
  h2 { margin: 0 0 var(--space-2); font-size: 19px; outline: none; }
  p { margin: 0; }
  .intro { margin-bottom: var(--space-4); color: var(--muted); max-width: 64ch; }
  .notice { margin: 0 0 var(--space-4); padding: var(--space-2) var(--space-3); border: 1px solid var(--line); border-radius: 10px; font-size: var(--text-sm); }
  .list { display: grid; gap: var(--space-3); }
  .model { display: flex; flex-direction: column; gap: var(--space-2); padding: var(--space-4-5); border: 1px solid var(--line); border-radius: var(--radius-card); }
  .model.used { border-color: var(--teal); box-shadow: inset 0 0 0 1px var(--teal); }
  .name { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-1) var(--space-2); font-size: var(--text-md); }
  .tag { font-size: var(--text-xs); font-weight: 650; padding: calc(var(--space-1) / 4) var(--space-2); border-radius: var(--radius-pill); background: var(--teal); color: var(--on-accent); }
  .tag.quiet { background: color-mix(in srgb, var(--teal) 34%, transparent); color: var(--ink); }
  .suits { color: var(--muted); }
  .chips { display: flex; flex-wrap: wrap; gap: var(--space-2) var(--space-4-5); }
  .warn { font-size: var(--text-sm); font-style: italic; }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-3); }
  .model .row { margin-top: auto; padding-top: var(--space-2); }
  .status { margin-top: var(--space-3); min-height: 1.4em; font-size: var(--text-sm); color: var(--muted); }
  .setup .status:empty { display: none; }
  a { color: var(--ink); }
  @container setup (min-width: 700px) { .list { grid-template-columns: 1fr 1fr; } }
</style>
