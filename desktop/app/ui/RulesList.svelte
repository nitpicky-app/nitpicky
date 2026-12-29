<script lang="ts">
  // Customize rules: every rule and check, in groups, each with a switch, a plain description and an example. rules.json is the list
  // the browser extension and the Python reference use too (extension/public); `rules` is the writer's overrides ({id: on}, only the
  // ones that differ from the default) and `onchange` gets the new set (Settings saves it, and the next check uses it).
  import { untrack } from "svelte";
  import { fade } from "svelte/transition";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import list from "../../../extension/public/rules.json";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import { GROUPS, changed, effective, grouped, inView, offNote, reset, setRule, shown, type Overrides, type Rule } from "./rules";

  let { rules, disabled = false, onchange, onback }: { rules: Overrides; disabled?: boolean; onchange: (rules: Overrides) => void; onback: () => void } = $props();

  const all = list as Rule[];
  let query = $state(""), every = $state(false);
  let kept = $state<string[]>(untrack(() => Object.keys(rules)));
  const groups = $derived(grouped(every || query.trim() ? all : inView(all, kept), query));
  const change = (id: string, on: boolean) => {
    if (!kept.includes(id)) kept = [...kept, id];
    onchange(setRule(all, rules, id, on));
  };
  const count = $derived(shown(all, rules));
  const fadeMs = $derived(ms(150));
  const title = (id: string) => GROUPS.find(([g]) => g === id)![1];
  const q = (s: string) => `\u201c${s}\u201d`;
</script>

<div class="top">
  <Button kind="quiet" onclick={onback}><Icon name="arrow-left" size={16} />Back</Button>
  <Button kind="quiet" disabled={disabled || count === 0} onclick={() => onchange(reset())}>Reset to defaults</Button>
</div>
<h1>Customize rules</h1>
<p class="intro">Switch off a check you don't want, or switch on one that is off by default. A dot marks a rule you changed. It applies from the next check.</p>
<input class="search" type="search" placeholder="Search rules" aria-label="Search rules" bind:value={query} spellcheck="false" />

<fieldset {disabled}>
  {#each groups as [group, rows] (group)}
    <h2>{title(group)}</h2>
    <div class="group">
      {#each rows as r (r.id)}
        {@const on = effective(r, rules)}
        {@const note = offNote(r, rules)}
        <div class="rule" class:muted={!r.desktop}>
          <label>
            <span class="text">
              <span class="name">{r.name}{#if changed(r, rules)}<i class="dot" title="Changed from the default"></i><span class="sr">Changed from the default.</span>{/if}</span>
              <small>{r.description}</small>
              <small class="example">{#if r.example.on === r.example.text}Leaves alone: {q(r.example.text)}{:else}{q(r.example.text)} <Icon name="arrow-right" size={12} label="change to" /> {q(r.example.on)}{/if}</small>
              {#if !r.desktop}<small class="only">Browser extension only.</small>{/if}
            </span>
            <input class="switch" type="checkbox" checked={on} disabled={!r.desktop} onchange={(e) => change(r.id, e.currentTarget.checked)} />
          </label>
          {#if note}<p class="off" transition:fold>{note}</p>{/if}
        </div>
      {/each}
    </div>
  {/each}
  {#if !groups.length}<p class="empty" in:fade={{ duration: fadeMs }}>No rule matches {q(query.trim())}.</p>{/if}
</fieldset>
{#if !query.trim()}
  <div class="more"><Button kind="quiet" onclick={() => (every = !every)}>{every ? "Show fewer" : `Show all ${all.length} rules`}</Button></div>
{/if}

<style>
  .top {
    display: flex;
    justify-content: space-between;
    margin-inline: calc(-1 * var(--space-4));
  }
  h1 {
    margin: var(--space-2) 0 var(--space-2);
    font-size: var(--text-lg);
  }
  .intro {
    margin: 0 0 var(--space-4);
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .search {
    width: 100%;
    box-sizing: border-box;
    font: inherit;
    padding: var(--space-1-5) var(--space-3);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
  }
  .more {
    margin-top: var(--space-4);
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  h2 {
    margin: var(--space-6) 0 var(--space-3);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  .rule + .rule {
    border-top: 1px solid var(--line);
  }
  .rule.muted {
    opacity: 0.6;
  }
  label {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-3) 0;
    cursor: pointer;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .name {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    font-size: var(--text-base);
  }
  small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .example {
    font-style: italic;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--suggestion);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .switch {
    flex: none;
    margin-top: 0;
  }
  .off {
    margin: 0 0 10px;
    padding: var(--space-1-5) var(--space-3);
    border-left: 3px solid var(--suggestion);
    background: var(--surface-sunk);
    border-radius: 0 8px 8px 0;
    font-size: var(--text-sm);
  }
  .empty {
    margin: var(--space-4) 2px;
    color: var(--muted);
  }
</style>
