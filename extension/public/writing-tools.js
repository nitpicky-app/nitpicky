// Word counts, the writing record and source lookups. No model is involved in any of them.
globalThis.NitpickyTools = (() => {
  const WORDS_PER_MINUTE = 238; // a commonly cited average for silent reading
  const WORDS_PER_MINUTE_ALOUD = 130; // a typical pace for a talk
  const MAX_QUERY_CHARS = 300;
  const FIELDS = "title,author,issued,DOI,container-title";
  const words = new Intl.Segmenter("en", { granularity: "word" });
  const sentences = new Intl.Segmenter("en", { granularity: "sentence" });

  // ponytail: counts vowel groups, which is close enough for a rough grade; use a syllable dictionary if it needs to be exact
  const syllables = (word) => {
    const groups = word.toLowerCase().replace(/[^a-z]/g, "").replace(/(?:[^l]e|es|ed)$/, "").match(/[aeiouy]+/g);
    return Math.max(1, groups ? groups.length : 1);
  };

  function textStats(text) {
    const list = [...words.segment(text)].filter((s) => s.isWordLike).map((s) => s.segment);
    const sentenceCount = [...sentences.segment(text)].filter((s) => /\p{L}|\p{N}/u.test(s.segment)).length;
    const syllableCount = list.reduce((sum, w) => sum + syllables(w), 0);
    // Flesch-Kincaid, which needs enough text to mean anything.
    const grade = list.length >= 30 && sentenceCount
      ? Math.max(1, Math.round(0.39 * (list.length / sentenceCount) + 11.8 * (syllableCount / list.length) - 15.59)) : null;
    return {
      words: list.length, characters: Array.from(text).length, charactersNoSpaces: Array.from(text.replace(/\s/g, "")).length,
      sentences: sentenceCount, minutes: list.length / WORDS_PER_MINUTE, speakingMinutes: list.length / WORDS_PER_MINUTE_ALOUD, grade,
    };
  }

  const readingTime = (minutes) => (minutes < 1 ? "under 1 min read" : `${Math.round(minutes)} min read`);
  const plural = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
  const countLabel = (stats) => `${plural(stats.words, "word")} · ${plural(stats.characters, "character")}`;
  const shortMinutes = (minutes) => (minutes < 1 ? "<1" : String(Math.round(minutes)));

  const sourcesUrl = (text) => {
    const query = text.trim().replace(/\s+/g, " ").slice(0, MAX_QUERY_CHARS);
    return `https://api.crossref.org/works?query.bibliographic=${encodeURIComponent(query)}&rows=5&select=${FIELDS}`;
  };

  // Everything here comes from a third party, so it's reduced to plain strings. Crossref titles can hold markup.
  const plain = (value) => String(value ?? "").replace(/<[^>]*>/g, "").replace(/\s+/g, " ").trim();

  function parseSources(response) {
    return (response?.message?.items || []).flatMap((item) => {
      const title = plain(item.title?.[0]);
      if (!title) return [];
      const doi = /^10\.\d+\/\S+$/.test(item.DOI || "") ? item.DOI : "";
      return [{
        title, doi,
        authors: (item.author || []).map((a) => plain(a.family || a.name)).filter(Boolean),
        year: item.issued?.["date-parts"]?.[0]?.[0] || null,
        venue: plain(item["container-title"]?.[0]),
      }];
    });
  }

  const authorLine = (authors) => (authors.length > 3 ? `${authors.slice(0, 3).join(", ")} et al.` : authors.join(", "));
  const doiLink = (doi) => `https://doi.org/${doi.split("/").map(encodeURIComponent).join("/")}`;

  function citation(source) {
    const authors = source.authors.length ? `${authorLine(source.authors).replace(/\.$/, "")}. ` : "";
    return `${authors}${source.year ? `(${source.year}). ` : ""}${source.title}.${source.venue ? ` ${source.venue}.` : ""}${source.doi ? ` ${doiLink(source.doi)}` : ""}`;
  }

  // "(Smith et al., 2020)", the usual author-date form.
  function inTextCitation(source) {
    const a = source.authors;
    const who = a.length > 2 ? `${a[0]} et al.` : a.length === 2 ? `${a[0]} & ${a[1]}` : a[0] || source.title.split(" ").slice(0, 4).join(" ");
    return `(${who}, ${source.year || "n.d."})`;
  }

  // Inside the sentence's closing punctuation, so it reads "what they learned (Smith, 2020)." How far into the selection that is.
  const citationSpot = (selected) => selected.replace(/[\s.!?;:,"')\]]+$/, "").length;

  // What to add at the end of the text: nothing if it's already listed, and a heading if there isn't one yet.
  function referenceAddition(text, source) {
    const entry = citation(source);
    if (text.includes(entry)) return "";
    return /^References\s*$/im.test(text) ? `\n${entry}` : `\n\nReferences\n${entry}`;
  }

  // --- Word lookup, from Wiktionary directly, because it's edited daily and so has new words and slang.
  // Only ever one word leaves the device, so this shape is checked again before anything is sent.

  const LOOKUP_WORD = /^[\p{L}][\p{L}'’-]{0,39}$/u;
  const isLookupWord = (text) => LOOKUP_WORD.test(text);
  // An entry can point elsewhere, as "brainrot" does to "brain rot". That's a dictionary's title, not the writer's text.
  const isDictionaryTitle = (text) => /^[\p{L}][\p{L}'’ -]{0,39}$/u.test(text);
  const wikiTitle = (title) => encodeURIComponent(title.replace(/ /g, "_").replace(/’/g, "'"));
  const definitionUrl = (title) => `https://en.wiktionary.org/api/rest_v1/page/definition/${wikiTitle(title)}`;
  const wikitextUrl = (title) => `https://en.wiktionary.org/w/api.php?action=parse&page=${wikiTitle(title)}&prop=wikitext&format=json&formatversion=2&redirects=1&origin=*`;
  const unique = (list) => [...new Set(list.map(plain).filter(Boolean))];

  // The dictionary only has base forms of some words, so a miss on "boxes" also tries "box".
  function baseForms(word) {
    const w = word.toLowerCase().replace(/’/g, "'"), forms = [w];
    const add = (pattern, ...endings) => { if (pattern.test(w)) for (const e of endings) forms.push(w.replace(pattern, e)); };
    add(/'s$/, "");
    add(/ies$/, "y");
    add(/ied$/, "y");
    add(/(?<=[sxz]|ch|sh)es$/, "");
    add(/(?<=[^s])s$/, "");
    add(/(.)\1ed$/, "$1");
    add(/(.)\1ing$/, "$1");
    add(/ed$/, "", "e");
    add(/ing$/, "", "e");
    add(/ly$/, "");
    return [...new Set(forms)].filter((f) => f.length > 1);
  }

  const ENTITIES = { nbsp: " ", amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", ndash: "–", mdash: "—" };
  const decodeEntities = (text) => text.replace(/&(?:#(\d+)|#x([\da-f]+)|(\w+));/gi, (all, dec, hex, name) => (
    dec ? String.fromCodePoint(Number(dec)) : hex ? String.fromCodePoint(parseInt(hex, 16)) : ENTITIES[name] ?? all));

  // Wiktionary's HTML to plain text: without its embedded style sheets, or the sub-senses nested under a definition.
  const cleanHtml = (html) => decodeEntities(String(html ?? "")
    .replace(/<style[\s\S]*?<\/style>/gi, "")
    .replace(/<(ol|ul|dl)\b[\s\S]*$/i, "")
    .replace(/<[^>]*>/g, ""))
    .replace(/\.mw-parser-output[^{]*\{[^}]*\}/g, "")
    .replace(/\s+/g, " ").replace(/\s+([.,;:])/g, "$1").trim();

  // A definition that only points to another entry: "Alternative form of brain rot", "simple past of walk".
  const POINTER = /^(?:alternative|alternate|obsolete|archaic|dated|misspelling|eye dialect|pronunciation)?[\w\s-]*\b(?:form|spelling|past|participle|plural|person|misspelling|tense)\b[\w\s,-]*\bof\b/i;
  function pointsTo(html) {
    if (!POINTER.test(cleanHtml(html))) return null;
    const link = String(html).match(/form-of-definition-link[\s\S]*?href="\/wiki\/([^"#]+)/) || String(html).match(/href="\/wiki\/([^"#]+)/);
    if (!link) return null;
    const title = decodeURIComponent(link[1]).replace(/_/g, " ");
    return isDictionaryTitle(title) ? title : null;
  }

  // Everything under ==English== in a page's source, which also covers other languages.
  function englishSection(wikitext) {
    const match = String(wikitext ?? "").match(/^==\s*English\s*==\s*$([\s\S]*?)(?=^==[^=]|(?![\s\S]))/m);
    return match ? match[1] : "";
  }

  // The words in a template such as {{syn|en|glad|cheerful|q1=rare}}, without its settings or thesaurus links.
  const templateWords = (body) => body.split("|").slice(2).map((part) => part.trim()).filter((part) => part && !part.includes("=") && !/^Thesaurus:/i.test(part)).map((part) => part.replace(/\[\[|\]\]/g, ""));
  const allTemplateWords = (text, names) => [...text.matchAll(new RegExp(`\\{\\{(?:${names})\\|en\\|[^{}]*\\}\\}`, "g"))].flatMap((m) => templateWords(m[0].slice(2, -2)));

  function sectionWords(text, heading) {
    const section = text.match(new RegExp(`^=+\\s*${heading}\\s*=+\\s*$([\\s\\S]*?)(?=^=|(?![\\s\\S]))`, "m"));
    if (!section) return [];
    return [...section[1].matchAll(/\{\{(?:l|link)\|en\|([^|{}]+)[^{}]*\}\}|\[\[([^\]|#:]+)(?:\|[^\]]*)?\]\]/g)].map((m) => m[1] || m[2]);
  }

  const relatedWords = (text, templates, heading) => unique([...allTemplateWords(text, templates), ...sectionWords(text, heading)]).filter((w) => isDictionaryTitle(w)).slice(0, 8);

  // The part of the source for one part of speech, from its heading to the next heading at that level or above.
  function partSection(english, part) {
    const heading = english.match(new RegExp(`^(=+)\\s*${part}\\s*=+\\s*$`, "m"));
    if (!heading) return "";
    const rest = english.slice(heading.index + heading[0].length);
    const next = rest.search(new RegExp(`^={2,${heading[1].length}}[^=]`, "m"));
    return next < 0 ? rest : rest.slice(0, next);
  }

  const SKIPPED_PARTS = /^(symbol|letter|numeral|proper noun)$/i;
  const MAX_DEFINITIONS = 6;
  const SLANG_LABEL = /\b(slang|internet|neologism|gen z|genz|gen alpha|zoomer|tiktok|aave|african-american vernacular)\b/i;

  // Which definitions Wiktionary labels as slang. Its source lists them in the same order, so if the counts
  // differ the two can't be matched up, and nothing gets labeled.
  function slangFlags(section, count) {
    const lines = [...section.matchAll(/^#(?![:*#])\s*(.*)$/gm)].map((m) => m[1]);
    if (lines.length !== count) return [];
    return lines.map((line) => {
      const labels = line.match(/\{\{(?:lb|label|tlb)\|en\|([^{}]*)\}\}/);
      return !!labels && SLANG_LABEL.test(labels[1]);
    });
  }

  function parseWiktionary(definitions, wikitext, title) {
    const sections = (definitions?.en || []).filter((s) => (s.definitions || []).length);
    const kept = sections.some((s) => !SKIPPED_PARTS.test(s.partOfSpeech)) ? sections.filter((s) => !SKIPPED_PARTS.test(s.partOfSpeech)) : sections;
    const english = englishSection(wikitext);
    const meanings = kept.map((section) => {
      const own = partSection(english, section.partOfSpeech);
      const slang = slangFlags(own, section.definitions.length);
      const all = section.definitions.map((d, i) => ({
        text: cleanHtml(d.definition), target: pointsTo(d.definition), slang: !!slang[i],
        example: cleanHtml(d.parsedExamples?.[0]?.example ?? d.examples?.[0]),
      })).filter((d) => d.text);
      // The main meaning stays first, because "sick" should still start with being ill. New slang is usually
      // listed last, under the oldest meanings, so it comes straight after, or it would never be seen.
      const rest = all.slice(1);
      const ordered = [...all.slice(0, 1), ...rest.filter((d) => d.slang), ...rest.filter((d) => !d.slang)];
      return {
        part: plain(section.partOfSpeech).toLowerCase(),
        definitions: ordered.slice(0, MAX_DEFINITIONS),
        synonyms: relatedWords(own, "syn|synonyms|synonym", "Synonyms"),
        antonyms: relatedWords(own, "ant|antonyms|antonym", "Antonyms"),
      };
    }).filter((m) => m.definitions.length);
    if (!meanings.length) return null;
    const ipa = english.match(/\{\{IPA\|en\|([^|}]+)/);
    const audio = english.match(/\{\{audio\|en\|([^|}]+\.(?:mp3|ogg|oga|wav|flac|opus))/i);
    return {
      word: title, meanings, complete: !!english, phonetic: ipa ? plain(ipa[1]) : "",
      audio: audio ? `https://commons.wikimedia.org/wiki/Special:FilePath/${encodeURIComponent(audio[1].trim().replace(/ /g, "_"))}` : "",
      source: `https://en.wiktionary.org/wiki/${wikiTitle(title)}`,
    };
  }

  const lookups = new Map();

  // The definitions are what's needed. The page's source only adds extras, so losing it isn't a failure.
  async function fetchEntry(title) {
    if (globalThis.chrome?.runtime?.id) {
      const reply = await chrome.runtime.sendMessage({ type: "nitpicky-word", title });
      if (!reply || reply.error) throw new Error("lookup failed");
      return parseWiktionary(reply.definitions, reply.wikitext, title);
    }
    const response = await fetch(definitionUrl(title));
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(String(response.status));
    const source = await fetch(wikitextUrl(title)).then((r) => r.json()).catch(() => null);
    return parseWiktionary(await response.json(), source?.parse?.wikitext, title);
  }

  // If every definition only points elsewhere, shows that entry too, as "brainrot" does with "brain rot".
  async function fetchAndFollow(title) {
    const entry = await fetchEntry(title);
    if (!entry) return null;
    const pointers = entry.meanings.flatMap((m) => m.definitions);
    const target = pointers.every((d) => d.target) ? pointers[0].target : null;
    if (!target || target.toLowerCase() === title.toLowerCase()) return withOtherForms(entry);
    const followed = await fetchEntry(target).catch(() => null);
    return followed ? { ...followed, note: pointers[0].text.replace(/\.$/, "") } : entry;
  }

  // A word with a page of its own can also be a form of another ("liked" is an adjective, and the past of "like"). The other
  // word's synonyms and opposites are only on its page, so they're kept with the meaning that points to it (withOffers).
  async function withOtherForms(entry) {
    const self = entry.word.toLowerCase();
    const targets = [...new Set(entry.meanings.flatMap((m) => m.definitions.map((d) => d.target)).filter((t) => t && t.toLowerCase() !== self))].slice(0, 2);
    if (!targets.length) return entry;
    const others = await Promise.all(targets.map((t) => fetchEntry(t).catch(() => null)));
    const listed = (part, i) => others[i]?.meanings.find((m) => m.part === part);
    return {
      ...entry, complete: entry.complete && others.every((o) => o?.complete),
      meanings: entry.meanings.map((m) => ({ ...m, from: Object.fromEntries(targets.map((t, i) => [t.toLowerCase(), [listed(m.part, i)?.synonyms || [], listed(m.part, i)?.antonyms || []]])) })),
    };
  }

  // Tries the word, then its base forms. Null means the dictionary doesn't have it. Remembered until the page reloads.
  async function lookupWord(word) {
    const key = word.toLowerCase();
    if (lookups.has(key)) return lookups.get(key);
    let found = null;
    for (const form of baseForms(word).slice(0, 4)) {
      found = await fetchAndFollow(form);
      if (found) break;
    }
    // Wikimedia may refuse the page source when asked too often, so an entry missing its extras can try again later.
    if (!found || found.complete) lookups.set(key, found);
    return found;
  }

  // --- Synonyms and opposites: Open English WordNet's (word-list.json and word-labels.json, built by scripts/build_word_list.py), grouped by meaning,
  // plus the dictionary entry's own, and the form each goes in as, so "liked" gives "enjoyed".

  const MOST_OFFERED = 8; // groups per list, and words in the last one
  const interleave = (...lists) => Array.from({ length: Math.max(0, ...lists.map((l) => l.length)) }, (_, i) => lists.map((l) => l[i])).flat().filter((w) => w !== undefined);
  const tableSets = new WeakMap();
  function setsOf(table) {
    if (!tableSets.has(table)) tableSets.set(table, { common: new Set(table.common.split(" ")), graded: new Set(table.graded) });
    return tableSets.get(table);
  }
  const partsOf = (text) => text.toLowerCase().split(/[ -]/);
  const isCommon = (table, text) => partsOf(text).every((w) => setsOf(table).common.has(w));
  const pluralOf = (table, word) => table.plural[word] ?? (/[^aeiou]y$/.test(word) ? `${word.slice(0, -1)}ies` : /(s|x|z|ch|sh)$/.test(word) ? `${word}es` : `${word}s`);

  // British spellings written the American way, only to tell whether two spellings are one word ("organised", "organize").
  const american = (w) => w.replace(/[ -]/g, "").replace(/our/g, "or").replace(/grey/g, "gray").replace(/ll(?=(ed|ing|er)s?$)/, "l")
    .replace(/is(?=(e|ed|es|er|ing|ation)s?$)/, "iz").replace(/ys(?=(e|ed|es|ing)$)/, "yz").replace(/re(?=s?$)/, "er");

  // The forms `word` can go in as, where `typed` (a form of `base`, used as `part`) stood. More than one when the typed form reads
  // two ways ("walked": "went" or "gone"); none when the right form can't be told ("bigger"), so nothing wrong is put in.
  function formsFor(table, typed, base, part, word) {
    const t = typed.toLowerCase().replace(/’/g, "'"), b = base.toLowerCase(), at = american(t), ab = american(b);
    const same = at === ab; // the base itself, or another spelling of it
    if (part === "verb") {
      let tags = [0, 1, 2, 3].filter((i) => table.verb[b]?.[i].split("|").some((f) => american(f) === at));
      // The form list has "learnt" and not "learned", so a regular ending counts too.
      if (!tags.length && !same && at.startsWith(ab.slice(0, -1))) tags = /ed$/.test(t) ? [1, 2] : /ing$/.test(t) ? [3] : /s$/.test(t) ? [0] : [];
      const [head, ...rest] = word.split(" ");
      const made = tags.map((i) => table.verb[head]?.[i].split("|")[0]).filter(Boolean).map((form) => [form, ...rest].join(" "));
      return [...new Set(same ? [word, ...made] : made)]; // "put" is its own past, so it reads both ways
    }
    if (part === "noun" && !same) {
      if (t === `${b}'s`) return [word + typed.slice(-2)];
      if (at !== american(pluralOf(table, b))) return [];
      const words = word.split(" "), last = pluralOf(table, words.pop()), made = [...words, last].join(" ");
      return isCommon(table, last) ? [made] : [];
    }
    if ((part === "adjective" || part === "adverb") && setsOf(table).graded.has(t)) return [];
    return same ? [word] : [];
  }

  // One list (side 0 synonyms, 1 opposites) for the meanings the entry has under one part of speech: the word list's groups, one per
  // meaning of the word, then the dictionary's words that are in none of them. A word can have two bases ("found": itself, and the
  // past of "find").
  function offers(table, typed, entry, meanings, side) {
    if (!table) return [];
    const t = typed.toLowerCase(), self = entry.word.toLowerCase(), part = meanings[0].part;
    const definitions = meanings.flatMap((m) => m.definitions);
    // The word list doesn't mark regular comparatives ("larger"); the dictionary entry does, and they get no button either.
    const compared = definitions.some((d) => d.target && /\b(comparative|superlative)\b/i.test(d.text));
    const bases = [...new Set([self, ...definitions.map((d) => d.target?.toLowerCase()).filter(Boolean)])];
    const found = new Map();
    const take = (words, base) => words.filter((word) => {
      const key = word.toLowerCase();
      if (key === t || key === base) return false;
      const offer = found.get(key) || { word, put: [] };
      offer.put = [...new Set([...offer.put, ...(compared ? [] : formsFor(table, typed, base, part, word))])];
      if (found.has(key)) return false; // offered already, under the meaning it came up first
      found.set(key, offer);
      return true;
    }).map((word) => found.get(word.toLowerCase()));
    const listed = bases.map((base) => (table.words[base]?.[part] || []).map((group) => ({ group, base })));
    const groups = interleave(...listed).map(({ group, base }) => ({ label: table.labels[group[0]], general: !!group[3], words: take(group[1 + side], base) }))
      .filter((g) => g.words.length).slice(0, MOST_OFFERED);
    const theirs = bases.map((base) => meanings.flatMap((m) => (base === self ? (side ? m.antonyms : m.synonyms) : m.from?.[base]?.[side]) || []).map((word) => ({ word, base })));
    // The word list holds only words people write; the dictionary's own lists hold rare ones too.
    const also = interleave(...theirs).filter(({ word }) => isCommon(table, word)).flatMap(({ word, base }) => take([word], base)).slice(0, MOST_OFFERED);
    return also.length ? [...groups, { label: "", general: false, also: true, words: also }] : groups;
  }

  // The entry with its lists as groups of {word, put}, once per part of speech: the dictionary can list a part twice ("like" has two
  // noun entries), so they go under the first. Without the word list nothing is offered: the forms come from it.
  function withOffers(table, typed, entry) {
    const done = new Set();
    return { ...entry, meanings: entry.meanings.map((m) => {
      if (done.has(m.part)) return { ...m, synonyms: [], antonyms: [] };
      done.add(m.part);
      const same = entry.meanings.filter((other) => other.part === m.part);
      return { ...m, synonyms: offers(table, typed, entry, same, 0), antonyms: offers(table, typed, entry, same, 1) };
    }) };
  }

  let tableRequest;
  // For the cards in web pages: the extension's background holds the list; a page without the extension fetches it itself.
  async function wordOffers(typed, entry) {
    try {
      if (globalThis.chrome?.runtime?.id) {
        const reply = await chrome.runtime.sendMessage({ type: "nitpicky-offers", typed, entry });
        if (!reply?.entry) throw new Error("no word list");
        return reply.entry;
      }
      tableRequest ||= Promise.all(["/word-list.json", "/word-labels.json"].map((file) => fetch(file).then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))))
        .then(([list, labels]) => ({ ...list, labels }));
      return withOffers(await tableRequest, typed, entry);
    } catch {
      tableRequest = undefined;
      return withOffers(null, typed, entry);
    }
  }

  const isRecordingUrl = (url) => /^https:\/\/commons\.wikimedia\.org\/wiki\/Special:FilePath\/[^\s"'<>]+$/.test(url || "");

  // Speech is generated a piece at a time, so it can start before a long text has finished generating.
  const MAX_SPEECH_PIECE = 280;
  // A word that ends in a full stop without ending a sentence: a title, an abbreviation (etc., i.e., e.g., a.m., U.S.) or an initial (J.).
  // Splitting there reads each half as its own sentence, with a falling end. (Case matters for the titles: "5 ms." can end a sentence.)
  const SPOKEN_ABBREVIATION = /(?:^|[\s("'\u201c])(?:(?:Mr|Mrs|Ms|Dr|Prof|St|Jr|Sr)\.|(?:vs|etc)\.|(?:\p{L}\.){2,}|\p{Lu}\.)$/u;
  const abbreviated = (text) => SPOKEN_ABBREVIATION.test(text.trimEnd());

  function speechPieces(text) {
    const pieces = [];
    // The sentence splitter cuts after "Mr." and the like: those cuts are joined back.
    const sentenceTexts = [];
    let carry = "";
    for (const { segment } of sentences.segment(text)) {
      const joined = carry + segment;
      if (abbreviated(joined)) carry = joined;
      else { sentenceTexts.push(joined); carry = ""; }
    }
    if (carry) sentenceTexts.push(carry);
    for (const segment of sentenceTexts) {
      let rest = segment.replace(/\s+/g, " ").trim();
      while (rest.length > MAX_SPEECH_PIECE) {
        const window = rest.slice(0, MAX_SPEECH_PIECE), cut = Math.max(window.lastIndexOf(", "), window.lastIndexOf("; "));
        let at = cut > 40 ? cut + 1 : window.lastIndexOf(" ");
        while (at > 0 && abbreviated(window.slice(0, at))) at = window.lastIndexOf(" ", at - 1);
        const end = at > 0 ? at : MAX_SPEECH_PIECE;
        pieces.push(rest.slice(0, end).trim());
        rest = rest.slice(end).trim();
      }
      if (/\p{L}|\p{N}/u.test(rest)) pieces.push(rest);
    }
    if (pieces.length) pieces.splice(0, 1, ...tinyFirst(pieces[0]));
    return pieces;
  }

  // Sound starts as soon as the first piece is made, so that one is small: its first clause (three words or more), or else its first 8 words
  // (more, if the eighth is a title or an abbreviation: never cut right after one).
  const FIRST_PIECE_WORDS = 8;
  function tinyFirst(piece) {
    const words = piece.split(" ");
    if (words.length <= FIRST_PIECE_WORDS) return [piece];
    let at = FIRST_PIECE_WORDS;
    for (let i = 2; i < FIRST_PIECE_WORDS; i++) if (/[,;:]$/.test(words[i])) { at = i + 1; break; }
    while (at < words.length && abbreviated(words[at - 1])) at++;
    if (at >= words.length) return [piece];
    return [words.slice(0, at).join(" "), words.slice(at).join(" ")];
  }

  // The Read aloud engine's logic, shared by the extension's offscreen page and the desktop's voice window: a reading is cut into pieces (the first one
  // small), each made while the one before it plays and never further ahead than that, and played in order. A newer reading, or Stop, replaces the one
  // in progress, which then says nothing more. The seams (the engine, the audio, the reports) are the caller's, so a node test can run this.
  function createVoice(seams) {
    let session = 0;

    async function say({ text, voice, speed }) {
      const mine = ++session, stale = () => mine !== session;
      seams.stopAudio();
      const pieces = seams.pieces(text);
      if (!pieces.length) return;
      seams.report("loading");
      let tts;
      try {
        tts = await seams.load(voice, false);
      } catch {
        if (!stale()) seams.report("failed");
        return;
      }
      if (stale()) return;
      const clips = [];
      const start = (i) => {
        if (i >= pieces.length || clips[i]) return;
        clips[i] = new Promise((resolve) => resolve(stale() ? null : seams.generate(tts, pieces[i], voice, stale)));  // the reading speed is the player's
        clips[i].catch(() => {});  // awaited in its turn below; a failed one would otherwise be reported as unhandled before that
      };
      start(0);
      try {
        for (let i = 0; i < pieces.length; i++) {
          const url = await clips[i];
          if (stale() || !url) return;
          start(i + 1);
          seams.report("speaking");
          await seams.play(url, speed);
          if (stale()) return;
        }
        seams.report("idle");
      } catch {
        if (!stale()) seams.report("failed");
      }
    }

    function stop() {
      session++;
      seams.stopAudio();
      seams.report("idle");
    }

    // Loads the engine ahead of the first reading (and the voice that will be asked for). Says nothing: a failure is reported when a reading asks for it.
    const warm = (voice) => Promise.resolve().then(() => seams.load(voice, true)).then(() => {}, () => {});

    return { say, stop, warm };
  }

  // Asks the extension's voice to read text, or to stop. Progress comes back through onVoiceState.
  const voiceMessage = (action, text) => (globalThis.chrome?.runtime?.id
    ? chrome.runtime.sendMessage({ type: "nitpicky-voice", action, text }).catch(() => null) : Promise.resolve(null));
  const stopRecording = (url) => preloaded.get(url)?.pause();
  const speak = (text) => voiceMessage("say", text);
  const stopSpeaking = () => voiceMessage("stop");
  // Loads the voice engine ahead of the first reading (Read aloud on, a box in use): the engine stays loaded after that.
  const warmVoice = () => voiceMessage("warm");

  // A person's recording, through the extension so the page can't block it. False means it couldn't be played.
  // It is fetched as the word card opens (prefetchRecording), so the click only plays it; one fetch per recording for the session.
  const preloaded = new Map();
  function prefetchRecording(url) {
    if (!isRecordingUrl(url)) return;
    if (globalThis.chrome?.runtime?.id) {
      chrome.runtime.sendMessage({ type: "nitpicky-play", url, prefetch: true }).catch(() => {});
    } else if (!preloaded.has(url)) {
      preloaded.set(url, Object.assign(new Audio(url), { preload: "auto" }));
    }
  }
  async function playRecording(url, ended, playback) {
    if (globalThis.chrome?.runtime?.id) {
      const reply = await chrome.runtime.sendMessage({ type: "nitpicky-play", url, playback }).catch(() => null);
      return !!reply?.played;
    }
    const audio = preloaded.get(url) ?? new Audio(url);
    audio.onended = audio.onpause = audio.onerror = ended ?? null;
    audio.currentTime = 0;
    return audio.play().then(() => true, () => false);
  }

  // A synonym takes on the original's capitals, so "Happy" becomes "Glad" and "HAPPY" becomes "GLAD".
  function matchCapitals(replacement, original) {
    if (original.length > 1 && original === original.toUpperCase()) return replacement.toUpperCase();
    return /^\p{Lu}/u.test(original) ? replacement[0].toUpperCase() + replacement.slice(1) : replacement;
  }

  // --- The checks a rewrite has to pass (rewriteProblems adds the rewriter's own). The name is kept: training/gates.py and the parity tests use it.

  const YEAR_PHRASE = /\b(?:the following year|the next year|a year later)\b/gi;
  const numbersIn = (text) => (text.replace(/(?<=\d),(?=\d)/g, "").match(/\d+(?:\.\d+)?/g) || []).sort();
  // A quote opens after a space, a bracket or a dash and closes before anything but a letter or digit, so text that starts halfway through
  // a quote (or holds an inch mark) isn't paired up inside out.
  const quotesIn = (text) => [...text.matchAll(/(?<![^\s(\[{—–-])["“]([^\s"“”][^"“”]*[^\s"“”])["”](?![\p{L}\p{N}])/gu)].map((m) => m[1]);
  // Capitalized words after the first in a sentence, which are mostly names.
  const namesIn = (text) => [...text.matchAll(/(?<=[\p{Ll}\d,;:] )\p{Lu}[\p{L}'’-]+/gu)].map((m) => m[0].replace(/['’]s$/, ""));
  const lineCount = (text) => text.trim().split(/\n+/).length;
  const letters = (text) => (text.match(/\p{L}/gu) || []);
  const scriptShare = (text) => letters(text).filter((c) => /\p{Script=Latin}/u.test(c)).length / Math.max(letters(text).length, 1);

  // Problems a machine can spot for certain. It can't tell when meaning shifts, so the writer still has to read it.
  function humanizeProblems(original, rewritten) {
    const problems = [], out = rewritten.trim();
    if (!out) return ["The model didn't return any text."];
    const before = numbersIn(original), after = [...numbersIn(out)];
    const lost = before.filter((n) => { const i = after.indexOf(n); if (i < 0) return true; after.splice(i, 1); return false; });
    // A dropped year may become "the following year" when the year before it stays (all or nothing; training/gates.py's YEAR_PHRASE).
    const years = lost.filter((n) => /^\d{4}$/.test(n) && before.includes(String(n - 1)) && numbersIn(out).includes(String(n - 1)));
    const lostLeft = years.length && (out.match(YEAR_PHRASE) || []).length >= years.length ? lost.filter((n) => !years.includes(n)) : lost;
    if (lostLeft.length) problems.push(`Numbers changed or missing: ${[...new Set(lostLeft)].join(", ")}.`);
    if (after.length) problems.push(`Numbers added: ${[...new Set(after)].join(", ")}.`);
    const missingNames = [...new Set(namesIn(original))].filter((n) => !out.includes(n));
    if (missingNames.length) problems.push(`Names that may be missing: ${missingNames.join(", ")}.`);
    if (quotesIn(original).some((q) => !out.includes(q))) problems.push("A quotation changed.");
    const ratio = out.length / Math.max(original.trim().length, 1);
    if (ratio < 0.7 || ratio > 1.4) problems.push(`The length changed a lot (${Math.round(ratio * 100)}% of the original).`);
    if (lineCount(original) !== lineCount(out)) problems.push("The line or paragraph layout changed.");
    if (Math.abs(scriptShare(original) - scriptShare(out)) > 0.05) problems.push("Part of it is in a different alphabet.");
    return problems;
  }

  // --- Rewriter: our student on the writer's own llama-server. Every check below is nitpicky_eval.rewrite.passes,
  // and nitpicky_model/test_rewrite_parity.py proves the two agree on every saved rewrite.

  // A-mid (the 2B) was trained with a "Change: mid" line before this prompt (training/run_state.py's prompt(text, amount)); the 1.7B and
  // the 4B were trained without it, so they get none. test_rewrite_parity holds this to run_state.prompt byte for byte.
  const REWRITE_PROMPT = (text, amount = "") => `${amount ? `Change: ${amount}\n` : ""}Rewrite this text so it reads more clearly, in the writer's own voice: ${text}\nRewritten:`;
  const NEARLY_UNCHANGED = 0.1; // under this share of words changed, it didn't really rewrite
  const GREEDY = { temperature: 0, top_k: 1, repeat_penalty: 1.0 };
  const SAMPLERS = { retry: { temperature: 0.7, top_p: 0.8, top_k: 20 }, force: { temperature: 0.9, top_p: 0.95, top_k: 40 } }; // Qwen's non-thinking settings; FORCE's
  const RETRY_SAMPLING = { ...SAMPLERS.retry, seed: 14 }; // the seed it was measured with
  const maxTokens = (text) => Math.max(64, [...text].length);
  const rewriteRequest = (text, retry = false, amount = "") => ({
    prompt: REWRITE_PROMPT(text, amount), n_predict: maxTokens(text), stop: ["\n"], ...(retry ? RETRY_SAMPLING : GREEDY),
  });
  // Which Change: line a rewriter model takes, from its id; only A-mid (the 2B) was trained with one, so only it can "Rewrite more".
  // A person's own model ("own") takes no line: it is asked in its own chat format (promptFor).
  const OWN = "own";
  const rewriterTraits = (id) => (/nitpicky-rewriter-own/i.test(id || "") ? { amount: OWN, canForce: false }
    : /nitpicky-rewriter-(2b|4b-rs4d)/i.test(id || "") ? { amount: "mid", canForce: true } : { amount: "", canForce: false });
  const OWN_REWRITE = "Rewrite this text so it reads more clearly. Keep the writer's voice, facts, names and numbers. Reply with the rewrite only.\n\n"; // decode.rs has the same
  // REWRITE_PROMPT, or for an own model the ask in its chat format (llama-server's /apply-template), thinking off; one without a format gets the plain prompt.
  async function promptFor(post, text, amount) {
    if (amount !== OWN) return REWRITE_PROMPT(text, amount);
    try {
      const { prompt } = await post("/apply-template", { messages: [{ role: "user", content: OWN_REWRITE + text }], chat_template_kwargs: { enable_thinking: false } });
      if (prompt) return prompt;
    } catch (e) { if (e.cancelled || e.missing) throw e; }
    return REWRITE_PROMPT(text);
  }
  // An own model's answer without what a chatty one wraps around it (decode.rs own_answer): a lead-in, quotes or bold the text doesn't have. Empty when it thinks out loud.
  const LEAD_IN = /^(?:(?:sure|certainly|of course|okay|ok|absolutely)\b[^:\n]{0,80}|here(?:['’]s| is| are)\b[^:\n]{0,80}):\s*/i;
  function ownAnswer(src, answer) {
    if (answer.includes("<think")) return "";
    src = src.trim();
    let out = answer.trim();
    if (!LEAD_IN.test(src)) out = out.replace(LEAD_IN, "").trim();
    for (const [open, close] of [["**", "**"], ['"', '"'], ["\u201c", "\u201d"]])
      if (out.length > open.length + close.length && out.startsWith(open) && out.endsWith(close) && !src.startsWith(open)) out = out.slice(open.length, -close.length).trim();
    return out;
  }
  const tidy = (src, answer, amount) => (amount === OWN ? ownAnswer(src, answer) : answer.trim());

  const wordList = (text) => (text.trim() ? text.trim().split(/\s+/) : []);
  function wordDistance(a, b) { // Levenshtein over words, as rapidfuzz on str.split()
    let row = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      const next = [i];
      for (let j = 1; j <= b.length; j++) next[j] = Math.min(row[j] + 1, next[j - 1] + 1, row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      row = next;
    }
    return row[b.length];
  }
  const escapeRe = (w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const NEGATION = /\b(?:not|no|never|none|nobody|nothing|neither|nor|without|cannot)\b|n't\b/gi; // "can't" -> "cannot" is no change
  const AI_WORDS = new RegExp(`\\b(?:${[...(globalThis.NITPICKY_TELLS || [])].sort((a, b) => b.length - a.length).map(escapeRe).join("|")})\\b`, "gi");
  const AI_PATTERNS = new RegExp(String.raw`\bnot (?:just|only|merely)\b[^.?!]*\bbut\b|\bplays? an? (?:key|vital|important|significant|central) role\b`
    + String.raw`|\b(?:serves?|stands?) as an?\b|\ba (?:rich|deep|profound) (?:array|sense|understanding)\b|\bin today's\b|\bever-(?:changing|evolving)\b`
    + String.raw`|\blandscape of\b|\bnavigat(?:e|es|ing) the\b|\bsheds? light\b|\bpaves? the way\b|\bat its core\b|^(?:overall|ultimately),`
    + String.raw`|, (?:highlighting|emphasizing|reflecting|ensuring|signaling|demonstrating)\b|—`, "gim");
  const STYLE_WORDS = new RegExp(String.raw`(?<![\p{L}\p{N}_'-])(?:`
    + [...new Set([...(globalThis.NITPICKY_REWRITE_TELLS || []), ...(globalThis.NITPICKY_HEDGES || [])])].sort((a, b) => b.length - a.length)
      .map((w) => escapeRe(w).replace(/ /g, String.raw`[\s-]+`)).join("|")
    + String.raw`)(?![\p{L}\p{N}_'-])`, "giu");
  const ADDED_PUNCT = /;|(?<!\d):(?!\d)/g; // a colon between digits is a time or a score
  const counts = (re, text, lower = true) => {
    const found = new Map();
    for (const m of text.matchAll(re)) { const k = lower ? m[0].toLowerCase() : m[0]; found.set(k, (found.get(k) || 0) + 1); }
    return found;
  };
  const added = (before, after) => [...after].flatMap(([k, n]) => Array(Math.max(0, n - (before.get(k) || 0))).fill(k));
  const total = (re, text) => [...text.matchAll(re)].length;

  // Why a rewrite can't be shown as it is; empty means it passes.
  function rewriteProblems(original, rewritten) {
    const out = rewritten, problems = [...humanizeProblems(original, out)];
    if (wordDistance(wordList(original), wordList(out)) / Math.max(wordList(original).length, 1) < NEARLY_UNCHANGED) problems.push("Barely changed.");
    if (total(NEGATION, original) !== total(NEGATION, out)) problems.push("A not, no or never changed.");
    const tells = added(counts(AI_WORDS, original), counts(AI_WORDS, out));
    if (tells.length) problems.push(`It adds AI wording: ${[...new Set(tells)].join(", ")}.`);
    if (total(AI_PATTERNS, out) > total(AI_PATTERNS, original)) problems.push("It adds AI phrasing.");
    const style = [...added(counts(STYLE_WORDS, original), counts(STYLE_WORDS, out)),
      ...added(counts(ADDED_PUNCT, original, false), counts(ADDED_PUNCT, out, false))];
    if (style.length) problems.push(`It adds ${[...new Set(style)].join(", ")}.`);
    return problems;
  }
  const rewritePasses = (original, rewritten) => rewriteProblems(original, rewritten).length === 0;
  const rewriteChosen = (original, first, retry) => (rewritePasses(original, retry) ? retry : first);

  // Text longer than the model was trained on (90 words) goes in passages cut at sentence ends (rewrite_set.py's rules).
  const MAX_PASSAGE_WORDS = 90;
  const SENTENCE_BREAK = /(?<=[.?!"])\s+(?=["A-Z])/g;
  const ABBREVIATION = /\b(?:Mr|Mrs|Ms|Dr|St|Sen|Gov|Rep|Gen|Lt|Col|Jr|Sr|Inc|Co|No|vs|[A-Z])\.$/;
  // Line breaks first, kept exactly (the model stops at a newline, so each line or paragraph is its own passage), then sentences.
  function rewritePassages(text) {
    const chunks = [], seps = [];
    let start = 0;
    const lines = [];
    for (const m of text.matchAll(/[ \t]*\n\s*/g)) { lines.push([text.slice(start, m.index), m[0]]); start = m.index + m[0].length; }
    lines.push([text.slice(start), ""]);
    for (const [line, sep] of lines) {
      const part = sentencePassages(line);
      chunks.push(...part.chunks), seps.push(...part.seps.slice(0, -1), sep);
    }
    return { chunks, seps };
  }

  function sentencePassages(text) {
    const pieces = [], seps = [];
    let start = 0;
    for (const m of text.matchAll(SENTENCE_BREAK)) {
      if (ABBREVIATION.test(text.slice(start, m.index))) continue;
      pieces.push(text.slice(start, m.index)), seps.push(m[0]);
      start = m.index + m[0].length;
    }
    pieces.push(text.slice(start)), seps.push("");
    const chunks = [], chunkSeps = [];
    let current = "";
    pieces.forEach((piece, i) => {
      if (current && wordList(current).length + wordList(piece).length > MAX_PASSAGE_WORDS) {
        chunks.push(current), chunkSeps.push(seps[i - 1]);
        current = piece;
      } else current = current ? current + seps[i - 1] + piece : piece;
    });
    chunks.push(current), chunkSeps.push("");
    return { chunks, seps: chunkSeps };
  }

  // --- Decoding, ported from nitpicky_eval/rv.py (best of 4 by MBR, the Antislop banlist, FORCE "Rewrite more").

  // The worker or this computer's llama-server, for the three routes decoding needs (the worker adds the rewriter model's name).
  // "info" asks which rewriter model is loaded. Throws { missing: true } when there is none.
  // `wrote` hears how many characters of a completion came, as they come (the worker tells this page: rewriteWords), and -1 while the model is still loading;
  // false from it ends the request.
  const writing = new Map();
  let asked = 0;
  const rewriteWords = (id, n) => writing.get(id)?.(n) ?? false;
  async function llamaPost(route, body, wrote) {
    if (globalThis.chrome?.runtime?.id) {
      const id = ++asked;
      if (wrote) writing.set(id, wrote);
      const reply = await chrome.runtime.sendMessage({ type: "nitpicky-rewrite", route, body, ...(wrote ? { id } : {}) }).finally(() => writing.delete(id));
      if (reply?.missing) throw Object.assign(new Error("rewriter model not installed"), { missing: true });
      if (!reply || reply.error) throw Object.assign(new Error("rewriter failed"), { cantStart: reply?.cantStart });
      return reply.json;
    }
    if (route === "info") { // the demo page: the models this computer's llama-server lists
      const response = await fetch("http://127.0.0.1:8080/models");
      if (!response.ok) throw Object.assign(new Error("no rewriter here"), { missing: true });
      return { model: ((await response.json()).data || []).map((m) => m.id).find((id) => /nitpicky-rewriter/i.test(id)) || "" };
    }
    const response = await fetch(`http://127.0.0.1:8080${route}`, { method: "POST", body: JSON.stringify(body) });
    if (response.status === 404 && route === "/completion") throw Object.assign(new Error("no rewriter here"), { missing: true }); // /tokenize may just be unknown to an older server
    if (!response.ok) throw new Error(String(response.status));
    return response.json();
  }

  // rv.ai_tone: any AI tone the rewrite adds beyond the writer's: tell words, sentence habits, hedges, semicolons and colons.
  function aiToneAdded(src, out) {
    return added(counts(AI_WORDS, src), counts(AI_WORDS, out)).length > 0 || total(AI_PATTERNS, out) > total(AI_PATTERNS, src)
      || added(counts(STYLE_WORDS, src), counts(STYLE_WORDS, out)).length > 0 || added(counts(ADDED_PUNCT, src, false), counts(ADDED_PUNCT, out, false)).length > 0;
  }

  // rv.first_violation: [start, end) of the first piece of added AI tone: the earliest end at which the text so far already fails
  // aiToneAdded, and the start of the word, phrase or mark that ends there. Counts only rise as the prefix grows, so it bisects.
  function firstViolation(src, out) {
    if (!aiToneAdded(src, out)) return null;
    let lo = 1, hi = out.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (!aiToneAdded(src, out.slice(0, mid))) lo = mid + 1; else hi = mid;
    }
    const end = lo;
    let start = end - 1;
    for (const pattern of [AI_WORDS, STYLE_WORDS, AI_PATTERNS, ADDED_PUNCT]) {
      for (const m of out.slice(0, end).matchAll(pattern)) if (m.index + m[0].length === end) start = Math.min(start, m.index);
    }
    return [start, end];
  }

  // rv.ask_banned, Antislop-style: decode, and when the answer adds AI tone, back up to the token that began it, forbid that token at
  // that one position (a one-token step with logit_bias false), then decode on freely, up to maxBacktracks times. A server that can't
  // tokenize (an old gate, another build) just decodes plainly. post(route, body) -> json; sample: FORCE's sampler instead of greedy.
  async function askBanned(post, text, { amount = "", sample = null, maxBacktracks = 4 } = {}) {
    const prompt = await promptFor(post, text, amount), budget = maxTokens(text);
    const special = amount === OWN ? { add_special: true } : {}; // ours has no start mark; another model's may, and a prompt sent as tokens gets none by itself
    const samp = { ...(sample || GREEDY), stop: ["\n"] };
    let promptTokens = null;
    try { promptTokens = (await post("/tokenize", { content: prompt, ...special })).tokens; } catch (e) { if (e.cancelled || e.missing) throw e; }
    if (!Array.isArray(promptTokens)) return { out: tidy(text, (await post("/completion", { ...samp, prompt, n_predict: budget })).content || "", amount), backtracks: 0 };
    const bans = new Map(); // position after the prompt -> tokens forbidden there
    let prefix = [], backtracks = 0, out = null;
    for (;;) {
      try {
        if (bans.get(prefix.length)?.length) {
          const step = await post("/completion", { ...samp, return_tokens: true, prompt: [...promptTokens, ...prefix], n_predict: 1, logit_bias: bans.get(prefix.length).map((t) => [t, false]) });
          if (!step.tokens?.length) break;
          prefix = [...prefix, ...step.tokens];
        }
        const reply = await post("/completion", { ...samp, return_tokens: true, prompt: [...promptTokens, ...prefix], n_predict: Math.max(1, budget - prefix.length) });
        const tokens = [...prefix, ...(reply.tokens || [])];
        // the text from the reply's content, not by detokenizing every token: that would spell out the end-of-turn token
        out = (prefix.length ? (await post("/detokenize", { tokens: prefix })).content : "") + (reply.content || "");
        const hit = firstViolation(text, out.trim());
        if (!hit || backtracks === maxBacktracks) break;
        const lead = out.length - out.trimStart().length;
        const keep = out.slice(0, hit[0] + lead).trimEnd(); // the text before the offending word, without its trailing space
        const mine = (await post("/tokenize", { content: prompt + keep, ...special })).tokens;
        const full = [...promptTokens, ...tokens];
        let k = 0;
        while (k < Math.min(full.length, mine.length) && full[k] === mine[k]) k++;
        if (k < promptTokens.length || k >= full.length) break; // the offending text can't be isolated as a token after the prompt
        const pos = k - promptTokens.length;
        bans.set(pos, [...(bans.get(pos) || []), tokens[pos]]);
        prefix = tokens.slice(0, pos);
        backtracks++;
      } catch (e) {
        if (out === null || e.cancelled) throw e; // a later step failing leaves the answer so far
        break;
      }
    }
    return { out: tidy(text, out, amount), backtracks };
  }

  // chrF (Popovic 2015): character n-gram F-beta, n = 1..6, spaces removed (rv.chrf).
  function chrf(hyp, ref, n = 6, beta = 2) {
    const h = Array.from(hyp.replaceAll(" ", "")), r = Array.from(ref.replaceAll(" ", ""));
    const grams = (a, k) => {
      const found = new Map();
      for (let i = 0; i + k <= a.length; i++) { const g = a.slice(i, i + k).join(""); found.set(g, (found.get(g) || 0) + 1); }
      return found;
    };
    const prec = [], rec = [];
    for (let k = 1; k <= n; k++) {
      const hc = grams(h, k), rc = grams(r, k);
      if (!hc.size || !rc.size) continue;
      let hit = 0, hs = 0, rs = 0;
      for (const [g, c] of hc) { hit += Math.min(c, rc.get(g) || 0); hs += c; }
      for (const c of rc.values()) rs += c;
      prec.push(hit / hs), rec.push(hit / rs);
    }
    if (!prec.length) return 0;
    const p = prec.reduce((x, y) => x + y, 0) / prec.length, q = rec.reduce((x, y) => x + y, 0) / rec.length;
    return p + q ? ((1 + beta ** 2) * p * q) / (beta ** 2 * p + q) : 0;
  }

  // rv.slip_flags: the small words that carry the meaning (numbers, not / never, might / will, some / all, said / claimed, is / was, names) and
  // differ between a text and its rewrite. A flag isn't a fault, so it only orders the tries.
  const CALENDAR = new Set("January February March April May June July August September October November December Monday Tuesday Wednesday Thursday Friday Saturday Sunday".split(" "));
  const wordMap = (list, value) => list.split(" ").map((w, i) => [w, value === undefined ? w : typeof value === "function" ? value(i) : value]);
  const SLIP_WORDS = {
    negation: new Map(wordMap("not no never without")),
    certainty: new Map([...wordMap("may might must will would can could should likely probably reportedly allegedly apparently"), ...wordMap("seem seems seemed", "seem"), ...wordMap("appear appears appeared", "appear")]),
    quantifiers: new Map(wordMap("all most some many few every each both none only also even just")),
    attribution: new Map([...wordMap("say says said", "say"), ...wordMap("report reports reported", "report"), ...wordMap("claim claims claimed", "claim")]),
  };
  const UNITS = new Map(wordMap("zero one two three four five six seven eight nine ten eleven twelve", (i) => i));
  const TENS = new Map(wordMap("twenty thirty forty fifty sixty seventy eighty ninety", (i) => 10 * (i + 2)));
  const MULT = new Map([["hundred", 100], ["thousand", 1000], ["million", 1e6], ["billion", 1e9], ["dozen", 12]]);
  const SPECIAL = new Map([["decade", 10], ["decades", 10], ["century", 100], ["couple", 2], ["twice", 2], ["half", 0.5], ["fortnight", 14]]);
  const ORDINALS = new Map(wordMap("first second third fourth fifth sixth seventh eighth ninth tenth", (i) => i + 1));
  const RELATIVE_YEAR = { "the following year": 1, "the next year": 1, "the previous year": -1, "the year before": -1 };
  const slipTokens = (text) => text.replace(/’/g, "'").replace(/\b([Ww])on't\b/g, "$1ill not").replace(/\b([Cc])an(?:'t|not)\b/g, "$1an not").replace(/\b([Ss])han't\b/g, "$1hall not")
    .replace(/n't\b/g, " not").replace(/'ll\b/g, " will").match(/[A-Za-z]+/g) || [];
  const slipWords = (text, kind) => slipTokens(text).filter((w) => !(kind === "certainty" && w === "May")).map((w) => SLIP_WORDS[kind].get(w.toLowerCase())).filter(Boolean);
  // Numbers, years and dates as values: ten = 10, a dozen = 12, 50% = half, "the following year" after 2006 = 2007.
  function numberValues(text) {
    const toks = text.replace(/(?<=\d),(?=\d)/g, "").match(/\d+(?:\.\d+)?%?|[A-Za-z]+/g) || [], low = toks.map((t) => t.toLowerCase()), found = [];
    let year = 0;
    for (let i = 0; i < toks.length; i++) {
      const t = toks[i], w = low[i], digit = /^\d/.test(t), next = low[i + 1], rel = RELATIVE_YEAR[low.slice(i, i + 3).join(" ")];
      let v = null;
      if (rel) {
        if (year) year += rel;
        found.push(year || `rel${rel}`);
        i += 2;
        continue;
      }
      if (digit) {
        v = parseFloat(t);
        if (["st", "nd", "rd", "th"].includes(next)) { found.push(`ord${Math.trunc(v)}`); i += 1; continue; }
        const cent = next === "per" && low[i + 2] === "cent";
        if (t.endsWith("%") || next === "percent" || cent) { v /= 100; i += t.endsWith("%") ? 0 : cent ? 2 : 1; }
      } else if (UNITS.has(w) || TENS.has(w)) {
        v = UNITS.get(w) ?? TENS.get(w);
        if (TENS.has(w) && UNITS.get(next) > 0 && UNITS.get(next) < 10) { v += UNITS.get(next); i += 1; }
      } else if ((w === "a" || w === "an") && MULT.has(next)) { v = MULT.get(next); i += 1; }
      else if (MULT.has(w) || SPECIAL.has(w)) v = MULT.get(w) ?? SPECIAL.get(w);
      else if (ORDINALS.has(w)) found.push(`ord${ORDINALS.get(w)}`);
      else if (CALENDAR.has(t)) found.push(t);
      if (v === null) continue;
      if (MULT.has(low[i + 1])) { v *= MULT.get(low[i + 1]); i += 1; }
      if (digit && Number.isInteger(v) && v >= 1000 && v <= 2100) year = v;
      found.push(Math.round(v * 1e6) / 1e6);
    }
    return found;
  }
  const PAST_WORDS = /\b(?:was|were|had|did)\b/gi, PRESENT_WORDS = /\b(?:is|are|am|has|have|does|do)\b/gi;
  function slipFlags(src, out) {
    const differ = (of) => of(src).map(String).sort().join("\n") !== of(out).map(String).sort().join("\n");
    const more = (re) => (out.match(re) || []).length - (src.match(re) || []).length;
    const flags = [];
    if (differ(numberValues)) flags.push("numbers");
    for (const kind of ["negation", "certainty"]) if (differ((t) => slipWords(t, kind))) flags.push(kind);
    if (more(PAST_WORDS) * more(PRESENT_WORDS) < 0) flags.push("tense");
    if (differ((t) => slipWords(t, "quantifiers"))) flags.push("quantifiers");
    if (differ((t) => [...slipWords(t, "attribution"), ...(t.match(/\baccording to\b/gi) || []).map(() => "according to")])) flags.push("attribution");
    if (differ(namesIn)) flags.push("names");
    return flags;
  }

  // rv.mbr_pick: among the candidates that pass (oks[i]), the one most like the others and the source (chrF consensus).
  // None pass: the first candidate (the greedy try), as the one-retry product does. Those with no slip flag go first; all flagged, all compete.
  function mbrPick(src, cands, oks) {
    let ok = cands.filter((_, i) => oks[i]);
    if (!ok.length) return cands[0];
    const clean = ok.filter((c) => !slipFlags(src, c).length);
    if (clean.length) ok = clean;
    if (ok.length === 1) return ok[0];
    let best = null, bestScore = -Infinity;
    ok.forEach((c, i) => {
      const score = ok.reduce((sum, o, j) => (j === i ? sum : sum + chrf(c, o)), 0) / (ok.length - 1) + chrf(c, src);
      if (score > bestScore) { best = c; bestScore = score; }
    });
    return best;
  }

  const cancelled = () => Object.assign(new Error("cancelled"), { cancelled: true });
  const changedShare = (src, out) => wordDistance(wordList(src), wordList(out)) / Math.max(wordList(src).length, 1);
  const MIN_FORCED_CHANGE = 0.15; // FORCE: a forced rewrite changes at least this share of the words
  const FORCE_SEEDS = [14, 15, 16, 17, 18, 19], BEST_SEEDS = [14, 15, 16];
  // The default system's modes: "retry" = the banlist's greedy try, then one plain sample (seed 14) kept only if it passes;
  // "best4" = the greedy try and seeds 14, 15, 16 at once, the MBR pick among those that pass. DEFAULT_MODE is "best4" (as
  // on the desktop); the popup's "Fast rewrites" switch asks for "retry".
  const DEFAULT_MODE = "best4";

  // One passage's answer. ctx = { post, amount, mode, passes(out) -> Promise<boolean> }.
  async function decodePassage(chunk, ctx) {
    const { post, amount, mode, passes } = ctx;
    const greedy = async () => (await askBanned(post, chunk, { amount })).out;
    const sampled = async (seed) => tidy(chunk, (await post("/completion", { ...SAMPLERS.retry, seed, prompt: await promptFor(post, chunk, amount), n_predict: maxTokens(chunk), stop: ["\n"] })).content || "", amount);
    if (mode === "best4") {
      const settled = await Promise.allSettled([greedy(), ...BEST_SEEDS.map(sampled)]);
      const stopped = settled.find((r) => r.status === "rejected" && r.reason?.cancelled);
      if (stopped) throw stopped.reason;
      const outs = settled.filter((r) => r.status === "fulfilled").map((r) => r.value); // a request that failed just doesn't compete
      if (!outs.length) throw settled[0].reason;
      return { out: mbrPick(chunk, outs, await Promise.all(outs.map(passes))), tries: settled.length };
    }
    let out = await greedy(), tries = 1;
    if (!(await passes(out))) {
      const again = await sampled(BEST_SEEDS[0]);
      tries++;
      if (await passes(again)) out = again; // as rewriteChosen, with the grammar check
    }
    return { out, tries };
  }

  // FORCE: Change: high, sampled with the banlist, seeds 14..19 in order; the first that passes and changes >= 15% of the words.
  async function forcePassage(chunk, ctx) {
    if (!ctx.amount || ctx.amount === OWN) throw new Error("Rewrite more needs a rewriter trained with a Change line");
    let tries = 0;
    for (const seed of FORCE_SEEDS) {
      const { out } = await askBanned(ctx.post, chunk, { amount: "high", sample: { ...SAMPLERS.force, seed } });
      tries++;
      if (out.trim() && changedShare(chunk, out) >= MIN_FORCED_CHANGE && (await ctx.passes(out))) return { out, tries, seed };
    }
    return { out: null, tries };
  }

  // Passage by passage (not whole paragraphs). opts.mode "retry" | "best4" | "force"; opts.amount: the model's Change line
  // ("" for none; omitted: asked of the loaded model); opts.post: the llama-server (omitted: the worker or this computer's);
  // opts.fallback: per passage, the earlier rewrite that "force" keeps where it finds nothing.
  // shouldStop: true once the card closed or a newer rewrite began; the work stops before its next request ({ cancelled: true }).
  // countErrors: the grammar model's edit count for a text (engine.grammarErrors). A rewrite with more than its original fails
  // (the grammar check, in the browser); if the grammar model can't be reached, that check is skipped, never a failure.
  async function rewriteWithModel(text, shouldStop = () => false, countErrors = null, opts = {}) {
    const mode = opts.mode || DEFAULT_MODE;
    // The share written so far (opts.onShare): a passage's answers are about as long as it is, each of its tries. Rewrite more's tries can't be known.
    let behind = 0, length = 1, came = 0, share = 0, size = 1;
    const wrote = (n) => {
      if (n < 0) { opts.onStarting?.(); return !shouldStop(); }
      came += n;
      const now = (behind + length * Math.min(0.95, came / (length * (mode === "best4" ? 4 : 1)))) / size;
      if (mode !== "force" && now > share) opts.onShare?.(share = now);
      return !shouldStop();
    };
    const post = (route, body) => { if (shouldStop()) throw cancelled(); return (opts.post || llamaPost)(route, body, route === "info" ? undefined : wrote); };
    let amount = opts.amount;
    if (amount === undefined) amount = rewriterTraits((await post("info", {})).model).amount;
    const count = async (t) => { if (!countErrors) return null; try { return await countErrors(t); } catch { return null; } };
    const lead = text.match(/^\s*/)[0], trail = text.slice(lead.length).match(/\s*$/)[0]; // the selection's own edges stay
    const { chunks, seps } = rewritePassages(text.slice(lead.length, text.length - trail.length));
    const outs = [], problems = [];
    let tries = 0, forced = 0, read = 0;
    size = chunks.reduce((n, c) => n + c.length, 0) || 1;
    // The answer with the passages in `left` (those not done) as they are.
    const whole = (left = []) => {
      const all = [...outs, ...left];
      return { text: lead + all.map((o, i) => o + seps[i]).join("") + trail, problems: [...problems, ...left.map(() => [])], tries, chunks: all, forced, canForce: Boolean(amount) && amount !== OWN };
    };
    for (const [i, chunk] of chunks.entries()) {
      // How far it is, for the card and the pill; the answer so far (`soFar`, a finished one's shape), and its end that isn't done yet (`rest`, which
      // starts with the `length` characters of the part now in work).
      const left = chunks.slice(i).map((c, k) => (mode === "force" && opts.fallback?.[i + k]) || c);
      opts.onPart?.({ part: i + 1, parts: chunks.length, share: read / size, length: left[0].length, soFar: whole(left), rest: left.map((c, k) => c + seps[i + k]).join("") + trail });
      [behind, length, came] = [read, chunk.length || 1, 0];
      read += chunk.length;
      if (!chunk.trim()) { outs.push(chunk), problems.push([]); continue; }
      const before = await count(chunk);
      const addsMistake = async (out) => { const after = before === null ? null : await count(out); return after !== null && after > before; };
      const passes = async (out) => rewritePasses(chunk, out) && !(await addsMistake(out));
      const ctx = { post, amount, mode, passes };
      let out, got;
      if (mode === "force") {
        got = await forcePassage(chunk, ctx);
        out = got.out ?? opts.fallback?.[i] ?? chunk;
        if (got.out !== null) forced++;
      } else {
        got = await decodePassage(chunk, ctx);
        out = got.out;
      }
      tries += got.tries;
      if (!out.trim()) { outs.push(chunk), problems.push(["The rewriter returned nothing, so this part is unchanged."]); continue; } // never delete text
      const found = rewriteProblems(chunk, out);
      if (await addsMistake(out)) found.push("It adds a grammar mistake.");
      outs.push(out), problems.push(found);
    }
    return whole();
  }
  // The rewrite as parts, [{ text, changed, removed? }], the words that differ from the original marked (nitpicky span edits, word by
  // word); the texts joined are exactly the rewrite. A part with `removed` is words the rewrite dropped (its text is empty).
  function rewriteMarks(original, rewritten) {
    const parts = [];
    let at = 0;
    const edits = globalThis.NitpickyLLM.spanEdits(original, rewritten);
    for (const e of edits) {
      if (e.start > at) parts.push({ text: original.slice(at, e.start), changed: false });
      if (e.replacement) parts.push({ text: e.replacement, changed: true });
      else parts.push({ text: "", changed: true, removed: original.slice(e.start, e.end) }); // words dropped: shown struck through
      at = e.end;
    }
    if (at < original.length) parts.push({ text: original.slice(at), changed: false });
    return parts;
  }
  // How far a rewrite is, for its card and the pill (both apps): the `share` of the text written so far, since `began` (ms). `percent` is null while
  // nothing is written; `left` stays "" until this run has shown its own pace, from its `first` words on (so a model that was still loading isn't
  // counted): a time guessed from another run is wrong as soon as the computer is busy.
  const rewriteProgress = ({ began, share, first }, now = Date.now()) => {
    const from = first || { share: 0, at: began }, gained = share - from.share, spent = (now - from.at) / 1000;
    const left = gained >= 0.1 && spent >= 5 ? (1 - share) * spent / gained : null;
    return { percent: share ? Math.max(1, Math.min(99, Math.round(100 * share))) : null,
      left: left === null ? "" : left < 10 ? "almost done" : left < 100 ? `about ${Math.ceil(left / 5) * 5} s left` : `about ${Math.round(left / 60)} min left` };
  };
  // The words came: the run's share, and where its pace is counted from.
  const rewriteShare = (run, share, now = Date.now()) => ({ ...run, share: Math.max(run.share, share), first: run.first || { share, at: now } });
  // Its line. `more`: "Rewrite more", which looks for another version of the same words.
  const rewriteLine = (run, more = false, now = Date.now()) => {
    if (run.starting && !run.share) return "Starting the rewriter…";
    const { left } = rewriteProgress(run, now), part = run.parts > 1 ? `part ${run.part} of ${run.parts}` : "";
    return `${more ? "Looking for a different version" : "Rewriting"}${part && (more ? ", " : " ") + part}…${left && ` ${left[0].toUpperCase()}${left.slice(1)}.`}`;
  };

  // The query string the demo options (?fast, ?citations, ...) are read from. Only a page that sets NITPICKY_DEMO (the website's Try it box)
  // or the extension's own demo.html has one, never a host page: a site's ?fast must not switch on Fast rewrites. The page tests serve
  // demo.html over http, with no extension (`inExtension` false).
  const demoQuery = (demo, loc, inExtension) => typeof demo === "string" ? demo
    : loc.pathname.endsWith("/demo.html") && (!inExtension || loc.protocol.endsWith("-extension:")) ? loc.search : "";

  // The extension's worker makes the request, because a page's own security rules can block a content script's.
  async function findSources(text) {
    const url = sourcesUrl(text);
    if (globalThis.chrome?.runtime?.id) {
      const reply = await chrome.runtime.sendMessage({ type: "nitpicky-sources", text });
      if (!reply || reply.error) throw new Error("source lookup failed");
      return parseSources(reply.result);
    }
    const response = await fetch(url);
    if (!response.ok) throw new Error(String(response.status));
    return parseSources(await response.json());
  }

  // Where Nitpicky runs. A site covers its subdomains, so example.com includes mail.example.com.
  const bareHost = (host) => host.toLowerCase().replace(/^www\./, "").replace(/\.$/, "");
  const siteMatches = (host, site) => {
    const h = bareHost(host), s = bareHost(site);
    return h === s || h.endsWith(`.${s}`);
  };
  const siteAllowed = (host, { siteMode, paused = [], onlySites = [] }) => {
    const listed = (list) => list.some((site) => siteMatches(host, site));
    return siteMode === "only" ? listed(onlySites) : !listed(paused);
  };
  // Sites turned off (paused) and sites turned on (onlySites) as one list. "Check new sites by default" is
  // siteMode ("all" = on, "only" = off); a listed site is checked or not whatever the default is.
  const inList = (list = [], site) => list.includes(site);
  const siteRows = ({ siteMode, paused = [], onlySites = [] }, query = "") => {
    const q = query.trim().toLowerCase();
    return [...new Set([...paused, ...onlySites])].filter((site) => site.toLowerCase().includes(q)).sort()
      .map((site) => ({ site, on: siteMode === "only" ? inList(onlySites, site) : !inList(paused, site) }));
  };
  const removeSite = ({ paused = [], onlySites = [] }, site) => ({ paused: paused.filter((s) => s !== site), onlySites: onlySites.filter((s) => s !== site) });
  const setSite = (lists, site, on) => {
    const { paused, onlySites } = removeSite(lists, site);
    return on ? { paused, onlySites: [...onlySites, site] } : { paused: [...paused, site], onlySites };
  };
  // A site added by hand goes the way opposite to the default: a site to skip when new sites are checked, a site to work on when they aren't.
  const newSiteIsOn = ({ siteMode }) => siteMode === "only";
  const sitesToText = (rows) => rows.map((r) => `${r.site}\t${r.on ? "on" : "off"}\n`).join("");

  // "Never check this box". A box is its site plus its most stable identity: the id, then the name, the aria-label, the placeholder;
  // else its DOM path, which is marked unstable (it breaks when the page's layout changes). A value two boxes on the page share is skipped over,
  // so one box is never taken for another; a box with nothing left (a path two share, as in two shadow trees) has no identity and can't be listed.
  const BOX_KINDS = ["id", "name", "aria-label", "placeholder"];
  const domPath = (el) => {
    const part = (n) => {
      const tag = n.tagName.toLowerCase(), same = n.parentElement ? [...n.parentElement.children].filter((c) => c.tagName === n.tagName) : [n];
      return same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(n) + 1})` : tag;
    };
    const parts = [part(el)];
    for (let n = el.parentElement; n && n.parentElement; n = n.parentElement) parts.unshift(part(n));
    return parts.join(">");
  };
  const boxValue = (el, kind) => (kind === "path" ? domPath(el) : String(kind === "id" ? el.id : el.getAttribute(kind) ?? "").trim());
  // `countSame(kind, value)`: how many boxes on the page have this value (content.js counts the page's text boxes).
  const boxIdentity = (el, countSame = () => 1) => {
    for (const kind of BOX_KINDS) {
      const value = boxValue(el, kind);
      if (value && countSame(kind, value) === 1) return { kind, value };
    }
    const value = domPath(el);
    return countSame("path", value) === 1 ? { kind: "path", value, unstable: true } : null;
  };
  const sameBox = (b, site, id) => b.site === bareHost(site) && b.kind === id.kind && b.value === id.value;
  // What a page applies from a storage change: the changed values, or null when only the list of what was sent changed (each report written would wake every tab).
  const settingsFrom = (changes) => {
    const keys = Object.keys(changes).filter((k) => k !== "sentReports");
    return keys.length ? Object.fromEntries(keys.map((k) => [k, changes[k].newValue])) : null;
  };
  const boxSkipped = (list = [], site, id) => Boolean(id) && list.some((b) => sameBox(b, site, id));
  const addBox = (list = [], site, id) => (boxSkipped(list, site, id) ? list : [...list, { site: bareHost(site), kind: id.kind, value: id.value, ...(id.unstable ? { unstable: true } : {}) }]);
  const removeBox = (list = [], box) => list.filter((b) => !sameBox(b, box.site, box));
  const MAY_NOT_STICK = "May not stick: this box has no id, name or label.";
  const boxRows = (list = [], query = "") => {
    const q = query.trim().toLowerCase();
    return list.map((box) => ({ box, site: box.site, text: `${box.site}, ${box.kind === "path" ? `box at ${box.value}` : `${box.kind} "${box.value}"`}`, note: box.unstable ? MAY_NOT_STICK : "" }))
      .filter((r) => r.text.toLowerCase().includes(q)).sort((a, b) => a.text.localeCompare(b.text));
  };
  // What storage gives back: only well-formed entries, the site as a bare host, repeats gone, a path always unstable.
  const normalizeBoxes = (raw) => {
    let list = [];
    for (const b of Array.isArray(raw) ? raw : []) {
      if (!b || typeof b.site !== "string" || typeof b.value !== "string" || !b.site.trim() || !b.value.trim() || ![...BOX_KINDS, "path"].includes(b.kind)) continue;
      list = addBox(list, b.site.trim(), { kind: b.kind, value: b.value, unstable: b.kind === "path" });
    }
    return list;
  };

  // The accept shortcut. A combination is "Ctrl+Alt+Shift+Super+Key" (the desktop app's settings write the same), the key being the
  // physical one (KeyK is K, Digit1 is 1, Enter is Enter). One must hold Ctrl, Alt or Super, or it would take a plain key from the writer's typing.
  const ACCEPT_KEY = "Alt+Enter";
  const MODIFIERS = ["Ctrl", "Alt", "Shift", "Super"];
  const acceptKey = (raw) => {
    const parts = typeof raw === "string" ? raw.split("+").map((p) => p.trim()) : [];
    const key = parts.pop() || "";
    const mods = MODIFIERS.filter((m) => parts.some((p) => p.toLowerCase() === m.toLowerCase()));
    const ok = key && !MODIFIERS.some((m) => m.toLowerCase() === key.toLowerCase()) && mods.some((m) => m !== "Shift") && mods.length === parts.length;
    return ok ? [...mods, key.length === 1 ? key.toUpperCase() : key[0].toUpperCase() + key.slice(1)].join("+") : ACCEPT_KEY;
  };
  const keyFromEvent = (e) => {
    const name = e.code && e.code !== "Unidentified" ? e.code.replace(/^Key|^Digit/, "") : String(e.key || "").toUpperCase();
    if (!name || /^(Control|Shift|Alt|Meta|AltGraph|OS)(Left|Right)?$/.test(e.code) || ["Control", "Shift", "Alt", "Meta", "AltGraph"].includes(e.key)) return null;
    return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", name].filter(Boolean).join("+");
  };
  const keyMatches = (e, setting) => keyFromEvent(e) === acceptKey(setting);
  // The suggestion Alt+Enter accepts: the one holding the cursor, else the next one after it (-1: none, or no cursor).
  const pickAccept = (suggestions, caret) => {
    if (typeof caret !== "number") return -1;
    let best = -1;
    suggestions.forEach((s, i) => {
      if (s.start <= caret && caret <= s.end) { if (best < 0 || s.start >= suggestions[best].start) best = i; }
    });
    if (best >= 0) return best;
    suggestions.forEach((s, i) => { if (s.start > caret && (best < 0 || s.start < suggestions[best].start)) best = i; });
    return best;
  };
  // A wrapped underline is a rect per line: the line under (x, y), else the first.
  const lineAt = (rects, x, y) => Math.max(0, rects.findIndex((r) => x >= r.left && x < r.right && y >= r.top && y < r.bottom));

  // A site from whatever someone typed or pasted, or null if it isn't one.
  const siteFromInput = (text) => {
    const typed = text.trim().replace(/^\*\./, "");
    if (!typed) return null;
    try {
      const host = bareHost(new URL(/^[a-z][a-z\d+.-]*:\/\//i.test(typed) ? typed : `https://${typed}`).hostname);
      return host === "localhost" || /^[^.\s]+(?:\.[^.\s]+)+$/.test(host) ? host : null;
    } catch {
      return null;
    }
  };

  // The grammar checker a saved choice means now. The old .gguf checkers ("model", "server") were removed: their choice moves to
  // the grammar tagger if its files are added, else to none, as does "sample" (the checks used before a model was added). Nothing saved yet means the tagger.
  const ENGINES = ["none", "tagger", "tagger-thorough"];
  const migrateEngine = (saved, hasGrammarModel) => (ENGINES.includes(saved) ? saved : saved == null || hasGrammarModel ? "tagger" : "none");

  // A suggestion that only removes a lone quote after a sentence's end (`She said. "` -> `She said.`) is not shown
  // while the writer's caret sits right after that quote, since they may be about to type the quoted words. `caret` is [start, end] or null.
  const STRAY_QUOTE_TAIL = /[.!?]\s+["'\u2018\u2019\u201c\u201d]+$/;
  function strayQuoteAtCaret(text, s, caret) {
    if (!caret || caret[1] !== s.end || !STRAY_QUOTE_TAIL.test(text.slice(0, s.end))) return false;
    const old = text.slice(s.start, s.end);
    return old.startsWith(s.replacement) && /^\s*["'\u2018\u2019\u201c\u201d]+$/.test(old.slice(s.replacement.length));
  }

  // Google Docs: the card there has Copy, and Accept while gdocsAccept is on (exactly true: the default).
  const docsCard = (isDocs, gdocsAccept) => ({ accept: !isDocs || gdocsAccept === true, copy: Boolean(isDocs) });

  // Google Docs gives the text and the cursor as offsets, not a DOM selection. The selected part of the text (null for a cursor, or offsets that
  // don't fit the text), and, for a double-clicked word, the word alone (Windows selects the space after it too): null if it is not a lookup word.
  function docsSelection(text, sel) {
    if (!Array.isArray(sel) || !sel.every(Number.isInteger)) return null;
    const start = Math.min(sel[0], sel[1]), end = Math.max(sel[0], sel[1]);
    if (start < 0 || end <= start || end > text.length || !text.slice(start, end).trim()) return null;
    return { start, end, text: text.slice(start, end) };
  }
  // A rewrite of a selection as the changes Docs can take, or null if only Copy can do it. One change a paragraph, because a paste over a paragraph
  // break is refused, with only the words that differ, so the rest keeps its formatting; the last comes first, so the earlier offsets stay right.
  function docsEdits(from, to) {
    const BREAK = /([\u0000-\u001f])/, a = from.split(BREAK), b = to.split(BREAK);
    if (a.length !== b.length || a.some((part, i) => i % 2 && part !== b[i])) return null;
    const edits = [];
    let at = 0;
    a.forEach((part, i) => {
      if (part !== b[i]) {
        const x = part.split(/(\s+)/), y = b[i].split(/(\s+)/), most = Math.min(x.length, y.length);
        let head = 0, tail = 0;
        while (head < most && x[head] === y[head]) head++;
        while (tail < most - head && x[x.length - 1 - tail] === y[y.length - 1 - tail]) tail++;
        const start = at + x.slice(0, head).join("").length, original = x.slice(head, x.length - tail).join("");
        edits.unshift({ start, end: start + original.length, original, text: y.slice(head, y.length - tail).join("") });
      }
      at += part.length;
    });
    return edits;
  }
  function docsWord(text, sel) {
    const picked = docsSelection(text, sel), word = picked?.text.replace(/\s+$/, "");
    return picked && isLookupWord(word) ? { start: picked.start, end: picked.start + word.length, word } : null;
  }

  return { docsSelection, docsWord, docsCard, docsEdits, settingsFrom, boxValue, boxIdentity, boxSkipped, addBox, removeBox, boxRows, normalizeBoxes, MAY_NOT_STICK, migrateEngine, bareHost, siteMatches, siteAllowed, siteRows, setSite, removeSite, newSiteIsOn, sitesToText, siteFromInput, textStats, readingTime, plural, countLabel, shortMinutes, sourcesUrl, parseSources, authorLine, doiLink, citation, inTextCitation, citationSpot, referenceAddition, findSources,
    humanizeProblems,
    REWRITE_PROMPT, rewriteRequest, rewriteProblems, rewritePasses, rewriteChosen, rewritePassages, rewriteWithModel, rewriteProgress, rewriteShare, rewriteLine, rewriteWords, demoQuery,
    rewriterTraits, OWN_REWRITE, ownAnswer, rewriteMarks, aiToneAdded, firstViolation, askBanned, chrf, slipFlags, mbrPick, decodePassage, forcePassage, DEFAULT_MODE,
    isLookupWord, isDictionaryTitle, definitionUrl, wikitextUrl, baseForms, cleanHtml, pointsTo, parseWiktionary, lookupWord, formsFor, withOffers, wordOffers, matchCapitals, isRecordingUrl, playRecording, prefetchRecording, stopRecording,
    speechPieces, createVoice, speak, stopSpeaking, warmVoice, strayQuoteAtCaret,
    ACCEPT_KEY, acceptKey, keyFromEvent, keyMatches, pickAccept, lineAt };
})();
