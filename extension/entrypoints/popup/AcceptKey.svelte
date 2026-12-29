<script lang="ts">
  import Button from "../../lib/ui/Button.svelte";
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  const tools = (globalThis as any).NitpickyTools;
  const current = $derived(tools.acceptKey(stored.acceptKey));
  let hint = $state("");
  // The field takes the keys pressed in it. Tab still moves on; Escape leaves it as it was. A combination without Ctrl, Alt or the Windows key is refused.
  function record(e: KeyboardEvent) {
    if (e.key === "Tab" && !(e.ctrlKey || e.altKey || e.metaKey)) return;
    e.preventDefault();
    if (e.key === "Escape") return (e.currentTarget as HTMLElement).blur();
    const keys = tools.keyFromEvent(e);
    if (!keys) return;
    if (tools.acceptKey(keys) !== keys) { hint = "Use Ctrl, Alt or the Windows key with it, so typing still works."; return; }
    hint = "";
    save({ acceptKey: keys });
  }
</script>

<div class="group">
  <label class="row"><span>Accept a suggestion<small>Applies the one at your cursor, or the next one.</small></span>
    <input id="acceptKey" class="key" readonly value={current} onkeydown={record} aria-label="Accept shortcut" /></label>
  {#if stored.acceptKey && current !== tools.ACCEPT_KEY}
    <div class="row"><Button kind="quiet" onclick={() => { hint = ""; save({ acceptKey: tools.ACCEPT_KEY }); }}>Reset to {tools.ACCEPT_KEY}</Button></div>
  {/if}
  {#if hint}<p class="hint" role="status">{hint}</p>{/if}
</div>

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .group > :global(* + *) { border-top: 1px solid var(--line); }
  .row { padding-block: var(--space-3); display: flex; justify-content: space-between; align-items: center; gap: var(--space-3); min-height: 48px; }
  .row span { display: flex; flex-direction: column; } .row small { color: var(--muted); font-size: var(--text-sm); }
  .key { width: 110px; text-align: center; font: inherit; padding: var(--space-1-5); border-radius: 8px; border: 1px solid var(--line); background: var(--page); color: var(--ink); }
  .hint { margin: 0; padding: var(--space-3) 0; color: var(--muted); font-size: var(--text-sm); }
</style>
