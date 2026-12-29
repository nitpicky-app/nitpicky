// Screenshots of every page, light and dark, from the page with the backend mocked: node tests/shots.mjs <out folder>
import path from "node:path";
import { start } from "./harness.mjs";

const out = process.argv[2];
if (!out) { console.error("usage: node tests/shots.mjs <out folder>"); process.exit(2); }
const lab = await start();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  for (const dark of [false, true]) {
    const tag = dark ? "dark" : "light";
    const shot = (page, name) => page.shot(path.join(out, `${name}-${tag}.png`));
    // 1 Welcome
    let page = await lab.open({}, { dark });
    await page.until("document.querySelector('h1')");
    await shot(page, "1-welcome");
    // 2 Installing (held at a mid point), and the running-app step
    page = await lab.open({ speed: 100000 }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Install");
    await page.until("document.querySelector('[role=progressbar]')");
    await page.eval(`window.__tick && 0`);
    await sleep(100);
    await shot(page, "2a-installing-start");
    page = await lab.open({ speed: 150 }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Install");
    await page.until("document.body.innerText.includes('Copying files') && document.querySelector('[role=progressbar]').getAttribute('aria-valuenow') >= 45");
    await shot(page, "2b-installing");
    page = await lab.open({ running: true }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Install");
    await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is open'");
    await shot(page, "2c-nitpicky-is-open");
    // 3 Done
    page = await lab.open({ speed: 20 }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Install");
    await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is installed'");
    await sleep(350);
    await shot(page, "3-done");
    // Upgrade
    page = await lab.open({ mode: "update", installed_version: "0.1.0", version: "0.2.0", startup: false, desktop: true }, { dark });
    await page.until("document.querySelector('h1')");
    await shot(page, "4-update");
    // Failure
    page = await lab.open({ fail: "C:\\Users\\you\\AppData\\Local\\Nitpicky\\nitpicky-app.exe: Access is denied. (os error 5). Is Nitpicky still running?", speed: 20 }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Install");
    await page.until("document.querySelector('h1')?.innerText === \"Setup couldn't finish\"");
    await sleep(350);
    await shot(page, "5-error");
    // Uninstall
    page = await lab.open({ mode: "uninstall", installed_version: "0.1.0", speed: 20 }, { dark });
    await page.until("document.querySelector('h1')");
    await shot(page, "6a-uninstall-confirm");
    await page.click("Also remove my settings");
    await sleep(100);
    await shot(page, "6b-uninstall-confirm-remove-data");
    page = await lab.open({ mode: "uninstall", installed_version: "0.1.0", speed: 20 }, { dark });
    await page.until("document.querySelector('h1')");
    await page.click("Remove");
    await page.until("document.querySelector('h1')?.innerText === 'Nitpicky is removed'");
    await sleep(350);
    await shot(page, "6c-uninstall-done");
  }
} finally {
  await lab.stop();
}
console.log("screenshots in", out);
