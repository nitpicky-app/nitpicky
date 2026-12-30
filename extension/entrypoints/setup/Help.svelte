<script lang="ts">
  import Disclosure from "../../lib/ui/Disclosure.svelte";
  import { TOPICS as PROBLEMS } from "../../lib/browser-checks";
  import { canDictate, canRewrite, catalog, size } from "../../lib/uses";
  const FIXES = (["nothing", "model", "desktop", "download", "dictation"] as const).filter((part) => part !== "dictation" || canDictate);
  const TOPICS: [string, string[]][] = [
    ["How checking works", ["Nitpicky checks each sentence when you pause, not as you type each letter. A red wavy underline is a likely error, and an amber dashed one is a clearer way to say something. When Nitpicky has fixes it isn't sure of, its panel offers to show them; Accept all leaves those alone. Nothing changes until you accept it.",
      "The pill near your text box shows how many suggestions there are, and clicking it opens a summary. To stop checking somewhere, use Pause on this site on the popup's Home tab. Sites, in its Settings tab, lets you skip a list of sites or check only the ones you choose."]],
    ["How good are the suggestions?", ["Nitpicky would rather miss an error than change something that was fine, so it won't catch everything. Use it as a second look, not a final check. Each model card shows how often it finds mistakes and how often its fixes match a human editor's.",
      "A suggestion that doesn't match an editor's can still be fine, because editors disagree too."]],
    ["Rewriting text", ["Select at least three words and choose Rewrite. Nothing is rewritten unless you ask, and nothing is replaced until you choose Replace." + (canRewrite ? "" : " Rewrites come from the Nitpicky desktop app."),
      ...(canRewrite ? [`The rewriter is a model of its own (${size(catalog.REWRITER.downloadGb * 1000)}, or ${size(catalog.REWRITER_4B.downloadGb * 1000)} for the larger one), added on the Rewriter page of these settings. It runs in this browser, on the graphics card if there is one the browser can use. The first rewrite takes longer while the model loads, and it leaves the memory after five minutes without a rewrite.`, "While the Nitpicky desktop app is open, its rewriter is used instead."] : []),
      "You can also run the rewriter with llama.cpp yourself: llama-server -m nitpicky-rewriter-2b.Q8_0.gguf --cache-ram 0 --parallel 4 --ctx-size 8192 (llama.cpp build 12855 or newer)."]],
    ["Using your own model", ["In the Nitpicky desktop app's settings, choose Your own model for grammar or for rewriting. Pick a GGUF file you already have, or search Hugging Face and download one. The app tries it first and keeps it only if it works.", "We haven't tested these models, so expect more unneeded changes. Only use files from makers you trust. The desktop app contacts Hugging Face only when you search, paste a link or download. It sends your search words or the model's name, never your writing."]],
    ["Word lookup and Find sources", ["Both are off until you turn them on. Word lookup sends only the word you double-clicked to Wiktionary. Find sources sends the text you selected to Crossref, and only when you click Find sources."]],
    ["Read aloud", ["Select text and choose Read aloud. It runs on your computer, and you can change the voice and reading speed in the popup's Tools tab. The first use downloads the voice, about 130 MB."]],
    ["Your privacy", ["Unless you use Find sources or Word lookup, or turn on Share suggestions in Settings, your text stays on this device. Checks, rewrites and Read aloud run on your computer, and models and the voice are only downloaded, never sent your writing." + (canDictate ? " Dictation runs on your computer; your voice is never sent or saved." : ""), "If the Nitpicky desktop app is running, each sentence is sent to it at 127.0.0.1 (port 8080, or 18080 or 28080 when another program uses that one), or to whatever other program answers there as Nitpicky does. That address is this computer only, and it leaves nothing on the network.", "If you installed Nitpicky from a file, its popup asks GitHub for the newest version number, at most once a day, and tells you when there is one. Nothing about you goes with it. Turn it off in Settings, General.", "Share suggestions is off until you turn it on. Then each suggestion you accept or reject is sent, with its sentence and the model and version, to Nitpicky's own server, after emails, links, @handles and numbers are masked. Nothing is sent from password boxes, private windows or sites Nitpicky doesn't check. Reports are kept private and used only to test and train Nitpicky. Settings, See what's been sent, lists them."]],
  ];
</script>

<section class="help">
  <h2 tabindex="-1">Help</h2>
  <h3>Troubleshooting</h3>
  <ul class="fixes">{#each FIXES as part}<li><a href="#fix-{part}">{PROBLEMS[part].title}</a></li>{/each}</ul>
  {#each TOPICS as [title, paragraphs]}
    <div class="topic"><Disclosure label={title}>{#each paragraphs as p}<p>{p}</p>{/each}</Disclosure></div>
  {/each}
</section>

<style>
  h2 { margin: 0 0 var(--space-3); font-size: 19px; }
  h3 { margin: 0 0 var(--space-2); font-size: var(--text-base); }
  .fixes { display: grid; gap: var(--space-3); margin: 0 0 var(--space-5); padding: 0; list-style: none; }
  .fixes a { color: var(--ink); text-underline-offset: 3px; }
  .topic :global(button) { font-size: var(--text-base); }
  p { color: var(--muted); max-width: 64ch; margin: var(--space-2) 0; }
</style>
