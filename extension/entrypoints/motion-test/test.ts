// motion-test.html?test: every keyframe class animates normally and not at all under reduced motion, and each
// shared component renders. Run by tests/run-page-tests.mjs, with and without --reduced-motion.
export function runMotionTest(): void {
  if (!location.search.includes("test")) return;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const results: string[] = [];
  const check = (name: string, ok: boolean, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
  setTimeout(async () => {
    for (const [cls, keyframe] of [["m-draw", "draw"], ["m-grow", "grow"], ["m-shrink", "shrink"], ["m-settle", "settle"], ["m-sweep", "sweep"]]) {
      const el = document.querySelector(`.${cls}`);
      const name = el ? getComputedStyle(el).animationName : "(missing)";
      check(`${cls} ${reduced ? "does not animate under reduced motion" : `animates (${keyframe})`}`, reduced ? name === "none" : name === keyframe, name);
    }
    const button = document.querySelector("button.primary");
    check("a primary button renders", !!button);
    check("its press transition is off under reduced motion", !button || (reduced ? getComputedStyle(button).transitionDuration.split(",").every((d) => parseFloat(d) === 0) : parseFloat(getComputedStyle(button).transitionDuration) > 0), button ? getComputedStyle(button).transitionDuration : "");
    check("a toggle renders", !!document.querySelector('.toggle input[type="checkbox"]'));
    const meters = [...document.querySelectorAll('[role="meter"]')];
    check("a meter renders, and one with no score says so", meters.length >= 1 && !!document.querySelector('.meter[role="img"][aria-label$=": not tested"]'), String(meters.length));
    const disclosure = document.querySelector<HTMLButtonElement>('button[aria-expanded]');
    check("a disclosure starts closed", disclosure?.getAttribute("aria-expanded") === "false");
    disclosure?.click();
    await new Promise((r) => setTimeout(r, 0));  // Svelte updates the DOM after the click's task
    check("and opens on click", disclosure?.getAttribute("aria-expanded") === "true");
    check("a count renders its value", document.querySelector(".count")?.getAttribute("data-value") === "7");
    const failed = results.filter((r) => r.startsWith("FAIL")).length;
    const pre = document.createElement("pre");
    pre.id = "results";
    pre.textContent = `${results.join("\n")}\nMOTIONTEST ${failed ? "FAILED" : "PASSED"}: ${results.length - failed}/${results.length}`;
    document.body.append(pre);
  }, 400);
}
