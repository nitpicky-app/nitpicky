<script lang="ts">
  import DialectPicker from "./DialectPicker.svelte";
  // The extension's spelling dialect in chrome.storage (memory.js: `dialect`, `dialectNote`, and the override for the rule "spelling-dialect" in `rules`).
  // The first pick comes from the browser's language (memory.js ensureDialect); its note shows once, then is cleared in storage.
  let { stored, save }: { stored: Record<string, any>; save: (values: Record<string, unknown>) => void } = $props();
  const M = (globalThis as any).NitpickyMemory;
  let note = $state(false);
  $effect(() => { if (stored.dialectNote) { note = true; save({ dialectNote: false }); } });
  // on by default: the override is only kept for "off" (a rule that is on needs none)
  const setRule = (on: boolean) => { const rules = { ...(stored.rules || {}) }; if (on) delete rules["spelling-dialect"]; else rules["spelling-dialect"] = false; save({ rules }); };
</script>

<DialectPicker dialect={M.DIALECTS.includes(stored.dialect) ? stored.dialect : "us"} {note} suggesting={stored.rules?.["spelling-dialect"] !== false} onpick={(dialect) => save({ dialect })} onsuggest={setRule} />
