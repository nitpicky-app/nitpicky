// Checks the start page (start.html: the popup's Start the desktop app) with stand-ins for Chrome's APIs. Open start.html?test.
// Phases, each a fresh load: "ok": the desktop answers on the second status ask; "fail": it never does.
(() => {
  const PHASES = ["ok", "fail"];
  const phase = sessionStorage.getItem("start-test-phase") || "ok";
  const opened = [];
  let asks = 0, closed = 0;
  // The page's link and its waits, so nothing leaves the test and 20 asks take a moment.
  globalThis.NitpickyStartTest = { open: (url) => opened.push(url), every: 30, closeAfter: 60 };
  window.close = () => { closed++; };
  const desk = { present: true, model: "standard", running: "standard", careful: false, models: [], notice: null };
  globalThis.chrome = {
    runtime: { sendMessage: async (m) => {
      if (m.type !== "nitpicky-status") return undefined;
      asks++;
      return { running: false, desk: phase === "ok" && asks >= 2 ? desk : { present: false } };
    }, onMessage: { addListener() {} } },
    storage: { local: { get: async (d) => d, set: async () => {} }, onChanged: { addListener() {} } },
  };

  addEventListener("load", async () => {
    const results = [];
    const check = (name, ok, detail = "") => results.push(`${ok ? "PASS" : "FAIL"} ${name}${ok ? "" : ` ${detail}`}`);
    const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    const say = () => document.getElementById("say")?.textContent.trim() || "", closeButton = () => document.getElementById("close");
    try {
      await wait(10);
      check("it opens nitpicky://start itself, once (Chrome's Open Nitpicky? prompt shows on this tab)", opened.join() === "nitpicky://start", opened.join());
      if (phase === "ok") {
        check("and says it is starting the desktop app", say() === "Starting the desktop app…", say());
        for (let i = 0; i < 50 && !say().includes("running"); i++) await wait(10);
        check("then that the desktop app is running, once it answers", say() === "The desktop app is running." && asks === 2, `${say()} after ${asks} asks`);
        check("with no Close button", !closeButton()?.offsetParent);
        await wait(150);
        check("and closes itself after a moment", closed === 1, String(closed));
      } else {
        check("no link while it may still answer", !document.getElementById("fix")?.offsetParent);
        check("a blocked automatic launch can be retried with a click during polling", !!document.getElementById("again")?.offsetParent);
        for (let i = 0; i < 100 && !say().includes("didn't"); i++) await wait(20);
        check("after 20 asks with no answer it says the desktop didn't start", say() === "The desktop app didn't start. Is it installed?" && asks === 20, `${say()} after ${asks} asks`);
        const fix = document.getElementById("fix");
        check("with a link to find out why", !!fix?.offsetParent && fix.getAttribute("href") === "setup.html#fix-desktop", fix?.outerHTML);
        check("and stays open", closed === 0);
        closeButton()?.click();
        check("its Close button closes the tab", closed === 1);
        document.getElementById("again")?.click();
        await wait(10);
        check("and Try again opens the link again (a click: Chrome's prompt is sure to show), starting over", opened.length === 2 && say() === "Starting the desktop app…", `${opened.length} ${say()}`);
      }
    } catch (error) {
      check("the test ran to the end", false, error.stack);
    }
    const next = PHASES[PHASES.indexOf(phase) + 1];
    const all = JSON.parse(sessionStorage.getItem("start-test-results") || "[]").concat(results.map((r) => `${r} [${phase}]`));
    if (next) {
      sessionStorage.setItem("start-test-results", JSON.stringify(all));
      sessionStorage.setItem("start-test-phase", next);
      location.reload();
      return;
    }
    sessionStorage.removeItem("start-test-results");
    sessionStorage.removeItem("start-test-phase");
    const failed = all.filter((r) => r.startsWith("FAIL")).length;
    const pre = document.createElement("pre");
    pre.id = "results";
    pre.textContent = `${all.join("\n")}\nSTARTTEST ${failed ? "FAILED" : "PASSED"}: ${all.length - failed}/${all.length}`;
    pre.style.display = "none";
    document.body.append(pre);
  });
})();
