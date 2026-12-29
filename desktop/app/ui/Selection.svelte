<script module lang="ts">
  // commands.rs's View: the selection, its fixed text in parts (`was`: what a fix replaced), or only why there is nothing.
  export type View = { original: string; fixed: string; parts: { text: string; was: string | null }[]; fixes: number; notice: string | null; extras: string[]; rewrite_enabled?: boolean; start: string | null };
</script>

<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount, tick } from "svelte";
  import { prefersReducedMotion } from "svelte/motion";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import { extraButtons } from "./selbarView";
  import { citationPlan, findSources, sourceLink, VOICE_STATUS, type Source } from "./extras";
  import VoiceIcon from "../../../extension/lib/ui/VoiceIcon.svelte";
  import { buttonLabel, buttonText, reading as isReading, SAID } from "./voiceView";
  import { listen } from "@tauri-apps/api/event";
  import { follow, type Marked, type Progress, type Rewrite } from "./rewriteProgress";
  import { view as slideView } from "../../../extension/lib/ui/motion";
  const push = () => ({ dir: "push" as const });

  // Panel.svelte keys this on the view: a new selection starts over (and fades in).
  let { view }: { view: View } = $props();

  let rewritten = $state<Rewrite | null>(null);
  // A line about the last Rewrite more that found nothing; the freer version's own warning stays while it is on screen.
  let note = $state<string | null>(null);
  const FREER = "A freer rewrite. Check the highlighted changes: it can change the meaning more often than the first one.";
  // Find sources (content.js showSources): Crossref's matches for the selection; the selected text leaves this computer only on this click,
  // and only with the setting on (`view.extras` has "sources" only then).
  const SOURCES_NOTE = "Found by matching your words, so these may not support your point. Read a source before citing it.";
  let sources = $state<{ state: "searching" } | { state: "failed" } | { state: "done"; list: Source[] } | null>(null);
  let sourcesRequest = 0;
  // Read aloud: the voice window's progress (`voice-state`); the button stops a reading in progress.
  let voice = $state("idle");
  const reading = $derived(isReading(voice));
  let busy = $state<"" | "replace" | "rewrite" | "more">("");
  // How far the rewrite is, under the text while it runs. The panel can go away meanwhile: Rust keeps the rewrite, the pill shows the percentage,
  // and the panel comes back by itself with the result.
  let progress = $state.raw<Progress | null>(null);
  let reached = null as Progress | null; // the last progress of this rewrite, for when it stops by itself
  const rewriting = $derived(busy === "rewrite" || busy === "more");
  // A text in several parts shows each one as it is done.
  const live = $derived(busy === "rewrite" ? (progress?.live ?? null) : null);
  let runs = 0; // the newest action: an answer to a rewrite that was stopped is dropped
  let error = $state<string | null>(null);
  let copied = $state<string | null>(null);
  // Read out by screen readers (the polite live region), as the extension's announce().
  let said = $state("");
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;
  let root: HTMLElement;
  // What Replace and Copy use: the rewrite once there is one, else the fixed text.
  const shown = $derived(rewritten?.text ?? view.fixed);
  const failed = $derived(rewritten?.problems.flat()[0]);
  const tools = (globalThis as unknown as { NitpickyTools: { authorLine(a: string[]): string } }).NitpickyTools;

  async function run(what: "replace" | "rewrite" | "more") {
    const mine = ++runs;
    busy = what;
    error = null;
    note = null;
    reached = null;
    try {
      // Rust closes the panel once a Replace went in.
      if (what === "replace") await invoke("replace_selection", { text: shown });
      else if (what === "rewrite") {
        const result = await invoke<Rewrite>("rewrite_selection");
        if (mine !== runs) return;
        await morph(() => { rewritten = result; busy = ""; }); // the progress line goes as the result comes
      } else {
        // Rewrite more: freer, only on this click; if nothing different is found the rewrite stays as it was.
        const result = await invoke<Rewrite>("rewrite_more_selection", { chunks: rewritten?.chunks ?? [] });
        await morph(() => {
          busy = "";
          if (result.forced) rewritten = result;
          else note = "Couldn't find a different version.";
        });
        announce(note ?? FREER);
      }
    } catch (e) {
      if (mine !== runs) return;
      const last = reached as Progress | null; // set from the events meanwhile
      if (what === "rewrite" && last?.live && last.part > 1) return keepParts("The rewriter stopped answering", last);
      error = String(e);
    }
    busy = "";
  }

  // Keep finished parts: stops the rewrite; what is done so far becomes the result, in the click. So it does when the rewriter stops answering.
  async function keepParts(why = "Stopped early", at = progress) {
    if (!at?.live) return;
    const { part, parts, live: { view: kept } } = at;
    runs++;
    if (at === progress) invoke("stop_rewrite").catch((e) => (error = String(e)));
    await morph(() => {
      rewritten = kept;
      note = `${why}, so ${part === parts ? `part ${part} is` : `parts ${part} to ${parts} are`} unchanged.`;
      busy = "";
    });
    announce(note!);
  }

  // The part being rewritten stays in view as the text grows, unless the writer scrolled somewhere else.
  let body: HTMLElement;
  let scrolledTo = 0;
  $effect(() => {
    if (!live) { scrolledTo = 0; return; }
    const todo = body.querySelector<HTMLElement>(".doing");
    if (!todo || Math.abs(body.scrollTop - scrolledTo) > 4) return;
    body.scrollTop += todo.getBoundingClientRect().top - body.getBoundingClientRect().top - body.clientHeight / 2;
    scrolledTo = body.scrollTop;
  });

  async function sourcesNow() {
    const request = ++sourcesRequest;
    await morph(() => (sources = { state: "searching" }));
    let list: Source[];
    try {
      list = await findSources(view.original, view.extras.includes("sources"));
    } catch {
      if (request === sourcesRequest) await morph(() => (sources = { state: "failed" }));
      return;
    }
    if (request !== sourcesRequest) return; // a reply that arrives later is ignored
    await morph(() => (sources = { state: "done", list }));
    announce(`${list.length} sources found.`);
  }

  // Add citation (content.js addCitation): the in-text citation goes in the sentence and the reference at the end of the writer's text (Rust
  // reads the field whole to see whether it is listed already, then pastes the entry at its end). Copy gives the full reference to paste.
  let closing = $state(false);
  async function close() {
    closing = true;
    try { await invoke("close_selection"); }
    catch (e) { error = String(e); closing = false; }
  }
  let sourceAction = $state("");
  async function sourceWork(key: string, action: () => Promise<void>) {
    sourceAction = key;
    error = null;
    try { await action(); }
    catch (e) { error = String(e); }
    finally { sourceAction = ""; }
  }
  async function addCitation(source: Source) {
    error = null;
    const plan = await citationPlan(view.original, source, () => invoke<string>("selection_field_text"));
    try {
      await invoke("add_citation", { text: plan.text, reference: plan.reference, close: !plan.note });
      if (plan.note) error = plan.note;
      else announce("Citation added. Undo removes it.");
    } catch (e) {
      error = String(e);
    }
  }

  // The source's DOI link, in the default browser, only on the click (Rust opens nothing but a DOI link).
  async function openSource(url: string) {
    try {
      await invoke("open_link", { url });
    } catch (e) {
      error = String(e);
    }
  }

  async function copyReference(source: Source) {
    try {
      await invoke("copy_text", { text: (globalThis as unknown as { NitpickyTools: { citation(s: Source): string } }).NitpickyTools.citation(source) });
      announce("Copied.");
    } catch {
      error = "Couldn't copy.";
    }
  }

  // Read aloud reads the selection (content.js: the pill's selection text); a click while it reads stops it.
  // The button changes in the click itself (loading, or back to the speaker); the engine's reports take over from there.
  async function readNow() {
    if (reading) {
      voice = "idle";
      await invoke("stop_reading").catch((e) => (error = String(e)));
      return;
    }
    voice = "loading";
    announce(SAID.loading!);
    try {
      await invoke("read_aloud", { text: view.original });
    } catch (e) {
      voice = "idle";
      error = String(e);
    }
  }

  // An opt-in extra (Find sources, Read aloud): its button shows only when its setting is on (off by default).
  async function extra(action: string) {
    error = null;
    if (action === "sources") return sourcesNow();
    if (action === "read") return readNow();
  }

  // Opened by the selection row's button (or the pill's): that action starts at once.
  onMount(() => {
    const stop = listen<string>("voice-state", (e) => {
      const changed = e.payload !== voice;
      voice = e.payload;
      if (changed && SAID[voice]) announce(SAID[voice]!);
    });
    if (view.start && !view.notice) {
      if (view.start === "rewrite") run("rewrite");
      else extra(view.start);
    }
    const unfollow = follow((p) => { progress = p; if (p) reached = p; });
    return () => {
      unfollow();
      void stop.then((f) => f());
    };
  });

  // The extension's morphCard: the content goes from its old height to its new one (220 ms, its glide) while the new content
  // fades in. The window follows: the panel reports its height on every change and Rust resizes it. Off under reduced motion
  // (a script animation, which motion.css's rule doesn't reach).
  async function morph(change: () => void) {
    const before = root.offsetHeight;
    change();
    await tick();
    if (prefersReducedMotion.current) return;
    const after = root.offsetHeight;
    root.animate([{ height: `${before}px`, overflow: "hidden" }, { height: `${after}px`, overflow: "hidden" }], { duration: 220, easing: "cubic-bezier(.2, .9, .3, 1)" });
  }

  async function announce(text: string) {
    said = "";
    await tick(); // the same words again are read out again
    said = text;
  }

  // As the extension's copyText: the button says how it went for 1.5 s (from the newest Copy).
  // The words change in the click; a failed copy takes them back.
  async function copy() {
    copied = "Copied";
    clearTimeout(copiedTimer);
    try {
      await invoke("copy_text", { text: shown });
    } catch {
      copied = "Couldn't copy";
    }
    announce(`${copied}.`);
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = null), 1500);
  }
</script>

<!-- The preview, and the Rewrite result slide in from the right as the popup's pages do (the shared `view` transition);
     the window follows the height (`morph`). The body scrolls; the buttons stay in view under it. -->
{#snippet marks(parts: Marked)}{#each parts as part, i (i)}{#if part.was !== null && part.text}<mark>{part.text}</mark>{:else if part.was !== null}<del>{part.was}</del>{:else}{part.text}{/if}{/each}{/snippet}
<div class="sel">
  <div class="body" data-scroll bind:this={body}>
   <div class="content" bind:this={root}>
    <div class="stack">
      {#if view.notice}
        <div class="view" in:slideView={push} out:slideView={push}><p class="notice">{view.notice}</p></div>
      {:else if rewritten}
        {#key rewritten}
          <div class="view" in:slideView={push} out:slideView={push}>
            <p class="label">Rewrite</p>
            <!-- One line, as below: whitespace between the parts would show. The words that differ from the selection are marked. -->
            <p class="text">{@render marks(rewritten.parts)}</p>
            {#if rewritten.text === view.original}<p class="muted">No change suggested.</p>{/if}
            {#if rewritten.forced > 0}<p class="muted">{FREER}</p>{/if}
            {#if note}<p class="muted">{note}</p>{/if}
            {#if failed}<p class="problems">No rewrite passed the checks: {failed} Read it before you use it.</p>{/if}
          </div>
        {/key}
      {:else if live}
        <div class="view" in:slideView={push} out:slideView={push}>
          <p class="label">Rewrite so far</p>
          <p class="text">{@render marks(live.done)}<span class="doing">{live.doing}</span><span class="todo">{live.rest}</span></p>
        </div>
      {:else}
        <div class="view" in:slideView={push} out:slideView={push}>
          <p class="label">{view.fixes === 0 ? "Nothing to fix" : view.fixes === 1 ? "1 fix" : `${view.fixes} fixes`}</p>
          <!-- One line: whitespace between the parts would show. -->
          <p class="text">{#each view.parts as part, i (i)}{#if part.was === null}{part.text}{:else if part.text}<ins title="Was: {part.was}">{part.text}</ins>{:else}<del>{part.was}</del>{/if}{/each}</p>
        </div>
      {/if}
    </div>
    {#if sources}
      <div class="sources" data-sources={sources.state}>
        <p class="label">Find sources</p>
        {#if sources.state === "searching"}
          <p class="muted" data-activity="working">Searching Crossref.</p>
        {:else if sources.state === "failed"}
          <p class="muted">Couldn't reach Crossref. Check your connection and try again.</p>
        {:else if sources.list.length === 0}
          <p class="muted">No sources found for this text.</p>
        {:else}
          {#each sources.list as source, i (i)}
            <div class="source">
              <span class="title">{source.title}</span>
              <span class="meta">{[tools.authorLine(source.authors), source.year, source.venue].filter(Boolean).join(" · ")}</span>
              <span class="source-actions">
                <Button kind="quiet" disabled={!!sourceAction} activity={sourceAction === "cite-" + i ? "working" : undefined} onclick={() => sourceWork("cite-" + i, () => addCitation(source))}>Add citation</Button>
                <Button kind="quiet" disabled={!!sourceAction} activity={sourceAction === "copy-" + i ? "working" : undefined} onclick={() => sourceWork("copy-" + i, () => copyReference(source))}>Copy</Button>
                {#if sourceLink(source)}<Button kind="quiet" disabled={!!sourceAction} activity={sourceAction === "open-" + i ? "working" : undefined} onclick={() => sourceWork("open-" + i, () => openSource(sourceLink(source)!))}>Open</Button>{/if}
              </span>
            </div>
          {/each}
          <p class="muted">{SOURCES_NOTE}</p>
        {/if}
      </div>
    {/if}
    {#if rewriting}
      <div class="working">
        <p class="progress-line">{progress?.line(busy === "more") ?? (busy === "more" ? "Looking for a different version…" : "Rewriting…")}</p>
        <div class="progress" class:unknown={!progress?.percent} aria-hidden="true"><i style:width={progress?.percent ? `${progress.percent}%` : null}></i></div>
        <p class="muted">You can keep writing. This comes back when it's ready.</p>
      </div>
    {/if}
    {#if error}<p class="error line" role="alert">{error}</p>{/if}
    {#if VOICE_STATUS[voice]}<p class="muted line" data-voice={voice}>{VOICE_STATUS[voice]}</p>{/if}
    <p class="said" aria-live="polite">{said}</p>
   </div>
  </div>
  <div class="foot">
    <!-- While it rewrites only what can be pressed is on show: keep what is done, or stop. -->
    {#if !view.notice && !rewriting}
      <span data-button="replace" data-id="0"><Button disabled={busy !== "" || shown === view.original} activity={busy === "replace" ? "working" : undefined} onclick={() => run("replace")}>{busy === "replace" ? "Replacing…" : "Replace"}</Button></span>
      <span data-button="copy" data-id="0"><Button kind="quiet" disabled={busy !== ""} onclick={copy}>{copied ?? "Copy"}</Button></span>
      {#if !rewritten && view.rewrite_enabled !== false}
        <span data-button="rewrite" data-id="0"><Button kind="quiet" disabled={busy !== ""} onclick={() => run("rewrite")}>Rewrite</Button></span>
      {:else if rewritten?.can_more}
        <span data-button="more" data-id="0"><Button kind="quiet" disabled={busy !== ""} onclick={() => run("more")}>Rewrite more</Button></span>
      {/if}
      {#each extraButtons(view.extras) as b (b.action)}
        <span data-button={b.action} data-id="0">{#if b.action === "read"}
          <Button kind="quiet" disabled={busy !== ""} label={buttonLabel(voice)} onclick={() => extra(b.action)}><VoiceIcon state={reading ? (voice as "loading" | "speaking") : "idle"} />{reading ? buttonText(voice) : b.label}</Button>
        {:else}<Button kind="quiet" disabled={busy !== ""} onclick={() => extra(b.action)}>{b.label}</Button>{/if}</span>
      {/each}
    {/if}
    {#if live && progress!.part > 1}
      <span data-button="keep-parts" data-id="0"><Button onclick={() => keepParts()}>Keep finished parts</Button></span>
    {/if}
    <!-- Closing stops a rewrite in progress (Rust), so the button says so then. -->
    <span data-button="close" data-id="0"><Button kind={rewriting ? "outline" : "quiet"} disabled={closing} activity={closing ? "working" : undefined} onclick={close}>{rewriting ? "Stop" : "Close"}</Button></span>
  </div>
</div>

<style>
  /* The panel's body and foot (Panel.svelte gives this the room under its header). */
  .sel {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .body {
    flex: 1 1 auto;
    min-height: 0;
    padding: 6px 10px 14px 16px;
    overflow: hidden auto;
    scrollbar-gutter: stable;
  }
  .stack {
    display: grid;
  }
  .stack > :global(*) {
    grid-area: 1 / 1;
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .label,
  .muted {
    color: var(--muted);
  }
  .label {
    font-size: var(--text-sm);
    font-weight: 700;
  }
  /* The selection's text, in a card like the suggestion rows. */
  .text {
    margin: var(--space-2) 0 var(--space-3);
    padding: var(--space-3) 14px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    font-size: var(--text-md);
    line-height: 1.4;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  ins {
    text-decoration: none;
    font-weight: 700;
  }
  mark {
    background: var(--swash);
    color: inherit;
    border-radius: 3px;
    padding: 0 1px;
  }
  del,
  .todo {
    color: var(--muted);
  }
  /* The part now being rewritten. */
  .doing {
    text-decoration: underline 2px var(--teal);
    text-underline-offset: 4px;
  }
  .notice,
  .text + .muted,
  .problems {
    margin-bottom: var(--space-3);
  }
  .notice {
    padding: var(--space-2) var(--space-3);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
  }
  /* The extension's progress bar (content.js .progress). */
  .progress-line {
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }
  .progress {
    height: 4px;
    margin: var(--space-2) 0;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .progress i {
    display: block;
    height: 100%;
    background: var(--suggestion);
    transition: width 1s linear;
  }
  /* Nothing written yet: it moves, with no number to show. */
  .progress.unknown i {
    width: 30%;
    transition: none;
    animation: no-number 1.4s ease-in-out infinite alternate;
  }
  @keyframes no-number {
    from { transform: translateX(-20%); }
    to { transform: translateX(255%); }
  }
  .line {
    margin-top: var(--space-2);
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--error);
    font-weight: 600;
  }
  .problems {
    margin: 0 0 var(--space-3);
    padding-left: var(--space-4);
    font-size: var(--text-sm);
    color: var(--muted);
  }
  .sources {
    margin-top: var(--space-3);
  }
  .source {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: var(--space-2) 0;
    padding: var(--space-2) var(--space-3);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-button);
  }
  .title {
    font-weight: 700;
    overflow-wrap: anywhere;
  }
  .meta {
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .source-actions {
    display: flex;
    gap: var(--space-1);
    margin-left: -8px;
  }
  .source-actions :global(button) {
    padding: 5px 8px;
    font-size: var(--text-sm);
  }
  /* The buttons: a band that stays in view, as the suggestions panel's. */
  .foot {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-2);
    padding: 8px 20px 10px 16px;
    background: var(--surface);
    border-top: 1px solid var(--line);
  }
  .foot :global(button) {
    padding: 8px 12px;
    font-size: var(--text-sm);
    white-space: nowrap;
  }
  /* Heard, not seen. */
  .said {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
