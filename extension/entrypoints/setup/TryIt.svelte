<script lang="ts">
  import UseHead from "../../lib/ui/UseHead.svelte";
  let { ready }: { ready: boolean } = $props();  // whether there is a grammar model, here or in the desktop app
  const SAMPLE = "I definately want to go, but their is a problem. I could of asked earlier. And honestly? Not my best idea. I dont know if they recieved the invite.";
</script>

<section class="try-it">
  <UseHead use="grammar" title="Fix my writing" />
  {#if ready}
  <p>Click into the box, wait a moment, then click an underline.</p>
  <textarea id="practice" aria-label="Practice text" rows="5" spellcheck="false">{SAMPLE}</textarea>
  {:else}<p class="note">Add a grammar model first. <a href="#step-3">Add a model</a></p>{/if}
</section>

<style>
  p { color: var(--muted); max-width: 64ch; }
  textarea { display: block; width: 100%; padding: var(--space-3); border: 1.5px solid var(--line); border-radius: var(--radius-card); background: var(--surface); color: var(--ink); font: 16px/1.6 var(--font); resize: vertical; }
  textarea:focus { outline: none; border-color: var(--ink); box-shadow: 0 0 0 3px var(--teal); }
  .note { font-size: var(--text-sm); }
  textarea { margin-top: var(--space-3); }
</style>
