<script lang="ts">
  import Slider from "./Slider.svelte";
  import { fold } from "./motion";
  import { speedSlider, speedText, toggles, voiceGroups, voiceLabel } from "./extrasView";

  // The extension's optional extras (its Tools tab and setup's "Choose your extras"), all off until turned on: the toggles, labelled and
  // explained in the extension's own words (extrasView.ts), and the Read aloud voice. `save` is the page's (only the field changed).
  let { s, save }: {
    s: { citations: boolean; readAloud: boolean; wordLookup: boolean; voice: string; voiceSpeed: number };
    save: (change: Record<string, unknown>) => void;
  } = $props();
  const groups = voiceGroups();
  // The slider follows the thumb while it moves; the saved value is what it lands on.
  let speed = $derived(s.voiceSpeed);
</script>

<div class="group">
  {#each toggles() as t (t.key)}
    <div class="row">
      <label class="toggle">
        <span class="text"><span class="label">{t.label}</span><small>{t.help}</small></span>
        <input class="switch" type="checkbox" id={t.key} name={t.key} checked={s[t.key]} onchange={(e) => save({ [t.key]: e.currentTarget.checked })} />
      </label>
      {#if t.key === "readAloud" && s.readAloud}
        <label class="voice" transition:fold><span>{voiceLabel}</span>
          <select id="voice" value={s.voice} onchange={(e) => save({ voice: e.currentTarget.value })}>
            {#each groups as g (g.label)}<optgroup label={g.label}>{#each g.voices as v (v.id)}<option value={v.id}>{v.name}</option>{/each}</optgroup>{/each}
          </select>
        </label>
        <label class="voice" transition:fold><span>{speedSlider.label}</span>
          <Slider id={speedSlider.key} label={speedSlider.label} min={speedSlider.min} max={speedSlider.max} step={speedSlider.step} bind:value={speed} valuetext={speedText(speed)} onchange={(v) => save({ [speedSlider.key]: v })} />
          <output>{speedText(speed)}</output>
        </label>
      {/if}
    </div>
  {/each}
</div>

<style>
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  /* The shared Toggle's look (extension/lib/ui/Toggle.svelte), with room under it for what belongs to the toggle. */
  .toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 44px;
    padding-block: var(--space-3);
    cursor: pointer;
  }
  .text {
    display: flex;
    flex-direction: column;
  }
  .label {
    font-size: var(--text-base);
  }
  small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .voice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding-bottom: var(--space-3);
    font-size: var(--text-sm);
  }
  output {
    min-width: 2.6em;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  select {
    font: inherit;
    padding: var(--space-1-5) var(--space-2);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
  }
</style>
