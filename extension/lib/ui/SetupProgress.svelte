<script lang="ts">
  let { step }: { step: number } = $props();
</script>

<div class="step">
  <span class="eyebrow">Step {step} of 5</span>
  <ol class="dots" aria-label="Step {step} of 5">
    {#each [1, 2, 3, 4, 5] as n}
      <li class:on={step === n} class:done={step > n} aria-current={step === n ? "step" : undefined}></li>
    {/each}
  </ol>
</div>

<style>
  .step, .dots { display: flex; align-items: center; }
  .step { margin-left: auto; color: var(--muted); gap: var(--space-3); font-weight: 550; pointer-events: none; }
  .dots { gap: var(--space-1-5); list-style: none; margin: 0; padding: 0; }
  li { width: 7px; height: 7px; background: color-mix(in srgb, var(--muted) 26%, var(--page)); border-radius: var(--radius-pill); transition: width .25s var(--ease-out); }
  .done { background: var(--muted); }
  .on { width: 21px; background: var(--ink); }
</style>
