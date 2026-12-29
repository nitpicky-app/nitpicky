<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { onMount, tick } from "svelte";
  import { prefersReducedMotion } from "svelte/motion";
  import { fade, fly } from "svelte/transition";
  import VoiceIcon from "../../../extension/lib/ui/VoiceIcon.svelte";
  import { reading } from "./voiceView";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Disclosure from "../../../extension/lib/ui/Disclosure.svelte";
  import logo from "../src-tauri/icons/128x128@2x.png";
  import TitleBar from "./TitleBar.svelte";
  import ModelList from "./ModelList.svelte";
  import ModelFiles from "./ModelFiles.svelte";
  import Prefs from "./Prefs.svelte";
  import DialectChoice from "./DialectChoice.svelte";
  import ModelPlan from "../../../extension/lib/ui/ModelPlan.svelte";
  import UseCards from "../../../extension/lib/ui/UseCards.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import UseHead from "../../../extension/lib/ui/UseHead.svelte";
  import UseIcons from "../../../extension/lib/ui/UseIcons.svelte";
  import { defaults, initialPicks, type Chosen, type Use } from "../../../extension/lib/uses";
  import Download from "../../../extension/lib/ui/Download.svelte";
  import { MODELS_PUBLISHED, folderNote } from "../../../extension/lib/release";
  import { DICTATION, rewriterState, type Settings, type Status } from "./popupView";
  import { downloadModel } from "./modelDownload";
  import { loadInfo } from "./speed";
  import { loadModels, type SpeechModel } from "./dictationModels";
  import { CARDS, type ModelId } from "./models";

  // Settings opens its own pages in this window. Visiting them must never apply first-run defaults.
  const pages = ["", "#step-2", "#step-3", "#step-4", "#step-5", "#models", "#files", "#preferences"];
  const parse = () => Math.max(0, pages.indexOf(location.hash)) + 1;
  const SENTENCE = "She go to school every day.";
  const SAMPLE = "The last train leaves at six. Shall we walk to the station?";
  let view = $state(parse()), direction = $state(1);
  let s = $state<Settings | null>(null);
  let missing = $state<Status["missing"]>([]);
  let recent = $state<string | null>(null);
  let busy = $state(false), picking = $state(false), picked = $state("");
  let error = $state<string | null>(null);
  let ram = $state<number | null>(null);
  let selected = $state<Use[]>([...initialPicks]);
  let chosen = $state<Chosen>({});
  let speech = $state<SpeechModel[]>([]), percent = $state<number | null>(null);
  let writer = $state(false), receivedWriter = $state(false), voice = $state("idle");
  let main: HTMLElement;
  const cards = $derived(defaults("desktop", ram, chosen));
  const choices = $derived(cards.filter(m => selected.includes(m.use)));
  // A model that isn't ours is chosen in the popup; it needs Standard's files, so Standard is what the setup is about then.
  const using = $derived(s?.grammar_model === "own" || s?.grammar_model === "deberta-large" ? "standard" : s?.grammar_model);
  const model = $derived(CARDS.find(m => m.id === using) ?? CARDS[0]!);
  const reason = $derived(missing.find(([m]) => m === using)?.[1]);
  const ready = $derived(!!s && !reason);
  const needsStandardToo = $derived(s?.grammar_model === "12b" && missing.some(([m]) => m === "standard"));
  const quick = $derived(prefersReducedMotion.current ? 0 : 180);
  let fetching = $state(false);
  const locked = $derived(busy || picking || fetching || percent !== null);
  const installed = (use: Use) => {
    if (use === "grammar") return ready;
    if (use === "rewrite") return writer || receivedWriter;
    if (use === "dictation") return speech.some(m => m.id === cards.find(c => c.use === "dictation")!.id && m.installed);
    return !!s?.readAloud && voice !== "failed";
  };
  const pending = $derived(choices.filter(m => m.use !== "read" && !installed(m.use)));

  let version = 0;
  async function refresh() {
    const generation = ++version;
    try {
      const next = await invoke<Settings>("get_settings");
      const status = await invoke<Status>("status");
      if (busy || generation !== version) return;
      s = next;
      missing = status.missing;
      writer = !!rewriterState(status.models ?? []);
      recent = await invoke<string | null>("recent_app");
    } catch {
      // Still starting. The next poll tries again.
    }
  }

  async function save(change: Partial<Settings>) {
    if (!s || busy) return;
    ++version;
    const before = s;
    s = { ...s, ...change };
    busy = true;
    error = null;
    try {
      await invoke("save_settings", { change });
    } catch (e) {
      s = before;
      error = String(e);
    }
    busy = false;
    await refresh();
  }

  async function pick(gguf: boolean, rewriter = false) {
    picking = true;
    picked = "Opening folder picker…";
    try {
      const result = await invoke<string | null>("pick_folder", rewriter ? { gguf, rewriter } : { gguf });
      picked = result ?? "";
      if (result) {
        if (rewriter) receivedWriter = true;
      }
    } catch (e) {
      picked = String(e);
    }
    picking = false;
    await refresh();
  }

  const fetchModel = (id: string) => async (progress: (percent: number) => void, signal: AbortSignal) => {
    await downloadModel(id, progress, signal);
    if (id === "2b" || id === "4b") receivedWriter = true;
    picked = "Added. Nitpicky can use it now.";
    await refresh();
  };

  async function downloadSpeech(id: string) {
    percent = 0;
    error = null;
    try {
      await invoke("dictation_model_get", { id });
      speech = await loadModels();
    } catch (e) {
      error = String(e);
    } finally {
      percent = null;
    }
  }

  let opening = $state("");
  async function request(cmd: string, args = {}, key = cmd) {
    opening = key;
    error = null;
    try { await invoke(cmd, args); }
    catch (e) { error = String(e); }
    finally { if (opening === key) opening = ""; }
  }
  async function readSample() {
    error = null;
    const stop = reading(voice);
    voice = stop ? "idle" : "loading";
    try {
      if (stop) await invoke("stop_reading");
      else await invoke("read_aloud", { text: SAMPLE });
    } catch (e) {
      voice = "idle";
      error = String(e);
    }
  }

  // Saves what is shown (an empty change: the settings now), then closes; the app stays in the tray. Closing saves too; this
  // way a failed save is shown.
  async function finish() {
    busy = true;
    try {
      await invoke("save_settings", { change: {} });
    } catch (e) {
      if (s) {
        error = String(e);
        busy = false;
        return;
      }
      // Still starting: nothing was changed, and closing saves the defaults.
    }
    try { await getCurrentWindow().close(); }
    catch (e) { error = String(e); busy = false; }
  }

  async function route() {
    const next = parse();
    if (next === view) return;
    direction = next >= view ? 1 : -1;
    error = null;
    picked = "";
    view = next;
    await tick();
    main?.scrollTo({ top: 0 });
    main?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
  }
  const go = (n: number) => { location.hash = pages[n - 1] ?? ""; void route(); };
  const slide = (node: Element) => fly(node, { x: 24 * direction, duration: prefersReducedMotion.current ? 0 : 260, opacity: 0 });
  async function next() {
    if (locked) return;
    if (view === 5 || view === 8) return finish();
    if (view === 7 && !ready) return pick(s?.grammar_model === "12b");
    if (view === 2) {
      if (!selected.length || !s) return;
      const has = (use: Use) => selected.includes(use);
      const id = (use: Use) => cards.find(m => m.use === use)!.id;
      await save({
        checkWriting: has("grammar"), rewriteEnabled: has("rewrite"),
        ...(has("grammar") && { grammar_model: id("grammar") as Settings["grammar_model"] }),
        ...(has("rewrite") && { rewriter: id("rewrite") }),
        dictation: { ...DICTATION, ...s.dictation, on: has("dictation"), ...(has("dictation") && { model: id("dictation") }) },
        ...(!has("read") && { readAloud: false }),
      });
      if (error) return;
    }
    // Enabling the voice fetches it. Wait for the user to confirm the download.
    if (view === 3 && selected.includes("read") && !s?.readAloud) {
      await save({ readAloud: true });
      if (error) return;
    }
    go(view + 1);
  }

  onMount(() => {
    void loadInfo().then(info => { ram = info?.machine?.ramGb ?? null; });
    void loadModels().then(models => { speech = models; });
    let alive = true;
    (async () => {
      while (alive) {
        await refresh();
        await new Promise(r => setTimeout(r, s ? 3000 : 500));
      }
    })();
    const stops = [
      listen("settings-changed", () => refresh()),
      listen<string>("voice-state", e => { voice = e.payload; }),
      listen<{ percent: number }>("dictation-download", e => { if (percent !== null) percent = e.payload.percent; }),
    ];
    addEventListener("hashchange", route);
    return () => {
      alive = false;
      void Promise.all(stops).then(fs => fs.forEach(f => f()));
      removeEventListener("hashchange", route);
    };
  });
</script>

<div class="window">
  <TitleBar step={view <= 5 ? view : 0} />
  <main bind:this={main}>
    {#key view}
      <div class="view" in:slide>
        {#if view === 1}
          <div class="hero">
            <img src={logo} alt="" width="56" height="56" />
            <h1 tabindex="-1">Welcome to Nitpicky</h1>
          </div>
          <p class="lead">A grammar checker that runs on this computer and leaves your style alone. It can also rewrite a sentence when you ask, type what you say, and read your writing back to you.</p>
          <UseIcons desktop />
        {:else if !s}
          <p class="muted">Nitpicky is starting…</p>
        {:else if view === 2}
          <UseCards desktop {cards} bind:selected bind:chosen {ram} />
        {:else if view === 3}
          <ModelPlan {choices} {installed}>
            {#snippet children(m)}
              {#if installed(m.use)}<span>Added</span>
              {:else if m.use === "read"}<span>The voice downloads when you continue.</span>
              {:else if m.use === "dictation"}
                <Button kind="outline" disabled={locked} activity={percent === null ? undefined : percent ? "working" : "loading"} onclick={() => downloadSpeech(m.id)}>{percent === null ? "Download" : `Downloading… ${percent}%`}</Button>
              {:else}
                {#if MODELS_PUBLISHED}
                  <Download disabled={locked} bind:busy={fetching} bind:note={picked} start={fetchModel(m.id)} />
                {/if}
                {#if m.id === "12b" && needsStandardToo}<Button kind="outline" disabled={locked} onclick={() => pick(false)}>Choose Standard's folder</Button>{/if}
                <Button kind="outline" disabled={locked} onclick={() => pick(m.id === "12b", m.use === "rewrite")}>Choose folder</Button>
              {/if}
            {/snippet}
          </ModelPlan>
          {#if pending.some(m => m.use === "grammar" || m.use === "rewrite")}<p class="note">{folderNote()}</p>{/if}
          <p class="note" role="status">{picked}</p>
        {:else if view === 4}
          <h1 tabindex="-1">Try it</h1>
          {#each choices as m (m.use)}
            <section class="panel trial" data-use={m.use}>
              <UseHead use={m.use} title={m.title} />
              {#if m.use === "grammar"}
                <div class="sample-row">
                  <span class="sample-text"><span class="label">Type this</span><span class="sample">{SENTENCE}</span></span>
                  <Button kind="outline" activity={opening === m.use ? "loading" : undefined} disabled={opening === m.use} onclick={() => request("open_notepad", {}, m.use)}>{opening === m.use ? "Opening…" : "Open Notepad"}</Button>
                </div>
                <p class="step">Pause, then click the 1 beside the text and press Accept.</p>
                {#if !ready}<p class="note">Nitpicky can't check anything until it has a model.</p>{/if}
              {:else if m.use === "read"}
                <p>{SAMPLE}</p>
                <Button kind="outline" label={reading(voice) ? "Stop reading" : "Read aloud"} onclick={readSample}>{#if reading(voice)}<VoiceIcon state={voice === "speaking" ? "speaking" : "loading"} />{/if}{voice === "speaking" ? "Stop" : voice === "loading" ? "Loading…" : "Read aloud"}</Button>
                {#if voice === "failed"}<p role="alert">The voice couldn't load. Check your connection and try again.</p>{/if}
              {:else}
                {#if m.use === "dictation"}
                  <p>In Notepad, hold {s.dictation.shortcut} and say “Let’s meet on Friday.”</p>
                {:else}
                  <p>Type “I am writing to let you know I can meet on Friday.” Select it and choose Rewrite.</p>
                {/if}
                {#if !installed(m.use)}<p class="note">Add {m.name} first.</p>{/if}
                <Button kind="outline" activity={opening === m.use ? "loading" : undefined} disabled={opening === m.use} onclick={() => request("open_notepad", {}, m.use)}>{opening === m.use ? "Opening…" : "Open Notepad"}</Button>
              {/if}
            </section>
          {/each}
        {:else if view === 5}
          <span class="big" class:wait={!choices.every(m => installed(m.use))}><Icon name={choices.every(m => installed(m.use)) ? "check" : "clock"} size={34} /></span>
          <h1 tabindex="-1">{choices.every(m => installed(m.use)) ? "Nitpicky is ready" : "Some models still need to be added"}</h1>
          <section class="panel finish">
            {#each choices as m (m.use)}
              <p>
                <span class="badge"><Icon name={m.use} size={22} /></span>
                <span class="what"><b>{m.title}</b>
                  {#if !installed(m.use)}
                    <span>{#if m.use === "grammar"}Nitpicky can't check until it has a model. {/if}<button type="button" class="link" onclick={() => go(3)}>Add {m.name}</button></span>
                  {:else if m.use === "grammar"}<span>{s.check_shortcut} checks now. {s.accept_shortcut} accepts a fix.</span>
                  {:else if m.use === "dictation"}<span>Hold {s.dictation.shortcut} to speak.</span>
                  {:else}<span>Select text and choose {m.use === "read" ? "Read aloud" : "Rewrite"}.</span>{/if}
                </span>
                <span class="state" class:wait={!installed(m.use)}><Icon name={installed(m.use) ? "check" : "clock"} size={20} /><span class="sr">{installed(m.use) ? "Added" : "Still to add"}</span></span>
              </p>
            {/each}
          </section>
          <div class="tray">
            <!-- The tray, drawn: the arrow that opens it, Nitpicky's icon, and the clock. -->
            <span class="art" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16"><path d="M6 15l6-6 6 6" /></svg><img src={logo} alt="" width="20" height="20" /><span class="time">12:30</span></span>
            <span>Nitpicky lives in the tray, by the clock.</span>
          </div>
        {:else if view === 6}
          <h1 tabindex="-1">Choose a model</h1>
          <p class="lead">Pick one. You can change it any time in Settings.</p>
          <ModelList chosen={using!} {missing} disabled={locked} onchoose={async (id) => { picked = ""; await save({ grammar_model: id }); }} />
        {:else if view === 7}
          <h1 tabindex="-1">Add its files</h1>
          <p class="lead">{ready ? `${model.name}'s files are on this computer.` : MODELS_PUBLISHED ? `Download ${model.name}, or choose the folder that holds its files.` : `Choose the folder that holds ${model.name}'s files.`}</p>
          <ModelFiles {model} {ready} {reason} {needsStandardToo} status={picked} disabled={locked} pick={() => pick(s?.grammar_model === "12b")} pickStandard={() => pick(false)}>
            {#if MODELS_PUBLISHED}<Download label="Download {model.name}" kind="primary" disabled={locked} bind:busy={fetching} bind:note={picked} start={fetchModel(model.id)} />{/if}
          </ModelFiles>
        {:else}
          <h1 tabindex="-1">Spelling and shortcuts</h1>
          <p class="lead">You can change these later in Settings.</p>
          <fieldset disabled={busy}>
            <DialectChoice {s} {save} />
            <Disclosure label="Apps, boxes and shortcuts"><Prefs {s} {recent} {save} /></Disclosure>
          </fieldset>
        {/if}
      </div>
    {/key}
    {#if error}<p class="error" role="alert" transition:fade={{ duration: quick }}>{error}</p>{/if}
  </main>
  <footer>
    {#if view !== 1 && view !== 6}
      <Button kind="quiet" disabled={locked} onclick={() => go(view - 1)}>Back</Button>
    {/if}
    <span class="space"></span>
    {#if (view === 7 && !ready) || (view === 3 && pending.length)}
      <Button kind="quiet" activity={busy && view === 3 ? "working" : undefined} disabled={locked} onclick={() => view === 7 ? go(8) : next()}>Skip</Button>
    {/if}
    <Button kind={MODELS_PUBLISHED && view === 7 && !ready ? "outline" : "primary"} activity={busy ? "working" : picking ? "loading" : undefined} disabled={locked || (view === 2 && (!s || !selected.length)) || (view === 3 && !!pending.length)} onclick={next}>{view === 1 ? "Get started" : view === 5 || view === 8 ? "Finish" : view === 7 && !ready ? `Choose the ${model.name} folder` : "Next"}</Button>
  </footer>
</div>

<style>
  :global(html, body, #app) {
    height: 100%;
  }
  .window {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--page);
  }
  main {
    flex: 1 1 auto;
    min-height: 0;
    padding: var(--space-3) var(--space-4-5);
    overflow: hidden auto;
    container: setup / inline-size;
  }
  h1 {
    margin: 0;
    font-size: var(--text-xl);
    line-height: 1.15;
    letter-spacing: -0.02em;
    outline: none;
  }
  .lead {
    margin: var(--space-2) 0 var(--space-6);
    color: var(--muted);
    font-size: var(--text-base);
    line-height: 1.45;
  }
  .hero {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    margin: var(--space-5) 0 var(--space-3);
  }
  .hero img {
    border-radius: 14px;
  }
  .panel {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 18px;
    padding: var(--space-1-5) var(--space-4-5);
  }
  .sample-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-3) 0 var(--space-4);
    border-bottom: 1px solid var(--line);
  }
  .sample-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .label {
    color: var(--muted);
    font-size: var(--text-xs);
  }
  .sample {
    font-weight: 600;
    font-size: var(--text-md);
    user-select: all;
  }
  .step {
    margin: var(--space-2) 0 0;
    color: var(--muted);
  }
  .big {
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    margin: var(--space-1) 0 var(--space-3);
    border-radius: 50%;
    background: var(--accepted);
  }
  .big.wait {
    background: color-mix(in srgb, var(--suggestion) 30%, transparent);
  }
  .finish {
    margin-top: var(--space-4);
  }
  .finish p {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-3) 0;
  }
  .finish p + p {
    border-top: 1px solid var(--line);
  }
  .badge {
    flex: none;
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    border-radius: 11px;
    background: color-mix(in srgb, var(--teal) 34%, transparent);
    color: color-mix(in srgb, var(--teal) 35%, var(--ink));
  }
  .what {
    flex: 1;
    display: grid;
    gap: var(--space-1);
    min-width: 0;
  }
  .what span {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .state {
    color: var(--accepted-solid);
  }
  .state.wait {
    color: var(--muted);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .tray {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: var(--space-6) 0 0;
    color: var(--muted);
  }
  .art {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1-5) var(--space-3);
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--surface);
    color: var(--ink);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .art svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .art img {
    border-radius: 5px;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink);
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .note,
  .muted {
    margin: var(--space-3) 0 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  .error {
    margin: var(--space-3) 0 0;
    color: var(--error);
    font-weight: 600;
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  footer {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4-5) var(--space-4) var(--space-1);
  }
  .space { flex: 1; }
  .trial { margin-top: var(--space-3); padding: var(--space-4-5); }
  .trial + .trial { margin-top: var(--space-6); }
  .trial p { margin: var(--space-2) 0 var(--space-4); }
</style>
