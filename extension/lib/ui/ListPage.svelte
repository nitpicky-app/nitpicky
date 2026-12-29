<script lang="ts">
  import type { Snippet } from "svelte";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";

  // A page over Settings (both apps' popups): a back button, the title, a line about it (the same top as Customize rules and Added words).
  // backId: the Back button's id, for the extension popup's page tests.
  let { title, intro, backId, onback, children }: { title: string; intro?: string; backId?: string; onback: () => void; children: Snippet } = $props();
</script>

<div class="top"><Button id={backId} kind="quiet" onclick={onback}><Icon name="arrow-left" size={16} />Back</Button></div>
<h1>{title}</h1>
{#if intro}<p class="intro">{intro}</p>{/if}
{@render children()}

<style>
  .top {
    display: flex;
    justify-content: space-between;
    margin-inline: calc(-1 * var(--space-4));
  }
  h1 {
    margin: var(--space-2) 0 var(--space-2);
    font-size: var(--text-lg);
  }
  .intro {
    margin: 0 0 var(--space-4);
    color: var(--muted);
    font-size: var(--text-sm);
  }
</style>
