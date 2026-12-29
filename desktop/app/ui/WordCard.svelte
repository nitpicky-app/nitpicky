<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { lookup, lookupChip, sayWord, swapped, type Entry, type Looked, type Meaning, type Offer } from "./extras";
  import VoiceIcon from "../../../extension/lib/ui/VoiceIcon.svelte";
  import Icon from "../../../extension/lib/ui/Icon.svelte";
  import { reading } from "./voiceView";
  import { backLabel, creditAfter, creditBefore, headNote, hear, loading, noEntry, offlineText, replaceLabel, WORD_STRINGS } from "./wordView";
  import { tick } from "svelte";

  // The word card (the extension's word lookup card): a double-click on a word in a readable field opens it (words.rs, cards.rs), only with
  // Word lookup on. `word-open` brings the word; the entry comes from the extension's own `lookupWord` (Wiktionary, one word, from this
  // webview); the page reports its height (`word_layout`) and Rust places and shows the window. It never takes focus. Pronunciation: a
  // person's recording, then Read aloud's voice if that is on, then the system voice (content.js `sayWord`).
  let word = $state<string | null>(null);
  let looked = $state<Looked | { state: "looking" } | null>(null);
  let readAloud = $state(false);
  // The synonym being read about, over the word: what it was offered as, and its entry once it arrives.
  let picked = $state<{ chip: Offer; part: string; looked: Looked | { state: "looking" } } | null>(null);
  let card = $state<HTMLElement>();
  let scrolled = 0;
  let request = 0;
  let frame: HTMLElement;
  // The speaker button: loading in the click itself (a recording is on its way), then Read aloud's own reports when its voice speaks.
  let speaker = $state<"idle" | "loading" | "speaking">("idle");
  let byVoice = $state(false);
  listen<string>("voice-state", (e) => {
    if (byVoice) speaker = reading(e.payload) ? (e.payload as "loading" | "speaking") : "idle";
    if (!reading(e.payload)) byVoice = false;
  });

  listen<{ word: string }>("word-open", async ({ payload }) => {
    const mine = ++request;
    closing = false;
    byVoice = false;
    swapError = "";
    picked = null;
    word = payload.word;
    looked = { state: "looking" };
    const settings = await invoke<{ wordLookup: boolean; readAloud: boolean }>("get_settings");
    readAloud = settings.readAloud;
    const result = await lookup(payload.word, settings.wordLookup);
    if (mine !== request) return; // a reply that arrives later is ignored
    looked = result;
    speaker = "idle";
    // The recording is fetched as the card opens, so the click only plays it.
    if (result.state === "ok" && result.entry.audio) tools.prefetchRecording(result.entry.audio);
  });
  listen("word-close", () => {
    request++;
    word = looked = picked = null;
  });

  // The window's height (the card and its frame), on every change of the content.
  $effect(() => {
    const watch = new ResizeObserver(() => word && invoke("word_layout", { height: frame.offsetHeight }));
    watch.observe(frame);
    return () => watch.disconnect();
  });

  function system(text: string, ended: () => void) {
    if (!globalThis.speechSynthesis) throw new Error("The voice isn't available.");
    speechSynthesis.cancel();
    speechSynthesis.speak(Object.assign(new SpeechSynthesisUtterance(text), { lang: "en-US", onend: ended, onerror: ended }));
  }

  // A chip opens the synonym's meaning (content.js showMeaning); the speaker belongs to the word on screen, so a change of view stops it.
  function quiet() {
    speaker = "idle";
    byVoice = false;
    swapError = "";
  }
  async function pick(chip: Offer, part: string) {
    const mine = ++request;
    if (!picked) scrolled = card!.scrollTop;
    quiet();
    picked = { chip, part, looked: { state: "looking" } };
    const result = await lookupChip(chip.word, true);
    if (mine !== request || !picked) return; // back, closed or another word since
    picked.looked = result;
    if (result.state === "ok" && result.entry.audio) tools.prefetchRecording(result.entry.audio);
    card!.scrollTop = 0;
  }
  async function back() {
    request++;
    quiet();
    picked = null;
    await tick();
    card!.scrollTop = scrolled;
  }

  // Replace puts the synonym, in the right form, over the word in the writer's text. Rust checks the word is still the field's selection
  // and replaces it with the same guards as the panel's Replace; the card closes once it went in.
  let swapError = $state(""), replacing = $state(""), opening = $state(false), closing = $state(false);
  function close() {
    closing = true;
    invoke("word_close").catch(() => (closing = false));
  }
  async function swap(replacement: string) {
    swapError = "";
    replacing = replacement;
    try {
      await invoke("swap_word", { word, replacement });
    } catch (e) {
      swapError = String(e);
    } finally { replacing = ""; }
  }

  // The credit's link, in the default browser, only on the click (the extension's is an <a target=_blank>; Rust opens nothing but a
  // DOI or en.wiktionary.org link).
  async function openSource(event: Event, url: string) {
    opening = true;
    event.preventDefault();
    try {
      await invoke("open_link", { url });
    } catch (e) {
      swapError = String(e);
    } finally { opening = false; }
  }

  const tools = (globalThis as unknown as { NitpickyTools: { prefetchRecording(url: string): void; stopRecording(url: string): void } }).NitpickyTools;
  function say(entry: Entry) {
    if (!byVoice && speaker === "speaking") {
      if (entry.audio) tools.stopRecording(entry.audio);
      globalThis.speechSynthesis?.cancel();
      speaker = "idle";
      return;
    }
    if (byVoice && reading(speaker)) {
      speaker = "idle";
      byVoice = false;
      invoke("stop_reading").catch((e) => (swapError = String(e)));
      return;
    }
    if (speaker === "loading") return; // the recording is on its way
    const mine = request;
    return sayWord(entry, {
      readAloud: readAloud ? async (w) => { byVoice = true; await invoke("read_aloud", { text: w }); } : null,
      system,
      shown: (state) => { if (request === mine) speaker = state; },
    }).catch((e) => { byVoice = false; speaker = "idle"; swapError = String(e); });
  }
</script>

{#snippet closer()}
  <button class="close" type="button" aria-label={WORD_STRINGS.close} disabled={closing} data-activity={closing ? "working" : undefined} onclick={close}><Icon name="x" size={16} /></button>
{/snippet}

{#snippet head(entry: Entry | null, title: string)}
  <div class="head">
    <div class="title">
      <strong>{title}</strong>
      {#if entry?.phonetic}<span class="phonetic">{entry.phonetic}</span>{/if}
      {#if entry}
        <button class="play" type="button" aria-label={speaker === "idle" ? hear(entry.word) : byVoice || speaker === "speaking" ? "Stop reading" : "Loading recording"} title={WORD_STRINGS.hearTitle} onclick={() => say(entry)}><VoiceIcon state={speaker} /></button>
      {/if}
    </div>
    {@render closer()}
  </div>
{/snippet}

{#snippet definitions(m: Entry["meanings"][number])}
  <p class="part">{m.part}</p>
  <ol>
    {#each m.definitions as d, j (j)}
      <li>{#if d.slang}<span class="slang">slang</span> {/if}{d.text}{#if d.example}<span class="example">"{d.example}"</span>{/if}</li>
    {/each}
  </ol>
{/snippet}

<!-- One row of chips per meaning, under its name, so a word for one meaning isn't taken to fit them all. -->
{#snippet chips(label: string, groups: Meaning[], part: string)}
  {#if groups.length}<div class="related"><b>{label}</b>{#each groups as group, g (g)}
    {@const name = group.also ? (groups.length > 1 ? WORD_STRINGS.also : "") : [group.label, group.general && `(${WORD_STRINGS.general})`].filter(Boolean).join(" ")}
    {#if name}<p class="sense">{name}</p>{/if}
    <div class="chips">{#each group.words as offer (offer.word)}<button class="chip" type="button" onclick={() => pick(offer, part)}>{offer.word}</button>{/each}</div>
  {/each}</div>{/if}
{/snippet}

{#snippet credit(source: string)}
  <p class="credit" data-activity={opening ? "loading" : undefined}>{creditBefore}<a href={source} onclick={(e) => openSource(e, source)}>{WORD_STRINGS.source}</a>{creditAfter}</p>
{/snippet}

<div class="frame" bind:this={frame}>
  {#if word && looked}
    <div class="card" role="dialog" aria-label="Word" bind:this={card}>
      {#if looked.state === "ok" && picked}
        {@const shown = picked.looked.state === "ok" ? picked.looked.entry : null}
        <button class="back" type="button" aria-label={backLabel(looked.entry.word)} onclick={back}><Icon name="chevron-left" size={14} />{looked.entry.word}</button>
        {@render head(shown, picked.chip.word)}
        {#if shown}
          <!-- The part of speech the synonym was offered under comes first. -->
          {#each [...shown.meanings].sort((a, b) => Number(b.part === picked!.part) - Number(a.part === picked!.part)) as m, i (i)}{@render definitions(m)}{/each}
        {:else}
          <p class="nothing">{picked.looked.state === "looking" ? loading(picked.chip.word) : picked.looked.state === "offline" ? offlineText : noEntry(picked.chip.word)}</p>
        {/if}
        {#if picked.chip.put.length}
          <div class="actions">
            {#each picked.chip.put as form (form)}
              {@const replacement = swapped(word, form)}
              <button class="replace" type="button" disabled={!!replacing} data-activity={replacing === replacement ? "working" : undefined} onclick={() => swap(replacement)}>{replaceLabel(replacement)}</button>
            {/each}
          </div>
        {/if}
        {@render credit(shown?.source ?? looked.entry.source)}
        {#if swapError}<p class="note" role="alert">{swapError}</p>{/if}
      {:else if looked.state === "ok"}
        {@const entry = looked.entry}
        {@render head(entry, entry.word)}
        {#if headNote(entry, word)}<p class="note">{headNote(entry, word)}</p>{/if}
        {#each entry.meanings as m, i (i)}
          {@render definitions(m)}
          {@render chips(WORD_STRINGS.synonyms, m.synonyms, m.part)}
          {@render chips(WORD_STRINGS.antonyms, m.antonyms, m.part)}
        {/each}
        {@render credit(entry.source)}
        {#if swapError}<p class="note" role="alert">{swapError}</p>{/if}
      {:else}
        <div class="head">
          <p class="nothing">
            {#if looked.state === "looking"}{loading(word)}{:else if looked.state === "none"}{noEntry(word)}{:else if looked.state === "offline"}{offlineText}{:else}Word lookup is off. Turn it on in Settings.{/if}
          </p>
          {@render closer()}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  :global(html, body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
  }
  /* Room for the card's shadow inside the window (place.rs CARD_FRAME). */
  .frame {
    padding: 4px 8px 20px;
  }
  /* The extension's word card (content.js `.word-*`), in this window's colour tokens: the same size, spacing, chips and buttons. */
  .card {
    --ink: var(--card-ink);
    --line: var(--card-line);
    --muted: #b3aa98;
    --hover: #312d26;
    --accent-text: #7fb6c2;
    box-sizing: border-box;
    width: 360px;
    max-height: 420px;
    overflow: hidden auto;
    padding: 14px;
    background: var(--card);
    color: var(--ink);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: var(--shadow-card);
    font: var(--text-base) / 1.45 var(--font);
    animation: fade-in 140ms ease-out backwards;
  }
  :global(:root[data-theme="light"]) .card {
    --muted: #5a5448;
    --hover: #e9f0ec;
    --accent-text: #1f5d6b;
  }
  p {
    margin: 0;
  }
  button {
    font: inherit;
    cursor: pointer;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }
  .title {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .title strong {
    font-size: 18px;
    overflow-wrap: anywhere;
  }
  .phonetic {
    color: var(--muted);
    font-size: 13px;
  }
  .play {
    display: grid;
    place-items: center;
    flex: none;
    width: 26px;
    height: 26px;
    padding: 0;
    background: transparent;
    color: var(--ink);
    border: 1px solid var(--line);
    border-radius: 50%;
    font-size: 14px;
  }
  .play:hover {
    background: var(--hover);
  }
  .close,
  .back {
    border: 0;
    background: transparent;
    color: var(--muted);
  }
  .close {
    display: grid;
    place-items: center;
    padding: 0 4px;
  }
  /* motion.css's pending ring, on the icon rather than after it. */
  .close[data-activity]::after {
    position: absolute;
    inset: 0;
    margin: auto;
  }
  .back {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    margin: 0 0 6px -4px;
    padding: 2px 6px 2px 0;
    font-size: 12px;
  }
  .close:hover,
  .back:hover {
    color: var(--ink);
  }
  .part {
    margin: 12px 0 2px;
    color: var(--muted);
    font-size: 12px;
    font-style: italic;
  }
  ol {
    margin: 0;
    padding-left: 20px;
    font-size: 13px;
  }
  li + li {
    margin-top: 4px;
  }
  .slang {
    padding: 0 6px;
    background: var(--hover);
    border-radius: 999px;
    color: var(--muted);
    font-size: 11px;
    font-weight: 600;
  }
  .example {
    display: block;
    color: var(--muted);
    font-style: italic;
  }
  .note,
  .nothing {
    color: var(--muted);
  }
  .note {
    margin-top: 12px;
    font-size: 12px;
  }
  .related {
    margin-top: 8px;
    font-size: 12px;
  }
  .related b {
    display: block;
    margin-bottom: 4px;
    font-weight: 650;
  }
  .sense {
    margin: 6px 0 3px;
    color: var(--muted);
    font-size: 11px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chip {
    padding: 2px 9px;
    background: var(--hover);
    color: var(--ink);
    border: 1px solid transparent;
    border-radius: 999px;
    font-size: 12px;
  }
  .chip:hover {
    border-color: var(--accent-text);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 12px;
  }
  .replace {
    min-height: 32px;
    padding: 5px 12px;
    background: var(--teal);
    color: var(--on-accent);
    border: 1px solid var(--teal);
    border-radius: 8px;
    font-size: 13px;
    font-weight: 600;
  }
  .credit {
    margin-top: 12px;
    color: var(--muted);
    font-size: 11px;
  }
  .credit a {
    color: inherit;
  }
  @keyframes fade-in {
    from {
      opacity: 0;
    }
  }
</style>
