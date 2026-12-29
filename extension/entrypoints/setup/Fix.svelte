<script lang="ts">
  import { tick } from "svelte";
  import { TOPICS, runCheck, type Part } from "../../lib/browser-checks";
  import { DESKTOP_HOME } from "../../lib/release";
  import ReportProblem from "../../lib/ui/ReportProblem.svelte";
  import Troubleshoot from "../../lib/ui/Troubleshoot.svelte";
  // One troubleshooting page (setup.html#fix-<part>), under Help: its checks are lib/browser-checks.ts's.
  let { part }: { part: Part } = $props();
  let turn = $state(0), reporting = $state(false), title = $state<HTMLElement>();
  const version = chrome.runtime.getManifest().version;
  // The button on a failed check. One that changes something here runs the checks again.
  async function act(id: string) {
    const to = { "add-model": "#models", "open-dictation": "#dictation", "fix-model": "#fix-model" }[id];
    if (to) { location.hash = to; return; }
    if (id === "get-desktop") { window.open(DESKTOP_HOME, "_blank", "noreferrer"); return; }
    if (id === "turn-on") await chrome.storage.local.set({ enabled: true, checkWriting: true });
    // Asked here, on an extension page: the browser remembers the answer for dictation. Let go at once; a refusal shows in the checks.
    if (id === "allow-microphone") await navigator.mediaDevices.getUserMedia({ audio: true }).then((s) => s.getTracks().forEach((t) => t.stop()), () => {});
    turn++;
    title?.focus();
  }
  async function report() {
    reporting = true;
    await tick();
    document.getElementById("problem")?.focus();
  }
  async function send(problem: string) {
    const [{ engine, grammarVariant }, desk] = await Promise.all([chrome.storage.local.get({ engine: "tagger", grammarVariant: "standard" }), chrome.runtime.sendMessage({ type: "nitpicky-desk" }).catch(() => null)]);
    const model = desk?.present ? desk.model : (globalThis as any).NitpickyFeedback.modelId(engine, grammarVariant);
    return (await chrome.runtime.sendMessage({ type: "nitpicky-problem", problem, model })) === true;
  }
</script>

<section class="fix">
  <a class="back" href="#help">All help</a>
  <h2 tabindex="-1" bind:this={title}>{TOPICS[part].title}</h2>
  {#key turn}<Troubleshoot topic={TOPICS[part]} {version} run={(id) => runCheck(part, id)} onaction={act} copy={(text) => navigator.clipboard.writeText(text)} onreport={report} />{/key}
  {#if reporting}<div class="report"><h3>Report a problem</h3><ReportProblem {send} /></div>{/if}
</section>

<style>
  .fix { max-width: 640px; }
  .back { font-size: var(--text-sm); color: var(--muted); text-underline-offset: 3px; }
  h2 { margin: var(--space-3) 0 var(--space-2); font-size: 19px; outline: none; }
  h3 { margin: 0 0 var(--space-2); font-size: var(--text-base); }
  .report { margin-top: var(--space-6); }
</style>
