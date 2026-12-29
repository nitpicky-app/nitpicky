<script lang="ts">
  import { onMount } from "svelte";
  import { copySpeech, removeSpeech, speechFilesIn } from "../../lib/model-files";
  import catalog from "../../lib/dictation-models.json";
  import { downloadSpeech } from "../../lib/downloads";
  import Download from "../../lib/ui/Download.svelte";
  import { folderNote, MODELS_PUBLISHED } from "../../lib/release";
  import Button from "../../lib/ui/Button.svelte";
  import Toggle from "../../lib/ui/Toggle.svelte";
  // The Dictation step: turn it on, allow the microphone once, add the speech model (or use the desktop app's), and try it in a box.
  // The practice box is checked and dictated into by the same content script as any page, so what works here works there.
  let { deskDictation, mode = "settings", busy = $bindable(false), added = $bindable(false) }: {
    deskDictation?: string; mode?: "files" | "try" | "settings"; busy?: boolean; added?: boolean;
  } = $props();
  const route = (globalThis as any).NitpickyDictationRoute, words = (globalThis as any).NitpickyStrings.dictation;
  const model = route.MODELS[0];
  let on = $state(false), mic = $state<"unknown" | "allowed" | "asking" | "blocked">("unknown"), status = $state(""), failed = $state(false), input = $state<HTMLInputElement>();

  async function refresh() {
    added = await speechFilesIn(model.id).then((have) => model.files.every((f: string) => have.some((h) => h.name === f)), () => false);
  }
  onMount(async () => {
    on = route.normalize((await chrome.storage.local.get({ dictation: null })).dictation).on;
    await refresh();
    // Already allowed (an earlier visit): nothing to ask.
    const state = await navigator.permissions?.query({ name: "microphone" as PermissionName }).then((p) => p.state, () => "unknown");
    if (state === "granted") mic = "allowed";
  });
  async function turn(value: boolean) {
    on = value;
    try {
      const saved = route.normalize((await chrome.storage.local.get({ dictation: null })).dictation);
      await chrome.storage.local.set({ dictation: { ...saved, on: value } });
    } catch (e) {
      status = String(e);
      if (on === value) on = !value;
    }
  }
  // Asked once, here, on an extension page: the browser remembers the answer for the offscreen page that records. The stream is let go at once.
  async function remove() {
    busy = true;
    status = "Removing…";
    try {
      await removeSpeech(model.id);
      await refresh();
      status = "Removed.";
    } catch (e) {
      status = String(e);
    } finally {
      busy = false;
    }
  }
  async function allow() {
    if (mic === "allowed" || mic === "asking") return;
    mic = "asking";
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      stream.getTracks().forEach((t) => t.stop());
      mic = "allowed";
    } catch {
      mic = "blocked";
    }
  }
  async function fetchModel(progress: (percent: number) => void, signal: AbortSignal) {
    await downloadSpeech(catalog.find((m) => m.id === model.id && m.apps.includes("extension"))! as any, progress, signal);
    await refresh();
    status = "Added. Dictation can use it now.";
  }
  async function picked(files: FileList | null) {
    if (!files?.length) return;
    busy = true;
    failed = false;
    status = `Copying ${model.name}. Keep this tab open.`;
    try {
      await copySpeech(model.id, [...files], model.files);
      await refresh();
      const have = await speechFilesIn(model.id), missing = model.files.filter((n: string) => !have.some((f) => f.name === n));
      status = missing.length ? `Copied, but these files are still missing: ${missing.join(", ")}. Choose the folder that has them.` : "Added. Dictation can use it now.";
    } catch (error) {
      status = `Couldn't copy those files: ${(error as Error).message}`;
    } finally {
      busy = false;
    }
  }
</script>

<section class="dictation-step">
  {#if mode === "settings"}
  <h2 tabindex="-1">{words.label}</h2>
  <p class="intro">Speak instead of typing. Click the mic beside a text box, talk, and your words are typed in, without ums and with the punctuation put in.</p>
  <div class="rows"><Toggle id="dictation-on" label="Turn on {words.label}" checked={on} onchange={turn}>You can change this, and how much it cleans up, in the popup's Tools tab.</Toggle></div>

  {/if}
  {#if mode !== "files"}
  {#if mode === "settings"}<h3>The microphone</h3>{/if}
  <div class="row">
    <Button disabled={mic === "allowed" || mic === "asking"} activity={mic === "asking" ? "loading" : undefined} onclick={allow}>{mic === "allowed" ? "Microphone allowed" : mic === "asking" ? "Waiting for your answer…" : "Allow the microphone"}</Button>
    <span class="note" id="mic-note" role="status" class:quiet={mode === "try" && mic !== "blocked"}>{mic === "allowed" ? "Nitpicky listens only while you dictate." : mic === "blocked" ? "The browser blocked it. Allow the microphone for Nitpicky in the browser's site settings, then try again." : "The browser asks once. Nitpicky listens only while you dictate."}</span>
    {#if mic === "blocked"}<Button kind="quiet" onclick={() => { mic = "unknown"; }}>Try again</Button>{/if}
  </div>

  {/if}

  {#if mode !== "try"}
  {#if mode === "settings"}<h3>The speech model</h3>{/if}
  {#if deskDictation}
    <p class="intro" id="dictation-desk">{words.usingDesktop.replace("{model}", deskDictation)}</p>
  {:else}
    {#if mode === "settings"}<p class="intro"><b>{model.name}</b> · {model.downloadMb} MB · {model.licence}.</p>{/if}
    {#if mode === "settings"}<p class="intro">{added ? "It is added." : folderNote()}</p>{/if}
    <div class="row">
      {#if MODELS_PUBLISHED && !added}<Download label="Download {model.name}" kind="primary" bind:busy bind:note={status} bind:failed start={fetchModel} disabled={busy} />{/if}
      <input type="file" webkitdirectory hidden bind:this={input} onchange={() => picked(input?.files ?? null)} />
      <Button kind={MODELS_PUBLISHED ? "outline" : "primary"} disabled={busy} onclick={() => input?.click()}>{added ? "Choose the folder again" : `Choose the ${model.name} folder`}</Button>
      {#if mode === "settings" && added}<Button kind="quiet" disabled={busy} onclick={remove}>{busy && status === "Removing…" ? status : "Remove"}</Button>{/if}
    </div>
    <p class="status" data-activity={busy ? "working" : undefined} role="status" id="dictation-status">{status}{#if failed}{" "}<a href="#fix-download" target="_blank">Troubleshoot</a>{/if}</p>
  {/if}

  {/if}

  {#if mode !== "files"}
  {#if mode === "settings"}<h3>Try it</h3>{/if}
  <p class="intro">Click the box, then the mic beside it, and say a sentence.</p>
  <textarea id="dictation-practice" rows="3" spellcheck="false" placeholder="Your words will appear here."></textarea>
  {#if mode === "settings"}<p class="note">{words.privacy}</p>{/if}
  {/if}
</section>

<style>
  .dictation-step { flex: 1 1 100%; }
  .status:empty { display: none; }
  .note.quiet { display: none; }
  h2 { margin: 0 0 var(--space-2); font-size: 19px; }
  h3 { margin: var(--space-6) 0 var(--space-2); font-size: 14px; }
  p { color: var(--muted); max-width: 64ch; }
  .intro b { color: var(--ink); }
  .rows { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .row { display: flex; align-items: center; flex-wrap: wrap; gap: var(--space-4) var(--space-3); margin-top: var(--space-4); }
  .note { font-size: var(--text-sm); color: var(--muted); max-width: 52ch; }
  .status { min-height: 1.4em; margin: var(--space-2) 0 0; font-size: var(--text-sm); }
  textarea { display: block; width: 100%; padding: var(--space-3); border: 1.5px solid var(--line); border-radius: var(--radius-card); background: var(--surface); color: var(--ink); font: 16px/1.6 var(--font); resize: vertical; }
  textarea:focus { outline: none; border-color: var(--ink); box-shadow: 0 0 0 3px var(--teal); }
</style>
