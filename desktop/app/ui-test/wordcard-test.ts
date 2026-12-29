// The word card's page tests, in headless Chrome against a stand-in for Tauri (as popup-test.ts) and for Wiktionary. Run by
// tests/wordcard-page.test.mjs (npm test). With ?shot (&theme=light|dark) it uses the real dictionary and runs no tests: the screenshots.
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../ui/theme.css";
import "../ui/scrollbars.css";
import "../../../extension/styles/motion.css";
import "../../../extension/public/icons.js";
import WordCard from "../ui/WordCard.svelte";

const params = new URLSearchParams(location.search);
const shot = params.has("shot");
const calls: [string, any][] = [];
mockIPC((cmd, args: any) => {
  calls.push([cmd, args]);
  if (cmd === "get_settings") return { wordLookup: true, readAloud: false };
  if (cmd === "get_theme") return { floating: params.get("theme") || "dark", page: null };
}, { shouldMockEvents: true });
document.documentElement.dataset.theme = params.get("theme") || "dark";

// Wiktionary's two answers for the words below. "merry" answers when the test lets it, "sad" can't be reached.
let slowReply: (() => void) | null = null;
const page = (part: string, definition: string) => Response.json({ en: [{ partOfSpeech: part, definitions: [{ definition }] }] });
if (!shot) window.fetch = async (url: any) => {
  const address = String(url);
  if (address.includes("action=parse")) return Response.json({ parse: { wikitext: /page=happy/.test(address) ? "==English==\n===Adjective===\n# x\n#: {{syn|en|glad|merry}}\n#: {{ant|en|sad}}\n" : "" } });
  if (address.endsWith("/sad")) throw new Error("offline");
  if (address.endsWith("/merry")) return new Promise<Response>((resolve) => (slowReply = () => resolve(page("Adjective", "Full of fun."))));
  if (address.endsWith("/glad")) return page("Adjective", "Pleased about something.");
  if (address.endsWith("/zzz")) return new Response("{}", { status: 404 });
  if (address.endsWith("/budget")) return page("Noun", "A plan for money.");
  return page("Adjective", "Feeling pleasure.");
};

mount(WordCard, { target: document.getElementById("app")! });

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const $ = <T extends HTMLElement = HTMLElement>(sel: string) => document.querySelector<T>(sel);
const text = () => $(".card")?.textContent?.replace(/\s+/g, " ") ?? "";
const title = () => $(".card .title strong")?.textContent ?? "";
const chip = (word: string) => [...document.querySelectorAll<HTMLButtonElement>("button.chip")].find((b) => b.textContent?.trim() === word);
const replaces = () => [...document.querySelectorAll(".replace")].map((b) => b.textContent!.trim()).join();
const swaps = () => calls.filter(([c]) => c === "swap_word").map(([, a]) => a.replacement).join();
const until = async (ok: () => unknown) => { for (let i = 0; i < 60 && !ok(); i++) await sleep(50); };
const open = async (word: string) => { await sleep(30); await emit("word-open", { word }); };

async function run() {
  const lines: string[] = [];
  const check = (name: string, ok: unknown, detail = "") => lines.push(ok ? `PASS ${name}` : `FAILED ${name} ${detail}`);
  await open("Happy");
  await until(() => chip("glad"));
  check("the card shows the word with its synonyms and opposites as buttons", chip("glad") && chip("merry") && chip("sad"), text());
  chip("glad")!.click();
  await until(() => text().includes("Pleased about something"));
  check("clicking a synonym shows what it means", title() === "glad" && text().includes("Pleased about something"), text());
  check("and changes nothing yet", !swaps(), swaps());
  check("Replace shows exactly what goes in, capitals included", replaces() === 'Replace with "Glad"', replaces());
  $(".back")!.click();
  await sleep(20);
  check("Back returns to the word", title() === "happy" && !!chip("glad"), text());
  chip("merry")!.click();
  await sleep(20);
  check("while a synonym is looked up, Back and Replace are already there", text().includes('Looking up "merry"') && !!$(".back") && replaces() === 'Replace with "Merry"', text());
  $(".back")!.click();
  slowReply?.();
  await sleep(60);
  check("a meaning that arrives after Back is not shown", title() === "happy" && !text().includes("Full of fun"), text());
  chip("sad")!.click();
  await until(() => text().includes("Couldn't reach"));
  check("a synonym that can't be looked up says so and can still replace", text().includes("Couldn't reach the dictionary") && replaces() === 'Replace with "Sad"', text());
  $(".back")!.click();
  await sleep(20);
  chip("glad")!.click();
  await sleep(40);
  $(".replace")!.click();
  await until(() => swaps());
  check("Replace asks Rust to put the synonym in", swaps() === "Glad", swaps());
  slowReply = null;
  await open("happy");
  await until(() => chip("merry"));
  chip("merry")!.click();
  await sleep(20);
  await open("budget");
  await until(() => title() === "budget");
  slowReply?.();
  await sleep(60);
  check("a new double-click drops the synonym that was still loading", title() === "budget" && !$(".back") && !text().includes("Full of fun"), text());
  const failed = lines.filter((l) => l.startsWith("FAILED")).length;
  $("#results")!.textContent = [...lines, failed ? `${failed} FAILED` : `${lines.length} passed`].join("\n");
}
if (shot) void open(params.get("shot") || "liked");
else run().catch((e) => ($("#results")!.textContent = `CRASHED ${e}`));
