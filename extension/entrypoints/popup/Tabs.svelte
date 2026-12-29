<script lang="ts" module>
  // The popup's three screens: this page, the extra tools, the settings.
  export const TABS: [string, string, string][] = [["home", "Home", "gauge"], ["tools", "Tools", "wand-sparkles"], ["settings", "Settings", "sliders-horizontal"]];
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { icon } from "../../lib/ui/icon";
  // The bottom bar: icon above name, an ink line glides above the chosen one; arrow keys move between them and wrap at the ends.
  let { current, alert = false, onchange }: { current: string; alert?: boolean; onchange: (name: string) => void } = $props();
  let bar: HTMLElement, line: HTMLElement;
  async function place() {
    await tick();
    const tab = bar?.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!tab || !line) return;
    line.style.width = `${tab.offsetWidth - 24}px`;
    line.style.transform = `translateX(${tab.offsetLeft + 12}px)`;
  }
  $effect(() => { current; place(); });
  $effect(() => { document.fonts?.ready.then(place); });
  function key(event: KeyboardEvent) {
    if (!["ArrowLeft", "ArrowRight"].includes(event.key)) return;
    event.preventDefault();
    const at = TABS.findIndex(([n]) => n === current);
    const next = TABS[(at + (event.key === "ArrowRight" ? 1 : TABS.length - 1)) % TABS.length]![0];
    onchange(next);
    tick().then(() => bar.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus());
  }
</script>

<nav class="bar" aria-label="Screens">
  <div class="items" role="tablist" aria-label="Screens" bind:this={bar} onkeydown={key} tabindex="-1">
    {#each TABS as [name, label, glyph]}
      <button class="tab" class:alert={alert && name === "settings"} role="tab" type="button" data-tab={name} id="tab-{name}" aria-controls="panel-{name}"
        aria-selected={current === name} tabindex={current === name ? 0 : -1} title={alert && name === "settings" ? "No model yet" : ""} onclick={() => onchange(name)}>
        <span class="glyph" use:icon={glyph}></span>{label}</button>
    {/each}
    <span class="tab-line" id="tab-line" bind:this={line}></span>
  </div>
</nav>

<style>
  .bar { flex: none; border-top: 1px solid var(--line); background: var(--surface); }
  .items { position: relative; display: flex; outline: none; }
  .tab { position: relative; flex: 1 1 0; display: flex; flex-direction: column; align-items: center; gap: 2px; padding: 8px 0 7px; background: transparent; color: var(--muted); border: 0; font: inherit; font-size: 11.5px; font-weight: 700; cursor: pointer; transition: color .15s ease; }
  .glyph { display: inline-flex; transition: transform var(--t-press) var(--ease-out); }
  .tab :global(svg) { width: 18px; height: 18px; }
  .tab:hover, .tab[aria-selected="true"] { color: var(--ink); }
  .tab:active .glyph { transform: translateY(1px) scale(.94); }
  .tab:focus-visible { outline: 2px solid var(--ink); outline-offset: -3px; border-radius: 8px; }
  .tab.alert::after { content: ""; position: absolute; top: 7px; left: calc(50% + 8px); width: 6px; height: 6px; border-radius: 50%; background: var(--error); }
  .tab-line { position: absolute; left: 0; top: -1px; width: 0; height: 2.5px; background: var(--ink); border-radius: 2px; transition: transform var(--t-tab) var(--ease-out), width var(--t-tab) var(--ease-out); }
</style>
