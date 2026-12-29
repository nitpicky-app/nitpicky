<script lang="ts">
  import { HERO } from "../../lib/models";
</script>

<header class="hero">
  <h2>Grammar test results</h2>
  <p class="lead">It fixes real mistakes and leaves your style alone. Everything runs in this browser, so your writing stays on your computer unless you turn on sharing suggestions.</p>
  <div class="scores">
    <div><span class="swash"><i style="animation-delay: 0ms"></i>{HERO.bea.toFixed(1)}</span>
      <p>Learner essays (BEA-2019 test), against {HERO.gectorBea.toFixed(1)} for GECToR-2024.</p></div>
    <div><span class="swash"><i style="animation-delay: 150ms"></i>{HERO.cweb.toFixed(1)}</span>
      <p>Everyday web writing (CWEB test), against {HERO.gectorCweb.toFixed(1)} for GECToR-2024.</p></div>
    <div><span class="swash"><i style="animation-delay: 300ms"></i>{HERO.styleChangedPer100} in 100</span>
      <p>Correct sentences from fiction that it changes, against {HERO.gectorStyleChangedPer100} in 100 for GECToR-2024.</p></div>
  </div>
  <p class="fine">Standard, as you install it, and GECToR-2024 on the same texts. The first two are F0.5 scores: higher is better. GECToR-2024's paper reports higher numbers with its own setup.</p>
</header>

<style>
  .hero { padding: var(--space-6) 0 var(--space-4); }
  h2 { font-size: var(--text-2xl); line-height: 1.15; letter-spacing: -.02em; margin: var(--space-6) 0 var(--space-2); max-width: 18ch; }
  .lead { font-size: 16px; line-height: 1.5; color: var(--muted); max-width: 52ch; margin: 0 0 var(--space-5); }
  .scores { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-4-5); padding: var(--space-4) 0 var(--space-3); border-top: 2px solid var(--ink); }
  .swash { display: inline-block; font-size: var(--text-2xl); font-weight: 800; line-height: 1; font-variant-numeric: tabular-nums; letter-spacing: -.02em; position: relative; isolation: isolate; }
  .swash i { position: absolute; left: -4px; right: -4px; bottom: 1px; height: 12px; z-index: -1; border-radius: 3px; background: var(--swash); transform-origin: left; animation: sweep var(--t-sweep) var(--ease-out) both; }
  .scores p { margin: var(--space-2) 0 0; font-size: var(--text-sm); line-height: 1.4; color: var(--muted); }
  .fine { margin: 0; font-size: var(--text-xs); color: var(--muted); }
  @media (max-width: 640px) { .scores { grid-template-columns: 1fr; } }
</style>
