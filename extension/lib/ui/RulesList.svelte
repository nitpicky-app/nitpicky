<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import Toggle from "./Toggle.svelte";
  // Customize rules: every rule of public/rules.json, grouped, each with its toggle, description and example. Only the overrides (a value
  // that differs from the rule's default) are stored, in chrome.storage under `rules`; an id the file no longer has is ignored and dropped
  // at the next save. A rule only the desktop app has is shown, and can only be changed there. The list opens with the rules about how someone writes
  // (`main` in the file) and any the writer has changed; the rest, how the checking works inside, are behind "Show all" and the search.
  type Rule = { id: string; main?: boolean; group: "checks" | "adds" | "voice"; name: string; description: string; default: boolean; apps: string[]; off_note?: string; tip?: string;
    example: { text: string; on: string; off: string } };
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  const GROUPS = [["checks", "Checks"], ["adds", "Extra fixes"], ["voice", "Keeps your voice"]] as const;
  let catalog = $state<Rule[]>([]), overrides = $state<Record<string, boolean>>({}), query = $state(""), all = $state(false), kept = $state<string[]>([]);

  const here = (r: Rule) => r.apps.includes("browser");
  const value = (r: Rule) => (here(r) ? overrides[r.id] ?? r.default : r.default);
  const changed = (r: Rule) => value(r) !== r.default;
  const words = $derived(query.toLowerCase().split(/\s+/).filter(Boolean));
  const matches = (r: Rule) => words.every((w) => `${r.name} ${r.description}`.toLowerCase().includes(w));
  const groups = $derived(GROUPS.map(([id, title]) => ({ id, title, rules: catalog.filter((r) => r.group === id && matches(r) && (all || words.length || r.main || kept.includes(r.id))) })).filter((g) => g.rules.length));
  const count = $derived(Object.keys(overrides).length);

  function set(r: Rule, on: boolean) {
    const { [r.id]: _, ...rest } = overrides;
    overrides = on === r.default ? rest : { ...rest, [r.id]: on };
    if (!kept.includes(r.id)) kept = [...kept, r.id];  // a changed rule stays in view, also once it is changed back
    save({ rules: overrides });
  }
  function reset() { overrides = {}; save({ rules: {} }); }

  onMount(async () => {
    catalog = await (await fetch("rules.json")).json();
    const saved = stored.rules && typeof stored.rules === "object" ? stored.rules : {};
    overrides = Object.fromEntries(catalog.filter((r) => here(r) && typeof saved[r.id] === "boolean" && saved[r.id] !== r.default).map((r) => [r.id, saved[r.id]]));
    kept = Object.keys(overrides);
  });
</script>

<p class="intro">Switch any check on or off. A change applies to your next check.</p>
<div class="tools">
  <input id="rules-search" type="search" placeholder="Search rules" aria-label="Search rules" bind:value={query} />
  <button id="rules-reset" type="button" disabled={!count} onclick={reset}>Reset to defaults</button>
</div>

{#each groups as g (g.id)}
  <section class="rule-group" data-group={g.id}>
    <h3>{g.title}</h3>
    <div class="group">
      {#each g.rules as r (r.id)}
        <div class="rule" data-id={r.id}>
          {#if changed(r)}<span class="dot" role="img" aria-label="Changed from its default" title="Changed from its default"></span>{/if}
          <Toggle id="rule-{r.id}" label={r.name} checked={value(r)} disabled={!here(r)} onchange={(on) => set(r, on)}>
            <span class="desc">{r.description}</span>
            <span class="example">{#if r.example.on === r.example.text}Leaves alone: {r.example.text}{:else}{r.example.text} <Icon name="arrow-right" size={12} label="change to" /> {r.example.on}{/if}</span>
            {#if r.tip}<span class="tip">{r.tip}</span>{/if}
            {#if r.group === "voice" && !value(r) && r.off_note}<span class="off-note">{r.off_note}</span>{/if}
            {#if !here(r)}<span class="desk-only">Desktop app only</span>{/if}
          </Toggle>
        </div>
      {/each}
    </div>
  </section>
{:else}
  {#if catalog.length}<p id="rules-empty" class="empty" role="status">No rules match.</p>{/if}
{/each}
{#if catalog.length && !words.length}<button id="rules-all" type="button" aria-expanded={all} onclick={() => (all = !all)}>{all ? "Show fewer" : `Show all ${catalog.length} rules`}</button>{/if}

<style>
  .intro { margin: var(--space-2) 0 var(--space-3); font-size: var(--text-sm); color: var(--muted); }
  .tools { display: flex; gap: var(--space-2); margin-bottom: var(--space-2); }
  #rules-search { flex: 1; min-width: 0; font: inherit; padding: var(--space-1-5) var(--space-2); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  #rules-reset, #rules-all { font: inherit; font-weight: 700; padding: var(--space-1-5) var(--space-3); border: 0; border-radius: 8px; background: var(--surface-sunk); color: var(--ink); cursor: pointer; }
  #rules-reset:disabled { opacity: .5; cursor: default; }
  #rules-all { margin-top: var(--space-4); }
  h3 { margin: var(--space-6) 0 var(--space-3); font-size: 11px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: var(--muted); }
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .rule { position: relative; }
  .rule + .rule { border-top: 1px solid var(--line); }
  .rule :global(.toggle) { min-height: 0; align-items: center; }
  .rule :global(.label) { font-weight: 600; }
  .rule :global(.text) { flex: 1; min-width: 0; }
  .rule :global(.switch) { flex: none; }
  .desc, .example, .tip, .off-note, .desk-only { display: block; }
  .example { margin-top: var(--space-1); font-style: italic; white-space: pre-line; overflow-wrap: anywhere; }
  .tip, .desk-only { margin-top: var(--space-1); }
  .off-note { margin-top: var(--space-1); color: var(--ink); font-weight: 600; }
  .dot { position: absolute; left: -9px; top: 17px; width: 6px; height: 6px; border-radius: 50%; background: var(--teal); }
  .empty { margin: var(--space-3) 2px; font-size: var(--text-sm); color: var(--muted); }
</style>
