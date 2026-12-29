<script lang="ts">
  import { MODELS, type ModelFacts } from "../../lib/models";
  import { GRAMMAR_FILES, THOROUGH_FILES, copyGrammar, copyThorough, filesIn, removeSlot } from "../../lib/model-files";
  import { downloadGrammar } from "../../lib/downloads";
  import Download from "../../lib/ui/Download.svelte";
  import { folderNote, MODELS_PUBLISHED } from "../../lib/release";
  import Button from "../../lib/ui/Button.svelte";
  import Disclosure from "../../lib/ui/Disclosure.svelte";
  import { onMount } from "svelte";
  import type { Info } from "../../lib/speed";
  import { cardFigure, compare, loadInfo } from "../../lib/machine";
  import ModelCard from "../../lib/ui/ModelCard.svelte";
  import SpeedNote from "../../lib/ui/SpeedNote.svelte";
  let { setup = false, busy = $bindable(false), selected = $bindable("standard"), inUse = null, desk = null, deskName, grammarFiles, largeFiles, onchanged }: {
    setup?: boolean; busy?: boolean; selected?: ModelFacts["id"]; inUse?: ModelFacts["id"] | null; deskName?: string; desk?: { present: boolean; running?: string | null; notice?: string | null } | null; grammarFiles: { name: string; size: number }[]; largeFiles: { name: string; size: number }[]; onchanged: () => Promise<void>;
  } = $props();
  let info = $state<Info | null>(null), testing = $state(false);
  onMount(async () => { if (!setup) info = await loadInfo(); });
  async function again() { testing = true; info = await loadInfo(true) ?? info; testing = false; }
  let status = $state(""), failed = $state(false), input = $state<HTMLInputElement>(), second = $state<HTMLInputElement>();
  const model = $derived(MODELS.find((m) => m.id === selected)!);
  const needsGrammarToo = $derived(selected === "thorough" && !grammarFiles.length);
  async function picked(files: FileList | null, which: "grammar" | "large") {
    if (!files?.length) return;
    busy = true;
    failed = false;
    status = which === "large" ? "Copying the Thorough model's files. Keep this tab open." : `Copying the ${selected === "light" ? "Light" : "Standard"} model's files. Keep this tab open.`;
    try {
      if (which === "large") await copyThorough([...files]);
      else {
        await copyGrammar([...files], selected === "light");
        await chrome.storage.local.set({ grammarVariant: selected === "light" ? "light" : "standard" });  // the popup shows which one is in the slot
      }
      await onchanged();
      // Name what the folder lacked, so a wrong folder isn't mistaken for a finished step.
      const [have, needed] = which === "large" ? [await filesIn("grammar-large"), THOROUGH_FILES] : [await filesIn("grammar"), GRAMMAR_FILES];
      const missing = needed.filter((n) => !have.some((f) => f.name === n));
      status = missing.length ? `Copied, but these files are still missing: ${missing.join(", ")}. Choose the folder that has them.` : "Added. Nitpicky can use it now.";
    } catch (error) {
      status = `Couldn't copy those files: ${(error as Error).message}`;
    } finally {
      busy = false;
    }
  }
  // Every file, checked, in one click. Standard's come with Thorough's.
  async function fetchModel(progress: (percent: number) => void, signal: AbortSignal) {
    const id = selected;
    await downloadGrammar(id, model.name, progress, signal);
    await chrome.storage.local.set({ grammarVariant: id === "light" ? "light" : "standard" });
    await onchanged();
    status = "Added. Nitpicky can use it now.";
  }
  let removing = $state("");
  async function remove(slot: "grammar" | "grammar-large") {
    if (busy) return;
    busy = true;
    removing = slot;
    status = "Removing…";
    try {
      await removeSlot(slot);
      await onchanged();
      status = "Removed.";
    } catch (error) {
      status = String(error);
    } finally {
      removing = "";
      busy = false;
    }
  }
  const mb = (bytes: number) => `${Math.max(0.01, bytes / 2 ** 20).toFixed(bytes > 2 ** 20 ? 0 : 2)} MB`;
</script>

<section class="get-model" class:setup>
  {#if desk?.present}
    {#if !setup}<h2 tabindex="-1">Your models</h2>{/if}
    <p class="intro">The desktop app is providing your models ({deskName}). Nothing to add here.</p>
    <p class="note">Change the model in the popup or in the desktop app's settings.</p>
    {#if desk.notice}<p class="notice">{desk.notice}</p>{/if}
  {:else}
  {#if !setup}<h2 tabindex="-1">Choose a model</h2>{/if}
  {#if desk?.notice}<p class="notice">{desk.notice}</p>{/if}
  {#if !setup}
  <p class="intro">Each one stays in this browser once added. You can switch any time in the popup.{#if inUse}{" "}{MODELS.find((m) => m.id === inUse)!.name} is in use now.{/if}</p>
  <div class="models" role="radiogroup" aria-label="Model">
    {#each MODELS as m (m.id)}<ModelCard model={m} selected={selected === m.id} speedHere={cardFigure(m, info, false)} onselect={(id) => { selected = id; }} />{/each}
  </div>
  <SpeedNote line={compare(info, false)} busy={testing} onagain={again} />
  {/if}
  <div class="row">
    {#if MODELS_PUBLISHED}<Download label="Download {model.name}" kind="primary" bind:busy bind:note={status} bind:failed start={fetchModel} disabled={busy} />{/if}
    <input type="file" webkitdirectory hidden bind:this={input} onchange={() => picked(input?.files ?? null, selected === "thorough" ? "large" : "grammar")} />
    <span class="primary-action"><Button kind={MODELS_PUBLISHED ? "outline" : "primary"} disabled={busy} onclick={() => input?.click()}>Choose the {model.name} model folder</Button></span>
    {#if needsGrammarToo}
      <input type="file" webkitdirectory hidden bind:this={second} onchange={() => picked(second?.files ?? null, "grammar")} />
      <Button kind="outline" disabled={busy} onclick={() => second?.click()}>Choose the Standard model folder too</Button>
    {/if}
    <span class="note">{#if !setup}{folderNote()}{" "}{/if}{#if selected === "thorough" && !MODELS_PUBLISHED}Thorough also needs Standard's files.{/if}</span>
  </div>
  <p class="status" data-activity={busy ? "working" : undefined} role="status">{status}{#if failed}{" "}<a href="#fix-download" target="_blank">Troubleshoot</a>{/if}</p>
  {#if !setup}
  <div class="advanced">
    <Disclosure label="Advanced: model files">
      {#each [["Grammar model (Standard or Light)", grammarFiles, "grammar"], ["Thorough model", largeFiles, "grammar-large"]] as [title, files, slot]}
        <div class="slot">
          <p><b>{title}</b>{#if !(files as unknown[]).length}<span class="none"> not added</span>{/if}</p>
          {#if (files as unknown[]).length}
            <ul>{#each files as { name: string; size: number }[] as f}<li><code>{f.name}</code><small>{mb(f.size)}</small></li>{/each}</ul>
            <Button kind="quiet" disabled={busy} activity={removing === slot ? "working" : undefined} onclick={() => remove(slot as "grammar" | "grammar-large")}>{removing === slot ? "Removing…" : "Remove"}</Button>
          {/if}
        </div>
      {/each}
    </Disclosure>
  </div>
  {/if}
  {/if}
</section>

<style>
  .setup { flex: 1 1 100%; }
  .setup .status:empty { display: none; }
  h2 { margin: 0 0 var(--space-2); font-size: 19px; }
  .intro { margin: 0 0 var(--space-4); color: var(--muted); }
  .models { display: grid; gap: var(--space-3); }
  /* Keep the cost and score rows aligned even when a description takes another line. */
  @container setup (min-width: 800px) {
    .models { grid-template-columns: repeat(3, minmax(0, 1fr)); row-gap: 0; }
    .models :global(.model-card), .models :global(.pick) { display: grid; grid-row: span 6; grid-template-rows: subgrid; }
    .models :global(.pick) { grid-row: span 5; }
    .models :global(.acc) { grid-row: 5; }
  }
  .row { display: flex; align-items: center; gap: var(--space-4) var(--space-3); margin-top: var(--space-4); flex-wrap: wrap; }
  .notice { margin: 0 0 var(--space-3); padding: var(--space-2) var(--space-3); border: 1px solid var(--line); border-radius: 10px; font-size: var(--text-sm); }
  .note, .status { font-size: var(--text-sm); color: var(--muted); }
  .status { min-height: 1.4em; margin: var(--space-3) 0 0; }
  .advanced { margin-top: var(--space-2); }
  .slot { padding: var(--space-3) 0; }
  .slot p { margin: 0 0 var(--space-1); }
  .none { color: var(--muted); }
  ul { margin: 0 0 var(--space-2); padding: 0; list-style: none; font-size: var(--text-sm); }
  li { display: flex; justify-content: space-between; gap: var(--space-3); align-items: center; padding: var(--space-3) 0; font-variant-numeric: tabular-nums; border-top: 1px solid var(--line); }
  small { color: var(--muted); }
</style>
