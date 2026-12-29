<script lang="ts">
  // "Report a problem" (both popups): a box and Send. Nothing goes until Send is pressed; `send` masks it and posts it (public/feedback.js).
  import Button from "./Button.svelte";
  let { send }: { send: (text: string) => Promise<boolean> } = $props();
  let text = $state(""), said = $state(""), busy = $state(false);
  async function submit() {
    busy = true;
    said = "";
    const sent = await send(text).catch(() => false);
    busy = false;
    if (sent) text = "";
    said = sent ? "Sent. Thank you." : "Couldn't send. Check your connection and try again.";
  }
</script>

<textarea id="problem" rows="4" maxlength="2000" aria-label="What happened" bind:value={text} oninput={() => (said = "")}></textarea>
<p class="note">Emails, links and numbers are hidden before it's sent. We can't reply.</p>
<Button id="problem-send" kind="primary" disabled={busy || !text.trim()} onclick={submit}>{busy ? "Sending…" : "Send"}</Button>
<p class="said" id="problem-status" role="status">{said}</p>

<style>
  textarea { box-sizing: border-box; width: 100%; resize: vertical; padding: var(--space-3); border: 1px solid var(--line); border-radius: var(--radius-card); background: var(--surface); color: var(--ink); font: inherit; font-size: var(--text-sm); }
  .note { margin: var(--space-2) 0 var(--space-4); font-size: var(--text-sm); color: var(--muted); }
  .said { min-height: 1.2em; margin: var(--space-2) 0 0; font-size: var(--text-sm); }
</style>
