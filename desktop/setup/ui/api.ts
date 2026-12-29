import { invoke } from "@tauri-apps/api/core";

// What the Rust side tells the page (src-tauri/src/app.rs). The page only asks and shows; every file and registry change is Rust's.
export type Mode = "install" | "update" | "reinstall" | "downgrade" | "uninstall";
export type Info = {
  mode: Mode;
  name: string;
  /** The version this setup installs (empty in an uninstaller). */
  version: string;
  /** The version installed now, if any. */
  installed_version: string | null;
  dir: string;
  can_change_dir: boolean;
  startup: boolean;
  desktop: boolean;
  license_url: string;
  /** Uninstall: the folders "remove my settings and models" would remove. */
  data_dirs: string[];
};
export type Stage = "idle" | "waiting" | "working" | "done" | "cancelled" | "error";
export type Status = { stage: Stage; percent: number; text: string; error: string | null; problems: string[] };

export const api = {
  info: () => invoke<Info>("get_info"),
  status: () => invoke<Status>("get_status"),
  /** The folder picker over the window: the folder to install into, or null if cancelled. */
  pickDir: (current: string) => invoke<string | null>("pick_dir", { current }),
  /** Throws a sentence the page shows when the folder can't be used. */
  checkDir: (input: string) => invoke<string>("check_dir", { input }),
  install: (dir: string, startup: boolean, desktop: boolean) => invoke<void>("start_install", { dir, startup, desktop }),
  uninstall: (removeData: boolean) => invoke<void>("start_uninstall", { removeData }),
  closeRunning: () => invoke<void>("close_running"),
  cancel: () => invoke<void>("cancel"),
  /** Back to the first page after a cancel or an error. */
  reset: () => invoke<void>("reset"),
  openApp: () => invoke<void>("open_app"),
  openLicense: () => invoke<void>("open_license"),
  quit: () => invoke<void>("quit"),
};
