<script lang="ts">
  import Toggle from "./Toggle.svelte";
  import { catalog, defaults, size, type Use } from "../uses";

  // One switch for each use in `enabled`: the desktop app has Dictation's on its own page, without the title.
  let { app, ram, enabled, change, title = "What you use" }: {
    app: "extension" | "desktop"; ram?: number | null; title?: string;
    enabled: Partial<Record<Use, boolean>>; change: (use: Use, on: boolean) => void;
  } = $props();
  const ids = $derived({ grammar: "checkWriting", rewrite: "rewriteEnabled", dictation: app === "desktop" ? "dictation-on" : "settings-dictation", read: "settings-read" });
</script>

{#if title}<h2>{title}</h2>{/if}
<div class="group">
  {#each defaults(app, ram).filter((c) => c.use in enabled) as card (card.use)}
    {#snippet about()}
      {#if card.use === "dictation"}Dictation runs on your computer, so your voice is never sent or saved. {/if}
      {#if !enabled[card.use] || card.use === "read"}
        {card.use === "read" ? card.name : "Default: " + card.name} · {size(card.mb)} · {card.ram} GB of memory when used{card.use === "read" ? ". " + catalog.READER.speedLabel + "." : ""}
      {/if}
    {/snippet}
    <Toggle id={ids[card.use]} label={card.title} checked={enabled[card.use]} onchange={on => change(card.use, on)}
      children={!enabled[card.use] || card.use === "read" || card.use === "dictation" ? about : undefined} />
  {/each}
</div>

<style>
  h2 { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: var(--space-6) 0 var(--space-3); font-size: 11px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: var(--muted); }
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .group > :global(* + *) { border-top: 1px solid var(--line); }
</style>
