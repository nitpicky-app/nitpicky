// The suggestion card's wording and actions (ui/cardView.ts, which Card.svelte renders), on the real
// extension/public/ui-strings.json, and that the extension's copy of it (ui-strings.js, read by content.js) is the same.
// Run: npm test (node's type stripping reads the .ts).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { buttons, canAddWord, changeText, commandFor, position, cardTipFor, tipLabel, typeLabel } from "../ui/cardView.ts";

const pub = (name) => new URL(`../../../extension/public/${name}`, import.meta.url);
const strings = JSON.parse(readFileSync(pub("ui-strings.json"), "utf8"));
const fix = { id: 7, original: "teh", replacement: "the", reason: "Spelling", kind: "spelling", index: 1, total: 3, how: "Hover" };

test("the extension's copy of the strings is the JSON, word for word", () => {
  const js = readFileSync(pub("ui-strings.js"), "utf8");
  const body = js.slice(js.indexOf("globalThis.NitpickyStrings = ") + "globalThis.NitpickyStrings = ".length).trim().replace(/;$/, "");
  assert.deepEqual(JSON.parse(body), strings);
});

test("content.js takes the fix card's wording from the strings, not from literals", () => {
  const src = readFileSync(pub("content.js"), "utf8");
  assert.match(src, /NitpickyStrings/);
  assert.doesNotMatch(src, /Accept<\/button>|Dismiss<\/button>|Next\$\{icon/, "the card's buttons");
  assert.doesNotMatch(src, /grammar: "Grammar"/, "the type labels");
  assert.doesNotMatch(src, /\$\{openIndex \+ 1\} of \$\{suggestions\.length\}/, "the position");
});

test("the keys the later tasks use are there", () => {
  for (const key of ["accept", "dismiss", "next"]) assert.equal(typeof strings.card[key], "string", `card.${key}`);
  for (const key of ["rewrite", "sources", "read"]) assert.equal(typeof strings.selection[key], "string", `selection.${key}`);
  assert.ok(Object.keys(strings.word).length > 0);
  assert.deepEqual(Object.keys(strings.card.types), ["grammar", "spelling", "punctuation", "clarity", "maybe"]);
});

test("the card shows the type, the position, the change and the reason as the extension's does", () => {
  assert.equal(typeLabel("grammar"), "Grammar");
  assert.equal(typeLabel("clarity"), "Clarity");
  assert.equal(typeLabel(null), "", "a fix with no type shows none");
  assert.equal(typeLabel("something-new"), "");
  assert.equal(position(1, 3), "1 of 3");
  assert.equal(position(12, 12), "12 of 12");
  assert.deepEqual(changeText(fix), { from: "teh", to: "the", aria: "change to" });
  assert.deepEqual(changeText({ ...fix, original: "", replacement: "a" }), { from: "", to: "a", aria: "change to" }, "an insertion has nothing struck out");
  assert.equal(changeText({ ...fix, replacement: "" }).to, "(remove)", "a deletion says so");
});

test("Accept, Dismiss and, with more than one suggestion, Next, in that order and wording", () => {
  const grammar = { ...fix, kind: "grammar", original: "I has", replacement: "I have" };
  assert.deepEqual(buttons(grammar).map((b) => [b.action, b.label]), [["accept", "Accept"], ["dismiss", "Dismiss"], ["next", "Next"]]);
  assert.deepEqual(buttons({ ...grammar, total: 1 }).map((b) => b.action), ["accept", "dismiss"], "nothing to go on to");
  // A spelling suggestion for one word can go in the dictionary, between Dismiss and Next, as in the extension's card
  assert.deepEqual(buttons(fix).map((b) => [b.action, b.label]), [["accept", "Accept"], ["dismiss", "Dismiss"], ["addWord", "Add to dictionary"], ["next", "Next"]]);
  assert.deepEqual(buttons({ ...fix, total: 1 }).map((b) => b.action), ["accept", "dismiss", "addWord"]);
  assert.equal(canAddWord("spelling", "teh"), true);
  assert.equal(canAddWord("spelling", "don't"), true);
  assert.equal(canAddWord("spelling", "alot of"), false, "two words are not a word");
  assert.equal(canAddWord("spelling", ""), false);
  assert.equal(canAddWord("grammar", "teh"), false);
  assert.equal(canAddWord(null, "teh"), false);
  assert.equal(buttons(fix)[0].primary, true, "Accept is the primary button");
  assert.deepEqual(buttons(fix).slice(1).map((b) => b.primary), [false, false, false]);
});

test("the Tip line is the rule's cardTip from rules.json: shown for the rules that have one, nothing for the others, never the settings `tip`", () => {
  const rules = JSON.parse(readFileSync(pub("rules.json"), "utf8"));
  const withTip = rules.filter((r) => r.cardTip);
  assert.ok(withTip.length >= 4, "the file has card tips");
  assert.equal(tipLabel, "Tip");
  for (const r of rules) assert.equal(cardTipFor(r.id), r.cardTip ?? "", r.id);
  for (const id of ["cap1", "capitals", "spelling-dialect", "dialect"]) assert.ok(cardTipFor(id) && cardTipFor(id) !== rules.find((r) => r.id === id).tip, `${id}: its own card tip`);
  assert.doesNotMatch(cardTipFor("capitals"), /Off by default/);
  for (const none of ["spelling", "no-such-rule", "", null, undefined, "constructor", "__proto__"]) assert.equal(cardTipFor(none), "", `no Tip line for ${String(none)}`);
  // the card page and the panel's items render it from the same function, under the reason and only when it is not empty
  for (const file of ["Card.svelte", "Item.svelte"]) {
    const src = readFileSync(new URL(`../ui/${file}`, import.meta.url), "utf8");
    assert.match(src, /\{#if cardTipFor\((?:fix|item)\.rule\)\}<p class="reason tip"><strong>\{tipLabel\}:<\/strong> \{cardTipFor\((?:fix|item)\.rule\)\}<\/p>\{\/if\}/, file);
  }
  assert.match(readFileSync(new URL("../ui/Card.svelte", import.meta.url), "utf8"), /rule: fix\.rule/, "Report gets the rule");
});

test("the buttons reuse the panel's Accept and Dismiss commands, and Next is the card's own", () => {
  assert.deepEqual(commandFor("accept", fix), { command: "accept", args: { id: 7 } });
  assert.deepEqual(commandFor("dismiss", fix), { command: "dismiss", args: { id: 7 } });
  assert.deepEqual(commandFor("next", fix), { command: "card_next", args: { id: 7 } });
  assert.deepEqual(commandFor("addWord", fix), { command: "add_word", args: { id: 7 } });
});

