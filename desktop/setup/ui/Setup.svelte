<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, type Info, type Status } from "./api";
  import Button from "../../../extension/lib/ui/Button.svelte";
  import Wordmark from "../../../extension/lib/ui/Wordmark.svelte";
  import logo from "../../app/src-tauri/icons/128x128@2x.png";

  // One window, three pages (Welcome, Installing, Done) and, in the uninstaller, its own three (Remove?, Removing, Removed). Nothing is
  // written before Install is clicked: this page only asks Rust for what is there (get_info) and shows it.
  const IDLE: Status = { stage: "idle", percent: 0, text: "", error: null, problems: [] };
  let info = $state<Info | null>(null);
  let status = $state<Status>(IDLE);
  let dir = $state("");
  let startup = $state(true);
  let desktop = $state(false);
  let removeData = $state(false);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let cancelling = $state(false);
  let heading: HTMLElement | undefined = $state();

  const uninstall = $derived(info?.mode === "uninstall");
  const updating = $derived(info?.mode === "update");
  const screen = $derived(!info ? "loading" : status.stage === "idle" || status.stage === "cancelled" ? (uninstall ? "confirm" : "welcome") : status.stage === "waiting" || status.stage === "working" ? "progress" : status.stage);

  const TITLES: Record<string, string> = { install: "Install Nitpicky", update: "Update Nitpicky", reinstall: "Reinstall Nitpicky", downgrade: "Install Nitpicky" };
  const BUTTONS: Record<string, string> = { install: "Install", update: "Update", reinstall: "Reinstall", downgrade: "Install" };
  const lead = $derived.by(() => {
    if (!info) return "";
    const kept = "Your settings and models stay as they are.";
    switch (info.mode) {
      case "update": return `Nitpicky ${info.installed_version ?? ""} is installed. This updates it to ${info.version}. ${kept}`;
      case "reinstall": return `Nitpicky ${info.version} is already installed. This puts its files back. ${kept}`;
      case "downgrade": return `A newer Nitpicky, ${info.installed_version}, is installed. This replaces it with ${info.version}. ${kept}`;
      default: return "Nitpicky fixes typos and grammar as you write, in the apps you already use, and leaves your voice alone. Your writing stays on this computer unless you turn on sharing suggestions.";
    }
  });

  async function poll() {
    try {
      const next = await api.status();
      if (next.stage === "cancelled") {
        await api.reset();
        cancelling = false;
        note = "Setup was cancelled. Nothing was changed.";
        status = IDLE;
        return;
      }
      status = next;
      if (next.stage === "error") error = next.error;
    } catch (e) {
      error = String(e);
    }
  }

  async function begin() {
    error = null;
    note = null;
    try {
      // An uninstall removes the registered folder as it is: the install-folder check (length, trailing dot...) is for installs.
      if (uninstall) await api.uninstall(removeData);
      else {
        dir = await api.checkDir(dir);
        await api.install(dir, startup, desktop);
      }
      await poll();
    } catch (e) {
      error = String(e);
    }
  }

  async function change() {
    error = null;
    try {
      const picked = await api.pickDir(dir);
      if (picked) dir = picked;
    } catch (e) {
      error = String(e);
    }
  }

  async function run(f: () => Promise<void>) {
    error = null;
    try {
      await f();
    } catch (e) {
      error = String(e);
    }
  }

  async function cancel() {
    cancelling = true;
    await run(api.cancel);
  }

  async function again() {
    await run(api.reset);
    status = IDLE;
    error = null;
  }

  $effect(() => {
    screen;
    tick().then(() => heading?.focus({ preventScroll: true }));
  });

  onMount(() => {
    api.info().then((i) => {
      info = i;
      dir = i.dir;
      startup = i.startup;
      desktop = i.desktop;
    }).catch((e) => { error = String(e); });
    const timer = setInterval(() => { if (status.stage === "working" || status.stage === "waiting") poll(); }, 120);
    return () => clearInterval(timer);
  });
</script>

<div class="window">
  <header data-tauri-drag-region>
    <span class="mark"><Wordmark width={84} /></span>
    <button type="button" class="close" aria-label="Close" title="Close" onclick={() => run(api.quit)}>
      <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>
    </button>
  </header>

  {#if screen === "welcome" && info}
    <main class="rise">
      <div class="hero">
        <img src={logo} alt="" width="56" height="56" />
        <div>
          <h1 tabindex="-1" bind:this={heading}>{TITLES[info.mode]}</h1>
          {#if info.version}<p class="version">Version {info.version}</p>{/if}
        </div>
      </div>
      <p class="lead">{lead}</p>
      <section class="panel" aria-label="Options">
        <div class="where">
          <span class="where-text">
            <span class="label">Install location</span>
            <span class="path" title={dir}>{dir}</span>
          </span>
          {#if info.can_change_dir}<Button kind="quiet" onclick={change}>Change</Button>{/if}
        </div>
        <label class="check"><input type="checkbox" bind:checked={startup} /><span>Start Nitpicky with Windows</span></label>
        <label class="check"><input type="checkbox" bind:checked={desktop} /><span>Add a desktop shortcut</span></label>
      </section>
      {#if error}<p class="error" role="alert">{error}</p>{:else if note}<p class="note" role="status">{note}</p>{/if}
    </main>
    <footer>
      <span class="small">Open source, Apache 2.0. <button type="button" class="link" onclick={() => run(api.openLicense)}>Read the licence</button></span>
      <Button onclick={begin}>{BUTTONS[info.mode]}</Button>
    </footer>
  {:else if screen === "progress" && info}
    <main class="rise center">
      {#if status.stage === "waiting"}
        <h1 tabindex="-1" bind:this={heading}>Nitpicky is open</h1>
        <p class="lead">Nitpicky is open. Close it to continue.</p>
        {#if status.text}<p class="error" role="alert">{status.text}</p>{/if}
      {:else}
        <h1 tabindex="-1" bind:this={heading}>{uninstall ? "Removing Nitpicky" : updating ? "Updating Nitpicky" : "Installing Nitpicky"}</h1>
        <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={status.percent} aria-label="Progress"><i style:transform={`scaleX(${status.percent / 100})`}></i></div>
        <p class="status" role="status">{cancelling ? "Cancelling and putting things back…" : status.text}</p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </main>
    <footer class="end">
      {#if status.stage === "waiting"}<Button onclick={() => run(api.closeRunning)}>Close Nitpicky</Button>{/if}
      {#if !uninstall}<Button kind="quiet" disabled={cancelling} onclick={cancel}>Cancel</Button>{/if}
    </footer>
  {:else if screen === "done" && info}
    <main class="rise center">
      <img src={logo} alt="" width="56" height="56" />
      {#if uninstall}
        <h1 tabindex="-1" bind:this={heading}>Nitpicky is removed</h1>
        <p class="lead">{removeData ? "Its settings and models are removed too." : "Your settings and models are still there, if you install it again."}</p>
        {#if status.problems.length}
          <p class="note">A few things couldn't be removed:</p>
          <ul class="problems">{#each status.problems.slice(0, 3) as p}<li>{p}</li>{/each}</ul>
        {/if}
      {:else}
        <h1 tabindex="-1" bind:this={heading}>{updating ? "Nitpicky is updated" : "Nitpicky is installed"}</h1>
        <p class="lead">It runs in the tray, by the clock. Open it to finish a short setup: the grammar model, and how to try it.</p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </main>
    <footer class="end">
      {#if !uninstall}<Button onclick={() => run(api.openApp)}>Open Nitpicky</Button>{/if}
      <Button kind={uninstall ? "primary" : "quiet"} onclick={() => run(api.quit)}>Close</Button>
    </footer>
  {:else if screen === "error"}
    <main class="rise center">
      <h1 tabindex="-1" bind:this={heading}>{uninstall ? "Nitpicky couldn't be removed" : "Setup couldn't finish"}</h1>
      <p class="error" role="alert">{status.error}</p>
      {#if !uninstall}<p class="note">Everything setup changed has been put back.</p>{/if}
    </main>
    <footer class="end">
      {#if !uninstall}<Button onclick={again}>Back</Button>{/if}
      <Button kind="quiet" onclick={() => run(api.quit)}>Close</Button>
    </footer>
  {:else if screen === "confirm" && info}
    <main class="rise">
      <div class="hero">
        <img src={logo} alt="" width="56" height="56" />
        <div>
          <h1 tabindex="-1" bind:this={heading}>Remove Nitpicky?</h1>
          <p class="version">Version {info.installed_version ?? ""}</p>
        </div>
      </div>
      <p class="lead">This removes the app, its shortcuts and its startup entry from your account.</p>
      <section class="panel" aria-label="Options">
        <label class="check keep"><input type="checkbox" bind:checked={removeData} />
          <span>Also remove my settings and downloaded models
            <small>{removeData ? "These folders will be deleted: " + info.data_dirs.join(", ") : "Leave this unticked to keep them, for a later install."}</small>
          </span>
        </label>
      </section>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </main>
    <footer class="end">
      <Button kind="quiet" onclick={() => run(api.quit)}>Cancel</Button>
      <Button onclick={begin}>Remove</Button>
    </footer>
  {:else}
    <main>{#if error}<p class="error" role="alert">{error}</p>{:else}<p class="note">Starting…</p>{/if}</main>
  {/if}
</div>

<style>
  .window { display: flex; flex-direction: column; height: 100%; background: var(--page); }
  header { flex: none; display: flex; align-items: center; justify-content: space-between; height: 44px; padding: 0 8px 0 24px; user-select: none; }
  .mark { display: flex; pointer-events: none; }
  .close { display: grid; place-items: center; width: 32px; height: 32px; padding: 0; border: 0; border-radius: var(--radius-button); background: transparent; color: var(--ink); cursor: pointer; }
  .close:hover { background: var(--surface-sunk); }
  .close svg { width: 12px; height: 12px; fill: none; stroke: currentColor; stroke-width: 1.5; stroke-linecap: round; }
  main { flex: 1 1 auto; min-height: 0; padding: 4px 28px 0; }
  main.center { display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; padding-bottom: 12px; gap: 4px; }
  .rise { animation: rise var(--t-tab) var(--ease-out) both; }
  @keyframes rise { from { opacity: 0; transform: translateY(8px); } }
  .hero { display: flex; align-items: center; gap: var(--space-4); margin-bottom: var(--space-3); }
  .hero img { border-radius: 14px; }
  h1 { margin: 0; font-size: var(--text-xl); line-height: 1.15; letter-spacing: -0.02em; outline: none; }
  .version { margin: 2px 0 0; color: var(--muted); font-size: var(--text-sm); }
  .lead { margin: 0 0 var(--space-4); color: var(--muted); font-size: var(--text-base); line-height: 1.45; }
  .center .lead { margin: var(--space-2) 0 0; max-width: 400px; }
  .center img { border-radius: 14px; margin-bottom: var(--space-3); }
  .panel { background: var(--surface); border: 1px solid var(--line); border-radius: 18px; padding: var(--space-2) var(--space-4); }
  .where { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); padding: var(--space-2) 0 var(--space-3); border-bottom: 1px solid var(--line); }
  .where-text { display: flex; flex-direction: column; min-width: 0; }
  .label { color: var(--muted); font-size: var(--text-xs); }
  .path { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .check { display: flex; align-items: center; gap: var(--space-3); min-height: 38px; cursor: pointer; }
  .check.keep { align-items: flex-start; padding: var(--space-3) 0; }
  .check.keep input { margin-top: 2px; }
  small { display: block; margin-top: 2px; color: var(--muted); font-size: var(--text-sm); line-height: 1.35; overflow-wrap: anywhere; }
  input[type="checkbox"] { appearance: none; position: relative; flex: none; width: 20px; height: 20px; margin: 0; border: 1.5px solid var(--ink); border-radius: 6px; background: var(--surface); cursor: pointer; transition: background-color 0.15s; }
  input[type="checkbox"]:checked { background: var(--teal); }
  input[type="checkbox"]:checked::after { content: ""; position: absolute; left: 6px; top: 2px; width: 5px; height: 10px; border: solid var(--on-accent); border-width: 0 2px 2px 0; transform: rotate(45deg); }
  footer { flex: none; display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); padding: var(--space-4) 28px 20px; }
  footer.end { justify-content: flex-end; }
  .small { color: var(--muted); font-size: var(--text-sm); }
  .link { padding: 0; border: 0; background: none; color: var(--ink); font: inherit; text-decoration: underline; cursor: pointer; }
  .bar { width: 100%; max-width: 380px; height: 8px; margin: var(--space-4) 0 var(--space-2); border-radius: var(--radius-pill); background: var(--line); overflow: hidden; }
  .bar i { display: block; height: 100%; border-radius: var(--radius-pill); background: var(--ink); transform-origin: left; transition: transform 0.2s linear; }
  .status { margin: 0; min-height: 1.5em; color: var(--muted); }
  .note { margin: var(--space-2) 0 0; color: var(--muted); font-size: var(--text-sm); }
  .error { margin: var(--space-3) 0 0; color: var(--error); font-weight: 600; overflow-wrap: anywhere; font-size: var(--text-sm); }
  .center .error { max-width: 420px; }
  .problems { margin: 4px 0 0; padding: 0; list-style: none; max-width: 440px; color: var(--muted); font-size: var(--text-xs); overflow-wrap: anywhere; }
</style>
