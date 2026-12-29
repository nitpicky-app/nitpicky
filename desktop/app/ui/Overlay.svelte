<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { amber } from "./cardView";

  // Rust's `underlines` event (windows.rs Overlay): each fix's rects in CSS pixels from this window's top-left, and the words an
  // Accept put in, to settle. The window is click-through and never focused: the page only draws. `kind` "clarity" or "maybe": amber dashed.
  type Seg = { x: number; y: number; w: number; h: number };
  type Mark = { original: string; replacement: string; kind: string | null; segs: Seg[] };
  type Shown = Mark & { key: number; delay: number; appear: boolean };

  // The extension's (content.js): new underlines draw in reading order, each 45 ms after the last (at most 8 steps); the green
  // settle under an accepted fix lasts 1.5 s.
  const STAGGER_MS = 45;
  const MAX_STAGGERED = 8;
  const FLASH_MS = 1500;
  // The wave of `.fix`, `w` px long: 7.5 px per wave, 3 px from crest to trough, about the middle of the 5 px line.
  const wave = (w: number) => "M0 2.5q1.875-3 3.75 0" + "t3.75 0".repeat(Math.max(0, Math.ceil(w / 3.75) - 1));
  let marks = $state<Shown[]>([]);
  let settle = $state<Seg[]>([]);
  let fresh = 0;
  let timer = 0;

  listen<{ marks: Mark[]; settle: Seg[] | null }>("underlines", ({ payload }) => {
    // Each recheck gives every fix a new id: one saying the same as a shown one (original and replacement) keeps its line, so
    // relocating or rechecking never restarts a draw (the extension's "only rebuild when something changed"); only new ones draw in.
    const shown = [...marks];
    let staggered = 0;
    marks = payload.marks.map((m) => {
      const same = shown.findIndex((s) => s.original === m.original && s.replacement === m.replacement);
      if (same < 0) return { ...m, key: fresh++, delay: Math.min(staggered++, MAX_STAGGERED) * STAGGER_MS, appear: true };
      const { key, delay, appear } = shown.splice(same, 1)[0];
      return { ...m, key, delay, appear };
    });
    if (payload.settle) {
      settle = payload.settle;
      clearTimeout(timer);
      timer = setTimeout(() => (settle = []), FLASH_MS);
    }
  });
</script>

<!-- Keyed: a second Accept within the 1.5 s settles afresh. -->
{#key settle}
  {#each settle as s}<div class="settle" style="left: {s.x}px; top: {s.y}px; width: {s.w}px; height: {s.h}px"></div>{/each}
{/key}
{#each marks as m (m.key)}
  <!-- Drawn in once: a line off screen and back (or between two updates) doesn't draw again. -->
  {#each m.segs as s}
    <svg
      class="line"
      class:appear={m.appear}
      style="left: {s.x}px; top: {s.y + s.h - 1}px; width: {s.w}px; animation-delay: {m.delay}ms"
      onanimationend={() => (m.appear = false)}
    >
      {#if amber(m.kind)}<path class="clarity" d="M0 1H{s.w}" />{:else}<path class="fix" d={wave(s.w)} />{/if}
    </svg>
  {/each}
{/each}

<style>
  :global(html, body) {
    margin: 0;
    height: 100%;
    background: transparent;
    overflow: hidden;
  }
  .line,
  .settle {
    position: fixed;
    pointer-events: none;
  }
  /* The extension's underlines (content.js .mirror .fix / .clarity: text-decoration wavy 1.5px red, dashed 2px amber), at the
     bottom of the words' line box where Chromium draws them under the text. In CSS pixels, so the same at any scale (Chromium's
     own at 150-200 %, measured): the wave centred 1.5 px under the box, 4 px dashes with 2 px gaps. Inline SVG: the page's CSP
     (default-src 'self') refuses a data: mask image. */
  .line {
    height: 5px;
  }
  .fix {
    fill: none;
    stroke: var(--error);
    stroke-width: 1.5;
  }
  .clarity {
    stroke: var(--suggestion);
    stroke-width: 2;
    stroke-dasharray: 4 2;
  }
  /* The extension's underline-draw (content.js .mirror .appear): masked in from the left. motion.css turns it off under
     reduced motion; the line still shows. */
  .line.appear {
    -webkit-mask: linear-gradient(#000 0 0) left / 100% 100% no-repeat;
    mask: linear-gradient(#000 0 0) left / 100% 100% no-repeat;
    animation: underline-draw 0.42s cubic-bezier(0.3, 0.7, 0.3, 1) backwards;
  }
  /* The extension's green settle (content.js .mirror .flash): translucent, on the words the Accept put in (their rects, inset
     to the letters by windows.rs flash_segments, as the extension's covers the new text's own box), fades in, goes after 1.5 s. */
  .settle {
    border-radius: 3px;
    background: var(--accepted);
    animation: settle-in 0.18s ease-out;
  }
  @keyframes underline-draw {
    from {
      -webkit-mask-size: 0% 100%;
      mask-size: 0% 100%;
    }
  }
  @keyframes settle-in {
    from {
      background-color: transparent;
    }
  }
</style>
