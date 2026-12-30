// Checks text with the fine-tuned model, one sentence at a time, and turns its output into suggestions.
// The diffing and voice filters match nitpicky_model/edits.py; nitpicky_model/test_parity.py keeps them identical.
// check() stays synchronous: it returns what's known and asks for the rest, and onUpdate fires as results arrive.
globalThis.NitpickyLLM = (() => {
  const MAX_SHARE = 0.3, MIN_ALLOWED = 6, RESPELLED_TELL = 0.8; // in characters, so three typos in six words don't count as a rewrite
  const MAX_SENTENCE_CHARS = 1200; // ponytail: longer runs usually aren't sentences at all; split on commas if real text needs it
  const MAX_CACHED = 4000, RETRY_MS = 5000;

  const TOKEN = /\s+|[\p{L}\p{N}_]+(?:['’-][\p{L}\p{N}_]+)*|./gsu;
  const CONTRACTION = /\b\w+(?:n['’]t|['’](?:ll|re|ve|d|m))\b/gi;
  const CASUAL = /\b(?:gonna|wanna|gotta|kinda|sorta|lemme|gimme|yeah|yep|nope|ok|okay|hey|stuff|guys|ur)\b/gi;
  const WORD = /[\p{L}\p{N}_]+(?:['’-][\p{L}\p{N}_]+)*/gu;
  const SAME_WORD = 0.6; // at least this similar, it's another form or spelling of a word: "go" and "goes", "recieved" and "received"
  // Words a grammar fix may freely add, drop or swap: function words, and irregular verbs, whose forms don't look alike.
  const GRAMMAR_WORDS = new Set((
    "a about above across after against all along also although am among an and another any are around as at ate be " +
    "because been before began begun behind being below beside between beyond both bought bring brought build built " +
    "but buy by came can can't catch caught choose chose chosen come could couldn't did didn't do does doesn't " +
    "doing don't done down drank draw drawn drew drink drive driven drove drunk during each eat eaten either every " +
    "except fall fallen feel fell felt few find flew flown fly for found from gave get give given go gone got " +
    "gotten grew grow grown had hadn't has hasn't have haven't having he hear heard held her here hers herself him " +
    "himself his hold how i if in inside into is isn't it it's its itself just keep kept knew know known lead leave " +
    "led left less like little lose lost made make many may me meet met might mine more most much must my myself " +
    "near neither no nor not of off on once one ones onto or other our ours ourselves out outside over paid past " +
    "pay ran run said sang saw say see seen sell send sent shall she should shouldn't since sing sit sleep slept so " +
    "sold some speak spend spent spoke spoken stand stood such sung swam swim swum take taken taught teach tell " +
    "than that the their theirs them themselves then there these they think this those though thought through " +
    "throughout till to told too took toward towards under understand understood unless until up upon us was wasn't " +
    "we wear went were weren't what when where whereas whether which while who whom whose why will win with within " +
    "without won won't wore would wouldn't write written wrote yet you your yours yourself "
  ).trim().split(" "));
  const TELLS = new RegExp(`\\b(?:${[...globalThis.NITPICKY_TELLS].sort((a, b) => b.length - a.length).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})\\b`, "gi");
  const DESCRIPTIONS = {
    Capitalization: ["This capitalization looks off.", "grammar"],
    Punctuation: ["This punctuation looks off.", "punctuation"],
    "Missing word": ["A word looks missing here.", "grammar"],
    "Word order": ["These words go in another order.", "grammar"],
    "Extra word": ["This word looks extra.", "grammar"],
    "Spelling or word form": ["The spelling or form of this word looks off.", "grammar"],
    "Word choice": ["A different word may fit better here.", "grammar"],
  };

  // Python's difflib.SequenceMatcher with autojunk off, so both languages choose the same edits.
  function matchingBlocks(a, b) {
    const where = new Map();
    b.forEach((item, j) => { if (!where.has(item)) where.set(item, []); where.get(item).push(j); });
    const longest = (alo, ahi, blo, bhi) => {
      let besti = alo, bestj = blo, size = 0, lengths = new Map();
      for (let i = alo; i < ahi; i++) {
        const next = new Map();
        for (const j of where.get(a[i]) || []) {
          if (j < blo) continue;
          if (j >= bhi) break;
          const k = (lengths.get(j - 1) || 0) + 1;
          next.set(j, k);
          if (k > size) { besti = i - k + 1; bestj = j - k + 1; size = k; }
        }
        lengths = next;
      }
      return [besti, bestj, size];
    };
    const queue = [[0, a.length, 0, b.length]], found = [];
    while (queue.length) {
      const [alo, ahi, blo, bhi] = queue.pop();
      const [i, j, k] = longest(alo, ahi, blo, bhi);
      if (!k) continue;
      found.push([i, j, k]);
      if (alo < i && blo < j) queue.push([alo, i, blo, j]);
      if (i + k < ahi && j + k < bhi) queue.push([i + k, ahi, j + k, bhi]);
    }
    return found.sort((x, y) => x[0] - y[0] || x[1] - y[1]);
  }

  function changedRanges(a, b) {
    const ranges = [];
    let i = 0, j = 0;
    for (const [ai, bj, k] of [...matchingBlocks(a, b), [a.length, b.length, 0]]) {
      if (i < ai || j < bj) ranges.push([i, ai, j, bj]);
      i = ai + k;
      j = bj + k;
    }
    return ranges;
  }

  const similarity = (a, b) => {
    const x = Array.from(a), y = Array.from(b), total = x.length + y.length;
    return total ? 2 * matchingBlocks(x, y).reduce((sum, [, , k]) => sum + k, 0) / total : 1;
  };
  const words = (s) => s.trim().split(/\s+/).filter(Boolean);
  const startsWith = (list, part) => part.every((w, i) => list[i] === w);
  const endsWith = (list, part) => part.every((w, i) => list[list.length - part.length + i] === w);

  function reason(old, next) {
    const o = old.trim(), n = next.trim();
    if (o !== n && o.toLowerCase() === n.toLowerCase()) return "Capitalization";  // a space added or dropped by a comma isn't capitalization
    const letters = (s) => s.replace(/[^\p{L}\p{N}_]/gu, "").toLowerCase();
    // one word or two ("alot") with no mark in either: spelling
    if (letters(o) === letters(n)) return /[^\p{L}\p{N}_\s]/u.test(o + n) || words(o).length === words(n).length ? "Punctuation" : "Spelling or word form";
    const ow = words(o.toLowerCase()), nw = words(n.toLowerCase());
    if (ow.length < nw.length && (startsWith(nw, ow) || endsWith(nw, ow))) return "Missing word";
    if (nw.length < ow.length && (startsWith(ow, nw) || endsWith(ow, nw))) return "Extra word";
    if ([...ow].sort().join(" ") === [...nw].sort().join(" ")) return "Word order";
    return similarity(o.toLowerCase(), n.toLowerCase()) >= 0.6 ? "Spelling or word form" : "Word choice";
  }

  // edits.py's words_apart: an edit of several words, as many as before, with a word that only gets a capital or one the dictionary doesn't have (`known`),
  // in parts: each such word alone, so the spelling layer has its say on it ("i cnat" -> "I could", "raning outsid" -> "running outside").
  const wordsApart = (src, edits, known) => edits.flatMap((e) => {
    const a = src.slice(e.start, e.end).split(" "), b = e.replacement.split(" ");
    const same = (i) => a[i].toLowerCase() === b[i].toLowerCase() || (/^[a-z]*$/.test(a[i]) && !known(a[i]));
    if (a.length !== b.length || a.length < 2 || [...a, ...b].includes("") || !a.some((_, i) => same(i))) return [e];
    const out = [];
    for (let at = e.start, i = 0, j; i < a.length; i = j) {
      j = i + 1;
      while (j < a.length && !same(i) && !same(j)) j++;
      const old = a.slice(i, j).join(" "), replacement = b.slice(i, j).join(" ");
      if (old !== replacement) out.push({ start: at, end: at + old.length, replacement });
      at += old.length + 1;
    }
    return out;
  });

  // keepSpacing: a run of whitespace matches any other (a tab, two spaces, an NBSP, a line break), so the writer's spacing is never
  // an edit and a fix next to it keeps it; only adding or dropping a space is. edits.py's span_edits.
  function spanEdits(src, hyp, keepSpacing = false) {
    const tokens = (text) => [...text.matchAll(TOKEN)].map((m) => [m.index, m.index + m[0].length]);
    const a = tokens(src), b = tokens(hyp);
    const aOff = (i) => (i < a.length ? a[i][0] : src.length), bOff = (j) => (j < b.length ? b[j][0] : hyp.length);
    const key = (t) => (keepSpacing && !t.trim() ? " " : t);
    const spans = [];
    for (const [i1, i2, j1, j2] of changedRanges(a.map(([s, e]) => key(src.slice(s, e))), b.map(([s, e]) => key(hyp.slice(s, e))))) {
      const added = hyp.slice(bOff(j1), bOff(j2)), last = spans[spans.length - 1];
      // Words changed side by side are one suggestion to accept or reject.
      if (last && !src.slice(aOff(last[1]), aOff(i1)).trim()) {
        last[2] += src.slice(aOff(last[1]), aOff(i1)) + added;
        last[1] = i2;
      } else spans.push([i1, i2, added]);
    }
    const edits = [];
    for (const [i1, i2, added] of spans) {
      let start = aOff(i1), end = aOff(i2), replacement = added;
      if (start === end && a.length) { // a pure insertion: widen it over the neighboring word, so it can be underlined
        const blank = (i) => !src.slice(aOff(i), aOff(i + 1)).trim();
        const left = i1 - 1 - (i1 > 0 && blank(i1 - 1) ? 1 : 0);
        if (left >= 0) {
          replacement = src.slice(aOff(left), start) + replacement;
          start = aOff(left);
        } else {
          const right = i2 + (i2 + 1 < a.length && blank(i2) ? 1 : 0);
          replacement += src.slice(start, aOff(right + 1));
          end = aOff(right + 1);
        }
      }
      const last = edits[edits.length - 1];
      if (last && start < last.end) { // widened over the word the edit before was widened over (both copy it): one edit
        edits.pop();
        replacement = last.replacement + replacement.slice(last.end - start);
        start = last.start;
      }
      edits.push({ start, end, replacement, reason: reason(src.slice(start, end), replacement) });
    }
    return edits;
  }

  // As in nitpicky_model/provenance.py, desktop/engine/src/provenance.rs: which rule made a suggestion. A Trace follows a text
  // through a chain of steps and keeps, for each region some step changed, the rule of the first step that changed it (`marks`: [start, end, rule]
  // in the current text); a later step that touches a marked region joins it. A change no step claims is the grammar model's.
  const DEFAULT_RULE = "grammar-model";
  // [a, b, c, d]: src[a:b] became hyp[c:d] (whitespace exact, changes side by side one group, nothing widened)
  function diffGroups(src, hyp) {
    const tokens = (text) => [...text.matchAll(TOKEN)].map((m) => [m.index, m.index + m[0].length]);
    const a = tokens(src), b = tokens(hyp);
    const aOff = (i) => (i < a.length ? a[i][0] : src.length), bOff = (j) => (j < b.length ? b[j][0] : hyp.length);
    const out = [];
    for (const [i1, i2, j1, j2] of changedRanges(a.map(([s, e]) => src.slice(s, e)), b.map(([s, e]) => hyp.slice(s, e)))) {
      const g = [aOff(i1), aOff(i2), bOff(j1), bOff(j2)], last = out[out.length - 1];
      if (last && last[1] === g[0]) { last[1] = g[1]; last[3] = g[3]; } else out.push(g);
    }
    return out;
  }
  class Trace {
    constructor(text) { this.src = this.text = text; this.marks = []; }
    #move(next, groups) {  // groups: [[[a, b, c, d], rule]] taking this.text to `next`; marks and groups that touch become one mark
      const items = [...this.marks.map(([s, e, rule]) => [s, e, rule, null]), ...groups.map(([g, rule]) => [g[0], g[1], rule, g])].sort((x, y) => x[0] - y[0] || x[1] - y[1]);
      const clusters = [];
      for (const it of items) {
        const last = clusters[clusters.length - 1];
        if (last && it[0] <= last[1]) { last[1] = Math.max(last[1], it[1]); last[2].push(it); } else clusters.push([it[0], it[1], [it]]);
      }
      let delta = 0;
      this.marks = clusters.map(([a, b, members]) => {
        const grown = members.reduce((n, m) => n + (m[3] ? (m[3][3] - m[3][2]) - (m[3][1] - m[3][0]) : 0), 0);
        const mark = [a + delta, b + delta + grown, (members.find((m) => !m[3]) || members[0])[2]];
        delta += grown;
        return mark;
      });
      this.text = next;
    }
    step(next, rule) { if (next !== this.text) this.#move(next, diffGroups(this.text, next).map((g) => [g, rule || DEFAULT_RULE])); }
    // edits {start, end, replacement, rule} on the current text, applied together
    edits(tagged) {
      let out = "", at = 0, delta = 0;
      const groups = [];
      for (const e of [...tagged].sort((x, y) => x.start - y.start)) {
        out += this.text.slice(at, e.start) + e.replacement;
        const c = e.start + delta;
        groups.push([[e.start, e.end, c, c + e.replacement.length], e.rule || DEFAULT_RULE]);
        delta += e.replacement.length - (e.end - e.start);
        at = e.end;
      }
      this.#move(out + this.text.slice(at), groups);
    }
    // [[start, end, rule]]: each change from the first text to the current one, with its rule
    owners() {
      return diffGroups(this.src, this.text).map(([a, b, c, d]) => {
        const at = (near) => this.marks.find(([s, e]) => s <= d + near && c <= e + near);
        // a word the table took away beside another fix ("reevrt back" -> "revert back" -> "revert"): one change, the table's
        const gone = this.marks.find(([s, e, rule]) => rule === "phrases" && s === e && c <= s && s <= d + 1);
        return [a, b, (gone || at(0) || at(Number(c === d)) || [0, 0, DEFAULT_RULE])[2]];  // a word that goes leaves a space, which may be on the mark's other side
      });
    }
  }
  const NULL_TRACE = { step() {}, edits() {} };
  // The rule of the first owner inside [start, end] (else of the first it overlaps: a word that goes takes the space before it or the one after): how a
  // suggestion (a widened diff of the same texts) finds its rule.
  const ruleOf = (owners, start, end) => ((owners || []).find(([a, b]) => start <= a && b <= end) || (owners || []).find(([a, b]) => start < b && a < end))?.[2] || DEFAULT_RULE;

  function distance(a, b) {
    let row = b.map((_, j) => j + 1);
    a.forEach((word, i) => {
      let diagonal = i, left = i + 1;
      row = row.map((up, j) => {
        left = Math.min(up + 1, left + 1, diagonal + (word === b[j] ? 0 : 1));
        diagonal = up;
        return left;
      });
    });
    return b.length ? row[b.length - 1] : a.length;
  }

  const countMatches = (pattern, text) => {
    const counts = new Map();
    for (const m of text.matchAll(pattern)) counts.set(m[0].toLowerCase(), (counts.get(m[0].toLowerCase()) || 0) + 1);
    return counts;
  };
  const addsTell = (old, next) => {
    const before = countMatches(TELLS, old);
    // "crutial" -> "crucial", "faciliate" -> "facilitate": the writer's own word, spelled right
    const respelled = (tell) => (old.match(WORD) || []).some((w) => similarity(w.toLowerCase(), tell) >= RESPELLED_TELL);
    return [...countMatches(TELLS, next)].some(([word, n]) => n > (before.get(word) || 0) && !respelled(word));
  };
  const lessOf = (pattern, old, next) => (next.match(pattern) || []).length < (old.match(pattern) || []).length;
  // A contraction that is really a misspelled sound-alike ("bring you're umbrella"): fixing it isn't formalizing.
  const SOUND_ALIKE = { "you're": ["your"], "they're": ["their", "there"], "we're": ["were"] };
  const AGREE = { "doesn't": "don't", "aren't": "isn't", "weren't": "wasn't", "haven't": "hasn't" };  // a negative's two agreement forms count as one
  const formalizes = (old, next) => {
    if (lessOf(CASUAL, old, next)) return true;
    if ((old.match(WORD) || []).includes("ok") && (next.match(WORD) || []).includes("OK")) return true;  // the writer's spelling of it
    // the other form of an agreement pair keeps the contraction ("don't" -> "doesn't"); "don't" -> "didn't" still goes
    const norm = (c) => { const w = c.toLowerCase().replace(/’/g, "'"); return AGREE[w] || w; };
    const gone = (old.match(CONTRACTION) || []).map(norm);
    for (const c of (next.match(CONTRACTION) || []).map(norm)) {
      const at = gone.indexOf(c);
      if (at >= 0) gone.splice(at, 1);
    }
    const words = (next.match(WORD) || []).map((w) => w.toLowerCase());
    return gone.some((c) => !(SOUND_ALIKE[c] || []).some((s) => words.includes(s)));
  };

  // True if an edit brings in or takes away a word of its own, which is rewording the writer rather than fixing them.
  const swapsWords = (old, next) => {
    // A compound's hyphen joins the same words, so "pet friendly" to "pet-friendly" isn't a new word.
    const a = old.toLowerCase().replace(/-/g, " ").match(WORD) || [], b = next.toLowerCase().replace(/-/g, " ").match(WORD) || [];
    const gone = a.filter((w) => !b.includes(w)), added = b.filter((w) => !a.includes(w));
    const alone = (list, others) => list.some((w) => !GRAMMAR_WORDS.has(w) && !others.some((o) => similarity(w, o) >= SAME_WORD || [...w].sort().join("") === [...o].sort().join("")));
    return alone(gone, added) || alone(added, gone);
  };

  // The meaning guard (edits.py keeps_meaning): a fix may not add or drop a negation.
  const wordSet = (s) => new Set(s.split(" "));
  const NEGATIONS = wordSet("not no never nobody nothing nowhere none nor neither cannot no-one noone dont doesnt didnt isnt arent wasnt werent cant wont couldnt " +
    "wouldnt shouldnt hasnt havent hadnt mustnt neednt aint dosent dosnt doesent didint dident havnt arnt wernt dnt nt");
  // The words n't makes negative ("can't" is ca + n't): a word that only ends in n't, as "mean't", is a misspelling, not a negation.
  const NT_STEMS = wordSet("do does did is are was were has have had ca wo could would should must might need ai sha may dare ought");
  // Verbs n't attaches to: a gone one is no respelling of the negative ("does" -> "doesn't" adds a negation).
  const VERBS = wordSet("do does did don't doesn't didn't dont doesnt didnt will would can could shall should may might must won't wouldn't can't couldn't " +
    "shouldn't mustn't cannot to not never am is are was were be been being have has had having");
  const lower = (w) => w.toLowerCase().replace(/’/g, "'");
  // Misspelled negatives (edits.py NEGATIVE_SLIPS, APOSTROPHE_SLIPS): the letters people type -> the word they mean; rules-new.js fixes them, the guard counts them.
  const slipMap = (o) => new Map(Object.entries(o).flatMap(([fix, slips]) => slips.split(" ").map((s) => [s, fix])));
  const NEGATIVE_SLIPS = slipMap({
    "doesn't": "doenst doent donest donst doesnnt doesntt doestn deosnt", "don't": "dontt donnt dotn dnot", "didn't": "didnnt ddint dindt didtn dinnt",
    "isn't": "isint isnnt isntt", "wasn't": "wasent wasnnt wansnt wasntt", "wouldn't": "woudnt woudlnt wouldent woulnt woulndt wouldnnt wudnt wuldnt wouldt woudent",
    "couldn't": "coudnt coudlnt couldent coulnt coulndt couldnnt cudnt culdnt couldt coudent", "shouldn't": "shoudnt shoudlnt shouldent shoulnt shoulndt shouldnnt shudnt shuldnt shouldt shoudent", "haven't": "havennt havet",
    "hasn't": "hasent hasnnt", "aren't": "arennt", "can't": "cannt", "cannot": "canot cannnot cannont cannott", "do not": "donot donnot",
    "does not": "doesnot dosenot", "did not": "didnot", "is not": "isnot", "are not": "arenot", "was not": "wasnot", "were not": "werenot", "could not": "couldnot",
    "would not": "wouldnot", "should not": "shouldnot", "must not": "mustnot", "has not": "hasnot", "have not": "havenot", "had not": "hadnot" });
  const APOSTROPHE_SLIPS = new Map([...slipMap({
    "isn't": "inst", "didn't": "dint didint dident", "can't": "cantt", "won't": "wontt", "doesn't": "dosent dosnt doesent", "haven't": "havnt", "aren't": "arnt",
    "weren't": "wernt", "don't": "dnt" }), ...[...NT_STEMS].map((s) => [`${s}nt`, `${s}n't`])]);
  // "did'nt", "dont'" -> "didn't", "don't"; "doens't" -> "doesn't"; "didnot" -> "did not"; null if `word` is no misspelled negative
  const misspelledNegative = (word) => {
    const w = lower(word), letters = w.replace(/'/g, "");
    if (!w.includes("'")) return NEGATIVE_SLIPS.get(w) ?? null;
    const fix = NEGATIVE_SLIPS.get(letters) ?? APOSTROPHE_SLIPS.get(letters);
    return !fix || w.replace(/^'+|'+$/g, "") === fix || w.startsWith("'") ? null : fix;
  };
  const negations = (text) => (text.match(WORD) || []).map(lower).filter((w) => NEGATIONS.has(w) || (w.endsWith("n't") && NT_STEMS.has(w.slice(0, -3))) || misspelledNegative(w)).length;
  // How many of the negations b adds respell a word of a that is no verb on its own ("dotn" -> "don't", "wasent" -> "wasn't"): a negative
  // contraction whose letters are all in the gone words ("shoul dn't" too). "does" -> "doesn't" is no respelling: the gone word is a verb that n't makes negative.
  const respelledNegatives = (a, b) => {
    const gone = a.filter((w) => !b.includes(w)), letters = gone.filter((w) => !VERBS.has(w)).join("");
    return b.filter((w) => !a.includes(w) && negations(w) && (w.endsWith("n't") || w === "cannot" ? [...w].every((c) => c === "'" || letters.includes(c)) : gone.some((x) => nearNegative(x, w)))).length;
  };
  // "nobdy" is a slip of "nobody", "nevr" of "never", "nto" of "not": the same n, one letter off (two swapped count as one). Not "ever", nor "now" -> "no".
  const nearNegative = (x, word) => x[0] === "n" && word[0] === "n" && ([...x].sort().join("") === [...word].sort().join("") ||
    (x.length >= 4 && word.length >= 4 && distance([...x], [...word]) === 1));
  // No negation added or taken away. Kept: a respelled negative ("dosent" -> "doesn't"), an edit that only moves spaces or marks ("nolonger" ->
  // "no longer"), no -> know, "than never before" -> "than ever before", and a repeated negation word that goes ("no severe no consequences").
  const STAY = wordSet("stay stays stayed staying");
  function keepsMeaning(src, start, old, next) {
    const letters = (t) => t.replace(/[^\p{L}\p{N}]/gu, "").toLowerCase();
    if (letters(old) === letters(next)) return true;
    const a = (old.match(WORD) || []).map(lower), b = (next.match(WORD) || []).map(lower);
    const before = (src.slice(0, start).match(WORD) || []).map(lower);
    // "stayed late" -> "stayed up late" says something else (other particles are fixes: "pick me from" -> "pick me up from")
    if (b.includes("up") && !a.includes("up") && [...before.slice(-3), ...b.slice(0, b.indexOf("up"))].slice(-3).some((w) => STAY.has(w))) return false;
    const count = (list, w) => list.filter((x) => x === w).length;
    const lost = negations(old) - negations(next);
    return !lost || (lost < 0 && -lost === respelledNegatives(a, b)) || (a.includes("no") && b.includes("know") && lost === count(a, "no") - count(b, "no")) ||
      (lost === 1 && a.includes("never") && b.includes("ever") && [...before, ...a.slice(0, a.indexOf("never"))].at(-1) === "than") ||
      (lost === 1 && a.includes("nothing") && b.includes("anything") && [...before, ...a].slice(-5, -1).some((w) => negations(w))) ||  // "didn't do nothing" -> "didn't do anything"
      (lost > 0 && !b.length && a.every((w) => !negations(w) || before.slice(-3).includes(w)));
  }

  // Does an edit move a verb to another tense? No fix may. A copy of tense.py's moves_tense with timed=True; desktop/engine/src/tense.rs
  // is the other one. "p" is present, "d" past.
  const tense = (() => {
    const BE = wordSet("am is are was were be been being");
    const FINITE = new Map(Object.entries({ am: "be p", is: "be p", are: "be p", was: "be d", were: "be d", have: "have p", has: "have p", had: "have d", do: "do p", does: "do p", did: "do d",
      will: "will p", would: "will d", can: "can p", could: "can d", shall: "shall p", should: "shall d", may: "may p", might: "may d" }).map(([w, f]) => [w, f.split(" ")]));
    const FUTURE = wordSet("will shall would");
    const FORM_BEFORE = new Set([...BE, ...wordSet("do does did will would can could shall should may might must cannot to not never have has had having dont doesnt didnt")]);
    const ADVERBS = wordSet("not never now then totally finally also just already ever always often still only even usually sometimes");
    const SUBJECTS = wordSet("i you he she it we they there"), ADJECTIVE_BEFORE = wordSet("the a an my your his its our their");
    const MODALS = wordSet("will would can could shall should may might must");
    const BARE_BEFORE = wordSet("help helps helped helping let lets letting make makes made making"), NOT_PAST = wordSet("hundred sacred naked"), JOINS = wordSet("and but so then or");
    const WISHES = wordSet("want wants need needs hope hopes wish wishes"); // still true after a past verb: "I received the wrong size and want to exchange it"
    const PAST_TIME = /\b(?:yesterday|ago|last\s+(?:night|week|weekend|month|year|summer|winter|spring|autumn|fall|time|monday|tuesday|wednesday|thursday|friday|saturday|sunday)|in\s+the\s+past|ancient|(?:at|during)\s+th(?:at|ose)\s+times?|back\s+then|in\s+those\s+days)\b/i;
    const PRESENT_TIME = /\b(?:tomorrow|next|nowadays|currently)\b/i;
    const third = (base) => /(?:^|[^aeiou])y$/.test(base) ? `${base.slice(0, -1)}ies` : base + (/(?:s|sh|ch|x|z|o)$/.test(base) ? "es" : "s");
    // word -> the [verb, tense] pairs it can be; built on first use, since the irregular verbs are rules-new.js's
    let table = null;
    const verbs = () => {
      if (table) return table;
      const forms = new Map([...FINITE].map(([w, f]) => [w, [f]])), participles = new Set();
      for (const [base, past, participle] of globalThis.NitpickyRulesNew.irregulars().verbs) {
        participles.add(participle);
        if (past === base || base === "be") continue;
        for (const [w, t] of [[base, "p"], [third(base), "p"], [past, "d"]]) {
          if (!forms.has(w)) forms.set(w, []);
          if (!forms.get(w).some(([v, u]) => v === base && u === t)) forms.get(w).push([base, t]);
        }
      }
      return (table = { forms, participles });
    };
    const forms = (w) => verbs().forms.get(w) || [];
    // a is a present form (base or third person) and b its regular -ed past
    const regularPair = (a, b) => {
      if (!b.endsWith("ed") || b.length < 4 || (forms(a).length && forms(a).every(([, t]) => t === "d"))) return false;
      const stems = [b.slice(0, -2), b.slice(0, -1), ...(b.at(-3) === b.at(-4) ? [b.slice(0, -3)] : []), ...(b.endsWith("ied") ? [`${b.slice(0, -3)}y`] : [])];
      return stems.some((s) => s.length > 1 && (a === s || a === third(s)));
    };
    // The tense o -> n moves a verb to when that is all it changes (is -> was, go -> went, walk -> walked), else null
    const shiftOf = (o, n) => {
      if (o === n) return null;
      for (const [verb, t] of forms(n)) if (forms(o).some(([v, u]) => v === verb && u !== t)) return t;
      return regularPair(o, n) ? "d" : regularPair(n, o) ? "p" : null;
    };
    // Lower-case words, contractions opened: "doesn't" -> does not, "it's" -> it is, "they'd" -> they would
    const ENDS = { re: "are", ve: "have", ll: "will", m: "am" }, NT = { ca: "can", wo: "will", sha: "shall" }, IS_AFTER = wordSet("that what who here where");
    const opened = (text) => {
      const raw = text.toLowerCase().replace(/’/g, "'").match(/[\p{L}\p{N}]+(?:'[\p{L}\p{N}]+)*/gu) || [];
      return raw.flatMap((w, i) => {
        const cut = w.indexOf("'"), stem = cut < 0 ? w : w.slice(0, cut), end = cut < 0 ? "" : w.slice(cut + 1), following = raw[i + 1] || "";
        if (w.endsWith("n't")) return [NT[w.slice(0, -3)] || w.slice(0, -3), "not"];
        if (Object.hasOwn(ENDS, end)) return [stem, ENDS[end]];
        if (end === "s" && (SUBJECTS.has(stem) || IS_AFTER.has(stem))) return [stem, following === "been" || following === "got" ? "has" : "is"];
        if (end === "d" && SUBJECTS.has(stem)) return [stem, verbs().participles.has(following) || following === "better" ? "had" : "would"];
        return [w];
      });
    };
    const plain = (ctx) => ctx.filter((w) => !ADVERBS.has(w) && !w.endsWith("ly"));
    // The verb after the words ctx is a form they ask for (or an adjective), so it says no tense of its own
    const isForm = (ctx, after, shift) => {
      const back = plain(ctx).slice(-2), last = back.at(-1) ?? "", prev = ctx.at(-1) ?? "";
      return FORM_BEFORE.has(prev) || FORM_BEFORE.has(last) || (SUBJECTS.has(last) && back.length > 1 && back[0] !== "to" && FORM_BEFORE.has(back[0])) ||
        ADJECTIVE_BEFORE.has(prev) || prev.endsWith("'s") || (shift === "p" && ctx.slice(-2).some((w) => BARE_BEFORE.has(w))) || (shift !== "p" && after[0] === "by");
    };
    const isPast = (w) => forms(w).some(([, t]) => t === "d") || ([...w].length > 4 && w.endsWith("ed") && !w.endsWith("eed") && !NOT_PAST.has(w));
    // "", "p", "d" or "dp": the tenses the finite verbs among `list` are in, as far as their form says it
    const tenses = (before, list, after) => {
      const out = new Set();
      list.forEach((w, i) => {
        if (isForm([...before, ...list.slice(0, i)], [...list.slice(i + 1), ...after])) return;
        if (forms(w).length) for (const [, t] of forms(w)) out.add(t);
        else if (isPast(w)) out.add("d");
      });
      return [...out].sort().join("");
    };
    // How many have/has + participle
    const perfects = (list) => list.filter((w, i) => {
      if (w !== "have" && w !== "has") return false;
      const next = list.slice(i + 1, i + 5).find((x) => !ADVERBS.has(x) && !SUBJECTS.has(x) && !x.endsWith("ly"));
      return next !== undefined && (verbs().participles.has(next) || next === "been" || ([...next].length > 4 && next.endsWith("ed")));
    }).length;
    const count = (list, w) => list.filter((x) => x === w).length;
    const minus = (a, b) => [...new Set(a)].flatMap((w) => Array(Math.max(0, count(a, w) - count(b, w))).fill(w));
    // The "have" that b adds stands after a modal which already had "of" (a misheard have) or a past form after it: "could of asked", "could asked"
    const heardHave = (before, a, b, after) => {
      const at = b.indexOf("have"), had = plain([...a.slice(at), ...after])[0];
      return at >= 0 && MODALS.has(plain([...before, ...a.slice(0, at)]).at(-1)) && had !== undefined && (had === "of" || isPast(had));
    };
    // The verb o is joined to another one ("survived and grow") and every other verb of the sentence is in the tense it moves to. Never be, have, do or a
    // modal ("We stayed, but the walls are thin").
    const joined = (o, n, shift, before, after) => !FINITE.has(o) && !WISHES.has(o) && !FINITE.has(n) && plain(before).slice(-3).some((w) => JOINS.has(w)) &&
      [...new Set(tenses([], before, []) + tenses([...before, o], after, []))].join("") === shift;
    return { BE, FUTURE, PAST_TIME, PRESENT_TIME, forms, shiftOf, opened, isForm, isPast, tenses, perfects, minus, heardHave, joined };
  })();

  // src[start..end] -> next moves a verb between present, past, future and present perfect. A change to the tense that the sentence itself asks for, by a
  // time word ("I go there yesterday") or a verb it is joined to ("She got up and look around"), is let through.
  function movesTense(src, start, end, next) {
    const old = src.slice(start, end), letters = (t) => t.replace(/[^\p{L}\p{N}]/gu, "").toLowerCase();
    if (letters(old) === letters(next)) return false;
    const T = tense, a = T.opened(old), b = T.opened(next), before = T.opened(src.slice(0, start)), after = T.opened(src.slice(end));
    const gone = T.minus(a, b), added = T.minus(b, a);
    for (const o of gone) for (const n of added) {
      const shift = T.shiftOf(o, n);
      if (!shift) continue;
      const i = a.indexOf(o), j = b.indexOf(n), left = [...before, ...a.slice(0, i)], right = [...a.slice(i + 1), ...after];
      if (T.isForm(left, right, shift) || T.isForm([...before, ...b.slice(0, j)], [...b.slice(j + 1), ...after], shift)) continue;
      if ((o === "use" || o === "suppose") && right[0] === "to") continue;
      return !((shift === "d" ? T.PAST_TIME : T.PRESENT_TIME).test(src) || T.joined(o, n, shift, left, right));
    }
    // will and would come or go, unless it is only their spelling ("wil" -> "will")
    for (const [mine, others] of [[gone, added], [added, gone]]) {
      if (mine.some((w) => T.FUTURE.has(w) && !others.some((x) => T.FUTURE.has(x) || (!T.forms(x).length && similarity(w, x) >= 0.75)))) return true;
    }
    const haves = (list) => list.filter((w) => w === "have" || w === "has").length, whole = (m) => T.perfects([...before, ...m, ...after]);
    const have = haves(b) - haves(a), perfect = whole(b) - whole(a);
    if (have < 0 && perfect < 0) return true;
    const spelled = added.some((w) => (w === "have" || w === "has") && gone.some((x) => !T.forms(x).length && similarity(w, x) >= 0.75));  // "hvae" -> "have"
    if (have > 0 && perfect > 0 && !spelled && !T.heardHave(before, a, b, after) && (T.tenses(before, a, after) || (added.length === 1 && T.isPast([...b.slice(b.indexOf(added[0]) + 1), ...after][0] ?? "")))) return true;
    if ([...gone, ...added].every((w) => T.BE.has(w))) return false;  // a be that comes or goes: "It called football" -> "is called"
    return ["d,p", "p,d"].includes(`${T.tenses(before, a, after)},${T.tenses(before, b, after)}`);
  }

  // Counted as spanEdits' keepSpacing sees it: a run of whitespace is one space, so a tab-separated row's tabs aren't changes.
  // Rule toggles (rules.js): R is the writer's override map, none = as shipped. Each voice filter has its own rule.
  const on = (R, id) => globalThis.NitpickyRules.on(R, id);
  const changesTooMuch = (src, hyp, R) => {
    if (!on(R, "change-limit")) return false;  // rule "change-limit"
    const srcChars = Array.from(src.replace(/\s+/g, " "));
    return distance(srcChars, Array.from(hyp.trim().replace(/\s+/g, " "))) > Math.max(MIN_ALLOWED, MAX_SHARE * srcChars.length);
  };

  const TABLE_RULES = ["phrases", "name-capitals", "contractions-missing-apostrophe", "overreg", "dup"], RESPELLS = ["spelling", "dialect", "overreg", "phrases"];  // rules-new.js's closed tables of fixes: no word of them is the model's own idea

  // Span edits that pass the voice filters. An output that changes too much is dropped entirely.
  // Each carries `rule`, the rules.json id of the layer that made it: `owners` is Trace.owners() of the steps from src to hyp (none: the grammar model's).
  function suggestions(src, hyp, R, owners) {
    const out = hyp.trim(), tooMuch = changesTooMuch(src, out, R);
    if (tooMuch && !(owners || []).some((o) => o[2] === "phrases")) return [];  // only the table's own fixes stand ("explain me this")
    // the spelling layer's "diningroom" -> "dining room" swaps nothing
    const runApart = (old, e) => ["spelling", "spell-first"].includes(e.rule) && e.replacement.replaceAll(" ", "").toLowerCase() === old.toLowerCase();
    const ruled = (e) => ({ ...e, rule: ruleOf(owners, e.start, e.end) });
    const passes = (e) => {
      if ((tooMuch && e.rule !== "phrases") || globalThis.NitpickyRulesNew?.held(src, e)) return false;
      const old = src.slice(e.start, e.end);
      // A respelling ("That;s" -> "That's", "shoul dn't" -> "shouldn't") passes the formalizing and word-swap filters
      // rules "ai-words", "formal-tone", "word-swaps"
      // the meaning guard holds every edit, whatever the switches (a meaning change is never the writer's style); the spelling layer's respelling of
      // a word that isn't one is no tense
      return !(on(R, "ai-words") && addsTell(old, e.replacement)) && (TABLE_RULES.includes(e.rule) || globalThis.NitpickyRulesNew?.respelled(old, e.replacement, R)
        || (!(on(R, "formal-tone") && formalizes(old, e.replacement)) && !(on(R, "word-swaps") && swapsWords(old, e.replacement) && !runApart(old, e))))
        && (e.rule === "phrases" || keepsMeaning(src, e.start, old, e.replacement))  // the table's "duznt" is "doesn't"
        && (RESPELLS.includes(e.rule) || !movesTense(src, e.start, e.end, e.replacement));
    };
    // side-by-side fixes that don't pass together are judged one by one: one risky word doesn't cost the typos beside it their fixes
    return joined(src, joined(src, spanEdits(src, out, true).map(ruled), moved).flatMap((e) => passes(e) ? [e] : wordByWord(src, e).map(ruled).filter(passes)), swapped);
  }

  // A word the table moved ("explain me this" -> "explain this to me") is one fix, not one half that takes it away and one that puts it back.
  function moved(src, last, e) {
    const has = (x, words) => ` ${x.replacement.toLowerCase()} `.includes(` ${words.toLowerCase()} `);
    const gone = (x) => !x.replacement.trim() && x.end > x.start ? src.slice(x.start, x.end).trim() : null;
    return last.rule === "phrases" && e.rule === "phrases" && ((gone(e) !== null && has(last, gone(e))) || (gone(last) !== null && has(e, gone(last))));
  }
  // So are two words that changed places ("Me and Priya" -> "Priya and I", "where is he" -> "where he is"): either half alone says one of them twice.
  const SUBJECT = new Map([["me", "i"], ["him", "he"], ["her", "she"], ["us", "we"], ["them", "they"]]);
  function swapped(src, last, e) {
    const spaced = (text) => text.toLowerCase().split(/\s+/).filter(Boolean), named = (text) => spaced(text).map((w) => SUBJECT.get(w) ?? w);
    const old = (x) => named(src.slice(x.start, x.end));
    const crossed = (a, b) => named(a.replacement).some((w) => old(b).includes(w) && !named(b.replacement).includes(w) && !old(a).includes(w));
    return last.rule !== "soundalike" && e.rule !== "soundalike" && spaced(src.slice(last.end, e.start)).length <= 2 && (crossed(last, e) || crossed(e, last));
  }
  // `edits` with each one that is `together` with the one before it made one edit.
  const joined = (src, edits, together) => edits.reduce((list, e) => {
    const last = list.at(-1);
    if (!last || !together(src, last, e)) return [...list, e];
    let replacement = last.replacement + src.slice(last.end, e.start) + e.replacement, end = e.end;
    if (replacement.endsWith(" ") && src[end - 1] === " ") { replacement = replacement.slice(0, -1); end--; }
    return [...list.slice(0, -1), { ...last, end, replacement, reason: reason(src.slice(last.start, end), replacement) }];
  }, []);

  // An edit of several words into as many, as one edit per changed word; none if it isn't one.
  // The words of an edit beside their replacements ("recieves everyday" -> "receives every day": a word may split in two, or two may join); none if they don't pair up.
  function paired(a, b) {
    const joins = (two, one) => two.length === 2 && lower(two.join("")) === lower(one);
    const out = [];
    let i = 0, j = 0;
    while (i < a.length && j < b.length) {
      const [m, n] = joins(b.slice(j, j + 2), a[i]) ? [1, 2] : joins(a.slice(i, i + 2), b[j]) ? [2, 1] : [1, 1];
      out.push([a.slice(i, i + m).join(" "), b.slice(j, j + n).join(" ")]);
      i += m;
      j += n;
    }
    return i === a.length && j === b.length ? out : [];
  }

  function wordByWord(src, e) {
    const a = src.slice(e.start, e.end).split(" "), b = e.replacement.split(" ");
    if (a.length < 2 || [...a, ...b].includes("") || a.some((w) => lower(w) === "dn't")) return [];  // "shoul dn't" is one word
    let at = e.start;
    return paired(a, b).flatMap(([x, y]) => {
      const start = at;
      at += x.length + 1;
      return x === y ? [] : [{ ...e, start, end: at - 1, replacement: y, reason: reason(x, y) }];
    });
  }

  // `old`: the text the fix replaces. Two words people mix up get a line on what the right one is for.
  const plain = (s) => s.toLowerCase().replaceAll("’", "'");
  const mixedUp = (old, next) => plain(old) === plain(next) ? undefined : globalThis.NITPICKY_MIXED_UP.find((group) => Object.hasOwn(group, plain(old)) && Object.hasOwn(group, plain(next)))?.[plain(next)];
  const REASONS = new Map(globalThis.NITPICKY_REASONS);
  const INFLECTED = new Set(["s", "es", "ed", "d", "ing", "ies", "ied", "ly", "er", "est"]), STEM_END = new Set(["", "e", "y"]);
  // a and b are forms of one word: the same verb ("go", "went"), or one stem with an ending ("city", "cities").
  function sameWord(a, b) {
    if (tense.forms(a).some(([v]) => tense.forms(b).some(([u]) => u === v))) return true;
    const x = Array.from(a), y = Array.from(b);
    let k = 0;
    while (k < x.length && x[k] === y[k]) k++;
    const [p, q] = [x.slice(k).join(""), y.slice(k).join("")], ending = (r) => INFLECTED.has(r) || (r[0] === x[k - 1] && INFLECTED.has(r.slice(1))), fits = (r) => ending(r) || STEM_END.has(r);  // "preferred" doubles its r
    return k >= 3 && fits(p) && fits(q) && (ending(p) || ending(q));
  }
  // The REASONS key for the fix src[start..end] -> next, or undefined for the plain sentence of its short reason. It says only what the fix itself and
  // the dictionary show: the rule's name alone isn't proof (rule "real-words" also mends "totaly", which is no word). unknown: words the dictionary lacks.
  function explain(src, start, end, next, short, rule, unknown) {
    const o = plain(src.slice(start, end)).trim(), n = plain(next).trim(), before = src.slice(0, start), after = src.slice(end);
    const count = (s, re) => (s.match(re) || []).length, more = (re) => count(n, re) - count(o, re);
    if (rule === "spelling-dialect") return "dialect";
    if (rule === "oxford-comma" || rule === "no-oxford-comma") return rule === "oxford-comma" ? "oxford" : "nooxford";
    if (!n && o && (before.toLowerCase().trimEnd().split(/\s/).pop() === o || after.toLowerCase().trimStart().split(/[^\p{L}\p{N}'’]/u)[0] === o)) return "twice";
    if (rule === "title") return "title";
    if (short === "Capitalization") {
      const caps = (s) => count(s, /\p{Lu}/gu), old = src.slice(start, end).trim(), now = next.trim();
      if (caps(now) < caps(old)) return "lower";
      if (now === "I") return "i";
      return /^\p{Lu}/u.test(now) && !/^\p{Lu}/u.test(old) && /(?:^|[.!?\n]["'”’)\]]*\s*)$/.test(before) ? "start" : "name";
    }
    if (short === "Punctuation") {
      const without = (s, re) => s.replace(re, "");
      if (more(/'/g) < 0) return "noapostrophe";
      if (more(/'/g) > 0) return rule === "possessive" ? "owns" : /(?:n't|'(?:ll|re|ve|m|d))$/.test(n) ? "short" : "apostrophe";
      if (more(/\.(?=\s|$)/g) > 0) return /[\p{L}\p{N}]/u.test(after) || /\.\s/.test(n) ? "split" : "stop";
      if (more(/\?/g) > 0) return "question";
      if (without(o, /[,\s]/g) !== without(n, /[,\s]/g)) return undefined;
      return more(/,/g) > 0 ? "comma" : more(/,/g) < 0 ? "nocomma" : /\s/.test(next) && !/\s/.test(src.slice(start, end)) ? "space" : undefined;
    }
    if (short !== "Spelling or word form" && short !== "Word choice") return undefined;
    const one = (s) => /^[\p{L}\p{M}']+$/u.test(s);
    if (without(o) === without(n)) return words(n).length > words(o).length ? "apart" : "together";
    if (!one(o)) return undefined;
    if (unknown?.has(o)) return "unknown";
    if (one(n) && sameWord(o, n)) return "form";
    return rule === "soundalike" ? "sounds" : rule === "real-words" ? "real" : undefined;
  }
  const without = (s) => s.replace(/[^\p{L}\p{N}_]/gu, "");
  // The fix `e` with what the card says and its type; `at`: where it is in `src` (the sentence, or the merged text for the text stage's).
  const describe = (src, at, next, short, rule, unknown) => ({ reason: mixedUp(src.slice(at.start, at.end), next) || REASONS.get(explain(src, at.start, at.end, next, short, rule, unknown)) || DESCRIPTIONS[short][0], type: DESCRIPTIONS[short][1] });

  // Run-on flags from the grammar tagger (grammar-engine.js): `flagged` is its output with the suggested breaks filled in. Each
  // break not already among the fixes becomes an optional clarity suggestion (dotted underline), never applied by itself.
  const RUNON_REASON = "This sentence runs long. A break could go here.";
  const MAYBE_REASON = "Nitpicky isn't sure about this one. Read it before you accept.";
  const HELD_REASON = "This may be on purpose (dialogue or dialect). Change it only if it isn't.";
  function flagSuggestions(src, fixes, flagged, R) {
    const same = (a, b) => a.start === b.start && a.end === b.end && a.replacement === b.replacement;
    return suggestions(src, flagged, R).filter((e) => !fixes.some((f) => same(e, f) || (e.start < f.end && f.start < e.end)))
      .map((e) => {
        const before = /^[.,?]/.test(e.replacement) && src.slice(0, e.start).match(/(\S+)(\s*)$/);  // "and -> . And" reads as "home and -> home. And"
        return before ? { ...e, start: e.start - before[0].length, replacement: before[1] + e.replacement, reason: RUNON_REASON, type: "clarity", rule: "long-sentences" }
          : { ...e, reason: RUNON_REASON, type: "clarity", rule: "long-sentences" };
      });
  }

  // --- Asking the model

  // The grammar tagger runs in the extension's offscreen page, which the worker reaches for us.
  // doc: the document's repeated words in this sentence, [[word, ever capitalized]] (the spelling layer's guard reads it).
  // caps: the document has a capital letter somewhere (hasCaps).
  // text: the whole text the sentence is in (its first TEXT_MAX characters), for the grammar model's message-level checks (a
  // message in another language is left alone); the sentence itself when absent.
  const TEXT_MAX = 15_000;  // the desktop's gate refuses a body over 64 KiB
  // extra: { rules, afterStop, memory }: the writer's rule overrides (only the ones that differ from the defaults go out), whether the sentence
  // follows a stop in its text (rule "capitals"), and the memory a sentence's answer depends on (memory.js `wire`: the dictionary and the dialect).
  async function complete(sentence, doc = [], caps = true, text = undefined, extra = {}) {
    if (!globalThis.chrome?.runtime?.id) throw new Error("no extension, so no grammar model");
    const rules = globalThis.NitpickyRules.normalize(extra.rules);
    const reply = await chrome.runtime.sendMessage({ type: "nitpicky-tag", sentence, doc, caps, text: text && text !== sentence ? text.slice(0, TEXT_MAX) : undefined, thorough: api.thorough,
      ...(Object.keys(rules).length ? { rules } : {}), ...(extra.afterStop ? { afterStop: true } : {}), ...(extra.memory ? { memory: extra.memory } : {}) });
    // again: the desktop is there but loading, busy or slow; skip: it can't take this sentence. Either way, not gone.
    if (!reply || reply.error) throw Object.assign(new Error("grammar model unavailable"), { again: !!reply?.again, skip: !!reply?.skip });
    // unknown: the sentence's words missing from the dictionary, the only ones whose repeating can change the answer
    // cut: the sentence ran past the tagger's 80 pieces, so its tail went unchecked
    return reply.flagged || reply.optional || reply.maybe || reply.unknown || reply.cut || reply.owners
      ? { content: reply.content, flagged: reply.flagged, optional: reply.optional, maybe: reply.maybe, unknown: reply.unknown, cut: reply.cut, owners: reply.owners } : reply.content;
  }

  const segmenter = new Intl.Segmenter("en", { granularity: "sentence" });

  const ABBREVIATION = /\b(?:Mr|Mrs|Ms|Dr|Prof|St|Jr|Sr|vs|e\.g|i\.e)\.[ \t]*$/;
  // A mark that opens the next word ends no sentence: "in .NET", "the .env file", "put !important after it"
  const MARK_BEFORE = /(?:^|\s)[.!?]$/, MARK_OPENS = /^(?:\p{Lu}{2}|[\p{Ll}\d])/u;
  // A period right against a capital ends a sentence too, even if the space is missing: "gone.I went".
  const MISSING_SPACE = /(?<=\p{Ll}[.!?])(?=\p{Lu})/u;
  // A piece of nothing but quote marks ("she says. \"") isn't a sentence: it is the end of the one before, on the same line.
  const LONE_QUOTES = /^["'‘’“”]+$/;

  // `breaks` are offsets where a rich editor starts a new block, which its plain text can't show.
  function sentencesOf(text, breaks = []) {
    const parts = [], cuts = [0, ...breaks, text.length];
    cuts.slice(1).forEach((end, i) => {
      const from = cuts[i], first = parts.length; // first: this block's first part, which a quote must not reach back past
      const attach = (core, at) => {
        const last = parts[parts.length - 1];
        if (!last || parts.length === first || !LONE_QUOTES.test(core) || !/^[ \t ]*$/.test(text.slice(last.start + last.text.length, at))) return false;
        last.text = text.slice(last.start, at + core.length);
        last.tooLong = last.text.length > MAX_SENTENCE_CHARS;
        return true;
      };
      const segments = [];
      for (const { segment, index } of segmenter.segment(text.slice(from, end))) {
        const last = segments[segments.length - 1];
        if (last && (ABBREVIATION.test(last.segment) || (MARK_BEFORE.test(last.segment) && MARK_OPENS.test(segment)))) last.segment += segment; // "Mr. Smith" is one sentence, not two
        else segments.push({ segment, index });
      }
      for (const { segment, index } of segments) {
        for (const line of segment.matchAll(/[^\n]+/g)) { // a line break always ends a sentence, as in a list
          let offset = from + index + line.index;
          for (const piece of line[0].split(MISSING_SPACE)) {
            const core = piece.trim();
            if (core && /\p{L}/u.test(core)) {
              parts.push({ text: core, start: offset + piece.indexOf(core), tooLong: core.length > MAX_SENTENCE_CHARS });
            } else if (core) attach(core, offset + piece.indexOf(core));
            offset += piece.length;
          }
        }
      }
    });
    return parts;
  }

  const cache = new Map();
  const unknownWords = new Set();  // the words the dictionary lacks, of every answer so far: the cards say so (explain)
  // Sentences the model wanted to change too much to suggest safely, or that were cut at its length limit (their tail unchecked).
  // Saying nothing about them would read as "fine".
  const unsafe = new Set();
  let wanted = [], running = false, offline = false, retryAt = 0, partial = false, againTimer = 0;
  // The first answer waits for the model to load (about 4 s): "Starting…" once it has taken STARTING_SHOW, so a loaded model never flashes it.
  const STARTING_SHOW = 800;
  let firstAsk = 0, answered = false;
  const starting = () => (running || wanted.length > 0) && !answered && firstAsk > 0 && Date.now() - firstAsk >= STARTING_SHOW;
  // The desktop app's 12B, while the desktop's model is the 12B: once a text's quick suggestions have settled and it has
  // rested `carefulPause`, the whole text goes to the desktop once, and its answer replaces the quick one for exactly that text.
  // Only the newest text counts: a change, or another field, drops the one asked before. Any failure keeps the quick suggestions
  // and says nothing; the worker backs off where it should.
  const CAREFUL_MAX = 20_000, CAREFUL_SHOW = 300; // ms before "Checking more carefully…" shows, so a quick "no 12B" never flashes it
  // again: the last text whose call was cancelled (by a newer one, maybe in another tab); it is asked once more, not twice
  const careful = { key: null, timer: 0, asking: 0, done: null, again: null };
  const askCareful = (text, breaks, rules, memory) => chrome.runtime.sendMessage({ type: "nitpicky-careful", text, breaks, ...(Object.keys(rules || {}).length ? { rules } : {}), ...(memory ? { memory } : {}) });
  // againPause: the worker's back-off while the desktop loads or is busy; it gives up on the desktop after about 30 s of these
  // textStage(original, merged, tier): the whole-message text stage as a promise of the merged text after it; null: through the extension.
  // Layered on the sentence suggestions by stageLayer(). tier: set while the answers came from the desktop app ("std", "thorough" or
  // "12b": the layers it runs, consolidate.py), which runs the stage with its own dictionary and models (POST /nitpicky/stage, by the
  // worker); the worker falls back to the offscreen page (text-stage.js, which has this browser's dictionary, if it has a model folder).
  // R: the writer's rule overrides; only the ones that differ from the defaults go out.
  const relayStage = async (original, merged, tier, R, memory) => {
    const reply = await chrome.runtime.sendMessage({ type: "nitpicky-text-stage", original, merged, tier, ...(Object.keys(R || {}).length ? { rules: R } : {}), ...(memory ? { memory } : {}) });
    if (typeof reply?.merged !== "string") throw new Error("no text stage");
    return { merged: reply.merged, owners: reply.owners, more: reply.more };
  };
  // deskTier: the text-stage tier of the desktop's quick answers while it answers them (NitpickyEngine below), else null.
  // shownTier: the desktop tier behind the last check's answers ("12b" for its careful answer, "own" when a model that isn't ours made them, else deskTier), so sharing names the right model.
  // ponytail: one value for the page, the last field checked; per-field if a writer accepts in one box while another is checked.
  const api = { complete, onChange: null, thorough: false, careful: false, carefulPause: 1500, againPause: 2000, askCareful, textStage: null, deskTier: null, shownTier: null, ownModel: false, quickOwn: false };

  // The words a document uses more than once (lowercase), and whether it ever capitalizes each. spell.js's WORD.
  const DOC_WORD = /[\p{L}\p{M}]+(?:'[\p{L}\p{M}]+)?/gu;
  function repeatedWords(text) {
    const count = new Map(), caps = new Set();
    for (const m of text.matchAll(DOC_WORD)) {
      const w = m[0].toLowerCase();
      count.set(w, (count.get(w) || 0) + 1);
      if (m[0] !== w) caps.add(w);
    }
    return new Map([...count].filter(([, n]) => n > 1).map(([w]) => [w, caps.has(w)]));
  }
  // A word's standing in the document: 0 once, 1 repeated, 2 repeated and capitalized somewhere (what the spelling guard reads).
  const standing = (repeats, w) => (repeats.has(w) ? (repeats.get(w) ? 2 : 1) : 0);
  // Whether a text has a capital somewhere, as easy_merge.document's capitalized words (a word
  // that isn't all lowercase); without one, no edit adds one (grammar-engine.js, with spelling.json's lower_guard).
  const lowerWord = (w) => /\p{Ll}/u.test(w) && !/[\p{Lu}\p{Lt}]/u.test(w);
  const hasCaps = (text) => [...text.matchAll(DOC_WORD)].some((m) => !lowerWord(m[0]));
  // The cache's key for a sentence's answer: the sentence, plus the rules it was made under (rulesHash, "" when every rule is as shipped, so
  // the key is the sentence itself) and whether the sentence follows a stop, where a rule reads it: "capitals", and "final-stop" for a sentence
  // that ends without a mark (UNENDED, grammar-engine.js noNewEnd's test).
  const STOP_BEFORE = /[.!?]\s+$/;
  const UNENDED = /[\p{L}\p{N}_][^\p{L}\p{N}_.?!,;:\u2026]*$/u;  // everyday_flags.STOP: the text before a sentence ends with a stop
  // What the writer told the app (memory.js) as this check reads it. `sent` is what a sentence's or a stage's request carries (the dictionary
  // and the dialect: the desktop applies them, so its answer depends on them) with its hash; `full` adds the dismissals, which only the whole-text
  // route reads. Dismissals are applied by check() on its final list and are in no sentence's key, so dismissing re-asks nothing.
  const memoryOf = (memory) => {
    const NM = globalThis.NitpickyMemory;
    if (!NM) return { M: undefined, sent: undefined, tag: "", full: undefined, fullTag: "" };
    const M = NM.normalize(memory);
    return { M, sent: NM.wire(M, { ignored: false }), tag: NM.hash(M, { ignored: false }), full: NM.wire(M), fullTag: NM.hash(M) };
  };
  const keyOf = (sentence, R, afterStop, memTag = "") => {
    const hash = globalThis.NitpickyRules.rulesHash(R), tag = hash + (memTag ? `+${memTag}` : "") + (afterStop && ((globalThis.NitpickyRules.on(R, "capitals") && /^["'(]?[a-z]/.test(sentence)) || UNENDED.test(sentence)) ? "!" : "");
    return tag ? `${tag}${sentence}` : sentence;
  };
  // A sentence's request: its text and the document's repeated words in it, in order, as [[word, ever capitalized]]; caps: the
  // document's hasCaps. R: the writer's normalized rule overrides; afterStop: the sentence follows a stop in its text.
  function request(sentence, repeats, caps = true, text = undefined, R = {}, afterStop = false, memory = memoryOf()) {
    const doc = [], seen = new Set();
    for (const m of sentence.matchAll(DOC_WORD)) {
      const w = m[0].toLowerCase();
      if (repeats.has(w) && !seen.has(w)) { seen.add(w); doc.push([w, repeats.get(w)]); }
    }
    return { sentence, doc, repeats, caps, text, R, afterStop, memory: memory.sent, key: keyOf(sentence, R, afterStop, memory.tag) };
  }
  // A cached answer still holds while each unknown word it depended on keeps its standing, and, for a sentence with no capital of
  // its own, while the document keeps having one or not.
  const fresh = (key, repeats, caps = true) => cache.has(key) && cache.get(key).deps.every(([w, s]) => standing(repeats, w) === s)
    && (cache.get(key).caps === null || cache.get(key).caps === caps);

  // One sentence's answer from the model, into the cache (the field's queue and checkNow share it).
  async function answer({ sentence, doc, repeats, caps, text, R, afterStop, memory, key }) {
    const reply = await api.complete(sentence, doc, caps, text, { rules: R, afterStop, memory }), output = typeof reply === "string" ? reply : reply.content;
    for (const w of reply.unknown || []) unknownWords.add(w);
    const found = suggestions(sentence, output, R, reply.owners).map((e) => ({ ...e, ...describe(sentence, e, e.replacement, e.reason, e.rule, unknownWords) }));
    if (reply.flagged) found.push(...flagSuggestions(sentence, found, reply.flagged, R));
    for (const e of reply.optional || []) {  // the thorough mode's held edits: offered, never applied
      if (!found.some((f) => e.start < f.end && f.start < e.end)) found.push({ ...e, reason: HELD_REASON, type: "grammar", rule: "dialect" });
    }
    const deps = (reply.unknown || []).map((w) => [w, standing(repeats, w)]);
    cache.delete(key);  // re-inserted, so a refreshed answer counts as newest
    const maybe = (reply.maybe || []).map((e) => ({ ...e, reason: MAYBE_REASON, type: "maybe", rule: "easy-model" }));
    cache.set(key, { found: found.sort((a, b) => a.start - b.start), maybe, deps, caps: hasCaps(sentence) ? null : caps });
    if (changesTooMuch(sentence, output, R) || reply.cut) unsafe.add(key); else unsafe.delete(key);
    if (cache.size > MAX_CACHED) {
      const oldest = cache.keys().next().value;
      cache.delete(oldest);
      unsafe.delete(oldest);
    }
  }

  // How many grammar edits a text gets, waited for (the rewrite card asks it of a rewrite and of its original). It asks
  // the model directly, not through the field's queue, which check() replaces on every call. Throws if the model can't be reached.
  async function checkNow(text, opts) {
    const R = globalThis.NitpickyRules.normalize(opts?.rules);
    const parts = sentencesOf(text).filter((p) => !p.tooLong);
    const joined = parts.map((p) => p.text).join(" "), repeats = repeatedWords(joined), caps = hasCaps(joined);
    let edits = 0;
    for (const p of parts) {
      const r = request(p.text, repeats, caps, joined, R, STOP_BEFORE.test(text.slice(0, p.start)));
      if (!fresh(r.key, repeats, caps)) await answer(r);
      edits += cache.get(r.key)?.found.length || 0;
    }
    return edits;
  }

  async function pump() {
    if (running || Date.now() < retryAt) return;
    running = true;
    if (!answered && !firstAsk && wanted.length) {
      firstAsk = Date.now();
      setTimeout(() => { if (starting()) api.onChange?.(); }, STARTING_SHOW + 10);
    }
    while (wanted.length) {
      const next = wanted.shift();
      if (fresh(next.key, next.repeats, next.caps)) continue;
      try {
        await answer(next);
        offline = false;
        answered = true;
      } catch (error) {
        if (error?.again) {  // still "Checking…": asked again once the worker's back-off has passed
          if (!wanted.some((w) => w.key === next.key)) wanted.unshift(next);
          clearTimeout(againTimer);
          againTimer = setTimeout(pump, api.againPause);
          break;
        }
        if (error?.skip) {  // nothing to show for it, and "Couldn't check all" says so
          cache.set(next.key, { found: [], deps: [], caps: null });
          unsafe.add(next.key);
        } else {
          // Tried again on the next check, so starting the server later just works.
          offline = true;
          retryAt = Date.now() + RETRY_MS;
          wanted = [];
        }
      }
      running = wanted.length > 0;
      api.onChange?.();
      running = true;
    }
    running = false;
  }

  function dropCareful() {
    clearTimeout(careful.timer);
    Object.assign(careful, { key: null, asking: 0, done: null });
  }

  // Asks the desktop about `key`'s text once its quick check is done. An answer for a text that has changed since is dropped.
  async function carefulCall(key, text, breaks, R, memory) {
    if (key !== careful.key) return;
    if (wanted.length || running) { careful.timer = setTimeout(() => carefulCall(key, text, breaks, R, memory), 100); return; }  // the quick ones first
    careful.asking = Date.now();
    setTimeout(() => { if (careful.key === key && careful.asking) api.onChange?.(); }, CAREFUL_SHOW);
    const reply = await Promise.resolve().then(() => api.askCareful(text, breaks, R, memory)).catch(() => null);
    if (key !== careful.key) return;
    careful.asking = 0;
    if (reply?.again && careful.again !== key) {
      careful.again = key;
      careful.key = null; // asked again at the next check
    } else {
      careful.done = reply && !reply.error && Array.isArray(reply.suggestions) ? { suggestions: reply.suggestions, partial: !!reply.partial } : {};
    }
    api.onChange?.(); // a failure too: "Checking more carefully…" may be showing
  }

  function wantCareful(text, breaks, R, memory = memoryOf()) {
    const hash = globalThis.NitpickyRules.rulesHash(R) + (memory.fullTag ? `+${memory.fullTag}` : "");
    const key = JSON.stringify(hash ? [text, breaks || [], hash] : [text, breaks || []]);  // an answer made under other rules or another memory is not this one
    if (key === careful.key) return careful.done?.suggestions ? careful.done : null;
    dropCareful();
    careful.key = key;
    if (text.trim() && text.length <= CAREFUL_MAX) careful.timer = setTimeout(() => carefulCall(key, text, breaks || [], R, memory.full), api.carefulPause);
    return null;
  }

  // --- The text stage: layers that need the writer's whole message, run after the sentence answers are joined.
  // Its results are cached by the whole message text, with the merged text they were made from: a changed sentence changes the
  // merged text, so the stage runs again and no stale answer shows. Only the stage's edits are kept (positions in the merged text).
  const MAX_STAGED = 20, STAGE_RETRY = 60_000;
  const staged = new Map();
  let staging = 0, lastStage = null;  // lastStage: the newest hit, whose edits stay on screen while the next one runs
  // One warning per distinct message (`key`), for the stage's failures (here and in text-stage.js): a check at every pause must not repeat itself.
  const warned = new Set();
  const warnOnce = (key, ...message) => { if (!warned.has(key)) { warned.add(key); console.warn(...message); } };
  const applyEdits = (src, edits) => {
    let out = "", at = 0;
    for (const e of edits) { out += src.slice(at, e.start) + e.replacement; at = e.end; }
    return out + src.slice(at);
  };
  const held = (e) => e.reason === HELD_REASON;

  // The stage's edits (in `merged`) on the sentence suggestions `found` (in `text`): a stage edit that touches a sentence suggestion
  // joins it (one suggestion over the union, keeping the sentence stage's reason); the rest are new suggestions. Held edits pass through.
  function stageLayer(merged, found, edits) {
    const spans = [];
    let shift = 0;
    for (const e of found.filter((f) => !held(f))) {
      const start = e.start + shift;
      shift += e.replacement.length - (e.end - e.start);
      spans.push({ e, start, end: start + e.replacement.length });
    }
    const out = found.filter(held);
    shift = 0;
    for (let i = 0, j = 0; i < spans.length || j < edits.length;) {
      const from = Math.min(spans[i]?.start ?? Infinity, edits[j]?.start ?? Infinity), mine = [], sent = [];
      let to = from;
      for (;;) {
        if (i < spans.length && spans[i].start <= to) { sent.push(spans[i]); to = Math.max(to, spans[i++].end); }
        else if (j < edits.length && edits[j].start <= to) { mine.push(edits[j]); to = Math.max(to, edits[j++].end); }
        else break;
      }
      const gain = sent.reduce((n, { e }) => n + e.replacement.length - (e.end - e.start), 0);
      if (!mine.length) out.push(...sent.map(({ e }) => e));
      else {
        const replacement = applyEdits(merged.slice(from, to), mine.map((e) => ({ ...e, start: e.start - from, end: e.end - from })));
        const base = { start: from - shift, end: to - shift - gain, replacement };
        out.push(sent.length ? { ...sent[0].e, ...base } : { ...base, rule: mine[0].rule, ...describe(merged, { start: from, end: to }, replacement, mine[0].reason, mine[0].rule, unknownWords) });
      }
      shift += gain;
    }
    return out.sort((a, b) => a.start - b.start);
  }

  // The previous stage edits that still hold while the next answer is on its way: an edit stays when the merged text from the start up to its
  // end is the same as the one it was made on (so it keeps its offsets); an edit whose own words or anything before them changed goes.
  // Without this the capital CAP1 puts on the first word would blink off at every keystroke further on, for as long as the stage runs.
  function carried(merged, tier, hash = "") {
    const p = lastStage;
    if (!p || p.tier !== tier || p.hash !== hash) return [];
    return (p.edits ?? p.carried).filter((e) => p.merged.slice(0, e.end) === merged.slice(0, e.end));
  }

  // `found` with the text stage's edits (in `merged`), once the stage has answered for exactly this merged text; before that the carried
  // ones. Asks the stage when the sentence answers are all in (it may be slow, and runs on the whole message).
  // R: the writer's normalized rule overrides; the stage's answers are kept per rules (hash), so one made under other rules is never shown.
  function withStage(text, found, tier = api.deskTier, R = {}, memory = memoryOf()) {
    const stage = api.textStage || (globalThis.chrome?.runtime?.id ? relayStage : null);
    if (!stage || !text.trim()) return found;
    const hash = globalThis.NitpickyRules.rulesHash(R) + (memory.tag ? `+${memory.tag}` : ""), stageKey = hash ? `${hash}\u0001${text}` : text;
    const merged = applyEdits(text, found.filter((e) => !held(e)));
    const layer = (edits) => (edits.length ? stageLayer(merged, found, edits) : found);
    if (wanted.length || running) return layer(carried(merged, tier, hash));
    let hit = staged.get(stageKey);
    if (hit?.merged !== merged || hit.tier !== tier || (hit.failedAt && Date.now() - hit.failedAt > STAGE_RETRY)) {
      hit = { merged, tier, hash, edits: null, failedAt: 0, carried: carried(merged, tier, hash) };
      staged.delete(stageKey);  // re-inserted, so it counts as newest
      staged.set(stageKey, hit);
      if (staged.size > MAX_STAGED) staged.delete(staged.keys().next().value);
      const mine = hit;
      // A long text is read a slice a call: while the stage says there is `more` it is asked again, each answer's edits shown as they come (what is
      // read already costs it nothing), unless the writer has moved on to another text.
      const ask = () => {
        staging++;
        Promise.resolve().then(() => stage(text, merged, tier, R, memory.sent)).then((out) => {
          // the stage answers with the text, or with { merged, owners (the rules of its changes: Trace.owners()), more }
          try { mine.edits = spanEdits(merged, out?.merged ?? out, true).map((e) => ({ ...e, rule: ruleOf(out?.owners, e.start, e.end) })); } catch (error) { failed(mine, text, error); } finally { staging--; }  // staging goes down whatever happens
          if (out?.more && !mine.failedAt) { if (lastStage === mine) ask(); else if (staged.get(stageKey) === mine) staged.delete(stageKey); }
          api.onChange?.();
        }, (error) => {  // a failed stage changes nothing and is said once; it is remembered for STAGE_RETRY (else onChange would loop), then asked again
          staging--;
          // a newer text started (the stage stops a run it finds superseded): not a failure; nothing is said or kept for this text
          if (lastStage !== mine) { if (staged.get(stageKey) === mine) staged.delete(stageKey); } else failed(mine, text, error);
          api.onChange?.();  // so the pill leaves "Checking..."
        });
      };
      ask();
    }
    lastStage = hit;
    return layer(hit.edits ?? hit.carried);
  }

  function failed(hit, text, error) {
    hit.edits ??= [];  // what a long text's earlier slices found stands
    hit.failedAt = Date.now();
    const why = String(error?.message || error);
    warnOnce(`stage ${why}`, "Nitpicky: the text stage failed:", why);
  }

  // opts.rules: the writer's rule overrides, {id: bool} (rules.js; none = every rule as shipped), read once here: the sentences' requests
  // carry them, and the cache keys include their hash, so an answer made under other rules is never served.
  // opts.memory: what the writer told the app (memory.js: dictionary, dismissals, dialect). The sentence answers, the stage and the 12B are asked under
  // it and kept by its hash; the dictionary and the dismissals are then applied to the final list, after every layer (nothing cached is ever filtered).
  // api.maybe: what the engine is not sure of in this text (type "maybe", on words no suggestion touches): shown only when the writer asks.
  function check(text, breaks, opts) {
    api.maybe = [];
    const memory = memoryOf(opts?.memory), found = checkLayers(text, breaks, opts, memory);
    const mine = (list) => (memory.M ? globalThis.NitpickyMemory.filterSuggestions(text, list, memory.M) : list);
    api.maybe = mine(api.maybe.filter((m) => !found.some((f) => m.start <= f.end && f.start <= m.end)));
    return mine(found);
  }

  function checkLayers(text, breaks, opts, memory) {
    const R = globalThis.NitpickyRules.normalize(opts?.rules);
    const all = sentencesOf(text, breaks);
    // A reference list isn't prose, and "fixing" someone's title or name would be wrong: not by the sentence stage, nor the text stage.
    // (rule "references": off = it is checked like the rest)
    const end = globalThis.NitpickyRules.on(R, "references") ? all.findIndex((p) => /^references$/i.test(p.text)) : -1;
    const prose = end < 0 ? all : all.slice(0, end);
    const body = end < 0 ? text : text.slice(0, all[end].start);  // what the text stage reads; a prefix, so positions don't move
    const carefully = api.careful ? wantCareful(text, breaks, R, memory) : null;
    api.shownTier = (carefully ? api.ownModel : api.quickOwn) ? "own" : carefully ? "12b" : api.deskTier;
    if (carefully) {
      partial = carefully.partial;
      return withStage(body, carefully.suggestions.map((e) => ({ ...e })), "12b", R, memory);  // the desktop's 12B answer gets the text stage too
    }
    const parts = prose.filter((p) => !p.tooLong);
    partial = prose.some((p) => p.tooLong);
    const joined = prose.map((p) => p.text).join(" "), repeats = repeatedWords(joined), caps = hasCaps(joined);
    const asked = parts.map((p) => request(p.text, repeats, caps, joined, R, STOP_BEFORE.test(text.slice(0, p.start)), memory));
    // reading order; anything no longer in the text is dropped; a stale answer is shown until its new one arrives
    wanted = asked.filter((r) => !fresh(r.key, repeats, caps));
    pump();
    partial = partial || asked.some((r) => unsafe.has(r.key));
    const placed = (list) => parts.flatMap((p, i) => (cache.get(asked[i].key)?.[list] || []).map((e) => ({ ...e, start: e.start + p.start, end: e.end + p.start })));
    api.maybe = placed("maybe");
    return withStage(body, placed("found"), undefined, R, memory);
  }

  // Another model may answer differently, so what the last one said no longer counts.
  function reset() {
    cache.clear();
    unknownWords.clear();
    unsafe.clear();
    staged.clear();
    lastStage = null;
    wanted = [];
    partial = false;
    offline = answered = false; // another model may load now
    retryAt = firstAsk = 0;
    dropCareful();
  }

  // What the pill should say when there's nothing to show yet.
  const status = () => (offline ? "offline" : wanted.length || running || staging ? "checking"
    : careful.asking && Date.now() - careful.asking >= CAREFUL_SHOW ? "careful" : partial ? "partial" : null);
  // On while the desktop app's chosen model is its 12B (NitpickyEngine below).
  const setCareful = (on) => { api.careful = !!on; dropCareful(); careful.again = null; };

  return Object.assign(api, { keyOf, check, warnOnce, setCareful, checkNow, status, starting, reset, spanEdits, wordsApart, suggestions, swapsWords, misspelledNegative, Trace, NULL_TRACE, ruleOf, describe, reason, diffGroups, sentencesOf, changedRanges, matchingBlocks, tells: globalThis.NITPICKY_TELLS, grammarWords: GRAMMAR_WORDS });
})();

// What the interface talks to: the model, while the desktop app is present (it checks with its own chosen model, whatever this browser has) or
// while the popup's choice is a model in this browser. Else nothing is checked, and the status says so ("nomodel").
globalThis.NitpickyEngine = (() => {
  const standIn = globalThis.NitpickyEngine, llm = globalThis.NitpickyLLM; // standIn: the page tests' own (test-engine.js), never in the extension
  const DESK_EVERY = 30_000; // the worker keeps the desktop's status as long, so this is at most one ask per 30 s
  let browserModel = false, thoroughChoice = false, desktop = false, deskAt = -Infinity;
  const useModel = () => desktop || browserModel;
  let deskModel = null; // the desktop's chosen and running model, while present: a change means another model answers now
  const applyDesk = (d) => {
    const present = !!d?.present, careful = present && d.careful === true && ["12b", "own"].includes(d.model), model = present ? `${d.model} ${d.running} ${d.model === "own" ? d.ownGrammar : ""}` : null;
    llm.thorough = thoroughChoice && !present; // the desktop ignores it, and its own model decides
    const deberta = present && d.running === "deberta-large"; // in Thorough's place, and not ours
    llm.deskTier = present ? (deberta || d.running === "thorough" ? "thorough" : "std") : null; // the layers its text stage runs for the quick answers
    llm.quickOwn = deberta;
    llm.ownModel = careful && d.model === "own";
    if (careful !== llm.careful) llm.setCareful(careful);
    if (present !== desktop || model !== deskModel) { desktop = present; deskModel = model; llm.reset(); engine.onUpdate?.(); }
  };
  // What the desktop has, from the worker, before a check whose last answer is over 30 s old (and once as the page loads).
  const refreshDesk = () => {
    if (!globalThis.chrome?.runtime?.id || Date.now() - deskAt < DESK_EVERY) return;
    deskAt = Date.now();
    Promise.resolve().then(() => chrome.runtime.sendMessage({ type: "nitpicky-desk" })).then(applyDesk, () => applyDesk(null));
  };
  const engine = {
    // opts.rules: the writer's rule overrides ({id: bool}, rules.js); opts.memory: their dictionary and dismissals (the model path filters inside llm.check)
    check: (text, breaks, opts) => {
      refreshDesk();
      if (useModel()) return llm.check(text, breaks, opts);
      const found = standIn?.check(text) ?? [];
      return globalThis.NitpickyMemory?.filterSuggestions(text, found, opts?.memory) ?? found;
    },
    // Grammar edits a text would get, waited for (none without a model).
    grammarErrors: async (text, opts) => (useModel() ? llm.checkNow(text, opts) : standIn?.check(text).length ?? 0),
    status: () => (useModel() ? llm.status() : standIn ? null : "nomodel"),
    maybe: () => (useModel() ? llm.maybe : []),
    starting: () => useModel() && llm.starting(),
    onUpdate: null,
  };
  llm.onChange = () => {
    // The desktop went away mid-check and this browser has no model: "No model" from now, not "Checking…" or "Model offline".
    // Only a plain failure gets here: the worker says "again" or "skip" while the desktop is there, and has already marked it gone.
    if (desktop && !browserModel && llm.status() === "offline") { deskAt = Date.now(); applyDesk(null); return; }
    if (useModel()) engine.onUpdate?.();
  };
  if (globalThis.chrome?.storage?.local) {
    // The worker moves a removed engine's saved choice on update; until it has, one reads as the tagger.
    const apply = (saved) => {
      const choice = globalThis.NitpickyTools.migrateEngine(saved, true);
      browserModel = choice !== "none"; thoroughChoice = choice === "tagger-thorough"; llm.thorough = thoroughChoice && !desktop;
      engine.onUpdate?.();
    };
    chrome.storage.local.get({ engine: "tagger" }, (stored) => apply(stored.engine));
    chrome.storage.onChanged.addListener((changes) => {
      if (changes.model || changes.engine) { llm.reset(); engine.onUpdate?.(); }
      if (changes.engine) apply(changes.engine.newValue);
    });
    refreshDesk();
  }
  return engine;
})();
