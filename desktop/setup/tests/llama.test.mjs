import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { llamaFiles, runtimeFiles, buildOf } from "../scripts/llama.mjs";

const folder = (names) => {
  const d = fs.mkdtempSync(path.join(os.tmpdir(), "nitpicky-llama-"));
  for (const n of names) fs.writeFileSync(path.join(d, n), n);
  return d;
};
// Stands in for the import table: what each file needs to start.
const needs = { "llama-server.exe": ["llama-server-impl.dll", "kernel32.dll", "vcruntime140.dll"], "llama-server-impl.dll": ["llama.dll", "msvcp140.dll"], "llama.dll": ["ggml.dll"], "ggml.dll": [], "ggml-base.dll": ["libomp.dll"],
  "ggml-cpu-x64.dll": ["ggml-base.dll"], "ggml-vulkan.dll": ["vulkan-1.dll"] };
const read = (file) => needs[path.basename(file)] ?? [];

test("llama-server goes with every DLL it starts with, its processor and graphics backends, and the Visual C++ runtime; the other tools stay out", () => {
  const llama = folder([...Object.keys(needs), "libomp.dll", "llama-cli.exe", "ggml-rpc.dll", "LICENSE-LLVM-OpenMP"]), crt = folder(["vcruntime140.dll", "msvcp140.dll", "vccorlib140.dll"]);
  const got = llamaFiles(llama, crt, read).map((f) => path.basename(f)).sort();
  assert.deepEqual(got, ["LICENSE-LLVM-OpenMP", "ggml-base.dll", "ggml-cpu-x64.dll", "ggml-vulkan.dll", "ggml.dll", "libomp.dll", "llama-server-impl.dll", "llama-server.exe", "llama.dll", "msvcp140.dll", "vcruntime140.dll"]);
});
test("a folder that lacks one of them is refused, by name", () => {
  assert.throws(() => llamaFiles(folder(["llama-server.exe"]), folder(["vcruntime140.dll"]), read), /llama-server-impl\.dll/);
  assert.throws(() => llamaFiles(folder([]), folder([]), read), /llama-server\.exe/);
  const llama = folder([...Object.keys(needs), "libomp.dll"]);
  assert.throws(() => llamaFiles(llama, folder(["msvcp140.dll"]), read), /vcruntime140\.dll/);
});
test("the build number is read from --version, old and new", () => {
  assert.equal(buildOf("version: 1.1.1-dev (build 13132, commit 756aea708)\nbuilt with Clang"), 13132);
  assert.equal(buildOf("version: 12144 (abc123)"), 12144);
  assert.equal(buildOf("nonsense"), null);
});
test("the app's own exe brings the Visual C++ files it starts with, and what those need", () => {
  const crt = folder(["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll"]), table = { "app.exe": ["msvcp140_1.dll", "kernel32.dll"], "msvcp140_1.dll": ["msvcp140.dll"], "msvcp140.dll": ["vcruntime140.dll"] };
  const got = runtimeFiles(["C:/x/app.exe"], [crt], (f) => table[path.basename(f)] ?? []);
  assert.deepEqual(got.map((f) => path.basename(f)).sort(), ["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll"]);
});
