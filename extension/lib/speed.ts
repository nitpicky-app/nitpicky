// The shared speed estimate: one model's seconds a sentence on THIS computer, from a short speed test and the machine's details,
// scaled from the times measured on our machine (speed-reference.json). Both apps use it. Plain TypeScript with no imports, so the
// node test runner can load it as it is.
export type Bench = { single: number; multi: number; memGbps: number }; // higher is faster
export type Machine = { cpu: string | null; cores: number | null; threads: number; baseMhz: number | null; ramGb: number | null; memType: string | null; memMhz: number | null };
export type Reference = { machine: Machine; bench: { extension: Bench; desktop: Bench }; seconds: { extension: Record<string, number>; desktop: Record<string, number> }; placeholder?: boolean; measured?: string; name?: string; usedThreads?: number; headroom?: number };
export type Here = { seconds: number; source: "estimate" | "desktop" | "measured" | "gpu"; rough: boolean };
type App = "extension" | "desktop";

const MIN_TIMINGS = 5; // this computer's own timings take over once there are this many
const DISAGREE = 2; // the test and the hardware may differ by this factor before the estimate is called rough
const MT_TYPES = ["DDR4", "DDR5", "LPDDR4", "LPDDR5"];

const median = (list: number[]) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)]!;
const round = (n: number) => Math.round(n * 1e4) / 1e4;

// Memory GB/s from the type and speed: transfers a second x 8 bytes x 2 channels. null when the type or speed is not known.
const memGbps = (m: Machine) => (m.memType && MT_TYPES.includes(m.memType) && m.memMhz ? ((m.memMhz * 8) / 1000) * 2 : null);

// How many times slower than our machine, from the speed test. Never below 1: we never promise more than we measured.
function testRatio(kind: "compute" | "memory", ref: Bench, b: Bench) {
  const compute = ref.multi / b.multi;
  return Math.max(1, compute, kind === "memory" ? ref.memGbps / b.memGbps : 0);
}

// The same from the hardware: threads x base clock for compute; memory type and speed for memory, else the compute ratio. A compute
// model runs on `ref.usedThreads` threads at most (the grammar models use 4), so threads past that count buy nothing, on either side.
// ponytail: with no clock known (a browser) the clocks are taken as equal; the speed test carries the difference there.
function hardwareRatio(kind: "compute" | "memory", ref: Machine, m: Machine, used = Infinity) {
  const cap = (n: number) => (kind === "compute" ? Math.min(n, used) : n);
  const compute = (cap(ref.threads) * (ref.baseMhz ?? 1)) / (cap(m.threads) * (m.baseMhz && ref.baseMhz ? m.baseMhz : ref.baseMhz ?? 1));
  const mine = memGbps(m), ours = memGbps(ref);
  return Math.max(1, compute, kind === "memory" && mine && ours ? ours / mine : 0);
}

// Our time scaled to this computer: from the speed test and the hardware, never faster than ours, the slower of the two (rough) when
// they disagree. `bench` null: the hardware alone, and null when that has nothing to tell (no clock, no memory speed to compare, and not
// fewer threads than ours: a browser before its test ran), since a figure equal to ours would be called an estimate for this computer.
export function scaled(ours: number, kind: "compute" | "memory", app: App, ref: Reference, bench: Bench | null, machine: Machine): Here | null {
  const hw = hardwareRatio(kind, ref.machine, machine, ref.usedThreads);
  if (!bench && hw === 1 && !machine.baseMhz && !(kind === "memory" && memGbps(machine) && memGbps(ref.machine))) return null;
  // A slower machine gets `ref.headroom` more time for a compute model: the speed test is a stand-in for the whole check, which scaled up
  // to 6 % worse in the bar's runs (scripts/speed_bar.py; memory models were not run there, so they get none). Our own speed (ratio 1)
  // is shown as measured.
  const pad = (r: number) => (r > 1 && kind === "compute" ? r * (ref.headroom ?? 1) : r);
  if (!bench) return { seconds: round(ours * pad(hw)), source: "estimate", rough: false };
  const t = testRatio(kind, ref.bench[app], bench);
  const rough = Math.max(t, hw) / Math.min(t, hw) > DISAGREE; // a busy computer during the test, or a throttled one: show the slower
  return { seconds: round(ours * pad(rough ? Math.max(t, hw) : t)), source: "estimate", rough };
}

export function estimate(model: string, kind: "compute" | "memory", app: App, ref: Reference, bench: Bench | null, machine: Machine, timings: number[] = [], gpuSeconds?: number): Here | null {
  const ours = ref.seconds[app][model];
  if (ours === undefined) return null;
  if (gpuSeconds !== undefined) return { seconds: gpuSeconds, source: "gpu", rough: false };
  if (timings.length >= MIN_TIMINGS) return { seconds: median(timings), source: "measured", rough: false };
  return scaled(ours, kind, app, ref, bench, machine);
}

// What an app knows about this computer, as its card lists need it: the desktop's own (source "desktop"), or the browser's.
export type Info = { source: "desktop" | "browser"; machine: Machine | null; bench: Bench | null; timings?: Record<string, number[]>;
  // The models that run on a graphics card now, with the seconds their check measured there (the desktop's; absent for the browser's models).
  gpu?: Record<string, number> };

// The line on a model's card, or null when nothing is known about this computer (or the model). `own`: the desktop app itself, whose
// figures are just estimates; the extension showing the desktop's figures says so.
export function figure(model: string, kind: "compute" | "memory", app: App, info: Info | null, ref: Reference, own: boolean, gpuSeconds?: number): string | null {
  if (!info?.machine) return null;
  // A model on the graphics card: the card's own timings (kept under "<model>@gpu") once there are five, else what its check measured. The processor's
  // timings and estimate are not the card's, so neither is used for it.
  const onCard = gpuSeconds ?? info.gpu?.[model];
  const cardTimings = info.timings?.[`${model}@gpu`] ?? [];
  const cardSeconds = onCard === undefined ? undefined : cardTimings.length >= MIN_TIMINGS ? median(cardTimings) : onCard;
  const here = estimate(model, kind, app, ref, info.bench, info.machine, info.timings?.[model], cardSeconds);
  return here ? label(info.source === "desktop" && !own ? fromDesktop(here) : here) : null;
}

// The rewriters' line: our seconds per 100 words scaled to this computer ("About 25 s per 100 words (estimate for this computer)"), or null
// when nothing is known about it.
export function per100(ours: number, kind: "compute" | "memory", app: App, info: Info | null, ref: Reference, own: boolean): string | null {
  if (!info?.machine) return null;
  const h = scaled(ours, kind, app, ref, info.bench, info.machine);
  if (!h) return null;
  return `About ${Math.round(h.seconds)} s per 100 words (${sourceText(info.source === "desktop" && !own ? fromDesktop(h) : h)})`;
}

// The speech model's line: our seconds per 10 s of speech scaled to this computer, or null when nothing is known about it.
export function per10s(ours: number, info: Info | null, ref: Reference): string | null {
  if (!info?.machine) return null;
  const h = scaled(ours, "compute", "extension", ref, info.bench, info.machine);
  if (!h) return null;
  return `About ${h.seconds < 10 ? h.seconds.toFixed(1) : Math.round(h.seconds)} s for 10 s of speech (${sourceText(h)})`;
}

// The newest 20 checks' seconds a sentence (no text), a list for one model; a value that isn't a positive number is dropped.
export function addTiming(list: number[] | undefined, seconds: number): number[] {
  const kept = Array.isArray(list) ? list : [];
  return Number.isFinite(seconds) && seconds > 0 ? [...kept, Math.round(seconds * 1e4) / 1e4].slice(-20) : kept;
}

// The relabel for figures that came from the desktop app's own details and test.
export const fromDesktop = (h: Here): Here => (h.source === "estimate" ? { ...h, source: "desktop" } : h);

const speedText = (s: number) => `About ${s < 1 ? s.toFixed(2).replace(/0$/, "") : s < 3 ? s.toFixed(1) : Math.round(s)} s a sentence`;
const SOURCE = { estimate: "estimate for this computer", desktop: "from the desktop app", measured: "measured on this computer", gpu: "measured on your graphics card" };
const sourceText = (h: Here) => (h.rough && h.source === "desktop" ? "rough estimate from the desktop app" : `${h.rough ? "rough " : ""}${SOURCE[h.source]}`);
export const label = (h: Here) => `${speedText(h.seconds)} (${sourceText(h)})`;

const sig2 = (n: number) => String(Number(n.toPrecision(2)));
const describe = (m: Machine) => {
  const cpu = m.cpu?.replace(/\((R|TM)\)/g, "").replace(/\s+CPU\s*@.*$/, "").replace(/\s+/g, " ").trim();
  const mem = m.memType && m.memType !== "unknown" ? `${m.memType}${m.memMhz ? `-${m.memMhz}` : ""}` : "";
  return [cpu, m.cores ? `${m.cores} cores` : m.threads ? `${m.threads} threads` : "", m.baseMhz ? `${sig2(m.baseMhz / 1000)} GHz` : "",
    m.ramGb ? `${Math.round(m.ramGb)} GB${mem ? ` ${mem}` : ""}` : mem].filter(Boolean).join(", ");
};

export function compareLine(machine: Machine, bench: Bench | null, ref: Reference, app: App): string {
  const r = ref.bench[app];
  const test = bench ? ` Speed test: ${sig2(bench.multi / r.multi)}× ours (compute), ${sig2(bench.memGbps / r.memGbps)}× (memory).` : "";
  return `Your computer: ${describe(machine)}. Ours: ${ref.name ?? describe(ref.machine)}.${test}`;
}
