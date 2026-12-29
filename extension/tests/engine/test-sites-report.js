// The site list (check new sites by default, the on/off list, its search, remove and export).
//   node extension/tests/engine/test-sites-report.js
const assert = require("assert");
globalThis.NitpickyTools = undefined;
require("../../public/writing-tools.js");
const tools = globalThis.NitpickyTools;

// --- Check new sites by default
const allow = (host, lists) => tools.siteAllowed(host, lists);
assert.ok(allow("new.com", { siteMode: "all", paused: [], onlySites: [] }), "new sites are checked by default");
assert.ok(!allow("new.com", { siteMode: "only", paused: [], onlySites: [] }), "with the default off, a site that isn't on the list isn't checked");
assert.ok(!allow("new.com", { siteMode: "only", paused: ["old.com"], onlySites: ["on.com"] }) && allow("on.com", { siteMode: "only", paused: [], onlySites: ["on.com"] }), "and a site on the list is");
assert.ok(allow("on.com", { siteMode: "all", paused: [], onlySites: ["on.com"] }) && !allow("off.com", { siteMode: "all", paused: ["off.com"], onlySites: [] }), "with the default on, only a site turned off is skipped");
assert.ok(allow("mail.on.com", { siteMode: "only", paused: [], onlySites: ["on.com"] }), "a listed site covers its subdomains");

// --- The list: both kinds of site in one, each on or off
const lists = { siteMode: "all", paused: ["slack.com", "bank.com"], onlySites: ["docs.example.com"] };
assert.deepStrictEqual(tools.siteRows(lists), [{ site: "bank.com", on: false }, { site: "docs.example.com", on: true }, { site: "slack.com", on: false }], "sorted, on or off");
assert.deepStrictEqual(tools.siteRows({ ...lists, siteMode: "only" }).map((r) => r.on), [false, true, false], "the same rows when the default is off");
assert.deepStrictEqual(tools.siteRows(lists, "EXAMPLE").map((r) => r.site), ["docs.example.com"], "search ignores case");
assert.deepStrictEqual(tools.siteRows(lists, " bank ").map((r) => r.site), ["bank.com"], "and ignores the spaces round it");
assert.deepStrictEqual(tools.siteRows(lists, "nothing"), [], "no match, no rows");
assert.deepStrictEqual(tools.siteRows({ siteMode: "all" }), [], "a fresh install has none");

assert.deepStrictEqual(tools.setSite(lists, "slack.com", true), { paused: ["bank.com"], onlySites: ["docs.example.com", "slack.com"] }, "on moves a site to the on list");
assert.deepStrictEqual(tools.setSite(lists, "docs.example.com", false), { paused: ["slack.com", "bank.com", "docs.example.com"], onlySites: [] }, "off moves it to the off list");
assert.deepStrictEqual(tools.setSite(lists, "new.com", false), { paused: ["slack.com", "bank.com", "new.com"], onlySites: ["docs.example.com"] }, "a new site is added");
assert.deepStrictEqual(tools.setSite(tools.setSite(lists, "slack.com", true), "slack.com", true), { paused: ["bank.com"], onlySites: ["docs.example.com", "slack.com"] }, "twice is once");
assert.deepStrictEqual(tools.removeSite(lists, "slack.com"), { paused: ["bank.com"], onlySites: ["docs.example.com"] }, "remove takes it out of the off list");
assert.deepStrictEqual(tools.removeSite(lists, "docs.example.com"), { paused: ["slack.com", "bank.com"], onlySites: [] }, "and out of the on list");
assert.deepStrictEqual(tools.removeSite({ siteMode: "all", paused: ["a.com"], onlySites: ["a.com"] }, "a.com"), { paused: [], onlySites: [] }, "and out of both");
assert.strictEqual(tools.newSiteIsOn({ siteMode: "all" }), false, "a site added with the default on is a site to skip");
assert.strictEqual(tools.newSiteIsOn({ siteMode: "only" }), true, "and with the default off, a site to work on");

assert.strictEqual(tools.sitesToText(tools.siteRows(lists)), "bank.com\toff\ndocs.example.com\ton\nslack.com\toff\n", "export is one site a line with on or off");
assert.strictEqual(tools.sitesToText([]), "", "nothing to export is an empty file");
// the file shows the search too only when the caller passes the filtered rows; the export is of everything the writer set
assert.strictEqual(tools.sitesToText(tools.siteRows(lists)).split("\n").length - 1, 3);

console.log("test-sites-report: all checks passed");
