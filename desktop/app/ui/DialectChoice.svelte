<script lang="ts">
  import DialectPicker from "../../../extension/lib/ui/DialectPicker.svelte";

  // The spelling dialect in the app's settings (settings.rs: `dialect`, `dialect_note`, and the override for the rule "spelling-dialect" in `rules`),
  // for the settings window and the setup's step 3. The first pick comes from the Windows user locale (apply_locale_default at startup); its note shows
  // once, then `dialect_note` is cleared. `save` is the page's (only the fields changed).
  let { s, save, disabled = false }: {
    s: { dialect: string; dialect_note?: boolean; rules?: Record<string, boolean> };
    save: (change: { dialect?: string; dialect_note?: boolean; rules?: Record<string, boolean> }) => void;
    disabled?: boolean;
  } = $props();
  let note = $state(false);
  $effect(() => { if (s.dialect_note) { note = true; save({ dialect_note: false }); } });
  const setRule = (on: boolean) => {
    const rules = { ...(s.rules ?? {}) };
    // on by default: the override is only kept for "off" (a rule that is on needs none)
    if (on) delete rules["spelling-dialect"];
    else rules["spelling-dialect"] = false;
    save({ rules });
  };
</script>

<fieldset {disabled}>
  <DialectPicker dialect={s.dialect} {note} suggesting={s.rules?.["spelling-dialect"] !== false} onpick={(dialect) => save({ dialect })} onsuggest={setRule} />
</fieldset>

<style>
  fieldset { border: 0; margin: 0; padding: 0; min-width: 0; }
</style>
