// The grammar tagger in the offscreen page: one sentence in, the corrected sentence out, the way the Python browser tier
// starts it (nitpicky_model/test_engine_parity.py): onnxruntime-web's WebAssembly build (extension/grammar, from setup-grammar.mjs),
// the model's files from the extension's private storage (models/grammar, added on models.html), spaCy's word rules
// (tokenizer-rules.json) and the tagger in tagger-engine.js. The contraction list is easy_merge.CONTRACTIONS.
// llm-engine.js turns the corrected sentence into suggestions with the same voice filters as every other engine.
// The sound-alike head (heads.js) runs when the model folder has a model exported with its hidden layer (onnx_export --hidden) and
// head-soundalike.json (export_heads.py); the run-on fixer when head-punct.json is there too; the spelling layer when spelling.json
// is (export_spelling.py); the possessive head when head-possessive.json and spelling.json are; the easy model when easy.onnx is.
globalThis.NitpickyGrammar = (() => {
  const RN = globalThis.NitpickyRulesNew;  // rules-new.js, loaded before this file
  const FILES = { model: "model.onnx", config: "config.json", tokenizer: "tokenizer.json", verbs: "verb-form-vocab.txt" };
  const NEGATIVES = ["dont", "isnt", "arent", "wasnt", "werent", "doesnt", "didnt", "couldnt", "wouldnt", "shouldnt", "hasnt", "havent",
                     "hadnt", "mustnt", "neednt", "aint"];
  const CONTRACTIONS = new Map([...NEGATIVES.map((w) => [w, `${w.slice(0, -2)}n't`]),
    ["im", "I'm"], ["ive", "I've"], ["youre", "you're"], ["youve", "you've"], ["youll", "you'll"], ["youd", "you'd"], ["theyre", "they're"],
    ["theyve", "they've"], ["theyll", "they'll"], ["theyd", "they'd"], ["weve", "we've"], ["hes", "he's"], ["hed", "he'd"], ["shes", "she's"],
    ["itll", "it'll"], ["itd", "it'd"], ["thats", "that's"], ["thatll", "that'll"], ["whats", "what's"], ["whatll", "what'll"],
    ["whos", "who's"], ["whod", "who'd"], ["theres", "there's"], ["couldve", "could've"], ["wouldve", "would've"], ["shouldve", "should've"],
    ["mightve", "might've"], ["mustve", "must've"]]);
  const WORD = /(?<![\w@#/.'’-])[A-Za-z]+(?![\w'’/@-])/g;
  // Rule toggles (rules.js): `R` is the writer's override map, one per check, passed down every layer; none = the rules as shipped.
  const on = (R, id) => globalThis.NitpickyRules.on(R, id);
  let ready = null, sound = null, possessive = null, runons = null, spelling = false, easy = null, participles = null, easyWide = false;
  let large = null, shared = null, verbBases = null, headSets = [];  // the thorough model and what it shares with the main one: { ort, config, decode }

  // Contractions written without their apostrophe that are never real words (easy_merge.contraction_edits): span edits on words
  // no other edit touches; capitals ("IM") and handles or links are left alone.
  function contractionEdits(text, taken = []) {
    const out = [];
    for (const m of text.matchAll(WORD)) {
      const word = m[0], fix = CONTRACTIONS.get(word.toLowerCase()), start = m.index, end = start + word.length;
      if (!fix || (word.length > 1 && word === word.toUpperCase()) || taken.some(([a, b]) => start < b && a < end)) continue;
      out.push({ start, end, replacement: fix[0] !== "I" && /^[A-Z]/.test(word) ? fix[0].toUpperCase() + fix.slice(1) : fix, rule: "contractions" });
    }
    return out;
  }
  const contractions = (text) => apply(text, contractionEdits(text));

  function apply(text, edits) {
    let out = "", at = 0;
    for (const e of [...edits].sort((a, b) => a.start - b.start)) {
      out += text.slice(at, e.start) + e.replacement;
      at = e.end;
    }
    return out + text.slice(at);
  }

  async function readFile(name, from = "grammar") {
    const root = await navigator.storage.getDirectory();
    const folder = await (await root.getDirectoryHandle("models")).getDirectoryHandle(from);
    return (await folder.getFileHandle(name)).getFile();
  }

  function load() {
    ready ??= (async () => {
      const ort = await import(chrome.runtime.getURL("grammar/ort.wasm.min.mjs"));
      ort.env.wasm.wasmPaths = chrome.runtime.getURL("grammar/");
      ort.env.wasm.numThreads = Math.max(1, Math.min(4, navigator.hardwareConcurrency || 1));
      globalThis.NitpickyWordSplit.load(await (await fetch(chrome.runtime.getURL("tokenizer-rules.json"))).json());
      globalThis.NitpickyBPE.load(JSON.parse(await (await readFile(FILES.tokenizer)).text()));
      const config = JSON.parse(await (await readFile(FILES.config)).text());
      easyWide = config.easy_wide === true;  // Light's folder says so ; Standard's and Thorough's never do
      globalThis.NitpickySpell.setRereadKnown(easyWide);
      const decode = globalThis.NitpickyTagger.verbDecoder(await (await readFile(FILES.verbs)).text());
      const bytes = new Uint8Array(await (await readFile(FILES.model)).arrayBuffer());
      const session = await ort.InferenceSession.create(bytes, { executionProviders: ["wasm"], graphOptimizationLevel: "all" });
      sound = await readFile("head-soundalike.json").then(async (f) => {
        const head = JSON.parse(await f.text());
        headSets = head.sets.map((s) => new Set(s.map((i) => head.members[i].join(" "))));  // easy_merge.head_sets
        return globalThis.NitpickyHeads.soundalike(head);
      }).catch(() => null);
      const engine = globalThis.NitpickyTaggerEngine.create({ ort, session, config, decode });
      shared = { ort, config, decode };
      // The easy-mistakes model (easy.onnx, 128 pieces) when it's in the folder: its sound-alike swaps, could of, participles after
      // have, run-on splits, and apostrophes, verb number and the head's 58 sound-alike sets
      // (easy_merge.easy_kind with WEAK_KINDS on). Same labels as the main model, so the same config.
      easy = await readFile("easy.onnx").then(async (f) => globalThis.NitpickyTaggerEngine.create({ ort, config, decode, maxLength: 128,
        session: await ort.InferenceSession.create(new Uint8Array(await f.arrayBuffer()), { executionProviders: ["wasm"], graphOptimizationLevel: "all" }) })).catch(() => null);
      participles = new Set((await (await readFile(FILES.verbs)).text()).split(/\s+/).filter((l) => l.endsWith(":VBD_VBN")).map((l) => l.split(":")[0]));
      verbBases = basesOf((await (await readFile(FILES.verbs)).text()).split(/\s+/).filter(Boolean));
      globalThis.NitpickyRulesNew.setVerbBases(verbBases);  // name_like and too_fix read the verb list
      // The spelling layer (spell.js) when spelling.json is in the model folder.
      spelling = await readFile("spelling.json").then(async (f) => { globalThis.NitpickySpell.load(JSON.parse(await f.text())); return true; }).catch(() => false);
      // The possessive head (head-possessive.json) with its guards; they need the spelling dictionary.
      const inflected = new Set((await (await readFile(FILES.verbs)).text()).split(/\s+/).filter((l) => l.includes(":VB_")).map((l) => l.split(":")[0].split("_")[1]));
      possessive = spelling ? await readFile("head-possessive.json").then(async (f) => globalThis.NitpickyHeads.possessive(JSON.parse(await f.text()),
        globalThis.NitpickySpell.known, inflected)).catch(() => null) : null;
      // The run-on fixer with the punctuation head as its scorer and the quiet flag (flag_min 0.6), as in the Python tier.
      runons = await readFile("head-punct.json").then(async (f) => globalThis.NitpickyRunOns.create({
        scorer: globalThis.NitpickyHeads.punctScorer(JSON.parse(await f.text()), engine.read), flagMin: 0.6 })).catch(() => null);
      return engine;
    })().catch((error) => { ready = null; throw error; });
    return ready;
  }

  // The thorough model (models/grammar-large): the large student, loaded on first use. Same tokenizer, labels and verb
  // list as the main model, so only its weights are read. In WebAssembly it needs about 3 GB of the runtime's memory, which is capped
  // at 4 GB; the main and easy models already hold about 2 GB of theirs. So it gets a runtime of its own: a second instance of the
  // same module (the query makes the browser load it again), with its own 4 GB. Tensors must come from the instance that runs them.
  function loadLarge() {
    large ??= (async () => {
      await load();
      const ort = await import(`${chrome.runtime.getURL("grammar/ort.wasm.min.mjs")}?instance=large`);
      ort.env.wasm.wasmPaths = chrome.runtime.getURL("grammar/");
      ort.env.wasm.numThreads = shared.ort.env.wasm.numThreads;
      const bytes = new Uint8Array(await (await readFile(FILES.model, "grammar-large")).arrayBuffer());
      const session = await ort.InferenceSession.create(bytes, { executionProviders: ["wasm"], graphOptimizationLevel: "all" });
      return globalThis.NitpickyTaggerEngine.create({ ...shared, ort, session });
    })().catch((error) => { large = null; throw error; });
    return large;
  }

  // The browser tier's base settings (keep 0.0, minimum error probability 0.6, five passes).
  // easy_merge.SOUND, MODALS, PERFECT, EXPANSIONS: what the easy model may add, and the head's contraction repair.
  const SOUND = [["its", "it's"], ["your", "you're"], ["their", "there", "they're"], ["then", "than"], ["to", "too"], ["lose", "loose"],
    ["whose", "who's"], ["lets", "let's"], ["alot", "a lot"], ["would of", "would have"], ["could of", "could have"], ["should of", "should have"],
    ["must of", "must have"], ["were", "we're", "where"]].map((g) => new Set(g));
  const MODALS = new Set(["could", "would", "should", "must", "might", "may"]), PERFECT = new Set(["have", "has", "had", "'ve", "having"]);
  const EXPANSIONS = { "you're": ["you are", "you"], "it's": ["it is", "it has", "it"], "they're": ["they are", "they"], "we're": ["we are", "we"],
    "who's": ["who is", "who"] };
  const plain = (t) => t.toLowerCase().replace(/[^a-z' ]/g, "").trim();
  function easyKind(old, neu, before, after, R) {
    const o = plain(old), n = plain(neu);
    if (SOUND.some((g) => g.has(o) && g.has(n) && o !== n)) return true;
    if (o === "of" && n === "have" && MODALS.has(before.toLowerCase())) return true;
    if (PERFECT.has(before.toLowerCase()) && participles.has(`${o}_${n}`)) return true;
    if (weakKind(o, n)) return true;
    if (easyWide && wideKind(old, neu, globalThis.NitpickySpell.known)) return true;  // Light only: one word's capitals, or one real word for another
    if (on(R, "split-stops") && loneStop(old, neu, before, after)) return true;  // rule "split-stops" (SPLIT_STOPS)
    return /[.;!?] [A-Z]/.test(neu) && !/[.;!?] [A-Z]/.test(old);
  }
  // Light's wide easy gate (nitpicky_model/easy_wide.py, grammar.rs wide_kind; the cases are shared/fixtures/easy_wide_cases.json): one word's
  // capitals changed, or one real word swapped for another (both 3+ letters, 1-2 letters apart, both known).
  function wideKind(old, neu, known) {
    const o = old.trim(), n = neu.trim(), letters = /^\p{L}+$/u;
    if (!o || !n || o === n || !letters.test(o) || !letters.test(n)) return false;
    const a = [...o.toLowerCase()], b = [...n.toLowerCase()];
    if (a.join("") === b.join("")) return true;
    if (a.length < 3 || b.length < 3) return false;
    let row = Array.from({ length: b.length + 1 }, (_, j) => j);
    a.forEach((x, i) => { let prev = row[0]; row[0] = i + 1; b.forEach((y, j) => { const up = row[j + 1]; row[j + 1] = Math.min(up + 1, row[j] + 1, prev + (x !== y)); prev = up; }); });
    return row[b.length] <= 2 && known(a.join("")) && known(b.join(""));
  }
  // easy_merge.lone_stop (EK1, SPLIT_STOPS on by default): the edit only adds a . ! ? to a word (or turns the comma after it into one)
  // and a capital word follows: "problem I" -> "problem. I". Not an abbreviation ("Mr"), an initial or a small number ("10. Apples"),
  // and not at the end of the text. ponytail: digits are ASCII only; Python's isdigit also takes superscripts and other Unicode digits.
  // Python's \s (JS's differs: Python adds U+001C..U+001F and U+0085, and has no U+FEFF) before a capital.
  const PY_SPACE_CAP = /^[\t-\r\x1c-\x20\x85\xa0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000][A-Z]/;
  // The last run of Python's [\w'] in the text before an edit ("" if none). Python's \w is Unicode, so "né" is one word.
  const lastWord = (text) => (text.match(/[\p{L}\p{N}_']+/gu) || [""]).pop();
  function loneStop(old, neu, before, after) {
    const stem = neu.slice(0, -1);
    if (!/[.!?]$/.test(neu) || stem !== old.replace(/,+$/, "")) return false;
    const word = (stem || before).toLowerCase();
    return PY_SPACE_CAP.test(after) && [...word].length > 1 && !NOT_ENDS.has(word) && !/^[0-9]+$/.test(word);
  }
  // easy_merge.weak_kind: an apostrophe added or removed, a verb's number changed, or a swap inside one of the head's sets.
  function weakKind(o, n) {
    const inSet = (s) => s.has(o) && s.has(n) && o !== n;
    if (o === n || o.includes(" ") || n.includes(" ")) return headSets.some(inSet);
    if (o.replace(/'/g, "") === n.replace(/'/g, "")) return true;
    const a = verbBases && verbBases.get(o), b = verbBases && verbBases.get(n);
    const pair = new Set([o, n]), same = (x, y) => pair.size === 2 && pair.has(x) && pair.has(y);
    if (a && b && [...a].some((x) => b.has(x)) && (o.endsWith("s") !== n.endsWith("s") || same("was", "were") || same("is", "are"))) return true;
    return headSets.some(inSet);
  }
  const escape = (t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  // agree_case: the head's member, capitalized when the edit's replacement starts with a capital ("WERE" gives "Were").
  const caseMember = (neu, member) => (/^\p{Lu}/u.test(neu) ? member[0].toUpperCase() + member.slice(1) : member);
  function agree(src, e, cands) {
    for (const c of cands || []) {
      if (!(e.start <= c.start && c.end <= e.end) || c.p < 0.5) continue;
      const neu = e.replacement, member = c.replacement, oldWord = src.slice(c.start, c.end);
      // A deletion of a contraction with its space (Thorough's " you're") is a vote too; not a repeated
      // word's, and not a deleted "to" (a word the writer didn't need, not a "too")
      const near = [...(src.slice(0, c.start).match(/[\p{L}\p{N}_'’]+/gu) || []).slice(-1), ...(src.slice(c.end).match(/[\p{L}\p{N}_'’]+/u) || [])];
      if (!neu && src.slice(e.start, e.end).trim() === oldWord && /['’]/.test(oldWord) && !near.some((w) => w.toLowerCase() === oldWord.toLowerCase())) {
        return { ...e, start: c.start, end: c.end, replacement: member, rule: "soundalike" };
      }
      if (src.slice(e.start, e.end) === oldWord) {
        // agree_case: a capitalization-only edit ("were" -> "Were") is no vote that the word is wrong: the head's member replaces it
        // only above the head's own set threshold, not at 0.5 ("were you able" stays, not "where you able")
        if (spelling && globalThis.NitpickySpell.bf().agree_case && neu.toLowerCase() === oldWord.toLowerCase()) {
          if (c.p < sound.threshold(c.set)) return e;
          return { ...e, replacement: caseMember(neu, member), rule: "soundalike" };
        }
        return { ...e, replacement: member, rule: "soundalike" };  // the head's repair is the soundalike rule's (provenance)
      }
      for (const form of EXPANSIONS[member.toLowerCase()] || []) {
        const m = new RegExp(`\\b${escape(form)}\\b`, "i").exec(neu);
        if (m && !neu.toLowerCase().split(/\s+/).includes(oldWord.toLowerCase())) {
          const cased = /^[A-Z]/.test(m[0]) ? member[0].toUpperCase() + member.slice(1) : member;
          return { ...e, replacement: neu.slice(0, m.index) + cased + neu.slice(m.index + m[0].length), rule: "soundalike" };
        }
      }
    }
    return e;
  }
  const quoteMarks = (t) => (t.match(/["\u201c\u201d]/g) || []).length;
  // The quote guard's one exception. The sentence cut keeps a lone quote run after a
  // sentence's end in that sentence (`she says. "`); an edit that turns it into itself without that run may go. `says."` stays guarded.
  const TRAILING_QUOTE = /(?<=[.!?])[\t-\r\x1c-\x20\x85\xa0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+["'\u2018\u2019\u201c\u201d]+$/;
  function dropsTrailingQuote(src, e) {  // (rule "stray-quote" is read by the caller)
    const m = TRAILING_QUOTE.exec(src);
    return !!m && src.slice(0, e.start) + e.replacement + src.slice(e.end) === src.slice(0, m.index);
  }

  // easy_merge.merge's clean-ups on the merged text. tokenized(): text in the benchmarks' tokenized form keeps its spaces before marks.
  function tokenized(src) {
    const marks = [...src.matchAll(/(\S?)(\s?)[,.;:!?](?=\s|$)/g)];
    return marks.length >= 2 && marks.every((m) => m[2]);
  }
  // easy_merge.spacing(): a missing space after a stop, question mark or comma between two ordinary words ("draft.Can", "neutral,ground"),
  // never in numbers, addresses, file names, code or abbreviations. Needs the dictionary (spelling.json).
  function spacing(text) {  // (rule "spacing" is read by tidy)
    const known = globalThis.NitpickySpell.known;
    const isLower = (w) => /\p{Ll}/u.test(w) && !/\p{Lu}/u.test(w);
    return text.replace(/(?<=[A-Za-z]) ,(?=[A-Za-z]{2,})/g, ", ").replace(/\S+/g, (chunk) => {  // "apples ,bananas" first
      if (/[/@\:_=<>#\d(){}\[\];]|www|\.(?:com|org|net|io|js|py|pdf|txt|html?)\b/i.test(chunk)) return chunk;
      return chunk.replace(/([A-Za-z]{2,})([.?!,])(?=([A-Za-z]{2,}|I)(?:[^A-Za-z]|$))/g, (all, left, mark, right) =>
        isLower(mark === "," ? left.slice(1) : left) && known(left.toLowerCase()) && (right === "I" || (known(right.toLowerCase()) && (mark === "," || (/^[A-Z]/.test(right) && isLower(right.slice(1))))))
          ? `${left}${mark} ` : all);
    });
  }
  // easy_merge.NUMBER_HYPHEN: a hyphen the model puts after a number stands alone in its tokens: "a five - day trip"
  const NUMBER_HYPHEN = /(?<![A-Za-z0-9])([0-9]+|one|two|three|four|five|six|seven|eight|nine|ten|twelve|fifteen|twenty|thirty|forty|fifty|sixty|ninety|hundred) - ([a-z]+)( - (?=old))?/gi;
  // trace (llm-engine.js Trace): each step says which rule changed the text, as in easy_merge.merge
  function tidy(src, out, R, trace = globalThis.NitpickyLLM.NULL_TRACE) {
    out = out.split(/\s+/).filter(Boolean).join(" ");
    trace.step(out);
    if (!tokenized(src)) {
      out = out.replace(/(?<=\w) ([.,;:!?])(?=\s|$)/g, "$1");
      if (!src.includes(" - ")) out = out.replace(NUMBER_HYPHEN, (_m, number, unit, old) => `${number}-${unit}${old ? "-" : ""}`);
      trace.step(out);
      if (spelling && on(R, "spacing")) { out = spacing(out); trace.step(out, "spacing"); }
    }
    if (!src.includes("..")) out = out.replace(/(?<!\.)\.\.(?!\.)/g, ".");  // a stop from two edits at the same place
    out = capitalAfterNewStop(src, out);
    trace.step(out);
    return out;
  }

  // easy_merge.no_new_end (spelling.json's final_stop): a sentence that ends without a mark (after trailing emoji,
  // quotes, brackets) gets no . ? ! at its end from any edit; a wrong end mark and stops between sentences are kept. After a stop (afterStop: the
  // writer ends the sentence before with one), a sentence that reads as one (not a label or list item) and closes on please or thanks gets a full
  // stop (g10).
  const TAIL = /[^\p{L}\p{N}_.?!,;:\u2026]*$/u;
  function noNewEnd(src, out, afterStop = false) {
    if (afterStop && globalThis.NitpickyRulesNew.readsAsSentence(src)) {
      out = noNewEnd(src, out);
      const t = out.search(TAIL);
      return /\b(?:please|thanks|thank you)$/i.test(out.slice(0, t)) ? `${out.slice(0, t)}.${out.slice(t)}` : out;
    }
    if (!/[\p{L}\p{N}_]$/u.test(src.slice(0, src.search(TAIL)))) return out;
    const t = out.search(TAIL);
    return out.slice(0, t).replace(/(?<=[\p{L}\p{N}_])\s?[.?!]+$/u, "") + out.slice(t);
  }

  // easy_merge.capital_after_new_stop: a sentence end an edit put in ("twice. he", from fp16's thin margins) gets its capital.
  const NOT_ENDS = new Set(["e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "no", "fig", "approx", "cf", "al", "esp", "incl", "wrt", "cp", "resp", "ca", "viz"]);
  function capitalAfterNewStop(src, out) {
    return out.replace(/(\b[\w.]+)([.!?]) ([a-z]\w*)/g, (all, word, mark, next) =>
      NOT_ENDS.has(word.toLowerCase().replace(/\.+$/, "")) || src.includes(`${word}${mark} ${next}`) ? all : `${word}${mark} ${next[0].toUpperCase()}${next.slice(1)}`);
  }

  // easy_merge.case_rules ("Everyday mistakes" flags 9 and 1), the last step on a sentence's text, `caps`: the document has a
  // capital somewhere, `afterStop`: the sentence follows a . ? ! in the text. Rule "capitals" (flag 9): in a text with capitals a
  // lone lowercase i (and i'm, i've, i'll, i'd) and a lowercase dictionary word after . ? ! get capitals, at the sentence's start only
  // when afterStop; not after an abbreviation or an initial. Rule "lower-guard" (flag 1): a text with no capital stays all lowercase.
  const PYS = "\\t-\\r\\x1c-\\x20\\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";  // Python's \s
  const SENTENCE_START = new RegExp(`(^|([^${PYS}]*?)[.!?][${PYS}]+)(["'(]?)([a-z][a-z'’]*)(?=[${PYS},;!?)"]|[.:](?:[${PYS}]|$)|$)`, "gu");  // "http://" is no word
  const STOP_BEFORE = new RegExp(`[.!?][${PYS}]+$`);  // everyday_flags.STOP: the text before a sentence ends with a stop
  // `dictionary`: whether spelling.json is loaded (the words are looked up in it): the engine's own state unless a test says so.
  // `tidy`: tidyCaps of the whole text, asked for a sentence's start. A sentence in another language is left.
  const tidyCaps = (text) => /^["'“‘([*\-_ \t\n]*\p{Lu}/u.test(text) || globalThis.NitpickyTextStage.CAP_I.test(text);
  function caseRules(out, caps, afterStop, R, dictionary = spelling, tidy = true, alien = false) {
    const S = globalThis.NitpickySpell;
    if (dictionary && on(R, "capitals") && caps && !alien && !S.foreign(out)) {
      const lone = new RegExp(globalThis.NitpickyTextStage.LONE_I.source, "gu");
      out = out.replace(lone, (i, at, all) => (/^\s+[A-Z]/.test(all.slice(at + 1)) ? i : "I")).replace(SENTENCE_START, (all, lead, before, quote, word) =>
        !tidy || (!lead && !afterStop) || (lead && !before) || (before && (NOT_ENDS.has(before.toLowerCase()) || before.includes(".") || before.length === 1 || (/^[a-z]+$/.test(before) && !S.isChat(before) && !S.known(before)))) || NOT_ENDS.has(word) || S.isChat(word) || !S.known(word)
          ? all : lead + quote + word[0].toUpperCase() + word.slice(1));
    }
    return dictionary && S.flags().lower_guard && on(R, "lower-guard") && !caps ? out.toLowerCase() : out;
  }

  // The browser tier's order (easy_merge.merge): the tagger's edits; the sound-alike head's, then the possessive head's, where nothing
  // else edits; the spelling
  // layer's sure fixes and the contraction list on words still untouched; then the run-on fixer's sure marks on the result.
  // thorough: the large model makes the main edits; the main model still gives the heads their hidden vectors.
  // The sentence's own counts, raised to "repeated" for the document's repeated words (with their capitalization), as
  // spell.js documentOf() would give for the whole document.
  function docOf(sentence, doc) {
    const own = globalThis.NitpickySpell.documentOf(sentence);
    for (const [w, capitalized] of doc || []) {
      own.counts.set(w, Math.max(own.counts.get(w) || 0, 2));
      if (capitalized) own.capitalized.add(w);
    }
    return own;
  }

  // Verbs that agree with their subject, the subjects that take the plural one, and "Where you going": correct's misread()
  const AGREES = new Set(["am", "is", "are", "was", "were", "has", "have", "do", "does", "don't"]), PLURAL_SUBJECTS = new Set(["i", "you", "we", "they"]);
  const THIRD_S = /^ (?:[a-z]+ ){0,2}[a-z]+sss\b/i;
  const ASKS_WHERE = /^ (?:you|they|we) (?:[a-z]+ing|go|went|live|lived|put|get|got|find|found|work|worked|buy|bought|come|came|eat|ate|stay|stayed|see|saw|keep|kept|park|parked|sleep|slept)\b/i;
  const PLURAL_OF = /\b(?:neither|either|none) of (?:my|the|his|her|our|your|their|these|those) $/i;
  // Words whose "to" takes an -ing form ("I look forward to seeing you").
  const TO_ING = new Set("forward used close closer committed dedicated addicted opposed accustomed devoted objected object admitted resorted accustom similar contribute contributes contributed contributing closest addition lead leads leading prior".split(" "));
  const MONTHS = new Set("January February March April May June July August September October November December".split(" "));
  const DAY = /^ \S+ (?:the )?[0-9]{1,2}(?:st|nd|rd|th)?\b/;  // a month and its day: "febuary 3rd"
  const BE = new Set(["am", "is", "are", "was", "were"]), PRONOUNS = new Set(["i", "he", "she", "it", "we", "you", "they"]);

  // A sentence of a text with no capitals as the taggers read it: a capital first, "I", a full stop. A tagger makes one edit a word at a time, and spent it
  // on the capital ("its raining" -> "Its raining"). Every character keeps its place.
  function dressed(sentence) {
    const text = sentence.replace(/(?<![\p{L}\p{N}_'’@#/.-])i(?![\p{L}\p{N}_@#/.-])/gu, "I"), up = text.slice(0, 1).toUpperCase();
    return (up.length === 1 ? up + text.slice(1) : text) + (/[\p{L}\p{N}]$/u.test(text) ? "." : "");
  }
  // The edits a `dressed` sentence got, on the writer's own `size` characters: in small letters, none on the added full stop.
  const undressed = (size, edits) => edits.filter((e) => e.start < size).map((e) => {
    const replacement = e.replacement.toLowerCase();
    return { ...e, end: Math.min(e.end, size), replacement: e.end > size ? replacement.replace(/[.!?]+$/, "") : replacement };
  });
  // "he is lisening" -> "he listening" took a word the sentence needs: after a pronoun, only the -ing word changes.
  function keepsBe(src, e) {
    const [be, word, more] = src.slice(e.start, e.end).split(" ");
    return word !== undefined && more === undefined && BE.has(be) && !e.replacement.includes(" ") && e.replacement.endsWith("ing")
      && PRONOUNS.has(src.slice(0, e.start).toLowerCase().trim().split(/\s+/).at(-1)) ? { ...e, start: e.start + be.length + 1 } : e;
  }
  // easy_merge.merge's flag 10 (SPELL_FIRST "nonword"): a clitic alone is no word, so "dotn" -> "n't" is a model edit that isn't one.
  const CLITICS = new Set(["n't", "'s", "'re", "'ve", "'ll", "'d", "'m"]);

  // doc: the document's repeated words in this sentence, [[word, ever capitalized]], from llm-engine.js. caps: the
  // document has a capital letter somewhere (llm-engine.js hasCaps); with spelling.json's lower_guard a text with none gets none from any edit.
  // text ("foreign_text"): the whole message the sentence is in, default the sentence itself (easy_merge.merge's `text`).
  // rules: the writer's overrides, {id: bool} (rules.js; none = every rule as shipped), read once here and passed to every layer.
  // afterStop: the sentence follows a . ? ! in its text (rule "capitals" needs it).
  async function correct(sentence, options = {}) {
    const low = await shouted(sentence);
    if (low === null) return correctAsTyped(sentence, options);
    // A sentence in capitals is read in small letters, and what comes back is put in capitals: the models don't know "HAVE", and made "DOG" "DOGs"
    const up = (s) => s.toUpperCase(), big = (list) => list.map((e) => ({ ...e, replacement: up(e.replacement) }));
    const r = await correctAsTyped(low, { ...options, caps: false, text: (options.text ?? sentence).toLowerCase() });
    return { ...r, content: up(r.content), ...(r.flagged && { flagged: up(r.flagged) }), ...(r.optional && { optional: big(r.optional) }), ...(r.maybe && { maybe: big(r.maybe) }), ...(r.unknown && { unknown: r.unknown.map(up) }) };
  }

  // The sentence in small letters when it is typed in capitals: four words or more, most of them words the dictionary has ("NASA FBI CIA DOJ" isn't); else null.
  async function shouted(sentence) {
    if (/\p{Ll}/u.test(sentence) || [...sentence].some((c) => c.toLowerCase().length !== c.length || c.toLowerCase().toUpperCase().length !== c.length)) return null;
    const low = sentence.toLowerCase(), words = low.split(/[^\p{L}'’]+/u).filter((w) => [...w].length > 1);
    if (words.length < 4) return null;
    await load();
    return spelling && words.filter((w) => globalThis.NitpickySpell.known(w)).length * 10 >= words.length * 6 ? low : null;
  }

  async function correctAsTyped(sentence, { thorough = false, doc = [], caps = true, text: message = sentence, rules: given, afterStop = false } = {}) {
    const R = globalThis.NitpickyRules.normalize(given);
    const engine = await load();
    const trace = new globalThis.NitpickyLLM.Trace(sentence);  // which rule made each change (llm-engine.js Trace); the reply's `owners`
    const settings = { keepConfidence: 0, minErrorProb: 0.6, iterations: 5 };
    const tagger = thorough ? await loadLarge() : engine;
    // rule "grammar-model" off: its edits are dropped (it still reads the sentence, for the heads and the spelling layer's context)
    const S = globalThis.NitpickySpell, F = spelling ? S.flags() : {};
    // a text with no capitals is read with them, its edits then made small
    const bare = F.lower_guard && on(R, "lower-guard") && !caps, asRead = bare ? dressed(sentence) : sentence, undress = (list) => (bare ? undressed(sentence.length, list) : list);
    const [proposed] = await tagger.correct([asRead], settings), edits = on(R, "grammar-model") ? undress(proposed) : [];
    // No edit adds or removes a quote mark: in a paragraph, a stray quote at a sentence's edge belongs to the next one.
    // No model edit drops an affix ("affix"); in a sentence in another language ("foreign") none changes a word the dictionary
    // lacks and the spelling layer stays off. "foreign_text": the same when the whole message is in another language.
    let alien = F.foreign && on(R, "foreign") && S.foreign(sentence);
    if (spelling && S.sp().has("foreign_text") && on(R, "foreign") && !alien) {
      alien = S.foreignText(message);  // memoized per message in spell.js, and dropped when the spelling data is loaded again
    }
    const wordsIn = (t) => t.match(/[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu) || [];
    // No model edit changes a term or abbreviation the writer uses (a word missing from the dictionary seen sp_common+ times in web
    // text, or without vowels), unless the new text keeps its letters ("thats" -> "That's")
    const leaves = (e) => spelling && S.sp().size > 0 && wordsIn(sentence.slice(e.start, e.end)).some((w) => S.spLeave(w, R) && !S.spSame(w, e.replacement));
    // rules "quote-marks" (the guard) and "stray-quote" (its one exception), "affix", "foreign" (alien), "web-words" / "abbreviations" (leaves)
    const sameQuotes = (e) => (!on(R, "quote-marks") || quoteMarks(sentence.slice(e.start, e.end)) === quoteMarks(e.replacement)
        || (on(R, "stray-quote") && dropsTrailingQuote(sentence, e)))
      && (!(F.affix && on(R, "affix")) || S.keepsAffix(sentence.slice(e.start, e.end), e.replacement))
      && !(alien && !wordsIn(sentence.slice(e.start, e.end)).every(S.known)) && !leaves(e)
      && !RN.editGated(sentence, e, R);  // Gates (b) a/an by sound, (c) repeated words, (d) discourse markers (rules-new.js)
    const spells = spelling && !alien && on(R, "spelling");
    const soundOn = sound && on(R, "soundalike"), possessiveOn = possessive && on(R, "possessive"), contextOn = F.context && on(R, "context");
    const words = globalThis.NitpickyWordSplit.words(asRead);
    const listOf = ["$START", ...words.map((w) => w[0])];
    // Thorough (consolidate.setup("thorough")): the large model only makes the main edits; the heads' vectors, the spelling layer's label
    // probabilities and keep reads are the main model's (as in Python), so it reads the sentence too (one pass).
    if (thorough && (soundOn || possessiveOn || contextOn)) await engine.labelsOf([listOf]);
    const at = (soundOn || possessiveOn) && engine.vectorsFor(listOf);
    // Flag 4: the spelling layer ranks by the main tagger's label probabilities (Light, Standard; Thorough: the main model's too), from
    // the first pass it made on the sentence; no extra model run.
    const context = contextOn ? S.contextFor(words, engine.labelsFor(listOf), shared.config.label2id) : null;
    // keep_rerank (spell.js): the $KEEP probability of this tier's tagger at the word, in each candidate sentence. `keep.batch` reads all the
    // sentence's unknown words in ONE tagger batch (a sentence not read before; none when all were); asked again for the second spelling pass,
    // answered from here.
    // A word that only wants its capital is the right word too, where the writer has it ("gmail") and where it opens a sentence ("hello there!").
    const keepId = shared.config.label2id[shared.config.keep_label], capitalId = shared.config.label2id.$TRANSFORM_CASE_CAPITAL, asked = new Map(), key = (s, start) => JSON.stringify([s, start]);
    let own = sentence;  // the writer's sentence, with the fixes made before the spelling layer's last pass
    const readKeeps = async (asks) => {
      const todo = new Map();
      for (const { sentences, start } of asks) for (const s of sentences) if (!asked.has(key(s, start))) todo.set(key(s, start), [s, start]);
      const wanted = [...todo.values()], words = wanted.map(([s]) => globalThis.NitpickyWordSplit.words(/[\p{L}\p{N}]$/u.test(s) ? `${s}.` : s));  // a sentence left open is read with its full stop: the one the tagger wants there would count against the last word ("i lost my wallet")
      if (wanted.length) {
        const got = await engine.labelsOf(words.map((w) => ["$START", ...w.map((x) => x[0])]));
        wanted.forEach(([s, start], n) => {
          const at = words[n].findIndex(([, a, b]) => a <= start && start < b);
          asked.set(key(s, start), at >= 0 && got[n]?.[at] ? (got[n][at].get(keepId) || 0) + ((s === own || S.opensSentence(s.slice(0, start))) && got[n][at].get(capitalId) || 0) : 0);
        });
      }
      return asks.map(({ sentences, start }) => sentences.map((s) => asked.get(key(s, start))));
    };
    const keep = spelling && context && S.bf().keep_rerank ? Object.assign(async (sentences, start) => (await readKeeps([{ sentences, start }]))[0], { batch: readKeeps }) : null;
    const d = spells ? docOf(sentence, doc) : null;
    const cands = soundOn && at ? sound.candidates(asRead, words, at) : [];
    // Thorough mode's voice guard: its verb-form changes inside quotes or in dialect are offered, not applied.
    const held = thorough && on(R, "dialect") ? edits.filter((e) => voiceHeld(sentence, e)) : [];
    // easy_merge.merge reads each model's output as text and takes its span edits (word-level, side-by-side changes as one), so
    // flag 10 and the "nothing else edits" checks see the same spans: "short circut" -> "short-circut" is one edit, not a hyphen.
    const asSpans = (list) => globalThis.NitpickyLLM.spanEdits(sentence, apply(sentence, list)).map(({ start, end, replacement }) => ({ start, end, replacement }));
    // a model edit that only passes the quote guard through rule "stray-quote"'s exception is that rule's
    const stray = (e) => on(R, "quote-marks") && on(R, "stray-quote") && quoteMarks(sentence.slice(e.start, e.end)) !== quoteMarks(e.replacement);
    const modelSpans = globalThis.NitpickyLLM.wordsApart(sentence, asSpans(edits.filter((e) => !held.includes(e))), (w) => !spelling || S.known(w));
    // The model deleted both copies of a repeated word ("is is" -> ""): it garbled the sentence, so none of its edits is kept
    const garbled = RN.ruleOn("gate_repeat", R) && modelSpans.some((e) => RN.dropsPair(sentence, e));
    const main = (garbled ? [] : modelSpans).filter(sameQuotes).map((e) => agree(sentence, keepsBe(sentence, e), cands)).map((e) => ({ rule: stray(e) ? "stray-quote" : "grammar-model", ...e }));
    // Flag 10: on a word missing from the dictionary, the spelling layer's sure fix goes first where the model's own replacement
    // there isn't a word ("dotn" -> "n't"); a model's real word keeps its span.
    const over = (e, f) => (e.start < f.end && f.start < e.end) || e.start === f.start;
    const word = (w) => S.known(w) && !CLITICS.has(w.toLowerCase());
    const junk = (e) => !(e.replacement.match(/[A-Za-z']+/g) || ["-"]).every(word);
    // the layer's fix keeps the typo's ending, or the model has another word for it ("reqquest" -> "ask for")
    const ending = (e, f) => { const old = sentence.slice(e.start, e.end); return e.start === f.start && e.end === f.end && (S.ownEnding(old, e.replacement, f.replacement) || globalThis.NitpickyLLM.swapsWords(old, e.replacement)); };
    // The semi and split rules and the apostrophe rule: sure fixes, before the spelling layer and over the models (easy_merge.merge's pre_edits)
    // "spell-first": the spelling layer's edit took a model edit's place; else it is "spelling"
    const spellFirst = (spells && F.spell_first && on(R, "spell-first") ? await S.editsAsync(sentence, [], d, true, context, keep, R, false) : [])
      .filter((f) => !main.some((e) => over(e, f) && !junk(e) && !ending(e, f)))
      .map((f) => ({ ...f, rule: main.some((e) => over(e, f)) ? "spell-first" : "spelling" }));
    // The apostrophe fix ("im" -> "I'm") keeps a capital a model gave the same word
    // (a contraction fix inside a larger model edit goes into that edit: rules_new.fold_contractions)
    const [pre0, main2, spell2] = RN.foldContractions(sentence, RN.preEdits(sentence, R, caps), main, spellFirst);
    const phrases = RN.phraseEdits(sentence, R, caps, [...main2, ...spell2]);
    const pre = RN.keepModelCapital(sentence, pre0, [...main2, ...spell2])
      .filter((p) => !(RN.irregularTable().has(sentence.slice(p.start, p.end).toLowerCase()) && phrases.some((e) => over(p, e))));  // "a womans hat" is "a woman's hat", not "a women hat"
    const table = phrases.filter((e) => !pre.some((p) => over(p, e)));  // the table's fixes, over the models'
    pre.push(...table);
    const first = [...pre, ...spell2.filter((f) => !pre.some((p) => over(p, f)))];
    // The model read the misspelled word: its "is" for "are" after "Yuo" agrees with nothing once that is "You". And "Where you going?" asks where, not were.
    const misread = (e) => {
      const old = sentence.slice(e.start, e.end).toLowerCase(), next = e.replacement.toLowerCase();
      const rest = sentence.slice(e.end), base = old.trimEnd(), tail = next.trimEnd(), after = e.start + base.length + 1;
      // "a dentist appointment" is right as it is
      if (next === `${old}'s` && /^\s*ap\S*.*oint/s.test(rest)) return true;
      // "do these words mean", not "word's"
      if (old.endsWith("s") && next === `${old.slice(0, -1)}'s` && (rest.startsWith(" them")  // "the rules themselves"
        || PLURAL_OF.test(sentence.slice(0, e.start))  // "neither of my brothers like", not "brother's"
        || first.some((f) => f.end + 1 === e.start && /th[eo]se$/.test(f.replacement)))) return true;
      if (/^(?:that|what|he|she|there|where|who|here)s$/.test(old) && next === old.slice(0, -1)) return true;  // "thats fine" is "that's fine", not "that fine"
      if (next && old.split(" ").some((w) => S.isSlang(w) && !next.includes(w))) return true;
      // "gave me sum money": no "a" before the table's "some"
      if ([" a", " an"].some((a) => tail === base + a) && phrases.some((f) => f.start === after)) return true;
      // "I not know": the table adds the "do"
      if ([" do", " did"].some((a) => tail === base + a) && phrases.some((f) => f.start === e.end || f.start === e.end + 1)) return true;
      // "and why did she gave her away": one fix is enough, the table's "give"
      if (old.trim() === "did" && !next.trim() && phrases.some((f) => f.start >= e.end && f.start <= e.end + 8)) return true;
      // "be quite please" and "ask a questions", where the table's fix leaves "please" and "a" right
      if (old === "please" && next === "pleased" && phrases.some((f) => f.end + 1 === e.start)) return true;
      if (!next.trim() && ["a", "an"].includes(old.trim()) && phrases.some((f) => f.start === e.end || f.start === e.end + 1)) return true;
      // "move it to thrusday": no "too" before a name
      if (AGREES.has(old) && AGREES.has(next) && THIRD_S.test(rest)) return true;  // "your addresss" is one address
      if (old === "on" && next === "on a" && rest.startsWith(" safari")) return true;
      if (old === "to" && next === "too" && spelling && S.nameNext(rest)) return true;
      // "in febuary 1998": "on" is for a day
      if (old === "in" && next === "on" && first.some((f) => f.start === e.end + 1 && MONTHS.has(f.replacement)) && !DAY.test(rest)) return true;
      // "I want to go to spaen": no "a Spain"
      if ([" a", " an", " the"].some((a) => tail === base + a && first.some((f) => f.start === after && spelling && S.isName(f.replacement) && !(a === " the" && f.replacement.endsWith("s"))))) return true;
      // "uncomfortable to leave": "leaving" would take the "to" away too; it only follows "looking forward to" and the like
      const before = sentence.slice(0, e.start).toLowerCase().trim().split(/\s+/);
      if (next.endsWith("ing") && !old.endsWith("ing") && before.at(-1) === "to" && !TO_ING.has(before.at(-2))) return true;
      // "He is lisening": nothing is wrong with "is" once the word after it is "listening"
      if (!next.trim() && AGREES.has(old.trim()) && first.some((f) => f.start >= e.end && f.start <= e.end + 1 && f.replacement.endsWith("ing"))) return true;
      return (old === "where" && next === "were" && ASKS_WHERE.test(sentence.slice(e.end)))
        || (AGREES.has(old) && AGREES.has(next) && first.some((f) => f.end + 1 === e.start && PLURAL_SUBJECTS.has(f.replacement.toLowerCase())));
    };
    // "However their are": the table and the model both add the comma
    const oneComma = (e) => (e.replacement.startsWith(",") && first.some((f) => f.end === e.start && f.replacement.endsWith(",")) ? { ...e, replacement: e.replacement.slice(1) } : e);
    const kept = RN.mend(sentence, [...first, ...main2.map(oneComma).filter((e) => !misread(e) && !first.some((f) => over(e, f)) && !RN.echoes(sentence, e, table))]);
    const spans = () => kept.map((e) => [e.start, e.end]);
    const free = (e) => !spans().some(([a, b]) => (e.start < b && a < e.end) || e.start === a);
    for (const e of on(R, "soundalike") ? RN.whoseEdits(sentence) : []) if (!misread(e) && free(e)) kept.push(e);  // "Who's car is" -> "Whose"
    for (const e of soundOn ? undress(sound.edits(asRead, cands, R)) : []) if (!misread(e) && free(e)) kept.push({ ...e, rule: "soundalike" });
    for (const e of possessiveOn && at ? undress(possessive.edits(asRead, possessive.candidates(asRead, words, at))) : []) if (!misread(e) && free(e)) kept.push({ ...e, rule: "possessive" });
    const others = [];  // the easy model's edits outside its sure kinds: `maybe`, below
    if (easy && on(R, "easy-model")) {
      const easyEdits = undress((await easy.correct([asRead], settings))[0]);
      const before = (e) => lastWord(sentence.slice(0, e.start));
      for (const e of asSpans(easyEdits).filter(sameQuotes).map((x) => agree(sentence, x, cands))) {
        if (easyKind(sentence.slice(e.start, e.end), e.replacement, before(e), sentence.slice(e.end), R) && !misread(e) && free(e) && !RN.echoes(sentence, e, table)) {
          // a run-on split by a lone stop is rule "split-stops", the easy model's other edits "easy-model"
          const lone = on(R, "split-stops") && loneStop(sentence.slice(e.start, e.end), e.replacement, before(e), sentence.slice(e.end));
          kept.push(e.rule === "soundalike" ? e : { ...e, rule: lone ? "split-stops" : "easy-model" });
        } else if (!RN.echoes(sentence, e, table)) others.push(e);
      }
    }
    if (spells) {  // Document counts + the typo guard
      // an edit that only gives a word its capital doesn't stop the word's fix ("wat" -> "Wat": "What")
      const capital = (e) => { const old = sentence.slice(e.start, e.end); return /^[A-Za-z]+$/.test(old) && old !== e.replacement && old.toLowerCase() === e.replacement.toLowerCase(); };
      const capitals = kept.filter(capital);
      kept.splice(0, kept.length, ...kept.filter((e) => !capital(e)));
      const made = kept.map((e) => [e.start, e.end, e.replacement]);
      own = S.withEdits(sentence, made)[0];
      const fixes = (await S.editsAsync(sentence, made, d, true, context, keep, R)).map((e) => ({ ...e, rule: "spelling" }));
      for (const c of capitals) {
        const f = fixes.find((x) => c.start < x.end && x.start < c.end);
        if (f) f.replacement = f.replacement[0].toUpperCase() + f.replacement.slice(1);
        else kept.push(c);
      }
      kept.push(...fixes);
    }
    if (!alien && on(R, "contractions")) kept.push(...contractionEdits(sentence, spans()));
    // "how old is you brother": once "you" is "your", nothing asks for "are"
    const typedAs = (e) => sentence.slice(e.start, e.end).toLowerCase(), your = kept.filter((e) => typedAs(e) === "you" && e.replacement.toLowerCase() === "your").map((e) => e.start);
    kept.splice(0, kept.length, ...kept.filter((e) => !(your.includes(e.end + 1) && ["is are", "was were"].includes(`${typedAs(e)} ${e.replacement.toLowerCase()}`))));
    const left = others.filter(free);
    trace.edits(kept);
    let fixed = tidy(sentence, apply(sentence, kept), R, trace);
    if (fixed !== sentence) {  // the table again, on the words the other fixes made: "yuor welcome" -> "your welcome" -> "you're welcome"
      fixed = apply(fixed, RN.phraseEdits(fixed, R, caps, []).filter((e) => e.rule === "phrases"));
      trace.step(fixed, "phrases");
    }
    // Sure full stops and commas in long run-ons go in. Its flags (a 25+ word stretch left, and the best spot to break it) come back
    // as `flagged`, the sentence with those breaks filled in; llm-engine.js shows the difference as optional clarity suggestions.
    const low = F.lower_guard && on(R, "lower-guard") && !caps ? (t) => t.toLowerCase() : (t) => t;  // All-lowercase writing is the writer's style (held edits only; caseRules does it for the text)
    const optional = held.map(({ start, end, replacement }) => ({ start, end, replacement: low(replacement) }));
    // Right about half the time, so offered only when the writer asks ("Show unsure fixes"). An edit that is only the writer's style is none:
    // a capital in an all-lowercase text, or a last full stop they left out.
    const maybe = left.map(({ start, end, replacement }) => ({ start, end, replacement: low(replacement) })).filter((e) => {
      const out = apply(sentence, [e]);
      return out !== sentence && !(F.final_stop && noNewEnd(sentence, out, afterStop) === sentence);
    });
    // the words the dictionary doesn't know: llm-engine.js re-asks only when one of these changes its standing in the document
    const unknown = spelling ? [...new Set([...sentence.matchAll(/[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu)].map((m) => m[0].toLowerCase()).filter((w) => !S.known(w)))] : [];
    // cut: the sentence ran past the model's 80 pieces, so its tail went unchecked; llm-engine.js reports the text as partly checked
    const cut = !engine.fits(sentence);
    const extra = { ...(optional.length ? { optional } : {}), ...(maybe.length ? { maybe } : {}), ...(unknown.length ? { unknown } : {}), ...(cut ? { cut } : {}) };
    // each step below is told to `tr` (a Trace, or none for the flagged text, which only llm-engine.js's flag suggestions read)
    const nothing = globalThis.NitpickyLLM.NULL_TRACE;
    const end = F.final_stop && on(R, "final-stop") ? (t, tr = nothing) => { const out = noNewEnd(sentence, t, afterStop); tr.step(out, "final-stop"); return out; } : (t) => t;
    const late = (t, tr = nothing) => {  // Too, then dup and than (rules_new.py's order in merge)
      for (const [fix, name] of [[RN.tooFix, "too"], [RN.dupFix, "dup"], [RN.thanFix, "than"]]) { t = fix(t, R); tr.step(t, name); }
      return t;
    };
    // too_fix ("too" -> "to"): the last text step of the merge, after the final stop and before the lower guard
    const done = (t, tr = nothing) => { const out = caseRules(t, caps, afterStop, R, spelling, tidyCaps(message), alien); tr.step(out, caps ? "capitals" : "lower-guard"); return out; };  // flags 9 and 1: the last step
    const owned = (content) => { const owners = trace.owners(); return { content, ...(owners.length ? { owners } : {}) }; };
    if (!runons) return { ...owned(done(late(end(fixed, trace), trace), trace)), ...extra };
    const { text: ran, flags } = await runons.fix(fixed, R);
    trace.step(ran, "run-ons");
    const ended = end(ran, trace), text = late(ended, trace);
    return { ...owned(done(text, trace)), ...(flags.length ? { flagged: done(late(withFlags(ended, flags))) } : {}), ...extra };
  }

  // easy_merge.verb_bases / voice_held (a guard for the thorough mode): word -> its base forms from the verb
  // list (plus do, be, have, which it leaves out); a verb-form change inside quotation marks or in a sentence with dialect markers.
  function basesOf(lines) {
    const out = new Map(), add = (w, b) => { if (!out.has(w)) out.set(w, new Set()); out.get(w).add(b); };
    for (const line of lines) {
      const [pair, tags] = line.split(":"), [a, b] = pair.split("_"), [ta, tb] = tags.split("_");
      if (ta === "VB") { add(a, a); add(b, a); }
      if (tb === "VB") { add(b, b); add(a, b); }
    }
    for (const [base, forms] of [["do", "do does did doing done"], ["be", "be am is are was were been being"], ["have", "have has had having"]]) {
      for (const w of forms.split(" ")) add(w, base);
    }
    return out;
  }
  const DIALECT = /\b(?:ain'?t|y'?all|gonna|wanna|gotta|dunno|innit|nothin'|somethin'|'em)(?![\w'])|\b(?:don't|doesn't|didn't|can't|won't|never|nobody|ain't)\b[^.!?]*\b(?:no|nothing|nobody|none|never|nowhere)\b/i;
  function voiceHeld(src, e) {
    const o = src.slice(e.start, e.end).toLowerCase().split(/\s+/).filter(Boolean), n = e.replacement.toLowerCase().split(/\s+/).filter(Boolean);
    if (!verbBases || o.length !== 1 || n.length !== 1 || o[0] === n[0]) return false;
    const a = verbBases.get(o[0]), b = verbBases.get(n[0]);
    if (!a || !b || ![...a].some((x) => b.has(x))) return false;
    const before = src.slice(0, e.start);
    const quoted = (before.match(/"/g) || []).length % 2 === 1 || before.lastIndexOf("\u201c") > before.lastIndexOf("\u201d");
    return quoted || DIALECT.test(src);
  }

  // The text with each flag's mark at its offset; a new sentence after a full stop or question mark starts with a capital.
  function withFlags(text, flags) {
    let out = text;
    for (const { at, mark } of [...flags].sort((a, b) => b.at - a.at)) {
      let rest = out.slice(at);
      if (mark !== ",") rest = rest.replace(/^(\s+)(\p{Ll})/u, (all, space, letter) => space + letter.toUpperCase());
      out = out.slice(0, at) + mark + rest;
    }
    return out;
  }



  // The masked-LM check (mlm.js) when the folder has its files: mlm.f16.onnx (or mlm.onnx) and detector.f16.onnx (or detector.onnx) with
  // mlm.json and mlm-tokenizer.json, and spelling.json's channel lexicon. Loaded on the first text stage, once: null when the folder has neither
  // graph (the layer is off); one graph without the other, a missing list or a graph that fails to load is an error (said by textStage's
  // caller once). Needs the main model's session runtime, `shared.ort`.
  // A failure is kept for a minute (`NitpickyMlm.lazy`) and then tried again, so one transient failure doesn't turn the layer off until
  // the page reloads and a file that stays broken doesn't read 330 MB at every check.
  let mlmLazy = null;
  const loadMlm = () => (mlmLazy ??= globalThis.NitpickyMlm.lazy(async () => {
    await load();
    // a file that is not there is null; any other read error is an error
    const first = async (names) => {
      for (const n of names) { try { return await readFile(n); } catch (error) { if (error?.name !== "NotFoundError") throw error; } }
      return null;
    };
    const [m, d] = [await first(["mlm.f16.onnx", "mlm.onnx"]), await first(["detector.f16.onnx", "detector.onnx"])];
    if (!m && !d) return null;
    if (!m || !d) throw new Error(`${m ? "mlm graph without detector.f16.onnx / detector.onnx" : "detector graph without mlm.f16.onnx / mlm.onnx"}`);
    if (!spelling || !globalThis.NitpickySpell.flags().channel) throw new Error("the masked-LM check needs spelling.json with the channel lexicon");
    const tokenizer = JSON.parse(await (await readFile("mlm-tokenizer.json")).text()), data = JSON.parse(await (await readFile("mlm.json")).text());
    return globalThis.NitpickyMlm.create({ ort: shared.ort, mlmBytes: new Uint8Array(await m.arrayBuffer()), detectorBytes: new Uint8Array(await d.arrayBuffer()), tokenizer, data });
  }))();

  // `keep` for the masked-LM check: the main tagger's $KEEP probability at the word starting at character `start` of `text` (0 when
  // the tagger doesn't reach it). One read per (text, start) in a stage run.
  function keepReader(engine) {
    const asked = new Map(), keepId = shared.config.label2id[shared.config.keep_label];
    return async (text, start) => {
      const key = JSON.stringify([text, start]);
      if (!asked.has(key)) {
        const words = globalThis.NitpickyWordSplit.words(text), unit = Array.from(text).slice(0, start).join("").length;  // characters -> UTF-16
        const got = (await engine.labelsOf([["$START", ...words.map((w) => w[0])]]))[0];
        const at = words.findIndex(([, a, b]) => a <= unit && unit < b);
        asked.set(key, at >= 0 && got?.[at] ? got[at].get(keepId) || 0 : 0);
      }
      return asked.get(key);
    };
  }

  // The whole-message text stage (text-stage.js) on the merged text, with this folder's dictionary and masked-LM check; the merged text
  // itself when the folder has no spelling.json (the stage has nothing to look words up in). An MLM that fails doesn't take CAP1 with it.
  // options.cap1: true or false forces CAP1 on or off (the parity pages of folders without MLM graphs that are not Light); default: Light has none.
  // options.rules: the writer's overrides (rules.js): "real-words", the MLM's guards, "cap1" and the text rules read them. options.dialect: the writer's
  // spelling dialect (us, uk, ca, au; none = us) for the text rule "spelling-dialect". options.trace: a llm-engine.js Trace of `merged`; the stage tells it which
  // rule made each change, and the caller reads its owners(). options.onMore: called when the masked-LM check stopped with paragraphs unread (a long
  // text is read a slice a call): the same call again reads on.
  async function textStage(original, merged, options = {}) {
    const R = globalThis.NitpickyRules.normalize(options.rules);
    const engine = await load();
    const S = globalThis.NitpickySpell;
    if (!spelling) return merged;
    // Light (CAP1 scored worse on kinds-dev by the rule set before scoring) is the folder with neither masked-LM graph: loadMlm() gives
    // null for it, as against an error for a folder whose graphs fail, which stays Standard and keeps CAP1. The text rules run for both.
    let light = false;
    const mlm = await loadMlm().then((m) => { light = m === null; return m; }).catch((error) => { mlmFailed(error); return null; });
    const keep = mlm && keepReader(engine);
    return globalThis.NitpickyTextStage.textStageWith(original, merged, { known: S.known, chat: S.isChat, mlm: mlm && (async (o, m) => {
        const run = await mlm.runOn(S, o, m, keep, undefined, R);
        if (run.more) options.onMore?.();
        return run.text;
      }),
      cap1: options.cap1 ?? !light, rules: globalThis.NitpickyRulesNew, R, dialect: options.dialect, trace: options.trace });
  }
  const warnedLoads = new Set();
  function mlmFailed(error) {
    const why = String(error?.message || error);
    if (!warnedLoads.has(why)) { warnedLoads.add(why); console.warn("Nitpicky: the masked-LM check could not load, CAP1 alone is applied:", why); }
  }

  // The masked-LM check alone on (original, merged), with its reads: null when the folder has no MLM files. For nitpicky_model/test_mlm_parity.py.
  async function mlmRun(original, merged, rules) {
    const engine = await load(), mlm = await loadMlm();
    if (!mlm) return mlm;
    for (;;) {  // a long text is read a slice a call
      const run = await mlm.runOn(globalThis.NitpickySpell, original, merged, keepReader(engine), undefined, globalThis.NitpickyRules.normalize(rules));
      if (!run.more) return run;
    }
  }

  return { correct, textStage, mlmRun, caseRules, tidyCaps, load, docOf, contractions, contractionEdits, apply, spacing, tidy, withFlags, capitalAfterNewStop, noNewEnd, voiceHeld, basesOf, easyKind, wideKind, setEasyWide: (on) => { easyWide = on; }, dropsTrailingQuote, lastWord, caseMember, agree, setHeadSets: (sets) => { headSets = sets.map((s) => new Set(s)); }, setVerbs: (lines) => { verbBases = basesOf(lines); globalThis.NitpickyRulesNew.setVerbBases(verbBases); }, FILES };
})();
