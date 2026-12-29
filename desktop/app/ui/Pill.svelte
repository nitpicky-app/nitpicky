<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { emit, listen } from "@tauri-apps/api/event";
  import { prefersReducedMotion } from "svelte/motion";
  import "./extras";
  import { amber } from "./cardView";
  import { countLabel, selectedLabel, statsOf } from "./panelView";
  import { follow } from "./rewriteProgress";

  // The part of nitpicky_win::session::Update the pill uses. The Rust side shows the window while a field is checked and hides it
  // for no field, a skipped one or a pause; it also picks the pill's size (place::Size) by sizing the window, which the styles
  // below follow: full shows the count in words, compact a dot and the number, mini a small chip.
  type Update = { items: { kind?: string | null }[]; status: string | Record<string, unknown>; typing: boolean };

  // ponytail: an update sent before this page loaded is missed (the window is created at start, seconds before the first
  // one); ask Rust for the last update on load if a pill ever shows stale.
  // Like the extension's pill: fixes (red) and suggestions (amber: clarity, and the unsure ones the writer asked for) each have a dot and a number, a group with none hidden.
  let fixes = $state(0);
  let suggestions = $state(0);
  const count = $derived(fixes + suggestions);
  let checking = $state(false);
  // The extension's pill fades back while the writer types (900 ms after the last key: Rust's typing flag) and returns on hover
  // or while the panel is open.
  let typing = $state(false);
  let open = $state(false);
  function togglePanel() {
    open = !open;
    const requested = open;
    emit("pill-clicked").catch(() => { if (open === requested) open = !requested; });
  }
  // Selection mode (cards.rs `selection-state`): while text is selected a click opens the panel's selection view (Fix, Replace,
  // Copy, Rewrite and the extras that are on), as the check shortcut does. The extension's pill says the same ("selected").
  let selecting = $state(false);
  listen<string>("selection-state", ({ payload }) => {
    selecting = payload === "selected";
    wantWords();
  });
  // The Always show word and character count setting, or a selection (the extension's pill shows its count too): Rust gives the pill its wide window then
  // (place.rs Size::Wide), and the count of the selection (or of the text) shows after the numbers, read 0.5 s after the last update.
  const wideQuery = matchMedia("(min-width: 200px)");
  let wide = $state(wideQuery.matches);
  wideQuery.addEventListener("change", (e) => {
    wide = e.matches;
    wantWords();
  });
  let words = $state("");
  let wordsTimer: ReturnType<typeof setTimeout> | undefined;
  function wantWords() {
    clearTimeout(wordsTimer);
    if (!wide) return (words = "");
    wordsTimer = setTimeout(async () => {
      try {
        const t = await invoke<{ text: string | null; selection: string | null; inside: number }>("field_text_now");
        words = t.selection ? selectedLabel(t.selection, t.inside) : t.text ? countLabel(statsOf(t.text)) : "";
      } catch {
        words = "";
      }
    }, 500);
  }
  listen("panel-open", () => (open = true));
  listen("panel-back", () => (open = true));
  listen("panel-close", () => (open = false));
  void listen<Update>("update", ({ payload }) => {
    // A recheck sends 0 items until it answers: keep the count meanwhile.
    if (payload.status !== "Checking") {
      suggestions = payload.items.filter((i) => amber(i.kind)).length;
      fixes = payload.items.length - suggestions;
    }
    checking = payload.status === "Checking" || payload.status === "Careful";
    typing = payload.typing;
    wantWords();
  }).then(() => emit("pill-ready"));
  // A rewrite that runs on with its panel away: how far it is, in place of the count (a click brings the panel back).
  // 0: nothing written yet, so no number.
  let rewrite = $state<number | null>(null);
  $effect(() => follow((p) => (rewrite = p && (p.percent ?? 0))));
  const rewriting = $derived(rewrite !== null && !open);
  // The ring only for a check running over 400 ms: a quick check leaves the dot still.
  let spinning = $state(false);
  $effect(() => {
    if (!checking) {
      spinning = false;
      return;
    }
    const timer = setTimeout(() => (spinning = true), 400);
    return () => clearTimeout(timer);
  });
  // A shown number that changes pops in (the extension's pill, content.js: up from below, small to full size, --t-count), 0 to
  // a number included; only the very first count doesn't.
  let numbers = $state<Record<string, HTMLElement | undefined>>({});
  const before: Record<string, number | null> = { fixes: null, suggestions: null, total: null };
  $effect(() => {
    for (const [name, value] of [["fixes", fixes], ["suggestions", suggestions], ["total", count]] as const) {
      const was = before[name];
      before[name] = value;
      const el = numbers[name];
      if (was === null || value === 0 || value === was || !el || prefersReducedMotion.current) continue;
      const ms = parseFloat(getComputedStyle(el).getPropertyValue("--t-count"));
      el.animate([{ transform: "translateY(45%) scale(.7)", opacity: 0 }, { transform: "none", opacity: 1 }], { duration: ms, easing: "cubic-bezier(.34, 1.56, .64, 1)" });
    }
  });
  const label = $derived(rewriting ? `Rewriting${rewrite ? `, ${rewrite}% done` : ""}: opens the rewrite` : `${count} ${count === 1 ? "suggestion" : "suggestions"}${wide && words ? `, ${words}` : ""}${spinning ? ", checking" : ""}${selecting ? ", text selected: opens the selection" : ""}`);

  // Dictation : Rust grows the window by the mic's width (`pill-mic`, place.rs Size::*Mic) while Dictation is on and the pill is
  // hovered or focused, or dictating; the mic shows only then, so the quiet dot at rest stays a still dot. While dictating the pill is the wave and a stop
  // button (the words are in the bar above it).
  let mic = $state(false);
  listen<boolean>("pill-mic", ({ payload }) => (mic = payload));
  import { Microphone } from "./microphone.svelte";
  const microphone = new Microphone();
  const phase = $derived(microphone.phase);
  let level = $state(0);
  listen<{ state: string; level?: number; message?: string }>("dictation", ({ payload: e }) => {
    microphone.update(e.state, e.message);
    level = e.level ?? 0;
  });
  // In the chip (no room for a mic) the pill stays the count; the bar above it shows the dictation.
  const dictating = $derived(mic && phase !== "idle");
  // The pointer or the keyboard focus is on the pill (its window): Rust is told once per change.
  let pointer = false;
  let focused = false;
  let told = false;
  function hover() {
    const now = pointer || focused;
    if (now === told) return;
    told = now;
    invoke("pill_hover", { hovered: now }).catch(() => {});
  }
  $effect(() => {
    const root = document.documentElement;
    const on: [EventTarget, string, () => void][] = [
      [root, "mouseenter", () => (pointer = true)], [root, "mouseleave", () => (pointer = false)],
      [document, "focusin", () => (focused = true)], [document, "focusout", () => (focused = false)],
    ];
    const handlers = on.map(([target, name, f]) => {
      const h = () => { f(); hover(); };
      target.addEventListener(name, h);
      return () => target.removeEventListener(name, h);
    });
    return () => handlers.forEach((off) => off());
  });
  const WEIGHTS = [0.55, 0.85, 1, 0.8, 0.5];
  const micLabel = $derived(phase === "starting" ? "Starting dictation" : phase === "listening" ? "Stop dictation" : phase === "writing" ? "Writing" : "Dictate");
  function micClick() {
    microphone.toggle();
  }
</script>

<div class="pill" class:typing class:selecting class:withmic={mic} class:open class:dictating class:rewriting>
 {#if dictating}
  <span class="wave" class:starting={phase === "starting"} aria-hidden="true">
    {#each WEIGHTS as w}<i style:height={prefersReducedMotion.current ? "8px" : `${4 + Math.round(level * 10 * w)}px`}></i>{/each}
  </span>
 {:else}
<button class="main" aria-label={label} aria-expanded={open} onclick={togglePanel}>
  <!-- The window's width picks one (the media queries below): the extension's counted pill, the compact one, or the mini chip. -->
  {#if rewriting}
    <span class="rewrite"><span class="long">Rewriting{rewrite ? "… " : ""}</span>{rewrite ? `${rewrite}%` : "…"}</span>
  {:else if count === 0}
    <span class="mark" class:spinning></span>
  {:else}
    <span class="counts">
      {#if fixes}<span class="group"><i class="fix"></i><b bind:this={numbers.fixes}>{fixes}</b></span>{/if}
      {#if suggestions}<span class="group"><i class="suggestion"></i><b bind:this={numbers.suggestions}>{suggestions}</b></span>{/if}
    </span>
    <span class="total"><i class={fixes ? "fix" : "suggestion"}></i><b bind:this={numbers.total}>{count}</b></span>
  {/if}
  {#if wide && words && !rewriting}<span class="words">{words}</span>{/if}
</button>
 {/if}
 {#if mic}
  <button class="mic" class:listening={phase === "listening"} aria-label={micLabel} title={microphone.error || micLabel} disabled={phase === "starting" || phase === "writing"} onclick={micClick}>
    {#if microphone.error}<b>!</b>
    {:else if phase === "listening"}<svg viewBox="0 0 20 20"><rect x="5" y="5" width="10" height="10" rx="2" /></svg>
    {:else if phase === "writing"}<svg viewBox="0 0 20 20"><path d="M4 16l1-3.5 8-8 2.5 2.5-8 8z" /></svg>
    {:else}<svg viewBox="0 0 20 20"><rect x="7.5" y="3" width="5" height="9" rx="2.5" /><path d="M4.5 9.5a5.5 5.5 0 0 0 11 0M10 15v2.5" /></svg>{/if}
  </button>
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
    container-type: inline-size;
  }
  /* The extension's pill (content.js .pill): 30 px tall, a pill shape, 13 px semibold, a 1 px line, the card's shadow. The window is a
     little wider than the pill needs; the pill is centred in it, and the window is transparent. */
  .pill {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    box-sizing: border-box;
    min-height: 30px;
    max-width: 100%;
    margin: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-pill);
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 4px 12px -4px rgba(40, 30, 10, 0.5);
    font: 600 13px var(--font);
    transition: opacity 0.2s ease, background-color 0.15s ease, box-shadow 0.15s ease;
  }
  /* The count's part is a button of its own, so the mic beside it can be one too: no look of its own, the pill's. It carries the pill's padding and
     fills the pill's height, so the whole pill takes the click as it did before the mic (only the mic's own button is another target). */
  .main {
    display: flex;
    align-items: center;
    justify-content: center;
    align-self: stretch;
    gap: 7px;
    min-width: 0;
    padding: 3px 12px;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .pill.open { background: var(--surface-sunk); }
  .pill.withmic .main {
    padding-inline: 8px 0;
  }
  /* The mic: a 14 px icon in a 16 px button, fading in with the window's growth (--t-open). */
  .mic {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--muted);
    margin-right: 8px;
    cursor: pointer;
    animation: micin var(--t-open) var(--ease-out) both;
    transition: background-color 0.15s ease, color 0.15s ease;
  }
  .mic:hover:not(:disabled) {
    background: var(--surface-sunk);
    color: var(--ink);
  }
  .mic:disabled {
    cursor: default;
  }
  .mic svg {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .mic.listening {
    color: var(--error);
  }
  .mic.listening svg {
    fill: currentColor;
  }
  @keyframes micin {
    from {
      opacity: 0;
      transform: scale(0.7);
    }
  }
  /* Dictating: five bars following the level (80 ms to follow), a still dot under reduced motion. */
  .wave {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    height: 16px;
    margin-left: 8px;
  }
  .wave.starting { animation: mic-start var(--t-sweep) ease-in-out infinite alternate; }
  @keyframes mic-start { from { opacity: .4; transform: scaleY(.6); } to { opacity: 1; transform: scaleY(1.5); } }
  .wave i {
    width: 3px;
    border-radius: 2px;
    background: var(--error);
    transition: height 80ms linear;
  }
  :global(#app) {
    display: flex;
  }
  .pill:hover {
    background: var(--surface-sunk);
    box-shadow: var(--shadow-card);
  }
  /* While the writer types (content.js .pill.typing); motion.css drops the fade under reduced motion, the state still shows. */
  .pill.typing:not(:hover):not(:focus-within):not(.open):not(.dictating):not(.rewriting) {
    opacity: 0.4;
  }
  /* Text is selected: the pill's rim takes the accent (the extension's pill gets its .selecting class the same way). */
  .pill.selecting {
    border-color: var(--suggestion);
  }
  .counts,
  .total {
    display: none;
  }
  .counts {
    gap: 9px;
    font-variant-numeric: tabular-nums;
  }
  .group,
  .total {
    align-items: center;
    gap: 5px;
    font-variant-numeric: tabular-nums;
  }
  .group {
    display: inline-flex;
  }
  i {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  i.fix {
    background: var(--error);
  }
  i.suggestion {
    background: var(--suggestion);
  }
  b {
    display: inline-block;
    font-weight: 700;
  }
  /* Full (96 CSS px wide): a dot and a number for the fixes, and for the suggestions. */
  @media (min-width: 80px) {
    .counts {
      display: inline-flex;
    }
  }
  /* Compact (62 wide): one number for both. */
  @media (max-width: 79px) {
    .total {
      display: inline-flex;
    }
  }
  /* Wide (300 wide, the word count setting): the count after the numbers. */
  .words {
    padding-left: 7px;
    border-left: 1px solid var(--line);
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* A rewrite's progress: the number alone, with the word where there is room (the wide pill). */
  .rewrite {
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  @container (max-width: 199px) {
    .long {
      display: none;
    }
  }
  /* Two digits and the % just fit the chip. */
  @container (max-width: 36px) {
    .pill.rewriting .main {
      padding-inline: 1px;
      font-size: var(--text-xs);
    }
  }
  /* Mini (28 x 20): a chip with the number alone, or the dot at 0. */
  @media (max-width: 36px) {
    .pill {
      min-height: 0;
      font-size: var(--text-xs);
    }
    .main {
      padding: 3px 9px;
    }
    .total i {
      display: none;
    }
    .mark:not(:only-child) {
      display: none;
    }
  }
  .mark {
    width: 8px;
    height: 8px;
    box-sizing: border-box;
    border-radius: 50%;
    background: var(--suggestion);
  }
  /* While a check runs (past 400 ms), the dot becomes a small spinning ring. */
  .mark.spinning {
    width: 10px;
    height: 10px;
    background: none;
    border: 2px solid var(--line);
    border-top-color: var(--suggestion);
    /* Under reduced motion, motion.css stops both: a still ring. */
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
