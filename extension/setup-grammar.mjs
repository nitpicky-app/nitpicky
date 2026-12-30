// Fetches the runtimes for the models: onnxruntime-web's WebAssembly build (grammar, voice, dictation) into public/grammar, and wllama, llama.cpp's
// WebAssembly and WebGPU build (the rewriter), into public/wllama. Both are MIT licensed. Only the files the extension loads are kept.
//
//   node extension/setup-grammar.mjs
//
// The models themselves are not fetched here: the extension downloads them from Hugging Face when asked, or loads them from a folder.
import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const RUNTIME = "onnxruntime-web@1.31.1";  // the version the parity tests ran (nitpicky_model/test_engine_parity.py)
const FILES = ["ort.wasm.min.mjs", "ort-wasm-simd-threaded.wasm", "ort-wasm-simd-threaded.mjs"];  // MIT (DATA_LICENSES.md); the package ships no LICENSE file
const REWRITER = "@wllama/wllama@4.1.0";

const publicFolder = join(dirname(fileURLToPath(import.meta.url)), "public");
const work = mkdtempSync(join(tmpdir(), "nitpicky-grammar-"));

// `npm pack` only downloads the package. Nothing gets installed, and no install scripts run.
function unpack(name, folder) {
  mkdirSync(join(work, folder));
  const file = execSync(`npm pack ${name} --silent`, { cwd: join(work, folder), encoding: "utf8" }).trim().split("\n").pop();
  execSync(`tar -xzf "${file}"`, { cwd: join(work, folder) });
  return join(work, folder, "package");
}

function grammar() {
  const from = unpack(RUNTIME, "ort"), target = join(publicFolder, "grammar");
  mkdirSync(target, { recursive: true });
  for (const name of FILES) {
    const file = existsSync(join(from, "dist", name)) ? join(from, "dist", name) : join(from, name);
    if (!existsSync(file)) throw new Error(`${name} is not in ${RUNTIME}`);
    copyFileSync(file, join(target, name));
  }
  console.log(`${RUNTIME}: ${FILES.join(", ")} -> extension/public/grammar`);
}

// wllama puts its worker's code together as it starts and runs it from a blob: address, which an extension may not do. The same code is put together here
// instead, in two files: worker.js (its worker) and thread.js (that worker's threads). The settings it writes into the code come in the address.
function rewriter() {
  const from = unpack(REWRITER, "wllama"), target = join(publicFolder, "wllama"), read = (name) => readFileSync(join(from, name), "utf8");
  const once = (text, find, put) => {
    if (text.split(find).length !== 2) throw new Error(`${REWRITER} has changed: ${find.slice(0, 60)}`);
    return text.replace(find, () => put);
  };
  const parts = read("src/workers-code/generated.ts"), part = (name) => JSON.parse(parts.match(new RegExp(`^export const ${name} = (".*");$`, "m"))[1]);
  const wasm = readFileSync(join(from, "esm/wasm/wllama.wasm"));
  const glue = read("src/worker.ts").match(/^const JSPI_STUB = `\n([\s\S]*?)`;$/m)[1] + new TextDecoder().decode(WebAssembly.Module.customSections(new WebAssembly.Module(wasm), "wllama_js")[0]);
  const noGpu = (when) => `if (${when}) try { Object.defineProperty(WorkerNavigator.prototype, "gpu", { get: () => ({ requestAdapter: async () => null }) }); } catch {}\n`;
  const about = `// Put together from ${REWRITER} (MIT, LICENCE beside this file) by setup-grammar.mjs.\n`;
  mkdirSync(target, { recursive: true });
  writeFileSync(join(target, "worker.js"), [`${about}const RUN_OPTIONS = JSON.parse(decodeURIComponent(location.search.slice(1)));\n${noGpu("RUN_OPTIONS.noWebGPU")}`, part("WEBGPU_POLL_PATCH_CODE"),
    `function wModuleInit() { ${once(glue, "var Module", "var ___Module")}; return Module; }`, part("RPC_TRANSPORT_WORKER_CODE"), part("LLAMA_CPP_WORKER_CODE")].join(";\n\n"));
  writeFileSync(join(target, "thread.js"), [about + part("RPC_TRANSPORT_WORKER_CODE"), noGpu('location.search === "?no-gpu"') + glue].join(";\n"));
  let main = read("esm/index.min.js").replace(/\n\/\/# sourceMappingURL=.*\s*$/, "\n");
  main = once(main, "this.worker=createWorker(l)", 'this.worker=new Worker(new URL("worker.js?"+encodeURIComponent(JSON.stringify({...s,noWebGPU:!!this.resources.noWebGPU})),import.meta.url),{type:"module"})');
  main = once(main, 'new Blob([RPC_TRANSPORT_WORKER_CODE,";\\n",r],{type:"text/javascript"})', 'new URL("thread.js"+(this.resources.noWebGPU?"?no-gpu":""),import.meta.url).href');
  writeFileSync(join(target, "wllama.js"), main);
  writeFileSync(join(target, "wllama.wasm"), wasm);
  copyFileSync(join(from, existsSync(join(from, "LICENCE")) ? "LICENCE" : "LICENSE"), join(target, "LICENCE"));
  console.log(`${REWRITER} -> extension/public/wllama`);
}

try {
  grammar();
  rewriter();
} finally {
  rmSync(work, { recursive: true, force: true });
}
