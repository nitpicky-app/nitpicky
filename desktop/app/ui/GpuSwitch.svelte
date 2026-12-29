<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { fold } from "../../../extension/lib/ui/motion";
  import { cardKey, cardName, cardText, checkingText, FOR, GPU_OFF, NO_CARD, sentence, SETTING, stateSentence, type GpuCards, type GpuChoice, type GpuSection, type GpuVerdict, type Offer } from "./gpu";

  // "Use graphics card" (grammar, the rewriter, dictation): the switch, the card dropdown once it is on, and what the check said. Off until a card
  // has answered like the processor (the check runs in Rust: gpu_check.rs, which saves the switch as the verdict says). Turning it off is a plain
  // saved change. `run` holds the popup's controls still while a check runs (a check takes up to a minute) and reads the settings again after it.
  // `watch` is anything that changes what the models need (the grammar model, the rewriter): the dropdown is read again when it does.
  let { section, choice, watch = "", run, save }: {
    section: GpuSection; choice: GpuChoice | undefined; watch?: string; run: <T>(work: () => Promise<T>) => Promise<T>; save: (change: any) => void;
  } = $props();

  let list = $state<GpuCards | null>(null);
  let want = $state(false);
  let picked = $state("");
  let verdict = $state<GpuVerdict | null>(null);
  let checking = $state(false);
  // How far the running check is (Rust counts each item, on the processor and on the card).
  let progress = $state<{ done: number; total: number } | null>(null);
  $effect(() => {
    const stop = listen<{ section: GpuSection; done: number; total: number }>("gpu-check-progress", ({ payload }) => {
      if (checking && payload.section === section) progress = payload;
    });
    return () => void stop.then((f) => f());
  });
  // The switch shows what is true: on only while the models run on the card (the saved switch alone can be on while the processor is used: a pass
  // out of date after an update, a card that is gone or couldn't load). It follows the list when that is read, and a check's own answer after it.
  let seen = false;
  $effect.pre(() => {
    const on = list?.state.kind === "inUse";
    if (list && on !== seen) { seen = on; want = on; }
  });
  function refresh() {
    return invoke<GpuCards | null>("gpu_cards", { section }).then((r) => (list = r ?? { cards: [], external: false, state: { kind: "off" } })).catch(() => (list = { cards: [], external: false, state: { kind: "off" } }));
  }
  $effect(() => {
    void watch;
    void choice;
    refresh();
  });

  const cards = $derived(list?.cards ?? []);
  const usable = $derived(cards.filter((c) => !c.refusal));
  const noCard = $derived(!!list && cards.length === 0);
  const external = $derived(!!list?.external);
  // The card to check: the one picked, else the saved one, else the only one that fits.
  const key = $derived(picked || (choice?.card && list?.state.kind !== "cardGone" ? cardKey(choice.card) : "") || (usable.length === 1 ? cardKey(usable[0]!) : ""));
  const current = $derived(cards.find((c) => cardKey(c) === key && !c.refusal));
  const disabled = $derived(!list || noCard || external || checking);
  const note = $derived(checking ? checkingText(progress) : noCard ? NO_CARD : external ? sentence({ kind: "external" }, section) : verdict ? sentence(verdict, section) : list ? stateSentence(list.state, section) : "");
  const refused = $derived(cards.filter((c) => c.refusal));

  async function check(card: Offer) {
    checking = true;
    progress = null;
    verdict = null;
    want = true;
    let found: GpuVerdict;
    try {
      found = await run(async () => invoke<GpuVerdict>("gpu_check", { section, card: { name: card.name, memoryMb: card.memoryMb } }));
    } catch (e) {
      found = { kind: "failed", why: String(e) };
    }
    verdict = found;
    want = found.kind === "passed";
    seen = want;
    checking = false;
    refresh(); // the saved pass and the switch as they are now
  }

  async function toggle(on: boolean, box: HTMLInputElement) {
    verdict = null;
    if (!on) {
      want = false;
      save({ [SETTING[section]]: { on: false, card: $state.snapshot(choice?.card) ?? null } });
      return;
    }
    want = true;
    if (current) await check(current);
    else if (!usable.length) {
      // Nothing can be checked: say why the first card is out, and stay off.
      verdict = cards[0]?.refusal ?? { kind: "failed", why: NO_CARD };
      want = false;
      box.checked = false;
    }
  }
  function choose(value: string) {
    picked = value;
    const card = cards.find((c) => cardKey(c) === value && !c.refusal);
    if (card && want) check(card);
  }
</script>

<div class="gpu" data-section={section}>
  <label class="toggle">
    <span class="text"><span class="label">Use graphics card</span><small>Runs these models on a graphics card, after checking it gives the same answers as your processor.</small></span>
    <input class="switch" type="checkbox" role="switch" aria-label="Use graphics card for {FOR[section]}" checked={want} {disabled} onchange={(e) => toggle(e.currentTarget.checked, e.currentTarget)} />
  </label>
  {#if want}
    <div class="card-row" transition:fold>
      <label for="gpu-card-{section}">Graphics card</label>
      <select id="gpu-card-{section}" class="gpu-card" value={key} disabled={checking} onchange={(e) => choose(e.currentTarget.value)}>
        {#if !key}<option value="" disabled>Choose a card</option>{/if}
        {#each cards as c (cardKey(c))}<option value={cardKey(c)} disabled={!!c.refusal}>{cardText(c)}</option>{/each}
      </select>
    </div>
    {#each refused as c (cardKey(c))}<p class="gpu-why">{cardName(c.name)}: {sentence(c.refusal!, section)}</p>{/each}
  {/if}
  {#if note}<p class="gpu-note" role="status" data-activity={checking ? "working" : undefined}>{note}</p>{/if}
  {#if checking && progress?.total}<progress class="gpu-progress" value={progress.done} max={progress.total} aria-label="Graphics card check"></progress>{/if}
</div>

<style>
  .gpu-progress {
    display: block;
    width: 100%;
    height: 4px;
    margin-top: var(--space-1);
    border: 0;
    border-radius: var(--radius-pill);
    background: var(--surface-sunk);
    color: var(--teal);
    appearance: none;
    overflow: hidden;
  }
  .gpu-progress::-webkit-progress-bar {
    background: var(--surface-sunk);
  }
  .gpu-progress::-webkit-progress-value {
    background: var(--teal);
    border-radius: var(--radius-pill);
    transition: width var(--t-open) var(--ease-out);
  }
  .toggle {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 44px;
    padding-block: var(--space-3);
    cursor: pointer;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .label {
    font-size: var(--text-base);
  }
  small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  /* The name takes the whole width: beside its label the memory after it was cut off. */
  .card-row {
    display: grid;
    gap: var(--space-1);
    padding: var(--space-1) 0 var(--space-3);
    font-size: var(--text-sm);
    color: var(--muted);
  }
  select {
    min-width: 0;
    font: inherit;
    font-size: var(--text-sm);
    padding: var(--space-1-5) var(--space-2);
    border-radius: var(--radius-button);
    border: 1px solid var(--line);
    background: var(--page);
    color: var(--ink);
  }
  .gpu-note,
  .gpu-why {
    margin: var(--space-1) 0 var(--space-2);
    font-size: var(--text-sm);
    line-height: 1.35;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
</style>
