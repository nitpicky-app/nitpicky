// The grammar models' files in the browser's private storage (ported from public/models.js). grammar-engine.js reads them from
// models/grammar (Standard or Light: one slot) and models/grammar-large (Thorough, which shares the grammar slot's other files).
export const GRAMMAR_FILES = ["model.onnx", "config.json", "tokenizer.json", "verb-form-vocab.txt"];
// The masked-LM check (mlm.js): Standard's, in its fp16 graphs. Light has none (it stays on its own folder).
export const MLM_FILES = ["mlm.f16.onnx", "detector.f16.onnx", "mlm.json", "mlm-tokenizer.json"];
export const OPTIONAL_FILES = ["head-soundalike.json", "head-punct.json", "head-possessive.json", "spelling.json", "easy.onnx", ...MLM_FILES];
export const THOROUGH_FILES = ["model.onnx", "config.json", "tokenizer.json"];

const models = async () => (await navigator.storage.getDirectory()).getDirectoryHandle("models", { create: true });
export const slotFolder = async (name: "grammar" | "grammar-large") => (await models()).getDirectoryHandle(name, { create: true });

export async function filesIn(name: "grammar" | "grammar-large"): Promise<{ name: string; size: number }[]> {
  const folder = await slotFolder(name), out: { name: string; size: number }[] = [];
  for await (const [file, handle] of (folder as any).entries()) {
    if (handle.kind === "directory") continue;
    out.push({ name: file, size: (await handle.getFile()).size });
  }
  return out.sort((a, b) => a.name.localeCompare(b.name));
}

export const hasAll = (have: { name: string }[], need: string[]) => need.every((n) => have.some((f) => f.name === n));

async function write(name: "grammar" | "grammar-large", wanted: Record<string, File | undefined>) {
  const folder = await slotFolder(name);
  for (const [file, data] of Object.entries(wanted)) {
    if (!data) continue;
    const writable = await (await folder.getFileHandle(file, { create: true })).createWritable();
    await writable.write(data);
    await writable.close();
  }
}

// Standard takes fp16 (it matches the Python tier exactly), Light int8 (half the size); either falls back to the other, then fp32.
export async function copyGrammar(files: File[], light: boolean) {
  const order = light ? ["int8", "fp16"] : ["fp16", "int8"];
  const pick = (stem: string) => [...order.map((p) => `${stem}.${p}.onnx`), `${stem}.onnx`].map((n) => files.find((f) => f.name === n)).find(Boolean);
  const find = (n: string) => files.find((f) => f.name === n);
  // Light has no masked-LM check: files left by an earlier Standard would switch it on, with Light's own spelling.json
  if (light) for (const n of MLM_FILES) await (await slotFolder("grammar")).removeEntry(n).catch(() => {});
  // ... and a folder that holds them (Standard's) never gives them to Light: Light comes from its own folder (the int8 model and its heads)
  const optional = light ? OPTIONAL_FILES.filter((n) => !MLM_FILES.includes(n)) : OPTIONAL_FILES;
  await write("grammar", { ...Object.fromEntries([...GRAMMAR_FILES.slice(1), ...optional].map((n) => [n, find(n)])), "model.onnx": pick("model"), "easy.onnx": pick("easy") });
}

// Thorough: the large student, fp16 only (int8 halved a large tagger's recall).
export async function copyThorough(files: File[]) {
  const find = (n: string) => files.find((f) => f.name === n);
  await write("grammar-large", { "model.onnx": find("model.fp16.onnx") || find("model.onnx"), "config.json": find("config.json"), "tokenizer.json": find("tokenizer.json") });
}

export async function removeSlot(name: "grammar" | "grammar-large") {
  const folder = await slotFolder(name);
  for (const f of await filesIn(name)) await folder.removeEntry(f.name);
}

// The speech models (dictation): models/speech/<id>, the files named in NitpickyDictationRoute.MODELS. dictation.js reads them from there.
export const speechFolder = async (id: string) => (await (await models()).getDirectoryHandle("speech", { create: true })).getDirectoryHandle(id, { create: true });

export async function speechFilesIn(id: string): Promise<{ name: string; size: number }[]> {
  const folder = await speechFolder(id), out: { name: string; size: number }[] = [];
  for await (const [file, handle] of (folder as any).entries()) {
    if (handle.kind !== "directory") out.push({ name: file, size: (await handle.getFile()).size });
  }
  return out.sort((a, b) => a.name.localeCompare(b.name));
}

// Copies the named files out of a picked folder; the names it found are returned so a wrong folder is told what it lacked.
export async function copySpeech(id: string, files: File[], wanted: string[]) {
  const folder = await speechFolder(id);
  for (const file of wanted) {
    const data = files.find((f) => f.name === file);
    if (!data) continue;
    const writable = await (await folder.getFileHandle(file, { create: true })).createWritable();
    await writable.write(data);
    await writable.close();
  }
}

export async function removeSpeech(id: string) {
  const folder = await speechFolder(id);
  for (const f of await speechFilesIn(id)) await folder.removeEntry(f.name);
}

// The rewriters: models/rewriter-2b and models/rewriter-4b, one file each. background.js and rewriter-engine.js read them from there.
export type RewriterId = "2b" | "4b";
export const rewriterFolder = async (id: RewriterId) => (await models()).getDirectoryHandle(`rewriter-${id}`, { create: true });
export const hasRewriter = async (id: RewriterId, file: string): Promise<boolean> => (await rewriterFolder(id)).getFileHandle(file).then(() => true, () => false);
export const removeRewriter = async (id: RewriterId) => (await models()).removeEntry(`rewriter-${id}`, { recursive: true }).catch((e: Error) => { if (e.name !== "NotFoundError") throw e; });
