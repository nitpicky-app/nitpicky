<script lang="ts">
  import Button from "../../../extension/lib/ui/Button.svelte";
  import VoiceIcon from "../../../extension/lib/ui/VoiceIcon.svelte";
  import { gradeNote, tiles, type Stats } from "./panelView";
  import { buttonLabel, buttonText, SAID } from "./voiceView";

  // The Stats tab (the extension's): the whole text's tiles, the selection's above them while text is selected, the reading level, and Read aloud
  // when that extra is on. The text is what Nitpicky last read from the box (Rust's field_text_now); it never leaves the app.
  // `voice` is the voice's state as the panel knows it (the click's own, then the engine's reports); `voiceNote` is why a reading didn't start.
  let { stats, selection, readAloud, voice, voiceNote, onread }: { stats: Stats | null; selection: Stats | null; readAloud: boolean; voice: string; voiceNote: string; onread: () => void } = $props();
  // Read out by screen readers once per change of state (empty between, so the same words come again for the next reading).
  let said = $state("");
  let heard = "idle";
  $effect(() => {
    if (voice === heard) return;
    heard = voice;
    said = SAID[voice] ?? "";
  });
</script>

{#snippet grid(s: Stats)}
  <div class="tiles">
    {#each tiles(s) as [value, label] (label)}<div class="tile"><b>{value}</b>{label}</div>{/each}
  </div>
{/snippet}

<div class="stats" data-stats>
  {#if !stats}
    <p class="empty">No text yet.</p>
  {:else}
    {#if selection}<p class="title">Your selection</p>{@render grid(selection)}<p class="title">Whole text</p>{/if}
    {@render grid(stats)}
    <p class="note">{gradeNote(stats)}</p>
    {#if readAloud}
      <span class="read" data-button="read-text"><Button kind="quiet" label={buttonLabel(voice)} onclick={onread}><VoiceIcon state={voice === "loading" || voice === "speaking" ? voice : "idle"} />{buttonText(voice)}</Button></span>
      {#if voiceNote}<p class="note error" data-voice role="alert">{voiceNote}</p>{/if}
      <p class="said" data-voice-said aria-live="polite">{said}</p>
    {/if}
  {/if}
</div>

<style>
  .title {
    margin: 0 0 var(--space-2);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 700;
  }
  .tiles + .title {
    margin-top: var(--space-4);
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--space-2);
  }
  .tile {
    padding: var(--space-2) var(--space-3);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .tile b {
    display: block;
    color: var(--ink);
    font-size: var(--text-lg);
    line-height: 1.2;
    font-weight: 800;
    letter-spacing: -0.01em;
  }
  .note {
    margin: var(--space-3) 0 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .empty {
    margin: var(--space-5) 0;
    color: var(--muted);
    text-align: center;
  }
  .error {
    color: var(--error);
    font-weight: 600;
  }
  .said {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    margin: 0;
  }
  .read {
    display: inline-block;
    margin: var(--space-3) 0 0 -12px;
  }
</style>
