import "../../styles/tokens.css";
import "../../styles/motion.css";
import "../../styles/base.css";
import { followTheme } from "../../lib/theme";

// Start the desktop app, in a tab of its own (the popup opens it): this page goes to nitpicky://start, which the installer
// registers, so Chrome asks "Open Nitpicky?" here; the navigation never lands, so the page stays and asks the worker for the
// desktop's status once a second for up to 20 s. Its own tab: the writer's tab is never navigated (no "Leave site?"), and the
// wait goes on when the popup closes at the prompt. start-test.js stands in for the link and shortens the waits.
followTheme();
const test = (globalThis as any).NitpickyStartTest ?? {};
const open: (url: string) => void = test.open ?? ((url) => { location.href = url; });
const every: number = test.every ?? 1000, closeAfter: number = test.closeAfter ?? 1500;
const say = document.getElementById("say")!, failed = document.getElementById("failed")!, fix = document.getElementById("fix")!;

let attempt = 0;
async function start() {
  const mine = ++attempt;
  say.textContent = "Starting the desktop app…";
  say.dataset.activity = "loading";
  // Some browsers require a gesture in this tab. Keep Try again available while polling.
  failed.hidden = false;
  fix.hidden = true;
  open("nitpicky://start");
  for (let i = 0; i < 20; i++) {
    await new Promise((resolve) => setTimeout(resolve, every));
    if (mine !== attempt) return;
    const desk = (await chrome.runtime.sendMessage({ type: "nitpicky-status" }).catch(() => null))?.desk;
    if (mine !== attempt) return;
    say.dataset.activity = "working";
    if (desk?.present || desk?.notice) delete say.dataset.activity;
    if (desk?.present) { failed.hidden = true; say.textContent = "The desktop app is running."; setTimeout(() => window.close(), closeAfter); return; }
    if (desk?.notice) { say.textContent = desk.notice; failed.hidden = fix.hidden = false; return; }  // it runs, with no grammar model to check with
  }
  delete say.dataset.activity;
  say.textContent = "The desktop app didn't start. Is it installed?";
  failed.hidden = fix.hidden = false;
}

document.getElementById("again")!.addEventListener("click", start);
document.getElementById("close")!.addEventListener("click", () => window.close());
start();
