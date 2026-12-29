// The page tests' stand-in for the grammar model (demo, host page, docs page): a few checks that answer at once. Only in the test build, never in the
// extension. llm-engine.js keeps this contract: check(text) returns [{start, end, replacement, reason, type}].
globalThis.NitpickyEngine = (() => {
  const keepCase = (next, old) => (/^[A-Z]/.test(old) ? next[0].toUpperCase() + next.slice(1) : next);
  const spelling = (word, fixed) => [new RegExp(`\\b${word}\\b`, "gi"), () => fixed, `"${fixed}" is the usual spelling.`, "spelling"];
  const contraction = (word, fixed) => [new RegExp(`\\b${word}\\b`, "gi"), () => fixed, "This contraction needs an apostrophe.", "punctuation"];

  const RULES = [
    spelling("teh", "the"), spelling("recieve", "receive"), spelling("definately", "definitely"),
    spelling("seperate", "separate"), spelling("occured", "occurred"), spelling("alot", "a lot"),
    contraction("dont", "don't"), contraction("cant", "can't"), contraction("doesnt", "doesn't"),
    contraction("didnt", "didn't"), contraction("isnt", "isn't"),
    [/\b(could|should|would) of\b/gi, (m) => `${m[1]} have`, 'After "could", "should" or "would", use "have", not "of".', "grammar"],
    [/\btheir (is|are)\b/gi, (m) => `there ${m[1]}`, 'Use "there" to say something exists. "Their" means belonging to them.', "grammar"],
    [/\b(he|she|it) (go|want|need)\b/gi, (m) => `${m[1]} ${m[2] === "go" ? "goes" : m[2] + "s"}`, "The verb should match its singular subject.", "grammar"],
    [/\bi\b(?![.'])/g, () => "I", 'The word "I" is always capitalized.', "grammar"],
    [/\b(\w+) \1\b/gi, (m) => m[1], "This word is repeated by accident.", "grammar"],
  ];  // mistakes only: a wordy phrase is the writer's choice
  globalThis.NitpickyTestRules = RULES;  // the page tests add clarity ones, to test their underlines

  // Doubled words that can be correct, so a rule must not flag them.
  const FINE_DOUBLES = new Set(["had had", "that that", "very very", "no no", "so so"]);

  function check(text) {
    const found = [];
    for (const [pattern, fix, reason, type] of RULES) {
      for (const m of text.matchAll(pattern)) {
        if (FINE_DOUBLES.has(m[0].toLowerCase())) continue;
        found.push({ start: m.index, end: m.index + m[0].length, replacement: keepCase(fix(m), m[0]), reason, type });
      }
    }
    found.sort((a, b) => a.start - b.start || b.end - a.end);
    return found.filter((s, i) => !found.slice(0, i).some((p) => s.start < p.end && p.start < s.end));
  }

  return { check };
})();
