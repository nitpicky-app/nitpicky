<script lang="ts">
  import DialectPicker from "./DialectPicker.svelte";
  // The extension's spelling dialect in chrome.storage (memory.js: `dialect`, `dialectNote`, and the override for the rule "spelling-dialect" in `rules`).
  // The first pick comes from the browser's language (memory.js ensureDialect); its note shows once, then is cleared in storage.
  let { stored, save, comma = false }: { stored: Record<string, any>; comma?: boolean; save: (values: Record<string, unknown>) => void } = $props();
  const M = (globalThis as any).NitpickyMemory;
  let note = $state(false);
  $effect(() => { if (stored.dialectNote) { note = true; save({ dialectNote: false }); } });
</script>

<DialectPicker dialect={M.DIALECTS.includes(stored.dialect) ? stored.dialect : "us"} {note} rules={stored.rules ?? {}} {comma} onpick={(dialect) => save({ dialect })} onrules={(rules) => save({ rules })} />
