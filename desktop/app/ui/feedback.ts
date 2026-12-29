// Opt-in sharing, the page's half: Rust sends a `feedback` event for each suggestion accepted or dismissed while "Share suggestions to help improve
// Nitpicky" is on (feedback.rs), and this masks it, sends it and keeps the list "See what's been sent" shows, all through extension/public/feedback.js
// (the extension's service worker uses the same). Fire and forget: a failure is dropped, with no retry and no queue. tests/feedback.test.mjs.
import "../../../extension/public/feedback.js";

/// feedback.rs's Feedback.
export type FeedbackEvent = { sentence: string; original: string; suggestion: string; rule: string | null; outcome: "accepted" | "rejected" | "reported"; model: string; version: string };
/// What a report that was sent looks like in the list (feedback.js `remember` adds `at`).
export type Sent = { sentence: string; original: string; suggestion: string; outcome: string; at: number; edited?: string };
/// `add`: the app puts the report at the front of its saved list, stamps it and keeps the newest 100, under the one lock a clear takes too.
export type Deps = { fetch?: typeof fetch; add: (report: object) => Promise<unknown> };

const NF = () => (globalThis as any).NitpickyFeedback;

/// "Report a problem" (both popups): the writer pressed Send. True once the server took it.
export async function reportProblem(problem: string, model: string, version: string, fetch?: typeof globalThis.fetch): Promise<boolean> {
  const report = NF().problem({ problem, model, source: "desktop", version });
  return !!report && (await NF().send(report, fetch));
}

// One at a time: Accept all sends many.
let chain: Promise<boolean> = Promise.resolve(false);

/// The report as it will go (masked), or null when it can't go.
export const preview = ({ rule, ...e }: FeedbackEvent): Sent | null => NF().report({ ...e, ...(rule ? { rule } : {}), source: "desktop" });

/// True once the report was sent and listed; false for one the server would refuse, a failure, or a refusal.
export function deliver(event: FeedbackEvent, deps: Deps): Promise<boolean> {
  const run = async () => {
    try {
      const report = preview(event);
      if (!report || !(await NF().send(report, deps.fetch))) return false;
      await deps.add(report);
      return true;
    } catch {
      return false;
    }
  };
  return (chain = chain.then(run));
}
