<script lang="ts">
  import { fade } from "svelte/transition";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import { appLabel, appRows, appsToText, newAppIsOn, removeApp, setApp } from "./apps";

  // The apps list: "Check new apps by default" and the apps turned on or off, searchable, with Add (the last app Nitpicky checked), Remove and
  // Export. In the popup's Apps page and the setup's step 3. `save` is the page's (only the fields changed, through save_settings).
  let { s, recent, save }: {
    s: { never: string[]; apps_on: string[]; check_new_apps: boolean };
    recent: string | null;
    save: (change: { never?: string[]; apps_on?: string[]; check_new_apps?: boolean }) => void;
  } = $props();

  let query = $state("");
  const rows = $derived(appRows(s, query));
  const canAdd = $derived(!!recent && ![...s.never, ...s.apps_on].includes(recent));
  const fadeMs = $derived(ms(150));

  let exporting = $state(false);
  function exportFile() {
    exporting = true;
    setTimeout(() => (exporting = false), 1500);
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([appsToText(appRows(s))], { type: "text/plain" }));
    link.download = "nitpicky-apps.txt";
    link.click();
    URL.revokeObjectURL(link.href);
  }
</script>

<div class="group">
  <label class="row"><span>Check new apps by default</span><input class="switch" type="checkbox" id="new-apps" checked={s.check_new_apps} onchange={(e) => save({ check_new_apps: e.currentTarget.checked })} /></label>
</div>
<p class="hint">{s.check_new_apps ? "Nitpicky checks every app except the ones you turn off below." : "Nitpicky only checks the apps you turn on below."}</p>
<input class="search" type="search" placeholder="Search" aria-label="Search apps" bind:value={query} spellcheck="false" />
<div class="group list">
  <ul>
    {#each rows as { app, on } (app)}
      <li transition:fold>
        <span title={app}>{appLabel(app)}</span>
        <input class="switch" type="checkbox" aria-label="Check {appLabel(app)}" checked={on} onchange={(e) => save(setApp(s, app, e.currentTarget.checked))} />
        <button type="button" class="remove" aria-label="Remove {appLabel(app)}" onclick={() => save(removeApp(s, app))}><Icon name="x" size={16} /></button>
      </li>
    {/each}
  </ul>
  {#if !rows.length}<p class="empty" in:fade={{ duration: fadeMs }}>{query ? "Nothing matches." : "No apps yet. Browsers, terminals and code editors are never checked anyway."}</p>{/if}
  <div class="add">
    {#if canAdd}<span class="add-one" transition:fold><Button kind="quiet" onclick={() => save(setApp(s, recent!, newAppIsOn(s)))}>Add {appLabel(recent)}</Button></span>{/if}
    <Button kind="quiet" onclick={exportFile} disabled={exporting || !appRows(s).length}>{exporting ? "Exporting…" : "Export"}</Button>
  </div>
</div>
<p class="hint">{recent ? `${appLabel(recent)} is the last app Nitpicky checked.` : "Click into a text box in the app, then come back here to add it."}</p>

<style>
  .add-one {
    display: inline-flex;
  }
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  p {
    margin: 0;
  }
  .hint,
  .empty {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .hint {
    margin: var(--space-2) 0 0;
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
  .search {
    width: 100%;
    box-sizing: border-box;
    margin: var(--space-2) 0;
    font: inherit;
    padding: var(--space-1-5) var(--space-3);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
  }
  li span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .remove {
    flex: none;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: var(--radius-button);
    display: grid;
    place-items: center;
    background: none;
    color: var(--muted);
    cursor: pointer;
    transition: background-color 0.15s;
  }
  .remove:hover:not(:disabled) {
    background: var(--surface-sunk);
    color: var(--ink);
  }
  .empty {
    padding: var(--space-3) 0;
  }
  .add {
    display: flex;
    gap: var(--space-1);
    margin: var(--space-1) 0 var(--space-1) -8px;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 44px;
    padding-block: var(--space-3);
  }
</style>
