# Nitpicky grammar models

This card covers the four grammar models in Nitpicky's browser extension and desktop app: how accurate they are, what they cost to run, how they were trained and where they fall short.

[The models](#the-four-models) • [Scores](#all-models-same-tests) • [Everyday mistakes](#everyday-mistakes) • [How it works](#how-it-works) • [Rules](#the-57-rules) • [Training](#training) • [What didn't work](#what-we-tried-that-didnt-work) • [Dictation](#dictation) • [Limits](#limits)

## The four models

| Model | Good for | Main part | Download | Memory | Where |
|---|---|---|---|---|---|
| [Light](https://huggingface.co/nitpicky-app/grammar-light) | older or low-memory computers | DeBERTa-base tagger, 8-bit | about 349 MB | about 0.7 GB | extension and desktop |
| [Standard](https://huggingface.co/nitpicky-app/grammar-standard) (default) | everyday writing, any computer | DeBERTa-base tagger | about 1.1 GB on the desktop, about 950 MB in the extension | about 2.9 GB | extension and desktop |
| [Thorough](https://huggingface.co/nitpicky-app/grammar-thorough) | longer or harder texts | DeBERTa-large tagger | about 1.9 GB with Standard's files | about 5.3 GB | extension and desktop |
| [12B](https://huggingface.co/nitpicky-app/grammar-12b) | the most mistakes found, if you can wait | Gemma 4 12B, fine-tuned | 7.4 GB | about 9 GB | desktop only |

- Everything runs on your own computer, and checking sends nothing anywhere.
- Memory was measured in Chrome on 32 GB DDR5 RAM and an Intel Core Ultra 9 285H, and in llama.cpp for the 12B. Thorough's was measured without the slip detector described below, so expect somewhat more. Chrome itself needs more on top.
- In Chrome on that machine a sentence takes about 0.14 s with Standard, 0.08 s with Light and 0.23 s with Thorough. Many computers are two to three times slower. The first check waits a few seconds while the models load.
- The weights are for **non-commercial use only** ([CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/)), because of the checkpoints they start from and part of the training data. [DATA_LICENSES.md](DATA_LICENSES.md) lists every source.

**What to expect.** The models are careful. On everyday web writing Standard fixes about a third of the mistakes, and about 6 in 10 of its fixes match the ones a human editor made. On correct sentences with intentional style, it changes 4 in 100 from fiction and 3 in 100 casual ones. Treat it as a second pair of eyes, not as proof that a text is clean.

## All models, same tests

We ran every model here on the same inputs. F0.5 combines how many mistakes a model finds (recall, R) with how many of its fixes are right (precision, P), and counts a wrong fix as worse than a missed one. Higher is better, except in the columns that count changes to correct sentences.

Nitpicky appears in two forms:

- **Model only:** the raw output of the main model. The outside models are run this way too, so compare them with these rows.
- **Whole app:** what you get when you install it, with the filters, the spelling step, the rules and the smaller models.

<!-- all-models-table:start -->

| Model | BEA-2019 test, Codabench F0.5 (P, R) | CoNLL-2014 F0.5 | CoNLL-2014, correct sentences changed % (of 136) | BEA-2019 dev F0.5 | BEA-2019 dev, correct sentences changed % (of 1,528) |
|---|---|---|---|---|---|
| Nitpicky Light, model only | 70.8 (79.0, 50.0) | 58.6 | 3.7 | 55.1 | 5.5 |
| Nitpicky Standard, model only | 71.3 (78.3, 52.4) | 59.9 | 4.4 | 55.4 | 4.8 |
| Nitpicky Thorough, model only | 73.5 (81.4, 53.1) | 63.7 | 0.7 | 58.1 | 4.5 |
| Nitpicky 12B, model only | 76.2 (78.8, 67.1) | 65.0 | 4.4 | 60.0 | 8.6 |
| GECToR-2024 (RoBERTa-large) | 72.8 (77.1, 59.5) | 61.3 | 5.9 | 56.7 | 9.9 |
| GECToR DeBERTa-large (gotutiyan) | 73.8 (79.1, 58.0) | 62.8 | 5.1 | 57.8 | 7.3 |
| GECToR RoBERTa-large (gotutiyan) | 73.0 (78.9, 56.3) | 60.6 | 2.2 | 57.1 | 6.7 |
| GECToR XLNet-large (gotutiyan) | 72.9 (79.0, 55.7) | 61.9 | 2.9 | 56.9 | 6.4 |
| T5-large, cLang-8 (gotutiyan) | 70.9 (74.3, 60.0) | 57.3 | 3.7 | 53.3 | 12.6 |
| CoEdIT-large | 56.5 (55.4, 61.5) | 49.2 | 19.1 | 41.2 | 34.8 |
| Nitpicky Light, whole app | 71.2 (79.5, 50.1) | 58.9 | 5.9 | 54.8 | 5.1 |
| Nitpicky Standard, whole app | 72.1 (79.4, 52.7) | 59.2 | 4.4 | 55.3 | 4.7 |
| Nitpicky Thorough, whole app | 73.9 (81.7, 53.4) | 62.5 | 2.2 | 57.2 | 4.8 |
| Nitpicky 12B, whole app (desktop only) | 76.8 (82.2, 61.0) | 64.6 | 3.7 | 58.5 | 6.9 |

| Model | Blind v5, editor's fix made % | Blind v5, correct sentences changed % | Blind v5 score % | CWEB test F0.5 (P, R) | GMEG test F0.5 (P, R) | Fiction sentences changed % | Casual sentences changed % |
|---|---|---|---|---|---|---|---|
| Nitpicky Light, model only | 19.4 | 2.5 | 31.2 | 53.2 (64.0, 31.8) | 53.4 (91.7, 20.0) | 1.6 | 1.7 |
| Nitpicky Standard, model only | 25.0 | 3.3 | 35.0 | 56.3 (68.1, 33.3) | 55.9 (89.9, 22.3) | 3.0 | 2.4 |
| Nitpicky Thorough, model only | 22.8 | 2.5 | 34.2 | 57.8 (67.8, 36.3) | 57.4 (91.8, 22.9) | 2.6 | 2.1 |
| Nitpicky 12B, model only | 33.3 | 4.2 | 39.2 | 63.8 (71.4, 44.6) | 65.2 (94.7, 29.0) | 3.2 | 3.4 |
| GECToR-2024 (RoBERTa-large) | 39.4 | 13.3 | 31.2 | 39.4 (39.2, 40.2) | 65.9 (80.2, 38.6) | 12.4 | 7.7 |
| GECToR DeBERTa-large (gotutiyan) | 33.9 | 6.7 | 36.7 | 42.2 (43.9, 36.7) | 64.3 (81.7, 34.7) | 10.8 | 4.1 |
| GECToR RoBERTa-large (gotutiyan) | 33.3 | 11.7 | 32.5 | 41.9 (44.1, 35.2) | 63.7 (81.5, 34.1) | 11.2 | 4.1 |
| GECToR XLNet-large (gotutiyan) | 30.6 | 7.5 | 30.2 | 43.1 (45.9, 34.7) | 63.7 (83.1, 33.0) | 7.8 | 2.8 |
| T5-large, cLang-8 (gotutiyan) | 53.9 | 22.5 | 27.7 | 34.7 (33.2, 42.4) | 57.5 (63.5, 41.5) | 20.4 | 8.5 |
| CoEdIT-large | 51.1 | 39.2 | 9.2 | 26.7 (23.9, 50.7) | 67.6 (70.8, 57.3) | 36.4 | 25.6 |
| Nitpicky Light, whole app | 51.7 | 2.5 | 51.9 | 51.8 (59.9, 33.7) | 67.4 (89.8, 33.7) | 3.2 | 2.8 |
| Nitpicky Standard, whole app | 55.0 | 4.2 | 52.1 | 53.5 (62.6, 33.9) | 69.1 (90.0, 35.8) | 4.0 | 3.0 |
| Nitpicky Thorough, whole app | 53.3 | 2.5 | 51.2 | 55.3 (63.1, 37.0) | 69.3 (89.4, 36.4) | 3.6 | 2.6 |
| Nitpicky 12B, whole app (desktop only) | 56.1 | 4.2 | 51.9 | 56.5 (67.1, 34.6) | 71.2 (93.9, 36.2) | 2.2 | 1.5 |

| Model | Download | Seconds a sentence |
|---|---|---|
| GECToR-2024 (RoBERTa-large) | 1.4 GB | 0.256 |
| GECToR DeBERTa-large (gotutiyan) | 1.6 GB | 0.302 |
| GECToR RoBERTa-large (gotutiyan) | 1.4 GB | 0.222 |
| GECToR XLNet-large (gotutiyan) | 1.4 GB | 0.335 |
| T5-large, cLang-8 (gotutiyan) | 3.0 GB | 1.134 |
| CoEdIT-large | 3.1 GB | 0.354 |
| Nitpicky Light, whole app | 349 MB | 0.07 |
| Nitpicky Standard, whole app | 1.1 GB | 0.19 |
| Nitpicky Thorough, whole app | 1.9 GB | 0.27 |
| Nitpicky 12B, whole app (desktop only) | 7.4 GB (Q4_K_M) | 1.86 (earlier figure) |

<!-- all-models-table:end -->

**What the tables show**

- *Learner essays (CoNLL-2014, BEA-2019):* on their own, Light and Standard score below the four outside GECToR models, which are large where ours are base size. Thorough and the 12B score above all six outside models on CoNLL-2014 and BEA-2019 dev.
- *Wikipedia (GMEG, blind v5):* on their own, our three taggers score below the outside models on GMEG. The rest of the app adds a lot there: 6.0 to 14.0 points on GMEG and 12.7 to 20.7 on blind v5.
- *Web writing (CWEB):* our models score above every outside one, but we also trained on 4,655 other CWEB sentences, which helps on this test. The rest of the app costs 1.4 to 7.3 points here.
- *Correct writing:* our models on their own change 1.6 to 3.2% of the fiction sentences, the outside ones 7.8 to 36.4%.

**How each model was run**

- *Whole app:* the desktop engine with the released model files. Two things are off: suggestions to break up long sentences, and changing spellings to the writer's dialect, because the test texts keep their own spelling.
- *Our taggers alone:* the same settings as the outside GECToR models. Light's is its 8-bit file. The 12B answers once per sentence, from a 4-bit version on a graphics card instead of the file the desktop app runs.
- *Outside models:* as their authors publish them, with none of our filters or rules. The ones marked gotutiyan are that author's reproductions of published models, run with the settings in their README. GECToR-2024 is Grammarly research's own release, run with the settings of its guide. CoEdIT-large gets the instruction "Fix grammatical errors in this sentence:". Their authors' own papers report other numbers with other setups.
- *BEA-2019 test:* scored on Codabench by the official scorer, one upload for each row. The app rows were uploaded from a slightly older build that gives nearly the same answers.
- *CoNLL-2014 and BEA-2019 dev:* ERRANT F0.5 through our own scripts, so they can't be compared with published M2 scores. "Correct sentences changed" counts the sentences the annotators left alone. CoNLL-2014 has only 136 of those, so a few points there are noise. We used both sets while building the models.
- *CWEB and GMEG test:* held out. We never tuned on them, and read only the totals.
- *Blind v5:* 300 sentences from 30 days of Wikipedia edits (180 with the editor's fix, 120 untouched). We read only the totals, and used them once to choose between two versions of the easy-mistakes model. Each sentence has one accepted fix, so other good fixes count against a model. Compare the models, not the level.
- *Fiction and casual:* the share of 500 public-domain fiction sentences and 468 casual sentences that a model changed. All are correct and in a style chosen on purpose. Spacing and added commas aren't counted.
- *Speed:* seconds a sentence on 32 GB DDR5 RAM and an Intel Core Ultra 9 285H, 4 threads, without loading time. The outside models ran on the first 100 CoNLL-2014 sentences. Ours are the median of 3 runs, except the 12B's, which is an earlier figure.
- Each model was trained once. Training again with another seed moved scores by up to about one point, so ignore smaller differences.

**Sources.**
- BEA-2019: Bryant, Felice, Andersen and Briscoe (2019), "The BEA-2019 Shared Task on Grammatical Error Correction". Data and test leaderboard: https://www.cl.cam.ac.uk/research/nl/bea2019st/ and https://www.codabench.org/competitions/10960/. W&I+LOCNESS: Yannakoudakis et al. (2018), "Developing an automated writing placement system for ESL learners"; Granger (1998), LOCNESS.
- CoNLL-2014: Ng, Wu, Briscoe, Hadiwinoto, Susanto and Bryant (2014), "The CoNLL-2014 Shared Task on Grammatical Error Correction". https://www.comp.nus.edu.sg/~nlp/conll14st.html
- ERRANT (the scorer): Bryant, Felice and Briscoe (2017), "Automatic Annotation and Evaluation of Error Types for Grammatical Error Correction"; Felice, Bryant and Briscoe (2016), "Automatic extraction of learner errors in ESL sentences using linguistically enhanced alignments". https://github.com/chrisjbryant/errant
- CWEB: Flachs, Lacroix, Yannakoudakis, Rei and Sogaard (2020), "Grammatical Error Correction in Low Error Density Domains: A New Benchmark and Analyses". https://github.com/SimonHFL/CWEB
- GMEG: Napoles, Nadejde and Tetreault (2019), "Enabling Robust Grammar Error Correction in New Domains: Data Sets, Metrics, and Analyses" (TACL). https://github.com/grammarly/GMEG
- GECToR (2020): Omelianchuk, Atrasevych, Chernodub and Skurzhanskyi (2020), "GECToR: Grammatical Error Correction: Tag, Not Rewrite". GECToR-2024: Omelianchuk, Liubonko, Skurzhanskyi, Chernodub, Korniienko and Samokhin (2024), "Pillars of Grammatical Error Correction: Comprehensive Inspection Of Contemporary Approaches In The Era of Large Language Models"; code and checkpoints https://github.com/grammarly/pillars-of-gec. gotutiyan's port and checkpoints: https://github.com/gotutiyan/gector and https://huggingface.co/gotutiyan (non-commercial).
- T5-large on cLang-8: Rothe, Mallinson, Malmi, Krause and Severyn (2021), "A Simple Recipe for Multilingual Grammatical Error Correction"; cLang-8 dataset by the same authors; checkpoint: gotutiyan's reproduction (https://huggingface.co/gotutiyan/gec-t5-large-clang8).
- CoEdIT: Raheja, Kumar, Koo and Kang (2023), "CoEdIT: Text Editing by Task-Specific Instruction Tuning". https://huggingface.co/grammarly/coedit-large
- Our own sets: the blind Wikipedia test (`nitpicky_data/wiki_recent.py`, English Wikipedia edit summaries and diffs, CC BY-SA); fiction (`nitpicky_data/voice_set.py`, public-domain books from Project Gutenberg); casual (`nitpicky_data/casual_set.py`, modern casual sentences, shortlisted without any of our models; the text itself stays in our data folder, only the ids are in the repo).

## Everyday mistakes

The tests above are mostly learner essays and edited articles. We also built a set of 2,279 everyday texts with real typos and slips, with correct twins to catch false alarms. The score is the share of mistakes fixed minus the share of correct texts changed.

| Model, in the desktop app | Score |
|---|---|
| Light | 51.57 |
| Standard | 57.46 |
| Thorough | 57.18 |
| 12B | 57.99 |

The 12B's score comes from saved answers. We used this set while building the models, so expect a little less on new text.

## How it works

One sentence is checked at a time, when you pause typing. Every change becomes a suggestion that you accept or dismiss.

- **Main model.** In Light, Standard and Thorough it is a GECToR-style tagger, which gives each word a label such as "keep" or "change to plural". The 12B writes out the corrected sentence, and the app shows each difference as a suggestion. Standard checks first, and the 12B's answers replace its suggestions when they are ready.
- **Easy-mistakes model.** A second DeBERTa-base tagger for run-on sentences, sound-alike words, subject-verb agreement and apostrophes. Only those kinds of its edits are used. In Light it may also change one word's capitals or swap one real word for another.
- **Small checks inside the main model:** 58 sets of sound-alike words, possessive apostrophes, and punctuation in long sentences.
- **Slip detector and word check (Standard and Thorough).** A distilroberta-base model that reads the whole message and catches real words that are wrong in context, like "will" for "well". On the desktop, a second detector finds missing small words in Standard. Long messages are read paragraph by paragraph, and very long ones may not be read to the end.
- **Spelling.** Word lists and word counts, used only when it is sure which word was meant. Words you added are never changed.
- **Rules.** The 57 rules below.
- **Filters.** They drop edits that add AI-sounding words, make casual text formal, change too much of a sentence, or change its meaning, such as adding a "not" or moving it to another tense.

### The 57 rules

Both apps share one list, in three groups. Each rule has a switch under Customize rules.

<details>
<summary>Show all the rules</summary>

**Checks (15)**

| Rule | What it does | Default | Where |
|---|---|---|---|
| Grammar check | Fixes grammar slips such as verb forms, articles and word order. | on | both apps |
| Easy-mistakes check | A second, smaller check that catches everyday slips like could of and run-together sentences. | on | both apps |
| Sound-alike words | Fixes words that sound the same, like your and you're or their and there. | on | both apps |
| Possessive apostrophes | Fixes missing or extra apostrophes in words like dog's and dogs. | on | both apps |
| Spelling fixes | Fixes a misspelled word when it is sure which word you meant. | on | both apps |
| Missing apostrophes in contractions | Puts the apostrophe back in words like dont, im and thats. | on | both apps |
| Space after punctuation | Adds the missing space after a comma or full stop between two words. | on | both apps |
| Spelling reads the sentence | Uses the rest of the sentence to choose between possible spellings of a word. | on | both apps |
| Typo patterns | Uses the way people usually mistype to find the word you meant, even when it is two or three letters away. | on | both apps |
| Spelling before guesses | A misspelled word gets its spelling fix first, ahead of the grammar check's guess at that word. | on | both apps |
| Wrong real words | Catches real words that are wrong in context, like will for well. | on | both apps |
| Missing small words | Adds a missing small word like to, the or of. | on | desktop app only |
| Run-together sentences | Puts a full stop between two sentences that were joined without one. | on | both apps |
| Long run-on sentences | Adds a full stop or comma inside a very long sentence where it is sure one belongs. | on | both apps |
| Long sentence suggestions | Suggests where to break a very long sentence that has no clear break. | on | both apps |

**Extra fixes (17)**

| Rule | What it does | Default | Where |
|---|---|---|---|
| Capital at the start | Capitalizes the first word of your message when the rest of your writing uses normal capitals. | on | both apps |
| Capitals after full stops | Capitalizes a lowercase i and the first word after a full stop, in text that otherwise uses capitals. | on | both apps |
| Spaces around brackets | Adds the missing spaces around a bracketed phrase, like word (a few words) word. | on | both apps |
| Titles like Dr. and Mr. | Writes dr, mr, mrs and ms before a name as Dr., Mr., Mrs. and Ms. | on | both apps |
| Wrong past tenses and plurals | Fixes forms like layed and runned that follow the regular pattern but are wrong, and he don't and I seen (he doesn't, I saw). | on | both apps |
| Semicolon for an apostrophe | Fixes a semicolon typed instead of an apostrophe, like that;s. | on | both apps |
| Apostrophe in dont, im, cant | Gives the apostrophe back in words like dont, im and cant before any other check touches them, so im becomes I'm. Text with no capital letters is left alone. | on | both apps |
| Common slips: anyway to, some one, with out | Fixes about 100 common slips from a fixed list, like is there anyway to, some one and with out. It leaves the words alone where they can be right, like every one of them. | on | both apps |
| Capitals in names: gmail, iphone, pdf | Gives well-known names and abbreviations their capitals, such as Gmail, iPhone and PDF. Text with no capital letters is left alone. | on | both apps |
| Words split by a stray space | Joins a word that a stray space has split, like shoul dn't. | on | both apps |
| Too instead of to | Fixes too written for to before a verb, as in want too go, and of written for off after a verb, as in turn of the lights. | on | both apps |
| Doubled small words | Removes a doubled small word like the the or to to. | on | both apps |
| That instead of than | Fixes that written for than after a comparison, like more that 50. | on | both apps |
| Stray quotation mark | Removes a lone quotation mark left after the end of a sentence. | on | both apps |
| Spelling of your dialect | Changes a spelling from another English (colour in US, color in UK) to the one in your dialect. Pick the dialect in Settings. | on | both apps |
| Add the comma before the last “and” in a list | Writes eggs, milk, and bread where you left the last comma out. Settings has the same choice. | off | both apps |
| Take out the comma before the last “and” in a list | Writes eggs, milk and bread where you put a comma before the last item. Settings has the same choice. | off | both apps |

**Keeps your voice (25)**

| Rule | What it does | Default | Where |
|---|---|---|---|
| All-lowercase text stays lowercase | Adds no capital letters to text you wrote entirely in lowercase. | on | both apps |
| No mark added to chat lines | Adds no full stop or question mark to a line you wrote without one. After a sentence of yours that ends with one, a full sentence that closes on please or thanks gets a full stop. | on | both apps |
| Chat slang and drawn-out words | Leaves chat words like thx and tryna, and words stretched on purpose like sooo, alone. | on | both apps |
| Text in code quotes | Leaves text between backticks alone. | on | both apps |
| Words in quotes | Leaves a word alone when it is the only thing in quotation marks, like when you write about a word. | on | both apps |
| Names | Leaves capitalized words in the middle of a sentence alone, since they are usually names. | on | both apps |
| Other languages | Leaves a sentence written in another language alone. | on | both apps |
| Prefixes and endings | Keeps the start or ending you added to a word, like re in redescribed, when fixing it. | on | both apps |
| Risky spelling changes | Changes a word's first letter, or three or more letters, only when the fix is clearly the best one. | on | both apps |
| Common web words | Leaves words that are rare in dictionaries but common online alone. | on | desktop app only |
| Abbreviations without vowels | Leaves short forms with no vowels, like pfp, alone. | on | both apps |
| Handles, tags and links | Leaves @handles, #tags, links, file names and words with numbers or underscores alone. | on | both apps |
| Words you use more than once | Leaves a made-up word alone when you use it again and capitalize it somewhere, since it is probably a name or a term. | on | both apps |
| Dialect endings | Leaves words written the way you say them, like livin' and rushin', alone. | on | both apps |
| Quotation marks | Never adds or removes a quotation mark, except a stray one at the end. | on | both apps |
| Dialect and quoted speech | In Thorough mode, leaves verb forms alone inside quotes and in sentences that read as dialect. | on | both apps |
| Reference lists | Never checks anything from a line that just says References to the end of the text. | on | both apps |
| Size limit for a fix | Drops a suggestion that would rewrite more than about a third of a sentence. | on | both apps |
| AI-sounding words | Never adds words that sound AI-written, such as delve, leverage or furthermore. | on | both apps |
| Casual tone | Keeps contractions and casual words instead of making them formal. | on | both apps |
| Your own words | Fixes your words without swapping one for a different word. | on | both apps |
| Capitals only on sentences | Gives the first word a capital only when the text reads as a sentence, not as a label or list item. | on | both apps |
| A or an | Uses a or an by the sound of the next word (an hour, a university), and leaves them alone before words people say both ways, like historic. | on | both apps |
| Repeated words that can be right | Removes a repeated word only when it is a small word like the or to, never one that can be right, like that that. | on | both apps |
| Comma after however and similar | Adds a comma after however, meanwhile and similar words only where one belongs. | on | both apps |

</details>

Changing spellings to your dialect is on by default. If you write British English on a computer set to US English, pick UK in setup, or "colour" becomes "color".

## Training

- **Starting points:** gotutiyan's GECToR DeBERTa-base and DeBERTa-large for the taggers, and google/gemma-4-12B for the 12B.
- **Labels from other models:** a vote of large DeBERTa, RoBERTa and XLNet taggers that we fine-tuned, and gotutiyan's T5-large. No labels come from Grammarly's released research models or from any commercial tool.
- **Text corrected by people:** W&I+LOCNESS, cLang-8, part of CWEB, and edits on Wikipedia and Stack Exchange.
- **Correct text, kept unchanged:** Project Gutenberg, Tatoeba, Wikinews and C4.
- **Mistakes made by scripts in correct text:** missing hyphens, capitals, commas and apostrophes, run-on sentences, sound-alike swaps and agreement errors.
- **Chat messages, licence unclear:** two small helpers in Standard and Thorough, the slip detector and the missing-word detector, also saw public Reddit, Discord and Twitter messages (68,645 of 374,806 and 6,554 of about 78,000 training rows). Those collections state no licence for the messages themselves. We don't publish the messages, and user names were never in the training rows.
- **Spelling counts** come partly from the FCE learner corpus (non-commercial).
- **The 12B** was trained with QLoRA (rank 16) on 100,000 sentence pairs for one pass: half corrected by people or already right, half corrected by the vote.

We removed every test sentence from the training data by exact match, ignoring case, spacing and punctuation. The training and scoring code is in [nitpicky-research](https://github.com/nitpicky-app/nitpicky-research).

## What we tried that didn't work

- **Preferring the smaller fix (DPO)** on the 12B: a strong round left more correct text alone but cost about 6 points, and a gentle one changed little.
- **More training data for the 12B:** all 424,782 pairs instead of 100,000 made it miss more (59.1 on BEA-2019 dev against 60.0), because most of the extra labels came from the cautious vote.
- **A second pass on the human-corrected pairs alone:** it found more mistakes, and also over-edited web text.
- **Letting the 12B read the sentences around each one:** better on learner essays, worse on Wikipedia and CoNLL-2014.
- **A vote of the 12B, Thorough's tagger and T5-large:** 79.7 on the BEA-2019 test against 77.8 for the 12B alone in the same setup, but it needs three models at once and changes more correct text.
- **A larger Light:** better on typos, but slower, worse on run-on sentences and with more changes to correct fiction.

## Dictation

Dictation is off until you turn it on. It runs on your computer, and your voice is never sent or saved. We didn't train the speech model.

| | |
|---|---|
| Model | Cohere Transcribe 2 Nano, 0.46B, 8-bit ONNX (514 MB to download, about 0.9 GB of memory) |
| Licence and credits | Apache 2.0. Made by Cohere and Cohere Labs (`CohereLabs/cohere-transcribe-2.0-nano`), ONNX export by joeleaver (`joeleaver/cohere-transcribe-2-nano-onnx`). Our download is an unchanged copy. |
| Word errors | 2.31% on 300 clear LibriSpeech clips and 4.42% on 300 harder ones, with our own simple way of counting |
| Speed | 10 s of speech takes 0.24 s in the desktop app and 0.6 s in Chrome, on 32 GB DDR5 RAM and an Intel Core Ultra 9 285H |

"Clean up, keep my words" removes "um", "uh" and small words said twice, applies corrections such as "Tuesday, no, Wednesday", and then makes the normal grammar fixes. We tested it on 100 spoken sentences the clean-up rules weren't tuned on. 64 came out exactly as expected, and most of the others differ because the speech model misheard or punctuated differently. The clean-up changed none of the 25 sentences that should stay as they were. The voice was synthetic, and we haven't tested it on real speakers yet.

## Limits

- English only.
- The taggers read one sentence at a time, so they can miss a mistake that depends on the sentence before.
- Most mistakes in hard texts are missed: Standard finds 34% on CWEB and 36% on GMEG.
- The weakest kinds are apostrophes, run-on sentences and sound-alike words. Word choice and rewording are mostly left alone on purpose.
- The larger tagger in Thorough tends to "correct" dialect in dialogue. Inside quotation marks its verb changes are optional suggestions.

BEA-2019 dev is part of W&I+LOCNESS (Yannakoudakis et al. 2018; LOCNESS by CECL, UCLouvain).
