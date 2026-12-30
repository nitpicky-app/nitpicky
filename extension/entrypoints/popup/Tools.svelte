<script lang="ts">
  import type { Desk } from "../../lib/models";
  import Extras from "../../lib/ui/Extras.svelte";
  import { DESKTOP_HOME, MODELS_PUBLISHED } from "../../lib/release";
  import { canRewrite, catalog, size } from "../../lib/uses";
  import Toggle from "../../lib/ui/Toggle.svelte";
  // Tools, laid out as the desktop app's (desktop/app/ui/PopupTools.svelte): the rewriter, then the extras (Word lookup, Find sources, Read
  // aloud, the same component). The rewriter is the desktop app's (or the writer's llama-server) while that runs, else the one in this browser.
  let { ready, stored, status, desk, save }: {
    ready: boolean; stored: Record<string, any>; status: { running?: boolean; rewriter?: boolean; browserRewriter?: "2b" | "4b" | null } | null; desk: Desk; save: (values: Record<string, unknown>) => void;
  } = $props();
  const own = $derived(status?.browserRewriter);
  const state = $derived(!ready ? "Checking…" : status?.rewriter ? "Ready" : own ? "Starts when you use it" : canRewrite ? "Not added" : "Not running");
  const hint = $derived(!ready ? "" : desk.ownRewriter ? `Your own model (${desk.ownRewriter}), from the desktop app. Not tested by Nitpicky.` : status?.rewriter ? (desk.present ? "The desktop app's rewriter. Its larger one, Best, is picked in the desktop app's Tools." : "The rewriter on this computer's llama-server.")
    : own ? `The ${own.toUpperCase()} rewriter, in this browser. The first rewrite takes longer while it loads.`
    : canRewrite ? `Rewriting needs a model: a ${size(catalog.REWRITER.downloadGb * 1000)} download, once. It runs in this browser.` : desk.present ? "The desktop app has no rewriter yet. Add one in its Tools." : "Rewrites come from the Nitpicky desktop app. Open it to use them.");
  const voice = (message: Record<string, unknown>) => chrome.runtime.sendMessage({ type: "nitpicky-voice", ...message }).catch(() => {});
  // Turning Read aloud on warms the voice engine, and picking a voice plays a sample of it (as the old voice card did).
  function saveExtra(change: Record<string, unknown>) {
    save(change);
    if (change.readAloud === true) voice({ action: "warm" });
    if (typeof change.voice === "string") voice({ action: "say", voice: change.voice, text: "Hi, this is how I sound reading your writing." });
  }
</script>

<h2>Rewriter <small id="rewriter-state" data-activity={ready ? undefined : "loading"}>{state}</small></h2>
<div class="group">
  <Toggle id="rewriteFast" label="Fast rewrites" checked={stored.rewriteFast} onchange={(on) => save({ rewriteFast: on })}>One try and one retry instead of four versions: about twice as fast, with fewer good rewrites.</Toggle>
</div>
<p class="hint" id="rewriter-hint">{hint}{#if ready && !(desk.present && status?.rewriter)}{" "}{#if canRewrite}<a href="setup.html#rewriter" target="_blank" id="add-rewriter">{own ? "Change or remove it" : "Add the rewriter"}</a>{:else if MODELS_PUBLISHED && !desk.present}<a href={DESKTOP_HOME} target="_blank" rel="noreferrer">Get the desktop app</a>{/if}{/if}</p>

<h2>Extras</h2>
<Extras s={stored as any} save={saveExtra} />

<style>
  .group { background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  h2 { display: flex; align-items: center; justify-content: space-between; gap: var(--space-2); margin: var(--space-6) 0 var(--space-3); font-size: 11px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: var(--muted); }
  h2:first-child { margin-top: var(--space-1); }
  h2 small { text-transform: none; letter-spacing: 0; font-size: var(--text-xs); font-weight: 600; }
  a { color: var(--ink); }
  .hint { margin: var(--space-2) 0 0; color: var(--muted); font-size: var(--text-sm); overflow-wrap: anywhere; }
</style>
