<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { prefersReducedMotion } from "svelte/motion";
  import { fresh, holdFor, lift, sentence, slow, SLOW, step, timer, ends, type Bar, type Ev } from "./dictationView";

  // The floating bar: a rounded capsule above the pill while the writer speaks. A sound wave of 24 bars on springs follows the
  // microphone, with a timer and a stop button; in "In the bar" it widens to two lines of live text (settled words solid, the ones still being guessed lighter).
  // On release the wave settles into a pen writing a line ("Writing…"), and the capsule fades when the text is in. The window never takes focus (Rust shows it
  // without activating it), so the app being typed into keeps the caret. Under reduced motion: no wave and no pen movement, a still dot and the timer.
  type Mode = "bar" | "type";
  let live = $state<Mode>("type");
  let ev = $state<Ev | null>(null);
  let entered = $state(false);
  let leaving = $state(false);
  let bars = $state<Bar[]>(fresh());
  let level = 0;
  let endTimer: ReturnType<typeof setTimeout> | undefined;

  const wide = $derived(live === "bar");
  let pending = $state<"stop" | "undo" | null>(null);
  const phase = $derived(pending === "stop" ? "writing" : ev?.state ?? "starting");
  function act(action: "stop" | "undo") {
    if (pending) return;
    pending = action;
    invoke("dictate_" + action).catch(() => { if (pending === action) pending = null; });
  }
  const finished = $derived(ev ? ends(ev) : false);
  const settled = $derived(ev?.settled ?? "");
  const guessing = $derived(ev?.guessing ?? "");
  const tooSlow = $derived(!!ev && phase === "listening" && slow(ev));
  const said = $derived(ev ? sentence(ev) : "");
  const small = $derived(wide);  // the wave shrinks to a small mark beside the text

  function open(mode: Mode) {
    clearTimeout(endTimer);
    live = mode;
    ev = null;
    pending = null;
    level = 0;
    bars = fresh();
    leaving = false;
    entered = false;
    requestAnimationFrame(() => (entered = true));
  }

  listen<{ live: Mode }>("dictation-open", ({ payload }) => open(payload.live === "bar" ? "bar" : "type"));
  listen<Ev>("dictation", ({ payload }) => {
    if (pending === "stop" && payload.state === "listening") return;
    pending = null;
    ev = payload;
    if (payload.state === "listening") level = payload.level ?? 0;
    else level = 0;
    if (ends(payload)) {
      // "done" fades at once; a sentence is read first, a command's note with Undo for 5 s (the window is hidden by Rust after it).
      clearTimeout(endTimer);
      leaving = false;
      endTimer = setTimeout(() => (leaving = true), holdFor(payload));
    }
  });

  // The wave: a frame loop only while listening or writing, and never under reduced motion.
  $effect(() => {
    if (prefersReducedMotion.current || (phase !== "listening" && phase !== "writing")) return;
    let last = performance.now(), frame = 0;
    const tick = (now: number) => {
      bars = step(bars, level, (now - last) / 1000, now / 1000, 4, small ? 14 : 20);
      last = now;
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  });

  // The live text: the newest lines stay in view; older ones scroll up and out.
  let box = $state(0);
  let inner = $state(0);
  const offset = $derived(lift(inner, box));
  const label = $derived(phase === "starting" ? "Starting dictation" : phase === "listening" ? `Listening ${timer(ev?.seconds ?? 0)}${tooSlow ? ". " + SLOW : ""}` : phase === "writing" ? "Writing" : said);
</script>

<div class="bar" class:wide class:entered class:leaving data-state={phase} role="group" aria-label="Dictation">
  <div class="sr" role="status" aria-live="polite">{label}</div>
  {#if finished}
    <!-- The end: one sentence (nothing for a plain "done", which only fades). -->
    <span class="end {phase}" aria-hidden="true">
      {#if phase === "copied"}<svg viewBox="0 0 20 20"><rect x="5" y="4" width="10" height="13" rx="2" /><path d="M8 4V3h4v1" /></svg>
      {:else if phase === "nothing"}<svg viewBox="0 0 20 20"><rect x="7.5" y="3" width="5" height="9" rx="2.5" /><path d="M4.5 9.5a5.5 5.5 0 0 0 11 0M10 15v2.5M3.5 3.5l13 13" /></svg>
      {:else if phase === "error"}<svg viewBox="0 0 20 20"><circle cx="10" cy="10" r="7" /><path d="M10 6v5M10 13.6v.4" /></svg>
      {:else}<svg viewBox="0 0 20 20"><path d="M4.5 10.5l3.5 3.5 7.5-8" /></svg>{/if}
    </span>
    <span class="said">{said}</span>
    {#if ev?.undo}<button class="undo" aria-label="{said}. Undo, or press Ctrl+Shift+Z." disabled={pending === "undo"} onclick={() => act("undo")}>{pending === "undo" ? "Undoing…" : "Undo"}</button>{/if}
  {:else}
    {#if tooSlow && !wide}
      <!-- "Type them into the app": the bar is too narrow for the wave and the line, so the line takes the wave's place. -->
      <span class="slow" title={SLOW} aria-hidden="true">Text comes when you stop</span>
    {:else}
    <div class="mark" class:starting={phase === "starting"} class:small aria-hidden="true">
      {#if phase === "writing"}
        <!-- The pen: draws a line, the nib moving along it. Still under reduced motion. -->
        <svg class="pen" viewBox="0 0 34 24"><path class="ink" pathLength="1" d="M3 19c4-6 6 3 10-2s6-5 9-2 4 1 7-3" /><g class="nib"><path d="M3 20.5l1.2-3.2 8-8 2 2-8 8z" /><path d="M13.4 9.2l1.4-1.4 2 2-1.4 1.4z" class="cap" /></g></svg>
      {:else if prefersReducedMotion.current}
        <i class="dot"></i>
      {:else}
        <div class="wave">{#each bars.filter((_, i) => !small || i % 2 === 0) as b}<i style="height: {b.y.toFixed(1)}px"></i>{/each}</div>
      {/if}
    </div>
    {/if}
    {#if wide}
      <div class="words" class:scrolled={offset > 0} bind:clientHeight={box}>
        <p bind:clientHeight={inner} style="transform: translateY(-{offset}px)">
          {#if tooSlow}<span class="quiet slow">{SLOW}</span>
          {:else if settled || guessing}<span class="settled">{settled}</span>{#if settled && guessing}{" "}{/if}<span class="guess">{guessing}</span>
          {:else}<span class="quiet">{phase === "writing" ? "" : phase === "starting" ? "Starting…" : "Listening…"}</span>{/if}
        </p>
      </div>
    {/if}
    <div class="side">
      {#if phase === "writing"}
        <span class="writing">Writing…</span>
      {:else}
        <span class="clock" data-activity={phase === "starting" ? "loading" : undefined}><i class="rec"></i><b>{timer(ev?.seconds ?? 0)}</b></span>
      {/if}
      <button class="stop" aria-label="Stop dictation" title="Stop" disabled={phase === "writing"} onclick={() => act("stop")}><i></i></button>
    </div>
  {/if}
</div>

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: transparent;
    overflow: hidden;
  }
  :global(#app) {
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  /* The pill's look (Pill.svelte): the surface, a 1 px line, the card's shadow, 13 px semibold. The window is 4 px bigger all round; the capsule is centred in it. */
  .bar {
    box-sizing: border-box;
    width: calc(100% - 8px);
    height: calc(100% - 8px);
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-2) 0 var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius-pill);
    background: var(--surface);
    color: var(--ink);
    box-shadow: var(--shadow-card);
    font: 600 13px var(--font);
    opacity: 0;
    transform: scale(0.94);
    transition: opacity 180ms var(--ease-out), transform 180ms var(--ease-out);
  }
  .bar.entered {
    opacity: 1;
    transform: none;
    transition: opacity var(--t-open) var(--ease-out), transform var(--t-open) var(--ease-spring);
  }
  .bar.leaving {
    opacity: 0;
    transform: scale(0.97);
    transition: opacity 180ms var(--ease-out), transform 180ms var(--ease-out);
  }
  .bar.wide {
    border-radius: 22px;
    padding: 0 var(--space-3) 0 var(--space-4);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  /* The wave: 24 bars, 3 px wide, 4 to 20 px tall (14 as the small mark), round ends, the ink colour. */
  .mark {
    flex: 1 1 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: 0;
    height: 24px;
  }
  .mark.small {
    flex: 0 0 auto;
    width: 58px;
  }
  .wave {
    display: flex;
    align-items: center;
    gap: calc(var(--space-1) / 2);
    height: 24px;
  }
  .wave i {
    width: 3px;
    min-height: 4px;
    border-radius: 2px;
    background: var(--ink);
    opacity: 0.88;
  }
  /* Reduced motion (and a stand-in for a wave): one still dot. */
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--error);
  }

  /* The pen writing a line. */
  .pen {
    width: 34px;
    height: 24px;
    overflow: visible;
    fill: none;
    stroke: var(--ink);
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .pen .ink {
    stroke-dasharray: 1;
    stroke-dashoffset: 0;
    animation: write 1.5s var(--ease-out) infinite;
  }
  .pen .nib {
    fill: var(--surface-sunk);
    animation: nib 1.5s var(--ease-out) infinite;
  }
  .pen .cap {
    fill: var(--ink);
  }
  @keyframes write {
    0% { stroke-dashoffset: 1; }
    75%, 100% { stroke-dashoffset: 0; }
  }
  @keyframes nib {
    0% { transform: translate(0, 0); }
    75%, 100% { transform: translate(26px, -8px); }
  }

  /* The live text: two lines, a fixed height (so nothing jumps), the newest at the bottom; older lines scroll up under a soft fade. */
  .words {
    flex: 1 1 auto;
    min-width: 0;
    height: 44px;
    overflow: hidden;
  }
  /* Once older lines have gone up, the top line fades out. */
  .words.scrolled {
    -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 45%);
    mask-image: linear-gradient(to bottom, transparent 0, #000 45%);
  }
  .words:not(.scrolled) {
    display: grid;
    align-items: center;
  }
  .words p {
    margin: 0;
    width: 100%;
    font: 500 15px/22px var(--font);
    overflow-wrap: anywhere;
    transition: transform 160ms var(--ease-out);
  }
  .settled {
    color: var(--ink);
  }
  /* Words still being guessed: lighter (62 % ink: 55 % is under 4.5:1 on the surface). */
  .guess {
    opacity: 0.62;
  }
  .quiet {
    color: var(--muted);
  }
  .bar > .slow {
    flex: 1 1 auto;
    min-width: 0;
    line-height: 16px;
  }

  .side {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .wide .side {
    flex-direction: column;
    gap: var(--space-1-5);
    width: 62px;
  }
  .clock {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    font-variant-numeric: tabular-nums;
  }
  .clock b {
    font-weight: 600;
    min-width: 2.4em;
    text-align: right;
  }
  .rec {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--error);
  }
  .writing {
    color: var(--ink);
    white-space: nowrap;
  }
  .stop {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 50%;
    background: var(--surface-sunk);
    cursor: pointer;
    transition: background-color var(--t-press) ease, transform var(--t-press) var(--ease-out);
  }
  .stop i {
    width: 10px;
    height: 10px;
    border-radius: 2.5px;
    background: var(--ink);
  }
  .stop:hover:not(:disabled) {
    background: var(--line);
  }
  .stop:active:not(:disabled) {
    transform: scale(0.92);
  }
  .stop:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .stop:disabled {
    visibility: hidden;
  }
  .wide .stop {
    width: 26px;
    height: 26px;
  }
  /* In the wide bar "Writing…" has the column to itself, in the middle. */
  .wide .stop:disabled {
    display: none;
  }

  /* The end sentences. */
  .end {
    flex: 0 0 auto;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: var(--surface-sunk);
  }
  .end svg {
    width: 18px;
    height: 18px;
    fill: none;
    stroke: var(--ink);
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .end.done svg {
    stroke: var(--accepted-solid);
  }
  .end.error svg {
    stroke: var(--error);
  }
  .said {
    flex: 1 1 auto;
    min-width: 0;
    font: 600 12.5px/16px var(--font);
  }
  /* Undo after a command's note: a quiet button in the pill's look; Ctrl+Shift+Z does the same from the keyboard (the window never takes focus). */
  .undo {
    flex: 0 0 auto;
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-pill);
    background: var(--surface-sunk);
    color: var(--ink);
    font: 600 12.5px/16px var(--font);
    cursor: pointer;
    transition: background-color var(--t-press) ease, transform var(--t-press) var(--ease-out);
  }
  .undo:hover {
    background: var(--line);
  }
  .undo:active {
    transform: scale(0.95);
  }
  .undo:focus-visible {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .bar:has(.end.done) {
    padding-right: var(--space-4);
  }
</style>
