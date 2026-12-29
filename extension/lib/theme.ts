// The Theme setting (popup, Appearance) for the extension's own pages: Light or Dark set data-theme on the page, and
// Match the site leaves it unset, so the page follows the system (styles/tokens.css). Follows changes while open.
export function followTheme() {
  const apply = (theme: unknown) => {
    if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
    else delete document.documentElement.dataset.theme;
  };
  chrome.storage.local.get({ theme: "site" }).then((stored: { theme: string }) => apply(stored.theme)).catch(() => {});
  chrome.storage.onChanged?.addListener?.((changes: Record<string, { newValue?: unknown }>) => { if (changes.theme) apply(changes.theme.newValue); });
}
