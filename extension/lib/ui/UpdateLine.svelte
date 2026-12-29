<script lang="ts">
  import { ask, newer, RELEASES } from "../update";
  // One quiet line on Home when a newer version is out. on: the switch, while the popup shows. onlink: the desktop opens links through Rust.
  let { app, version, on, onlink }: { app: "extension" | "desktop"; version: string; on: boolean; onlink?: (url: string) => void } = $props();
  let latest = $state("");
  $effect(() => { if (on) void ask(app).then((v) => { latest = v; }); });
</script>

{#if on && newer(latest, version)}
  <p id="update-line">Nitpicky {latest} is out. <a href={RELEASES} target="_blank" rel="noreferrer" onclick={(e) => { if (onlink) { e.preventDefault(); onlink(RELEASES); } }}>Get it</a></p>
{/if}

<style>
  p { margin: var(--space-3) 2px 0; font-size: var(--text-sm); color: var(--muted); }
  a { color: var(--ink); font-weight: 650; }
</style>
