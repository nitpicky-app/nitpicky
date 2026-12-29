<script lang="ts">
  import { deskCards, MODELS, type Desk, type DeskModelFacts, type ModelFacts } from "../../lib/models";
  import { onMount } from "svelte";
  import type { Info } from "../../lib/speed";
  import { cardFigure, compare, loadInfo } from "../../lib/machine";
  import ModelCard from "../../lib/ui/ModelCard.svelte";
  import SpeedNote from "../../lib/ui/SpeedNote.svelte";
  // The grammar models (compact cards). Choosing an added model switches the engine; choosing one that
  // isn't added opens the setup page's model step. While the desktop app provides the models: its four cards, its choice,
  // saved through it (nitpicky-desk-model), and the card shows what it answered, never the click alone.
  let { engine, grammarVariant, added, desk, onengine, ondesk }: {
    engine: string; grammarVariant: "standard" | "light"; added: { grammar: boolean; thorough: boolean }; desk: Desk;
    onengine: (engine: string) => void; ondesk: (desk: Desk) => void;
  } = $props();
  const isAdded = (m: ModelFacts) => (m.id === "thorough" ? added.thorough : added.grammar && m.id === grammarVariant);
  const selected = (m: ModelFacts) => (m.id === "thorough" ? engine === "tagger-thorough" : engine === "tagger" && m.id === grammarVariant);
  let opening = $state("");
  function choose(m: ModelFacts) {
    if (!isAdded(m)) {
      opening = m.id;
      refused = "";
      Promise.resolve(chrome.tabs.create({ url: "setup.html#models-" + m.id })).catch((e) => (refused = String(e))).finally(() => (opening = ""));
      return;
    }
    onengine(m.engine);
  }

  // This computer's speed for each card (lib/speed.ts): the desktop's cards by the desktop's details when it gave them, else the browser's.
  let info = $state<Info | null>(null), testing = $state(false);
  onMount(async () => { info = await loadInfo(); });
  async function again() { testing = true; info = await loadInfo(true) ?? info; testing = false; }

  type DeskId = NonNullable<Desk["model"]>;
  let switching = $state<DeskId | null>(null), refused = $state("");
  const unusable = (id: DeskId) => desk.models?.find((d) => d.id === id && !d.usable);
  async function chooseDesk(id: DeskId) {
    if (switching || unusable(id) || id === desk.model) return;
    switching = id; refused = "";
    const reply = await chrome.runtime.sendMessage({ type: "nitpicky-desk-model", model: id }).catch(() => null);
    switching = null;
    if (reply?.ok) ondesk(reply.desk);
    else refused = reply?.error || "The desktop app couldn't switch models. Try again in a moment.";
  }
</script>

{#if desk.present}
  <div class="models" role="radiogroup" aria-label="Model" aria-busy={!!switching}>
    {#each deskCards(desk.models?.some((d) => d.id === "deberta-large")) as m (m.id)}
      {@const off = unusable(m.id)}
      <div class="model-choice">
        <ModelCard model={m} compact unavailable={off ? `unavailable-${m.id}` : undefined} selected={(switching ?? desk.model) === m.id} speedHere={cardFigure(m, info, true)} onselect={() => chooseDesk(m.id)} />
        {#if m.id === "deberta-large"}<p class="note">{m.suits}</p>{/if}
        {#if off}<p class="note" id="unavailable-{m.id}">Not set up in the desktop app{off.why ? `: ${off.why}` : ""}</p>
        {:else if switching === m.id}<p class="note" role="status" data-activity="working">Switching…</p>{/if}
      </div>
    {/each}
    <!-- The writer's own model, once the desktop app has one: only its name, for there are no scores to show. -->
    {#if desk.model === "own" || desk.models?.some((d) => d.id === "own")}
      {@const off = unusable("own")}
      <div class="model-choice">
        <div class="own" id="own-model" role="radio" tabindex="0" aria-checked={(switching ?? desk.model) === "own"} aria-disabled={off ? true : undefined} aria-describedby={off ? "unavailable-own" : undefined}
          onclick={() => chooseDesk("own")} onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); void chooseDesk("own"); } }}>
          <b>Your own model</b><span>{desk.ownGrammar ? `${desk.ownGrammar}. ` : ""}Not tested by Nitpicky.</span>
        </div>
        {#if off}<p class="note" id="unavailable-own">Not set up in the desktop app{off.why ? `: ${off.why}` : ""}</p>
        {:else if switching === "own"}<p class="note" role="status" data-activity="working">Switching…</p>{/if}
      </div>
    {/if}
  </div>
  {#if refused}<p class="refused" id="desk-error" role="alert">{refused}</p>{/if}
  <SpeedNote line={compare(info, true)} busy={testing} onagain={again} />
{:else}
  <div class="models" role="radiogroup" aria-label="Model">
    {#each MODELS as m (m.id)}
      <div class="model-choice" data-activity={opening === m.id ? "loading" : undefined}>
        <ModelCard model={m} compact selected={selected(m)} speedHere={cardFigure(m, info, false)} onselect={() => choose(m)} />
        {#if !isAdded(m)}<p class="note">Not added. Choose it to add it on the setup page.</p>{/if}
      </div>
    {/each}
  </div>
  {#if refused}<p class="refused" role="alert">{refused}</p>{/if}
  <SpeedNote line={compare(info, false)} busy={testing} onagain={again} />
  <a class="link-button" href="setup.html#models" target="_blank" id="add-models">Add or remove models</a>
{/if}

<style>
  .models { display: grid; gap: var(--space-3); }
  .own { display: grid; gap: var(--space-1); padding: var(--space-4) var(--space-4-5); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); cursor: pointer; overflow-wrap: anywhere; }
  .own[aria-checked="true"] { border-color: var(--ink); box-shadow: 0 0 0 3px var(--teal); }
  .own[aria-disabled="true"] { cursor: default; }
  .own:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; }
  .own span { color: var(--muted); font-size: var(--text-sm); }
  .note { margin: var(--space-2) 0 0; font-size: var(--text-xs); color: var(--muted); overflow-wrap: anywhere; }
  .refused { margin: var(--space-2) 0 0; font-size: var(--text-sm); color: var(--error); }
  .link-button { display: inline-block; margin-top: var(--space-4); color: var(--ink); font-size: 13px; font-weight: 700; }
</style>
