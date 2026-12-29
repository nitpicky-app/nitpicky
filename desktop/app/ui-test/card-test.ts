// The suggestion card's page tests, in headless Chrome against a stand-in for Tauri (as popup-test.ts). Run by tests/card-page.test.mjs (npm test).
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../../../extension/styles/motion.css";
import Card from "../ui/Card.svelte";

// "Send report" posts from the page itself (ui/feedback.ts): caught here, so no test ever reaches the server.
const posted: any[] = [];
let postStatus = 201;
window.fetch = (async (_url: any, init?: any) => (posted.push(JSON.parse(init.body)), new Response(null, { status: postStatus }))) as typeof fetch;

const calls: [string, any][] = [];
let model: string | null = "standard";  // null: a model that isn't ours made the suggestion
mockIPC((cmd, args: any) => {
  if (cmd !== "card_layout") calls.push([cmd, args]);
  if (cmd === "report_facts") return { model, version: "0.1.0" };
}, { shouldMockEvents: true });
mount(Card, { target: document.getElementById("app")! });

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const $ = <T extends HTMLElement = HTMLElement>(sel: string) => document.querySelector<T>(sel);
const text = (sel = ".card") => $(sel)?.textContent?.replace(/\s+/g, " ").trim() ?? "";
const button = (name: string) => $<HTMLButtonElement>(`[data-button="${name}"] button`) ?? $<HTMLButtonElement>(`button[data-button="${name}"]`);
const click = async (name: string) => { button(name)?.click(); await sleep(60); };
const fix = { id: 7, original: "seen", replacement: "saw", reason: "Wrong verb form.", kind: "grammar", rule: "verb-form", sentence: "I seen 3 dogs.", index: 1, total: 1, how: "Click" };
const open = async (over: object = {}) => { await emit("card-open", { ...fix, ...over }); await sleep(60); };
const did = () => calls.filter(([c]) => c !== "report_facts").map(([c]) => c).join();

async function run() {
  const lines: string[] = [];
  const check = (name: string, ok: unknown, detail: unknown = "") => lines.push(ok ? `PASS ${name}` : `FAILED ${name} ${detail}`);
  await sleep(60);
  await open();
  check("the card offers Report as wrong", button("report")?.textContent?.trim() === "Report as wrong", text());
  await click("report");
  check("it shows the sentence as it will be sent, and the change", text(".preview") === "I seen [number] dogs." && text(".change") === "seen saw", text());
  check("and says what is sent", text().includes("Report this suggestion") && text().includes("Emails, links and numbers are hidden"), text());
  check("with Send report and Cancel, and nothing sent yet", button("report-send") && button("report-cancel") && !posted.length, posted.length);
  await click("report-cancel");
  check("Cancel goes back to the suggestion", button("accept") && !$(".preview") && !posted.length, text());
  await click("report");
  postStatus = 500;
  await click("report-send");
  check("a send that fails says so and can be tried again", text().includes("Couldn't send. Check your connection and try again.") && button("report-send") && !button("report-send")!.disabled, text());
  check("and nothing is listed", !calls.some(([c]) => c === "feedback_sent_add"), did());
  postStatus = 201; posted.length = 0; calls.length = 0;
  await click("report-send");
  const sent = { sentence: "I seen [number] dogs.", original: "seen", suggestion: "saw", outcome: "reported", model: "standard", source: "desktop", version: "0.1.0", rule: "verb-form" };
  check("Send report posts the masked report", JSON.stringify(posted) === JSON.stringify([sent]), JSON.stringify(posted));
  check("lists it as sent", JSON.stringify(calls.find(([c]) => c === "feedback_sent_add")?.[1]) === JSON.stringify({ report: sent }), JSON.stringify(calls));
  check("thanks, and offers Done alone", text().includes("Sent. Thank you.") && button("report-done") && !button("report-send") && !button("report-cancel"), text());
  calls.length = 0;
  await click("report-done");
  check("Done dismisses the suggestion, without a second report of a dismissal", JSON.stringify(calls) === JSON.stringify([["dismiss", { id: 7, quiet: true }], ["card_close", {}]]), JSON.stringify(calls));

  await open({ id: 8 });
  await click("report");
  await open({ id: 9 });
  check("another suggestion's card starts on the suggestion, not on the report", button("accept") && !$(".preview"), text());
  await open({ id: 10, original: "jonh", replacement: "John", sentence: "Mail jonh@example.com today.", rule: null });
  await click("report");
  check("words inside an email can't be sent, and it says why", text().includes("part of an email address or a link") && !button("report-send") && !!button("report-cancel"), text());
  model = null;
  await open({ id: 11 });
  check("a model that isn't ours has no Report as wrong", !button("report") && !!button("accept"), text());
  const failed = lines.filter((l) => l.startsWith("FAILED")).length;
  $("#results")!.textContent = [...lines, failed ? `${failed} FAILED` : `${lines.length} passed`].join("\n");
}
// ?shot: the report as it looks, for screenshots; no tests run.
if (location.search.includes("shot")) void sleep(100).then(() => open()).then(() => click("report")).then(() => emit("card-shown", { x: 0, y: 0 }));
else run().catch((e) => ($("#results")!.textContent = `CRASHED ${e}`));
