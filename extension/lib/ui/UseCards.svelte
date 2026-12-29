<script lang="ts">
  import { isRecommended, memoryNote, options, size, type Chosen, type Pick, type Use } from "../uses";
  import Chip from "./Chip.svelte";
  import Icon from "./Icon.svelte";
  let { cards, selected = $bindable(), chosen = $bindable({}), desktop = false, ram = null }: {
    cards: Pick[]; selected: Use[]; chosen?: Chosen; desktop?: boolean; ram?: number | null;
  } = $props();

  // What each card does, said once: to screen readers only (the diagram says it to everyone else).
  const descriptions: Record<Use, [string, string]> = {
    grammar: ["Underlines mistakes as you type. Click one to take the fix or keep what you wrote.", "Underlines mistakes as you type. Click one to take the fix or keep what you wrote."],
    rewrite: ["Select a sentence and ask for a clearer version that still sounds like you. Needs the desktop app or your own llama-server.", "Select a sentence and ask for a clearer version that still sounds like you."],
    dictation: ["Click the mic beside a text box and talk. Your words are typed where the cursor is.", "Hold the shortcut and talk. Your words are typed where the cursor is, in any app."],
    read: ["Hear your writing read back. It's an easy way to catch a missing word or a clumsy sentence.", "Hear your writing read back. It's an easy way to catch a missing word or a clumsy sentence."],
  };
  // The models a card offers, when there is more than one (the extension can't download a rewriter, the voice is one model).
  const choices = (use: Use) => options(desktop ? "desktop" : "extension", use, ram);

</script>

{#snippet memory(m: Pick, column = false)}
  <Chip {column} icon="memory" label="Memory" title={m.ram === null ? "memory not measured" : undefined}>
    {#if m.ram === null}<span aria-hidden="true">—</span><span class="sr">memory not measured</span>{:else}{m.ram} GB when used{/if}
  </Chip>
{/snippet}
{#snippet arrow()}
  <svg class="arrow" viewBox="0 0 40 18"><path d="M2 10Q16 6 37 9M30 2Q34 7 38 9Q33 12 29 16" /></svg>
{/snippet}
{#snippet wave()}
  <svg class="wave" viewBox="0 0 45 36">
    {#each [4, 12, 23, 9, 16, 29, 20, 12, 5] as h, i}<path d="M{i * 5 + 2.5} {18 - h / 2}v{h}" />{/each}
  </svg>
{/snippet}
<!-- One shape, drawn twice: cut out of a card's bottom edge (notch, filled with the page) and standing on its chooser's top edge (key). -->
{#snippet tab(kind: "notch" | "key")}
  <svg class="tab {kind}" viewBox="0 0 48 24" aria-hidden="true">
    <path class="fill" d="M0 23H.5Q4 23 6.4 20.4L22.3 2.85Q24 1 25.7 2.85L41.6 20.4Q44 23 47.5 23H48V26H0Z" />
    <path class="edge" d="M0 23H.5Q4 23 6.4 20.4L22.3 2.85Q24 1 25.7 2.85L41.6 20.4Q44 23 47.5 23H48" />
  </svg>
{/snippet}
<h1 tabindex="-1">What will you use Nitpicky for?</h1>
<p class="lead">You can change this later in Settings.</p>
<div class="cards" class:desktop>
  {#each cards as m, i (m.use)}
    {@const list = choices(m.use)}
    {@const on = selected.includes(m.use)}
    <!-- In two columns, the left card's open chooser lies between the right card and its own: no notch and no point then. -->
    {@const apart = i % 2 === 1 && selected.includes(cards[i - 1]!.use) && choices(cards[i - 1]!.use).length > 1}
    <!-- display: contents: the card and its model panel are grid items of .cards. In two columns the panel goes full width under its card's row. -->
    <div class="entry" class:apart data-use={m.use} style="--row: {Math.floor(i / 2) * 3 + 1}; --col: {i % 2 + 1}; --prow: {Math.floor(i / 2) * 3 + 2 + i % 2}; --tab: calc({i % 2 ? '75% + ' : '25% - '}var(--space-4) / 4)">
      <div class="option">
      <label class="face" class:open={list.length > 1 && on}>
        <span class="title"><span class="badge"><Icon name={m.use} size={30} /></span><span class="name">{m.title}</span>
          <input class="check" type="checkbox" aria-label={m.title} aria-describedby="about-{m.use} cost-{m.use}" value={m.use} bind:group={selected} />
        </span>
        <span class="sr" id="about-{m.use}">{descriptions[m.use][desktop ? 1 : 0]}</span>
        <span class="diagram" aria-hidden="true">
          {#if m.use === "grammar"}
            <span class="miss">recieve</span>{@render arrow()}<span class="correct">receive</span>
          {:else if m.use === "rewrite"}
            <span class="lit">I am able to</span>{@render arrow()}<b>I can</b>
          {:else if m.use === "dictation"}
            <span class="sound">{@render wave()}</span>{@render arrow()}<span class="typed">See you at six.</span>
          {:else}
            <span>See you at <span class="lit">six.</span></span>{@render arrow()}<span class="sound">{@render wave()}</span>
          {/if}
        </span>
        {#if m.use === "rewrite" && !desktop}
          <span class="needs"><Chip icon="desktop" label="Needs" title="Needs the desktop app or your own llama-server.">Uses the desktop app</Chip></span>
        {/if}
        <!-- With a chooser open, its rows carry these numbers: the row folds away (the chooser's technique, run the other way). -->
        <span class="costwrap" class:folded={list.length > 1 && on}><span class="clip"><span class="cost" id="cost-{m.use}">
          <span class="model">{m.name}</span>
          <span class="chips"><Chip icon="download" label="Download">{size(m.mb)}</Chip>{@render memory(m)}</span>
        </span></span></span>
      </label>
      {#if list.length > 1}{@render tab("notch")}{/if}
      </div>
      {#if list.length > 1}
        <!-- Outside the label, so choosing a model never ticks or unticks the card. Closed, it is inert: out of the tab order and the reading order. -->
        <div class="chooser" class:open={on} inert={!on}>
          {@render tab("key")}
          <div class="clip">
            <div class="panel">
            <p class="cap" aria-hidden="true">Model for {m.title}</p>
            <div class="list" role="radiogroup" aria-label="Model for {m.title}">
              {#each list as o (o.id)}
                {@const note = memoryNote(o, ram)}
                <label class="row" class:picked={o.id === m.id}>
                  <input class="radio" type="radio" name="model-{m.use}" value={o.id} checked={o.id === m.id} aria-describedby="{o.suits ? `for-${m.use}-${o.id} ` : ""}dl-{m.use}-{o.id} mem-{m.use}-{o.id}"
                    onchange={() => { chosen = { ...chosen, [m.use]: o.id }; }} />
                  <span class="name"><b>{o.name}</b>{#if isRecommended(o, ram)}<span class="tag">Recommended</span>{/if}</span>
                  <span class="nums">
                    <span class="num" id="dl-{m.use}-{o.id}"><Chip column icon="download" label="Download">{size(o.mb)}</Chip></span>
                    <span class="num" id="mem-{m.use}-{o.id}">{@render memory(o, true)}</span>
                  </span>
                  {#if o.suits}<small class="suits" id="for-{m.use}-{o.id}">{o.suits}</small>{/if}
                  {#if note}<small class="warn">{note}</small>{/if}
                </label>
              {/each}
            </div>
            </div>
          </div>
        </div>
      {/if}
    </div>
  {/each}
</div>
{#if !selected.length}<p class="hint" role="status">Choose at least one to continue.</p>{/if}

<style>
  h1 { margin: 0; font-size: var(--text-2xl); letter-spacing: -.025em; line-height: 1.18; outline: none; }
  .lead, .hint { color: var(--muted); font-size: 16px; margin: var(--space-2) 0 var(--space-6); line-height: 1.4; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .entry { display: contents; }
  .cards { display: grid; grid-template-columns: 1fr 1fr; column-gap: var(--space-4); }
  /* Rows of three: the cards, then a full-width panel for the left card's models, then one for the right card's. Spacing is margins, so a closed panel adds none. */
  .option { grid-column: var(--col); grid-row: var(--row); margin-bottom: var(--space-4); display: flex; flex-direction: column; position: relative; }
  .option {
    --edge: color-mix(in srgb, var(--teal) 39%, var(--on-accent));
    background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card);
    transition: background-color var(--t-open) var(--ease-out), border-color var(--t-press) var(--ease-out);
  }
  .option:hover { border-color: var(--muted); }
  .option:has(.check:focus-visible) { outline: 2px solid var(--ink); outline-offset: 2px; }
  .option:has(.check:checked) {
    --edge: light-dark(color-mix(in srgb, var(--teal) 39%, var(--on-accent)), var(--teal));
    border-color: var(--edge); box-shadow: inset 0 0 0 1px var(--edge);
    background: color-mix(in srgb, var(--teal) 18%, var(--surface));
  }
  .face { flex: 1; display: flex; flex-direction: column; min-height: 214px; padding: var(--space-4-5); cursor: pointer; }
  .face.open { min-height: 0; }
  .title, .diagram, .sound { display: flex; align-items: center; }
  .title { gap: var(--space-2); font-size: var(--text-lg); line-height: 1.25; font-weight: 710; letter-spacing: -.015em; }
  .name { flex: 1; min-width: 0; }
  .badge { flex: none; display: grid; place-items: center; width: 50px; height: 50px; border-radius: 14px; background: color-mix(in srgb, var(--teal) 34%, transparent); color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
  .diagram { justify-content: center; gap: var(--space-5); flex: 1; min-height: 64px; margin: var(--space-2) 0; white-space: nowrap; line-height: 1.25; font-size: 22px; font-weight: 530; letter-spacing: -.015em; }
  svg:not(.icon) { fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; height: 1.25em; }
  .arrow { width: 1.55em; height: .8em; color: var(--muted); }
  .miss { text-decoration: underline wavy var(--error) .085em; text-underline-offset: .22em; }
  .correct { border-radius: 4px; background: var(--accepted); padding: .09em .32em; }
  .lit { background: var(--swash); padding: 0 .15em; border-radius: 2px; }
  .sound { color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
  .wave { height: 1.45em; stroke-width: 3; }
  .typed { border-right: 1.6px solid var(--ink); padding-right: 2px; }
  .costwrap { display: grid; grid-template-rows: 1fr; transition: grid-template-rows var(--t-open) var(--ease-out), opacity var(--t-open) var(--ease-out); }
  .costwrap.folded { grid-template-rows: 0fr; opacity: 0; }
  .needs { display: flex; justify-content: center; margin-bottom: var(--space-2); }
  .cost { display: grid; gap: var(--space-2); border-top: 1px solid var(--line); margin-top: var(--space-4); padding-top: var(--space-4); font-size: var(--text-base); font-weight: 650; line-height: 1.25; }
  .chips { display: flex; flex-wrap: wrap; gap: var(--space-2) var(--space-4-5); }
  .option:has(.check:checked) .cost { border-color: color-mix(in srgb, var(--edge) 30%, transparent); }

  /* The model panel: opens (height and opacity) under the row of its card when the card is ticked, and closes when it isn't. The row height goes from
     0fr to 1fr, so it needs no measured height and nothing jumps; under reduced motion motion.css turns the transition off and it just appears.
     The point on its top edge (key) reaches into the notch in the card it belongs to. */
  .chooser { --edge: light-dark(color-mix(in srgb, var(--teal) 39%, var(--on-accent)), var(--teal)); position: relative; grid-column: 1 / -1; grid-row: var(--prow); display: grid; grid-template-rows: 0fr; opacity: 0; visibility: hidden; margin-bottom: 0;
    transition: grid-template-rows var(--t-open) var(--ease-out), opacity var(--t-open) var(--ease-out), margin-bottom var(--t-open) var(--ease-out), visibility 0s linear var(--t-open); }
  .chooser.open { grid-template-rows: 1fr; opacity: 1; visibility: visible; margin-bottom: var(--space-4); transition-delay: 0s; }
  svg.tab { position: absolute; z-index: 1; width: 48px; height: 24px; margin-left: -24px; overflow: visible; pointer-events: none; }
  .tab .fill { stroke: none; }
  .tab .edge { stroke: var(--edge); stroke-linecap: butt; }
  /* The card's edge is 2px (border and inset shadow), the chooser's is 1px: each outline runs on into the edge it stands on. */
  .notch { left: 50%; bottom: -1px; opacity: 0; transform: scaleY(0); transform-origin: bottom; transition: transform var(--t-open) var(--ease-out), opacity var(--t-press) var(--ease-out); }
  .option:has(.check:checked) .notch { opacity: 1; transform: none; }
  .notch .fill { fill: var(--page); }
  .key { left: var(--tab); top: -22px; }
  .key path { transform: translateY(-.5px); }
  .key .fill { fill: color-mix(in srgb, var(--teal) 18%, var(--surface)); }
  .key .edge { stroke-width: 1; }
  .apart .tab { display: none; }
  .clip { min-height: 0; overflow: hidden; }
  .panel { background: color-mix(in srgb, var(--teal) 18%, var(--surface)); border: 1px solid var(--edge); border-radius: var(--radius-card); padding: var(--space-4-5); }
  .cap { margin: 0 0 var(--space-2); color: var(--muted); font-size: var(--text-sm); font-weight: 600; }

  /* The list is one grid; each row shares its columns (subgrid): radio | name and tag | download | memory, so the figures line up from row to row. */
  .list { display: grid; grid-template-columns: auto minmax(0, 1fr) auto auto; column-gap: var(--space-2); }
  .row { display: grid; grid-column: 1 / -1; grid-template-columns: subgrid; align-items: center; padding: var(--space-3); margin: 0 calc(-1 * var(--space-3)); border-radius: 10px; cursor: pointer; transition: background-color var(--t-press) var(--ease-out); }
  .row + .row { background-image: linear-gradient(color-mix(in srgb, var(--ink) 10%, transparent), color-mix(in srgb, var(--ink) 10%, transparent)); background-position: top; background-size: calc(100% - 24px) 1px; background-repeat: no-repeat; }
  .row:hover { background-color: color-mix(in srgb, var(--ink) 5%, transparent); }
  .row.picked, .row.picked + .row { background-image: none; }
  .row.picked { background-color: color-mix(in srgb, var(--surface) 55%, transparent); box-shadow: inset 0 0 0 1px var(--edge); }
  .row:has(:focus-visible) { outline: 2px solid var(--ink); outline-offset: 0; }
  .row .radio:focus-visible { outline: none; }
  .name { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-1) var(--space-2); min-width: 0; line-height: 1.3; }
  .name b { font-size: var(--text-base); }
  .tag { font-size: var(--text-xs); font-weight: 650; padding: calc(var(--space-1) / 4) var(--space-2); border-radius: var(--radius-pill); background: var(--teal); color: var(--on-accent); letter-spacing: .01em; }
  .nums { display: contents; }
  .num { font-size: var(--text-base); }
  .num + .num { margin-left: var(--space-3); }
  .suits { grid-column: 2 / -1; margin-top: var(--space-1); font-size: var(--text-sm); line-height: 1.4; color: var(--muted); }
  .warn { grid-column: 2 / -1; margin-top: var(--space-2); font-size: var(--text-sm); color: var(--ink); font-style: italic; }
  /* The extension drops to one column when it is narrow: each card is then followed by its own panel. The desktop's window keeps two. */
  @container setup (max-width: 814px) {
    .cards:not(.desktop) { grid-template-columns: 1fr; }
    .cards:not(.desktop) .option, .cards:not(.desktop) .chooser { grid-column: 1; grid-row: auto; }
    .cards:not(.desktop) .key { left: 50%; }
    .cards:not(.desktop) .apart .tab { display: block; }
  }
  /* Below this even the desktop's two columns are cramped: one column, each card followed by its panel. */
  @container setup (max-width: 453px) {
    .cards { grid-template-columns: 1fr; }
    .option, .chooser { grid-column: 1; grid-row: auto; }
    .key { left: 50%; }
    .apart .tab { display: block; }
  }
  @container setup (max-width: 525px) {
    h1 { font-size: var(--text-xl); line-height: 1.15; }
    .lead { font-size: var(--text-base); margin: var(--space-2) 0 var(--space-4); line-height: 1.4; }
    .face { min-height: 0; }
    .desktop .title { display: grid; grid-template-columns: 1fr auto; }
    .desktop .title .name { grid-row: 2; grid-column: 1 / -1; }
    .badge { width: 44px; height: 44px; border-radius: 12px; }
    .title { gap: var(--space-2); font-size: var(--text-md); }
    .diagram { font-size: 16px; gap: var(--space-2); min-height: 52px; }
    .row { padding: var(--space-3) var(--space-2); margin: 0 calc(-1 * var(--space-2)); }
    .hint { font-size: var(--text-sm); margin: var(--space-2) 0; }
  }
  /* Too narrow for the figures beside the name: they go on a line of their own under it. */
  @container setup (max-width: 450px) {
    .list { grid-template-columns: auto minmax(0, 1fr); }
    .nums { display: flex; flex-wrap: wrap; gap: var(--space-1) var(--space-4); grid-column: 2; margin-top: var(--space-2); }
    .nums :global(.chip.column) { display: inline-flex; }
    .num + .num { margin-left: 0; }
  }
</style>
