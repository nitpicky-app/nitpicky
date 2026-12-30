// The Download buttons' work in the browser: a model's files from our Hugging Face repos into the browser's private storage. What to fetch comes from
// model-downloads.json (extension/tools/model_downloads.py writes it; the desktop app builds in the same file). Nothing is replaced until every file has arrived and its SHA-256 is right.
// What has arrived when the connection stops stays beside them as `<name>.<start of its SHA-256>.part`, and the next Download goes on from there.
import list from "./model-downloads.json" with { type: "json" };
import { GRAMMAR_FILES, OPTIONAL_FILES, rewriterFolder, speechFolder, slotFolder, type RewriterId } from "./model-files.ts";
import { sha256 } from "./sha256.ts";

export type Item = { name: string; url: string; sha256: string; bytes?: number };
export type Progress = (percent: number) => void;
const STALL = 30_000;

export function items(id: string): Item[] {
  const set = list.find((s) => s.id === id)!;
  return set.files.map((f) => ({ ...f, url: `https://huggingface.co/${set.repo}/resolve/main/${f.name}` }));
}
// Standard's repo also holds the desktop's gap model; the browser engine doesn't use it.
const forBrowser = (id: string) => items(id).filter((f) => [...GRAMMAR_FILES, ...OPTIONAL_FILES].includes(f.name));
export const megabytes = (files: Item[]) => Math.round(files.reduce((n, f) => n + (f.bytes ?? 0), 0) / 1e6);
export const BROWSER = { standard: forBrowser("standard"), light: forBrowser("light"), thorough: items("thorough") };

const hex = (sum: ArrayBuffer) => [...new Uint8Array(sum)].map((b) => b.toString(16).padStart(2, "0")).join("");
// The browser's own SHA-256 is quicker but reads the file whole: for the rewriters, which don't fit, there is ours.
const WHOLE = 1e9;
const right = async (file: File, f: Item) => (f.bytes === undefined || file.size === f.bytes)
  && (file.size > WHOLE ? await sha256(file) : hex(await crypto.subtle.digest("SHA-256", await file.arrayBuffer()))) === f.sha256;

/** Makes each folder hold exactly its files. Files already there and right are kept; on any failure or cancel the folders' files stay as they were. */
export async function download(jobs: { folder: any; files: Item[] }[], name: string, progress: Progress, signal: AbortSignal, { stall = STALL, size = 0 } = {}) {
  const all = jobs.flatMap(({ folder, files }) => files.map((f) => ({ ...f, folder })));
  // The checksum in the name: Standard's and Light's files share their names and their folder.
  const partOf = (f: Item) => `${f.name}.${f.sha256.slice(0, 8)}.part`;
  const missing: typeof all = [];
  for (const f of all) {
    const have = await f.folder.getFileHandle(f.name).then((h: any) => h.getFile(), () => null);
    if (!have || !(await right(have, f))) missing.push(f);
  }
  const total = missing.reduce((n, f) => n + (f.bytes ?? 0), 0) || size;
  const space = await navigator.storage?.estimate?.().catch(() => null), noRoom = `Couldn't download ${name}: there isn't enough free disk space.`;
  if (space?.quota !== undefined && total > space.quota - (space.usage ?? 0)) throw new Error(noRoom);
  let done = 0, full = false;
  const shown = () => { if (total) progress(Math.min(99, Math.floor((done / total) * 100))); };
  progress(0);
  const arrived: { folder: any; name: string; part: any }[] = [];
  try {
    for (const f of missing) {
      const part = await f.folder.getFileHandle(partOf(f), { create: true });
      const before: File = await part.getFile();
      if (before.size && (await right(before, f))) {
        arrived.push({ folder: f.folder, name: f.name, part });
        done += before.size;
        shown();
        continue;
      }
      let from = f.bytes !== undefined && before.size >= f.bytes ? 0 : before.size;
      // A cancel, or no data for `stall` ms, ends the request.
      const quiet = new AbortController();
      let timer = setTimeout(() => quiet.abort(), stall);
      const heard = () => { clearTimeout(timer); timer = setTimeout(() => quiet.abort(), stall); };
      try {
        const ask = () => fetch(f.url, { signal: AbortSignal.any([signal, quiet.signal]), headers: from ? { Range: `bytes=${from}-` } : {} });
        let reply = await ask();
        if (reply.status === 416) { from = 0; reply = await ask(); }
        if ([401, 403, 404].includes(reply.status)) throw new Error(`${name} isn't available to download yet.`);
        if (!reply.ok || !reply.body) throw new Error(`Couldn't download ${name}: the server answered ${reply.status}.`);
        if (reply.status !== 206) from = 0; // the whole file again
        const out = await part.createWritable({ keepExistingData: from > 0 });
        try {
          if (from) { await out.seek(from); done += from; shown(); }
          const reader = reply.body.getReader();
          for (;;) {
            const { value, done: end } = await reader.read();
            if (end) break;
            heard();
            await out.write(value);
            done += value.length;
            shown();
          }
          await out.close();
        } catch (e) {
          await out.close().catch(() => {}); // closing is what keeps the bytes for the next try
          throw e;
        }
        if (total && done >= total) progress(100);  // all of it is here: what is left is to check it, which takes a while for a big file
        if (!(await right(await part.getFile(), f))) {
          await f.folder.removeEntry(partOf(f));
          throw new Error(`Couldn't download ${name}: ${f.name} arrived damaged. Try again.`);
        }
        arrived.push({ folder: f.folder, name: f.name, part });
      } catch (e) {
        if (signal.aborted) throw new Error("The download was cancelled.");
        if (quiet.signal.aborted || e instanceof TypeError) throw new Error(`Couldn't download ${name}: the connection stopped. Download again to carry on from there.`);
        full = (e as Error).name === "QuotaExceededError";
        if (full) throw new Error(noRoom);
        throw e;
      } finally {
        clearTimeout(timer);
      }
    }
    for (const a of arrived) {
      await a.folder.removeEntry(a.name).catch(() => {});
      await a.part.move(a.name);
    }
    // Another model's files left in the folder would be loaded with this one's.
    for (const { folder, files } of jobs) {
      const names: string[] = [];
      for await (const n of folder.keys()) names.push(n);
      for (const n of names) if (!files.some((f) => f.name === n)) await folder.removeEntry(n, { recursive: true });
    }
    progress(100);
  } catch (e) {
    // A cancel, or a full disk, gives the space back.
    if (signal.aborted || full) for (const f of all) await f.folder.removeEntry(partOf(f)).catch(() => {});
    throw e;
  }
}

/** A grammar model. Thorough also needs Standard's files; Standard and Light share one folder. */
export async function downloadGrammar(id: "standard" | "light" | "thorough", name: string, progress: Progress, signal: AbortSignal) {
  const jobs = [{ folder: await slotFolder("grammar"), files: BROWSER[id === "light" ? "light" : "standard"] }];
  if (id === "thorough") jobs.push({ folder: await slotFolder("grammar-large"), files: BROWSER.thorough });
  await download(jobs, name, progress, signal);
}

/** The speech model: `entry` is its row in dictation-models.json (file name -> URL, file name -> SHA-256). */
export async function downloadSpeech(entry: { id: string; name: string; downloadMb: number; files: Record<string, string>; sha256: Record<string, string> }, progress: Progress, signal: AbortSignal) {
  const files = Object.entries(entry.files).map(([name, url]) => ({ name, url, sha256: entry.sha256[name]! }));
  await download([{ folder: await speechFolder(entry.id), files }], entry.name, progress, signal, { size: entry.downloadMb * 1e6 });
}

/** A rewriter, each in a folder of its own. */
export async function downloadRewriter(id: RewriterId, name: string, progress: Progress, signal: AbortSignal) {
  await download([{ folder: await rewriterFolder(id), files: items(`rewriter-${id}`) }], name, progress, signal);
}
