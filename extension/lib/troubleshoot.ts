// The troubleshooting pages' data and words, for both apps. The desktop
// app's checks are troubleshoot.rs's, the extension's browser-checks.ts's; lib/ui/Troubleshoot.svelte draws the page.
export type Action = { id: string; label: string };
/** unknown: the check couldn't finish, which is never told as passed. log: lines for the details only. */
export type Result = { at: "passed" | "failed" | "unknown"; say?: string | null; fix?: string | null; action?: Action | null; command?: string | null; log?: string[] };
/** doing: what a slow check says while it runs, in place of "Checking…". */
export type Check = { id: string; name: string; doing?: string };
/** error: the part's own last error. retry: the retry button's label, none when there is nothing to start again. */
export type Topic = { title: string; error?: string | null; checks: Check[]; retry?: string | null };
export type Results = Record<string, Result>;

export function summary(topic: Topic, results: Results): string {
  const got = topic.checks.map((c) => results[c.id]);
  const failed = got.find((r) => r?.at === "failed");
  if (failed) return failed.say || "Something here isn't right.";
  if (got.some((r) => !r)) return "Checking…";
  if (got.some((r) => r!.at === "unknown")) return topic.error ? "Some checks couldn't finish, and it still doesn't work." : "Nothing wrong was found, but some checks couldn't finish.";
  return topic.error ? "Every check passed, but it still doesn't work." : "Everything checked here is working.";
}

const WORD = { passed: "passed", failed: "failed", unknown: "couldn't check" };
export function details(version: string, topic: Topic, results: Results): string {
  const lines = topic.checks.map((c) => {
    const r = results[c.id];
    return `${r ? WORD[r.at] : "not finished"}: ${c.name}${r?.say ? `: ${r.say}` : ""}`;
  });
  const log = topic.checks.flatMap((c) => results[c.id]?.log ?? []).map((l) => `log: ${l}`);
  return [`Nitpicky ${version}`, topic.title, ...(topic.error ? [`Error: ${topic.error}`] : []), ...lines, ...log].join("\n");
}
