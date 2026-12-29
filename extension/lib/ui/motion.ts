// The popup's view changes (both apps): the same easing and short durations as styles/motion.css, as Svelte transitions. Under reduced motion every
// duration is 0, so a change still shows, instantly.
import { prefersReducedMotion } from "svelte/motion";
import type { TransitionConfig } from "svelte/transition";

// A CSS cubic-bezier as an easing function (Svelte transitions take a function): x(s) = t solved by bisection.
function bezier(x1: number, y1: number, x2: number, y2: number) {
  const at = (a: number, b: number, s: number) => 3 * a * s * (1 - s) ** 2 + 3 * b * s * s * (1 - s) + s ** 3;
  return (t: number) => {
    let [lo, hi] = [0, 1];
    for (let i = 0; i < 24; i++) [lo, hi] = at(x1, x2, (lo + hi) / 2) < t ? [(lo + hi) / 2, hi] : [lo, (lo + hi) / 2];
    return at(y1, y2, (lo + hi) / 2);
  };
}
// The extension's glide (content.js morphCard: 220 ms, cubic-bezier(.2, .9, .3, 1)), motion.css's --ease-out.
export const glide = bezier(0.2, 0.9, 0.3, 1);
export const ms = (n: number) => (prefersReducedMotion.current ? 0 : n);

// How a view arrives and leaves: "push" (a page opened: it slides in from the right, what was there steps left), "pop" (Back: the page slides out to
// the right, what was under it steps back in), "fade" (a view replacing another in place), "tab-next" and "tab-back" (the tabs: a shorter slide).
export type Dir = "push" | "pop" | "fade" | "tab-next" | "tab-back";
const FAR: Record<Dir, number> = { push: 28, pop: 28, fade: 0, "tab-next": 14, "tab-back": 14 };

// For `in:view` and `out:view`, the two sit in one grid cell while they cross. `params` may be a function, so it reads the direction when it starts.
export function view(node: Element, { dir = "fade" }: { dir?: Dir } = {}, { direction }: { direction: "in" | "out" | "both" }): TransitionConfig {
  const entering = direction !== "out", far = FAR[dir], forward = dir === "push" || dir === "tab-next";
  // In: from the right when going forward, a little from the left when going back. Out: a little to the left going forward, all the way right going back.
  const x = entering ? (forward ? far : -far / 2) : forward ? -far / 2 : far;
  return { duration: ms(dir === "fade" ? 150 : 200), easing: glide, css: (t, u) => `opacity: ${entering ? t : Math.max(0, (t - 0.4) / 0.6)}; transform: translateX(${u * x}px);` };  // leaving, it is gone by 60% of the way: the two never read as one mess
}

// A row or note appearing or going: its height and opacity change together, so what is under it moves smoothly (Svelte's slide, with a real fade).
export function fold(node: Element, { duration = 220 }: { duration?: number } = {}): TransitionConfig {
  const style = getComputedStyle(node);
  const h = parseFloat(style.height), pt = parseFloat(style.paddingTop), pb = parseFloat(style.paddingBottom), mt = parseFloat(style.marginTop), mb = parseFloat(style.marginBottom);
  return {
    duration: ms(duration), easing: glide,
    css: (t) => `overflow: hidden; opacity: ${t}; height: ${t * h}px; padding-top: ${t * pt}px; padding-bottom: ${t * pb}px; margin-top: ${t * mt}px; margin-bottom: ${t * mb}px;`,
  };
}
