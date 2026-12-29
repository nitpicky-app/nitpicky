<script lang="ts">
  // A range input drawn our way (styles/base.css input.slider): the native input underneath, so the arrow keys (one step), Home, End and Page Up and Down
  // work and a screen reader says its label and value. Little ticks under the track mark each step. `onchange` gets the number when a change ends
  // (a release, a key press); `value` follows the thumb while it moves, and the page shows it wherever it likes (a label next to the slider).
  let { value = $bindable(), min, max, step, label, id, disabled = false, valuetext, onchange }: {
    value: number; min: number; max: number; step: number; label: string; id?: string; disabled?: boolean; valuetext?: string; onchange?: (value: number) => void;
  } = $props();
  const steps = $derived(Math.round((max - min) / step));
  const p = $derived((value - min) / (max - min));
</script>

<span class="slider" style="--p: {p}">
  <input class="slider" type="range" {id} aria-label={label} aria-valuetext={valuetext} {min} {max} {step} {disabled} {value}
    oninput={(e) => (value = Number(e.currentTarget.value))} onchange={(e) => { value = Number(e.currentTarget.value); onchange?.(value); }} />
  <span class="ticks" aria-hidden="true">{#each { length: steps + 1 } as _, i}<i class:passed={i <= Math.round(p * steps)}></i>{/each}</span>
</span>

<style>
  span.slider { flex: 1 1 auto; min-width: 0; display: block; }
  .ticks { display: flex; justify-content: space-between; margin: 1px 8px 0; pointer-events: none; }
  i { width: 2px; height: 4px; border-radius: 1px; background: var(--line); transition: background-color var(--t-press) var(--ease-out); }
  i.passed { background: var(--muted); }
</style>
