<script lang="ts">
  import { prefersReducedMotion } from "svelte/motion";
  import { slide } from "svelte/transition";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import AppsList from "./AppsList.svelte";
  import { glide } from "./Item.svelte";
  import { boxRows, checkAgain, type Box } from "./boxes";
  import { recordShortcut } from "./shortcuts";

  // The setup's step 3: the apps list (AppsList.svelte), the boxes turned off and the three shortcuts. The popup has these in Settings, Apps,
  // Boxes and Keyboard. `save` is the page's (only the fields changed, through save_settings); a disabled fieldset around this turns it off while a save runs.
  type Keys = "check_shortcut" | "pause_shortcut" | "accept_shortcut";
  let { s, recent, save }: {
    s: { never: string[]; apps_on: string[]; boxes: Box[]; check_new_apps: boolean; check_shortcut: string; pause_shortcut: string; accept_shortcut: string };
    recent: string | null;
    save: (change: { never?: string[]; apps_on?: string[]; boxes?: Box[]; check_new_apps?: boolean } & Partial<Record<Keys, string>>) => void;
  } = $props();

  const SHORTCUTS = [["check_shortcut", "Check the selection"], ["pause_shortcut", "Pause and resume"], ["accept_shortcut", "Accept the suggestion at your cursor"]] as const;
  const motion = $derived(prefersReducedMotion.current ? 0 : 220);

  function record(e: KeyboardEvent, key: Keys) {
    const keys = recordShortcut(e);
    if (keys && keys !== s[key]) save({ [key]: keys });
  }
</script>

<h2>Apps</h2>
<AppsList {s} {recent} {save} />

{#if (s.boxes ?? []).length}
<h2>Boxes turned off</h2>
<div class="group list">
  <ul>
    {#each boxRows(s.boxes ?? []) as { app, what, box } (`${app} ${what}`)}
      <li transition:slide={{ duration: motion, easing: glide }}>
        <span>{app}, {what}</span>
        <Button kind="quiet" onclick={() => save({ boxes: checkAgain(s.boxes, box) })}>Check again</Button>
      </li>
    {/each}
  </ul>
</div>
{/if}

<h2>Shortcuts</h2>
<div class="group">
  {#each SHORTCUTS as [key, label]}
    <label class="row"><span>{label}</span><input class="keys" readonly value={s[key]} onkeydown={(e) => record(e, key)} aria-describedby="keys-hint" /></label>
  {/each}
</div>
<p class="hint" id="keys-hint">Click a shortcut, then press the new keys. Each needs Ctrl, Alt or the Windows key.</p>

<style>
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  h2 {
    margin: var(--space-6) 0 var(--space-3);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  p {
    margin: 0;
  }
  .hint {
    margin: var(--space-2) 0 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding-block: var(--space-3);
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-2);
    min-height: 36px;
  }
  li span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 44px;
    padding-block: var(--space-3);
  }
  .row + .row {
    border-top: 1px solid var(--line);
  }
  .keys {
    width: 170px;
    font: inherit;
    padding: var(--space-1-5) var(--space-2);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
    text-align: center;
    font-weight: 700;
    cursor: pointer;
    caret-color: transparent;
    transition: border-color 0.15s;
  }
  .keys:focus {
    border-color: var(--ink);
  }
</style>
