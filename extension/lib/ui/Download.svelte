<script lang="ts">
  import Button from "./Button.svelte";
  // A Download button in either app: it shows how far it is, with Cancel beside it. `start` does the work: it reports percent and stops when the
  // signal says so. What went wrong goes to `note`, which the page shows; `failed` is false for a cancel.
  let { label = "Download", kind = "outline", disabled = false, busy = $bindable(false), note = $bindable(""), failed = $bindable(false), start }: {
    label?: string; kind?: "primary" | "outline"; disabled?: boolean; busy?: boolean; note?: string; failed?: boolean;
    start: (progress: (percent: number) => void, signal: AbortSignal) => Promise<void>;
  } = $props();
  let percent = $state<number | null>(null), stop = $state<AbortController | null>(null), stopping = $state(false);
  async function go() {
    if (percent !== null) return;
    percent = 0; busy = true; note = ""; failed = false; stopping = false;
    stop = new AbortController();
    try { await start((p) => { percent = p; }, stop.signal); }
    catch (e) { note = e instanceof Error ? e.message : String(e); failed = !stop.signal.aborted; }
    finally { percent = null; busy = false; }
  }
</script>

<Button {kind} disabled={disabled || percent !== null} activity={percent === null ? undefined : percent ? "working" : "loading"} onclick={go}>{percent === null ? label : percent >= 100 ? "Checking…" : percent ? `Downloading… ${percent}%` : "Downloading…"}</Button>
{#if percent !== null}<Button kind="quiet" disabled={stopping} onclick={() => { stopping = true; stop?.abort(); }}>{stopping ? "Cancelling…" : "Cancel"}</Button>{/if}
