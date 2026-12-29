<script lang="ts">
  // A troubleshooting page's body, in both apps: what is wrong, every check as it ends, and what to do about it. The page around it has the title.
  // It only shows what the checks say: running them, starting a part again and the buttons' work are the app's (`run`, `retry`, `onaction`).
  import { onMount, untrack } from "svelte";
  import { details, summary, type Result, type Results, type Topic } from "../troubleshoot";
  import Button from "./Button.svelte";
  import Disclosure from "./Disclosure.svelte";
  import Icon from "./Icon.svelte";
  let { topic, version, run, retry, onaction, copy, onreport }: {
    topic: Topic; version: string; run: (id: string) => Promise<Result>; retry?: () => Promise<unknown>; onaction: (id: string) => void; copy: (text: string) => Promise<unknown>; onreport: () => void;
  } = $props();
  let results = $state<Results>({}), error = $state(untrack(() => topic.error ?? null)), starting = $state(false), copied = $state("");
  const now = $derived({ ...topic, error });
  const running = $derived(topic.checks.some((c) => !results[c.id]));
  const text = $derived(details(version, now, results));
  // Raised by every run and on leaving: an answer to an older run is dropped.
  let turn = 0, timer: ReturnType<typeof setTimeout> | undefined;
  function check() {
    const mine = ++turn;
    results = {};
    for (const { id } of topic.checks) {
      const settle = (r: Result) => { if (mine === turn) results = { ...results, [id]: r }; };
      run(id).then(settle, () => settle({ at: "unknown", say: "This check couldn't finish." }));
    }
  }
  async function again() {
    if (!retry || starting) return;
    starting = true;
    const mine = ++turn;
    let why: string | null = null;
    try { await retry(); } catch (e) { why = e instanceof Error ? e.message : String(e); }
    if (mine !== turn) return;
    error = why;
    starting = false;
    check();
  }
  async function copyAs(name: string, what: string) {
    copied = name;
    clearTimeout(timer);
    try { await copy(what); timer = setTimeout(() => (copied = ""), 1500); }
    catch { copied = `!${name}`; }
  }
  const copyLabel = (name: string, label: string) => (copied === name ? "Copied" : copied === `!${name}` ? "Couldn't copy" : label);
  onMount(() => { check(); return () => { turn++; clearTimeout(timer); }; });
  const SAID = { passed: "passed", failed: "failed", unknown: "couldn't check" };
</script>

<div class="trouble">
  {#if error}<p class="why" id="trouble-error">{error}</p>{/if}
  <p class="summary" id="trouble-summary" role="status" data-activity={starting || running ? "working" : undefined}>{starting ? "Starting…" : summary(now, results)}</p>
  <div class="btns">
    {#if topic.retry && retry}<Button id="trouble-retry" disabled={starting} onclick={again}>{starting ? "Starting…" : topic.retry}</Button>{/if}
    <Button id="trouble-again" kind="outline" disabled={starting || running} onclick={check}>Run checks again</Button>
  </div>
  <ul>
    {#each topic.checks as c (c.id)}
      {@const r = results[c.id]}
      <li data-check={c.id} data-at={r?.at ?? "running"}>
        <span class="mark">{#if r?.at === "passed"}<Icon name="check" size={16} />{:else if r?.at === "failed"}<Icon name="x" size={16} />{:else if r}<i>?</i>{/if}</span>
        <div>
          <p class="name">{c.name}<span class="sr">{r ? `, ${SAID[r.at]}` : ""}</span></p>
          {#if !r}<p class="say">{c.doing ?? "Checking…"}</p>{:else if r.say}<p class="say">{r.say}</p>{/if}
          {#if r?.fix}<p class="fix">{r.fix}</p>{/if}
          {#if r?.action}<div class="act"><Button kind="outline" onclick={() => onaction(r.action!.id)}>{r.action.label}</Button></div>{/if}
          {#if r?.command}
            <p class="say">To look yourself, run this in PowerShell:</p>
            <div class="command"><code>{r.command}</code><button type="button" onclick={() => copyAs(c.id, r.command!)}>{copyLabel(c.id, "Copy")}</button></div>
          {/if}
        </div>
      </li>
    {/each}
  </ul>
  <Disclosure label="Details">
    <pre id="trouble-details">{text}</pre>
    <Button id="trouble-copy" kind="outline" onclick={() => copyAs("details", text)}>{copyLabel("details", "Copy details")}</Button>
  </Disclosure>
  <p class="stuck">Still stuck? <button class="link" id="trouble-report" type="button" onclick={onreport}>Report a problem</button></p>
</div>

<style>
  p { margin: 0; }
  .why { margin-bottom: var(--space-2); overflow-wrap: anywhere; }
  .summary { font-weight: 700; overflow-wrap: anywhere; }
  .btns { display: flex; flex-wrap: wrap; gap: var(--space-2); margin: var(--space-4) 0; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: grid; grid-template-columns: 20px minmax(0, 1fr); gap: var(--space-3); padding: var(--space-3) 0; border-top: 1px solid var(--line); }
  .mark { display: inline-flex; justify-content: center; padding-top: 2px; color: var(--muted); }
  .mark i { font-style: normal; font-weight: 700; }
  [data-at="passed"] .mark { color: var(--accepted-solid); }
  [data-at="failed"] .mark { color: var(--error); }
  [data-at="failed"] .name { font-weight: 700; }
  .say, .fix { margin-top: var(--space-1); font-size: var(--text-sm); color: var(--muted); overflow-wrap: anywhere; }
  .fix { color: var(--ink); }
  .act { margin-top: var(--space-2); }
  .command { display: flex; align-items: flex-start; justify-content: space-between; gap: var(--space-3); margin-top: var(--space-1-5); padding: var(--space-2) var(--space-3); border-radius: var(--radius-button); background: var(--surface-sunk); }
  code, pre { font-family: ui-monospace, Consolas, monospace; font-size: var(--text-sm); }
  code { overflow-wrap: anywhere; }
  .command button, .link { flex: none; padding: 0; font: inherit; font-size: var(--text-sm); color: var(--ink); background: none; border: 0; text-decoration: underline; text-underline-offset: 3px; cursor: pointer; }
  .command button:focus-visible, .link:focus-visible { outline: 2px solid var(--ink); outline-offset: 2px; }
  pre { max-height: 220px; margin: var(--space-2) 0 var(--space-3); padding: var(--space-3); overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; border-radius: var(--radius-button); background: var(--surface-sunk); }
  .stuck { margin-top: var(--space-4); font-size: var(--text-sm); color: var(--muted); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
</style>
