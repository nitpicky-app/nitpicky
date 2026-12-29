<script lang="ts" generics="M extends ModelFacts | DeskModelFacts">
  import type { Bench, DeskModelFacts, ModelFacts } from "../models";
  import Disclosure from "./Disclosure.svelte";
  import Meter from "./Meter.svelte";
  // A model to choose, with what it suits, what it costs and how accurate it is (everyday web writing, CWEB, by default;
  // GMEG and BEA-2019 under "More performance"). Its main part is a radio in a radiogroup: click, Enter or Space selects it. More performance
  // is beside the radio, not in it: a screen reader can't reach a button inside a radio.
  // M: the extension's own models, or the desktop app's (the 12B among them).
  // speedHere: the speed line for this computer ("About 0.28 s a sentence (estimate for this computer)", lib/speed.ts label); without it the
  // card shows the time measured on our machine.
  let { model, selected = false, compact = false, unavailable, onselect, speedHere }: { model: M; selected?: boolean; compact?: boolean; unavailable?: string; onselect?: (id: M["id"]) => void; speedHere?: string | null } = $props();
  const here = $derived(speedHere?.match(/^About (\S+) s/)?.[1]);
  const pct = (v: number | null | undefined) => (v == null ? "not tested" : `${v.toFixed(1)}%`);
  const rows = (b: Bench): [number, number, number] | null => (b ? [b.recall, b.precision, b.f05] : null);
  const tests: [string, string, "gmeg" | "bea" | "cweb"][] = [["GMEG", "Wikipedia, error-dense", "gmeg"], ["BEA-2019", "learner essays, official", "bea"], ["CWEB", "everyday web writing", "cweb"]];
  const choose = () => { if (!unavailable) onselect?.(model.id); };
  const key = (event: KeyboardEvent) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); choose(); } };
</script>

<div class="model-card" class:selected class:compact data-model={model.id}>
<div class="pick" role="radio" aria-checked={selected} aria-disabled={unavailable ? true : undefined} aria-describedby={unavailable} tabindex="0" onclick={choose} onkeydown={key}>
  <p class="name"><b>{model.name}</b><span class="tag" class:cool={model.id === "light"}>{model.tag}</span></p>
  {#if !compact}<p class="suits">{model.suits}</p>{/if}
  <div class="cost">
    <div><b>{model.downloadMb >= 1000 ? `${(model.downloadMb / 1000).toFixed(1)} GB` : `${model.downloadMb} MB`}</b><small>download</small></div>
    <div><b class:na={!model.memory}>{model.memory ?? "not tested"}</b><small>memory when used</small></div>
    <div><b class:na={!model.speed && !here}>{here ? `${here} s` : (model.speed ?? "not tested")}</b><small>per sentence</small></div>
  </div>
  {#if speedHere}<p class="here">{speedHere}</p>{/if}
  <div class="acc">
    <p class="test">Everyday web writing (CWEB test)</p>
    {#each [["Finds mistakes", "recall", "find", model.cweb?.recall], ["Its fixes are right", "precision", "right", model.cweb?.precision], ["Overall", "F0.5", "overall", model.cweb?.f05], ["Style kept", "voice", "kept", model.kept]] as [label, term, tone, value]}
      {#if !compact || tone === "overall"}
        <div class="metric">
          <div class="lbl"><span>{label} <em>{term}</em></span><b class:na={value == null}>{tone === "overall" ? (value == null ? "not tested" : (value as number).toFixed(1)) : pct(value as number | null)}</b></div>
          <Meter value={(value as number | null) ?? null} tone={tone as "find" | "right" | "overall" | "kept"} label={label as string} />
        </div>
      {/if}
    {/each}
  </div>
</div>
  <div class="more">
    <Disclosure label="More performance">
      <div class="more-table">
        {#each tests as [name, about, field]}
          {@const r = rows(model[field] as Bench)}
          <div class="bench">
            <p class="bench-name"><b>{name}</b><small>{about}</small></p>
            {#if r}<dl class="bench-nums">
              <div><dt>recall</dt><dd>{r[0].toFixed(1)}%</dd></div>
              <div><dt>precision</dt><dd>{r[1].toFixed(1)}%</dd></div>
              <div class="overall"><dt>F0.5</dt><dd>{r[2].toFixed(1)}</dd></div>
            </dl>{:else}<p class="na">not tested</p>{/if}
          </div>
        {/each}
      </div>
    </Disclosure>
  </div>
</div>

<style>
  .model-card {
    background: var(--surface); border: 1.5px solid var(--line); border-radius: var(--radius-card);
    transition: transform .14s var(--ease-out), border-color .15s, box-shadow .2s;
  }
  .model-card:hover { transform: translateY(-2px); }
  .model-card:has(.pick:focus-visible) { outline: 2px solid var(--ink); outline-offset: 2px; }
  .pick { padding: var(--space-4-5) var(--space-4-5) 0; cursor: pointer; outline: none; }
  .more { padding: 0 var(--space-4-5) var(--space-4-5); }
  .model-card.selected { border-color: var(--ink); box-shadow: 0 0 0 3px var(--teal); }
  .name { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: 0; }
  .name b { font-size: 16px; }
  .tag { font-size: var(--text-xs); font-weight: 700; padding: calc(var(--space-1) / 2) var(--space-2); border-radius: var(--radius-pill); background: var(--teal); color: var(--on-accent); white-space: nowrap; }
  .tag.cool { background: var(--teal); }
  .suits { margin: var(--space-2) 0 var(--space-3); font-size: 13px; line-height: 1.4; color: var(--muted); min-height: 3.6em; }
  .compact .cost { margin-top: var(--space-2); }
  .cost { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-1-5); margin: 0 0 var(--space-3); text-align: center; }
  .cost div { background: var(--surface-sunk); border-radius: 9px; padding: var(--space-1-5) var(--space-1); }
  .cost b { display: block; font-size: 13px; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .here { margin: 0 0 var(--space-3); font-size: var(--text-xs); color: var(--muted); }
  .cost small { font-size: 11px; color: var(--muted); }
  .acc { border-top: 1px solid var(--line); padding-top: var(--space-3); }
  .test { margin: 0 0 var(--space-1-5); font-size: 12px; font-weight: 700; color: var(--muted); }
  .metric { margin: 0 0 var(--space-2); }
  .metric:last-child { margin: 0; }
  .lbl { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); font-size: var(--text-sm); margin-bottom: var(--space-1); }
  .lbl em { font-style: normal; color: var(--muted); font-size: var(--text-xs); }
  .lbl b { font-variant-numeric: tabular-nums; }
  .na { color: var(--muted); font-style: italic; font-weight: 400 !important; }
  /* One block per test: its name, then three tiles, so the numbers never share a cramped row. */
  .more-table { display: grid; gap: var(--space-3); margin: var(--space-3) 0 0; }
  .bench-name { display: flex; align-items: center; flex-wrap: wrap; column-gap: var(--space-2); margin: 0 0 var(--space-1-5); font-size: 13px; }
  .bench-name small { color: var(--muted); font-size: 11px; }
  .bench-nums { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-1-5); margin: 0; }
  .bench-nums div { display: flex; flex-direction: column-reverse; align-items: center; gap: calc(var(--space-1) / 4); padding: var(--space-2) var(--space-1); border: 1px solid var(--line); border-radius: 9px; }
  .bench-nums dd { margin: 0; font-size: 14px; font-weight: 700; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .bench-nums dt { font-size: 11px; color: var(--muted); }
  .bench-nums .overall { background: var(--surface-sunk); }
  .bench .na { margin: 0; font-size: 12px; }
</style>
