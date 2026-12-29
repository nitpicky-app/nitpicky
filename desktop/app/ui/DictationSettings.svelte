<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { fold } from "../../../extension/lib/ui/motion";
  import GpuSwitch from "./GpuSwitch.svelte";
  import type { Info } from "../../../extension/lib/speed";
  import { accuracyText, loadModels, ROLES, sizeText, speedText, type SpeechModel } from "./dictationModels";
  import { DICTATION, type Dictation, type Settings } from "./popupView";
  import { loadInfo } from "./speed";
  import { recordShortcut } from "./shortcuts";

  // Settings > Dictation: the switch (off until turned on: the microphone is used only then), how much the words are cleaned, where they show while
  // speaking, the speech models, the microphone and the shortcut. Every change is saved at once, as one `dictation` object (the app keeps it whole).
  let { s, busy, save, run }: { s: Settings; busy: boolean; save: (change: Partial<Settings>) => void; run: <T>(work: () => Promise<T>) => Promise<T> } = $props();
  const d = $derived<Dictation>({ ...DICTATION, ...(s.dictation ?? {}) });
  const set = (change: Partial<Dictation>) => save({ dictation: { ...d, ...change } });

  const LEVELS = [
    ["b", "Clean up, keep my words", "Takes out the ums and repeats, and applies a quick correction like “Tuesday, no, Wednesday”."],
    ["a", "Exactly as I said it", "Only what the speech model heard."],
  ] as const;
  const FIXES = [
    ["auto", "Fix them for me", "Spelling, punctuation and grammar are corrected before your words arrive."],
    ["suggest", "Show them as suggestions", "Mistakes are underlined for you to accept or skip. Needs checking to be on in the app you dictate into."],
  ] as const;
  const LIVE = [
    ["bar", "In the bar", "Your words show in the bar as you speak, and are typed when you let go."],
    ["type", "Type them into the app", "Words are typed as you speak, and tidied when you stop. Press the shortcut once to start and again to stop."],
  ] as const;

  let models = $state<SpeechModel[]>([]);
  let info = $state<Info | null>(null);
  let devices = $state<string[]>([]);
  let note = $state("");
  import { Microphone } from "./microphone.svelte";
  const mic = new Microphone();
  const trying = $derived(mic.phase === "listening");
  let removing = $state(""), cancelling = $state(false);
  // The model being downloaded and how far it is (the app's `dictation-download` events).
  let loading = $state<{ id: string; percent: number } | null>(null);
  onMount(() => {
    const off = listen<{ state: string; message?: string }>("dictation", ({ payload }) => mic.update(payload.state, payload.message));
    const progress = listen<{ id: string; percent: number }>("dictation-download", ({ payload }) => loading?.id === payload.id && (loading = payload));
    (async () => {
      [models, info, devices] = await Promise.all([loadModels(), loadInfo(), invoke<string[]>("dictation_devices").catch(() => [])]);
    })();
    return () => { mic.dispose(); void Promise.all([off, progress]).then((fs) => fs.forEach((f) => f())); };
  });

  const chosen = $derived(models.find((m) => m.id === d.model) ?? models.find((m) => m.role === "balanced") ?? models[0]);
  async function act(cmd: "dictation_model_get" | "dictation_model_remove", id: string) {
    note = "";
    if (loading || removing) return;
    if (cmd === "dictation_model_get") loading = { id, percent: 0 };
    else removing = id;
    try {
      await invoke(cmd, { id });
      models = await loadModels();
    } catch (e) {
      note = String(e);
    } finally {
      loading = null;
      removing = "";
      cancelling = false;
    }
  }
  async function cancel() {
    cancelling = true;
    try { await invoke("dictation_model_cancel"); }
    catch (e) { cancelling = false; note = String(e); }
  }
  function record(e: KeyboardEvent) {
    const keys = recordShortcut(e);
    if (keys && keys !== d.shortcut) set({ shortcut: keys });
  }
</script>

{#if d.on}
  <div class="more" transition:fold>
    <h3 aria-level="2">Clean-up</h3>
    <div class="group" role="radiogroup" aria-label="Clean-up">
      {#each LEVELS as [id, name, about] (id)}
        <label class="choice"><span><b>{name}</b><small>{about}</small></span>
          <input class="radio" type="radio" name="dictation-level" value={id} checked={d.level === id} disabled={busy} onchange={() => set({ level: id })} /></label>
      {/each}
    </div>

    {#if d.level === "b"}
      <div id="dictation-fixes" transition:fold>
        <h3 aria-level="2">Grammar fixes</h3>
        <div class="group" role="radiogroup" aria-label="Grammar fixes">
          {#each FIXES as [id, name, about] (id)}
            <label class="choice"><span><b>{name}</b><small>{about}</small></span>
              <input class="radio" type="radio" name="dictation-fixes" value={id} checked={d.fixes === id} disabled={busy} onchange={() => set({ fixes: id })} /></label>
          {/each}
        </div>
      </div>
    {/if}

    <h3 aria-level="2">Show my words as I speak</h3>
    <div class="group" role="radiogroup" aria-label="Show my words as I speak">
      {#each LIVE as [id, name, about] (id)}
        <label class="choice"><span><b>{name}</b><small>{about}</small></span>
          <input class="radio" type="radio" name="dictation-live" value={id} checked={d.live === id} disabled={busy} onchange={() => set({ live: id })} /></label>
      {/each}
    </div>

    <h3 aria-level="2">Speech model</h3>
    {#if models.length}
      <div class="group" role="radiogroup" aria-label="Speech model">
        {#each models as m (m.id)}
          <div class="model">
            <label class="choice"><span><b>{m.name}<i>{ROLES[m.role]}</i></b>
                <small>{sizeText(m.downloadMb)}{#if m.memoryGb} · {m.memoryGb} GB of memory when used{/if} · {accuracyText(m)}</small>
                <small class="speed">{speedText(m, info) ?? "Speed on this computer: not measured yet"}</small></span>
              <input class="radio" type="radio" name="dictation-model" value={m.id} checked={chosen?.id === m.id} disabled={busy} onchange={() => set({ model: m.id })} /></label>
            <button class="link-button" type="button" disabled={!!loading || !!removing} data-activity={removing === m.id || (loading?.id === m.id && loading.percent) ? "working" : loading?.id === m.id ? "loading" : undefined} onclick={() => act(m.installed ? "dictation_model_remove" : "dictation_model_get", m.id)}>{removing === m.id ? "Removing…" : loading?.id === m.id ? (loading.percent ? `Downloading… ${loading.percent}%` : "Downloading…") : m.installed ? "Remove" : "Download"}</button>
            {#if loading?.id === m.id}<button class="link-button" type="button" disabled={cancelling} onclick={cancel}>{cancelling ? "Cancelling…" : "Cancel"}</button>{/if}
          </div>
        {/each}
      </div>
      {#if note}<p class="hint" role="alert">{note}</p>{/if}
    {:else}
      <p class="hint">The speech models are not in this build yet.</p>
    {/if}

    <div class="group gpu-group"><GpuSwitch section="dictation" choice={s.dictationGpu} watch={chosen?.id ?? ""} {run} {save} /></div>

    <h3 aria-level="2">Microphone and keys</h3>
    <div class="group">
      <label class="keyrow"><span>Microphone</span>
        <select id="dictation-mic" value={d.mic} disabled={busy} onchange={(e) => set({ mic: e.currentTarget.value })}>
          <option value="default">Default</option>
          {#each devices as name (name)}<option value={name}>{name}</option>{/each}
        </select></label>
      <label class="keyrow"><span>Lay out emails<small>Greeting and sign-off on their own lines. Automatic is for Outlook, Thunderbird and other mail apps.</small></span>
        <select id="dictation-layout" aria-label="Lay out emails" value={d.layout} disabled={busy} onchange={(e) => set({ layout: e.currentTarget.value as Dictation["layout"] })}>
          <option value="auto">Automatic</option><option value="always">Always</option><option value="off">Off</option>
        </select></label>
      <label class="keyrow"><span>When I use the shortcut<small>{d.live === "type" ? "Press once to start and again to stop, with the words typed as you speak." : "Hold to talk, or press once to start and again to stop."}</small></span>
        <select id="dictation-mode" value={d.live === "type" ? "toggle" : d.mode} disabled={busy || d.live === "type"} onchange={(e) => set({ mode: e.currentTarget.value as Dictation["mode"] })}>
          <option value="hold">Hold to talk</option><option value="toggle">Press to start and stop</option>
        </select></label>
      <label class="keyrow"><span>Dictation shortcut</span><input class="keys" id="dictation-shortcut" readonly value={d.shortcut} onkeydown={record} aria-label="Dictation shortcut" /></label>
      <div class="keyrow"><span>Try it<small>Starts the microphone. Click again, or the stop button, to finish.</small></span>
        <button class="try" id="dictation-try" type="button" aria-pressed={trying} disabled={mic.phase === "starting" || mic.phase === "writing"}
          data-activity={mic.phase === "idle" ? undefined : mic.phase === "starting" ? "loading" : "working"}
          onclick={() => mic.toggle()}>{trying ? "Stop" : mic.phase === "starting" ? "Starting…" : mic.phase === "writing" ? "Writing…" : "Try it"}</button></div>
      {#if mic.error}<p role="alert">{mic.error}</p>{/if}
    </div>
  </div>
{/if}

<style>
  h3 {
    margin: var(--space-5) 0 var(--space-2);
    font-size: var(--text-sm);
    font-weight: 700;
    color: var(--muted);
  }
  .group {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  .gpu-group {
    margin-top: var(--space-2);
  }
  .group > :global(* + *) {
    border-top: 1px solid var(--line);
  }
  .choice,
  .keyrow {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 48px;
    padding: var(--space-3) 0;
  }
  .choice {
    cursor: pointer;
    flex: 1;
  }
  .choice span,
  .keyrow > span {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .choice small,
  .keyrow small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
    font-weight: 400;
  }
  .choice b {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
  }
  .choice i {
    white-space: nowrap;
    font-style: normal;
    font-size: var(--text-xs);
    font-weight: 700;
    padding: calc(var(--space-1) / 4) var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--teal);
    color: var(--on-accent);
  }
  .model {
    font-variant-numeric: tabular-nums;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .model .choice {
    flex: 1 1 22ch;
  }
  .link-button {
    padding: var(--space-2) 0;
    min-width: 9ch;
    text-align: right;
    border: 0;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: var(--text-sm);
    text-decoration: underline;
    cursor: pointer;
  }
  .hint {
    margin: var(--space-2) 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  select,
  .keys {
    font: inherit;
    font-size: var(--text-sm);
    color: var(--ink);
    background: var(--surface-sunk);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
    padding: var(--space-1-5) var(--space-2);
    max-width: 180px;
  }
  .keys {
    width: 150px;
    text-align: center;
  }
  .try {
    min-width: 72px;
    padding: var(--space-1-5) var(--space-4);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
    background: var(--surface-sunk);
    color: var(--ink);
    font: 600 var(--text-sm) var(--font);
    cursor: pointer;
    transition: background-color var(--t-press) ease;
  }
  .try:hover {
    background: var(--line);
  }
  .try[aria-pressed="true"] {
    background: var(--ink);
    color: var(--surface);
  }
</style>
