<script lang="ts">
  // The title bar of the setup window (Welcome.svelte): no system frame, the wordmark and a close button, as the installer's window has them
  // (desktop/setup). The bar drags the window (Windows' own move: snapping to an edge works; a double-click maximizes); Alt+F4 and Alt+Space
  // are Windows' own. Closing saves the settings if there is no file yet (main.rs).
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import Wordmark from "../../../extension/lib/ui/Wordmark.svelte";

  import SetupProgress from "../../../extension/lib/ui/SetupProgress.svelte";

  let { step }: { step: number } = $props();
  const win = getCurrentWindow();
  let closing = $state(false);
  function close() {
    closing = true;
    win.close().catch(() => (closing = false));
  }
</script>

<header data-tauri-drag-region>
  <span class="mark"><Wordmark width={84} /></span>
  {#if step}<SetupProgress {step} />{/if}
  <button type="button" class="close" aria-label="Close" title="Close" disabled={closing} data-activity={closing ? "loading" : undefined} onclick={close}>
    <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>
  </button>
</header>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 44px;
    padding: 0 8px 0 var(--space-4-5); /* the page under it starts here too */
    user-select: none;
  }
  /* Not a target: a press on it lands on the bar, which drags. */
  .mark {
    display: flex;
    pointer-events: none;
  }
  .close {
    display: grid;
    place-items: center;
    margin-left: 12px;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-button);
    background: transparent;
    color: var(--ink);
    cursor: pointer;
    transition: transform var(--t-press) var(--ease-out), background-color 0.15s;
  }
  /* motion.css's pending ring, on the icon rather than after it. */
  .close[data-activity]::after {
    position: absolute;
    inset: 0;
    margin: auto;
  }
  .close:hover {
    background: var(--surface-sunk);
  }
  .close:active {
    transform: scale(0.92);
  }
  svg {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
  }
</style>
