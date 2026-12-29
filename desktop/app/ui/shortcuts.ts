// A shortcut field takes the keys pressed in it (Ctrl+Alt+K): the settings' Keyboard section and the setup's step 3. Plain, so a node test can
// run it (tests/popup.test.mjs).

/// The shortcut `e` spells, or null when there is nothing to save: Tab (without a modifier) still moves on, Escape leaves the field as it was
/// (and is not passed on: Escape elsewhere closes the popup), and a modifier alone waits for its key.
export function recordShortcut(e: KeyboardEvent): string | null {
  const mods = e.ctrlKey || e.altKey || e.metaKey;
  if (e.key === "Tab" && !mods) return null;
  e.preventDefault();
  if (e.key === "Escape") {
    (e.currentTarget as HTMLElement).blur();
    return null;
  }
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return null;
  // The physical key (KeyK -> K); e.key when the keyboard gave no code.
  const name = e.code && e.code !== "Unidentified" ? e.code.replace(/^Key|^Digit/, "") : e.key.toUpperCase();
  return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", name].filter(Boolean).join("+");
}
