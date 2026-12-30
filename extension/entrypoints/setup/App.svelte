<script lang="ts">
  import { onMount, tick } from "svelte";
  import { fly } from "svelte/transition";
  import { prefersReducedMotion } from "svelte/motion";
  import { GRAMMAR_FILES, THOROUGH_FILES, filesIn, hasAll, hasRewriter, speechFilesIn, type RewriterId } from "../../lib/model-files";
  import { deskName as nameOf, MODELS, type Desk, type ModelFacts } from "../../lib/models";
  import { canDictate, canRewrite, catalog, defaults, initialPicks, writingDefault, type Chosen, type Use } from "../../lib/uses";
  import Wordmark from "../../lib/ui/Wordmark.svelte";
  import UseCards from "../../lib/ui/UseCards.svelte";
  import Icon from "../../lib/ui/Icon.svelte";
  import { DESKTOP_HOME, MODELS_PUBLISHED, folderNote } from "../../lib/release";
  import { TOPICS, type Part } from "../../lib/browser-checks";
  import UseHead from "../../lib/ui/UseHead.svelte";
  import UseIcons from "../../lib/ui/UseIcons.svelte";
  import SetupProgress from "../../lib/ui/SetupProgress.svelte";
  import ModelPlan from "../../lib/ui/ModelPlan.svelte";
  import Dictation from "./Dictation.svelte";
  import Extras from "./Extras.svelte";
  import Fix from "./Fix.svelte";
  import GetModel from "./GetModel.svelte";
  import Help from "./Help.svelte";
  import Hero from "./Hero.svelte";
  import PinIt from "./PinIt.svelte";
  import Rewriter from "./Rewriter.svelte";
  import TryIt from "./TryIt.svelte";

  // Explicit Settings links never replay first run or apply a fresh set of defaults.
  function parse() {
    const hash = location.hash;
    if (hash === "#help" || (hash === "#dictation" && canDictate) || (hash === "#rewriter" && canRewrite) || hash === "#preferences") return hash;
    // A troubleshooting page (#fix-model...); one that isn't there is Help.
    if (hash.startsWith("#fix-")) return Object.hasOwn(TOPICS, hash.slice(5)) && (hash !== "#fix-dictation" || canDictate) ? hash : "#help";
    if (hash.startsWith("#models") || hash === "#dictation") return "#models";
    return hash === "#done" ? 5 : Number(/^#step-([1-5])$/.exec(hash)?.[1] ?? 1);
  }
  const PAGES = ([["#models", "Grammar model"], ["#rewriter", "Rewriter"], ["#preferences", "Spelling and extras"], ["#dictation", "Dictation"], ["#help", "Help"]] as const).filter(([hash]) => (hash !== "#dictation" || canDictate) && (hash !== "#rewriter" || canRewrite));
  let view = $state(parse()), direction = $state(1);
  let selected = $state<Use[]>(history.state?.uses ?? [...initialPicks]);
  let chosen = $state<Chosen>(history.state?.models ?? {});
  let ram = $state<number | null>(null);
  let model = $state<ModelFacts["id"]>("standard");
  let grammarFiles = $state<{ name: string; size: number }[]>([]), largeFiles = $state<{ name: string; size: number }[]>([]);
  let variant = $state(""), engine = $state(""), desk = $state<Desk | undefined>(), rewriter = $state(false), speech = $state(false);
  let rewriters = $state<Record<RewriterId, boolean>>({ "2b": false, "4b": false }), rewriterPick = $state("2b");
  let loaded = $state(false), busy = $state(false), error = $state(""), accept = $state("");
  let main: HTMLElement;
  const cards = $derived(defaults("extension", ram, chosen));
  const choices = $derived(cards.filter(m => selected.includes(m.use)));
  const grammarId = $derived(cards[0]!.id as ModelFacts["id"]);
  const grammar = $derived(hasAll(grammarFiles, GRAMMAR_FILES));
  const deskName = $derived(nameOf(desk?.running, desk?.ownGrammar));
  const deskSpeech = $derived(desk?.dictation?.on ? desk.dictation.model ?? undefined : undefined);
  const installed = (use: Use) => {
    if (use === "grammar") return !!desk?.present || (grammarId === "thorough" ? grammar && hasAll(largeFiles, THOROUGH_FILES) : grammar && variant === grammarId);
    if (use === "rewrite") return rewriter || rewriters[cards.find(m => m.use === "rewrite")!.id as RewriterId];
    if (use === "dictation") return !!deskSpeech || speech;
    return false; // the voice engine caches its model on first use
  };
  // The grammar model this browser runs now, or null (none added): the models page opens on it.
  const inUse = $derived<ModelFacts["id"] | null>(!grammar || !engine.startsWith("tagger") ? null : engine === "tagger-thorough" ? "thorough" : variant === "light" ? "light" : "standard");
  // The rewriter this browser uses: the one picked, or the one that is there (background.js browserRewriter).
  const rewriterInUse = $derived<RewriterId | null>((rewriterPick === "4b" ? ["4b", "2b"] as const : ["2b", "4b"] as const).find(id => rewriters[id]) ?? null);
  const pageModel = () => MODELS.find(m => location.hash === "#models-" + m.id)?.id ?? inUse ?? writingDefault(ram);
  const pending = $derived(choices.filter(m => m.use !== "read" && !installed(m.use)));

  async function status() {
    const r = await chrome.runtime.sendMessage({ type: "nitpicky-status" }).catch(() => null);
    desk = r?.desk;
    rewriter = !!r?.rewriter;
  }
  async function findRewriters() {
    const { REWRITER, REWRITER_4B } = catalog;
    const [small, large, saved] = await Promise.all([hasRewriter("2b", REWRITER.file), hasRewriter("4b", REWRITER_4B.file), chrome.storage.local.get({ rewriter: "2b" })]);
    rewriters = { "2b": small, "4b": large };
    rewriterPick = saved.rewriter;
  }
  async function refresh(changed = false) {
    [grammarFiles, largeFiles] = await Promise.all([filesIn("grammar"), filesIn("grammar-large")]);
    variant = (await chrome.storage.local.get({ grammarVariant: "standard" })).grammarVariant;
    if (changed) {
      const thorough = model === "thorough" && hasAll(largeFiles, THOROUGH_FILES);
      engine = !grammar ? "none" : thorough ? "tagger-thorough" : "tagger";
      await chrome.storage.local.set({ engine });
    }
  }
  async function route() {
    const next = parse();
    if (typeof next === "number" && next > 2 && !selected.length) { go(2); return; }
    if (typeof next === "number" && next === view) return;
    direction = Number(next) >= Number(view) ? 1 : -1;
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    if (next === "#models") model = pageModel();
    else if (next === 3) model = grammarId;
    view = next;
    error = "";
    await tick();
    main?.querySelector<HTMLElement>("h1, h2")?.focus({ preventScroll: true });
    window.scrollTo(0, 0);
  }
  function go(n: number) {
    location.hash = n === 5 ? "#done" : "#step-" + n;
    history.replaceState({ uses: [...selected], models: { ...chosen } }, "");
    void route();
  }
  let advancing = $state(false);
  async function advance() {
    if (typeof view !== "number" || busy || !selected.length) return;
    busy = advancing = true;
    try {
      if (view === 3) {
        const route = (globalThis as any).NitpickyDictationRoute;
        const saved = await chrome.storage.local.get({ dictation: null });
        const dictation = route.normalize(saved.dictation);
        dictation.on = selected.includes("dictation");
        if (dictation.on) dictation.model = cards.find(m => m.use === "dictation")!.id;
        await chrome.storage.local.set({
          checkWriting: selected.includes("grammar"), rewriteEnabled: selected.includes("rewrite"),
          readAloud: selected.includes("read"), dictation,
        });
        if (selected.includes("read")) void chrome.runtime.sendMessage({ type: "nitpicky-voice", action: "warm" }).catch(() => {});
      }
      if (view === 4) await chrome.storage.local.set({ setupComplete: true });
      go(view + 1);
    } catch (e) { error = String(e); }
    finally { busy = advancing = false; }
  }
  onMount(() => {
    async function init() {
      const d = (globalThis as any).NitpickyDictationRoute.MODELS[0];
      const [memory, saved, files] = await Promise.all([
        catalog.readMemory(), chrome.storage.local.get({ acceptKey: "", setupComplete: false, engine: "" }),
        speechFilesIn(d.id).catch(() => []), refresh(), findRewriters(), status(),
      ]);
      accept = saved.acceptKey || "Alt+Enter";
      speech = hasAll(files, d.files);
      ram = memory?.capacity ?? null;
      engine = saved.engine;
      model = location.hash.startsWith("#models") ? pageModel() : grammarId;
      if (!location.hash && (saved.setupComplete || saved.engine.startsWith("tagger"))) location.replace("#models");
      loaded = true;
    }
    init().catch(e => { error = String(e); });
    addEventListener("hashchange", route);
    return () => removeEventListener("hashchange", route);
  });
  const slide = (node: Element) => fly(node, { x: 24 * direction, duration: prefersReducedMotion.current ? 0 : 260, opacity: 0 });
</script>

<div class="page">
  <header><Wordmark width={119} />{#if typeof view === "number"}<SetupProgress step={view} />{:else}<h1 class="where">Settings</h1>{/if}</header>
  <main bind:this={main}>
    {#if loaded}
      {#if typeof view !== "number"}
        <nav class="pages" aria-label="Settings">
          {#each PAGES as [hash, name] (hash)}<a href={hash} aria-current={view === hash || (hash === "#help" && String(view).startsWith("#fix-")) ? "page" : undefined}>{name}</a>{/each}
        </nav>
      {/if}
      {#key view}
        <div class="view" in:slide>
          {#if view === 1}
            <section class="intro">
              <h1 tabindex="-1">Welcome to Nitpicky</h1>
              <p class="lead">A grammar checker that runs on this computer and leaves your style alone. It can also rewrite a sentence when you ask{canDictate ? ", type what you say," : ""} and read your writing back to you.</p>
              <UseIcons />
            </section>
          {:else if view === 2}
            <UseCards {cards} bind:selected bind:chosen {ram} />
          {:else if view === 3}
            <ModelPlan {choices} {installed}>
              {#snippet children(m)}
                {#if m.use === "grammar"}
                  {#if installed(m.use) && !desk?.present}<span>Added</span>
                  {:else}<GetModel setup bind:busy selected={grammarId} {desk} {deskName} {grammarFiles} {largeFiles} onchanged={() => refresh(true)} />{/if}
                {:else if m.use === "dictation"}
                  <Dictation mode="files" bind:busy bind:added={speech} deskDictation={deskSpeech} />
                {:else if m.use === "rewrite"}
                  {#if rewriter}<span>{desk?.present ? "The desktop app has one" : "Running on this computer"}</span>
                  {:else if installed(m.use)}<span>Added</span>
                  {:else if canRewrite}<Rewriter setup={m.id as RewriterId} added={rewriters} bind:busy onchanged={findRewriters} />
                  {:else}
                    <span>Rewrites come from the Nitpicky desktop app. {#if MODELS_PUBLISHED}<a href={DESKTOP_HOME} target="_blank" rel="noreferrer">Get it</a>, start it{:else}Start it{/if}, then check again.</span>
                    <button type="button" onclick={status}>Check again</button>
                  {/if}
                {:else}
                  <span>The voice downloads when you continue.</span>
                {/if}
              {/snippet}
            </ModelPlan>
            {#if !desk?.present && pending.some(m => m.use === "grammar" || m.use === "dictation")}<p class="note">{folderNote()}</p>{/if}
          {:else if view === 4}
            <h1 tabindex="-1">Try it</h1>
            {#each choices as m (m.use)}
              <section class="trial panel" data-use={m.use}>
                {#if m.use === "grammar"}
                  <TryIt ready={grammar || !!desk?.present} />
                {:else if m.use === "dictation"}
                  <UseHead use="dictation" title={m.title} />
                  {#if !installed(m.use)}<p class="note">Add the speech model first.</p>{/if}
                  <Dictation mode="try" />
                {:else}
                  <UseHead use={m.use} title={m.title} />
                  <p>Select the sentence and click {m.use === "rewrite" ? "Rewrite" : "Read aloud"}.</p>
                  <textarea rows="2" aria-label={m.title} spellcheck="false">{m.use === "rewrite" ? "I am writing to let you know that I am able to meet on Friday." : "The last train leaves at six. Shall we walk to the station?"}</textarea>
                {/if}
              </section>
            {/each}
          {:else if view === 5}
            <section class="finish">
              <span class="big" class:wait={pending.length}><Icon name={pending.length ? "clock" : "check"} size={34} /></span>
              <h1 tabindex="-1">{pending.length ? "Some models still need to be added" : "Nitpicky is ready"}</h1>
              <ul class="panel done">
                {#each choices as m (m.use)}
                  <li>
                    <span class="badge"><Icon name={m.use} size={22} /></span>
                    <span class="what"><b>{m.title}</b>
                      {#if pending.includes(m)}<a href="#step-3">Add {m.name}</a>
                      {:else if m.use === "grammar"}<span>Alt+J opens a suggestion. {accept} accepts it.</span>
                      {:else if m.use === "dictation"}<span>Click the mic beside a text box.</span>
                      {:else}<span>Select text, then choose {m.use === "read" ? "Read aloud. The voice downloads the first time, so that can take a minute" : "Rewrite"}.</span>{/if}
                    </span>
                    <span class="state" class:wait={pending.includes(m)}><Icon name={pending.includes(m) ? "clock" : "check"} size={20} /><span class="sr">{pending.includes(m) ? "Still to add" : m.use === "read" ? "On" : "Added"}</span></span>
                  </li>
                {/each}
              </ul>
              <PinIt />
              <p>More models and options are in <a href="#models">Settings</a>.</p>
              <a href="#help">Help</a>
            </section>
          {:else if view === "#models"}
            <div class="panel"><GetModel bind:selected={model} bind:busy {inUse} {desk} {deskName} {grammarFiles} {largeFiles} onchanged={() => refresh(true)} /></div>
          {:else if view === "#rewriter"}
            <div class="panel"><Rewriter added={rewriters} inUse={rewriterInUse} server={!rewriter ? "" : desk?.present ? "desk" : "own"} {ram} bind:busy onchanged={findRewriters} /></div>
          {:else if view === "#preferences"}
            <div class="panel"><Extras /></div>
          {:else if view === "#dictation"}
            <div class="panel"><Dictation deskDictation={deskSpeech} /></div>
          {:else if view !== "#help"}
            <div class="panel"><Fix part={String(view).slice(5) as Part} /></div>
          {:else}
            <div class="panel"><Help /><Hero /></div>
          {/if}
        </div>
      {/key}
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
  </main>
  {#if loaded && typeof view === "number" && view < 5}
    <nav class="nav" aria-label="Setup">
      {#if view > 1}<button class="back" type="button" disabled={busy} onclick={() => go(Number(view) - 1)}>{@render arrow(true)}Back</button>{/if}
      <span class="hint" role="status">{view === 3 && pending.length ? "Add the missing models, or skip for now." : ""}</span>
      {#if view === 3 && pending.length}<button class="skip" data-activity={advancing ? "working" : undefined} type="button" disabled={busy} onclick={advance}>Skip</button>{/if}
      <button class="next" data-activity={advancing && (view !== 3 || !pending.length) ? "working" : undefined} type="button" disabled={busy || !selected.length || (view === 3 && !!pending.length)} onclick={advance}>
        {view === 1 ? "Get started" : view === 4 ? "Finish" : "Next"}{@render arrow(false)}
      </button>
    </nav>
  {/if}
</div>

{#snippet arrow(back: boolean)}
  <svg class:reverse={back} viewBox="0 0 20 20" aria-hidden="true"><path d="M3 10H17M11 4L17 10L11 16"/></svg>
{/snippet}

<style>
  :global(html) { scrollbar-gutter: stable; }  /* a longer step brings the scrollbar: the page must not move sideways then */
  .page { max-width: 924px; margin: auto; padding: var(--space-6) var(--space-5); }
  main { container: setup / inline-size; }
  header, .nav, button { display: flex; align-items: center; }
  header { height: 42px; margin-bottom: var(--space-6); justify-content: space-between; }
  header span, .where, p, .hint { color: var(--muted); }
  h1 { font-size: var(--text-2xl); margin: 0; letter-spacing: -.025em; line-height: 1.18; outline: none; }
  .where { font: inherit; letter-spacing: normal; }
  .intro { padding: var(--space-6) 0 var(--space-5); }
  .lead { margin: var(--space-3) 0 0; font-size: var(--text-md); max-width: 42ch; }
  .panel { background: var(--surface); padding: var(--space-4-5); border: 1px solid var(--line); border-radius: var(--radius-card); margin: var(--space-3) 0 var(--space-6); }
  .panel p { margin: var(--space-2) 0; }
  b, a { color: var(--ink); overflow-wrap: anywhere; }
  textarea { width: 100%; font: 16px/1.6 var(--font); background: var(--surface); color: var(--ink); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-3); }
  .big { display: grid; place-items: center; width: 64px; height: 64px; border-radius: 50%; margin-bottom: var(--space-3); background: var(--accepted); color: var(--ink); }
  .big.wait { background: color-mix(in srgb, var(--suggestion) 30%, transparent); }
  .done { list-style: none; padding: var(--space-1-5) var(--space-4-5); }
  .done li { display: flex; align-items: center; gap: var(--space-2); padding: var(--space-3) 0; }
  .done li + li { border-top: 1px solid var(--line); }
  .badge { flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 12px; background: color-mix(in srgb, var(--teal) 34%, transparent); color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
  .what { flex: 1; display: grid; gap: var(--space-1); min-width: 0; }
  .what span { color: var(--muted); font-size: var(--text-sm); }
  .state { color: var(--accepted-solid); }
  .state.wait { color: var(--muted); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .note { margin: var(--space-3) 0 0; font-size: var(--text-sm); }
  .pages { display: flex; flex-wrap: wrap; gap: var(--space-2) var(--space-5); border-bottom: 1px solid var(--line); margin-bottom: var(--space-5); }
  .pages a { padding: var(--space-2) 0; margin-bottom: -1px; border-bottom: 2.5px solid transparent; color: var(--muted); font-weight: 700; text-decoration: none; transition: color .15s ease; }
  .pages a:hover, .pages a[aria-current] { color: var(--ink); }
  .pages a[aria-current] { border-bottom-color: var(--ink); }
  .nav { gap: var(--space-4); margin-top: var(--space-6); }
  .hint { margin-left: auto; text-align: right; }
  button { gap: var(--space-2); background: none; border: 0; font: inherit; font-size: 15px; font-weight: 700; padding: 0; height: 44px; color: var(--ink); cursor: pointer; }
  .next { padding: 0 var(--space-5); background: var(--teal); color: var(--on-accent); border-radius: var(--radius-button); }
  button:disabled { opacity: .5; cursor: default; }
  button:hover:enabled { transform: translateY(-1px); }
  button:active:enabled { transform: scale(.98); }
  svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linejoin: round; stroke-linecap: round; }
  .reverse { transform: rotate(180deg); }
  @media (max-width: 540px) {
    .page { padding: var(--space-4); }
    .nav { flex-wrap: wrap; }
    .hint:not(:empty) { order: -1; flex-basis: 100%; text-align: left; }
    .skip { margin-left: auto; }
  }
</style>
