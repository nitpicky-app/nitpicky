<script lang="ts">
  import { onMount } from "svelte";
  import type { Info } from "../../lib/speed";
  import type { Desk } from "../../lib/models";
  import { cardPer10s, loadInfo } from "../../lib/machine";
  import { speechFilesIn } from "../../lib/model-files";
  import Toggle from "../../lib/ui/Toggle.svelte";
  import { fold } from "../../lib/ui/motion";
  // Dictation (the Tools tab): the on switch, how much to clean up, how live words show, the speech model and the microphone. Saved as one key,
  // `dictation`, in the shape NitpickyDictationRoute.normalize reads. With the desktop app's own dictation on, it provides the model and the list hides.
  let { stored, desk, save }: {
    stored: Record<string, any>; desk: Desk; save: (values: Record<string, unknown>) => void;
  } = $props();
  const route = (globalThis as any).NitpickyDictationRoute, words = (globalThis as any).NitpickyStrings.dictation;
  const s = $derived(route.normalize(stored.dictation));
  const change = (patch: Record<string, unknown>) => save({ dictation: { ...s, ...patch } });
  const onDesk = $derived(!!desk.present && desk.dictation?.on === true && !!desk.dictation.model);
  const LEVEL_NOTES: Record<string, string> = { a: "Your words with the speech model's own punctuation.", b: "Takes out ums and repeats, and applies a correction you make as you talk." };
  const FIX_NOTES: Record<string, string> = { auto: "Spelling, punctuation and grammar are corrected before your words arrive.", suggest: "Mistakes are underlined for you to accept or skip. Needs checking to be on." };
  const LIVE_NOTES: Record<string, string> = { bar: "The pill shows them as you talk.", type: "They are typed into the box as you talk, then tidied when you stop." };

  let info = $state<Info | null>(null), added = $state<Record<string, boolean>>({}), mics = $state<{ id: string; label: string }[]>([]);
  onMount(async () => {
    info = await loadInfo();
    for (const m of route.MODELS) added[m.id] = await speechFilesIn(m.id).then((have) => m.files.every((f: string) => have.some((h) => h.name === f)), () => false);
    // Labels appear only once the microphone has been allowed (the setup page asks); until then there is just the default.
    const devices = await navigator.mediaDevices?.enumerateDevices?.().catch(() => []) ?? [];
    mics = devices.filter((d) => d.kind === "audioinput" && d.deviceId && d.deviceId !== "default" && d.label).map((d) => ({ id: d.deviceId, label: d.label }));
  });
  const size = (mb: number) => (mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb} MB`);
</script>

<section class="dictation" id="dictation-section" aria-label="Dictation">
  <div class="group">
    <Toggle id="dictationOn" label={words.label} checked={s.on} onchange={(v) => change({ on: v })}>Click the mic beside a text box, speak, and your words are typed in. It listens only while you do.</Toggle>
  </div>
  {#if s.on}
    <div class="group opts">
      <div class="set" role="radiogroup" aria-label="Clean-up">
        <p class="title">Clean-up</p>
        {#each ["b", "a"] as level}
          <label class="choice">
            <input class="radio" type="radio" name="dictation-level" id="dictation-level-{level}" value={level} checked={s.level === level} onchange={() => change({ level })} />
            <span>{words.levels[level]}<small>{LEVEL_NOTES[level]}</small></span>
          </label>
        {/each}
      </div>
      {#if s.level === "b"}
        <div class="set" role="radiogroup" aria-label={words.fixes.label} transition:fold>
          <p class="title">{words.fixes.label}</p>
          {#each ["auto", "suggest"] as fixes}
            <label class="choice">
              <input class="radio" type="radio" name="dictation-fixes" id="dictation-fixes-{fixes}" value={fixes} checked={s.fixes === fixes} onchange={() => change({ fixes })} />
              <span>{words.fixes[fixes]}<small>{FIX_NOTES[fixes]}</small></span>
            </label>
          {/each}
        </div>
      {/if}
      <div class="set" role="radiogroup" aria-label="Show my words as I speak">
        <p class="title">Show my words as I speak</p>
        {#each ["bar", "type"] as live}
          <label class="choice">
            <input class="radio" type="radio" name="dictation-live" id="dictation-live-{live}" value={live} checked={s.live === live} onchange={() => change({ live })} />
            <span>{words.live[live]}<small>{LIVE_NOTES[live]}</small></span>
          </label>
        {/each}
      </div>
      <label class="row"><span>{words.layout.label}<small>Greeting and sign-off on their own lines. Automatic is for Gmail, Outlook and other mail sites.</small></span>
        <select id="dictation-layout" aria-label={words.layout.label} value={s.layout} onchange={(e) => change({ layout: e.currentTarget.value })}>
          {#each ["auto", "always", "off"] as choice}<option value={choice}>{words.layout[choice]}</option>{/each}
        </select></label>
      <label class="row"><span>Microphone</span>
        <select id="dictation-mic" aria-label="Microphone" value={s.mic} onchange={(e) => change({ mic: e.currentTarget.value })}>
          <option value="default">Default</option>
          {#each mics as m}<option value={m.id}>{m.label}</option>{/each}
        </select></label>
    </div>
    {#if onDesk}
      <p class="using" id="dictation-desk">{words.usingDesktop.replace("{model}", desk.dictation?.model ?? "")}</p>
    {:else}
      <div class="models" role="radiogroup" aria-label="Speech model">
        {#each route.MODELS as m (m.id)}
          <div class="model-card" data-model={m.id}>
            <p class="name"><b>{m.name}</b><span class="tag">{m.roleLabel}</span></p>
            <div class="cost">
              <div><b>{size(m.downloadMb)}</b><small>download</small></div>
              <div><b>{m.memoryGb} GB</b><small>memory when used</small></div>
              <div><b>{m.werClean}%</b><small>word errors</small></div>
            </div>
            {#if cardPer10s(m.secondsPer10s, info)}<p class="here">{cardPer10s(m.secondsPer10s, info)}</p>{/if}
            {#if added[m.id]}<p class="ok">Added.</p>
            {:else}<p class="note">Not added. <a href="setup.html#dictation" target="_blank">Add it on the setup page</a>.</p>{/if}
          </div>
        {/each}
      </div>
    {/if}
  {/if}
  <p class="privacy">{words.privacy}</p>
</section>

<style>
  .dictation { margin-bottom: var(--space-4); }
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); margin-bottom: var(--space-4); }
  .opts { padding: var(--space-3) var(--space-4-5); }
  .set + .set, .set + .row, .row + .row { margin-top: var(--space-2); border-top: 1px solid var(--line); padding-top: var(--space-2); }
  .title { margin: 0 0 var(--space-2); font-size: var(--text-sm); font-weight: 700; }
  .choice { display: flex; gap: var(--space-2); align-items: center; padding: var(--space-3) 0; cursor: pointer; }
  .choice span { display: flex; flex-direction: column; gap: var(--space-1); }
  .choice small { color: var(--muted); font-size: var(--text-sm); line-height: 1.35; }
  .row { display: flex; justify-content: space-between; align-items: center; gap: var(--space-3); font-size: var(--text-sm); font-weight: 700; }
  .row span { display: flex; flex-direction: column; gap: var(--space-1); }
  .row small { color: var(--muted); font-weight: 400; line-height: 1.35; }
  select { flex: 1; max-width: 190px; font: inherit; font-weight: 400; padding: var(--space-1-5); border-radius: 8px; border: 1px solid var(--line); background: var(--page); color: var(--ink); }
  .using { margin: 0 0 var(--space-3); padding: var(--space-4-5); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); font-size: var(--text-sm); font-weight: 700; }
  .models { display: grid; gap: var(--space-2); margin-bottom: var(--space-4); }
  .model-card { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-4-5); }
  .name { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: 0; }
  .name b { font-size: 15px; }
  .tag { font-size: var(--text-xs); font-weight: 700; padding: calc(var(--space-1) / 4) var(--space-2); border-radius: var(--radius-pill); background: var(--teal); color: var(--on-accent); white-space: nowrap; }
  .cost { display: grid; grid-template-columns: repeat(3, 1fr); gap: var(--space-1-5); margin: var(--space-2) 0 0; text-align: center; }
  .cost div { background: var(--surface-sunk); border-radius: 9px; padding: var(--space-1-5) var(--space-1); }
  .cost b { display: block; font-size: 13px; font-variant-numeric: tabular-nums; white-space: nowrap; } .cost small { font-size: 11px; color: var(--muted); }
  .here, .note, .ok { margin: var(--space-2) 0 0; font-size: var(--text-xs); color: var(--muted); }
  .ok { color: var(--accepted-solid); font-weight: 700; }
  .note a { color: var(--ink); font-weight: 700; }
  .privacy { margin: 0; font-size: var(--text-xs); color: var(--muted); }
</style>
