<script lang="ts">
  import { fade } from "svelte/transition";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Count from "../../../extension/lib/ui/Count.svelte";
  import Disclosure from "../../../extension/lib/ui/Disclosure.svelte";
  import { fold, ms } from "../../../extension/lib/ui/motion";
  import UpdateLine from "../../../extension/lib/ui/UpdateLine.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { version } from "../src-tauri/tauri.conf.json";
  import { appLabel } from "./apps";
  import { failureRows, hero, otherNotices, type Now, type Part, type Settings, type Status } from "./popupView";

  // Home (the extension's Home, for the desktop app): what Nitpicky is doing now, the app it is checking and its suggestion count, Pause or
  // Resume and the status behind it (Quit is in the popup's header, on every tab). The hero says things in the extension's order (popupView.ts).
  let { s, status, now, open, onpause, onsetup, onreport, ontrouble }: {
    open: boolean; // the popup is showing
    s: Settings | null;
    status: Status | null; now: Now; onpause: (paused: boolean) => void; onsetup: () => void; onreport: () => void; ontrouble: (part: Part) => void;
  } = $props();

  const h = $derived(hero(s, status, now));
  const fadeMs = $derived(ms(150));
  const icon = (globalThis as unknown as { NitpickyIcons: { html(name: string): string } }).NitpickyIcons.html;
  const act = () => (h.button === "Get models" ? onsetup() : onpause(h.button === "Pause"));
</script>

<div class="home">
  <!-- Report a problem sits on the top line, where it shows without scrolling. -->
  <div class="site">
    <span id="app-now">{appLabel(now.app) ?? "No app yet"}</span>
    <button class="report" id="report-problem" type="button" onclick={onreport}>Report a problem</button>
  </div>

  <section class="hero" data-state={h.kind} aria-live="polite">
    {#if h.kind === "counts"}
      <div class="big" in:fade={{ duration: fadeMs }}><b id="count"><Count value={h.suggestions} /></b><span><i></i>{h.suggestions === 1 ? "suggestion" : "suggestions"}</span></div>
    {:else}
      <p class="say" in:fade={{ duration: fadeMs }}>{h.say}</p>
      <p class="sub" in:fade={{ duration: fadeMs }}>{h.sub}</p>
    {/if}
    {#if h.button}
      <div class="btns" transition:fold>
        <button class="btn" class:primary={h.button !== "Pause"} class:ghost={h.button === "Pause"} id="hero-button" type="button" onclick={act}>{h.button}</button>
      </div>
    {/if}
  </section>

  <!-- A part that didn't start stays here until it works, with its troubleshooting page. -->
  {#each failureRows(status, h.kind) as f (f.part)}
    <div class="failed" data-part={f.part} transition:fold>
      <div><b>{f.title}</b><p>{f.why}</p></div>
      <Button kind="outline" onclick={() => ontrouble(f.part)}>Troubleshoot</Button>
    </div>
  {/each}

  <!-- After a start: what is ready and what still loads (startup.rs); gone once all of it is there. -->
  {#if status?.starting?.length}
    <ul class="steps" aria-label="Starting" transition:fold>
      {#each status.starting as step (step.name)}
        <li data-at={step.at} data-activity={step.at === "loading" ? "working" : undefined}>{step.name}{#if step.at === "ready"}{@html icon("check")}{:else if step.at === "failed"}{@html icon("x")}{/if}<span class="sr">{step.at === "loading" ? "loading" : step.at === "ready" ? "ready" : "couldn't load"}</span></li>
      {/each}
    </ul>
  {/if}

  {#each otherNotices(status) as n (n)}<p class="notice" transition:fold>{n}</p>{/each}

  <Disclosure label="Status">
    <div class="status">
      <p><span>Checks</span><b>{status?.checking ?? "Starting"}</b></p>
      <p><span>Model server</span><b>{status?.server ?? "Starting"}</b></p>
      {#each status?.models ?? [] as [id, state] (id)}<p class="model" transition:fold><span>{id}</span><b data-activity={state === "loading" ? "loading" : undefined}>{state}</b></p>{/each}
    </div>
  </Disclosure>
  <UpdateLine app="desktop" {version} on={open && !!s?.updateCheck} onlink={(url) => void invoke("open_link", { url })} />
</div>

<style>
  .home {
    display: flex;
    flex-direction: column;
    min-height: 100%;
  }
  .site {
    display: flex;
    justify-content: space-between;
    margin: 0 0 var(--space-2);
    font-size: 12.5px;
    font-weight: 600;
    color: var(--muted);
  }
  .report {
    padding: 0;
    background: none;
    border: 0;
    font: inherit;
    color: var(--muted);
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .report:hover {
    color: var(--ink);
  }
  .hero {
    background: var(--card);
    color: var(--card-ink);
    border-radius: var(--radius-card);
    padding: var(--space-4-5);
    margin-bottom: var(--space-4);
    box-shadow: var(--shadow-card);
  }
  .say {
    margin: 0;
    font-size: 19px;
    font-weight: 800;
    letter-spacing: -0.01em;
  }
  .sub {
    margin: var(--space-2) 0 0;
    font-size: var(--text-sm);
    color: color-mix(in srgb, var(--card-ink) 70%, transparent);
  }
  .big b {
    display: block;
    font-size: 38px;
    line-height: 1;
    font-weight: 800;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .big span {
    display: flex;
    align-items: center;
    gap: var(--space-1-5);
    margin-top: var(--space-1);
    font-size: 12.5px;
    color: color-mix(in srgb, var(--card-ink) 70%, transparent);
  }
  .big i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #e0b54a;
  }
  .btns {
    display: flex;
    gap: var(--space-2);
    margin-top: var(--space-4);
  }
  .btn {
    flex: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-2) 0;
    border-radius: var(--radius-button);
    font: inherit;
    font-size: 13px;
    font-weight: 700;
    cursor: pointer;
    transition: transform var(--t-press) var(--ease-out), filter 0.15s;
  }
  .btn:active:not(:disabled) {
    transform: translateY(1px) scale(0.98);
  }
  .primary {
    background: var(--teal);
    color: var(--on-accent);
    border: 0;
  }
  .primary:hover:not(:disabled) {
    filter: brightness(1.05);
  }
  .ghost {
    background: transparent;
    color: var(--card-ink);
    border: 1px solid color-mix(in srgb, var(--card-ink) 25%, transparent);
  }
  .failed {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    margin: 0 0 var(--space-4);
    padding: var(--space-3) var(--space-4);
    border: 1px solid color-mix(in srgb, var(--error) 40%, var(--line));
    border-radius: var(--radius-card);
    background: var(--surface);
  }
  .failed p {
    display: -webkit-box;
    margin: var(--space-1) 0 0;
    overflow: hidden;
    overflow-wrap: anywhere;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    color: var(--muted);
    font-size: var(--text-sm);
  }
  .steps {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: 0 0 var(--space-4);
    padding: 0;
    list-style: none;
  }
  .steps li {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1-5);
    padding: var(--space-1-5) var(--space-3);
    border: 1px solid var(--line);
    border-radius: 999px;
    background: var(--surface);
    color: var(--muted);
    font-size: var(--text-sm);
    font-weight: 600;
    transition: color var(--t-view, 0.2s);
  }
  .steps li::after {
    margin: 0;
  }
  .steps li[data-at="ready"] {
    color: var(--ink);
  }
  .steps li[data-at="failed"] {
    color: var(--error);
  }
  .steps :global(svg) {
    width: 14px;
    height: 14px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .notice {
    margin: 0 0 var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-left: 3px solid var(--suggestion);
    background: var(--surface);
    border-radius: 0 8px 8px 0;
    font-size: var(--text-sm);
  }
  .status {
    padding: 0;
    font-variant-numeric: tabular-nums;
    font-size: var(--text-sm);
  }
  .status p {
    display: flex;
    justify-content: space-between;
    gap: var(--space-3);
    margin: 0;
    align-items: center;
    padding: var(--space-2) 0;
  }
  .status span {
    color: var(--muted);
  }
  .status .model {
    padding-left: 0;
  }
</style>
