# Contributing

Bug reports and pull requests are welcome. For anything bigger than a fix, open an issue first, so you don't build something that won't be merged.

## A wrong or missed correction

Report it from inside Nitpicky, not here: **Report as wrong** on the suggestion's card, or **Report a problem** in the popup for something it missed. It comes to us privately. Issues are for bugs in the code.

## What gets merged

- **A false correction is worse than a missed one.** A change that finds more mistakes but also touches more correct text needs numbers for both.
- **The writer's voice stays.** Fragments, sentences that start with And or But, and casual text are not mistakes.
- **Nothing leaves the computer** unless the writer asked for it with a click or a switch.

## Set up

You need Node 26. For the Windows app you also need Rust (stable, MSVC) and the Visual Studio C++ build tools.

```
cd extension && npm install && node setup-grammar.mjs   # the last one fetches the runtime for the models
cd desktop/app && npm install                                              # the Windows app
cd desktop/setup && npm install                                            # its installer
```

`cd extension && npm run build` makes `.output/chrome-mv3`, a folder to load in `chrome://extensions` with Developer mode on. [desktop/README.md](../desktop/README.md) says how to build the Windows app.

## Test

These need no model files, and GitHub runs the same ones on each pull request ([tests.yml](workflows/tests.yml)):

| Part | Command |
|---|---|
| Extension, types | `cd extension && npm run check` |
| Extension, scripts | `node extension/tests/engine/test-llm.js`, and the other `test-*.js` files there |
| Extension, pages (headless Chrome) | `cd extension && npm run build:test && node tests/run-page-tests.mjs "demo.html?test"` |
| Windows app, pages | `cd desktop/app && npm run check && npm test` |
| Windows app, Rust | `cd desktop && cargo test --release -p nitpicky-engine --lib`, then `-p nitpicky-win --lib` and `-p nitpicky-app --bins` |
| Feedback service | `cd feedback && npm install && npm test` |

Write the failing test first when you fix a bug.

**The engine exists twice here**, in JavaScript (`extension/public/`) and Rust (`desktop/engine/`), and both must give the same answer for the same text. Change them in the same pull request. A third copy, in Python, is in [nitpicky-research](https://github.com/nitpicky-app/nitpicky-research); the tests that compare all three need the model files, so a maintainer runs those before merging. Say in the pull request that the engine changed.

## Using a coding agent

Point it at [AGENTS.md](../AGENTS.md). Read what it wrote before you open the pull request: you are the one we will ask about it.

## Test sentences and data

- Write your own test sentences. Don't paste someone else's writing, or sentences from a dataset.
- Never add the output of a commercial writing tool, as a test, an example or training data.
- New training data needs its licence recorded in [DATA_LICENSES.md](../docs/DATA_LICENSES.md) before it is used.

## Licence

Code you contribute is under [Apache 2.0](../LICENSE), like the rest of the code. The models have their own licences, on their pages.

Found a security problem? See [SECURITY.md](SECURITY.md).
