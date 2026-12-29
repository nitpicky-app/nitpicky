<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { tick } from "svelte";
  import VoiceIcon from "../../../extension/lib/ui/VoiceIcon.svelte";
  import { rowButtons } from "./selbarView";
  import { buttonText } from "./voiceView";

  // The selection row beside a selection (the extension's Rewrite button and the extras after it). Rust decides when it shows
  // (selwatch.rs, cards.rs): `selbar-open` brings the extras that are on, the page reports its size (`selbar_layout`) and Rust
  // places and shows the window by the selection. The window never takes focus, so the writer's selection stays. A click opens
  // the panel in selection mode with that action started (`selbar_action`).
  let rewrite = $state(true);
  let extras = $state<string[]>([]);
  // Keyed per opening, so each one pops in again (the extension's pop-in).
  let shown = $state(0);
  // The button just clicked answers in that click (the panel takes a moment to open): Read aloud shows its loading icon, the others press in.
  let pending = $state("");
  function choose(action: string) {
    pending = action;
    invoke("selbar_action", { action }).catch(() => (pending = ""));
  }
  let frame: HTMLElement;

  listen<{ extras: string[]; rewrite_enabled?: boolean }>("selbar-open", async ({ payload }) => {
    extras = payload.extras;
    rewrite = payload.rewrite_enabled !== false;
    pending = "";
    shown++;
    await tick();
    report();
  });

  function report() {
    invoke("selbar_layout", { width: frame.offsetWidth, height: frame.offsetHeight });
  }

  const buttons = $derived(rowButtons(extras).filter(b => rewrite || b.action !== "rewrite"));
</script>

<div class="frame" bind:this={frame}>
  {#key shown}
    <div class="row">
      {#each buttons as b, i (b.action)}
        <button type="button" data-button={b.action} style="animation-delay: {i * 40}ms" class:pending={pending === b.action} aria-busy={pending === b.action} onclick={() => choose(b.action)}>{#if b.action === "read" && pending === "read"}<VoiceIcon state="loading" />{buttonText("loading")}{:else}{b.label}{/if}</button>
      {/each}
    </div>
  {/key}
</div>

<style>
  :global(html, body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
  }
  /* Room for the buttons' shadow inside the window (place.rs BAR_FRAME), and a width that fits the row: it reports its size. */
  .frame {
    display: inline-block;
    padding: 4px;
  }
  .row {
    display: flex;
    gap: 6px;
  }
  /* The extension's .rewrite-button. */
  button {
    display: flex;
    align-items: center;
    min-height: 30px;
    box-sizing: border-box;
    padding: 3px 12px;
    border: 1px solid var(--line);
    border-radius: var(--radius-pill);
    background: var(--surface);
    color: var(--ink);
    font: 600 13px var(--font);
    white-space: nowrap;
    cursor: pointer;
    box-shadow: var(--shadow-card);
    animation: pop-in 0.22s cubic-bezier(0.2, 0.9, 0.3, 1) backwards;
  }
  button:hover {
    background: var(--surface-sunk);
  }
  button:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  button.pending {
    background: var(--surface-sunk);
  }
  button :global(.voice-mark) {
    margin-right: 6px;
  }
  button:active {
    transform: scale(0.97);
  }
  @keyframes pop-in {
    from {
      opacity: 0;
      transform: scale(0.85);
    }
  }
</style>
