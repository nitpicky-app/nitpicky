// The apps list in Settings: "Check new apps by default" and one searchable list of the apps turned on or off. `never` is the apps
// turned off (the old never-check list) and `apps_on` the apps turned on; policy.rs reads them the same way (never wins; with new apps off, only
// `apps_on` is read). Plain functions, so a node test can run them (tests/apps.test.mjs). state.rs cleans what is saved (lowercase, no repeats).

export type Apps = { never: string[]; apps_on: string[]; check_new_apps: boolean };
export type AppRow = { app: string; on: boolean };

/// Every listed app, sorted, with whether it is checked; `query` keeps the ones whose name has it (any case).
export function appRows(s: Apps, query = ""): AppRow[] {
  const q = query.trim().toLowerCase();
  return [...new Set([...s.never, ...s.apps_on])]
    .filter((app) => `${app} ${appLabel(app)}`.toLowerCase().includes(q))
    .sort()
    .map((app) => ({ app, on: !s.never.includes(app) && (s.check_new_apps || s.apps_on.includes(app)) }));
}

/// The two lists with `app` turned on or off (it is in one list only afterwards).
export function setApp(s: Apps, app: string, on: boolean): { never: string[]; apps_on: string[] } {
  const { never, apps_on } = removeApp(s, app);
  return on ? { never, apps_on: [...apps_on, app] } : { never: [...never, app], apps_on };
}

export const removeApp = (s: Apps, app: string): { never: string[]; apps_on: string[] } => ({ never: s.never.filter((a) => a !== app), apps_on: s.apps_on.filter((a) => a !== app) });

/// An app added with the button goes the way opposite to the default: an app to skip when new apps are checked, an app to check when they aren't.
export const newAppIsOn = (s: Apps): boolean => !s.check_new_apps;

/// The export file: one app a line, then on or off.
export const appsToText = (rows: AppRow[]): string => rows.map((r) => `${r.app}\t${r.on ? "on" : "off"}\n`).join("");

// Home's app line: the name people call the app, not its file. Common apps by name; any other loses ".exe" and gets a capital.
const NAMES: Record<string, string> = {
  "winword.exe": "Word", "excel.exe": "Excel", "powerpnt.exe": "PowerPoint", "outlook.exe": "Outlook", "olk.exe": "Outlook", "onenote.exe": "OneNote",
  "notepad.exe": "Notepad", "wordpad.exe": "WordPad", "msedge.exe": "Edge", "chrome.exe": "Chrome", "firefox.exe": "Firefox", "brave.exe": "Brave",
  "ms-teams.exe": "Teams", "teams.exe": "Teams", "slack.exe": "Slack", "discord.exe": "Discord", "whatsapp.exe": "WhatsApp", "telegram.exe": "Telegram",
  "thunderbird.exe": "Thunderbird", "obsidian.exe": "Obsidian", "notion.exe": "Notion", "code.exe": "VS Code", "soffice.bin": "LibreOffice",
};
export function appLabel(exe: string | null | undefined): string | null {
  if (!exe) return null;
  const e = exe.toLowerCase();
  const bare = exe.replace(/\.exe$/i, "");
  return NAMES[e] ?? bare.charAt(0).toUpperCase() + bare.slice(1).toLowerCase();
}
