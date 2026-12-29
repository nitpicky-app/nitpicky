# Nitpicky for Windows

The desktop app checks what you write in other programs, and runs the larger models for the browser extension. This page is for people who want to build it or change it. To install it, see the [main README](../README.md).

[Folders](#folders) • [Build and run](#build-and-run) • [Models](#models) • [Tests](#tests) • [Command-line tools](#command-line-tools) • [How it behaves](#how-it-behaves)

## Folders

| Folder | What it is |
|---|---|
| `engine/` | The checking engine, a Rust copy of the extension's (`extension/public/*.js`): taggers, spelling, rules, filters, the rewriter and dictation |
| `win/` | Reads and corrects text boxes in other programs, through Windows' UI Automation |
| `server/` | Runs llama-server for the 12B and the rewriters, and answers the extension |
| `engine-cli/` | A command-line tool that the comparison tests use |
| `app/` | The app itself (Tauri 2). Rust is in `app/src-tauri/`, the pages are in `app/ui/` (Svelte) |
| `setup/` | The installer, a small Tauri app with the desktop app packed inside. It is a separate Cargo workspace |

The engine gives the same answers as the extension's JavaScript and the Python in [nitpicky-research](https://github.com/nitpicky-app/nitpicky-research). If you change a rule here, change the JavaScript too.

## Build and run

You need:

- Rust, from [rustup.rs](https://rustup.rs)
- Visual Studio Build Tools with "Desktop development with C++"
- Node 26
- an internet connection for the first build, which downloads ONNX Runtime

From the repository's top folder, in PowerShell:

```powershell
npm --prefix extension ci
node extension/setup-grammar.mjs      # the runtime files that Read aloud needs
npm --prefix desktop/app ci
cd desktop/app
npx tauri build --no-bundle
..\target\release\nitpicky-app.exe --settings "$env:TEMP\nitpicky-dev.json"
```

`--settings` keeps your own settings out of it. On its first run the app opens a setup window where you can download a model.

If you already have the model files in `data/`, `app/scripts/try-it.ps1` builds the app and starts it with trial settings.

### The installer

```powershell
npm --prefix desktop/setup ci
node desktop/setup/scripts/build-setup.mjs
```

This builds the app and the setup, and writes `desktop/setup/out/Nitpicky-Setup-<version>.exe`. The setup also carries:

- **llama-server**, build 12855 or newer, from your PATH or `--llama <folder>`
- **Microsoft's Visual C++ runtime files**, from Visual Studio or `--crt <folder>`

The published setup is built by GitHub with the same script ([release.yml](../.github/workflows/release.yml)).

It holds no models. It isn't code-signed, so Windows shows "Windows protected your PC": choose More info, then Run anyway.

## Models

The app's Download buttons put everything in the right place. To add files by hand, use these names.

**Grammar folder:** one folder for each model.

| Folder | Files |
|---|---|
| `light` | the files of [grammar-light](https://huggingface.co/nitpicky-app/grammar-light) |
| `standard` | the files of [grammar-standard](https://huggingface.co/nitpicky-app/grammar-standard) |
| `standard\large` | the files of [grammar-thorough](https://huggingface.co/nitpicky-app/grammar-thorough). Thorough also uses Standard's files |

`model.onnx`, `config.json`, `tokenizer.json` and `verb-form-vocab.txt` are required in `light` and `standard`. Each of the others turns on one step, such as spelling or the check for wrong real words, and that step is off when its files are missing.

**Model folder:** the `.gguf` files that llama-server runs.

| File | Model |
|---|---|
| `nitpicky-grammar-12b.Q4_K_M.gguf` | The 12B |
| `nitpicky-rewriter-2b.Q8_0.gguf` | The rewriter |
| `nitpicky-rewriter-4b-rs4d.Q8_0.gguf` | The larger rewriter |

Settings are in `%APPDATA%\nitpicky\settings.json`.

## Tests

```powershell
npm --prefix desktop/app run check
npm --prefix desktop/app test
npm --prefix desktop/setup run check
npm --prefix desktop/setup run build
npm --prefix desktop/setup test
cd desktop
cargo test --release --workspace
```

Tests that need a model or a real screen print `SKIPPED` and count as passed, so read the output. These variables turn them on:

| Variable | What it does |
|---|---|
| `NITPICKY_TEST_GGUF=<file>` | Runs the server tests with this small `.gguf` model |
| `NITPICKY_TEST_UI=1` | Opens test windows, types into them and uses the clipboard. **It takes over the screen and keyboard for several minutes** |
| `NITPICKY_TEST_OFFICE=1` | With the one above, also tests Word and PowerPoint. It skips a program that is already open |

- Run the screen tests one at a time, for example `cargo test --release -p nitpicky-app --test panel`. They can fail when another window takes the focus, so run a failed one again first.
- `node desktop/setup/tests/e2e.mjs --shots <folder>` installs and removes a test copy with the real setup, under names of its own. It never touches an installed Nitpicky.
- The tests that compare Rust, JavaScript and Python are in nitpicky-research and need the model files.

## Command-line tools

`cargo build --release` in `desktop/` puts these in `desktop/target/release`.

### nitpicky-serve

Runs the 12B and the rewriters without the app. The extension finds it on port 8080.

```
nitpicky-serve.exe nitpicky-serve.json
```

```json
{
  "model_dir": "C:/Users/you/nitpicky-models",
  "state_dir": "C:/Users/you/AppData/Local/nitpicky/server"
}
```

| Field | Default | What it does |
|---|---|---|
| `model_dir` | required | The folder with the `.gguf` files |
| `state_dir` | required | Where the log and llama-server's model list go |
| `llama_server` | the one on PATH | The path to `llama-server.exe`, build 12855 or newer |
| `port` | `8080` | The port the extension talks to |
| `threads` | processor threads minus 4 | Threads for each model |
| `rewriter` | `"2b"` | `"2b"` or `"4b"` |
| `grammar_12b` | `false` | Adds the 12B, which needs about 9 GB of memory |

It prints one line of JSON when it is ready and one whenever a model's state changes. Type `quit` to stop it. If it can't start, it says why and exits with code 2. If llama-server stops later, it exits with code 3 and `llama-server.log` has the reason.

### nitpicky-watch

Checks the text box you are typing in, without the app, and prints what it finds as JSON.

```
nitpicky-watch.exe --grammar <folder of one grammar model>
```

Type `accept <id>`, `dismiss <id>`, `pause`, `resume` or `quit`. After `accept` or `dismiss`, click back into the text box. `--never a.exe,b.exe` leaves programs alone, and `--careful http://127.0.0.1:8080` adds the 12B through `nitpicky-serve`.

### nitpicky-engine-cli

Runs one part of the engine on a file. Run it without arguments for the list, or see `engine-cli/src/main.rs`.

## How it behaves

Things to keep true when you change the app.

**Privacy**

- It reads only the text box with the cursor. It never reads password boxes, and it always skips browsers (the extension checks those), terminals and code editors.
- The server listens on this computer only. It answers the extension and local programs, and refuses web pages.
- Reports are sent only if the writer turned on sharing or pressed Send. Emails, links, @handles and numbers are masked first.
- Dictation audio stays in memory and is dropped once it is text.

**Speed**

- A click changes something on screen within 100 ms. Slower work runs off the main thread and shows a loading state.
- Commands that run on the main thread are listed, with the reason, in `app/src-tauri/src/command_audit.rs`. A test fails when a new one isn't.
- `NITPICKY_TIMING=1` prints how long clicks and startup take.

**Graphics cards**

- Models run on the processor until someone turns on "Use graphics card".
- The app then runs the same sentences on both, and keeps the card only if the answers match.
- After a driver or app update, the processor is used until the comparison is run again.

**When something fails**

- A part that didn't start stays on Home with its error and a Troubleshoot page (`app/src-tauri/src/troubleshoot.rs`).
- Quit ends the app and its model processes within 2 seconds.
