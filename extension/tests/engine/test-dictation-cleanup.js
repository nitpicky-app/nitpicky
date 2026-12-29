// Clean-up B in the browser engine, without a browser.
//   node extension/tests/engine/test-dictation-cleanup.js
//     rule assertions, the grammar filter (a stand-in grammar function), and the 200 sentences of shared/fixtures/dictation-cleanup.jsonl (the bars).
//   node extension/tests/engine/test-dictation-cleanup.js --cleanup in.json out.json
//     a list of texts in, the cleaned texts (level b, no grammar) out: what nitpicky_model/test_dictation_parity.py compares with the Python reference.
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
globalThis.NitpickyDictation = undefined;
require("../../public/dictation-cleanup.js");
const { clean, liveTidy, commands, layout, finish, dictate, GRAMMAR_KINDS } = globalThis.NitpickyDictation;
// A row of shared/fixtures/dictation-commands.jsonl with its defaults: what every engine runs.
const rowCase = (r) => ({ text: r.text, prev: r.prev || "", before: r.before || "", layout: r.layout === true, dialect: r.dialect || "us" });

(async () => {
  const cli = process.argv.indexOf("--cleanup");
  if (cli >= 0) {
    const texts = JSON.parse(fs.readFileSync(process.argv[cli + 1], "utf8"));
    const out = [];
    for (const t of texts) out.push(await clean(t, "b", null));
    fs.writeFileSync(process.argv[cli + 2], JSON.stringify(out));
    return;
  }
  const dc = process.argv.indexOf("--dictate");  // a list of {text, prev, before, layout, dialect} in, the results of clean-up b then the command layer out
  if (dc >= 0) {
    const cases = JSON.parse(fs.readFileSync(process.argv[dc + 1], "utf8")), out = [];
    for (const c of cases) out.push(await dictate(c.text, { level: "b", prev: c.prev, before: c.before, layout: c.layout, dialect: c.dialect }));
    fs.writeFileSync(process.argv[dc + 2], JSON.stringify(out));
    return;
  }
  const lc = process.argv.indexOf("--livetidy");
  if (lc >= 0) {
    const texts = JSON.parse(fs.readFileSync(process.argv[lc + 1], "utf8"));
    fs.writeFileSync(process.argv[lc + 2], JSON.stringify(texts.map(liveTidy)));
    return;
  }
  const b = (t) => clean(t, "b");
  assert.strictEqual(liveTidy("um so I think uh we should go"), "so I think we should go");
  assert.strictEqual(liveTidy("I I think the the plan works"), "I think the plan works");
  assert.strictEqual(liveTidy("I think, um, we should"), "I think, we should");
  assert.strictEqual(liveTidy("that that is fine"), "that that is fine");
  assert.strictEqual(liveTidy("meet on Tuesday, no, Wednesday"), "meet on Tuesday, no, Wednesday");
  assert.strictEqual(liveTidy("so I think um"), "so I think");
  assert.strictEqual(await b("um so I think uh we should go"), "So I think we should go");
  assert.strictEqual(await b("I I think the the plan works"), "I think the plan works");
  assert.strictEqual(await b("that that is fine"), "that that is fine");
  assert.strictEqual(await b("very very good"), "very very good");
  assert.strictEqual(await b("meet on Tuesday, no, Wednesday"), "Meet on Wednesday");
  assert.strictEqual(await b("call me at five, I mean six"), "Call me at six");
  assert.strictEqual(await b("I said no, Tuesday works"), "I said no, Tuesday works");
  assert.strictEqual(await b("This is wrong. Scratch that. This is right."), "This is right.");
  // Speech-model punctuation (Speech-punct): commas inside a stutter, commas or a stop around "no", "sorry", "I mean". Same forms as test_dictation.py.
  const speech = {
    "I, I think we should go": "I think we should go",
    "Please put the, the keys in the drawer.": "Please put the keys in the drawer.",
    "I, I, I really need a break.": "I really need a break.",
    "I need a, a pencil.": "I need a pencil.",
    "Meet on Tuesday, no Wednesday.": "Meet on Wednesday.",
    "Meet on Tuesday, no, Wednesday.": "Meet on Wednesday.",
    "The deadline is in March, sorry April.": "The deadline is in April.",
    "I'll take the train, no the bus.": "I'll take the bus.",
    "Please book the room for Monday. Sorry, Wednesday.": "Please book the room for Wednesday.",
    "The package is under the desk. No, the table.": "The package is under the table.",
    "I'll see you tomorrow. I mean Friday.": "I'll see you Friday.",
    "I, I will send it to John. No, Michael.": "I will send it to Michael.",
    "This is wrong, scratch that, this is right.": "This is right.",
  };
  for (const [t, want] of Object.entries(speech)) assert.strictEqual(await b(t), want, t);
  for (const t of ["Can you, you hear me?", "Thank you, you were great.", "I like it, it works.", "She was too weary to do more than she just had to, to keep living.", "That, that's fine.", "What it is, is a mess.", "I, I mean, it's fine.",
    "You and I, I mean it.", "No, I mean it.", "I like dogs, no cats.", "Tell Mark no, Peter will do it.", "Buy milk no oats.", "Pick Tuesday, no Wednesday works for me.",
    "The answer is no. Wednesday doesn't work either.", "I spoke with Anna. Sorry, Peter, I can't help.", "Take the report. No, the summary is fine.",
    // Cases found in review
    "I told you you were right.", "Did I tell you you look great?", "What it is is a mess.", "Come in in a minute.", "Come in, in a minute.", "Log in, in the top right corner.", "Thanks, Anna. Sorry Ben.", "I can't make dinner with Lisa. Sorry Tom.", "The party starts at eight. No one.", "Plan A, a cheaper one."]) {
    assert.strictEqual(await b(t), t, t);
  }
  assert.strictEqual(liveTidy("I, I think we should go"), "I think we should go");
  assert.strictEqual(liveTidy("put the, the keys in the drawer"), "put the keys in the drawer");
  for (const t of ["Thank you, you were great", "I, I mean, it's fine", "meet on Tuesday, no Wednesday"]) assert.strictEqual(liveTidy(t), t, t);
  assert.strictEqual(await clean("um so I I think", "a"), "um so I I think", "level a returns the input");

  assert.strictEqual(GRAMMAR_KINDS.length, 5);
  const rules = JSON.parse(fs.readFileSync(path.join(PUBLIC, "rules.json"), "utf8")).map((r) => r.id);
  for (const k of GRAMMAR_KINDS) assert.ok(rules.includes(k), `${k} is a rules.json id`);
  for (const k of ["cap1", "run-ons", "split-stops", "long-sentences", "formal-tone", "ai-words", "word-swaps"]) assert.ok(!GRAMMAR_KINDS.includes(k));
  const seen = [];
  const grammar = async (text) => {
    seen.push(text);
    const at = (w) => text.toLowerCase().indexOf(w);
    return [
      { start: at("teh"), end: at("teh") + 3, replacement: "The", rule: "spelling" },
      { start: at("big"), end: at("big") + 3, replacement: "substantial", rule: "word-swaps" },
      { start: at("also"), end: at("also") + 4, replacement: "furthermore", rule: "ai-words" },
      { start: 0, end: 1, replacement: "X", rule: null },
    ];
  };
  assert.strictEqual(await clean("um teh big plan is also fine", "b", grammar), "The big plan is also fine");
  assert.deepStrictEqual(seen, ["Teh big plan is also fine"]);
  assert.strictEqual(await clean("um teh big plan", "a", grammar), "um teh big plan");
  assert.strictEqual(await clean("teh plan", "b"), "teh plan");

  // Voice commands and email layout (Layer 1): the same rules as test_dictation_commands.py.
  assert.strictEqual(await clean("I saw Mr Smith yesterday.", "b"), "I saw Mr. Smith yesterday.");
  assert.strictEqual(await clean("I saw Mr. Smith yesterday.", "b", null, "uk"), "I saw Mr Smith yesterday.");
  assert.strictEqual(await clean("I saw Dr Smith yesterday.", "b", null, "au"), "I saw Dr Smith yesterday.");
  assert.strictEqual(await clean("I saw Dr Smith yesterday.", "b", null, "ca"), "I saw Dr. Smith yesterday.");
  assert.strictEqual(await clean("Mr. um smith will join.", "b"), "Mr. smith will join.");
  assert.strictEqual(await clean("I saw Mr Smith yesterday.", "a"), "I saw Mr Smith yesterday.");
  assert.strictEqual(await clean("Scratch that. Let's meet at one.", "b"), "Scratch that. Let's meet at one.");
  for (const t of ["Tell him to delete that file.", "I started a new paragraph.", "Can you delete that?", "Delete the old file."]) {
    const r = commands(t, "Earlier text.");
    assert.deepStrictEqual([r.text, r.prev, r.notes, r.undo], [t, "Earlier text.", [], false], t);
  }
  let r = commands("I love you all. Delete everything after love. See you soon.", "");
  assert.deepStrictEqual([r.text, r.notes], ["I love. See you soon.", ["Deleted 'you all'"]]);
  assert.deepStrictEqual(r.undone, { text: "I love you all. See you soon.", prev: "" });
  r = commands("Delete everything after love.", "I love you all.");
  assert.deepStrictEqual([r.text, r.prev], ["", "I love."]);
  assert.strictEqual(commands("Delete tomorrow.", "Meet me tomorrow. Bring a pen tomorrow.").prev, "Meet me tomorrow. Bring a pen.");
  r = commands("I love it. Delete everything after love.", "We love you all. Love is great.");
  assert.deepStrictEqual([r.text, r.prev], ["I love.", "We love you all. Love is great."]);
  r = commands("Delete everything after love.", "Nothing here.");
  assert.deepStrictEqual([r.text, r.prev, r.notes, r.undone], ["", "Nothing here.", ["Couldn't find 'love'"], null]);
  r = commands("I like cats. Replace birds with fish.", "");
  assert.deepStrictEqual([r.text, r.notes], ["I like cats. Replace birds with fish.", []]);
  assert.deepStrictEqual(commands("Delete that.", "This is a very long sentence that goes on and on.").notes, ["Deleted 'This is a very long sentenc…'"]);
  assert.strictEqual(commands("I love you all. Delete that. Undo.", "").text, "I love you all.");
  assert.strictEqual(commands("A. B. Delete that. Delete that. Undo that.", "").text, "A.");
  r = commands("Undo.", "Hello.");
  assert.deepStrictEqual([r.undo, r.text, r.prev], [true, "", "Hello."]);
  r = commands("Delete that.", "Hello there.");
  assert.deepStrictEqual([r.prev, r.undone], ["", { text: "", prev: "Hello there." }]);
  assert.strictEqual(commands("Just a sentence.", "Hello.").undone, null);
  r = finish("Delete that.", { level: "a", prev: "Hello.", layout: true });
  assert.deepStrictEqual([r.text, r.prev, r.notes, r.undone], ["Delete that.", "Hello.", [], null]);
  assert.strictEqual(finish("Hi John how are you", { level: "a", layout: true }).text, "Hi John how are you");
  assert.strictEqual(layout("Hi John how are you", "", true).text, "Hi John,\n\nHow are you");
  assert.strictEqual(layout("Hi John how are you", "Subject", true).text, "Hi John how are you");
  assert.strictEqual(layout("Hi John how are you", "", false).text, "Hi John how are you");
  assert.deepStrictEqual(layout("Hi John how are you", "", true).notes, ["Laid out as an email"]);
  assert.strictEqual(layout("See you then. Thanks, Anna.", "x", true).text, "See you then.\n\nThanks,\nAnna");
  assert.strictEqual(layout("See you then. Thanks for the help.", "x", true).text, "See you then. Thanks for the help.");
  assert.strictEqual(layout("Thanks Anna.", "", true).text, "Thanks Anna.");
  assert.strictEqual(layout("Looking forward to it. Best.", "x", true).text, "Looking forward to it. Best.");
  r = finish("Hi John how are you", { level: "b", layout: true });
  assert.deepStrictEqual([r.notes, r.undone], [["Laid out as an email"], { text: "Hi John how are you", prev: "" }]);

  const cmdRows = fs.readFileSync(path.join(PUBLIC, "../../shared/fixtures/dictation-commands.jsonl"), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
  let same2 = 0, kept2 = 0, changed2 = 0, exact2 = 0;
  const wrong = [];
  for (const row of cmdRows) {
    const c = rowCase(row), got = await dictate(c.text, { level: "b", prev: c.prev, before: c.before, layout: c.layout, dialect: c.dialect });
    const ok = got.text === row.expected && got.prev === (row.expected_prev ?? c.prev) && got.undo === (row.undo === true) && (!row.notes || JSON.stringify(got.notes) === JSON.stringify(row.notes));
    if (row.kind === "nocommand") { same2++; kept2 += ok && !got.notes.length && got.undone === null; } else { changed2++; exact2 += ok; }
    if (!ok) wrong.push([row.id, row.text, got.text, got.prev, got.notes]);
  }
  console.log(`commands exact ${exact2}/${changed2}, must-not-trigger unchanged ${kept2}/${same2}`);
  assert.ok(cmdRows.length >= 120 && same2 >= 40 && kept2 === same2 && exact2 >= 0.95 * changed2, JSON.stringify(wrong));

  const rows = fs.readFileSync(path.join(PUBLIC, "../../shared/fixtures/dictation-cleanup.jsonl"), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
  let ok = 0, kept = 0, changed = 0, same = 0;
  for (const r of rows) {
    const got = await b(r.text);
    if (r.kind === "unchanged") { same++; kept += got === r.text; } else { changed++; ok += got === r.expected; }
  }
  console.log(`expected exact ${ok}/${changed}, unchanged ${kept}/${same}`);
  assert.ok(changed === 150 && same === 50 && ok >= 135 && kept === 50, "the set bars");
  console.log("ok test-dictation-cleanup");
})().catch((e) => { console.error(e); process.exit(1); });
