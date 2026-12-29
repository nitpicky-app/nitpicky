// The whole-message text stage: it runs once the sentence answers are joined, on the writer's whole text and the merged text (the
// original with the sentence stage's edits applied), and gives the merged text back changed. So far it holds one layer, CAP1
// (easy_merge.cap_starts, spell.CAP1: a lowercase first word gets its capital when the writer's text shows normal capitalization).
// The masked-LM check (mlm.js) goes in front of it, in Python's order: MLM, CAP1 (MC8 is the desktop's only):
// textStageWith() runs ctx.mlm when the model folder has it; textStage() is the layers that need no model. Mirrors
// desktop/engine/src/text_stage.rs. ctx: { known(word): spelling.json's dictionary, chat(word): its chat list,
// mlm?: async (original, merged) -> the merged text after the masked-LM check, cap1?: false for Light (no CAP1),
// rules?: NitpickyRulesNew (the text rules and gate (a)), R?: the writer's rule overrides (rules.js), dialect?: the writer's spelling dialect }.
globalThis.NitpickyTextStage = (() => {
  const CAP1 = new Set(["i_start"]);
  // Python's \w, \b and \s as easy_merge writes them
  const W = "\\p{L}\\p{N}_";
  const LONE_I = new RegExp(`(?<![${W}'’@#/.-])(?<!(?<![${W}])a )(?<!(?<![${W}])the )i(?=['’](?:m|ve|ll|d)(?![${W}])|[\\s,;:!?)]|\\.(?:\\s|$)|$)`, "u");
  const CAP_I = new RegExp(`(?<![${W}'’@#/.-])I(?=['’](?:m|ve|ll|d)(?![${W}])|[\\s,;:!?)]|\\.(?:\\s|$)|$)`, "u");
  const CAP_START = /^([a-z][a-z'’]*)(\S*)/u;
  const TAIL = /^[,;:!?)"]*\.?$/;

  // easy_merge.cap_starts with CAP1's parts (spell.CAP1 is `i_start` only): `out` with a lowercase first word capitalized when `src`, the
  // writer's text, shows normal capitalization: a capital standalone "I" and no lowercase one. Only a plain lowercase dictionary word, not
  // a chat word, link, handle, code or file name. (easy_merge's "stops", a word after the writer's . ! ?, is CAP2's and not ported.)
  function capStarts(src, out, parts, ctx) {
    if (!parts.has("i_start")) return out;
    const m = CAP_START.exec(out);
    if (!m || !TAIL.test(m[2]) || !ctx.known(m[1]) || ctx.chat(m[1]) || !(CAP_I.test(src) && !LONE_I.test(src))) return out;
    // A short one-sentence line is a label or list item, no capital (easy_merge.cap_starts)
    if (ctx.rules && ctx.rules.ruleOn("gate_cap", ctx.R) && !ctx.rules.readsAsSentence(ctx.rules.lineAt(out, 0))) return out;
    return m[1][0].toUpperCase() + out.slice(1);
  }

  // The stage: `merged` after the text-level layers.
  // CAP1 (not for Light: ctx.cap1 === false), then the text rules of rules-new.js (ctx.rules: title, bracket,
  // overreg) as the last step on the writer's text, as ship.py applies rules_new.apply_text.
  const textStage = (original, merged, ctx) => {
    // rule "cap1": the writer's switch; Light never runs it (ctx.cap1 false) whatever the switch says
    const out = ctx.cap1 === false || !globalThis.NitpickyRules.on(ctx.R, "cap1") ? merged : capStarts(original, merged, CAP1, ctx);
    ctx.trace?.step(out, "cap1");  // ctx.trace: a llm-engine.js Trace of `merged`, told which rule made each change (its owners() go to the caller)
    return ctx.rules ? ctx.rules.applyText(original, out, ctx.R, ctx.dialect, ctx.trace) : out;
  };

  // The whole stage with the masked-LM check in front. A check that throws must not take CAP1 with it: the sentence stage's merged text
  // gets CAP1 alone, and the failure is said once per distinct message (it is not retried: the answer stands for this text).
  async function textStageWith(original, merged, ctx) {
    let out = merged;
    if (ctx.mlm) {
      try { out = await ctx.mlm(original, merged); } catch (error) {
        if (error?.stale) throw error;  // a newer text started: this answer is of no use, and no failure
        const why = String(error?.message || error);
        globalThis.NitpickyLLM.warnOnce(`mlm ${why}`, "Nitpicky: the masked-LM check failed, CAP1 alone is applied:", why);
      }
      ctx.trace?.step(out, "real-words");  // the browser's check replaces words only
    }
    return textStage(original, out, ctx);
  }

  return { textStage, textStageWith, capStarts, CAP1, LONE_I };
})();
