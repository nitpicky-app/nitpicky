<script lang="ts">
  import Button from "../../../extension/lib/ui/Button.svelte";
  import { folderNote } from "../../../extension/lib/release";
  import type { Card } from "./models";
  import type { Snippet } from "svelte";

  // Step 2: where the chosen model's files are. The folder picker itself is the footer's button (Welcome.svelte, pick_folder); this
  // shows whether the files are there (`children`: the Download button, while they aren't), what a wrong folder lacked, and, for the 12B (its own file that checks after Standard), Standard's
  // folder too, and a way to choose another folder once the files are there. `reason`: models::missing's why for the chosen model, if its files can't be used.
  let { model, ready, reason, needsStandardToo, status, disabled, pick, pickStandard, children }: {
    model: Card; ready: boolean; reason: string | undefined; needsStandardToo: boolean; status: string; disabled: boolean; pick: () => void; pickStandard: () => void; children?: Snippet;
  } = $props();
</script>

<section class="panel" aria-label="{model.name} files">
  <div class="state" class:ready data-state={ready ? "ready" : "missing"}>
    <span class="label">{model.name}</span>
    <span class="what">{ready ? "Its files are in place. Nitpicky can use it." : reason ? `Not set up: ${reason}.` : "Its files aren't set up yet."}</span>
  </div>
  {#if ready || needsStandardToo}
    <div class="more">
      <!-- Not set up: the page's own button chooses the folder. Set up: Settings' Change model folder comes here to choose another. -->
      {#if ready}<Button kind="quiet" {disabled} onclick={pick}>Choose a different folder</Button>{/if}
      {#if needsStandardToo}<Button kind="quiet" {disabled} onclick={pickStandard}>Choose the Standard model folder too</Button>{/if}
    </div>
  {/if}
</section>
{#if !ready && children}<div class="get">{@render children()}</div>{/if}
<p class="status" role="status">{status}</p>
<p class="note">{folderNote()}{#if model.id === "12b"}{" "}The 12B also needs Standard's files.{/if}</p>

<style>
  .panel {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 18px;
    padding: var(--space-1-5) var(--space-4-5);
  }
  .state {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-3) 0;
  }
  .label {
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .what {
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .more {
    display: flex;
    flex-wrap: wrap;
    padding: var(--space-2) 0;
    border-top: 1px solid var(--line);
  }
  /* The quiet buttons' own padding sits inside the card's edge. */
  .more > :global(button:first-child) {
    margin-left: calc(-1 * var(--space-4));
  }
  .get {
    margin-top: var(--space-4);
  }
  .get:not(:has(*)) {
    display: none;
  }
  .status,
  .note {
    margin: var(--space-2) 0 0;
    font-size: var(--text-sm);
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .status {
    min-height: 1.4em;
  }
</style>
