<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import { fold } from "../../../extension/lib/ui/motion";
  import { size } from "../../../extension/lib/uses";
  import type { OwnModel, Settings } from "./popupView";

  // "Your own model", the last row of the grammar models and of the rewriters (own_model.rs, hub.rs): its radio, and the panel to get one, from a file
  // here or from Hugging Face. Rust tries a model before it is saved, so the earlier choice stays until this one has worked. Nothing is asked of Hugging
  // Face before Search or Download. `run` holds the popup's controls still while a model is tried, and reads the settings again.
  let { job, s, reason, run }: {
    job: "grammar" | "rewriter"; s: Pick<Settings, "rewriter" | "ownGrammar" | "ownRewriter"> & { grammar_model?: string }; reason?: string; run: <T>(work: () => Promise<T>) => Promise<T>;
  } = $props();

  type Found = { repo: string; license: string; downloads: number };
  type File = { name: string; bytes: number; fits: boolean };
  type Model = { repo: string; license: string; files: File[] };
  type Tried = { model: OwnModel; seconds: number };

  const own = $derived((job === "grammar" ? s.ownGrammar : s.ownRewriter) ?? null);
  const inUse = $derived((job === "grammar" ? s.grammar_model : s.rewriter) === "own");
  const ours = $derived(job === "grammar" ? "Standard" : "Nitpicky's own rewriter");
  let open = $state(false), removing = $state(false);
  // What is happening (one thing at a time), and how the last one ended.
  let step = $state(""), note = $state(""), bad = $state(false);
  let words = $state(""), asking = $state(false), found = $state<Found[] | null>(null), model = $state<Model | null>(null), all = $state(false);
  let getting = $state<{ file: string; percent: number; stopping: boolean } | null>(null);
  let says = $state<HTMLElement>(), hub = $state<HTMLElement>();
  const busy = $derived(!!step || asking || !!getting);

  const STEPS: Record<string, string> = { loading: "Opening the model…", trying: "Trying it on two sentences…" };
  $effect(() => {
    const steps = listen<{ job: string; step: string }>("own-model", ({ payload }) => {
      if (payload.job === job && (step || getting)) { step = STEPS[payload.step] ?? step; getting = null; }
    });
    const percent = listen<number>("model-download", ({ payload }) => { if (getting) getting.percent = payload; });
    return () => { for (const l of [steps, percent]) void l.then((off) => off()); };
  });
  // What a search or a model gives is below the box, and how a trial ended may be above the button pressed: bring them into view. Only the popup's own
  // panel moves (scrollIntoView would also push the window's content up).
  function bring(el: HTMLElement | undefined, always: boolean) {
    const view = el?.closest(".panels");
    if (!el || !view) return;
    const top = el.getBoundingClientRect().top - view.getBoundingClientRect().top;
    if (always || top < 0 || top > view.clientHeight - el.clientHeight) view.scrollTop += top;
  }
  $effect(() => { if (found || model) bring(hub, true); });
  $effect(() => { if (note) bring(says, false); });

  const speed = (seconds: number) => { const n = Math.round(seconds); return n < 1 ? "Under a second a sentence" : `About ${n} second${n === 1 ? "" : "s"} a sentence`; };
  async function act(work: () => Promise<Tried | null | void>) {
    note = ""; bad = false;
    try {
      const tried = await work();
      if (tried) note = `Works. ${speed(tried.seconds)}.`;
    } catch (e) { note = String(e); bad = true; }
    step = ""; getting = null; asking = false;
  }
  // The radio only shows what is in use: a model has to work first. So the click itself never moves it.
  function pick(e: MouseEvent) {
    if (inUse) return;
    e.preventDefault();
    if (busy) return;
    if (!own) { open = true; return; }
    step = STEPS.loading!;
    void act(() => run(() => invoke<Tried>("own_use", { job })));
  }
  function choose() {
    step = "Waiting for your file…";
    void act(() => run(() => invoke<Tried | null>("own_choose", { job })));
  }
  function remove() {
    removing = false;
    step = "Removing it…";
    void act(() => run(() => invoke<void>("own_remove", { job })));
  }
  function search(e: SubmitEvent) {
    e.preventDefault();
    if (!words.trim() || busy) return;
    asking = true; found = null; model = null;
    void act(async () => {
      const answer = await invoke<{ found?: Found[]; model?: Model }>("hub_search", { words });
      found = answer.found ?? null;
      show(answer.model ?? null);
    });
  }
  function show(m: Model | null) { model = m; all = false; }
  function openRepo(repo: string) {
    asking = true;
    void act(async () => show(await invoke<Model>("hub_files", { repo })));
  }
  // Not under `run` while it downloads: Cancel has to stay on. The settings are read again at the end.
  function get(file: string) {
    getting = { file, percent: 0, stopping: false };
    void act(async () => {
      const tried = await invoke<Tried>("hub_get", { job, repo: model!.repo, file });
      await run(async () => {});
      return tried;
    });
  }
  function cancel() { if (getting) getting.stopping = true; void invoke("model_cancel"); }

  const nameOf = (repo: string) => repo.split("/")[1] ?? repo, makerOf = (repo: string) => repo.split("/")[0];
  const many = (n: number) => new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 }).format(n);
  const files = $derived(model ? (all ? model.files : model.files.slice(0, 3)) : []);
</script>

<div class="own" data-job={job}>
  <div class="top">
    <label class="choice">
      <span><b>Your own model</b>
        <small>{own ? own.name : "A file you have, or one from Hugging Face."}</small>
        <small>{own?.license ? `${own.license}. ` : ""}Not tested by Nitpicky.</small>
      </span>
      <input class="radio" type="radio" name={job === "grammar" ? "grammar-model" : "rewriter"} value="own" checked={inUse} onclick={pick} />
    </label>
    <button class="text" type="button" aria-expanded={open} onclick={() => (open = !open)}>{open ? "Close" : own ? "Change" : "Choose one"}</button>
  </div>
  {#if reason}<p class="note" transition:fold>Not set up: {reason}.{inUse ? " Standard is used until it is." : ""}</p>{/if}
  {#if step || note}<p class="says" class:bad bind:this={says} role={bad ? "alert" : "status"} data-activity={step ? "working" : undefined}>{step || note}</p>{/if}

  {#if open}
    <div class="panel" transition:fold>
      {#if own?.downloaded}<p class="hint">Choosing another model deletes this one's file.</p>{/if}

      <h3>On this computer</h3>
      <div class="line"><Button kind="outline" disabled={busy} onclick={choose}>Choose a file</Button><small>A .gguf file</small></div>

      <h3 bind:this={hub}>Hugging Face</h3>
      <form class="line" onsubmit={search}>
        <input type="search" aria-label="Search Hugging Face, or paste a link" placeholder="Search, or paste a link" autocomplete="off" spellcheck="false" bind:value={words} />
        <Button type="submit" kind="outline" disabled={!words.trim() || busy} activity={asking ? "loading" : undefined}>{asking ? "Searching…" : "Search"}</Button>
      </form>
      <p class="hint">Only what you type here is sent, and only when you search. Use makers you trust.</p>

      {#if model}
        <div class="model">
          {#if found}<button class="text" type="button" disabled={busy} onclick={() => show(null)}>Back to results</button>{/if}
          <b>{nameOf(model.repo)}</b>
          <small>By {makerOf(model.repo)}. {model.license}. Not tested by Nitpicky.</small>
          <ul>
            {#each files as f (f.name)}
              <li class="file">
                <span><b>{f.name}</b><small>{size(f.bytes / 1e6)}. {f.fits ? "Fits this computer." : "May need more memory than this computer has."}</small></span>
                {#if getting?.file === f.name}
                  <Button kind="outline" disabled activity="working">{getting.percent ? `Downloading… ${getting.percent}%` : "Starting…"}</Button>
                  <Button kind="quiet" disabled={getting.stopping} onclick={cancel}>{getting.stopping ? "Cancelling…" : "Cancel"}</Button>
                {:else}
                  <Button kind="outline" disabled={busy} label="Download {f.name}" onclick={() => get(f.name)}>Download</Button>
                {/if}
              </li>
            {/each}
          </ul>
          {#if model.files.length > files.length}<button class="text" type="button" onclick={() => (all = true)}>Show all {model.files.length} files</button>{/if}
        </div>
      {:else if found?.length}
        <ul>
          {#each found as f (f.repo)}
            <li><button class="result" type="button" disabled={busy} onclick={() => openRepo(f.repo)}><b>{nameOf(f.repo)}</b><small>By {makerOf(f.repo)}. {f.license}. {many(f.downloads)} downloads.</small></button></li>
          {/each}
        </ul>
      {:else if found}
        <p class="hint">Nothing found. Try fewer words.</p>
      {/if}

      {#if own}
        <h3>{own.name}</h3>
        {#if removing}
          <p class="hint">{own.downloaded ? "This deletes its file." : "Your file stays where it is."}{inUse ? ` ${ours} is used again.` : ""}</p>
          <div class="line"><Button kind="outline" disabled={busy} onclick={remove}>Remove it</Button><Button kind="quiet" onclick={() => (removing = false)}>Keep it</Button></div>
        {:else}
          <Button kind="outline" disabled={busy} onclick={() => (removing = true)}>Remove</Button>
        {/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .own { min-width: 0; font-variant-numeric: tabular-nums; }
  .own b, .own small, .own h3 { overflow-wrap: anywhere; }
  .choice { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); min-height: 48px; padding: var(--space-3) 0 var(--space-1); cursor: pointer; }
  .choice span, .file span { display: flex; flex-direction: column; gap: var(--space-1); min-width: 0; }
  small, .hint { color: var(--muted); font-size: var(--text-sm); font-weight: 400; line-height: 1.35; }
  .choice input { flex: none; }
  .text { padding: var(--space-2) 0; border: 0; background: none; color: var(--ink); font: inherit; font-size: var(--text-sm); text-decoration: underline; cursor: pointer; }
  .text:focus-visible, .result:focus-visible, input[type="search"]:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; border-radius: var(--radius-button); }
  .text:disabled { opacity: .5; cursor: default; }
  .says, .note, .hint { margin: 0 0 var(--space-2); font-size: var(--text-sm); }
  .bad, .note { color: var(--error); overflow-wrap: anywhere; }
  .note { font-size: var(--text-xs); }
  .panel { padding-bottom: var(--space-3); }
  h3 { margin: var(--space-4) 0 var(--space-2); font-size: var(--text-sm); font-weight: 700; }
  .line { display: flex; align-items: center; gap: var(--space-3); margin-bottom: var(--space-2); }
  input[type="search"] {
    flex: 1; min-width: 0; box-sizing: border-box; font: inherit; font-size: var(--text-sm); color: var(--ink); background: var(--surface-sunk);
    border: 1px solid var(--line); border-radius: var(--radius-button); padding: var(--space-2) var(--space-3);
  }
  ul { list-style: none; margin: var(--space-2) 0 0; padding: 0; }
  li + li { border-top: 1px solid var(--line); }
  .model { display: flex; flex-direction: column; align-items: flex-start; }
  .model ul { width: 100%; }
  .file { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--space-2); padding: var(--space-3) 0; }
  .file span { flex: 1 1 20ch; }
  .file b, .result b { font-size: var(--text-sm); }
  .result { display: flex; flex-direction: column; gap: var(--space-1); width: 100%; padding: var(--space-3) 0; border: 0; border-radius: var(--radius-button); background: none; color: var(--ink); font: inherit; text-align: left; cursor: pointer; }
  .result:hover:not(:disabled) b { text-decoration: underline; }
  .result:disabled { cursor: default; }
</style>
