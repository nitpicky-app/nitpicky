import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { themeFor, type Kind, type Look } from "./themeView";

// The Theme setting for this window: the current look from Rust when the page loads, and each change after (theme.rs). Sets data-theme on the
// page, the same attribute the extension's own pages use (extension/lib/theme.ts), which styles/tokens.css and ./theme.css read.
export function followTheme(kind: Kind) {
  const apply = (look: Look) => {
    const theme = themeFor(look, kind);
    if (theme) document.documentElement.dataset.theme = theme;
    else delete document.documentElement.dataset.theme;
  };
  invoke<Look>("get_theme").then(apply).catch(() => {});
  listen<Look>("theme", (e) => apply(e.payload));
}
