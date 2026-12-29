<script module lang="ts">
  export type { Entry } from "./panelView";
  // Other pages still take the glide from here; it is the shared one (extension/lib/ui/motion.ts).
  export { glide } from "../../../extension/lib/ui/motion";
</script>

<script lang="ts">
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { fold } from "../../../extension/lib/ui/motion";
  import { amber, canAddWord, cardTipFor, tipLabel, typeLabel } from "./cardView";
  import strings from "../../../extension/public/ui-strings.json";
  import type { Entry } from "./panelView";

  let {
    item,
    disabled,
    dimmed = false,
    onaccept,
    ondismiss,
    onword,
  }: { item: Entry; disabled: boolean; dimmed?: boolean; onaccept: () => void; ondismiss: () => void; onword: () => void } = $props();
</script>

<!-- A row of the list: collapses away (height, margin and fade together) once accepted or dismissed. Dimmed, with its buttons off, once the
     writer has changed its words, until the recheck replaces it. -->
<li class="item" class:dimmed out:fold>
  {#if typeLabel(item.kind ?? null)}<p class="type" class:clarity={amber(item.kind)}>{typeLabel(item.kind ?? null)}</p>{/if}
  <p class="change">
    {#if item.original}<del>{item.original}</del> <Icon name="arrow-right" size={14} /><span class="sr">change to</span>{/if}
    <ins>{item.replacement || strings.card.remove}</ins>
  </p>
  {#if item.reason}<p class="reason">{item.reason}</p>{/if}
  {#if cardTipFor(item.rule)}<p class="reason tip"><strong>{tipLabel}:</strong> {cardTipFor(item.rule)}</p>{/if}
  <div class="actions">
    <span data-button="accept" data-id={item.id}><Button {disabled} onclick={onaccept}>{strings.card.accept}</Button></span>
    <span data-button="dismiss" data-id={item.id}><Button kind="quiet" {disabled} onclick={ondismiss}>{strings.card.dismiss}</Button></span>
    {#if canAddWord(item.kind, item.original)}<span data-button="word" data-id={item.id}><Button kind="quiet" {disabled} onclick={onword}>{strings.card.addWord}</Button></span>{/if}
  </div>
</li>

<style>
  .item {
    margin-bottom: var(--space-2);
    padding: var(--space-3) 14px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    transition: opacity var(--t-close) var(--ease-out);
  }
  .item.dimmed {
    opacity: 0.45;
  }
  p {
    margin: 0;
  }
  .type {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: var(--space-1);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 700;
  }
  .type::before {
    content: "";
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--error);
  }
  .type.clarity::before {
    background: var(--suggestion);
  }
  .change {
    margin-bottom: var(--space-1);
    font-size: var(--text-md);
    line-height: 1.35;
    overflow-wrap: anywhere;
  }
  del {
    color: var(--muted);
  }
  ins {
    text-decoration: none;
    font-weight: 700;
  }
  .sr {
    position: absolute;
    left: -9999px;
  }
  .reason {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.4;
  }
  .tip {
    margin-top: var(--space-1);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    margin-top: var(--space-3);
  }
  /* Smaller buttons than a page's, so Accept, Dismiss and Add to dictionary sit on one line; none of them breaks its own words. */
  .actions :global(button) {
    padding: 7px 12px;
    font-size: var(--text-sm);
    white-space: nowrap;
  }
</style>
