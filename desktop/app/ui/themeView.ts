// What a window shows of theme.rs's Look: the pure part of theme.ts.
export type Look = { floating: "light" | "dark"; page: "light" | "dark" | null };
export type Kind = "floating" | "page";

// The floating windows (pill, card, panel, selection row, word card, underlines) take the look of the app behind the field; the settings
// and setup windows take the writer's choice, or, with Match the app, null: no data-theme, so tokens.css follows the Windows app theme.
export function themeFor(look: Look | null | undefined, kind: Kind): "light" | "dark" | null {
  const theme = look?.[kind];
  return theme === "light" || theme === "dark" ? theme : null;
}
