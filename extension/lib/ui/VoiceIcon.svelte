<script lang="ts">
  // Read aloud's loading and speaking icons (icons.js voiceHtml, motion in styles/voice.css), for the Svelte pages: the popup and the desktop app.
  import "../../styles/voice.css";
  let { state }: { state: "idle" | "loading" | "speaking" } = $props();
  const svg = $derived((globalThis as any).NitpickyIcons.voiceHtml(state));
</script>

<span class="voice-mark">{@html svg}</span>

<style>
  .voice-mark { display: inline-flex; }
  .voice-mark :global(svg) { width: 1em; height: 1em; }
</style>
