<script lang="ts">
  import { prefersReducedMotion } from "svelte/motion";
  import { slide } from "svelte/transition";
  import Disclosure from "../../../extension/lib/ui/Disclosure.svelte";
  import Meter from "../../../extension/lib/ui/Meter.svelte";
  import SpeedNote from "../../../extension/lib/ui/SpeedNote.svelte";
  import type { Info } from "../../../extension/lib/speed";
  import { onMount } from "svelte";
  import { compareFor, figureFor, loadInfo, secondsOf } from "./speed";
  import type { Bench } from "../../../extension/lib/models";
  import { glide } from "./Item.svelte";
  import { CARDS, SHORT, type Card, type ModelId } from "./models";

  // The grammar models, one choice: a radio list chosen by a click, Enter or Space (so arrow keys never load a large model in passing). Each
  // row carries its four numbers (accuracy on everyday mistakes, memory, download, speed); more test scores sit behind "More test scores".
  // `missing`: why a model's files can't be used; choosing it anyway keeps Standard on, and says so.
  let { chosen, missing, disabled = false, onchoose }: {
    chosen: ModelId; missing: [string, string][]; disabled?: boolean; onchoose: (id: ModelId) => void;
  } = $props();

  // This computer's speed for each row (extension/lib/speed.ts); without it the rows keep the times measured on our machine.
  let info = $state<Info | null>(null), testing = $state(false);
  onMount(async () => { info = await loadInfo(); });
  async function again() { testing = true; info = (await loadInfo(true)) ?? info; testing = false; }

  const NOT = "not measured";
  const TESTS: [string, string, "bea" | "cweb" | "gmeg"][] = [
    ["BEA-2019", "learner essays, official", "bea"],
    ["CWEB", "everyday web writing", "cweb"],
    ["GMEG", "Wikipedia, error-dense", "gmeg"],
  ];
  const size = (mb: number) => (mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb} MB`);
  const nums = (b: NonNullable<Bench>): [string, string][] => [["recall", `${b.recall.toFixed(1)}%`], ["precision", `${b.precision.toFixed(1)}%`], ["F0.5", b.f05.toFixed(1)]];
  const why = (id: ModelId) => missing.find(([m]) => m === id)?.[1];
  // The chosen one again: Rust tries it again if it couldn't start (its files may be there by now).
  const choose = (id: ModelId) => {
    if (!disabled) onchoose(id);
  };
  const key = (e: KeyboardEvent, id: ModelId) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      choose(id);
    }
  };
  const motion = $derived(prefersReducedMotion.current ? 0 : 220);
</script>

<div class="group" role="radiogroup" aria-label="Grammar model">
  <div class="legend" aria-hidden="true">
    <span class="cols">
      <span><b>Accuracy</b><small>everyday mistakes</small></span>
      <span><b>Memory</b><small>when used</small></span>
      <span><b>Download</b><small>file size</small></span>
      <span><b>Speed</b><small>per sentence</small></span>
    </span>
  </div>
  {#each CARDS as m (m.id)}
    {@const reason = why(m.id)}
    <div class="item">
      <div
        class="choice"
        role="radio" aria-checked={chosen === m.id} aria-disabled={disabled} aria-label="{m.name}: {m.tag}{reason ? `. Not set up: ${reason}` : ''}" tabindex="0"
        onclick={() => choose(m.id)} onkeydown={(e) => key(e, m.id)}
      >
        <span class="text">
          <b>{m.name}<i class:cool={m.id === "light"}>{m.tag}</i></b>
          <small>{SHORT[m.id]}</small>
          <span class="cols nums">
            <span><i class="vh">Accuracy&nbsp;</i>{m.everyday.toFixed(2)}</span>
            <span class:na={!m.memory}><i class="vh">Memory&nbsp;</i>{m.memory ?? NOT}</span>
            <span><i class="vh">Download&nbsp;</i>{size(m.downloadMb)}</span>
            <span class:na={!m.speed}><i class="vh">Speed&nbsp;</i>{secondsOf(figureFor(m, info)) ? `${secondsOf(figureFor(m, info))} s` : (m.speed ?? NOT)}</span>
          </span>
          {#if figureFor(m, info)}<span class="here">{figureFor(m, info)}</span>{/if}
        </span>
        <span class="radio" class:on={chosen === m.id} aria-hidden="true"></span>
      </div>
      {#if reason}<p class="why" transition:slide={{ duration: motion, easing: glide }}>Not set up: {reason}.{chosen === m.id && m.id !== "standard" ? " Standard is used until it is." : ""}</p>{/if}
    </div>
  {/each}
</div>

<SpeedNote line={compareFor(info)} busy={testing} onagain={again} />

<p class="note key">Accuracy is our score out of 100 on real everyday typos and slips: higher fixes more. Memory and speed are from one Core Ultra 9 computer with no graphics card.</p>

<Disclosure label="More test scores">
  <div class="compare">
    {#each CARDS as m (m.id)}
      <section aria-label="{m.name}, numbers">
        <p class="name"><b>{m.name}</b></p>
        <div class="lbl"><span>Overall <em>BEA-2019, F0.5</em></span><b class:na={!m.bea}>{m.bea ? m.bea.f05.toFixed(1) : NOT}</b></div>
        <Meter value={m.bea?.f05 ?? null} tone="overall" label="{m.name}, overall" />
        <Disclosure label="More performance">
          <div class="more">
            <div class="lbl"><span>Style kept <em>fiction left alone</em></span><b class:na={m.kept === null}>{m.kept === null ? NOT : `${m.kept.toFixed(1)}%`}</b></div>
            {#each TESTS as [name, about, field] (field)}
              {@const b = m[field]}
              <div>
                <p class="bench"><b>{name}</b><small>{about}</small></p>
                {#if b}
                  <dl>{#each nums(b) as [what, n] (what)}<div><dt>{what}</dt><dd>{n}</dd></div>{/each}</dl>
                {:else}
                  <p class="na">{NOT}</p>
                {/if}
              </div>
            {/each}
          </div>
        </Disclosure>
      </section>
    {/each}
  </div>
</Disclosure>

<style>
  .group {
    --radio-size: 20px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 18px;
    padding: var(--space-1-5) var(--space-4-5);
  }
  .item + .item {
    border-top: 1px solid var(--line);
  }
  .choice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 52px;
    padding: var(--space-3) 0;
    cursor: pointer;
    border-radius: var(--radius-button);
  }
  .choice[aria-disabled="true"] {
    cursor: default;
  }
  .choice:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .text {
    display: flex;
    gap: var(--space-1);
    flex-direction: column;
    min-width: 0;
  }
  .text b {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .text b i {
    font-style: normal;
    font-size: var(--text-xs);
    font-weight: 700;
    padding: calc(var(--space-1) / 4) var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--teal);
    color: var(--on-accent);
    white-space: nowrap;
  }
  .text b i.cool {
    background: var(--teal);
  }
  .text small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .text {
    flex: 1;
  }
  /* The four numbers: one grid for the legend and every row, so they line up. The radio's width is kept free at the legend's right. */
  .cols {
    display: grid;
    text-align: right;
    grid-template-columns: 1.35fr 1fr 1fr 1fr;
    gap: var(--space-2);
  }
  .legend {
    padding: var(--space-3) calc(var(--radio-size) + var(--space-3)) var(--space-3) 0;
    border-bottom: 1px solid var(--line);
  }
  .legend b {
    display: block;
    font-size: 12px;
  }
  .legend small {
    display: block;
    font-size: 11px;
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  .nums {
    margin-top: var(--space-1);
    font-size: 14px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .nums > span {
    position: relative;
  }
  .here {
    margin-top: var(--space-1);
    font-size: var(--text-xs);
    color: var(--muted);
  }
  .nums .na {
    color: var(--muted);
    font-weight: 400;
    font-style: italic;
  }
  .vh {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  /* The setup window's checkbox, round. */
  .radio {
    position: relative;
    flex: none;
    width: var(--radio-size);
    height: var(--radio-size);
    border: 1.5px solid var(--ink);
    border-radius: 50%;
    background: var(--surface);
    transition: background-color 0.15s;
  }
  .radio.on {
    background: var(--teal);
  }
  .radio.on::after {
    content: "";
    position: absolute;
    inset: 4px;
    border-radius: 50%;
    background: var(--ink);
  }
  .why {
    margin: 0 0 var(--space-2);
    font-size: var(--text-sm);
    line-height: 1.35;
    color: var(--error);
    overflow-wrap: anywhere;
  }
  .compare {
    display: grid;
    gap: var(--space-3);
    padding-top: var(--space-2);
  }
  section {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-4-5);
  }
  p {
    margin: 0;
  }
  .name b {
    font-size: 16px;
  }
  dl {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: var(--space-1-5);
    margin: var(--space-2) 0 var(--space-3);
    text-align: center;
  }
  dt {
    font-size: 11px;
    color: var(--muted);
  }
  .lbl {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    font-size: var(--text-sm);
    margin-bottom: var(--space-1);
  }
  .lbl em {
    font-style: normal;
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .lbl b,
  dd {
    font-variant-numeric: tabular-nums;
  }
  .na {
    color: var(--muted);
    font-style: italic;
    font-weight: 400 !important;
    font-size: 12px;
  }
  .more {
    display: grid;
    gap: var(--space-2);
    margin: var(--space-3) 0 0;
  }
  .bench {
    display: flex;
    align-items: center;
    column-gap: var(--space-2);
    margin-bottom: var(--space-1);
    font-size: 13px;
  }
  .bench small {
    font-size: 11px;
    color: var(--muted);
  }
  dl {
    margin: 0;
  }
  dl div {
    display: flex;
    flex-direction: column-reverse;
    align-items: center;
    padding: var(--space-1-5) var(--space-1);
    border: 1px solid var(--line);
    border-radius: 9px;
  }
  dd {
    margin: 0;
    font-size: 14px;
    font-weight: 700;
  }
  .note {
    margin: 0 2px;
    font-size: var(--text-xs);
    color: var(--muted);
  }
  .note.key {
    margin: var(--space-2) 0 0;
    line-height: 1.4;
  }
</style>
