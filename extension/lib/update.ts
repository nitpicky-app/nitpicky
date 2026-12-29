// "A new version is out", in both apps' popups. The popup asks for one small file of this project (shared/version.json), at most
// once a day and only while it is open and its switch is on. Nothing about the writer goes with the request, and nothing is ever installed.
import { MODELS_PUBLISHED } from "./release.ts";

export const VERSION_FILE = "https://raw.githubusercontent.com/nitpicky-app/nitpicky/main/shared/version.json";
export const RELEASES = "https://github.com/nitpicky-app/nitpicky/releases/latest";
const DAY = 86_400_000, KEY = "nitpicky-update", VERSION = /^\d{1,4}\.\d{1,4}\.\d{1,4}$/;

export function newer(a: string, b: string): boolean {
  if (!VERSION.test(a) || !VERSION.test(b)) return false;
  const [x, y] = [a, b].map((v) => v.split(".").map(Number));
  const at = x!.findIndex((n, i) => n !== y![i]);
  return at >= 0 && x![at]! > y![at]!;
}

// The newest version known, or "". A failed ask counts as the day's: it keeps what was known and says nothing.
export async function ask(app: "extension" | "desktop", { kept = localStorage as Pick<Storage, "getItem" | "setItem">, get = fetch as (url: string, options: RequestInit) => Promise<Pick<Response, "ok" | "json">>,
  now = Date.now(), published = MODELS_PUBLISHED } = {}): Promise<string> {
  if (!published) return "";  // no release to ask about yet
  let seen = { at: -Infinity, latest: "" };
  try { seen = { ...seen, ...JSON.parse(kept.getItem(KEY) ?? "{}") }; } catch {}
  if (now >= seen.at && now - seen.at < DAY) return seen.latest;
  let latest = seen.latest;
  kept.setItem(KEY, JSON.stringify({ at: now, latest }));  // before the answer, so a popup closed meanwhile doesn't ask again
  try {
    const reply = await get(VERSION_FILE, { credentials: "omit", referrerPolicy: "no-referrer", cache: "no-store", signal: AbortSignal.timeout(10_000) });
    const found = reply.ok ? (await reply.json())?.[app] : null;
    if (typeof found === "string" && VERSION.test(found)) kept.setItem(KEY, JSON.stringify({ at: now, latest: latest = found }));
  } catch {}
  return latest;
}
