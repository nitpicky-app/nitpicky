// nitpicky_model/test_rules_new.py's cases, ported, plus the Python reference's outputs on a larger sample
// (fixtures/rules-new.json, nitpicky_model/export_rules_new_fixture.py). Needs the dictionary and the verb list from a model folder:
//   node extension/tests/engine/test-rules-new.js            (data/onnx/se2-heads/spelling.json and data/gector/verb-form-vocab.txt)
// The harper_demo fixture through the whole browser engine path (Chrome, models) is nitpicky_model/test_harper_demo_js.py.
const PUBLIC = require("path").join(__dirname, "..", "..", "public");
const assert = require("assert");
const fs = require("fs");
const path = require("path");
for (const f of ["ai-tells.js", "llm-engine.js", "spell.js", "text-stage.js", "rules.js", "rules-new.js", "grammar-engine.js"]) require(`../../public/${f}`);
const R = globalThis.NitpickyRulesNew, S = globalThis.NitpickySpell, G = globalThis.NitpickyGrammar, llm = globalThis.NitpickyLLM, stage = globalThis.NitpickyTextStage;
const root = path.join(PUBLIC, "..", "..");
const read = (...p) => fs.readFileSync(path.join(root, ...p), "utf8");

if (!["onnx/se2-heads/spelling.json", "gector/verb-form-vocab.txt"].every((f) => fs.existsSync(path.join(root, "data", f)))) {
  console.log("SKIPPED: needs the model files in data/ (they aren't in git)");
  process.exit(0);
}
globalThis.NITPICKY_TIER = "desk";
S.load(JSON.parse(read("data", "onnx", "se2-heads", "spelling.json")));
G.setVerbs(read("data", "gector", "verb-form-vocab.txt").split(/\s+/).filter(Boolean));
const ctx = { known: S.known, chat: S.isChat };

// the irregulars shipped in rules-new.js are shared/irregulars.json
assert.deepStrictEqual(R.irregulars(), JSON.parse(read("shared", "irregulars.json")), "irregulars.json (Python) and rules-new.js must agree");

// merge(src, src, None) with the models silent: the pre edits, the clean-ups, then too_fix (grammar-engine.js's order)
const one = (src) => R.tooFix(G.tidy(src, G.apply(src, R.preEdits(src))));
// merge(src, base, None): the model's edits that pass the gates
const mergeBase = (src, base) => {
  const spans = llm.spanEdits(src, base), garbled = R.ruleOn("gate_repeat") && spans.some((e) => R.dropsPair(src, e));  // The pair veto
  return R.tooFix(G.tidy(src, G.apply(src, (garbled ? [] : spans).filter((e) => !R.editGated(src, e)))));
};
const edited = (src, hyp) => G.apply(src, llm.suggestions(src, hyp || one(src)));
const eq = (got, want, why) => assert.strictEqual(got, want, `${why}: ${JSON.stringify(got)} !== ${JSON.stringify(want)}`);

function testBracket() {
  const fix = {
    "dr johnson(who is x and y)tried to fix the car.": "dr johnson (who is x and y) tried to fix the car.",
    "He left(and never came back)yesterday.": "He left (and never came back) yesterday.",
    "We went home(it was late)and slept.": "We went home (it was late) and slept.",
    "Mixed(a very odd case) ok.": "Mixed (a very odd case) ok.",
    "It ended (who knew why)and then began.": "It ended (who knew why) and then began.",
    "He left(and never came back) yesterday.": "He left (and never came back) yesterday.",
  };
  for (const [s, want] of Object.entries(fix)) eq(R.bracketSpace(s), want, s);
  const keep = ["word(s)", "Send the file(s) to me.", "f(x)", "print(x)", "a(1)", "Thanks :)", "1) first item\n2) second item", "(s)he said so",
    "see en.wikipedia.org/wiki/A_(b)", "See https://en.wikipedia.org/wiki/Foo_(bar baz) for more.", "Use `foo(bar baz)tried` here.",
    "The [x] box and {x} stay.", "He left (and never came back) yesterday.", "x = foo(a b);\ny = bar(c d);", "call run(a, b) now",
    "He said (who is x. y)tried it.", "It's (really) fine", "build CMS in React JSX(XML-like) for Firebase", "in kelantan( u might may not know) ok",
    "end(of the line", "line)of text", "", "()ok", "a)b c(d",
    'print("hello world")', "foo(bar baz)", "obj.method(first second)", "my_func(first second)", "echo('two words')", "call(“one two”)", "Call SizeInput(hwnd, false) first."];
  for (const s of keep) eq(R.bracketSpace(s), s, s);
}

function testTitle() {
  const fix = { "I met dr johnson today.": "I met Dr. johnson today.", "Please ask mrs Jones about it.": "Please ask Mrs. Jones about it.",
    "I think mr smith knows. He said so.": "I think Mr. smith knows. He said so.", "Then ms lee left.": "Then Ms. lee left.",
    "Call dr. Patel now.": "Call Dr. Patel now." };
  for (const [s, want] of Object.entries(fix)) eq(R.titleAbbrev(s, s), want, s);
  const keep = ["I called the dr said so.", "My dr said I should rest.", "I saw 50 ms later.", "It took a few ms longer. I waited.",
    "dr johnson came and left.", "I met Dr. Johnson today.", "I met Dr Johnson today.", "I wonder what dr said.", "Then we ate.", "I like ms-dos.",
    "I use ms Word daily.", "Our ms Teams call ran long.", "Open ms Excel now.", "Try ms PowerPoint today.", "Is ms Edge fast?"];
  for (const s of keep) eq(R.titleAbbrev(s, s), s, s);
  eq(R.titleAbbrev("then dr johnson came", "Then dr johnson came"), "Then dr johnson came", "the capitals check reads the writer's text");
}

function testOverRegular() {
  const fix = { "The company grew and many companys came.": "The company grew and many companies came.",
    "She layed it down.": "She laid it down.", "He runned home fast.": "He ran home fast.",
    "They have runned a lot.": "They have run a lot.", "I goed there.": "I went there.", "She teached me.": "She taught me.",
    "Two childs played.": "Two children played.", "Teached by wifes.": "Taught by wives.",
    "Layed out.": "Laid out.", "We buyed bread.": "We bought bread.", "I have eated.": "I have eaten." };
  for (const [s, want] of Object.entries(fix)) eq(R.overRegular(s), want, s);
  const keep = ["She learned fast.", "He hanged the picture.", "The knifes were sharp.", "see `runned` in the code", "http://x.co/runned",
    "@runned went", "#layed", "word_layed", "The children laid it down.", "Companies", "He wanna go.", "Mans world", "Then Sayd offers help.",
    "He runs with Layed Jones."];
  for (const s of keep) eq(R.overRegular(s), s, s);
  eq(R.overRegular("zzzed"), "zzzed", "the word must not be one");
  eq(R.overRegular("a thesises text"), "a theses text", "the fix must be a dictionary word");
}

// The same cases as test_rules_new.py's test_verb_forms
// test_rules_new.py's test_agree_takes_a_deletion, case for case
function testAgreeTakesADeletion() {
  let src = "Can you send me you're address?";
  const cand = { start: 16, end: 22, replacement: "your", p: 0.7, set: 3 };
  assert.deepStrictEqual(G.agree(src, { start: 15, end: 22, replacement: "" }, [cand]), { start: 16, end: 22, replacement: "your", rule: "soundalike" });
  assert.strictEqual(G.agree(src, { start: 15, end: 22, replacement: "" }, [{ ...cand, p: 0.4 }]).replacement, "");
  src = "They may end up with to have it.";
  const to = { start: 21, end: 23, replacement: "too", p: 0.7, set: 0 };
  assert.deepStrictEqual(G.agree(src, { start: 20, end: 23, replacement: "" }, [to]), { start: 20, end: 23, replacement: "" });
  src = "Send me you're you're address.";
  const twice = { start: 15, end: 21, replacement: "your", p: 0.7, set: 3 };
  assert.deepStrictEqual(G.agree(src, { start: 14, end: 21, replacement: "" }, [twice]), { start: 14, end: 21, replacement: "" });
}

function testVerbForms() {
  const fix = { "He don't know.": "He doesn't know.", "He don't know the answer.": "He doesn't know the answer.", "He don't want to go.": "He doesn't want to go.", "She dont like it.": "She doesnt like it.", "it don’t matter": "it doesn’t matter", "SHE DON'T CARE": "SHE DOESN'T CARE", "I seen it yesterday.": "I saw it yesterday.", "I seen that movie twice.": "I saw that movie twice.", "They seen it twice.": "They saw it twice.", "the man I seen": "the man I saw", "i seen u": "i saw u" };
  const keep = ["He doesn't know.", "Don't he know?", "They don't know.", "I don't know.", "Have you seen it?", "Had they seen it", "I've seen it.", "I have never seen it.", "the things I've seen", "Has she seen it?", "Was he seen leaving?", "They'd seen it.", "Having they seen it", "see `he don't` in the code", "The hedont file", "Seen it."];
  for (const [s, want] of Object.entries(fix)) eq(R.overRegular(s), want, s);
  for (const s of keep) eq(R.overRegular(s), s, s);
}

function testApplyTextAndSwitches() {
  const s = "I met dr johnson(who is x and y)tried and layed it.";
  assert.ok(Object.entries(R.RULES).every(([k, v]) => v), "all twelve rules are adopted (default on)");
  eq(R.applyText(s, s), "I met Dr. johnson (who is x and y) tried and laid it.", "all on");
  R.only(["bracket"], () => eq(R.applyText(s, s), "I met dr johnson (who is x and y) tried and layed it.", "bracket"));
  R.only(["title"], () => eq(R.applyText(s, s), "I met Dr. johnson(who is x and y)tried and layed it.", "title"));
  R.only(["overreg"], () => eq(R.applyText(s, s), "I met dr johnson(who is x and y)tried and laid it.", "overreg"));
  R.only(["bracket", "title", "overreg"], () => eq(R.applyText(s, s), "I met Dr. johnson (who is x and y) tried and laid it.", "three"));
  eq(R.applyText(s, s), "I met Dr. johnson (who is x and y) tried and laid it.", "switches put back");
}

function testGateA() {
  const label = "but I think so", sent = "but I really think this is the right way to go now.", two = "but I think so. and then more";
  const cap = (s, parts) => stage.capStarts(s, s, parts, { ...ctx, rules: R });
  const I = new Set(["i_start"]);
  R.only([], () => eq(cap(label, I), "But I think so", "off: as recorded"));
  R.only(["gate_cap"], () => {
    eq(cap(label, I), label, "a 4-word one-sentence line is a label");
    eq(cap(sent, I), "But I really think this is the right way to go now.", "a sentence");
    eq(cap(two, I), "But I think so. and then more", "CAP1 is the first word only in JS (no stops part)");
  });
  assert.ok(R.readsAsSentence("The quick brown fox jumps over it.") && !R.readsAsSentence("Tips for better sleep"));
  assert.ok(!R.readsAsSentence("- apples and pears") && R.readsAsSentence("one two three four five six seven"));
}

function testGateB() {
  const sure = { apple: "an", umbrella: "an", hour: "an", honest: "an", car: "a", university: "a", user: "a", "one-time": "a", egg: "an", European: "a", house: "a", "unanswered": "an", "unanimous": "a", "usable": "a", "FBI": "an", "MRIs": "an", "MSc": "an", "US": "a", "UFO": "a", "EU": "an", "SUV": "an", "A": "an", "B": "a", "8": "an", "11th": "an", "18,000": "an", "1st": "a", "100": "a", "80s": "an", "110": "a", "NBA": "an", "BBC": "a", "MP3": "an"};
  for (const [w, a] of Object.entries(sure)) eq(R.aAn(w), a, w);
  for (const w of ["historic", "historical", "SAT", "NATO", "SQL", "1800s", "1100", "herb", "hotel", "habitual", "heroic"]) eq(R.aAn(w), null, w);
  R.only([], () => eq(mergeBase("He saw a historic event.", "He saw an historic event."), "He saw an historic event.", "off"));
  R.only(["gate_an"], () => {
    eq(mergeBase("He saw a historic event.", "He saw an historic event."), "He saw a historic event.", "ambiguous: held");
    eq(mergeBase("He saw a apple fall.", "He saw an apple fall."), "He saw an apple fall.", "sure: kept");
    eq(mergeBase("He saw an FBI agent.", "He saw a FBI agent."), "He saw an FBI agent.", "acronym: held");
    eq(mergeBase("He is a honest man.", "He is an honest man."), "He is an honest man.", "honest: kept");
    eq(mergeBase("He is a good man.", "He is the good man."), "He is the good man.", "not an a/an edit");
  });
}

function testGateC() {
  R.only([], () => {
    eq(mergeBase("It was the the best day.", "It was the best day."), "It was the best day.");
    eq(mergeBase("I knew that that was wrong.", "I knew that was wrong."), "I knew that was wrong.");
    eq(mergeBase("She had had enough.", "She had enough."), "She had enough.");
    eq(mergeBase("It is very very good.", "It is very good."), "It is very good.");
  });
  R.only(["gate_repeat"], () => {
    eq(mergeBase("It was the the best day.", "It was the best day."), "It was the best day.");
    eq(mergeBase("We went to to the shop.", "We went to the shop."), "We went to the shop.");
    eq(mergeBase("I knew that that was wrong.", "I knew that was wrong."), "I knew that that was wrong.");
    eq(mergeBase("She had had enough.", "She had enough."), "She had had enough.");
    eq(mergeBase("It is very very good.", "It is very good."), "It is very very good.");
    eq(mergeBase("Bob and and Sue left.", "Bob and Sue left."), "Bob and Sue left.");
    // The model deleted BOTH copies of "is is" (and added "The"): none of its edits of the sentence is kept
    eq(mergeBase("Reagent really is is very nice.", "The Reagent really very nice."), "Reagent really is is very nice.");
    eq(mergeBase("Reagent really is very nice.", "The Reagent really is very nice."), "The Reagent really is very nice.", "no pair: kept");
    eq(mergeBase("It was the the best day.", "It was best day."), "It was best day.", "closed-class pair: no veto");
  });
  R.only([], () => eq(mergeBase("Reagent really is is very nice.", "The Reagent really very nice."), "The Reagent really very nice.", "off: as recorded"));
  assert.ok(["the", "to", "of", "and"].every((w) => R.CLOSED_CLASS.has(w)) && !R.CLOSED_CLASS.has("that") && !R.CLOSED_CLASS.has("had"));
}

function testGateD() {
  const cases = [["However the plan failed.", "However, the plan failed."], ["Nowadays people work from home.", "Nowadays, people work from home."],
    ["For example the dog barked.", "For example, the dog barked."],
    ["For example many people work from home now.", "For example, many people work from home now."], ["In fact really few people agreed.", "In fact, really few people agreed."]];
  const drops = [["However hard he tried it failed.", "However, hard he tried it failed."], ["However much he tried it failed.", "However, much he tried it failed."],
    ["Besides the cost it was slow.", "Besides, the cost it was slow."], ["Nowadays quickly the world moves.", "Nowadays, quickly the world moves."],
    ["In addition to the cost it was slow.", "In addition, to the cost it was slow."], ["However many people came it rained.", "However, many people came it rained."]];
  R.only([], () => { for (const [s, o] of [...cases, ...drops]) eq(mergeBase(s, o), o, "off: as recorded"); });
  R.only(["gate_comma"], () => {
    for (const [s, o] of cases) eq(mergeBase(s, o), o, s);
    for (const [s, o] of drops) eq(mergeBase(s, o), s, s);
    eq(mergeBase("But it failed, however the plan held.", "But it failed, however, the plan held."), "But it failed, however, the plan held.", "mid-sentence");
  });
}

function testSemi() {
  const fix = { "That;s where Harper comes in.": "That's where Harper comes in.", "I do not know, don;t ask.": "I do not know, don't ask.",
    "I;m here.": "I'm here.", "Then we;re done.": "Then we're done.", "They;ve left and you;ll see.": "They've left and you'll see.", "She;d go.": "She'd go." };
  const keep = ["a;b", "x;y", "Wait; next thing.", "one;two", "see `don;t` here", "it was fine ;s", "http://x.co/a;s", "Use;this now", "I said;t", "cats;s"];
  R.only([], () => { for (const s of [...Object.keys(fix), ...keep]) eq(one(s), s, "off: nothing changes"); });
  R.only(["semi"], () => {
    for (const [s, want] of Object.entries(fix)) eq(one(s), want, s);
    for (const s of keep) eq(one(s), s, s);
    eq(edited("That;s where it is."), "That's where it is.", "the voice filters let a respelling through");
    assert.deepStrictEqual(R.preEdits("x = foo;s\ny = bar;t\nz = 1;\nw = 2;"), [], "code-like text is left alone");
  });
}

// The same cases as test_rules_new.py's test_contractions_missing_apostrophe ("im" must not become "Im")
function testContractionsMissingApostrophe() {
  const fix = { "Hello there, im making a bot.": "Hello there, I'm making a bot.", "Im sure.": "I'm sure.", "I think ive seen it.": "I think I've seen it.",
    "Dont go.": "Don't go.", "We dont know.": "We don't know.", "She doesnt care, and he didnt either.": "She doesn't care, and he didn't either.",
    "It isnt fine and it wasnt fine.": "It isn't fine and it wasn't fine.", "They arent here and werent there.": "They aren't here and weren't there.",
    "You couldnt, shouldnt, wouldnt.": "You couldn't, shouldn't, wouldn't.", "We havent, she hasnt, he hadnt.": "We haven't, she hasn't, he hadn't.",
    "Youre right, theyre late, thats odd, whats up?": "You're right, they're late, that's odd, what's up?",
    "Weve seen it, youve seen it, theyve seen it.": "We've seen it, you've seen it, they've seen it.",
    "I cant go home.": "I can't go home.", "She cant stand it.": "She can't stand it.", "Cant wait!": "Can't wait!", "Why cant you come?": "Why can't you come?",
    "It wont work.": "It won't work.", "The app wont start.": "The app won't start.", "She said she wont go.": "She said she won't go.",
    "Id like a coffee.": "I'd like a coffee.", "Ok. id rather stay.": "Ok. I'd rather stay.", "Ill be there.": "I'll be there.", "Fine. ill see you.": "Fine. I'll see you.",
    "Yes and ill call you.": "Yes and I'll call you.", "Thats it. Im done and dont ask.": "That's it. I'm done and don't ask.",
    "Hello, Im here. I really dont mind.": "Hello, I'm here. I really don't mind.",
    "It still dosent work, it dosnt help and it doesent matter.": "It still doesn't work, it doesn't help and it doesn't matter.",
    "We didint go, I dident see it, I havnt been, they arnt here, we wernt there and I dnt know.":
      "We didn't go, I didn't see it, I haven't been, they aren't here, we weren't there and I don't know." };
  const keep = ["The cant of politicians is tiresome.", "His hypocritical cant went on and on.", "It was his wont to wake early.", "As was her wont, she left.",
    "He was wont to leave.", "They were wont to sing.", "Show your id at the door.", "The id and the ego.", "She felt ill today.", "An ill wind blew.",
    "Ill health followed.", "Ill people need rest.", "He was ill and tired.", "IM me later.", "DONT SHOUT.", "I cant.", "The id of the user is 5.",
    "see @dont or example.com/thats", "Use `dont` here.", "Well, we were there.", "The shell is hell, its fine.", "im.py is a file.", "im = Image.open(x)",
    "Im Wald steht ein Baum.", "A wont of habit.", "Their cant is odd.", "Political cant go on.", "See http://x.co/dont now.",
    "Ill, Bob and Eve.", "Id Software made it."];
  R.only([], () => { for (const s of [...Object.keys(fix), ...keep]) eq(one(s), s, "off: nothing changes"); });
  R.only(["contractions_missing_apostrophe"], () => {
    for (const [s, want] of Object.entries(fix)) eq(one(s), want, s);
    for (const s of keep) eq(one(s), s, s);
    eq(edited("Hello there, im making a bot."), "Hello there, I'm making a bot.", "the voice filters let it through");
    assert.deepStrictEqual(R.preEdits("x = im;\ny = dont;\nz = 1;\nw = 2;"), [], "code-like text is left alone");
  });
  // the fix wins over the capitalization edit of the model; the lower guard keeps an all-lowercase text lowercase
  const wrong = "Hello there, Im making a bot.";
  const merged = (src, hyp) => {  // easy_merge.merge: the pre edits (keeping a model capital) over the model's span edits, then the case rules
    const main = llm.spanEdits(src, hyp), pre = R.keepModelCapital(src, R.preEdits(src, undefined, /[A-Z]/.test(src)), main);
    const kept = [...pre, ...main.filter((e) => !pre.some((p) => e.start < p.end && p.start < e.end || e.start === p.start))];
    return G.caseRules(G.tidy(src, G.apply(src, kept)), /[A-Z]/.test(src), false, {}, true);
  };
  R.only(["contractions_missing_apostrophe"], () => {
    eq(merged("Hello there, im making a bot.", wrong), "Hello there, I'm making a bot.", "wins over im -> Im");
    eq(merged("Thank you. dont go.", "Thank you. Dont go."), "Thank you. Don't go.", "the model's capital stays");
    // all-lowercase text (no capital anywhere) is the writer's style: the rule is silent there
    eq(merged("hello there, im making a bot.", wrong), "hello there, im making a bot.", "lowercase text: the model's capital is lowercased again, nothing else");
    assert.deepStrictEqual(R.preEdits("i think im late", undefined, false), []);
    assert.ok(R.preEdits("i think im late", undefined, true).length);
    const s0 = "i think im late but dont worry. ive seen it.";
    eq(G.caseRules(G.tidy(s0, G.apply(s0, R.preEdits(s0, undefined, /[A-Z]/.test(s0)))), false, false, {}, true), s0, "lower guard");
    eq(G.caseRules(G.tidy("Ok i think im late.", G.apply("Ok i think im late.", R.preEdits("Ok i think im late.", undefined, true))), true, false, {}, true), "Ok I think I'm late.", "one capital anywhere");
  });
  // a fix inside a larger model edit goes into that edit: the model's stop and capital are not thrown away
  const folded = (src, hyp) => {  // easy_merge.merge with the fold
    const main = llm.spanEdits(src, hyp), [pre0, main2] = R.foldContractions(src, R.preEdits(src, undefined, /[A-Z]/.test(src)), main, []);
    const pre = R.keepModelCapital(src, pre0, main2);
    const kept = [...pre, ...main2.filter((e) => !pre.some((p) => e.start < p.end && p.start < e.end || e.start === p.start))];
    return G.caseRules(G.tidy(src, G.apply(src, kept)), /[A-Z]/.test(src), false, {}, true);
  };
  R.only(["contractions_missing_apostrophe"], () => {
    eq(folded("Yes it disappeared thats how it works.", "Yes it disappeared. Thats how it works."), "Yes it disappeared. That's how it works.", "folded");
    eq(folded("Yes it disappeared thats how it works.", "Yes it disappeared. That's how it works."), "Yes it disappeared. That's how it works.", "already there");
    eq(folded("Well, I think im late, ok.", "Well, I think I am late, ok."), "Well, I think I'm late, ok.", "the same span: the apostrophe wins");
    eq(folded("He dont like coffee.", "He doesn't like coffee."), "He doesn't like coffee.", "the model restored the apostrophe and fixed more: its edit stays");
    eq(folded("He dont like coffee.", "He don't like coffee."), "He don't like coffee.");
    eq(folded("I think ill go.", "I think you'll go."), "I think I'll go.", "another contraction over the same word does not hold the fix back");
    eq(folded("Well, I think im late, ok.", "Well, I thought we are late, ok."), "Well, I thought we are late, ok.", "a larger edit that rewrote the word keeps its edit");
    eq(folded("We moved in and the place still dosent feel like home.", "We moved in and the place still does feel like home."),
      "We moved in and the place still doesn't feel like home.", "a negation dropped: the fix wins (the meaning guard)");
  });
  R.only([], () => eq(merged("Hello there, im making a bot.", wrong), wrong, "off: the wrong edit stays"));
  assert.ok(R.RULES.contractions_missing_apostrophe, "adopted by default");
}

// As in test_rules_new.py's test_contractions_names_paths_foreign_and_toggle: no fix in another language, in a name or in a path; tied to "contractions"
function testContractionsNamesPathsForeignAndToggle() {
  const keep = ["Wir sehen uns im nächsten Jahr bei meiner Schwester.", "Ich bin im schönen Garten.", "Jony Ive designed the iPhone.", "Mr. Im said hello to me.",
    "Mr Im said hello to me.", "Dr. Im said hello to me.", "Prof Im said hello to me.", "Open C:\\Users\\im\\docs.", "Open /home/im/docs now.", "Open ~/im\\docs now."];
  R.only(["contractions_missing_apostrophe"], () => {
    for (const s of keep) eq(one(s), s, s);
    eq(one("Yeah Im fine."), "Yeah I'm fine."); eq(one("yeah Im fine."), "yeah I'm fine.");
    eq(one("Thanks Im done."), "Thanks I'm done."); eq(one("So yeah Im fine."), "So yeah I'm fine.");
    eq(one("Thank you. Dont go."), "Thank you. Don't go.", "a capital after a stop is a sentence start");
    eq(one("Hello there, im making a bot."), "Hello there, I'm making a bot.");
    // parity with test_rules_new.py's test_contractions_guard_counts_letters_only: a number sign or a unit (No: ½, km²) is not a letter, so it never makes a sentence look foreign
    eq(one("I walked 12 km² today and im tired."), "I walked 12 km² today and I'm tired."); eq(one("I ate ½ of it and im full."), "I ate ½ of it and I'm full.");
    eq(one("It was 5 m³ in total and ive checked."), "It was 5 m³ in total and I've checked.");
    // slang with a few unknown words is still English
    const slang = "I wish grogu looked cooler. I dont fw his beskar.";
    assert.ok(!S.foreign(slang), "slang is no other language");
    eq(one(slang), "I wish grogu looked cooler. I don't fw his beskar.", "slang");
    // tied to the toggle "contractions" (the older rule): off there, off here
    const off = { contractions: false };
    assert.deepStrictEqual(R.preEdits("Hello there, im making a bot.", off), []);
    assert.strictEqual(R.preEdits("Hello there, im making a bot.", { contractions: true }).length, 1);
    assert.strictEqual(R.preEdits("Hello there, im making a bot.", { "contractions-missing-apostrophe": false }).length, 0);
  });
}

function testSplit() {
  const fix = { "You shoul dn't do it.": "You shouldn't do it.", "A misspel led word.": "A misspelled word.", "What a beau tiful day.": "What a beautiful day." };
  const keep = ["We have a lot to do.", "Go in to the room.", "Every one of us.", "Then Mc Donald left.", "see `shoul d` here", "He said it to me.",
    "Hello Mr. Smith.", "the tv set", "They went to Bea Tiful Street", "we all love it so much", "e mail me", "I'd like a to go",
    "it's not tik tok but the users", "plus there's a time limit", "Ima go paint my nails", "I saw a video on yt.", "I'm gon na be there.",
    "dumb as a bag of hammers", "wait for a bus"];
  R.only(["split"], () => {
    for (const [s, want] of Object.entries(fix)) eq(one(s), want, s);
    for (const s of keep) assert.ok(one(s) === s || s === "e mail me", `${s} -> ${one(s)}`);
  });
  R.only([], () => { for (const s of Object.keys(fix)) eq(one(s), s, "off: as recorded"); });
  R.only(["split"], () => {
    eq(edited("Like you shoul dn't do it."), "Like you shouldn't do it.", "respelling");
    eq(edited("I'm sure.", "Im sure."), "I'm sure.", "an apostrophe is never lost");
    eq(edited("Me everyday I play.", "Me every day I play."), "Me everyday I play.", "a space added is not a respelling");
  });
}

function testToo() {
  const fix = { "You don't need too worry.": "You don't need to worry.", "I want too go home.": "I want to go home.", "She tried too help us.": "She tried to help us." };
  const keep = ["That is too bad.", "It costs too much.", "Me too.", "It is too long.", "I like it, too, you know.", "I like it too.", "It is too close.",
    "It is too fast.", "I want too close the door.", "She is too tired to go.", "I have too many.", "They need too, I think.", "I want too Go."];
  R.only(["too"], () => {
    for (const [s, want] of Object.entries(fix)) eq(one(s), want, s);
    for (const s of keep) eq(one(s), s, s);
  });
  R.only([], () => { for (const s of Object.keys(fix)) eq(one(s), s, "off: as recorded"); });
}

// The same cases as test_rules_new.py's test_of_off
function testOfOff() {
  const fix = { "If they kill of the main character I'm done.": "If they kill off the main character I'm done.", "Please take of your shoes.": "Please take off your shoes.",
    "Can you turn of the lights?": "Can you turn off the lights?", "We need to pay of the loan.": "We need to pay off the loan.",
    "He likes to show of his car.": "He likes to show off his car.", "They called of the wedding.": "They called off the wedding.",
    "Remember to switch of the oven.": "Remember to switch off the oven.", "Turn of the TV.": "Turn off the TV.", "I fell of my bike.": "I fell off my bike." };
  const keep = ["I would like a cup of tea.", "That was the end of the road.", "The kill of the season was great.", "She took care of the kids.",
    "We ran out of milk.", "It was kind of a long day.", "He showed some of the photos.", "The photos he took of the kids are lovely.",
    "At the turn of the century.", "A show of hands, please.", "The call of the wild.", "A set of the old keys.", "The fall of the empire.",
    "After the killing of the king.", "We need a drop of the oil.", "The pay of the workers rose."];
  R.only([], () => { for (const s of Object.keys(fix)) eq(one(s), s, "off: nothing changes"); });
  R.only(["too"], () => {
    for (const [s, want] of Object.entries(fix)) eq(one(s), want, s);
    for (const s of keep) eq(one(s), s, s);
    eq(edited("If they kill of the hero I'm done."), "If they kill off the hero I'm done.", "the voice filters let it through");
  });
}

// The same cases as test_rules_new.py's test_whose
function testWhose() {
  const fix = {"Who's car is parked outside?": "Whose car is parked outside?", "Who's car is this?": "Whose car is this?", "Who's turn is it?": "Whose turn is it?",
           "I don't know who's bag was left here.": "I don't know whose bag was left here.", "Who’s idea was this?": "Whose idea was this?",
           "Who's need is greater?": "Whose need is greater?"};
  const keep = ["Who's there is a mystery.", "Who's going is up to you.", "Who's coming?", "Who's in charge here?", "Who's the new guy?", "Who's ready is welcome.",
            "Whose car is this?", "Who's been here?", "Who's really there?", "Who's that is unclear.", "Who's asked is not the point.", "Who is car is that?"];
  for (const [s, want] of Object.entries(fix)) eq(G.apply(s, R.whoseEdits(s)), want, s);
  for (const s of keep) assert.deepStrictEqual(R.whoseEdits(s), [], s);
}

// The same cases as test_rules_new.py's test_dup and test_than
function testDup() {
  const fix = { "There are cases where the the standard checkers fail.": "There are cases where the standard checkers fail.",
    "I want to to go home.": "I want to go home.", "She bought a a car.": "She bought a car.", "It is the end of of the road.": "It is the end of the road.",
    "The the cat sat.": "The cat sat.", "Write the the, and then stop.": "Write the, and then stop.",
    "Lets see how how many it catches.": "Lets see how many it catches.", "Why why did you go?": "Why did you go?",
    "They are are ready.": "They are ready.", "It was in in the Middle East.": "It was in the Middle East.", "It is not not related.": "It is not related.", "He knows knows it.": "He knows it.", "Who who said that?": "Who said that?", "A good teacher is is also critical.": "A good teacher is also critical.", "It is a thing thing that broke.": "It is a thing that broke." };
  const keep = ["She had had enough.", "I know that that is true.", "What it is is clear.", "The way it is is fine.", "All I want is is love.", "The The are a band.", "Is is a word?", "Paris Paris is nice.",
    "the\nthe", "I like the\r\nthe", "see `the the` here", "http://x.co/the the", "very very good", "no no no", "so so", "Hello, hello.", "the, the",
    "the - the", "the  the", "to-to", "that that", "Bye bye.", "of Of", "Then we saw the The Who show.", "Turn it on on Monday.", "I logged in in Chrome yesterday.", "Come in in five minutes.", "Switch it off off the main.", "Hand it in in person.", "Look it up up there.", "Take it out out front.", "Go over over the hill.", "Stand by by the door.",
    "Turn the lights on on Monday.", "The Will will tell us.", "Say when when you're ready.", "Doctor Who who?", "How, how could you?"];
  R.only(["dup"], () => {
    for (const [s, want] of Object.entries(fix)) eq(R.dupFix(s), want, s);
    for (const s of keep) eq(R.dupFix(s), s, s);
  });
  R.only([], () => { for (const s of Object.keys(fix)) eq(R.dupFix(s), s, "off: nothing changes"); });
  assert.strictEqual(R.RULES.dup, DEFAULT_DUP, "dup default");
}

function testThan() {
  const fix = { "It is faster that Grammarly.": "It is faster than Grammarly.", "It costs more that 10 dollars.": "It costs more than 10 dollars.",
    "It works better that before.": "It works better than before.", "She is taller that Bob, and happier.": "She is taller than Bob, and happier.",
    "We need less that 5 minutes.": "We need less than 5 minutes.", "It is bigger that expected.": "It is bigger than expected.",
    "That is much cheaper that ever.": "That is much cheaper than ever.", "It saves more that 30%.": "It saves more than 30%.",
    "It is slower that Python and Ruby.": "It is slower than Python and Ruby." };
  const keep = ["It is faster that way.", "I do more that I think about it.", "Do it so that you win.", "Such that it works.", "Now that we know, go.",
    "The more that I think, the less I know.", "It is better that you go.", "It is better that Bob left early.", "Later that day we left.",
    "Earlier that year it rained.", "We want more that is good.", "He is bigger that night.", "Is it faster that you can?", "It is more that I can say.",
    "No more that 10 people came.", "Once more that Bob left.", "faster that", "see `faster that Grammarly`", "It is smaller that Anna said.",
    "The more that 10 people say so, the worse.", "It is higher that the old one is.", "Rather that Grammarly is wrong.", "Faster that Grammarly is hard.",
    "He ran faster that his brother left.", "It is better that 10 of them left.", "She is more that I know of."];
  R.only(["than"], () => {
    for (const [s, want] of Object.entries(fix)) eq(R.thanFix(s), want, s);
    for (const s of keep) eq(R.thanFix(s), s, s);
  });
  R.only([], () => { for (const s of Object.keys(fix)) eq(R.thanFix(s), s, "off: nothing changes"); });
  assert.strictEqual(R.RULES.than, DEFAULT_THAN, "than default");
}

// What Python gives (fixtures/rules-new.json): every row of each function, exactly
// As in test_rules_new.py test_misspelled_negatives: over the model's own edits
function testNegativesOverTheModel() {
  const folded = (src, hyp) => { const [pre, main] = R.foldContractions(src, R.preEdits(src), globalThis.NitpickyLLM.spanEdits(src, hyp), []);
    return G.apply(src, [...pre, ...main.filter((e) => !pre.some((p) => (e.start < p.end && p.start < e.end) || e.start === p.start))]); };
  eq(folded("She did'nt call me back.", "She did call me back."), "She didn't call me back.");
  eq(folded("She hasnot called me.", "She has hasnot called me."), "She has not called me.");
  eq(folded("She hasnot called me.", "She has has not called me."), "She has not called me.");
  eq(folded("He didnot call me back.", "He didn't call me back."), "He didn't call me back.");
}

function testEchoes() {
  const src = "Keep the receipt incase you need it.", table = [{ start: 17, end: 23, replacement: "in case" }];
  for (const [new_, want] of [["receipt in", true], ["receipt,", false], ["receipts in", false], ["receipt and", false]]) eq(R.echoes(src, { start: 9, end: 16, replacement: new_ }, table), want);
  eq(R.echoes(src, { start: 24, end: 27, replacement: "case you" }, table), true);
  eq(R.echoes("She always is late.", { start: 0, end: 3, replacement: "She is" }, []), true);
  eq(R.echoes("She late is here.", { start: 0, end: 3, replacement: "She is" }, []), false);
  eq(R.echoes("I have high standard.", { start: 2, end: 6, replacement: "have a" }, [{ start: 12, end: 20, replacement: "standards" }]), true);
  eq(R.echoes("I have high fevar.", { start: 2, end: 6, replacement: "have a" }, [{ start: 12, end: 17, replacement: "fever" }]), false);
  eq(R.echoes(src, { start: 28, end: 32, replacement: "in need" }, table), false);
}

function testFixture() {
  const rows = JSON.parse(fs.readFileSync(path.join(PUBLIC, "..", "..", "shared", "fixtures", "rules-new.json"), "utf8"));
  assert.ok(rows.text.length > 300 && rows.pre.length > 300 && rows.too.length > 200 && rows.gate.length > 50 && rows.respelled.length > 10);
  // The fixture was made with the spelling-dialect fix off (rules_new.py RULES, then default off), and the fix is now on by default
  const dialect = R.RULES.spelling_dialect;
  R.RULES.spelling_dialect = false;
  try { fixtureRows(rows); } finally { R.RULES.spelling_dialect = dialect; }
}

function fixtureRows(rows) {
  for (const [w, fix] of Object.entries(rows.negative)) assert.strictEqual(globalThis.NitpickyLLM.misspelledNegative(w), fix, `misspelledNegative ${w}`);
  for (const { src, caps, expected } of rows.phrases) assert.deepStrictEqual(R.phraseEdits(src, { "name-capitals": true }, caps), expected, `phraseEdits ${JSON.stringify(src)}`);
  assert.deepStrictEqual(JSON.parse(R.phrasesJson()), JSON.parse(read("shared", "phrases.json")), "phrases.json and rules-new.js must agree: python -m nitpicky_model.export_dialect");
  for (const { src, out, expected } of rows.text) eq(R.applyText(src, out), expected, `applyText ${JSON.stringify(src)}`);
  for (const { src, expected } of rows.pre) assert.deepStrictEqual(R.preEdits(src).map(({ rule, ...e }) => e), expected, `preEdits ${JSON.stringify(src)}`);  // the fixture's edits have no rule id
  for (const { src, edit, expected } of rows.mend) eq(R.mend(src, [edit])[0].replacement, expected, `mend ${JSON.stringify([src, edit])}`);
  for (const { src, edit, expected } of rows.held) eq(R.held(src, edit), expected, `held ${JSON.stringify([src, edit])}`);
  for (const { src, expected } of rows.too) eq(R.tooFix(src), expected, `tooFix ${JSON.stringify(src)}`);
  for (const { src, expected } of rows.dup) eq(R.only(["dup"], () => R.dupFix(src)), expected, `dupFix ${JSON.stringify(src)}`);
  for (const { src, expected } of rows.than) eq(R.only(["than"], () => R.thanFix(src)), expected, `thanFix ${JSON.stringify(src)}`);
  for (const { src, edit, expected } of rows.gate) eq(R.editGated(src, edit), expected, `editGated ${JSON.stringify([src, edit])}`);
  for (const { old, neu, expected, only } of rows.respelled) {
    const got = only ? R.only([only], () => R.respelled(old, neu)) : R.respelled(old, neu);
    eq(got, expected, `respelled ${JSON.stringify([old, neu, only])}`);
  }
  for (const { line, expected } of rows.sentence) eq(R.readsAsSentence(line), expected, `readsAsSentence ${JSON.stringify(line)}`);
  for (const { word, expected } of rows.an) eq(R.aAn(word), expected, `aAn ${word}`);
  for (const { src, expected } of rows.articles) eq(R.applyText(src, src), expected, `articles ${JSON.stringify(src)}`);
}

// CAP1 is off for a folder without the masked-LM files (Light): text-stage.js skips it when ctx.cap1 is false; Standard still capitalizes
function testLightNoCap() {
  const s = "but also I wanted to tell you about the old garden.";
  const on = stage.textStage(s, s, { ...ctx, rules: R }), off = stage.textStage(s, s, { ...ctx, rules: R, cap1: false });
  eq(on, "But also I wanted to tell you about the old garden.", "Standard: the message start gets its capital");
  eq(off, s, "Light: none");
  eq(stage.textStage(s, s, ctx), on, "no cap1 key = on (as before)");
  // Light still gets the text rules
  const t = "Then dr Jones layed it down.";
  eq(stage.textStage(t, t, { ...ctx, rules: R, cap1: false }), "Then Dr. Jones laid it down.", "the text rules run without CAP1");
}

// Flag 9 ("capitals") ported to grammar-engine.js caseRules; test_rules_new.py's test_capitals_flag_9, case for case
function testCapitals() {
  const on = { capitals: true }, run = (t, caps, after, rules, tidy) => G.caseRules(t, caps, after, rules, true, tidy);
  const s = "I went home. then i slept. and i'm tired";
  eq(run(s, true, false, {}), "I went home. Then I slept. And I'm tired", "on as shipped");
  eq(run(s, true, false, on), "I went home. Then I slept. And I'm tired");
  eq(run("the branches just as you would", true, false, on), "the branches just as you would", "the text's first word is left");
  eq(run("the branches", true, true, on), "The branches", "a sentence after a stop");
  eq(run("see e.g. this one. ok", true, false, on), "see e.g. this one. Ok", "not after e.g., but after a real stop");
  eq(run("We met Dr. smith there. so what", true, false, on), "We met Dr. smith there. So what");
  eq(run("hello. www.site.com is up", true, false, on), "hello. www.site.com is up", "a link stays");
  eq(run("lol i think so. then i left", false, false, on), "lol i think so. then i left", "no capitals in the text: chat stays");
  eq(run("i think so", true, false, on), "I think so");
  for (const same of ["Read this. http://example.com is up", "It is an experim. and more", "All that. etc.", "It is on the site. . . and more", "Is it good? lol yes", "Fa una dinar a casa! i seguim amb la feina", "The film Supernatural i Fringe"])
    eq(run(same, true, false, on), same, "a link, a short form, another language, a name");
  eq(run("it was so good. then we left", true, false, on, G.tidyCaps("omg NO. it was so good. then we left")), "it was so good. then we left", "one loud word is no use of capitals");
  eq(run("my friend Ahmed said i should go. he left", true, false, on, false), "my friend Ahmed said I should go. he left");
  assert.ok(G.tidyCaps("Hello there") && G.tidyCaps("well, I left") && !G.tidyCaps("we saw NASA"));
  eq(run(s, true, false, { capitals: false }), s);
}

const DEFAULT_DUP = true, DEFAULT_THAN = true;  // as in rules_new.py RULES
const tests = { testBracket, testTitle, testOverRegular, testVerbForms, testAgreeTakesADeletion, testApplyTextAndSwitches, testGateA, testGateB, testGateC, testGateD, testSemi, testContractionsMissingApostrophe, testContractionsNamesPathsForeignAndToggle, testSplit, testToo, testOfOff, testWhose, testDup, testThan,
  testNegativesOverTheModel, testEchoes, testFixture, testLightNoCap, testCapitals };
for (const [name, f] of Object.entries(tests)) { f(); console.log("ok", name); }
console.log("ALL CHECKS PASSED");
