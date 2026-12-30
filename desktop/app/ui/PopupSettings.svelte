<script lang="ts">
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { onMount } from "svelte";
  import { fade } from "svelte/transition";
  import type { Info } from "../../../extension/lib/speed";
  import { compareFor, figureFor, loadInfo } from "./speed";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import { MODELS_PUBLISHED } from "../../../extension/lib/release";
  import Disclosure from "../../../extension/lib/ui/Disclosure.svelte";
  import Download from "../../../extension/lib/ui/Download.svelte";
  import ModelCard from "../../../extension/lib/ui/ModelCard.svelte";
  import SpeedNote from "../../../extension/lib/ui/SpeedNote.svelte";
  import Toggle from "../../../extension/lib/ui/Toggle.svelte";
  import AppsList from "./AppsList.svelte";
  import { downloadModel } from "./modelDownload";
  import DialectChoice from "./DialectChoice.svelte";
  import DictationSettings from "./DictationSettings.svelte";
  import GpuSwitch from "./GpuSwitch.svelte";
  import OwnModel from "./OwnModel.svelte";
  import ListPage from "../../../extension/lib/ui/ListPage.svelte";
  import ReportProblem from "../../../extension/lib/ui/ReportProblem.svelte";
  import { deskCards, type ModelId } from "./models";
  // This computer's speed for the cards under "Compare the models", with the compare line and Test again under them (the setup window's list has the same SpeedNote).
  let info = $state<Info | null>(null), testing = $state(false);
  onMount(async () => { info = await loadInfo(); });
  async function again() { testing = true; info = (await loadInfo(true)) ?? info; testing = false; }
  import UseSettings from "../../../extension/lib/ui/UseSettings.svelte";
  import { writingDefault, type Use } from "../../../extension/lib/uses";
  import { DICTATION, appsLine, rewriterPace, type Page, type Settings, type Status } from "./popupView";
  import { recordShortcut } from "./shortcuts";

  // Settings: a short list, each row opening its own page (General, Model, Dictation, Apps, Your words). Pausing is the header's switch, on every tab.
  // The long lists (rules, words, ignored suggestions, boxes, what was sent) open from their page as pages of their own (`onpage`; Popup.svelte's
  // PARENT says which page Back returns to). Every change is saved at once through `save`.
  let { s, page, status, busy, autostart, starting, recent, setAutostart, save, run, onpage, onback, ontools, onsetup, onreport, sentCount = 0 }: {
    run: <T>(work: () => Promise<T>) => Promise<T>; sentCount?: number; s: Settings; page: string; status: Status | null; busy: boolean; autostart: boolean; starting: boolean; recent: string | null; setAutostart: (on: boolean) => void; save: (change: Partial<Settings>) => void;
    onpage: (page: Page) => void; onback: () => void; ontools: () => void; onsetup: () => void; onreport: (text: string) => Promise<boolean>;
  } = $props();

  const KEYS = [
    ["accept_shortcut", "Accept a suggestion", "Applies the one at your cursor, or the next one."],
    ["check_shortcut", "Check the selection", ""],
    ["pause_shortcut", "Pause and resume", ""],
  ] as const;
  const PATHS = [
    ["grammar_dir", "Grammar folder", ""],
    ["model_dir", "Model folder", ""],
    ["llama_server", "llama-server", "Empty: the one that comes with Nitpicky"],
  ] as const;
  const why = (id: Settings["grammar_model"]) => status?.missing.find(([m]) => m === id)?.[1] ?? (id === "deberta-large" && status && !status.deberta ? "its file isn't here" : undefined);
  let fetching = $state(false), got = $state<Partial<Record<ModelId, string>>>({}); // a model's download: one at a time, and what went wrong with each
  const name = $derived(s.grammar_model === "own" ? "Your own model" : (deskCards(true).find((m) => m.id === s.grammar_model)?.name ?? ""));
  const cards = $derived(deskCards(true));
  const changedRules = $derived(Object.keys(s.rules ?? {}).length);
  const count = (list: unknown[] | undefined) => (list?.length ? ` (${list.length})` : "");
  const fadeMs = $derived(ms(180));
  const enabled = $derived({ grammar: s.checkWriting !== false, rewrite: s.rewriteEnabled !== false, read: s.readAloud });
  const rows = $derived<[Page, string, string][]>([
    ["general", "General", "What you use, shortcuts, look and sharing"],
    ["model", "Model", s.checkWriting !== false && why(s.grammar_model) ? `${name} isn't set up` : name],
    ["dictation", "Dictation", s.dictation?.on ? "On" : "Off"],
    ["apps", "Apps", appsLine(s)],
    ["yours", "Your words", "Spelling, rules and the words you added"],
    ["trouble", "Nothing gets underlined?", "Find out why"],
    ["report", "Report a problem", "Something missed, wrong or broken"],
  ]);

  const choose = (id: ModelId) => {
    if (!busy) save({ grammar_model: id });
  };
  function path(key: (typeof PATHS)[number][0], value: string) {
    const v = value.trim();
    save({ [key]: key === "llama_server" ? v || null : v });
  }
  function record(e: KeyboardEvent, key: (typeof KEYS)[number][0]) {
    const keys = recordShortcut(e);
    if (keys && keys !== s[key]) save({ [key]: keys });
  }
  function change(use: Use, on: boolean) {
    if (use === "grammar") {
      const offer = on && why(s.grammar_model) ? writingDefault(info?.machine?.ramGb) : null;
      save({ checkWriting: on, ...(offer && { grammar_model: offer }) });
    } else if (use === "rewrite") save({ rewriteEnabled: on });
    else if (use === "read") save({ readAloud: on });
    else save({ dictation: { ...DICTATION, ...s.dictation, on } });
  }
</script>

{#if page === "general"}
  <ListPage title="General" {onback}>
    <fieldset disabled={busy}>
      <UseSettings app="desktop" ram={info?.machine?.ramGb} {change} {enabled} />
      <div class="group"><Toggle id="autostart" disabled={starting} label="Start with Windows" checked={autostart} onchange={setAutostart}>Opens Nitpicky in the tray when you sign in.</Toggle></div>

      <h2>Shortcuts</h2>
      <div class="group">
        {#each KEYS as [key, label, about] (key)}
          <label class="keyrow"><span>{label}{#if about}<small>{about}</small>{/if}</span><input class="keys" readonly value={s[key]} onkeydown={(e) => record(e, key)} aria-label="{label} shortcut" aria-describedby="keys-hint" /></label>
        {/each}
        <div class="keyrow"><span>Next suggestion<small>Opens the next card. Fixed.</small></span><kbd>Alt+J</kbd></div>
      </div>
      <p class="hint" id="keys-hint">Click a shortcut, then press the new keys. Each needs Ctrl, Alt or the Windows key.</p>

      <h2>Look</h2>
      <div class="group">
        <label class="keyrow"><span>Theme<small>For the pill, cards and this popup. Match the app takes the light or dark of the app you write in.</small></span>
          <select id="theme" value={s.theme} onchange={(e) => save({ theme: e.currentTarget.value as Settings["theme"] })}>
            <option value="match">Match the app</option><option value="light">Light</option><option value="dark">Dark</option>
          </select></label>
        <Toggle id="alwaysWordCount" label="Always show word and character count" checked={s.alwaysWordCount} onchange={(on) => save({ alwaysWordCount: on })}>The pill shows it after the suggestion count.</Toggle>
      </div>

      <h2>Updates</h2>
      <div class="group"><Toggle id="updateCheck" label="Tell me when a new version is out" checked={s.updateCheck} onchange={(on) => save({ updateCheck: on })}>Asks GitHub for the newest version number, at most once a day, when you open this popup. Nothing about you or your writing goes with it, and it never installs anything.</Toggle></div>

      <h2>Sharing</h2>
      <div class="group"><Toggle id="shareFeedback" label="Share suggestions to help improve Nitpicky" checked={s.shareFeedback ?? false} onchange={(on) => save({ shareFeedback: on })}>Sends the sentence, the suggestion and whether you accepted or rejected it, with the rule and model and the app and version. Emails, links, @handles and numbers are masked first, and nothing is sent from password boxes, private windows or apps Nitpicky doesn't check. Reports are kept private and used only to test and train Nitpicky. Only totals are ever published.</Toggle></div>
      <button class="row" id="open-sent" type="button" onclick={() => onpage("sent")}><span>See what's been sent{sentCount ? ` (${sentCount})` : ""}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
    </fieldset>
  </ListPage>
{:else if page === "model"}
  <ListPage title="Model" {onback}>
    <fieldset disabled={busy}>
      <h2>Grammar {#if busy}<small data-activity="working">Applying…</small>{:else}<small in:fade={{ duration: fadeMs }}>{name}</small>{/if}</h2>
      <div class="group" role="radiogroup" aria-label="Grammar model">
        {#each cards as m (m.id)}
          {@const reason = why(m.id)}
          <div class="model-choice">
            <label class="choice" class:missing={reason}>
              <span><b>{m.name}<i>{m.tag}</i></b><small>{m.suits}</small></span>
              <input class="radio" type="radio" name="grammar-model" value={m.id} checked={s.grammar_model === m.id} onchange={() => choose(m.id)} />
            </label>
            {#if reason}
              <div transition:fold>
                <p class={s.grammar_model === m.id ? "note" : "hint"}>{MODELS_PUBLISHED ? "Not on this computer yet." : `Not set up: ${reason}.`}{s.grammar_model === m.id && m.id !== "standard" ? " Standard is used until it is." : ""}</p>
                {#if MODELS_PUBLISHED}<p class="get"><Download label="Download {m.name}" disabled={fetching} bind:busy={fetching} bind:note={() => got[m.id] ?? "", (v) => (got[m.id] = v)} start={(progress, signal) => downloadModel(m.id, progress, signal)} /></p>{/if}
                {#if got[m.id]}<p class="note" role="alert">{got[m.id]}</p>{/if}
              </div>
            {/if}
          </div>
        {/each}
        <OwnModel job="grammar" {s} reason={why("own")} {run} />
      </div>
      <div class="group"><GpuSwitch section="grammar" choice={s.grammarGpu} watch={s.grammar_model + (s.ownGrammar?.path ?? "")} {run} {save} /></div>
      <Disclosure label="Compare the models">
        <div class="models">
          {#each cards as m (m.id)}<ModelCard model={m} compact selected={s.grammar_model === m.id} speedHere={figureFor(m, info)} onselect={choose} />{/each}
        </div>
        <SpeedNote line={compareFor(info)} busy={testing} onagain={again} />
      </Disclosure>
      <div class="links">
        <button class="link-button" id="get-models" type="button" onclick={onsetup}>Get models</button>
        <button class="link-button" id="change-folder" type="button" onclick={onsetup}>Change model folder</button>
      </div>
      <Disclosure label="Folders and llama-server">
        <div class="paths">
          {#each PATHS as [key, label, placeholder] (key)}
            <label><span>{label}</span><input value={s[key] ?? ""} {placeholder} spellcheck="false" onchange={(e) => path(key, e.currentTarget.value)} /></label>
          {/each}
          <p class="hint">Type or paste a path, then press Enter.</p>
        </div>
      </Disclosure>

      <h2>Rewriter</h2>
      <button class="row" id="open-rewriter" type="button" onclick={ontools}><span>Rewriter<small>{rewriterPace(s)}</small></span><span class="go"><Icon name="chevron" size={16} /></span></button>
    </fieldset>
  </ListPage>
{:else if page === "dictation"}
  <ListPage title="Dictation" {onback}>
    <fieldset disabled={busy}>
      <UseSettings title="" app="desktop" ram={info?.machine?.ramGb} {change} enabled={{ dictation: !!s.dictation?.on }} />
      <DictationSettings {s} {busy} {save} {run} />
    </fieldset>
  </ListPage>
{:else if page === "apps"}
  <ListPage title="Apps" intro="Choose which apps Nitpicky checks." {onback}>
    <AppsList {s} {recent} {save} />
    <h2>Text boxes</h2>
    <button class="row" id="open-boxes" type="button" onclick={() => onpage("boxes")}><span>Boxes turned off{count(s.boxes)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
  </ListPage>
{:else if page === "yours"}
  <ListPage title="Your words" {onback}>
    <fieldset disabled={busy}>
      <h2>Spelling</h2>
      <DialectChoice {s} disabled={busy} comma {save} />

      <h2>Words and rules</h2>
      <button class="row" id="open-words" type="button" onclick={() => onpage("words")}><span>Added words{count(s.dictionary)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
      <button class="row" id="open-ignored" type="button" onclick={() => onpage("ignored")}><span>Ignored suggestions{count(s.ignored)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
      <button class="row" id="open-rules" type="button" onclick={() => onpage("rules")}><span>Customize rules{#if changedRules}<small transition:fade={{ duration: fadeMs }}>{changedRules} changed from the default</small>{/if}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
    </fieldset>
  </ListPage>
{:else if page === "report"}
  <ListPage title="Report a problem" intro="Something missed, marked by mistake or broken? Tell us what happened." {onback}><ReportProblem send={onreport} /></ListPage>
{:else}
  <div class="group list">
  {#each rows as [id, name, about] (id)}
    <button class="row" id="open-{id}" type="button" onclick={() => onpage(id)}><span><b>{name}</b><small class:bad={id === "model" && about.endsWith("set up")}>{about}</small></span><span class="go"><Icon name="chevron" size={16} /></span></button>
  {/each}
  </div>
{/if}

<style>
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    min-width: 0;
  }
  fieldset > :global(h2:first-child) {
    margin-top: var(--space-4);
  }
  .group + .group,
  fieldset > :global(.group + .group) {
    margin-top: var(--space-2);
  }
  .group > :global(* + *) {
    border-top: 1px solid var(--line);
  }
  .group,
  .row {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius-card);
    padding: var(--space-1-5) var(--space-4-5);
  }
  h2 {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin: var(--space-6) 0 var(--space-3);
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    outline: none;
  }
  h2 small {
    text-transform: none;
    letter-spacing: 0;
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .models {
    display: grid;
    gap: var(--space-2);
    padding-top: var(--space-2);
  }
  .choice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 48px;
    padding: var(--space-3) 0;
    cursor: pointer;
  }
  .choice.missing span {
    opacity: 0.7;
  }
  .choice span {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .choice i {
    margin-left: var(--space-2);
    font-style: normal;
    font-size: var(--text-xs);
    font-weight: 700;
    padding: calc(var(--space-1) / 4) var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--teal);
    color: var(--on-accent);
  }
  .choice small {
    color: var(--muted);
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .choice input {
    flex: none;
    accent-color: var(--ink);
  }
  .note {
    margin: 0 0 var(--space-2);
    font-size: var(--text-xs);
    color: var(--error);
    overflow-wrap: anywhere;
  }
  .links {
    display: flex;
    gap: var(--space-1);
    margin: var(--space-4) 0 var(--space-3) calc(-1 * var(--space-3));
  }
  .link-button {
    padding: var(--space-1-5) var(--space-3);
    background: none;
    border: 0;
    border-radius: var(--radius-button);
    font: inherit;
    font-size: 13px;
    font-weight: 700;
    color: var(--ink);
    cursor: pointer;
    transition: background-color 0.15s;
  }
  .link-button:hover {
    background: var(--surface-sunk);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-block: var(--space-3);
    gap: var(--space-2);
    width: 100%;
    min-height: 44px;
    font: inherit;
    color: var(--ink);
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }
  .group + .row {
    margin-top: var(--space-4);
  }
  .row + .row {
    margin-top: var(--space-2);
  }
  .list .row {
    margin: 0;
    padding-inline: 0;
    background: none;
    border-width: 0;
    border-radius: 0;
  }
  .list .row + .row {
    border-top-width: 1px;
  }
  .row span:first-child {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .row small,
  .keyrow small {
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 400;
    line-height: 1.35;
  }
  .row small.bad {
    color: var(--error);
  }
  .go {
    display: flex;
    color: var(--muted);
    transition: transform var(--t-press) var(--ease-out);
  }
  .row:hover .go {
    transform: translateX(3px);
  }
  .keyrow {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: 48px;
    padding: var(--space-3) 0;
  }
  .keyrow + .keyrow {
    border-top: 1px solid var(--line);
  }
  .keyrow span {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .keys,
  kbd {
    flex: none;
    width: 128px;
    box-sizing: border-box;
    font: inherit;
    padding: var(--space-1-5) var(--space-2);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--page);
    color: var(--ink);
    text-align: center;
    font-weight: 700;
  }
  .keys {
    cursor: pointer;
    caret-color: transparent;
    transition: border-color 0.15s;
  }
  .keys:focus {
    border-color: var(--ink);
  }
  kbd {
    border-style: dashed;
    color: var(--muted);
  }
  select {
    flex: none;
    font: inherit;
    padding: var(--space-1-5);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--page);
    color: var(--ink);
  }
  .hint {
    margin: var(--space-2) 0 0;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .paths {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3) 0 var(--space-1);
  }
  .paths label {
    display: grid;
    gap: var(--space-2);
    font-size: var(--text-sm);
    font-weight: 700;
  }
  .paths input {
    font: inherit;
    font-weight: 400;
    font-size: var(--text-sm);
    padding: var(--space-1-5) var(--space-2);
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
  }
</style>
