<script module lang="ts">
  export type IconName = "grammar" | "rewrite" | "dictation" | "read" | "download" | "memory" | "desktop" | "check" | "clock" | "arrow-right" | "arrow-left" | "x" | "chevron" | "chevron-left";
</script>

<script lang="ts">
  // The setup icons: one set, a 24 box, stroke 2, round ends, no fill, the colour of the text around them. Decoration, with the
  // meaning said in words beside it, unless `label` gives screen readers the words (an arrow between two texts).
  let { name, size = 20, label }: { name: IconName; size?: number; label?: string } = $props();
</script>

<svg class="icon" class:arrow={name === "arrow-right"} viewBox="0 0 24 24" width={size} height={size} role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : "true"} focusable="false">
  {#if name === "grammar"}
    <path d="M12 20h9M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4z" />
  {:else if name === "rewrite"}
    <path d="M17 3l4 4-4 4M21 7H9a4 4 0 0 0-4 4M7 21l-4-4 4-4M3 17h12a4 4 0 0 0 4-4" />
  {:else if name === "dictation"}
    <rect x="8" y="2" width="8" height="12" rx="4" /><path d="M5 11v1a7 7 0 0 0 14 0v-1M12 19v3M8 22h8" />
  {:else if name === "read"}
    <path d="M3 9h4l5-4v14l-5-4H3zM16 9a4 4 0 0 1 0 6M19 6a8 8 0 0 1 0 12" />
  {:else if name === "download"}
    <path d="M12 3v12M7 10l5 5 5-5M4 20h16" />
  {:else if name === "memory"}
    <rect x="6" y="6" width="12" height="12" rx="2" /><path d="M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4" />
  {:else if name === "desktop"}
    <rect x="3" y="4" width="18" height="12" rx="2" /><path d="M8 20h8M12 16v4" />
  {:else if name === "check"}
    <path d="M5 12.5l4.5 4.5L19 7" />
  {:else if name === "arrow-right"}
    <path d="M5 12h14M12 5l7 7-7 7" />
  {:else if name === "arrow-left"}
    <path d="M19 12H5M12 19l-7-7 7-7" />
  {:else if name === "chevron"}
    <path d="M9 6l6 6-6 6" />
  {:else if name === "chevron-left"}
    <path d="M15 6l-6 6 6 6" />
  {:else if name === "x"}
    <path d="M18 6L6 18M6 6l12 12" />
  {:else}
    <circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" />
  {/if}
</svg>

<style>
  .icon { flex: none; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; }
  .arrow { vertical-align: -.15em; }
</style>
