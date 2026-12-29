// The setup's pages in headless Chrome, with the backend mocked (mock-backend.js). Run `npm run build` first, then `npm test`.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { start } from "./harness.mjs";

let lab;
before(async () => { lab = await start(); });
after(async () => { await lab.stop(); });

const READ_ONLY = new Set(["get_info", "get_status"]);
const names = (calls) => calls.map((c) => c[0]);
const fits = (page) => page.eval(`(() => { const r = document.querySelector(".window").getBoundingClientRect(); const f = document.querySelector("footer")?.getBoundingClientRect(); return document.documentElement.scrollHeight <= innerHeight && document.documentElement.scrollWidth <= innerWidth && (!f || f.bottom <= innerHeight) && r.height <= innerHeight; })()`);

test("Welcome: the location, the two boxes, Install and the licence link; nothing is asked of the system before Install", async () => {
  const page = await lab.open({});
  await page.until("document.querySelector('h1')?.innerText === 'Install Nitpicky'");
  const t = await page.text();
  assert.match(t, /C:\\Users\\you\\AppData\\Local\\Nitpicky/);
  assert.match(t, /Start Nitpicky with Windows/);
  assert.match(t, /Add a desktop shortcut/);
  assert.match(t, /Open source, Apache 2\.0\. Read the licence/);
  assert.match(t, /Version 0\.1\.0/);
  const boxes = await page.eval(`[...document.querySelectorAll("input[type=checkbox]")].map((b) => b.checked)`);
  assert.deepEqual(boxes, [true, false], "Start with Windows on, desktop shortcut off");
  assert.ok(await fits(page), "the page fits the 520x420 window");
  assert.deepEqual((await page.calls()).filter((c) => !READ_ONLY.has(c[0])), [], "reading the state is all it did");
  // Change opens the picker and shows its answer; the licence link asks Rust to open it.
  await page.click("Change");
  await page.until("window.__calls.some((c) => c[0] === 'pick_dir')");
  const lic = await lab.open({});
  await lic.until("document.querySelector('.link')");
  await lic.click("Read the licence");
  await lic.until("window.__calls.some((c) => c[0] === 'open_license')");
});

test("Change shows the picked folder, and a folder the backend refuses is explained and installs nothing", async () => {
  const page = await lab.open({ picked: "D:\\Apps\\Nitpicky" });
  await page.until("document.querySelector('h1')");
  await page.click("Change");
  await page.until("document.body.innerText.includes('D:\\\\Apps\\\\Nitpicky')");
  const bad = await lab.open({ dir: "\\\\server\\bad" });
  await bad.until("document.querySelector('h1')");
  await bad.click("Install");
  await bad.until("document.querySelector('[role=alert]')");
  assert.match(await bad.text(), /not a network or device path/);
  assert.ok(!names(await bad.calls()).includes("start_install"));
});

test("Install, then Installing with a progress bar and a Cancel, then Done with Open Nitpicky and Close", async () => {
  const page = await lab.open({ speed: 120 });
  await page.until("document.querySelector('h1')");
  await page.click("Start Nitpicky with Windows"); // off
  await page.click("Add a desktop shortcut"); // on
  await page.click("Install");
  await page.until("document.querySelector('[role=progressbar]')");
  assert.match(await page.text(), /Installing Nitpicky/);
  assert.ok(await page.eval(`document.body.innerText.includes("Copying files") || document.body.innerText.includes("Preparing")`));
  assert.ok(await page.eval(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "Cancel")`));
  const install = (await page.calls()).find((c) => c[0] === "start_install");
  assert.deepEqual(install[1], { dir: "C:\\Users\\you\\AppData\\Local\\Nitpicky", startup: false, desktop: true });
  assert.ok(await fits(page));
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is installed'");
  const t = await page.text();
  assert.match(t, /runs in the tray, by the clock/);
  assert.ok(await fits(page));
  await page.click("Open Nitpicky");
  await page.until("window.__calls.some((c) => c[0] === 'open_app')");
  await page.click("Close");
  await page.until("window.__calls.some((c) => c[0] === 'quit')");
});

test("Cancel while copying puts things back: the first page returns with a note, and Install works again", async () => {
  const page = await lab.open({ speed: 400 });
  await page.until("document.querySelector('h1')");
  await page.click("Install");
  await page.until("document.querySelector('[role=progressbar]')");
  await page.click("Cancel");
  await page.until("document.querySelector('h1')?.innerText === 'Install Nitpicky'");
  assert.match(await page.text(), /Setup was cancelled\. Nothing was changed\./);
  const calls = names(await page.calls());
  assert.ok(calls.includes("cancel") && calls.includes("reset"));
  await page.click("Install");
  await page.until("document.querySelector('[role=progressbar]')");
});

test("A running Nitpicky: 'Nitpicky is open. Close it to continue.', a Close Nitpicky button, then it goes on", async () => {
  const page = await lab.open({ running: true, speed: 60 });
  await page.until("document.querySelector('h1')");
  await page.click("Install");
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is open'");
  assert.match(await page.text(), /Nitpicky is open\. Close it to continue\./);
  assert.ok(await fits(page));
  await page.click("Close Nitpicky");
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is installed'");
  assert.ok(names(await page.calls()).includes("close_running"));
});

test("If the running Nitpicky will not close, the page says how to quit it, and Cancel still works", async () => {
  const page = await lab.open({ running: true, closeFails: "Nitpicky didn't close. Quit it from the tray (right-click its icon, then Quit) and try again." });
  await page.until("document.querySelector('h1')");
  await page.click("Install");
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is open'");
  await page.click("Close Nitpicky");
  await page.until("document.querySelector('[role=alert]')");
  assert.match(await page.text(), /Quit it from the tray/);
  await page.click("Cancel");
  await page.until("document.querySelector('h1')?.innerText === 'Install Nitpicky'");
});

test("A failure shows why, says everything was put back, and Back returns to the first page", async () => {
  const page = await lab.open({ fail: "C:\\Users\\you\\AppData\\Local\\Nitpicky\\nitpicky-app.exe: Access is denied. (os error 5). Is Nitpicky still running?" });
  await page.until("document.querySelector('h1')");
  await page.click("Install");
  await page.until("document.querySelector('h1')?.innerText === \"Setup couldn't finish\"");
  const t = await page.text();
  assert.match(t, /Access is denied/);
  assert.match(t, /Everything setup changed has been put back\./);
  assert.ok(await fits(page));
  await page.click("Back");
  await page.until("document.querySelector('h1')?.innerText === 'Install Nitpicky'");
});

test("Upgrade: 'Update Nitpicky', the old and new versions, no Change, the boxes as they are now, 'Nitpicky is updated'", async () => {
  const page = await lab.open({ mode: "update", installed_version: "0.1.0", version: "0.2.0", startup: false, desktop: true, speed: 30 });
  await page.until("document.querySelector('h1')?.innerText === 'Update Nitpicky'");
  const t = await page.text();
  assert.match(t, /Nitpicky 0\.1\.0 is installed\. This updates it to 0\.2\.0\. Your settings and models stay as they are\./);
  assert.ok(!(await page.eval(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "Change")`)), "an update goes where the old copy is");
  assert.deepEqual(await page.eval(`[...document.querySelectorAll("input[type=checkbox]")].map((b) => b.checked)`), [false, true]);
  assert.ok(await page.eval(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "Update")`));
  await page.click("Update");
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is updated'");
  assert.ok(await fits(page));
});

test("Reinstall and a newer copy already installed are said plainly", async () => {
  const re = await lab.open({ mode: "reinstall", installed_version: "0.1.0" });
  await re.until("document.querySelector('h1')?.innerText === 'Reinstall Nitpicky'");
  assert.match(await re.text(), /already installed/);
  const down = await lab.open({ mode: "downgrade", installed_version: "0.3.0", version: "0.1.0" });
  await down.until("document.querySelector('h1')?.innerText === 'Install Nitpicky'");
  assert.match(await down.text(), /A newer Nitpicky, 0\.3\.0, is installed\. This replaces it with 0\.1\.0\./);
});

test("Uninstall: its own window, a keep-or-remove choice (keep by default), Removing, Removed", async () => {
  const page = await lab.open({ mode: "uninstall", installed_version: "0.1.0", problems: [], speed: 40 });
  await page.until("document.querySelector('h1')?.innerText === 'Remove Nitpicky?'");
  let t = await page.text();
  assert.match(t, /removes the app, its shortcuts and its startup entry/);
  assert.match(t, /Also remove my settings and downloaded models/);
  assert.match(t, /Leave this unticked to keep them/);
  assert.equal(await page.eval(`document.querySelector("input[type=checkbox]").checked`), false);
  assert.ok(await fits(page));
  await page.click("Also remove my settings");
  t = await page.text();
  assert.match(t, /These folders will be deleted: C:\\Users\\you\\AppData\\Roaming\\nitpicky/);
  assert.ok(await fits(page), "the longer note still fits");
  await page.click("Remove");
  await page.until("document.querySelector('[role=progressbar]')");
  assert.match(await page.text(), /Removing Nitpicky/);
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is removed'");
  assert.deepEqual((await page.calls()).find((c) => c[0] === "start_uninstall")[1], { removeData: true });
  assert.match(await page.text(), /Its settings and models are removed too\./);
  assert.ok(await fits(page));

  const keep = await lab.open({ mode: "uninstall", installed_version: "0.1.0", speed: 20, problems: ["C:\\x\\a.dll: Access is denied."] });
  await keep.until("document.querySelector('h1')");
  await keep.click("Remove");
  await keep.until("document.querySelector('h1')?.innerText === 'Nitpicky is removed'");
  t = await keep.text();
  assert.match(t, /still there, if you install it again/);
  assert.match(t, /couldn't be removed/);
  assert.match(t, /a\.dll/);
  assert.deepEqual((await keep.calls()).find((c) => c[0] === "start_uninstall")[1], { removeData: false });
  await keep.click("Cancel").catch(() => {});
});

test("Uninstall never runs the install-folder check: a registered folder that check_dir would refuse can still be removed", async () => {
  const page = await lab.open({ mode: "uninstall", installed_version: "0.1.0", dir: "D:\\bad\\folder.", speed: 20 });
  await page.until("document.querySelector('h1')?.innerText === 'Remove Nitpicky?'");
  await page.click("Remove");
  await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is removed'");
  const calls = names(await page.calls());
  assert.ok(calls.includes("start_uninstall"));
  assert.ok(!calls.includes("check_dir"), "check_dir is for installs");
});

test("Cancel in the uninstaller closes it without removing anything", async () => {
  const page = await lab.open({ mode: "uninstall", installed_version: "0.1.0" });
  await page.until("document.querySelector('h1')?.innerText === 'Remove Nitpicky?'");
  await page.click("Cancel");
  await page.until("window.__calls.some((c) => c[0] === 'quit')");
  assert.ok(!names(await page.calls()).includes("start_uninstall"));
});

test("Dark: the page takes the system's dark theme (the extension's tokens), and every page fits", async () => {
  const light = await lab.open({});
  await light.until("document.querySelector('h1')");
  const bgLight = await light.eval(`getComputedStyle(document.querySelector(".window")).backgroundColor`);
  const dark = await lab.open({}, { dark: true });
  await dark.until("document.querySelector('h1')");
  const bgDark = await dark.eval(`getComputedStyle(document.querySelector(".window")).backgroundColor`);
  assert.equal(bgLight, "rgb(255, 250, 240)"); // --page #fffaf0
  assert.equal(bgDark, "rgb(28, 26, 22)"); // --page #1c1a16
  assert.ok(await fits(dark));
});

test("The font is the extension's Atkinson face, loaded", async () => {
  const page = await lab.open({});
  await page.until("document.querySelector('h1')");
  assert.ok(await page.eval(`[...document.fonts].some((f) => f.family.includes("Nitpicky UI") && f.status === "loaded")`));
});
