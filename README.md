<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/wordmark-dark.svg">
  <img src="website/wordmark.svg" width="300" alt="Nitpicky">
</picture>

**An open source grammar checker for Windows, Chrome and Edge that runs on your own computer.**

[![Newest release](https://img.shields.io/github/v/release/nitpicky-app/nitpicky?label=release&labelColor=1b1a17&color=b9d9e0)](https://github.com/nitpicky-app/nitpicky/releases/latest)
[![Tests](https://img.shields.io/github/actions/workflow/status/nitpicky-app/nitpicky/tests.yml?branch=main&label=tests&labelColor=1b1a17)](https://github.com/nitpicky-app/nitpicky/actions/workflows/tests.yml)
[![Code: Apache 2.0](https://img.shields.io/badge/code-Apache_2.0-b9d9e0?labelColor=1b1a17)](LICENSE)
[![Models on Hugging Face](https://img.shields.io/badge/models-Hugging_Face-b9d9e0?labelColor=1b1a17&logo=huggingface)](https://huggingface.co/nitpicky-app)

[Features](#features) • [Install](#install) • [Models](#models) • [Benchmarks](#benchmarks) • [Privacy](#privacy) • [Build it](#build-it) • [Website](https://nitpicky-app.github.io/nitpicky/)

<p><img src="docs/brand/demo.gif" width="800" alt="Nitpicky underlines four mistakes in a message, explains each one and fixes them. Then it rewrites a selected passage, and fixes a mistake in a Windows text editor."></p>

</div>

Nitpicky underlines grammar, spelling and punctuation mistakes while you write and explains each one, and nothing in your text changes until you accept a suggestion. It tries to correct only what is wrong, so slang, sentence fragments and informal writing should be left as they are. This repository has the Windows app, the browser extension and the code that runs the models. We trained the grammar and rewriting models ourselves, starting from other open models, and publish them on [Hugging Face](https://huggingface.co/nitpicky-app).

> [!NOTE]
> Nitpicky is in beta and only works with English. It misses a lot of mistakes, and it sometimes marks something that was already right. Part of the reason is training data: there is very little everyday writing with corrections that anyone can use, and most of what is public is essays by people learning English. If you want to help with that, you can turn on **Share suggestions** in Settings, which sends us the sentence and whether you accepted the fix, or press **Report as wrong** on a suggestion that's wrong. Sharing is off by default, and [Privacy](#privacy) says what it sends.

## Features

In the Windows app and the browser extension:

- **Grammar, spelling and punctuation:** checks each sentence when you pause typing, and gives the reason for every fix. It covers verb forms, articles, missing words, typos, apostrophes, commas, run-on sentences and words that sound alike.
- **Four kinds of English:** uses US, UK, Canadian or Australian spelling, and can suggest the spelling of the one you choose.
- **The last comma in a list:** leaves “eggs, milk, and bread” or “eggs, milk and bread” as you wrote it, or makes every list the same if you choose always or never in the settings.
- **Rules you can turn off:** there are 57, and 25 of them only hold suggestions back, for example on names, slang, quotes and text in other languages.
- **Personal dictionary:** add names and words that it should stop marking. You can also bring back a suggestion you dismissed.
- **Pausing:** turn checking off for one website, app or text box.
- **Counts:** shows words, characters and an estimate of reading time.

You download these or turn them on separately:

- **Rewriting:** suggests another wording for a passage you select. The model is a 2 GB download, or 4.5 GB for the larger one. It sometimes drops a detail or changes the meaning, so read the result before you use it.
- **Dictation:** types what you say, either exactly or without the "um"s and repeated words. It misses some spoken corrections, and we have only tested it with recordings and a synthetic voice.
- **Read aloud:** reads a selected passage in one of nine voices.
- **Word lookup:** shows the meaning and synonyms of a word you double-click. It needs the internet.
- **Find sources:** searches for papers related to a passage. It needs the internet.
- **Other models:** use another grammar or rewriting model in place of ours, from a GGUF file or from Hugging Face. This is only in the Windows app.

It doesn't check whole documents for structure or consistency, detect plagiarism, or work on phones. The app is for Windows only. We haven't tested the extension on Mac or Linux.

## Install

To try the models before you install anything, open the [grammar demo](https://huggingface.co/spaces/nitpicky-app/grammar) or the [rewriter demo](https://huggingface.co/spaces/nitpicky-app/rewriter). They run in your browser.

### <img src="website/icons/windows.svg" width="18" alt=""> Windows

For Word, Notepad, email and your other programs.

1. Download `Nitpicky-Setup` from the [newest release](https://github.com/nitpicky-app/nitpicky/releases/latest) and run it.
2. If Windows says it doesn't know the publisher, choose **More info**, then **Run anyway**. The setup isn't signed yet.

### <img src="website/icons/google-chrome.svg" width="18" alt=""> <img src="website/icons/microsoft-edge.svg" width="18" alt=""> Chrome and Edge

For websites, Google Docs included. Nitpicky isn't in the browsers' stores, so you add it by hand.

1. Download the `-chrome.zip` from the [newest release](https://github.com/nitpicky-app/nitpicky/releases/latest) and extract it into a folder you'll keep, such as `Documents\Nitpicky`. The browser runs it from there.
2. Open `chrome://extensions` or `edge://extensions` and turn on **Developer mode**.
3. Press **Load unpacked** and select that folder.

The first start asks you to choose a model. To update, extract the new `.zip` over the same folder and press reload on the extensions page; your settings stay.

If something doesn't start or nothing gets underlined, open **Settings** in the app and choose **Nothing gets underlined?**, or press **Troubleshoot** beside the error. In the browser, the same pages are under **Help**. Nitpicky checks what is wrong and tells you how to fix it.

GitHub builds both downloads from the code in this repository ([release.yml](.github/workflows/release.yml)). To check a file you downloaded, run `gh attestation verify <file> -R nitpicky-app/nitpicky`.

## Models

There are four grammar models. You choose one during setup and can change it later.

| Model | Good for | Download | Memory |
|---|---|---|---|
| Light | Computers with little memory | 349 MB | 0.7 GB |
| **Standard** (default) | Emails, messages and other everyday writing | 1.1 GB | 2.9 GB |
| Thorough | Longer or more difficult texts, on a computer with 16 GB of memory | 1.9 GB | 5.3 GB |
| 12B (Windows app only) | Finding the most mistakes, at about 2 seconds a sentence | 7.4 GB | 9 GB |

### How they work

Light, Standard and Thorough are taggers, based on the [GECToR](https://arxiv.org/abs/2005.12592) method. A tagger doesn't write a new sentence. It reads the sentence and gives every word a label, such as "keep", "delete", "add a comma after this" or "change to the past tense", and it goes over the sentence a few times. We chose this because it is fast enough for an ordinary processor, and because a model that can only label words has fewer ways to rewrite something you meant.

In Standard, a sentence goes through several steps:

1. The main tagger, a DeBERTa-base model with about 140 million parameters, looks for all kinds of mistakes.
2. A second tagger of the same size looks only for run-on sentences, sound-alike words, apostrophes and verbs that don't agree with their subject, which the first one often missed.
3. A dictionary step fixes misspellings, and a small language model (distilroberta-base) looks for typos that happen to be real words, like *form* for *from*.
4. The rules fix simple slips and drop suggestions that change too much of the sentence, make casual text formal, or add words from a list of ones that AI models overuse.

Light has two taggers of the same design, stored in 8-bit so they are smaller, and skips the language model. Thorough replaces the main tagger with a DeBERTa-large. The 12B works differently: it is a fine-tuned Gemma 4 12B that writes out the corrected sentence, which the app compares with yours to find the separate edits.

### How we trained them

- **The main tagger in Standard** started from [gotutiyan's GECToR model](https://huggingface.co/gotutiyan/gector-deberta-base-5k) and was trained on about 532,000 sentences. For 350,000 of them, the corrections came from a vote between larger models: DeBERTa, RoBERTa and XLNet taggers that we fine-tuned, and a T5-large. The other 182,000 were corrected by people or were already right. They come from learner essays (W&I+LOCNESS and cLang-8), web text (CWEB), edits on Wikipedia and Stack Exchange, and old books and news.
- **The main tagger in Thorough** learned from the same vote's corrections.
- **The second tagger** was trained on examples of the four problems it looks for. Many of them we made with scripts, by removing an apostrophe from a correct sentence or joining two sentences. We also gave it correct sentences that look wrong, like dialect in dialogue, so that it learns to leave those alone.
- **The 12B** was fine-tuned with QLoRA on 100,000 sentence pairs, half of them corrected by people or already right, and half corrected by the same vote.
- **The rewriters** started from Qwen3.5 2B and 4B, and were trained in two steps. First they learned from 9,215 passages rewritten by another open model, [Smaug-Humanizer](https://huggingface.co/abacusai/Smaug-Humanizer) 12B. We kept only the rewrites that passed our checks, which look for changed names, numbers and meaning and for phrases AI models overuse. Then we took pairs of answers written by the 2B and trained both to prefer the better one, which was decided by fixed checks and by Gemma 4 31B. The 2B had 3,550 of these pairs and the 4B had 1,408.
- **Dictation and reading aloud** use models we didn't train: Cohere Transcribe 2 Nano and Pocket TTS.

We removed the test sentences from the training data. The scripts and data we trained with aren't in this repository.

> [!IMPORTANT]
> The code is under Apache 2.0, but the four grammar models are under [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/) and can't be used commercially, because the models we started from and some of the training data don't allow it. The rewriters are under CC BY-SA 4.0. We also trained [a second set of grammar models](https://huggingface.co/nitpicky-app/grammar-open) without any non-commercial data. You can use those commercially, but they find fewer mistakes: their Standard scored 64.5 on the BEA-2019 test, where the default Standard scores 72.1, and that was with an extra checking model that the apps can't run yet. [DATA_LICENSES.md](docs/DATA_LICENSES.md) lists every source.

## Benchmarks

### Grammar

We ran every model on the same sentences. The first four columns are F0.5 scores, which combine how many mistakes a model finds with how many of its fixes are right, and count a wrong fix as worse than a missed mistake. Higher is better. The last column is how many of 500 correct sentences from published fiction a model changed, so lower is better.

| Model | BEA-2019 | CoNLL-2014 | CWEB | GMEG | Correct fiction changed |
|---|--:|--:|--:|--:|--:|
| **Nitpicky 12B** | 76.8 | 64.6 | 56.5 | 71.2 | 2.2% |
| **Nitpicky Thorough** | 73.9 | 62.5 | 55.3 | 69.3 | 3.6% |
| **Nitpicky Standard** | 72.1 | 59.2 | 53.5 | 69.1 | 4.0% |
| **Nitpicky Light** | 71.2 | 58.9 | 51.8 | 67.4 | 3.2% |
| [GECToR DeBERTa-large](https://huggingface.co/gotutiyan/gector-deberta-large-5k) | 73.8 | 62.8 | 42.2 | 64.3 | 10.8% |
| GECToR RoBERTa-large (gotutiyan) | 73.0 | 60.6 | 41.9 | 63.7 | 11.2% |
| GECToR XLNet-large (gotutiyan) | 72.9 | 61.9 | 43.1 | 63.7 | 7.8% |
| GECToR-2024 (RoBERTa-large) | 72.8 | 61.3 | 39.4 | 65.9 | 12.4% |
| T5-large cLang-8 (gotutiyan) | 70.9 | 57.3 | 34.7 | 57.5 | 20.4% |
| [CoEdIT-large](https://huggingface.co/grammarly/coedit-large) | 56.5 | 49.2 | 26.7 | 67.6 | 36.4% |

BEA-2019 and CoNLL-2014 are mostly essays by people learning English. CWEB is text from websites, and GMEG here is its Wikipedia part.

Some things to know when you compare them:

- Our rows are the whole app, with its rules and spelling step, and the others are models on their own. Without the app, our four score 76.2, 73.5, 71.3 and 70.8 on BEA-2019, in the order of the table.
- We trained on 4,655 other sentences from CWEB, which helps our models on that test.
- Standard, the default, scores lower than four of the outside models on both essay tests.
- On CWEB, Standard finds about a third of the mistakes, and about 6 in 10 of its fixes match the ones an editor made.
- Our models are weakest on apostrophes, run-on sentences and sound-alike words. The taggers also read one sentence at a time, so they can miss a mistake that depends on the sentence before.

The [benchmarks page](https://nitpicky-app.github.io/nitpicky/benchmarks.html) has more tests, precision and recall, speed and sources. [The model card](docs/MODEL_CARD.md) has the details, including things we tried that didn't work.

### Rewriting

There is no standard test for rewriting that keeps the writer's voice, so we made our own from 250 passages. A rewrite counts as usable if it changes the wording and passes automatic checks on names, numbers, negation, meaning and overused AI phrases.

| | 2B (default) | 4B |
|---|--:|--:|
| Usable rewrite, best of up to four tries | 80.0% | 82.4% |
| Usable rewrite, one try and one retry | 72.8% | 75.6% |
| Download | 2.0 GB | 4.5 GB |

These checks can't tell whether a rewrite reads well, and we haven't yet had people compare the rewrites. Two AI judges found a change of meaning in about 7 in 100 rewrites by the 2B. We also used these passages to choose between versions, so expect somewhat lower numbers on new text.

## Privacy

Checking, rewriting, dictation and reading aloud all run on your computer. Your writing is only sent somewhere by the features below. The first three are off until you turn them on, and a report goes only when you press Send.

| Feature | What it sends | Where |
|---|---|---|
| Find sources | The passage you selected, when you click the button | Crossref |
| Word lookup | The word you double-clicked | Wiktionary, and Wikimedia Commons for the recording |
| Share suggestions | The sentence, the suggestion, whether you accepted it, and the rule, model, app and version | Our server |
| Report as wrong, Report a problem | The sentence and the suggestion, or what you type, with the model, app and version | Our server |

Before a sentence or a report is sent, email addresses, links, handles and numbers are masked, but people's names are not. We use them to test, train and fix Nitpicky and don't publish them.

The apps also download models from Hugging Face and ask GitHub for the newest version number at most once a day, which you can turn off.

## Build it

You need [Node](https://nodejs.org/) 26. This builds the browser extension:

```bash
git clone https://github.com/nitpicky-app/nitpicky.git
cd nitpicky/extension
npm install
node setup-grammar.mjs
npm run build
```

Then load `extension/.output/chrome-mv3` the way the install steps say. [The contributing guide](.github/CONTRIBUTING.md) has the tests, and [desktop/README.md](desktop/README.md) covers the Windows app.

| Folder | What's in it |
|---|---|
| [`extension/`](extension) | The browser extension, with the checking engine in JavaScript |
| [`desktop/`](desktop) | The Windows app and its installer, with the engine in Rust |
| [`shared/`](shared) | Word lists and test answers both engines use |
| [`feedback/`](feedback) | The service that receives shared suggestions |
| [`demo/`](demo) | The online demos: [grammar](https://huggingface.co/spaces/nitpicky-app/grammar) (Light, Standard and Thorough) and the [rewriter](https://huggingface.co/spaces/nitpicky-app/rewriter) |
| [`website/`](website) | The website |

The training and scoring code is in [nitpicky-research](https://github.com/nitpicky-app/nitpicky-research). Comments here that mention `nitpicky_model/`, `nitpicky_eval/`, `data/` or `runs/` mean that repository.
