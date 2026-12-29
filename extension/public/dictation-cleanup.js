// Clean-up B in the browser engine. The same steps, word for word, as nitpicky_model/dictation.py (the reference; read its header for
// the rules); nitpicky_model/test_dictation_parity.py holds the two equal on shared/fixtures/dictation-cleanup.jsonl.
//   NitpickyDictation.clean(text, level, grammar, dialect)   async; level "a" returns the text as said, "b" cleans it;
//                                                   grammar: async (text) => [{start, end, replacement, rule}] (the loaded grammar model's check), or none;
//                                                   dialect: "us" (default), "ca" write "Mr."; "uk", "au" write "Mr"
//   NitpickyDictation.commands(text, prev)           voice commands (new line, delete that, replace X with Y, undo ...) on the dictated text; {text, prev, notes, undo, undone}
//   NitpickyDictation.layout(text, before, on)       a greeting and a sign-off laid out as an email; {text, notes}
//   NitpickyDictation.finish(text, {level, prev, before, layout})   commands then layout (nothing at level "a"): what an app does at delivery
//   NitpickyDictation.dictate(heard, {level, prev, before, layout, dialect, grammar})   async: clean then finish
//   (the same steps, word for word, as nitpicky_model/dictation.py: read its header)
//   NitpickyDictation.liveTidy(text)                fillers and the listed repeated words only: what is typed while speaking ("Type them into the app")
//   NitpickyDictation.GRAMMAR_KINDS                 the rules.json ids whose suggestions B applies (spelling, punctuation, capitals, agreement, verb form)
globalThis.NitpickyDictation = (() => {
  // The rules.json ids clean-up B accepts from the grammar model: spelling -> "spelling", punctuation -> "spacing", capitals -> "capitals" (never "cap1"),
  // agreement -> "grammar-model", verb form -> "overreg". Never run-ons, style or tone, CAP1, or a rule the writer turned off.
  const GRAMMAR_KINDS = ["spelling", "spacing", "capitals", "grammar-model", "overreg"];

  const words = (s) => new Set(s.split(/\s+/));
  const FUNC = words(`a an the this that these those my your his her its our their to of in on at for with by from about into around after before over
    under between through until till since during near off up down out like than and or but so if as because when while what which who where how why is are
    was were be been am will would can could should may might must have has had do does did not no yes yeah okay ok well maybe i you he she it we they me
    him us them there here then now please thanks also just only really very much more most too again still even all any some let's`);
  const DISCOURSE = words("okay ok well yes yeah no");
  const DET = words("the a an my your his her our their this that these those");
  const NUM = words(`zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen
    twenty thirty forty fifty sixty seventy eighty ninety hundred thousand million`);
  const UNITS = words("am pm o'clock percent");
  const DAYS = words("monday tuesday wednesday thursday friday saturday sunday today tomorrow yesterday tonight");
  const DAYPART = words("morning afternoon evening night");
  const MONTHS = words("january february march april may june july august september october november december");
  const NAMED = new Set([...DAYS, ...MONTHS, ...NUM]);
  const TOKEN = "[A-Za-z0-9][A-Za-z0-9'’:\\-]*";
  const TOKEN_ALL = new RegExp(`^${TOKEN}$`);

  const FILL = /(^|[.!?]["')\]]*\s+)?(,\s*)?\b(um|uh|erm|er|hmm|mm)\b(\s*,)?/gi;
  const LIVE_FILL = /(,\s*)?\b(?:um|uh|erm|er|hmm|mm)\b(\s*,)?/gi;
  const SCRATCH = /\bscratch that\b[\s,.!?]*/i;
  const LEAD_WORDS = /^[\s\x01]*(?:(?:actually|okay|ok|please|nitpicky)\b[\s,]*)+/i;  // said before "scratch that": not words it takes with it
  const SEGMENT = /[^.!?]*[.!?]+\s*|[^.!?]+/g;
  // A repeated word, with a comma between the two too for I, the, a, an, of, and, we (not to, it: "had to, to keep"; not before "mean"; never you, is, in:
  // "I told you you were right", "What it is is a mess", "Come in in a minute"); "a" in lower case only ("Plan A, a cheaper one")
  const REPEAT = /\b(I|the|a|an|of|and|we)(?:\s+\1\b|,\s+\1\b(?!\s+mean\b))+|\b(to|it)(?:\s+\2\b)+/gi;
  const repeated = (all, a, b) => (a && a.toLowerCase() === "a" && !/^a(?:,?\s+a)+$/.test(all) ? all : a || b);
  const MARK = /([,.])\s*(?:(no|sorry)\b(,?)|I mean,?)\s+/gi;
  const CLAUSE_END = /^\s*(?:[.!?]|$)/;

  const isLower = (w) => /[a-z]/.test(w) && !/[A-Z]/.test(w);
  const isUpper0 = (w) => /[A-Z]/.test(w[0]);
  const isFunc = (w) => {
    const adverb = /[a-z]/.test(w[0] || "") && w.endsWith("ly");  // a name like Emily is not one
    const l = w.toLowerCase();
    return FUNC.has(l) || adverb || /n't$|'(?:ll|re|ve|d|m)$/.test(l);
  };

  const fillers = (text) => text.replace(FILL, (all, start, lead, _w, _t, offset) => {
    if (start !== undefined) return start + "\x01";  // the word after it starts a sentence: capitalised in the tidy
    if (lead !== undefined) {
      const follows = text.slice(offset + all.length).trim().slice(0, 1);
      const last = /([A-Za-z0-9'’]+)$/.exec(text.slice(0, offset));
      if (follows && !".!?,;:".includes(follows) && last && (!isFunc(last[1]) || DISCOURSE.has(last[1].toLowerCase()))) return ",";
    }
    return "";
  });

  // A stop that is not the end of a sentence: after a title, e.g. / i.e. / vs, in a number or an address. Kept as \x04 while the text is read, put back after.
  const ABBR = /\b(?:Mr|Mrs|Ms|Dr|Prof)\.(?=\s+[A-Za-z])|\bSt\.(?=\s+[A-Z])|\be\.g\.|\bi\.e\.|\bvs\.|\betc\.(?=\s+[a-z0-9])|\.(?=[A-Za-z0-9])/g;
  const TITLE = /\b(Mr|Mrs|Ms|Dr|Prof|St)(\.?)(?=\s+[A-Z])/g;
  const protect = (text) => text.replace(ABBR, (m) => m.replaceAll(".", "\x04"));
  const titles = (text, dialect) => text.replace(TITLE, (_m, word) => word + (dialect === "us" || dialect === "ca" ? "." : ""));

  // A word right before "scratch that" that makes "scratch" the verb of an ordinary clause ("we should scratch that plan", "I'd scratch that off the list").
  const VERB_BEFORE = new Set("to should would will can could must may might shall you i we they he she it not never just also then gonna let's".split(" "));
  // Whether this "scratch that" is the command: its own sentence, or opening a sentence or clause (see _scratch_command in dictation.py).
  const scratchCommand = (seg, m, prev) => {
    const before = seg.slice(0, m.index).replace(LEAD_WORDS, ""), after = seg.slice(m.index + m[0].length);
    const start = !before.replace(/[\s\x01,.;:!?-]/g, ""), words = before.toLowerCase().match(/[a-z0-9']+/g) || [];
    if (!start && words.length) {
      const last = words[words.length - 1];
      if (VERB_BEFORE.has(last) || /n't$|'(?:d|ll|ve|re)$/.test(last)) return false;
    }
    if (/[,.!?]/.test(m[0]) || !after.trim()) return true;
    const nxt = /^\s*([A-Za-z0-9']+)/.exec(after);
    return !!nxt && new Set(start ? prev.toLowerCase().match(/[a-z0-9']+/g) || [] : words).has(nxt[1].toLowerCase());
  };

  const scratch = (text) => {
    const out = [], queue = (text.match(SEGMENT) || []).reverse();
    while (queue.length) {
      const seg = queue.pop(), prev = out.length ? out[out.length - 1] : "";
      const m = [...seg.matchAll(new RegExp(SCRATCH.source, "gi"))].find((x) => scratchCommand(seg, x, prev));
      if (!m) { out.push(seg); continue; }
      if (!seg.slice(0, m.index).replace(LEAD_WORDS, "").replace(/[\s\x01,.;:!?-]/g, "")) {
        if (out.length) out.pop();  // nothing before it in its sentence: the sentence before goes
        else out.push("Scratch that. ");  // nothing before it in the dictation: the command layer removes the previous dictation
      }
      const after = seg.slice(m.index + m[0].length);
      if (after.trim()) queue.push(after);
    }
    return out.join("");
  };

  // The kind of a 1 to 3 word phrase, or null. prevOk: a word comes before it in its sentence (a name at the start of a sentence is not one).
  const cls = (toks, prevOk) => {
    const t0 = toks[0].toLowerCase();
    const isnum = (w) => NUM.has(w.toLowerCase()) || /^\d[\d:]*$/.test(w) || w.toLowerCase().split("-").every((p) => NUM.has(p));
    if (isnum(toks[0])) {
      let rest = toks.slice(1);
      while (rest.length) {  // the counted words at the end: "four tickets", "ten minutes late"
        const last = rest[rest.length - 1];
        if (isnum(last) || UNITS.has(last.toLowerCase()) || !isLower(last) || isFunc(last)) break;
        rest = rest.slice(0, -1);
      }
      return rest.every((w) => isnum(w) || UNITS.has(w.toLowerCase())) ? "number" : null;
    }
    if (DAYS.has(t0)) return toks.slice(1).every((w) => DAYPART.has(w.toLowerCase())) ? "day" : null;
    if (MONTHS.has(t0)) return toks.slice(1).every((w) => /^\d+$/.test(w)) ? "month" : null;
    if (isUpper0(toks[0])) {
      const ok = toks.every((w) => isUpper0(w) && !isFunc(w) && !NAMED.has(w.toLowerCase()));
      return ok && prevOk ? "name" : null;
    }
    const ws = DET.has(t0) && toks.length > 1 ? toks.slice(1) : toks;
    return ws.every((w) => isLower(w) && !isFunc(w) && !NAMED.has(w) && !/\d/.test(w)) ? "noun" : null;
  };

  // The stricter forms of a self-correction: Y ends its sentence, and after a bare "no"/"sorry" Y is a day, month, number, name or a noun after a determiner.
  const speechFormOk = (right, y, kind, bare) => {
    const last = y[y.length - 1];
    if (!CLAUSE_END.test(right.slice(last[0] + last[1].length))) return false;
    return !bare || kind !== "noun" || DET.has(y[0][1].toLowerCase());
  };

  const selfcorrect = (text) => {
    let pos = 0;
    for (;;) {
      MARK.lastIndex = pos;
      const m = MARK.exec(text);
      if (!m) return text;
      const left = text.slice(0, m.index), right = text.slice(m.index + m[0].length);
      const loose = m[1] === "," && (m[2] === undefined || m[3] === ",");  // the spec's own forms; the rest (a stop before, or no comma after no/sorry) are stricter
      const bare = m[2] !== undefined && m[3] === "";
      if (bare && m[1] === ".") { pos = m.index + 1; continue; }  // after a stop a bare no/sorry is a new sentence, not a correction ("Thanks, Anna. Sorry Ben.")
      const ws = [...left.matchAll(/\S+/g)].map((w) => [w.index, w[0]]);
      const xs = [];
      for (const [s, w] of ws.slice(-3).reverse()) {
        if (!TOKEN_ALL.test(w)) break;
        xs.unshift([s, w]);
      }
      const ys = [], tok = new RegExp(`[ \\t]*(${TOKEN})`, "y");
      let p = 0;
      while (ys.length < 3) {
        tok.lastIndex = p;
        const t = tok.exec(right);
        if (!t) break;
        ys.push([t.index + t[0].length - t[1].length, t[1]]);
        p = t.index + t[0].length;
        if (p >= right.length || !" \t".includes(right[p])) break;
      }
      let done = false;
      for (const n of [3, 2, 1]) {
        if (xs.length < n || ys.length < n) continue;
        const x = xs.slice(-n), y = ys.slice(0, n), i = ws.length - n;
        const prevOk = i > 0 && !/[.!?]$/.test(ws[i - 1][1]) && !ws[i - 1][1].includes("\x01");
        const cx = cls(x.map((a) => a[1]), prevOk), cy = cls(y.map((a) => a[1]), true);
        if (cx && cx === cy && (loose || speechFormOk(right, y, cy, bare))) {
          text = left.slice(0, x[0][0]) + right.slice(y[0][0]);
          done = true;
          break;
        }
      }
      pos = done ? 0 : m.index + 1;
    }
  };

  const tidy = (text) => text
    .replace(/\x01\s*([a-z])/g, (_m, c) => c.toUpperCase()).replace(/\x01/g, "")
    .replace(/[ \t]+/g, " ")
    .replace(/\s+([,.!?;:])/g, "$1")
    .trim();

  const applyGrammar = async (text, grammar) => {
    const keep = (await grammar(text)).filter((s) => GRAMMAR_KINDS.includes(s.rule)).sort((a, b) => a.start - b.start || a.end - b.end);
    let end = 0;
    const chosen = [];
    for (const s of keep) {
      if (s.start >= end && s.start <= s.end && s.end <= text.length) { chosen.push(s); end = s.end; }  // overlapping or out of range: skipped
    }
    for (const s of chosen.reverse()) text = text.slice(0, s.start) + s.replacement + text.slice(s.end);
    return text;
  };

  const clean = async (text, level, grammar, dialect = "us") => {
    if (level === "a") return text;
    const base = protect(titles(text, dialect));
    let t = scratch(fillers(base)).replace(REPEAT, repeated);
    if (t !== base) t = tidy(t);
    t = selfcorrect(t);
    if (t !== base) t = tidy(t).replace(/^([^A-Za-z0-9]*)([a-z])/, (_m, a, c) => a + c.toUpperCase());
    t = t.replaceAll("\x04", ".");
    return grammar ? applyGrammar(t, grammar) : t;
  };

  // The words typed while speaking ("Type them into the app"): fillers and the listed repeated words only, spaces tidied. No capital, no
  // self-corrections, no grammar: those wait for the release.
  const liveTidy = (text) => tidy(text.replace(LIVE_FILL, (_m, lead, trail) => (lead && trail ? "," : "")).replace(REPEAT, repeated));


  // ---------------------------------------------------------------------------------------------------------------- voice commands and email layout (phase 2)

  const isAlnum = (c) => /[\p{L}\p{N}]/u.test(c);
  // The words of `s` as [start, end, lower-cased text]: letters and digits, with an apostrophe between two of them.
  const tokens = (s) => {
    const out = [], chars = [...s];
    let i = 0, at = 0;
    const offs = chars.map((c) => { const o = at; at += c.length; return o; });
    while (i < chars.length) {
      if (isAlnum(chars[i])) {
        let j = i + 1;
        while (j < chars.length && (isAlnum(chars[j]) || ((chars[j] === "'" || chars[j] === "’") && j + 1 < chars.length && isAlnum(chars[j + 1])))) j++;
        out.push([offs[i], j < chars.length ? offs[j] : s.length, chars.slice(i, j).join("").toLowerCase().replaceAll("’", "'")]);
        i = j;
      } else i++;
    }
    return out;
  };
  // The span [start, end] of the last place the words `x` stand in `s`, ignoring case and punctuation; null when they don't.
  const lastMatch = (s, x) => {
    const toks = tokens(s), n = x.length;
    for (let k = toks.length - n; k >= 0; k--) if (x.every((w, i) => toks[k + i][2] === w)) return [toks[k][0], toks[k + n - 1][1]];
    return null;
  };
  const segments = (text) => {
    const out = [];
    let at = 0;
    for (const seg of protect(text).match(SEGMENT) || []) { out.push(text.slice(at, at + seg.length)); at += seg.length; }
    return out;
  };
  const clip = (s) => { s = s.trim().replace(/^[,;: ]+/, "").replace(/[.!? ]+$/, ""); const c = [...s]; return c.length <= 27 ? s : c.slice(0, 27).join("").trimEnd() + "…"; };
  const cap = (s) => (/^[a-z]/.test(s) ? s[0].toUpperCase() + s.slice(1) : s);
  const startsSentence = (left) => { const t = left.replace(/[ \t]+$/, ""); return t === "" || ".!?\n".includes(t[t.length - 1]); };
  // `s` without s[i:j]: the spaces closed up, and a capital where a sentence now starts.
  const cut = (s, i, j) => {
    let left = s.slice(0, i), right = s.slice(j);
    if (right && ",.;:!?".includes(right[0])) left = left.replace(/[ \t]+$/, "");
    else if (/[ \t]$/.test(left) && /^[ \t]/.test(right)) right = right.replace(/^[ \t]+/, "");
    if (!left.replace(/^[ \t]+|[ \t]+$/g, "")) right = right.replace(/^[ \t]+/, "");
    return left + (startsSentence(left) ? cap(right.slice(0, 1)) + right.slice(1) : right);
  };
  // [s without its last sentence, that sentence], or null when `s` has none.
  const dropLastSentence = (s) => {
    const segs = segments(s);
    while (segs.length && !segs[segs.length - 1].trim()) segs.pop();
    if (!segs.length) return null;
    return [s.slice(0, segs.slice(0, -1).join("").length), segs[segs.length - 1].trim()];
  };

  const LEAD = /^(?:(?:actually|okay|ok|please|nitpicky)\b[\s,]*)+/i;
  const TRAIL = /(?:,?\s*please)?[\s.!?,]*$/i;
  const C_NEW = /^new (line|paragraph)$/i, C_UNDO = /^undo(?: that)?$/i, C_THAT = /^(?:delete|scratch) that$/i, C_LAST = /^delete (?:the )?last (word|sentence)$/i;
  const C_AFTER = /^delete (?:everything |all |the rest |what i said )?(?:after (.+?)(?:,? and)?(?: onwards?| on)?|from (.+?)(?:,? and)? (?:onwards?|on))$/i;
  const C_REPLACE = /^(?:replace|change) (.+?) (?:with|to) (.+)$/i, C_DELETE = /^delete (?:the word )?(.+)$/i;
  const words3 = (s) => tokens(s).map((t) => t[2]);

  // The command a whole sentence is, as [kind, ...args], or null.
  const parse = (seg) => {
    const s = seg.trim().replace(LEAD, "").replace(TRAIL, "").trim();
    if (!s) return null;
    let m = C_NEW.exec(s);
    if (m) return [m[1].toLowerCase() === "line" ? "line" : "paragraph"];
    if (C_UNDO.test(s)) return ["undo"];
    if (C_THAT.test(s)) return ["that"];
    if ((m = C_LAST.exec(s))) return ["last", m[1].toLowerCase()];
    if ((m = C_AFTER.exec(s))) { const word = m[1] ?? m[2], x = words3(word); return x.length >= 1 && x.length <= 3 ? ["after", x, word.trim()] : null; }
    if ((m = C_REPLACE.exec(s))) { const x = words3(m[1]), y = words3(m[2]); return x.length >= 1 && x.length <= 3 && y.length >= 1 && y.length <= 6 ? ["replace", x, m[1].trim(), m[2].trim()] : null; }
    if ((m = C_DELETE.exec(s))) { const x = words3(m[1]); return x.length >= 1 && x.length <= 3 ? ["delete", x, m[1].trim()] : null; }
    return null;
  };

  const pad = (cur) => (cur && !" \t\n".includes(cur[cur.length - 1]) ? cur + " " : cur);
  const rtrim = (s) => s.replace(/[ \t]+$/, "");
  const where = (cur, prev, x) => {
    for (const [name, s] of [["cur", cur], ["prev", prev]]) { const span = lastMatch(s, x); if (span) return [name, span]; }
    return null;
  };

  // Runs one command: [cur, prev, note, changed, plain]. `plain`: it was not a command here (its words stay as typed).
  const run1 = (cmd, cur, prev) => {
    const kind = cmd[0];
    if (kind === "line" || kind === "paragraph") return [rtrim(cur) + (kind === "line" ? "\n" : "\n\n"), prev, kind === "line" ? "New line" : "New paragraph", true, false];
    if (kind === "that" || (kind === "last" && cmd[1] === "sentence")) {
      for (const name of ["cur", "prev"]) {
        let c = dropLastSentence(name === "cur" ? cur : prev);
        if (!c) continue;
        if (kind === "that" && name === "prev") c = ["", prev.trim()];  // said alone: the whole previous dictation goes
        if (name === "cur") cur = c[0].trim() ? pad(c[0]) : ""; else prev = rtrim(c[0]);
        return [cur, prev, `Deleted '${clip(c[1])}'`, true, false];
      }
      return [cur, prev, "Nothing to delete", false, false];
    }
    if (kind === "last") {
      for (const name of ["cur", "prev"]) {
        const s = name === "cur" ? cur : prev, toks = tokens(s);
        if (!toks.length) continue;
        const [i, j] = toks[toks.length - 1], next = cut(s, i, j);
        if (name === "cur") cur = pad(next); else prev = rtrim(next);
        return [cur, prev, `Deleted '${clip(s.slice(i, j))}'`, true, false];
      }
      return [cur, prev, "Nothing to delete", false, false];
    }
    const found = where(cur, prev, cmd[1]);
    if (!found) return kind === "after" ? [cur, prev, `Couldn't find '${clip(cmd[2])}'`, false, false] : [cur, prev, "", false, true];  // "replace", "change" and "delete X" are ordinary sentences when X isn't there
    const [name, [i, j]] = found, s = name === "cur" ? cur : prev;
    let next, removed = null;
    if (kind === "after") {
      const tail = s.slice(j), term = tail.trimEnd(), mark = term && ".!?".includes(term[term.length - 1]) ? term[term.length - 1] : "";
      if (!tail.replace(/[.!? \t]/g, "")) return [cur, prev, "Nothing to delete", false, false];
      next = s.slice(0, j) + mark;
      removed = tail;
    } else if (kind === "delete") {
      next = cut(s, i, j);
      removed = s.slice(i, j);
    } else {
      let y = cmd[3];
      if (/\p{Lu}/u.test(s.slice(i, i + 1)) && startsSentence(s.slice(0, i))) y = cap(y);
      next = s.slice(0, i) + y + s.slice(j);
    }
    if (name === "cur") cur = pad(next); else prev = rtrim(next);
    return [cur, prev, kind === "replace" ? `Replaced '${clip(s.slice(i, j))}' with '${clip(cmd[3])}'` : `Deleted '${clip(removed)}'`, true, false];
  };

  const runItems = (items, prev, skip) => {
    let cur = "";
    const notes = [], changed = [];
    items.forEach((it, i) => {
      if (it[0] === "text") { cur += cur.endsWith("\n") ? cap(it[1].slice(0, 1)) + it[1].slice(1) : it[1]; return; }
      if (skip.has(i)) return;
      const [c, p, note, did, plain] = run1(it[1], cur, prev);
      cur = c; prev = p;
      if (plain) { cur += it[2]; return; }
      notes.push(note);
      if (did) changed.push(i);
    });
    return [rtrim(cur), prev, notes, changed];
  };

  const commands = (text, prev = "") => {
    const items = segments(text).map((seg) => { const c = parse(seg); return c ? ["cmd", c, seg] : ["text", seg]; });
    if (!items.some((it) => it[0] === "cmd")) return { text, prev, notes: [], undo: false, undone: null };
    const skip = new Set(), stack = [];
    let undo = false;
    items.forEach((it, i) => {
      if (it[0] !== "cmd") return;
      if (it[1][0] === "undo") { skip.add(i); if (stack.length) skip.add(stack.pop()); else undo = true; }
      else stack.push(i);
    });
    const [out, newPrev, notes, changed] = runItems(items, prev, skip);
    let undone = null;
    if (changed.length) { const [back, backPrev] = runItems(items, prev, new Set([...skip, changed[changed.length - 1]])); undone = { text: back, prev: backPrev }; }
    return { text: out, prev: newPrev, notes, undo, undone };
  };

  const GREET = /^(?:Dear|Hi|Hello|Hey|Good (?:morning|afternoon|evening))\s+/i;
  const SIGN = /^(Best regards|Kind regards|Warm wishes|Yours sincerely|Yours truly|All the best|Many thanks|Thank you|Thanks|Regards|Sincerely|Cheers|Best)(?:,?\s+(.+?))?[.!]*$/i;
  const NEEDS_NAME = new Set(["best", "thanks", "thank you", "cheers"]), NAME_JOIN = new Set(["or", "and", "of"]);
  const isName = (w) => { w = w.replace(/^[,.!?;:]+|[,.!?;:]+$/g, ""); return w !== "" && /^\p{Lu}/u.test(w) && !isFunc(w); };

  const greeting = (text, before) => {
    const m = before.trim() ? null : GREET.exec(text);
    if (!m) return text;
    const toks = [...text.slice(m[0].length).matchAll(/\S+/g)].slice(0, 4).map((t) => [m[0].length + t.index, m[0].length + t.index + t[0].length, t[0]]);
    let group = null;
    for (let k = 0; k < toks.length; k++) {
      if (toks[k][2].endsWith(",")) {
        const ws = toks.slice(0, k + 1).map((t) => t[2].replace(/^,+|,+$/g, ""));
        if (k + 1 <= 2 || ws.every((w) => isName(w) || NAME_JOIN.has(w.toLowerCase()))) group = toks.slice(0, k + 1);
        break;
      }
    }
    if (!group) {
      let n = 0;
      for (const t of toks) { if (!isName(t[2])) break; n++; if (".!?".includes(t[2][t[2].length - 1])) break; }
      group = n ? toks.slice(0, n) : null;
    }
    if (!group) return text;
    const end = group[group.length - 1][1], rest = text.slice(end).trimStart();
    let head = text.slice(0, end);
    if (".,".includes(head[head.length - 1])) head = head.slice(0, -1);
    return head + ("!?".includes(head[head.length - 1]) ? "" : ",") + "\n\n" + cap(rest);
  };

  const signOff = (text, before) => {
    const segs = segments(text);
    while (segs.length && !segs[segs.length - 1].trim()) segs.pop();
    if (!segs.length) return text;
    const m = SIGN.exec(segs[segs.length - 1].trim());
    if (!m) return text;
    const phrase = m[1], names = (m[2] || "").trim().replace(/,$/, "").trim().split(/\s+/).filter(Boolean);
    if (names.length && !(names.length <= 3 && names.every(isName))) return text;
    if (!names.length && NEEDS_NAME.has(phrase.toLowerCase())) return text;
    const head = rtrim(text.slice(0, segs.slice(0, -1).join("").length));
    if (!head.trim() && !before.trim()) return text;
    const trailing = (s) => s.length - s.replace(/\n+$/, "").length, have = head.trim() ? trailing(head) : trailing(before);
    return head + "\n".repeat(Math.max(0, 2 - have)) + phrase[0].toUpperCase() + phrase.slice(1).toLowerCase() + ",\n" + names.join(" ");
  };

  const layout = (text, before = "", on = false) => {
    if (!on || !text.trim()) return { text, notes: [] };
    const t = signOff(greeting(protect(text), before), before).replaceAll("\x04", ".");
    return { text: t, notes: t !== text ? ["Laid out as an email"] : [] };
  };

  const finish = (text, { level = "b", prev = "", before = "", layout: on = false } = {}) => {
    if (level === "a") return { text, prev, notes: [], undo: false, undone: null };
    const c = commands(text, prev), lay = layout(c.text, before, on);
    const out = { text: lay.text, prev: c.prev, notes: [...c.notes, ...lay.notes], undo: c.undo, undone: null };
    if (c.undone) out.undone = { text: layout(c.undone.text, before, on).text, prev: c.undone.prev };
    else if (lay.notes.length) out.undone = { text: c.text, prev: c.prev };
    return out;
  };

  // Clean-up then the command layer: what an app does with one dictation.
  const dictate = async (heard, { level = "b", prev = "", before = "", layout: on = false, dialect = "us", grammar = null } = {}) =>
    finish(await clean(heard, level, grammar, dialect), { level, prev, before, layout: on });

  return { clean, liveTidy, commands, layout, finish, dictate, GRAMMAR_KINDS };
})();
