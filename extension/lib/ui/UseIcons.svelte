<script lang="ts">
  import Icon, { type IconName } from "./Icon.svelte";
  import { canDictate } from "../uses";
  // The welcome's four uses: icon, name and one plain line each, in a 2x2 grid (a list when narrow).
  let { desktop = false }: { desktop?: boolean } = $props();
  const uses: [IconName, string, string, string][] = [
    ["grammar", "Fix my writing", "Underlines mistakes as you type", "Underlines mistakes as you type"],
    ["rewrite", "Rewrite on request", "Ask for a clearer version of a sentence", "Ask for a clearer version of a sentence"],
    ["dictation", "Dictation", "Click the mic and talk", "Hold the shortcut and talk"],
    ["read", "Read aloud", "Hear your writing read back", "Hear your writing read back"],
  ];
</script>

<ul class="uses" aria-label="What Nitpicky does">
  {#each uses.filter(([use]) => use !== "dictation" || canDictate) as [use, title, web, app]}
    <li><span class="badge"><Icon name={use} size={26} /></span><span class="text"><b>{title}</b><span>{desktop ? app : web}</span></span></li>
  {/each}
</ul>

<style>
  .uses { display: grid; grid-template-columns: 1fr 1fr; gap: var(--space-5) var(--space-5); list-style: none; margin: var(--space-6) 0 0; padding: 0; }
  li { display: flex; align-items: center; gap: var(--space-3); min-width: 0; }
  .badge { flex: none; display: grid; place-items: center; width: 48px; height: 48px; border-radius: 14px; background: color-mix(in srgb, var(--teal) 34%, transparent); color: color-mix(in srgb, var(--teal) 35%, var(--ink)); }
  .text { display: grid; gap: var(--space-1); min-width: 0; line-height: 1.3; }
  b { font-size: var(--text-md); }
  .text span { color: var(--muted); font-size: var(--text-base); }
  @container setup (max-width: 560px) {
    .uses { grid-template-columns: 1fr; gap: var(--space-4); margin-top: var(--space-5); }
  }
</style>
