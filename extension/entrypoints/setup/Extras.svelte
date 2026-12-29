<script lang="ts">
  import { onMount } from "svelte";
  import Toggle from "../../lib/ui/Toggle.svelte";
  import DialectSetting from "../../lib/ui/DialectSetting.svelte";
  // The same storage keys as before the redesign, so existing choices carry over.
  let values = $state({ wordLookup: false, citations: false, readAloud: false });
  onMount(async () => { values = { ...values, ...(await chrome.storage.local.get({ wordLookup: false, citations: false, readAloud: false })) }; });
  let error = $state("");
  function persist(change: Record<string, unknown>) {
    error = "";
    chrome.storage.local.set(change).catch((e: unknown) => (error = String(e)));
  }
  const save = (key: keyof typeof values, value: boolean) => persist({ [key]: value });
  // Spelling dialect: the system language's unless one is stored, with a one-click change
  let stored = $state<Record<string, any>>({ dialect: "us", dialectNote: false, rules: {} });
  const saveStored = (values: Record<string, unknown>) => { Object.assign(stored, values); persist(values); };
  onMount(async () => {
    await (globalThis as any).NitpickyMemory.ensureDialect().catch(() => {});
    stored = { ...stored, ...(await chrome.storage.local.get({ dialect: "us", dialectNote: false, rules: {} })) };
  });
</script>

<section class="extras">
  <h2 tabindex="-1">Choose your extras</h2>
  <h3>Your spelling</h3>
  <DialectSetting {stored} save={saveStored} />
  <h3>Extras</h3>
  <p>All of these are optional, and you can change them later in the popup's Tools tab.</p>
  <div class="rows">
    <Toggle label="Word lookup" name="wordLookup" bind:checked={values.wordLookup} onchange={(v) => save("wordLookup", v)}>Double-click a word for its meaning, synonyms and more. Sends only the words you look up or click in the card, and their base forms, to Wiktionary.</Toggle>
    <Toggle label="Find sources" name="citations" bind:checked={values.citations} onchange={(v) => save("citations", v)}>Sends the text you select to Crossref, and only when you click Find sources.</Toggle>
    <Toggle label="Read aloud" name="readAloud" bind:checked={values.readAloud} onchange={(v) => save("readAloud", v)}>Reads selected text on your computer. Nothing you read leaves it. The first use downloads the voice.</Toggle>
  </div>
  {#if error}<p role="alert">{error}</p>{/if}
</section>

<style>
  h2 { margin: 0 0 var(--space-2); font-size: 19px; }
  h3 { margin: var(--space-6) 0 var(--space-2); font-size: 14px; }
  p { color: var(--muted); max-width: 64ch; }
  .rows { display: grid; background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-card); padding: var(--space-1-5) var(--space-4-5); }
  .rows :global(.toggle + .toggle) { border-top: 1px solid var(--line); }
</style>
