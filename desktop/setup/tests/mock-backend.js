// A stand-in for the Rust side (src-tauri/src/app.rs), injected before the page loads: the page's `invoke` calls land here.
// window.__SCENARIO__ says what is "installed" and what goes wrong; window.__calls records every command the page sent.
(() => {
  const S = Object.assign({ mode: "install", version: "0.1.0", installed_version: null, dir: "C:\\Users\\you\\AppData\\Local\\Nitpicky", startup: true, desktop: false, running: false, fail: null, picked: null, problems: [], speed: 40 }, window.__SCENARIO__ || {});
  const calls = (window.__calls = []);
  const IDLE = { stage: "idle", percent: 0, text: "", error: null, problems: [] };
  let status = { ...IDLE };
  let timer = null;
  const steps = [[10, "Copying files"], [45, "Copying files"], [80, "Copying files"], [88, "Adding shortcuts"], [94, "Registering Nitpicky"], [100, "Done"]];
  let i = 0;

  function tick() {
    if (status.stage === "waiting") {
      if (S.running) return;
      status = { ...status, stage: "working" };
    }
    if (status.stage !== "working") return;
    if (S.fail && i === 2) {
      clearInterval(timer);
      status = { ...IDLE, stage: "error", error: S.fail };
      return;
    }
    const [percent, text] = steps[i++];
    status = { ...status, stage: percent === 100 ? "done" : "working", percent, text, problems: percent === 100 ? S.problems : [] };
    if (percent === 100) clearInterval(timer);
  }
  function begin() {
    i = 0;
    status = { ...IDLE, stage: S.running ? "waiting" : "working", text: S.running ? "" : "Preparing" };
    timer = setInterval(tick, S.speed);
  }

  const handlers = {
    get_info: () => ({
      mode: S.mode, name: "Nitpicky", version: S.mode === "uninstall" ? "" : S.version, installed_version: S.installed_version, dir: S.dir,
      can_change_dir: S.mode === "install", startup: S.startup, desktop: S.desktop, license_url: "https://example.test/LICENSE",
      data_dirs: ["C:\\Users\\you\\AppData\\Roaming\\nitpicky", "C:\\Users\\you\\AppData\\Local\\nitpicky"],
    }),
    get_status: () => ({ ...status }),
    check_dir: ({ input }) => { if (/bad/.test(input)) throw "Choose a folder on a drive of this computer, not a network or device path."; return input; },
    pick_dir: () => S.picked,
    start_install: () => { if (status.stage !== "idle") throw "Setup is already running."; begin(); },
    start_uninstall: () => { begin(); },
    close_running: () => { if (S.closeFails) { status = { ...status, text: S.closeFails }; return; } S.running = false; },
    cancel: () => { if (status.stage === "working" || status.stage === "waiting") { clearInterval(timer); status = { ...status, stage: "cancelled" }; } },
    reset: () => { status = { ...IDLE }; },
    open_app: () => {}, open_license: () => {}, quit: () => {},
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "setup" }, currentWebview: { windowLabel: "setup", label: "setup" } },
    transformCallback: () => 0,
    invoke: async (cmd, args) => {
      calls.push([cmd, args ?? null]);
      const h = handlers[cmd];
      if (!h) throw `unknown command ${cmd}`;
      return h(args ?? {});
    },
  };
})();
