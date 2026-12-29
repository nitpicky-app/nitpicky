// What the setup exe carries besides the app: llama-server (the rewriter and the 12B run on it) with the DLLs it starts with, and the Visual C++ runtime
// files the app and llama-server need. A clean Windows has neither. They sit beside the app's exe, where Windows looks before PATH, so
// a bare "llama-server" (desktop/server/src/supervisor.rs) finds this one.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { normalImports } from "./imports.mjs";

// Not part of Windows: a file that needs one of these and doesn't find it here can't start on a clean PC.
const OURS = /^(vcruntime|msvcp|concrt|vcomp|ggml|llama|mtmd|libomp)/;

/** The files in `dirs` that `roots` need to start, and what those need, without the roots. Throws on one that is missing. */
export function runtimeFiles(roots, dirs, read = normalImports) {
  const found = new Map(), queue = [...roots];
  while (queue.length) {
    const file = queue.pop();
    for (const name of read(file)) {
      if (found.has(name)) continue;
      const at = dirs.map((d) => path.join(d, name)).find((f) => fs.existsSync(f));
      if (!at && OURS.test(name)) throw new Error(`${path.basename(file)} needs ${name}, which isn't in ${dirs.join(" or ")}`);
      if (!at) continue;  // Windows' own
      found.set(name, at);
      queue.push(at);
    }
  }
  return [...found.values()];
}

/** llama-server.exe in `llama` and all it needs from there and from `crt`: its processor and Vulkan backends are loaded by name at run time. */
export function llamaFiles(llama, crt, read = normalImports) {
  const exe = path.join(llama, "llama-server.exe");
  if (!fs.existsSync(exe)) throw new Error(`no llama-server.exe in ${llama}`);
  const all = fs.readdirSync(llama), take = (re) => all.filter((n) => re.test(n)).map((n) => path.join(llama, n));
  const roots = [exe, ...take(/^ggml-(cpu.*|vulkan)\.dll$/i)];
  return [...new Set([...roots, ...runtimeFiles(roots, [llama, crt], read), ...take(/^LICENSE/)])];
}

/** The build number in `llama-server --version`'s text, or null. */
export const buildOf = (text) => Number(/build (\d+)/.exec(text)?.[1] ?? /version: (\d+) \(/.exec(text)?.[1] ?? NaN) || null;

export function llamaFolder(given, needed) {
  const dir = given ?? path.dirname(execFileSync("where.exe", ["llama-server.exe"], { encoding: "utf8" }).split(/\r?\n/)[0]);
  const out = spawnSync(path.join(dir, "llama-server.exe"), ["--version"], { encoding: "utf8", timeout: 20_000 }), build = buildOf(`${out.stdout}${out.stderr}`);
  if (!build || build < needed) throw new Error(`the llama-server in ${dir} is build ${build ?? "unknown"}; the rewriters need ${needed} or newer`);
  return { dir, build };
}

/** Visual Studio's redistributable x64 runtime folder (the newest). */
export function crtFolder(given) {
  if (given) return given;
  for (const root of [process.env["ProgramFiles(x86)"], process.env.ProgramFiles].filter(Boolean)) {
    const found = fs.globSync("Microsoft Visual Studio/*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT", { cwd: root }).sort();
    if (found.length) return path.join(root, found.at(-1));
  }
  throw new Error("no Visual C++ redistributable folder (install the Visual Studio Build Tools, or pass --crt <folder>)");
}
