// Fetches the runtime for the grammar model: onnxruntime-web's WebAssembly build, into extension/grammar.
// The same version the parity tests ran (nitpicky_model/test_engine_parity.py). MIT licensed; only the files the extension loads.
//
//   node extension/setup-grammar.mjs
//
// The model itself is not fetched here: the extension downloads it from Hugging Face on its first start, or loads it from a folder.
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const RUNTIME = "onnxruntime-web@1.31.1";
const FILES = ["ort.wasm.min.mjs", "ort-wasm-simd-threaded.wasm", "ort-wasm-simd-threaded.mjs"];  // MIT (DATA_LICENSES.md); the package ships no LICENSE file

const target = join(dirname(fileURLToPath(import.meta.url)), "public", "grammar");
const work = mkdtempSync(join(tmpdir(), "nitpicky-grammar-"));
try {
  // `npm pack` only downloads the package. Nothing gets installed, and no install scripts run.
  const file = execSync(`npm pack ${RUNTIME} --silent`, { cwd: work, encoding: "utf8" }).trim().split("\n").pop();
  execSync(`tar -xzf "${file}"`, { cwd: work });
  mkdirSync(target, { recursive: true });
  for (const name of FILES) {
    const from = existsSync(join(work, "package", "dist", name)) ? join(work, "package", "dist", name) : join(work, "package", name);
    if (!existsSync(from)) throw new Error(`${name} is not in ${RUNTIME}`);
    copyFileSync(from, join(target, name));
  }
  console.log(`${RUNTIME}: ${FILES.join(", ")} -> extension/grammar`);
} finally {
  rmSync(work, { recursive: true, force: true });
}
