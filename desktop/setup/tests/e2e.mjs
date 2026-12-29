// A real install, update, cancel and uninstall on this machine with the real setup window, under a TEST product (the --test-product build:
// --test-root / --test-id put every folder, shortcut and registry key under a temp root and `Software\NitpickyTest\<id>`), so the writer's
// own Nitpicky is never read or written. The app is a stand-in (examples/stand_in.rs), except one run with the real release exe to prove
// the payload round-trips. The window is driven through WebView2's debugging port. It opens windows for a few minutes:
//   node desktop/setup/tests/e2e.mjs [--real-app <path to nitpicky-app.exe>] [--shots <folder>]
// Everything it makes (files, registry keys, processes it started) is removed at the end, also when it fails.
import { execFileSync, spawn } from "node:child_process";
import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { connect, pageHelpers } from "./harness.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const setupDir = path.join(here, "..");
const arg = (f) => { const i = process.argv.indexOf(f); return i >= 0 ? process.argv[i + 1] : undefined; };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const realApp = path.resolve(arg("--real-app") ?? path.join(setupDir, "..", "target", "release", "nitpicky-app.exe"));
const shots = arg("--shots");

const work = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-setup-e2e-"));
const id = `e2e${process.pid}`;
const root = path.join(work, "root"); // the test product's folders; setup must not create it before Install
const regRoot = `HKCU\\Software\\NitpickyTest\\${id}`;
const P = { install: path.join(root, "install"), startMenu: path.join(root, "start-menu"), desktop: path.join(root, "desktop"), data: [path.join(root, "appdata"), path.join(root, "localappdata")], name: `NitpickyTest-${id}`, exe: "nitpicky-test-app.exe" };
const children = new Set();
const log = (...a) => console.log("e2e:", ...a);

const reg = (args) => { try { return execFileSync("reg", args, { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }); } catch { return null; } };
const regValue = (key, name) => { const out = reg(["query", `${regRoot}\\${key}`, name === "" ? "/ve" : "/v", ...(name === "" ? [] : [name])]); const m = out && out.split(/\r?\n/).find((l) => /REG_/.test(l)); return m ? m.trim().split(/\s{2,}/).slice(2).join("  ") : null; };
const regHas = (key) => reg(["query", `${regRoot}\\${key}`]) !== null;
const lnkTarget = (f) => execFileSync("powershell", ["-NoProfile", "-Command", `(New-Object -ComObject WScript.Shell).CreateShortcut('${f}').TargetPath`], { encoding: "utf8" }).trim();
const alive = (pid) => execFileSync("tasklist", ["/FI", `PID eq ${pid}`, "/NH"], { encoding: "utf8" }).includes(String(pid));
const pidsNamed = (prefix) => execFileSync("tasklist", ["/NH", "/FO", "CSV"], { encoding: "utf8" }).split(/\r?\n/).map((l) => l.split('","')).filter((c) => c[0]?.replace(/^"/, "").toLowerCase().startsWith(prefix)).map((c) => Number(c[1]));
const sha = (f) => crypto.createHash("sha256").update(fs.readFileSync(f)).digest("hex");

function build(version, appExe, out) {
  execFileSync("node", [path.join(setupDir, "scripts", "build-setup.mjs"), "--test-product", "--no-app-build", "--app-exe", appExe, "--version", version, "--out", out], { stdio: ["ignore", "ignore", "inherit"] });
  return path.join(out, `Nitpicky-Setup-TEST-${version}.exe`);
}

let port = 9400 + (process.pid % 400);
/** Starts a setup exe (its pid is ours to end) with the test product and WebView2's debugging port; returns its page. */
async function launch(exe, args = [], { dark } = {}) {
  const p = ++port;
  const child = spawn(exe, [...args, "--test-root", root, "--test-id", id], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${p}` }, stdio: "ignore" });
  children.add(child);
  child.exited = new Promise((r) => child.once("exit", r));
  const { cdp, ws } = await connect(p, () => child.kill(), 150);
  if (dark !== undefined) await cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" }] });
  const page = pageHelpers(cdp);
  page.child = child;
  page.close = () => { try { ws.close(); } catch {} };
  await page.until("document.querySelector('h1') !== null", "the first page", 20000);
  return page;
}
const h1 = (page, text) => page.until(`document.querySelector('h1')?.innerText === ${JSON.stringify(text)}`, `the page "${text}"`, 20000);
const snap = (page, name) => shots && page.shot(path.join(shots, `${name}.png`));

async function main() {
  // Payloads: the stand-in app at 0.1.0 and 0.2.0, and the real release exe at 0.3.0.
  const bin = path.join(work, "bin");
  fs.mkdirSync(bin);
  const standIn = path.join(bin, "nitpicky-test-app.exe");
  execFileSync("rustc", ["-O", "--edition", "2021", path.join(setupDir, "src-tauri", "examples", "stand_in.rs"), "-o", standIn], { stdio: ["ignore", "ignore", "inherit"] });
  log("building the test setup exes (a few minutes the first time)");
  const v1 = build("0.1.0", standIn, path.join(work, "v1"));
  const v2 = build("0.2.0", standIn, path.join(work, "v2"));
  assert.ok(fs.existsSync(realApp), `the real app's exe is needed for the payload run: ${realApp}`);
  fs.copyFileSync(realApp, path.join(bin, "nitpicky-app.exe"));
  const v3 = build("0.3.0", path.join(bin, "nitpicky-app.exe"), path.join(work, "v3"));
  // The installed app's name is the manifest's main exe, so the real-exe run installs `nitpicky-app.exe` beside the stand-in's (see step 6).

  // 1. First page: nothing written before Install.
  let page = await launch(v1, [], { dark: false });
  await h1(page, "Install Nitpicky");
  const text = await page.text();
  assert.match(text, /Install location/);
  assert.ok(text.includes(P.install), `the default folder is shown (${P.install})`);
  assert.deepEqual(await page.eval(`[...document.querySelectorAll("input[type=checkbox]")].map((b) => b.checked)`), [true, false]);
  await sleep(1500);
  assert.ok(!fs.existsSync(root), "nothing written before Install: the test root does not exist");
  assert.ok(reg(["query", regRoot]) === null, "nothing written before Install: no registry key");
  await snap(page, "real-1-welcome-light");
  // 2. Install with the desktop box ticked.
  await page.click("Add a desktop shortcut");
  await page.click("Install");
  await h1(page, "Nitpicky is installed");
  await snap(page, "real-3-done-light");
  assert.deepEqual(fs.readdirSync(P.install).sort(), ["NOTICE-SCOWL.txt", "NOTICE-WordNet.txt", "nitpicky-test-app.exe", "uninstall.exe"]);
  assert.equal(sha(path.join(P.install, P.exe)), sha(standIn), "the app's exe is byte for byte the payload's");
  assert.ok(fs.statSync(path.join(P.install, "uninstall.exe")).size < 5_000_000, "the uninstaller is the setup without its payload");
  assert.equal(regValue("Uninstall", "DisplayVersion"), "0.1.0");
  assert.equal(regValue("Uninstall", "Publisher"), "Nitpicky test");
  assert.equal(regValue("Uninstall", "DisplayIcon"), `"${path.join(P.install, P.exe)}"`);
  assert.equal(regValue("Uninstall", "UninstallString"), `"${path.join(P.install, "uninstall.exe")}" --uninstall`);
  assert.equal(regValue("Run", P.name), `"${path.join(P.install, P.exe)}"`);
  assert.equal(regValue("Classes\\nitpicky-test\\shell\\open\\command", ""), `"${path.join(P.install, P.exe)}" "%1"`);
  assert.equal(lnkTarget(path.join(P.startMenu, `${P.name}.lnk`)).toLowerCase(), path.join(P.install, P.exe).toLowerCase());
  assert.equal(lnkTarget(path.join(P.desktop, `${P.name}.lnk`)).toLowerCase(), path.join(P.install, P.exe).toLowerCase());
  log("1-2 ok: first page writes nothing; install writes files, shortcuts and registry entries");
  // Open Nitpicky starts the app with --after-setup and ends setup.
  await page.click("Open Nitpicky");
  await Promise.race([page.child.exited, sleep(10000)]);
  assert.ok(!alive(page.child.pid), "setup ended after Open Nitpicky");
  for (let i = 0; i < 50 && !fs.existsSync(path.join(P.install, "stand-in-args.txt")); i++) await sleep(100);
  assert.equal(fs.readFileSync(path.join(P.install, "stand-in-args.txt"), "utf8"), "--after-setup");
  fs.rmSync(path.join(P.install, "stand-in-args.txt"));
  page.close();

  // 3. Update (0.2.0) while the app runs: Cancel on the "open" page changes nothing; then Close Nitpicky and it goes on.
  const running = spawn(path.join(P.install, P.exe), ["--stay"], { stdio: "ignore" });
  children.add(running);
  await sleep(500);
  assert.ok(alive(running.pid));
  page = await launch(v2, [], { dark: false });
  await h1(page, "Update Nitpicky");
  assert.match(await page.text(), /Nitpicky 0\.1\.0 is installed\. This updates it to 0\.2\.0\./);
  assert.ok(!(await page.eval(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "Change")`)), "no Change in an update");
  assert.deepEqual(await page.eval(`[...document.querySelectorAll("input[type=checkbox]")].map((b) => b.checked)`), [true, true], "the boxes show what is there now");
  await snap(page, "real-4-update-light");
  await page.click("Update");
  await h1(page, "Nitpicky is open");
  assert.match(await page.text(), /Nitpicky is open\. Close it to continue\./);
  await snap(page, "real-2c-open-light");
  await page.click("Cancel");
  await h1(page, "Update Nitpicky");
  assert.match(await page.text(), /Setup was cancelled\. Nothing was changed\./);
  assert.equal(regValue("Uninstall", "DisplayVersion"), "0.1.0", "cancelled: still 0.1.0");
  assert.ok(alive(running.pid), "cancelled: the app was not touched");
  await page.click("Update");
  await h1(page, "Nitpicky is open");
  await page.click("Close Nitpicky");
  await h1(page, "Nitpicky is updated");
  assert.ok(!alive(running.pid), "the running app was closed");
  assert.equal(regValue("Uninstall", "DisplayVersion"), "0.2.0");
  fs.rmSync(path.join(P.install, "stand-in-args.txt"), { force: true }); // the stand-in's own note of how it was started
  assert.deepEqual(fs.readdirSync(P.install).sort(), ["NOTICE-SCOWL.txt", "NOTICE-WordNet.txt", "nitpicky-test-app.exe", "uninstall.exe"], "no leftovers");
  log("3 ok: update closed the running app, and cancel changed nothing");
  await page.click("Close");
  await Promise.race([page.child.exited, sleep(10000)]);
  page.close();

  // 4. Uninstall from the installed uninstaller, keeping the writer's data.
  for (const d of P.data) { fs.mkdirSync(d, { recursive: true }); fs.writeFileSync(path.join(d, "keep.txt"), "mine"); }
  const un = path.join(P.install, "uninstall.exe");
  page = await launch(un, ["--uninstall"], { dark: false }).catch(async (e) => { throw e; });
  await h1(page, "Remove Nitpicky?");
  assert.equal(await page.eval(`document.querySelector("input[type=checkbox]").checked`), false);
  await snap(page, "real-6a-uninstall-light");
  await page.click("Remove");
  await h1(page, "Nitpicky is removed");
  await snap(page, "real-6c-uninstall-done-light");
  assert.ok(!fs.existsSync(P.install), "the install folder is gone");
  assert.ok(!fs.existsSync(path.join(P.startMenu, `${P.name}.lnk`)) && !fs.existsSync(path.join(P.desktop, `${P.name}.lnk`)));
  assert.ok(!regHas("Uninstall") && !regHas("Product") && !regHas("Classes\\nitpicky-test") && regValue("Run", P.name) === null);
  assert.ok(P.data.every((d) => fs.existsSync(path.join(d, "keep.txt"))), "settings and models kept");
  await page.click("Close");
  page.close();
  // The temporary copy the uninstaller ran from is deleted a few seconds after it ends.
  for (let i = 0; i < 40 && pidsNamed("nitpicky-uninstall-").length; i++) await sleep(250);
  assert.deepEqual(pidsNamed("nitpicky-uninstall-"), [], "the uninstaller's temporary copy ended");
  await sleep(5000);
  assert.deepEqual(fs.readdirSync(os.tmpdir()).filter((f) => /^nitpicky-uninstall-\d+\.exe$/.test(f)), [], "the uninstaller's temporary copy was deleted");
  log("4 ok: uninstall removed the app and kept settings and models");

  // 5. The real release exe as the payload (0.3.0): it installs byte for byte; then uninstall with "remove settings and models".
  page = await launch(v3, [], { dark: true });
  await h1(page, "Install Nitpicky");
  await snap(page, "real-1-welcome-dark");
  await page.click("Install");
  await h1(page, "Nitpicky is installed");
  await snap(page, "real-3-done-dark");
  assert.equal(sha(path.join(P.install, "nitpicky-app.exe")), sha(realApp), "the real app's exe round-trips through the payload");
  assert.equal(regValue("Uninstall", "MainBinaryName"), "nitpicky-app.exe");
  await page.click("Close");
  await Promise.race([page.child.exited, sleep(10000)]);
  page.close();
  page = await launch(path.join(P.install, "uninstall.exe"), ["--uninstall"], { dark: true });
  await h1(page, "Remove Nitpicky?");
  await page.click("Also remove my settings");
  assert.match(await page.text(), /These folders will be deleted/);
  await snap(page, "real-6b-uninstall-remove-data-dark");
  await page.click("Remove");
  await h1(page, "Nitpicky is removed");
  assert.ok(P.data.every((d) => !fs.existsSync(d)), "settings and models removed");
  assert.ok(!fs.existsSync(P.install) && !regHas("Uninstall"));
  await page.click("Close");
  page.close();
  log("5 ok: the real release exe round-trips; remove settings and models removes them");
}

try {
  await main();
  log("PASS");
} catch (e) {
  console.error("e2e FAILED:", e);
  process.exitCode = 1;
} finally {
  for (const c of children) { try { if (c.pid && alive(c.pid)) process.kill(c.pid); } catch {} }
  await sleep(500);
  for (const pid of pidsNamed("nitpicky-uninstall-")) { try { process.kill(pid); } catch {} }
  reg(["delete", regRoot, "/f"]);
  // The parent key goes too once nothing is under it.
  try { execFileSync("powershell", ["-NoProfile", "-Command", "if (-not (Get-ChildItem 'HKCU:\\Software\\NitpickyTest' -ErrorAction SilentlyContinue)) { Remove-Item 'HKCU:\\Software\\NitpickyTest' -ErrorAction SilentlyContinue }"], { stdio: "ignore" }); } catch {}
  await sleep(1500);
  fs.rmSync(work, { recursive: true, force: true });
  for (const f of fs.readdirSync(os.tmpdir())) if (/^nitpicky-uninstall-\d+\.exe$/.test(f)) { try { fs.rmSync(path.join(os.tmpdir(), f)); } catch {} }
}
