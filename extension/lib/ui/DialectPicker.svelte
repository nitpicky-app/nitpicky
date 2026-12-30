<script lang="ts">
  import Toggle from "./Toggle.svelte";
  // The writer's spelling dialect (one of US, UK, Canada, Australia; never "any", never read from the text), as both apps show it: four
  // buttons (one click changes it), a note saying where the first pick came from, and the toggle for the rule "Spelling of your dialect" (on as shipped:
  // it stays on). `comma`: also the comma before the last "and" of a list, which is the two rules "oxford-comma" and "no-oxford-comma" (both off as shipped).
  // Plain: the extension's DialectSetting.svelte and the desktop's settings pass in what they store (`rules`: the overrides, only those that differ from the default).
  let { dialect, note = false, rules = {}, comma = false, onpick, onrules }: { dialect: string; note?: boolean; rules?: Record<string, boolean>; comma?: boolean; onpick: (dialect: string) => void; onrules: (rules: Record<string, boolean>) => void } = $props();
  const COMMAS: [string, string, string][] = [["", "As I write it", "comma-as"], ["oxford-comma", "Always", "comma-always"], ["no-oxford-comma", "Never", "comma-never"]];
  const picked = $derived(COMMAS.find(([rule]) => rule && rules?.[rule])?.[0] ?? "");
  const without = (...ids: string[]) => Object.fromEntries(Object.entries(rules ?? {}).filter(([id]) => !ids.includes(id)));
  const suggest = (on: boolean) => onrules({ ...without("spelling-dialect"), ...(on ? {} : { "spelling-dialect": false }) });
  const pickComma = (rule: string) => onrules({ ...without("oxford-comma", "no-oxford-comma"), ...(rule ? { [rule]: true } : {}) });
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
  <Toggle id="dialect-rule" label="Suggest this spelling" checked={rules?.["spelling-dialect"] !== false} onchange={suggest}>Suggests {NAMES[dialect] ?? NAMES.us} spellings in place of the others ({dialect === "us" ? "colour to color" : "color to colour"}).</Toggle>
  {#if comma}
    <div class="row">
      <span>Comma before the last “and”<small>{picked === "oxford-comma" ? "Lists are written eggs, milk, and bread." : picked ? "Lists are written eggs, milk and bread." : "Lists stay the way you write them."}</small></span>
      <div class="seg" role="group" aria-label="Comma before the last and in a list">
        {#each COMMAS as [rule, label, id] (id)}
          <button type="button" {id} aria-pressed={picked === rule} class:on={picked === rule} onclick={() => pickComma(rule)}>{label}</button>
        {/each}
      </div>
    </div>
  {/if}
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
