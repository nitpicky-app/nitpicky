<script lang="ts">
  import Icon from "../../lib/ui/Icon.svelte";
  import { tick } from "svelte";
  import { view as swap, type Dir } from "../../lib/ui/motion";
  import type { Desk } from "../../lib/models";
  import { icon } from "../../lib/ui/icon";
  import UseSettings from "../../lib/ui/UseSettings.svelte";
  import { canDictate, canRewrite, writingDefault, type Use } from "../../lib/uses";
  import ListPage from "../../lib/ui/ListPage.svelte";
  import Toggle from "../../lib/ui/Toggle.svelte";
  import RulesList from "../../lib/ui/RulesList.svelte";
  import MemoryList from "../../lib/ui/MemoryList.svelte";
  import SentList from "./SentList.svelte";
  import ReportProblem from "../../lib/ui/ReportProblem.svelte";
  import DialectSetting from "../../lib/ui/DialectSetting.svelte";
  import Appearance from "./Appearance.svelte";
  import AcceptKey from "./AcceptKey.svelte";
  import ModelTab from "./ModelTab.svelte";
  import Sites from "./Sites.svelte";
  import Boxes from "./Boxes.svelte";
  import DictationSection from "./DictationSection.svelte";
  // Settings, laid out as the desktop app's (desktop/app/ui/PopupSettings.svelte): a short list, each row opening its own page (General, Model,
  // Dictation, Sites, Your words); the long lists (rules, words, ignored suggestions, what was sent) open from their page, and Back returns to it.
  // Turning Nitpicky on and off is the header's switch, on every tab. `page` is bound by the popup, so Home's Change model can open Model.
  let { ready, ram, ontools, page = $bindable(""), sites = $bindable(), hostname, pausedHere, summary, fromFile, alert, engine, stored, status, added, desk, save, ondesk, onpause, onengine, onreport }: {
    ready: boolean; ram?: number; ontools: () => void; page?: string; sites: { siteMode: "all" | "only"; paused: string[]; onlySites: string[] }; hostname: string; pausedHere: boolean;
    summary: string; fromFile: boolean; alert: boolean; engine: string; stored: Record<string, any>; status: { rewriter?: boolean; browserRewriter?: "2b" | "4b" | null } | null; added: { grammar: boolean; thorough: boolean };
    desk: Desk; ondesk: (desk: Desk) => void;
    save: (values: Record<string, unknown>) => void; onpause: (on: boolean) => void; onengine: (engine: string) => void; onreport: (text: string) => Promise<boolean>;
  } = $props();
  // Firefox asks the writer itself first (firefox.js). Saved at once, because its question can close the popup; nothing is sent without that yes (feedback.js).
  function share(on: boolean) {
    save({ shareFeedback: on });
    if (on) (globalThis as any).NitpickyDataConsent?.ask().catch(() => false).then((yes: boolean) => { if (!yes) save({ shareFeedback: false }); });
  }
  // The page Back returns to, for the lists that open from a page; every other page opens from Settings itself (the desktop's PARENT).
  const PARENT: Record<string, string> = { rules: "yours", words: "yours", ignored: "yours", sent: "general" };
  // A page opened slides in from the right, Back slides it out; focus goes to the new page's title, or back to the row it came from.
  let dir = $state<Dir>("fade");
  async function goto(next: string, from = "") {
    dir = from ? "pop" : "push";
    page = next;
    await tick();
    document.querySelector<HTMLElement>(".panels")?.scrollTo({ top: 0 });
    const view = document.querySelector(`[data-view="${next || "settings"}"]`);
    const at = view?.querySelector<HTMLElement>(from ? `#open-${from}` : "h1");
    if (at && !from) at.tabIndex = -1;
    at?.focus({ preventScroll: !from });
  }
  const back = () => page && goto(PARENT[page] ?? "", page);

  const listed = $derived(sites.siteMode === "only" ? sites.onlySites.length : sites.paused.length);
  const sitesLine = $derived(sites.siteMode === "only" ? `Only on ${listed} ${listed === 1 ? "site" : "sites"}` : listed ? `Everywhere, except ${listed} ${listed === 1 ? "site" : "sites"}` : "Everywhere");
  const route = (globalThis as any).NitpickyDictationRoute;
  const dictation = $derived(route.normalize(stored.dictation));
  const count = (list: unknown[] | undefined) => (list?.length ? ` (${list.length})` : "");
  const changedRules = $derived(Object.keys(stored.rules ?? {}).length);
  const rows = $derived<[string, string, string][]>([
    ["general", "General", "What you use, shortcuts, look and sharing"],
    ["model", "Model", ready ? summary : "Checking…"],
    ...(canDictate ? [["dictation", "Dictation", dictation.on ? "On" : "Off"] as [string, string, string]] : []),
    ["sites", "Sites", sitesLine],
    ["yours", "Your words", "Spelling, rules and the words you added"],
    ["report", "Report a problem", "Something missed, wrong or broken"],
  ]);
  let openError = $state("");
  let needsFolder = $state(false);
  $effect(() => {
    if (!ready || !needsFolder) return;
    needsFolder = false;
    if (!desk.present && !added.grammar) Promise.resolve(chrome.tabs.create({ url: "setup.html#models-" + writingDefault(ram) })).catch((e) => (openError = String(e)));
  });
  function change(use: Use, on: boolean) {
    if (use === "grammar") {
      save({ checkWriting: on });
      needsFolder = on;
    } else if (use === "rewrite") save({ rewriteEnabled: on });
    else if (use === "read") {
      save({ readAloud: on });
      if (on) chrome.runtime.sendMessage({ type: "nitpicky-voice", action: "warm" }).catch(() => {});
    } else save({ dictation: { ...dictation, on } });
  }
</script>

{#key page}
<div class="view" data-view={page || "settings"} in:swap={() => ({ dir })} out:swap={() => ({ dir })}>
{#if page === "general"}
  <ListPage title="General" backId="page-back" onback={back}>
    {#if openError}<p role="alert">{openError}</p>{/if}
    <UseSettings app="extension" {ram} {change}
      enabled={{ grammar: stored.checkWriting, rewrite: stored.rewriteEnabled, dictation: dictation.on, read: stored.readAloud }} />
    <h2>Shortcuts</h2>
    <AcceptKey {stored} {save} />
    <h2>Look</h2>
    <Appearance {stored} {save} />
    {#if fromFile}
    <h2>Updates</h2>
    <div class="group"><Toggle id="updateCheck" label="Tell me when a new version is out" checked={stored.updateCheck} onchange={(on) => save({ updateCheck: on })}>Asks GitHub for the newest version number, at most once a day, when you open this popup. Nothing about you or your writing goes with it, and it never installs anything.</Toggle></div>
    {/if}
    <h2>Sharing</h2>
    <div class="group"><Toggle id="shareFeedback" label="Share suggestions to help improve Nitpicky" checked={stored.shareFeedback ?? false} onchange={share}>Sends the sentence, the suggestion and whether you accepted or rejected it, with the rule and model and the app and version. Emails, links, @handles and numbers are masked first, and nothing is sent from password boxes, private windows or sites Nitpicky doesn't check. Reports are kept private and used only to test and train Nitpicky. Only totals are ever published.</Toggle></div>
    <button class="row" id="open-sent" type="button" onclick={() => goto("sent")}><span>See what's been sent{count(stored.sentReports)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
  </ListPage>
{:else if page === "model"}
  <ListPage title="Model" backId="page-back" onback={back}>
    <h2 id="settings-model" tabindex="-1" data-activity={ready ? undefined : "loading"}>Grammar {#if ready}<small id="model-summary" class:alert>{summary}</small>{/if}</h2>
    {#if ready}<ModelTab {engine} grammarVariant={stored.grammarVariant} {added} {desk} {onengine} {ondesk} />{/if}
    <div class="links"><a class="link-button" href="setup.html#models" target="_blank" id="open-setup"><span use:icon={"rocket"}></span>Manage models</a></div>
    <h2>Rewriter</h2>
    <button class="row" id="open-rewriter" type="button" onclick={ontools}><span>Rewriter<small>{status?.rewriter ? (desk.present ? "The desktop app's" : "Ready") : status?.browserRewriter ? `${status.browserRewriter.toUpperCase()}, in this browser` : canRewrite ? "Not added" : "Not running"}</small></span><span class="go"><Icon name="chevron" size={16} /></span></button>
  </ListPage>
{:else if page === "dictation"}
  <ListPage title="Dictation" backId="page-back" onback={back}>
    <DictationSection {stored} {desk} {save} />
    {#if ready && dictation.on && !desk.dictation?.on}<a class="link-button" href="setup.html#dictation" target="_blank">Add the dictation model</a>{/if}
  </ListPage>
{:else if page === "sites"}
  <ListPage title="Sites" backId="sites-back" intro="Choose which sites Nitpicky checks." onback={back}>
    <div class="group"><Toggle id="paused" label="Pause on this site" checked={pausedHere} disabled={!hostname} onchange={onpause}><span id="host">{hostname || "Not available on this page"}</span></Toggle></div>
    <Sites bind:sites {hostname} {save} />
    <Boxes {stored} {save} />
  </ListPage>
{:else if page === "yours"}
  <ListPage title="Your words" backId="page-back" onback={back}>
    <h2>Spelling</h2>
    <DialectSetting {stored} comma {save} />
    <h2>Words and rules</h2>
    <button class="row" id="open-words" type="button" onclick={() => goto("words")}><span>Added words{count(stored.dictionary)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
    <button class="row" id="open-ignored" type="button" onclick={() => goto("ignored")}><span>Ignored suggestions{count(stored.ignored)}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
    <button class="row" id="open-rules" type="button" onclick={() => goto("rules")}><span>Customize rules{#if changedRules}<small>{changedRules} changed from the default</small>{/if}</span><span class="go"><Icon name="chevron" size={16} /></span></button>
  </ListPage>
{:else if page === "report"}
  <ListPage title="Report a problem" backId="page-back" intro="Something missed, marked by mistake or broken? Tell us what happened." onback={back}><ReportProblem send={onreport} /></ListPage>
{:else if page === "rules"}
  <ListPage title="Customize rules" backId="rules-back" onback={back}><RulesList {stored} {save} /></ListPage>
{:else if page === "words" || page === "ignored" || page === "sent"}
  <ListPage title={page === "words" ? "Added words" : page === "sent" ? "What's been sent" : "Ignored suggestions"} backId="memory-back" onback={back}>
    {#if page === "sent"}<SentList {stored} {save} />{:else}<MemoryList kind={page} {stored} {save} />{/if}
  </ListPage>
{:else}
  <div class="group list">
    {#each rows as [id, name, about] (id)}
      <button class="row" id="open-{id}" type="button" onclick={() => goto(id)}><span><b>{name}</b><small class:bad={id === "model" && alert}>{about}</small></span><span class="go"><Icon name="chevron" size={16} /></span></button>
    {/each}
  </div>
  <div class="links"><a class="link-button" href="setup.html#help" target="_blank" id="open-help"><span use:icon={"circle-question-mark"}></span>Help</a></div>
{/if}
</div>
{/key}

<style>
  .view { grid-area: 1 / 1; min-height: 0; }
  .group, .row { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  h2 { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: var(--space-6) 0 var(--space-3); font-size: 11px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: var(--muted); outline: none; }
  h2 small { text-transform: none; letter-spacing: 0; font-size: var(--text-xs); font-weight: 600; }
  h2 small.alert { color: var(--error); }
  .row { display: flex; align-items: center; justify-content: space-between; padding-block: var(--space-3); gap: var(--space-2); width: 100%; min-height: 44px; font: inherit; color: var(--ink); font-weight: 600; text-align: left; cursor: pointer; }
  .group + .row, :global(.group) + .row { margin-top: var(--space-4); }
  .row + .row { margin-top: var(--space-2); }
  .list .row { margin: 0; padding-inline: 0; background: none; border-width: 0; border-radius: 0; }
  .list .row + .row { border-top-width: 1px; }
  .row span:first-child { display: flex; flex-direction: column; gap: var(--space-1); }
  .row small { color: var(--muted); font-size: var(--text-sm); font-weight: 400; line-height: 1.35; }
  .row small.bad { color: var(--error); }
  .go { display: flex; color: var(--muted); transition: transform var(--t-press) var(--ease-out); }
  .row:hover .go { transform: translateX(3px); }
  .links { display: flex; align-items: center; gap: var(--space-2); margin-top: var(--space-4); }
  .link-button { display: inline-flex; align-items: center; gap: var(--space-1-5); padding: var(--space-1-5) var(--space-3); border-radius: var(--radius-button); color: var(--ink); font-size: 13px; font-weight: 700; text-decoration: none; transition: background-color .15s; }
  .link-button:hover { background: var(--surface-sunk); }
  .link-button span { display: inline-flex; } .link-button :global(svg) { width: 1.05em; height: 1.05em; }
</style>
