<script lang="ts">
  import Toggle from "../../lib/ui/Toggle.svelte";
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
</script>

<div class="group">
  <label class="row"><span>Theme<small>For the pill, cards and these pages. Match the site takes the light or dark of the site you write in.</small></span>
    <select id="theme" value={stored.theme} onchange={(e) => save({ theme: e.currentTarget.value })}>
      <option value="site">Match the site</option><option value="light">Light</option><option value="dark">Dark</option>
    </select></label>
  <Toggle id="alwaysWordCount" label="Always show word and character count" checked={stored.alwaysWordCount} onchange={(v) => save({ alwaysWordCount: v })} />
</div>

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .group > :global(* + *) { border-top: 1px solid var(--line); }
  .row { padding-block: var(--space-3); display: flex; justify-content: space-between; align-items: center; gap: var(--space-3); min-height: 48px; }
  .row span { display: flex; flex-direction: column; } .row small { color: var(--muted); font-size: var(--text-sm); }
  select { font: inherit; padding: var(--space-1-5); border-radius: 8px; border: 1px solid var(--line); background: var(--page); color: var(--ink); }
</style>
