<script lang="ts">
  const FIREFOX = import.meta.env.FIREFOX;
</script>

<section class="pin-it">
  <h2 tabindex="-1">Pin Nitpicky</h2>
  {#if FIREFOX}
    <p>Click the puzzle piece at the top right of Firefox, then the gear next to Nitpicky, then Pin to Toolbar.</p>
  {:else}
    <p>Click the puzzle piece at the top right of Chrome, then the pin next to Nitpicky.</p>
  {/if}
</section>

<style>
  h2 { margin: 0 0 var(--space-2); font-size: 19px; }
  p { color: var(--muted); max-width: 64ch; }
</style>
