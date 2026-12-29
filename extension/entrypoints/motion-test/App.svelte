<script lang="ts">
  import Button from "../../lib/ui/Button.svelte";
  import Count from "../../lib/ui/Count.svelte";
  import Disclosure from "../../lib/ui/Disclosure.svelte";
  import Meter from "../../lib/ui/Meter.svelte";
  import Toggle from "../../lib/ui/Toggle.svelte";
  let on = $state(true);
</script>

<main>
  <h1>Design system</h1>
  <p>Each shared component and each motion, for checking by eye and by <code>?test</code>.</p>
  <section>
    <h2>Components</h2>
    <div class="row"><Button>Accept</Button><Button kind="quiet">Keep mine</Button></div>
    <Toggle label="Check my writing" bind:checked={on}>Underlines appear after a short pause.</Toggle>
    <p>Finds mistakes</p><Meter value={36.3} tone="find" label="Finds mistakes" />
    <p>Not tested</p><Meter value={null} tone="right" label="Its fixes are right" />
    <p>Fixes: <Count value={7} /></p>
    <Disclosure label="More performance"><p>GMEG and BEA-2019 rows go here.</p></Disclosure>
  </section>
  <section>
    <h2>Motion</h2>
    <p class="sample"><span class="mark"><i class="m-draw"></i>its</span> underline drawing in</p>
    <div class="card m-grow">A card growing out of its underline</div>
    <div class="card m-shrink">A card shrinking back</div>
    <p class="sample"><span class="m-settle">it's</span> the green settle after accepting</p>
    <p class="sample"><span class="swash"><i class="m-sweep"></i>72.3</span> the butter swash sweeping in</p>
  </section>
</main>

<style>
  main { max-width: 640px; margin: 40px auto; padding: 0 20px; display: grid; gap: var(--space-5); }
  section { display: grid; gap: var(--space-3); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-4); }
  h1 { margin: 0; font-size: var(--text-xl); } h2 { margin: 0; font-size: var(--text-md); } p { margin: 0; }
  .row { display: flex; gap: var(--space-2); }
  .mark, .swash { position: relative; isolation: isolate; font-weight: 700; }
  .mark i, .swash i { position: absolute; left: -2px; right: -2px; bottom: 1px; height: 9px; z-index: -1; border-radius: 3px; }
  .mark i { background: var(--error); height: 2px; bottom: -2px; }
  .swash i { background: var(--teal); height: 11px; }
  .card { width: 260px; padding: var(--space-3); border-radius: var(--radius-card); background: var(--card); color: var(--card-ink); box-shadow: var(--shadow-card); transform-origin: top left; }
</style>
