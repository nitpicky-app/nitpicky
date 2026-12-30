// The optional models beside the grammar checker, for the cards in the popup's Tools tab: the Rewriter (on llama-server)
// and the read-aloud voice. Every number here was measured; a missing number means it hasn't been.
// The grammar models' own facts are in lib/models.ts.
globalThis.NitpickyCatalog = (() => {
  // Our rewriter on the writer's own llama-server. The 2B is the default everywhere: the numbers are from the
  // test machine (Q8_0, llama.cpp build 12855, CPU, 12 threads) on 250 development passages, usable = passes every check, with one retry
  // (Fast rewrites) and best of 4 (the default). Seconds: one request on an idle machine (rewrite-latency.mjs, medians over 40 dev passages): one
  // retry and best of 4; memory of the running server with its prompt cache off (--cache-ram 0). `browser`: in the extension, on the same machine's
  // processor (4 passages of 54 to 58 words, best of 4); memory is what Chrome uses above what it did before.
  const REWRITER = {
    name: "Nitpicky Rewriter", size: "2B", file: "nitpicky-rewriter-2b.Q8_0.gguf", link: null, onRequest: true,
    blurb: "Rewrites a selection more clearly in your own voice, on your computer. It checks its own work and says when a rewrite didn't pass.",
    usable: 72.8, usableBest4: 80.0, secondsPer100Words: 5.8, secondsPer100WordsBest4: 12.3, seconds: 2.46, // seconds: a 20-word sentence with the default best of 4
    memoryGb: 2.7, downloadGb: 2.0, minLlamaBuild: 12855,
    browser: { memoryGb: 2.9, secondsPer100WordsBest4: 19 },
  };
  // The slower, fuller option, the desktop's "best quality": on the same 250 passages (one retry 75.6, best of 4 82.4), about 4x the time
  // (44.7 s per 100 words with best of 4). Meaning slips tie with the 2B. Its one-retry speed and memory aren't measured.
  const REWRITER_4B = { ...REWRITER, size: "4B", file: "nitpicky-rewriter-4b-rs4d.Q8_0.gguf", usable: 75.6, usableBest4: 82.4,
    secondsPer100Words: undefined, secondsPer100WordsBest4: 44.7, seconds: undefined, memoryGb: undefined, downloadGb: 4.5,
    browser: { memoryGb: 7.3, secondsPer100WordsBest4: 55 } };

  const READER = {
    name: "Pocket TTS voice", size: "100M", blurb: "Reads text aloud on your computer. Nothing you read leaves it. The first use downloads the model.",
    speedLabel: "Keeps up with speech", speedValue: 60, memoryGb: 1, downloadGb: 0.13, link: "https://huggingface.co/kyutai/pocket-tts",
  };
  const DEFAULT_VOICE = "alba";
  const VOICES = {
    "British": [["alba", "Alba"], ["anna", "Anna"], ["eponine", "Eponine"], ["fantine", "Fantine"], ["paul", "Paul"], ["vera", "Vera"]],
    "American": [["bill_boerst", "Bill"], ["george", "George"], ["jane", "Jane"]],
  };

  // A saved voice that is no longer offered reads in the default one.
  const knownVoice = (id) => (Object.values(VOICES).flat().some(([voice]) => voice === id) ? id : DEFAULT_VOICE);

  const speedText = (seconds) => `About ${seconds < 1 ? seconds.toFixed(2).replace(/0$/, "") : seconds < 3 ? seconds.toFixed(1) : Math.round(seconds)} s a sentence`;

  const gb = (n) => `${n.toFixed(1).replace(/\.0$/, "")} GB`;

  const REFERENCE_THREADS = 16; // the machine the speeds were measured on
  const MIN_TIMINGS = 5; // this computer's own timings take over once there are this many
  const SENTENCES_IN_PARAGRAPH = 5, WORDS_PER_SENTENCE = 20;
  const COMFORTABLE_SECONDS = 1.5;
  const median = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];

  // Real timings when there are enough, or else a guess from the thread count.
  // ponytail: threads are a rough stand-in for CPU speed, so never guess faster than the machine that was measured.
  function secondsHere(model, threads, times = []) {
    if (times.length >= MIN_TIMINGS) return { seconds: median(times), measured: true };
    if (model.seconds === undefined) return null;
    return { seconds: model.seconds * (threads ? Math.max(1, (model.referenceThreads || REFERENCE_THREADS) / threads) : 1), measured: false, threads };
  }

  const WAITS = [[0.6, "good", "Feels instant: suggestions appear as soon as you pause"], [COMFORTABLE_SECONDS, "good", "A brief wait after you pause"],
    [4, "tight", "A noticeable wait after each sentence"], [Infinity, "bad", "Too slow for checking as you type"]];
  const REWRITE_WAITS = [[30, "good", "A short wait for a rewrite you asked for"], [90, "tight", "A long wait for each rewrite"], [Infinity, "bad", "Very slow, even for a rewrite you asked for"]];

  // How using the model on this computer will feel, in words.
  function experience(model, here) {
    if (!here) return { level: "unknown", text: "How it will feel on this computer isn't known yet. Timings appear after a few checks." };
    const source = here.measured ? "measured on this computer" : here.threads ? "a rough estimate for this computer" : "measured on one fast computer";
    const per100Words = (here.seconds * 100) / WORDS_PER_SENTENCE;
    const [, level, label] = (model.onRequest ? REWRITE_WAITS : WAITS).find(([limit]) => (model.onRequest ? per100Words : here.seconds) <= limit);
    const paragraph = Math.max(1, Math.round(here.seconds * SENTENCES_IN_PARAGRAPH));
    const detail = model.onRequest ? `About ${Math.round(per100Words)} s per 100 words` : `${speedText(here.seconds)}, or ${paragraph} s for a whole paragraph`;
    return { level, text: `${label}. ${detail}, ${source}.` };
  }

  async function readMemory() {
    try {
      const { capacity, availableCapacity } = await chrome.system.memory.getInfo();
      return { capacity: capacity / 2 ** 30, free: availableCapacity / 2 ** 30 };
    } catch {
      return null;
    }
  }

  // Compares a model's needs with this computer. `memory` is capacity and free memory in GB, or null if unknown.
  function fit(model, memory) {
    if (!model.memoryGb) return { level: "unknown", text: "Memory needs not measured yet." };
    const needs = `Needs about ${gb(model.memoryGb)} of memory (RAM)`;
    if (!memory) return { level: "unknown", text: `${needs}.` };
    const has = `this computer has ${gb(memory.capacity)}`;
    if (model.memoryGb > memory.capacity * 0.8) return { level: "bad", text: `Probably too big. ${needs}, and ${has}.` };
    if (model.memoryGb * 1.2 > memory.free) return { level: "tight", text: `Should run if you close other apps. ${needs}, and ${gb(memory.free)} is free now.` };
    return { level: "good", text: `Fits this computer. ${needs}, and ${has}.` };
  }

  return { REWRITER, REWRITER_4B, READER, DEFAULT_VOICE, VOICES, knownVoice, speedText, fit, secondsHere, experience, readMemory };
})();
