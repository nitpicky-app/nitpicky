// Rule toggles (Customize rules), the browser engine's side: the ids of rules.json in its order, each rule's default, and the three
// functions every layer uses. An override map is {id: bool}; a rule's value is override ?? default; an id this file doesn't know (a rule
// removed or renamed since the setting was stored) and a value that isn't true or false are ignored. Python's twin is nitpicky_model/rules.py.
//   effective(overrides)  {id: bool} for every rule
//   normalize(overrides)  only the valid overrides that differ from the default: what goes in a message, a cache key or a hash
//   rulesHash(overrides)  "" when every rule is as shipped, else a short hash of normalize(); in the cache keys, so an answer made under
//                         other rules is never served
//   on(rules, id)         one rule's value, `rules` being any override map (or none): what the engine's layers read, once per guard
//   cardTipFor(id)        the rule's `cardTip` in rules.json (the card's Tip line), or "" when it has none or the id is not a rule's. The `tip` is for the
//                         Customize rules list only: a card never shows it, and never falls back to it
// The table below is a copy of rules.json's ids and defaults (a page script can't read a file at load); test-rules.js fails when the two
// differ (the card tips too), so a rule added to the file without a line here fails loudly. missing-words and web-words exist in the desktop app only: known
// here, and nothing in the browser reads them.
globalThis.NitpickyRules = (() => {
  const TABLE = [
    ["grammar-model", true], ["easy-model", true], ["soundalike", true], ["possessive", true], ["spelling", true], ["contractions", true],
    ["spacing", true], ["context", true], ["channel", true], ["spell-first", true], ["real-words", true], ["missing-words", true],
    ["split-stops", true], ["run-ons", true], ["long-sentences", true], ["cap1", true], ["capitals", true], ["bracket", true],
    ["title", true], ["overreg", true], ["semi", true], ["contractions-missing-apostrophe", true], ["phrases", true], ["name-capitals", true], ["split", true], ["too", true], ["dup", true], ["than", true], ["spelling-dialect", true], ["oxford-comma", false], ["no-oxford-comma", false],
    ["stray-quote", true], ["lower-guard", true], ["final-stop", true], ["chat-words", true], ["inline-code", true], ["quoted", true],
    ["names", true], ["foreign", true], ["affix", true], ["risky", true], ["web-words", true], ["abbreviations", true],
    ["identifiers", true], ["repeated-terms", true], ["dropped-g", true], ["quote-marks", true], ["dialect", true], ["references", true],
    ["change-limit", true], ["ai-words", true], ["formal-tone", true], ["word-swaps", true], ["gate-cap", true], ["gate-an", true],
    ["gate-repeat", true], ["gate-comma", true],
  ];
  const RULE_IDS = TABLE.map(([id]) => id), DEFAULTS = Object.fromEntries(TABLE), DESKTOP_ONLY = ["missing-words", "web-words"];

  const CARD_TIPS = {
    "cap1": "Only suggested when the rest of your text uses capitals. Reject it if the lowercase start is on purpose.",
    "capitals": "Only suggested when the rest of your text uses capitals. Reject it if the lowercase is your style.",
    "spelling-dialect": "This is the spelling for your dialect. Change the dialect in Settings, or turn this off in Customize rules.",
    "dialect": "Verb forms inside quotes and in dialect can be on purpose. Reject this if it is how the speaker talks.",
    "long-sentences": "Breaking up a long sentence is your call. Reject it if you want it to run on.",
  };
  const cardTipFor = (id) => (Object.hasOwn(CARD_TIPS, id) ? CARD_TIPS[id] : "");

  const on = (rules, id) => (typeof rules?.[id] === "boolean" ? rules[id] : DEFAULTS[id]);
  const effective = (overrides) => Object.fromEntries(RULE_IDS.map((id) => [id, on(overrides, id)]));
  const normalize = (overrides) => Object.fromEntries(RULE_IDS.filter((id) => on(overrides, id) !== DEFAULTS[id]).map((id) => [id, on(overrides, id)]));
  // FNV-1a over "id=0|id=1|..." of the non-default rules, in rules.json's order
  const rulesHash = (overrides) => {
    const text = Object.entries(normalize(overrides)).map(([id, v]) => `${id}=${+v}`).join("|");
    if (!text) return "";
    let h = 0x811c9dc5;
    for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193) >>> 0;
    return h.toString(16).padStart(8, "0");
  };

  return { RULE_IDS, DEFAULTS, DESKTOP_ONLY, CARD_TIPS, cardTipFor, on, effective, normalize, rulesHash };
})();
