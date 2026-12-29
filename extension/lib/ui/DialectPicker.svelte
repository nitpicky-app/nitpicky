<script lang="ts">
  import Toggle from "./Toggle.svelte";
  // The writer's spelling dialect (one of US, UK, Canada, Australia; never "any", never read from the text), as both apps show it: four
  // buttons (one click changes it), a note saying where the first pick came from, and the toggle for the rule "Spelling of your dialect" (on as shipped:
  // it stays on). Plain: the extension's DialectSetting.svelte and the desktop's settings pass in what they store.
  let { dialect, note = false, suggesting = false, onpick, onsuggest }: { dialect: string; note?: boolean; suggesting?: boolean; onpick: (dialect: string) => void; onsuggest: (on: boolean) => void } = $props();
  const SHORT: Record<string, string> = { us: "US", uk: "UK", ca: "Canada", au: "Australia" };
  const NAMES: Record<string, string> = { us: "US English", uk: "UK English", ca: "Canadian English", au: "Australian English" };
</script>

<div class="group" id="dialect-group">
  <div class="row">
    <span>Spelling<small id="dialect-note">{note ? "Picked from your language settings. Change it here if that is not your spelling." : "The English you write: its spelling is never flagged."}</small></span>
    <div class="seg" role="group" aria-label="Spelling dialect">
      {#each Object.keys(SHORT) as d (d)}
        <button type="button" id={`dialect-${d}`} aria-pressed={dialect === d} class:on={dialect === d} onclick={() => onpick(d)}>{SHORT[d]}</button>
      {/each}
    </div>
  </div>
  <Toggle id="dialect-rule" label="Suggest this spelling" checked={suggesting} onchange={onsuggest}>Suggests {NAMES[dialect] ?? NAMES.us} spellings in place of the others ({dialect === "us" ? "colour to color" : "color to colour"}).</Toggle>
</div>

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .group > :global(* + *) { border-top: 1px solid var(--line); }
  .row { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: var(--space-2); min-height: 48px; padding: var(--space-3) 0; }
  .row > span { flex: 1 1 16ch; display: flex; flex-direction: column; gap: var(--space-1); } .row small { color: var(--muted); font-size: var(--text-sm); }
  .seg { display: inline-flex; border: 1px solid var(--line); border-radius: 8px; overflow: hidden; flex: none; }
  .seg button { font: inherit; font-size: var(--text-sm); font-weight: 600; padding: var(--space-1-5) var(--space-2); border: 0; background: var(--page); color: var(--ink); cursor: pointer; }
  .seg button + button { border-left: 1px solid var(--line); }
  .seg button.on { background: var(--teal); color: var(--on-accent); }
</style>
