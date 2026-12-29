// How far a rewrite is (commands.rs `rewrite-progress`, `rewrite-share`), for the panel and the pill, in the extension's words (writing-tools.js).
import { listen } from "@tauri-apps/api/event";
import "./extras";

// commands.rs's RewriteView: `parts` marks the words that differ from the selection; `chunks` go back with Rewrite more.
export type Marked = { text: string; was: string | null }[];
export type Rewrite = { text: string; problems: string[][]; parts: Marked; can_more: boolean; chunks: string[]; forced: number };
// A first rewrite of several parts so far: what is done, the part now in work, the writer's own words still to do, and all as a finished rewrite.
export type Live = { done: Marked; doing: string; rest: string; view: Rewrite };
// The passage a rewrite starts on; null once it ends.
export type Part = { part: number; parts: number; share: number; live?: Live | null };
// `percent`: null while nothing is written. `line(more)`: "Rewriting part 2 of 3…", with a time once this rewrite has shown its pace.
export type Progress = { percent: number | null; line: (more?: boolean) => string; part: number; parts: number; live: Live | null };
type Run = { began: number; part: number; parts: number; share: number; first?: { share: number; at: number } };

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const tools = (): any => (globalThis as any).NitpickyTools;

// Calls `show` on every change and once a second while a rewrite runs, with null at its end. Returns the stop.
export function follow(show: (p: Progress | null) => void): () => void {
  let run: Run | null = null, live: Live | null = null;
  const say = () => {
    if (!run) return show(null);
    const now = run;
    show({ percent: tools().rewriteProgress(now).percent, line: (more = false) => tools().rewriteLine(now, more), part: now.part, parts: now.parts, live });
  };
  const clock = setInterval(() => run && say(), 1000);
  const offs = [
    listen<Part | null>("rewrite-progress", ({ payload: at }) => {
      run = at && { ...(run && at.part > 1 ? run : { began: Date.now() }), part: at.part, parts: at.parts, share: at.share };
      live = at?.live ?? null;
      say();
    }),
    listen<number>("rewrite-share", ({ payload }) => {
      if (!run) return;
      run = tools().rewriteShare(run, payload) as Run;
      say();
    }),
  ];
  return () => {
    clearInterval(clock);
    for (const off of offs) void off.then((f) => f());
  };
}
