// Builds Nitpicky-Setup-<version>.exe: the setup window with the app's release files inside it.
//   node desktop/setup/scripts/build-setup.mjs [--app-exe <path>] [--no-app-build] [--out <folder>] [--version <x.y.z>] [--llama <folder>] [--crt <folder>] [--test-product]
// 1. the app's release build (`npx tauri build --no-bundle` in desktop/app: the pages go into the exe) unless --no-app-build,
// 2. the setup (cargo build --release --features custom-protocol in desktop/setup/src-tauri; its page is built by its build.rs),
// 3. `pack` writes the exe with the payload: the app's exe, the NOTICE files, DirectML.dll when it sits beside the exe, and
//    llama-server with the Visual C++ runtime (llama.mjs): from --llama, else the one on PATH; the runtime from --crt, else Visual Studio's folder.
//    A stand-in exe (--app-exe) gets them only with --llama.
// Needs `npm install` in desktop/app and desktop/setup once. --app-exe packs a given exe (a stand-in, in the tests) instead of the release build's.
// --test-product builds the tests' variant (it reads --test-root <dir> --test-id <id>): never ship it.
import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { mustStartWithout } from "./imports.mjs";
import { crtFolder, llamaFiles, llamaFolder, runtimeFiles } from "./llama.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const setup = path.join(here, "..");
const desktop = path.join(setup, "..");
const arg = (flag) => { const i = process.argv.indexOf(flag); return i >= 0 ? process.argv[i + 1] : undefined; };
// Folders and files are read from where the command runs; the steps below run elsewhere.
const at = (flag) => arg(flag) && path.resolve(arg(flag));
const has = (flag) => process.argv.includes(flag);
const run = (cmd, args, cwd, env = {}) => execFileSync(cmd, args, { cwd, stdio: "inherit", shell: process.platform === "win32" && cmd === "npx", env: { ...process.env, ...env } });

const conf = JSON.parse(fs.readFileSync(path.join(desktop, "app", "src-tauri", "tauri.conf.json"), "utf8"));
const version = arg("--version") ?? conf.version;
const test = has("--test-product");

let appExe = at("--app-exe");
if (!appExe) {
  if (!has("--no-app-build")) run("npx", ["tauri", "build", "--no-bundle"], path.join(desktop, "app"));
  appExe = path.join(desktop, "target", "release", "nitpicky-app.exe");
  if (fs.existsSync(appExe)) mustStartWithout(appExe, ["directml.dll", "d3d12.dll"]);
}
if (!fs.existsSync(appExe)) throw new Error(`the app's exe is missing: ${appExe}`);
// The licences of the word data inside the app.
const notices = ["NOTICE-SCOWL.txt", "NOTICE-WordNet.txt"].map((f) => path.join(desktop, "..", "extension", "public", f));
for (const notice of notices) if (!fs.existsSync(notice)) throw new Error(`missing ${notice}`);

const features = test ? "custom-protocol,test-product" : "custom-protocol";
const manifest = path.join(setup, "src-tauri", "Cargo.toml");
// The tests' variant builds in a folder of its own, so a shipped exe can never be one of them.
const targetDir = path.join(setup, "src-tauri", test ? "target-test" : "target");
run("cargo", ["build", "--release", "--manifest-path", manifest, "--features", features, "--target-dir", targetDir], setup);
const target = path.join(targetDir, "release");

const out = path.resolve(arg("--out") ?? path.join(setup, "out"));
fs.mkdirSync(out, { recursive: true });
const name = test ? `Nitpicky-Setup-TEST-${version}.exe` : `Nitpicky-Setup-${version}.exe`;
const file = path.join(out, name);
// DirectML.dll (about 18 MB) sits beside the app's exe in the release folder: the graphics card switches need this copy, not the older one some
// Windows 10 versions carry. A stand-in exe (--app-exe, the tests) has none beside it, and the setup then holds the exe and the notices only.
const directml = path.join(path.dirname(appExe), "DirectML.dll");
const companions = () => {
  const needed = Number(/MIN_QWEN35_BUILD: u32 = (\d+)/.exec(fs.readFileSync(path.join(desktop, "server", "src", "supervisor.rs"), "utf8"))[1]);
  const { dir, build } = llamaFolder(at("--llama"), needed), crt = crtFolder(at("--crt"));
  console.log(`llama-server build ${build} from ${dir}\nVisual C++ runtime from ${crt}`);
  return [...new Set([...llamaFiles(dir, crt), ...runtimeFiles([appExe], [crt])]), path.join(setup, "NOTICE-LLAMACPP.txt")];
};
const files = [appExe, ...notices, ...(fs.existsSync(directml) ? [directml] : []), ...(!arg("--app-exe") || arg("--llama") ? companions() : [])];
run(path.join(target, "pack.exe"), [path.join(target, "nitpicky-setup.exe"), file, version, ...files], setup);
const size = fs.statSync(file).size;
console.log(`${file}\n${size} bytes (${(size / 1048576).toFixed(1)} MB), sha256 ${crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex")}`);
