// This computer's speed for the model lists (extension/lib/speed.ts): the details and test come from the Rust side (machine.rs), and
// nothing here leaves the computer.
import { invoke } from "@tauri-apps/api/core";
import reference from "../../../extension/lib/speed-reference.json";
import { compareLine, figure, type Info, type Reference } from "../../../extension/lib/speed";
import type { Card } from "./models";

const REFERENCE = reference as unknown as Reference;

// "machine_info": the saved test (it runs one the first time); "speed_test": runs it again. null: the app couldn't say.
export async function loadInfo(again = false): Promise<Info | null> {
  const r: any = await invoke(again ? "speed_test" : "machine_info").catch(() => null);
  return r?.machine ? { source: "desktop", machine: r.machine, bench: r.bench ?? null, timings: r.timings ?? {}, gpu: r.gpu ?? {} } : null;
}

// The line on a model's row, in this app's own words: its figures are estimates for this computer, not "from the desktop app".
export const figureFor = (m: Card, info: Info | null) => figure(m.id, m.kind, "desktop", info, REFERENCE, true);
export const compareFor = (info: Info | null) => (info?.machine ? compareLine(info.machine, info.bench, REFERENCE, "desktop") : "");
export const secondsOf = (line: string | null) => line?.match(/^About (\S+) s/)?.[1] ?? null;
