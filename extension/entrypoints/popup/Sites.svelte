<script lang="ts">
  import { icon } from "../../lib/ui/icon";
  import Toggle from "../../lib/ui/Toggle.svelte";
  // "Check new sites by default" (siteMode "all" = on, "only" = off) and one searchable list of the sites turned on or off, each with
  // an on/off switch and Remove, and Export. The list logic is writing-tools.js (siteRows, setSite, removeSite), which a node test runs.
  let { sites = $bindable(), hostname, save }: {
    sites: { siteMode: "all" | "only"; paused: string[]; onlySites: string[] }; hostname: string; save: (values: Record<string, unknown>) => void;
  } = $props();
  const tools = (globalThis as any).NitpickyTools;
  let message = $state(""), input = $state(""), query = $state("");
  const only = $derived(sites.siteMode === "only");
  const rows = $derived<{ site: string; on: boolean }[]>(tools.siteRows(sites, query));
  const anyOn = $derived(sites.onlySites.length > 0);
  const current = $derived(hostname ? tools.bareHost(hostname) : "");
  const canAddCurrent = $derived(!!current && !tools.siteRows(sites).some((r: { site: string }) => tools.siteMatches(hostname, r.site)));
  function apply(next: { paused: string[]; onlySites: string[] }) { sites.paused = next.paused; sites.onlySites = next.onlySites; save(next); }
  function add(site: string) {
    if (tools.siteRows(sites).some((r: { site: string }) => r.site === site)) { message = `${site} is already on the list.`; return; }
    message = "";
    apply(tools.setSite(sites, site, tools.newSiteIsOn(sites)));
  }
  function submit(event: SubmitEvent) {
    event.preventDefault();
    // The field's own value, not only the bound copy: autofill and pasted text can change it without an input event.
    const field = (event.currentTarget as HTMLFormElement).querySelector<HTMLInputElement>("#site-input");
    const site = tools.siteFromInput(field?.value ?? input);
    if (!site) { message = "That doesn't look like a site. Try something like example.com."; return; }
    input = "";
    if (field) field.value = "";
    add(site);
  }
  function setDefault(on: boolean) { sites.siteMode = on ? "all" : "only"; message = ""; save({ siteMode: sites.siteMode }); }
  function exportFile() {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([tools.sitesToText(tools.siteRows(sites))], { type: "text/plain" }));
    link.download = "nitpicky-sites.txt";
    message = "Starting export…";
    link.click();
    URL.revokeObjectURL(link.href);
    setTimeout(() => { if (message === "Starting export…") message = ""; }, 1500);
  }
</script>

<div class="group">
  <Toggle id="new-sites" label="Check new sites by default" checked={!only} onchange={setDefault}>
    {only ? "Nitpicky only runs on the sites you turn on below." : "Nitpicky runs everywhere except the sites you turn off below."}
  </Toggle>
</div>
<p class="title" id="site-list-title">Sites</p>
<input id="site-search" class="search" type="search" placeholder="Search" aria-label="Search sites" bind:value={query} />
<ul id="site-list">
  {#each rows as { site, on } (site)}
    <li>
      <span class="name">{site}</span>
      <input class="switch" type="checkbox" aria-label="Check {site}" checked={on} onchange={(e) => apply(tools.setSite(sites, site, e.currentTarget.checked))} />
      <button type="button" aria-label="Remove {site}" onclick={() => apply(tools.removeSite(sites, site))}><span use:icon={"x"}></span></button>
    </li>
  {/each}
</ul>
<p id="site-empty" class:warn={only && !anyOn && !query}>{rows.length ? "" : query ? "Nothing matches." : only ? "Nitpicky won't run anywhere until you turn a site on." : "No sites listed yet."}</p>
<form id="site-form" onsubmit={submit}><input id="site-input" placeholder="example.com" aria-label="Add a site" bind:value={input} /><button type="submit">Add</button></form>
<p id="site-message" role="status">{message}</p>
<div class="more">
  <button id="add-current" type="button" hidden={!canAddCurrent} onclick={() => add(current)}><span id="add-current-name">{current ? `Add ${current}` : ""}</span></button>
  <button id="sites-export" type="button" disabled={!tools.siteRows(sites).length} onclick={exportFile}>Export</button>
</div>

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  :global(.group) + .group { margin-top: var(--space-3); }
  .title { margin: var(--space-6) 0 var(--space-2); font-size: var(--text-sm); font-weight: 700; color: var(--muted); }
  .search { width: 100%; box-sizing: border-box; font: inherit; padding: var(--space-1-5) var(--space-3); margin-bottom: var(--space-2); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  ul { margin: 0; padding: 0; list-style: none; max-height: 220px; overflow-y: auto; }
  li { display: flex; align-items: center; gap: var(--space-2); padding: var(--space-3) 0; border-top: 1px solid var(--line); }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  li button { background: none; border: 0; color: var(--muted); cursor: pointer; display: inline-flex; } li :global(svg) { width: 1em; height: 1em; }
  #site-empty { margin: var(--space-2) 0; font-size: var(--text-sm); color: var(--muted); } #site-empty.warn { color: var(--error); }
  form { display: flex; gap: var(--space-2); }
  #site-input { flex: 1; font: inherit; padding: var(--space-1-5) var(--space-2); border-radius: 8px; border: 1px solid var(--line); background: var(--surface); color: var(--ink); }
  form button, #add-current, #sites-export { font: inherit; font-weight: 700; padding: var(--space-1-5) var(--space-3); border: 0; border-radius: 8px; background: var(--teal); color: var(--on-accent); cursor: pointer; }
  .more { display: flex; gap: var(--space-2); flex-wrap: wrap; margin-top: var(--space-4); }
  #add-current, #sites-export { background: var(--surface-sunk); color: var(--ink); }
  #sites-export:disabled { opacity: 0.5; cursor: default; }
  #add-current[hidden] { display: none; }
  #site-message { margin: var(--space-2) 0; font-size: var(--text-sm); color: var(--muted); min-height: 1em; }
</style>
