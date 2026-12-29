//! Test CLI for the engine: `nitpicky-engine-cli <subcommand> <args...>`. Each later task adds one subcommand.
use std::{env, fs, path::Path, process::exit, time::Instant};

mod heads;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Scoring only (like NITPICKY_RULES): other tagger dials, "keep,minerr", for every tagger of this run; unset = the shipped 0,0.6
    if let Ok(text) = env::var("NITPICKY_TAGGER_DIALS") {
        nitpicky_engine::set_dials(nitpicky_engine::Dials::from_text(&text).unwrap_or_else(|e| fail(&e)));
    }
    match args.first().map(String::as_str) {
        // The rule ids the engine knows, one per line (test_rules_inventory.py's Rust half)
        Some("rules") if args.len() == 1 => {
            for id in nitpicky_engine::RULE_IDS {
                println!("{id}");
            }
        }
        Some("version") if args.len() == 2 => {
            let json = serde_json::json!({"engine": nitpicky_engine::NAME, "version": nitpicky_engine::VERSION});
            write(&args[1], &json.to_string());
        }
        Some("wordsplit") if args.len() == 4 => {
            let rules = read_json(&args[1]);
            let splitter = nitpicky_engine::WordSplit::try_load(&rules).unwrap_or_else(|e| fail(&e));
            let texts: Vec<String> = serde_json::from_value(read_json(&args[2])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
            let out: Vec<_> = texts.iter().map(|t| splitter.words(t)).collect();
            write(&args[3], &serde_json::to_string(&out).unwrap());
        }
        Some("bpe") if args.len() == 4 => {
            let bpe = nitpicky_engine::Bpe::try_load(&read_json(&args[1])).unwrap_or_else(|e| fail(&e));
            let cases: Vec<(Vec<String>, usize)> = serde_json::from_value(read_json(&args[2])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
            let out: Vec<_> = cases.iter().map(|(words, n)| bpe.encode(words, *n)).collect();
            write(&args[3], &serde_json::to_string(&out).unwrap());
        }
        Some("tagger") if args.len() == 4 => {
            type EditCase = (String, Vec<(String, usize, usize)>, Vec<String>);
            type LabelCase = (Vec<(String, Option<usize>)>, Vec<String>);
            let mut cases = read_json(&args[1]);
            let edits: Vec<EditCase> = serde_json::from_value(cases.get_mut("edits").map(serde_json::Value::take).unwrap_or_default()).unwrap_or_else(|e| fail(&format!("{}: edits: {e}", args[1])));
            let labels: Vec<LabelCase> = serde_json::from_value(cases.get_mut("labels").map(serde_json::Value::take).unwrap_or_default()).unwrap_or_else(|e| fail(&format!("{}: labels: {e}", args[1])));
            let verbs = fs::read_to_string(&args[2]).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
            let decode = nitpicky_engine::VerbDecoder::try_from_text(&verbs).unwrap_or_else(|e| fail(&e));
            let out = serde_json::json!({
                "edits": edits.iter().map(|(source, words, fin)| nitpicky_engine::edits_between(source, words, fin)).collect::<Vec<_>>(),
                "labels": labels.iter().map(|(tokens, seq)| {
                    nitpicky_engine::apply_labels(tokens, seq, &decode).into_iter().map(|(t, _)| t).collect::<Vec<_>>()
                }).collect::<Vec<_>>(),
            });
            write(&args[3], &out.to_string());
        }
        Some("engine") if args.len() == 6 => {
            // The word splitter's rules come from the extension, as the Node script loads them.
            let rules = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension/public/tokenizer-rules.json");
            let (model_dir, onnx, verbs) = (Path::new(&args[1]), Path::new(&args[2]), Path::new(&args[3]));
            let mut tagger = nitpicky_engine::Tagger::new(model_dir, onnx, verbs, &rules, 80, 4).unwrap_or_else(|e| fail(&e));
            let texts: Vec<String> = serde_json::from_value(read_json(&args[4])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[4])));
            let t0 = Instant::now();
            let edits = tagger.correct(&texts).unwrap_or_else(|e| fail(&e));
            let seconds = t0.elapsed().as_secs_f64() / texts.len().max(1) as f64;
            write(&args[5], &serde_json::json!({"edits": edits, "seconds": seconds}).to_string());
        }
        Some("spell") if args.len() == 4 || args.len() == 5 => spell(&args[1], &args[2], &args[3], args.get(4)),
        Some("runons") if args.len() == 5 => {
            let mut scorer = nitpicky_engine::RobertaScorer::new(Path::new(&args[1]), Path::new(&args[2]), 4).unwrap_or_else(|e| fail(&e));
            let texts: Vec<String> = serde_json::from_value(read_json(&args[3])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[3])));
            let fixer = nitpicky_engine::RunOns { flag_min: 0.0 }; // runons.js's default, as test_runons_parity.py's Node script
            let t0 = Instant::now();
            let results: Vec<_> = texts.iter().map(|t| fixer.fix(t, &mut |w| scorer.scores(w)).unwrap_or_else(|e| fail(&e))).collect();
            let seconds = t0.elapsed().as_secs_f64() / texts.len().max(1) as f64;
            write(&args[4], &serde_json::json!({"results": results, "seconds": seconds}).to_string());
        }
        // A list of texts in, the clean-up B text of each (level B, no grammar) out: test_dictation_parity.py's Rust engine
        // `--grammar <model_dir>`: then the grammar model's spelling, punctuation, capital, agreement and verb-form fixes (dictation.rs's GRAMMAR_KINDS), as the app
        // applies them (state.rs's check_text: the quick stage on the whole text, the default rules)
        Some("cleanup") if args.len() == 3 || (args.len() == 5 && args[3] == "--grammar") => {
            let texts: Vec<String> = serde_json::from_value(read_json(&args[1])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
            let checker = args.get(4).map(|d| std::cell::RefCell::new(nitpicky_engine::Checker::new(nitpicky_engine::Grammar::load(Path::new(d), 4).unwrap_or_else(|e| fail(&e)))));
            let grammar = |t: &str| checker.as_ref().and_then(|c| c.borrow_mut().check(t, &[], &nitpicky_engine::RuleSet::default()).ok()).map(|c| c.suggestions).unwrap_or_default();
            let out: Vec<_> = texts.iter().map(|t| nitpicky_engine::dictation::clean(t, nitpicky_engine::dictation::Level::B, if checker.is_some() { Some(&grammar) } else { None })).collect();
            write(&args[2], &serde_json::to_string(&out).unwrap());
        }
        // Voice commands and email layout: a list of {text, prev, before, layout, dialect} in, the result of clean-up B then the command layer of each ({text, prev, notes, undo, undone}) out
        Some("dictate") if args.len() == 3 => {
            let cases: Vec<serde_json::Value> = serde_json::from_value(read_json(&args[1])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
            let s = |c: &serde_json::Value, k: &str| c[k].as_str().unwrap_or("").to_string();
            let out: Vec<_> = cases
                .iter()
                .map(|c| nitpicky_engine::dictation::dictate(&s(c, "text"), nitpicky_engine::dictation::Level::B, &s(c, "prev"), &s(c, "before"), c["layout"].as_bool().unwrap_or(false), c["dialect"].as_str().unwrap_or("us"), None))
                .collect();
            write(&args[2], &serde_json::to_string(&out).unwrap());
        }
        // the words typed while speaking (live_tidy), for the same parity test
        Some("livetidy") if args.len() == 3 => {
            let texts: Vec<String> = serde_json::from_value(read_json(&args[1])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
            let out: Vec<_> = texts.iter().map(|t| nitpicky_engine::dictation::live_tidy(t)).collect();
            write(&args[2], &serde_json::to_string(&out).unwrap());
        }
        // The speech engine on 16 kHz 16-bit mono WAV files: the model folder, a JSON list of file paths, and where the list of texts goes (the end-to-end
        // check; each file is read as one recording, cut at pauses when it is long)
        Some("transcribe") if args.len() == 4 => {
            let speech = nitpicky_engine::speech::Speech::load(std::path::Path::new(&args[1]), 4).unwrap_or_else(|e| fail(&e));
            let files: Vec<String> = serde_json::from_value(read_json(&args[2])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
            // NITPICKY_STEP_SECONDS=1 (speed numbers only): each result is {text, seconds, audio} (seconds this file took, audio seconds in it); the first file is run once
            // before the timing starts, as the card check does
            let timed = env::var("NITPICKY_STEP_SECONDS").is_ok_and(|v| v == "1");
            let read = |f: &String| -> Vec<f32> {
                let bytes = std::fs::read(f).unwrap_or_else(|e| fail(&format!("{f}: {e}")));
                let at = bytes.windows(4).position(|w| w == b"data").unwrap_or_else(|| fail(&format!("{f}: no data chunk"))) + 8;
                bytes[at..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
            };
            if let (true, Some(first)) = (timed, files.first()) {
                let _ = speech.transcribe_long(&read(first));
            }
            let out: Vec<serde_json::Value> = files
                .iter()
                .map(|f| {
                    let pcm = read(f);
                    let t0 = Instant::now();
                    let text = speech.transcribe_long(&pcm).unwrap_or_else(|e| fail(&format!("{f}: {e}")));
                    if timed { serde_json::json!({"text": text, "seconds": t0.elapsed().as_secs_f64(), "audio": pcm.len() as f64 / 16000.0}) } else { text.into() }
                })
                .collect();
            write(&args[3], &serde_json::to_string(&out).unwrap());
        }
        Some("heads") if args.len() == 3 => heads::run(&args[1], &args[2]),
        Some("edits") if args.len() == 5 => edits(&args[1], &args[2], &args[3], &args[4]),
        Some("correct") if args.len() == 4 || args.len() == 5 => correct(&args[1], &args[2], &args[3], args.get(4)),
        Some("rewrite-checks") if args.len() == 3 => rewrite_checks(&args[1], &args[2]),
        Some("check") if args.len() == 4 || args.len() == 5 => check(&args[1], &args[2], &args[3], args.get(4)),
        Some("mlm") if args.len() == 4 => mlm(&args[1], &args[2], &args[3]),
        Some("mc8") if args.len() == 4 => mc8(&args[1], &args[2], &args[3]),
        Some("mlm-tokens") if args.len() == 4 => {
            // test_mlm_parity.py's tokenizer check: Bpe::encode_text per text, as Hugging Face's RoBERTa tokenizer cuts it
            let bpe = nitpicky_engine::Bpe::try_load(&read_json(&args[1])).unwrap_or_else(|e| fail(&e));
            let texts: Vec<String> = serde_json::from_value(read_json(&args[2])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[2])));
            let out: Vec<_> = texts.iter().map(|t| { let p = bpe.encode_text(t); serde_json::json!({"ids": p.ids, "offsets": p.offsets, "lead": p.lead}) }).collect();
            write(&args[3], &serde_json::to_string(&out).unwrap());
        }
        Some("voice12b") if args.len() == 3 => {
            // test_voice12b_parity.py's runner: voice_12b per [sentence, cleaned 12B answer] pair
            let pairs: Vec<(String, String)> = serde_json::from_value(read_json(&args[1])).unwrap_or_else(|e| fail(&format!("{}: {e}", args[1])));
            let out: Vec<String> = pairs.iter().map(|(s, a)| nitpicky_engine::edits::voice_12b(s, a)).collect();
            write(&args[2], &serde_json::to_string(&out).unwrap());
        }
        Some("rewrite") if args.len() == 4 || (args.len() == 6 && args[4] == "--grammar") => rewrite(&args[1], &args[2], &args[3], args.get(5)),
        Some("careful") if args.len() == 5 => careful(&args[1], &args[2], &args[3], &args[4]),
        _ => {
            eprintln!("usage: nitpicky-engine-cli rules");
            eprintln!("       (check, correct and careful read the user's rule overrides from NITPICKY_RULES, a JSON object {{id: bool}};");
            eprintln!("        every subcommand reads NITPICKY_TAGGER_DIALS=keep,minerr, other tagger dials for scoring, default 0,0.6)");
            eprintln!("       nitpicky-engine-cli version <out.json>");
            eprintln!("       nitpicky-engine-cli spell <spelling.json> <out.json> <input.json> [desk|browser]");
            eprintln!("       nitpicky-engine-cli wordsplit <rules.json> <texts.json> <out.json>");
            eprintln!("       nitpicky-engine-cli bpe <tokenizer.json> <cases.json> <out.json>");
            eprintln!("       nitpicky-engine-cli tagger <cases.json> <verbs.txt> <out.json>");
            eprintln!("       nitpicky-engine-cli engine <model_dir> <model.onnx> <verbs.txt> <texts.json> <out.json>");
            eprintln!("       nitpicky-engine-cli runons <model_dir> <model.onnx> <texts.json> <out.json>");
            eprintln!("       nitpicky-engine-cli heads <cases.json> <out.json>");
            eprintln!("       nitpicky-engine-cli edits <pairs.json> <gates-json-string> <out.json> <sentence-texts.json>");
            eprintln!("       nitpicky-engine-cli correct <model_dir> <cases.json> <out.json> [desk|browser]");
            eprintln!("       nitpicky-engine-cli rewrite-checks <given.json> <out.json>");
            eprintln!("       nitpicky-engine-cli check <model_dir> <steps.json> <out.json> [desk|browser|thorough]");
            eprintln!("       nitpicky-engine-cli mlm <model_dir> <pairs.json> <out.json>");
            eprintln!("       nitpicky-engine-cli mc8 <model_dir> <texts.json> <out.json>");
            eprintln!("       nitpicky-engine-cli mlm-tokens <tokenizer.json> <texts.json> <out.json>");
            eprintln!("       nitpicky-engine-cli voice12b <pairs.json> <out.json>");
            eprintln!("       nitpicky-engine-cli cleanup <texts.json> <out.json> [--grammar <model_dir>]");
            eprintln!("       nitpicky-engine-cli rewrite <url> <text-file> <out.json> [--grammar <model_dir>]");
            eprintln!("       nitpicky-engine-cli careful <model_dir> <url> <texts.json> <out.json>");
            exit(2);
        }
    }
}

/// test_spell_parity.py's cases, as its Node script builds them: per document, each sentence's edits alone, with the document's
/// counts, and with the guard ("out"); then the extension's path, the sentence's repeated words through doc_of ("viaEngine"). Each
/// sentence ranks by the label probabilities the input gives it (flag 4). Also the time spell.candidates takes per given word and
/// on the keysmash.
fn spell(data: &str, out_path: &str, input_path: &str, tier: Option<&String>) {
    use std::collections::HashMap;
    #[derive(serde::Deserialize)]
    struct Labels {
        words: Vec<(String, usize, usize)>,
        first: Vec<Option<Vec<(usize, f64)>>>,
    }
    #[derive(serde::Deserialize)]
    struct Input {
        docs: Vec<Vec<String>>,
        labels: HashMap<String, Labels>,
        label2id: HashMap<String, usize>,
        words: Vec<String>,
        keysmash: String,
        #[serde(default)]
        pf: Pf,
        /// Python's keep probabilities: (candidate sentence, word start, probability)
        #[serde(default)]
        keep: Vec<(String, usize, f64)>,
    }
    // Helpers: foreign per sentence, keeps_affix per (old, new), no_new_end per (source, output); sp_leave per
    // word, sp_same per (word, replacement), the message-level foreign check per sentence
    #[derive(serde::Deserialize, Default)]
    struct Pf {
        foreign: Vec<String>,
        affix: Vec<(String, String)>,
        ends: Vec<(String, String)>,
        #[serde(default, rename = "endsAfterStop")]
        ends_after_stop: Vec<(String, String)>,
        #[serde(default, rename = "spLeave")]
        sp_leave: Vec<String>,
        #[serde(default, rename = "spSame")]
        sp_same: Vec<(String, String)>,
    }
    let tier = if tier.is_some_and(|t| t == "browser") { nitpicky_engine::spell::Tier::Browser } else { nitpicky_engine::spell::Tier::Desktop };
    let spell = nitpicky_engine::Spell::try_load_for(&read_json(data), tier).unwrap_or_else(|e| fail(&e));
    let input: Input = serde_json::from_value(read_json(input_path)).unwrap_or_else(|e| fail(&format!("{input_path}: {e}")));
    let context = |s: &str| {
        let l = &input.labels[s];
        nitpicky_engine::spell::Context { words: &l.words, top: &l.first, label2id: &input.label2id }
    };
    let t0 = Instant::now();
    spell.candidates(&input.keysmash, "", "", None);
    let keysmash_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let word_ms: Vec<f64> = input.words.iter().map(|w| {
        let t = Instant::now();
        spell.candidates(w, "", "", None);
        t.elapsed().as_secs_f64() * 1000.0
    }).collect();
    let table: HashMap<(&str, usize), f64> = input.keep.iter().map(|(s, k, p)| ((s.as_str(), *k), *p)).collect();
    // keep_rerank's tagger reads are Python's; asking for one Python didn't is an error
    let mut keep = |sentences: &[String], start: usize| -> Result<Vec<f64>, String> {
        sentences.iter().map(|s| table.get(&(s.as_str(), start)).copied().ok_or_else(|| format!("asked for a keep probability Python didn't: {s:?} at {start}"))).collect()
    };
    let rerank = spell.bf().keep_rerank;
    let (mut out, mut via_engine) = (Vec::new(), Vec::new());
    for sents in &input.docs {
        let doc = spell.document_of(&sents.join(" "));
        for s in sents {
            for (d, guard) in [(None, false), (Some(&doc), false), (Some(&doc), true)] {
                out.push(spell.edits_keep(s, &[], d, guard, Some(&context(s)), if rerank { Some(&mut keep) } else { None }).unwrap_or_else(|e| fail(&e)));
            }
        }
        for s in sents {
            let repeated: Vec<(String, bool)> = spell.document_of(s).counts.into_keys().filter(|w| doc.counts.get(w).is_some_and(|&n| n > 1))
                .map(|w| { let capitalized = doc.capitalized.contains(&w); (w, capitalized) }).collect();
            via_engine.push(spell.edits_keep(s, &[], Some(&spell.doc_of(s, &repeated)), true, Some(&context(s)), if rerank { Some(&mut keep) } else { None })
                .unwrap_or_else(|e| fail(&e)));
        }
    }
    let pf = serde_json::json!({
        "foreign": input.pf.foreign.iter().map(|s| spell.foreign(s)).collect::<Vec<_>>(),
        "affix": input.pf.affix.iter().map(|(a, b)| spell.keeps_affix(a, b)).collect::<Vec<_>>(),
        "ends": input.pf.ends.iter().map(|(a, b)| nitpicky_engine::grammar::no_new_end(a, b, false)).collect::<Vec<_>>(),
        "endsAfterStop": input.pf.ends_after_stop.iter().map(|(a, b)| nitpicky_engine::grammar::no_new_end(a, b, true)).collect::<Vec<_>>(),
        "spLeave": input.pf.sp_leave.iter().map(|w| spell.sp_leave(w)).collect::<Vec<_>>(),
        "spSame": input.pf.sp_same.iter().map(|(a, b)| spell.sp_same(a, b)).collect::<Vec<_>>(),
        "foreignText": input.pf.foreign.iter().map(|s| spell.foreign_min(s, spell.sp_foreign_min())).collect::<Vec<_>>(),
    });
    write(out_path, &serde_json::json!({"out": out, "viaEngine": via_engine, "keysmashMs": keysmash_ms, "wordMs": word_ms, "pf": pf}).to_string());
}

/// test_parity.py's runner: span edits and voice-filtered suggestions per [source, output] pair as [old text, replacement, reason],
/// humanizeProblems per gate case, the word lists, and sentencesOf per [text, breaks].
fn edits(pairs_path: &str, gates_json: &str, out: &str, texts_path: &str) {
    use nitpicky_engine::edits;
    let pairs: Vec<(String, String)> = serde_json::from_value(read_json(pairs_path)).unwrap_or_else(|e| fail(&format!("{pairs_path}: {e}")));
    let gates: Vec<(String, String)> = serde_json::from_str(gates_json).unwrap_or_else(|e| fail(&format!("gates: {e}")));
    let texts: Vec<(String, Vec<usize>)> = serde_json::from_value(read_json(texts_path)).unwrap_or_else(|e| fail(&format!("{texts_path}: {e}")));
    let view = |src: &str, found: Vec<edits::Suggestion>| -> Vec<[String; 3]> {
        found.into_iter().map(|e| [src.chars().skip(e.start).take(e.end - e.start).collect(), e.replacement, e.reason]).collect()
    };
    let json = serde_json::json!({
        "tells": edits::tells(),
        "grammarWords": edits::grammar_words(),
        "gates": gates.iter().map(|(a, b)| nitpicky_engine::rewrite::humanize_problems(a, b)).collect::<Vec<_>>(),
        "results": pairs.iter().map(|(s, h)| serde_json::json!({"spans": view(s, edits::span_edits(s, h)), "kept": view(s, edits::suggestions(s, h))})).collect::<Vec<_>>(),
        "sentences": texts.iter().map(|(t, breaks)| edits::sentences_of(t, breaks)).collect::<Vec<_>>(),
    });
    write(out, &json.to_string());
}

/// test_correct_parity.py's runner: grammar-engine.js correct()'s reply per case ({sentence, thorough, doc}), in order, on one engine.
fn correct(model_dir: &str, cases_path: &str, out: &str, tier: Option<&String>) {
    #[derive(serde::Deserialize)]
    struct Case {
        sentence: String,
        thorough: bool,
        doc: Vec<(String, bool)>,
        #[serde(default = "yes")]
        caps: bool,
        /// the whole message, for the foreign_text check (default: the sentence)
        #[serde(default)]
        text: Option<String>,
        /// the sentence follows a stop in its text (rule "capitals")
        #[serde(default)]
        after_stop: bool,
    }
    fn yes() -> bool {
        true
    }
    let rules = rules_from_env();
    let cases: Vec<Case> = serde_json::from_value(read_json(cases_path)).unwrap_or_else(|e| fail(&format!("{cases_path}: {e}")));
    let tier = if tier.is_some_and(|t| t == "browser") { nitpicky_engine::spell::Tier::Browser } else { nitpicky_engine::spell::Tier::Desktop };
    let mut grammar = nitpicky_engine::Grammar::load_for(Path::new(model_dir), 4, tier).unwrap_or_else(|e| fail(&e));
    grammar.set_ruleset(&rules);
    let replies: Vec<_> = cases.iter().map(|c| { grammar.set_after_stop(c.after_stop); grammar.correct_in(&c.sentence, c.thorough, &c.doc, c.caps, c.text.as_deref().unwrap_or(&c.sentence)).unwrap_or_else(|e| fail(&e)) }).collect();
    write(out, &serde_json::to_string(&replies).unwrap());
}

/// test_rewrite_parity.py's runner, the fields its Node script writes: the checks per [original, rewrite] pair, rewriteChosen per
/// [original, first, retry], the prompt and both requests for "x", the word lists, and the long text's passages.
fn rewrite_checks(given_path: &str, out: &str) {
    use nitpicky_engine::decode as dc;
    use nitpicky_engine::rewrite as rw;
    #[derive(serde::Deserialize)]
    struct Given {
        pairs: Vec<(String, String)>,
        triples: Vec<(String, String, String)>,
        long: String,
        #[serde(default)]
        chrf: Vec<(String, String)>,
        #[serde(default)]
        mbr: Vec<(String, Vec<String>)>,
    }
    let given: Given = serde_json::from_value(read_json(given_path)).unwrap_or_else(|e| fail(&format!("{given_path}: {e}")));
    let parts = rw::rewrite_passages(&given.long);
    let rejoined: String = parts.chunks.iter().zip(&parts.seps).map(|(c, s)| format!("{c}{s}")).collect();
    let json = serde_json::json!({
        "passes": given.pairs.iter().map(|(a, b)| rw::rewrite_passes(a, b)).collect::<Vec<_>>(),
        "problems": given.pairs.iter().map(|(a, b)| rw::rewrite_problems(a, b)).collect::<Vec<_>>(),
        "chosen": given.triples.iter().map(|(s, f, r)| rw::rewrite_chosen(s, f, r)).collect::<Vec<_>>(),
        "prompt": rw::rewrite_prompt("x"), "first": rw::rewrite_request("x", false, ""), "retry": rw::rewrite_request("x", true, ""),
        "promptMid": dc::prompt("x", "mid"), "midRequest": rw::rewrite_request("x", false, "mid"),
        "chrf": given.chrf.iter().map(|(a, b)| dc::chrf(a, b)).collect::<Vec<_>>(),
        "mbr": given.mbr.iter().map(|(s, c)| dc::mbr_pick(s, c, &c.iter().map(|x| rw::rewrite_passes(s, x)).collect::<Vec<_>>())).collect::<Vec<_>>(),
        "slips": given.pairs.iter().map(|(a, b)| nitpicky_engine::slip::flags(a, b)).collect::<Vec<_>>(),
        "violation": given.pairs.iter().map(|(a, b)| dc::first_violation(a, b.trim())).collect::<Vec<_>>(),
        "tells": rw::rewrite_tells(), "hedges": rw::hedges(),
        "parts": parts, "rejoined": rejoined,
    });
    write(out, &json.to_string());
}

/// test_check_parity.py's runner: its steps in order on one Checker (so the answer cache carries), per step either check's
/// {suggestions, partial} or count_errors' {count}, with how many sentences that step sent to the model ("asked"). `tier`: "browser" for
/// spelling.json's sp_browser, "thorough" for the desktop's Thorough checker (the large model in the folder's large/, MLM + CAP1 without
/// MC8), else the desktop's sp. NITPICKY_THREADS: ONNX Runtime threads per model (default 4).  NITPICKY_CAP1=1: CAP1 on for a folder with no MLM graphs (else Light, none).
fn check(model_dir: &str, steps_path: &str, out: &str, tier: Option<&String>) {
    #[derive(serde::Deserialize)]
    struct Step {
        op: String,
        text: String,
        #[serde(default)]
        breaks: Vec<usize>,
    }
    let steps: Vec<Step> = serde_json::from_value(read_json(steps_path)).unwrap_or_else(|e| fail(&format!("{steps_path}: {e}")));
    let thorough = tier.is_some_and(|t| t == "thorough");
    let tier = if tier.is_some_and(|t| t == "browser") { nitpicky_engine::spell::Tier::Browser } else { nitpicky_engine::spell::Tier::Desktop };
    let threads = env::var("NITPICKY_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let mut grammar = nitpicky_engine::Grammar::load_for(Path::new(model_dir), threads, tier).unwrap_or_else(|e| fail(&e));
    // NITPICKY_CAP1=1: CAP1 on for a folder without MLM graphs, which is otherwise Light and gets none (test_check_parity's *se2* arms: Standard's
    // sentence stage + CAP1 without the graphs; the JS page forces it the same way, CAP1_FORCED)
    if env::var("NITPICKY_CAP1").is_ok_and(|v| v == "1") {
        grammar.set_cap1(true);
    }
    // NITPICKY_EASY_WIDE=1 or 0 (scoring only): the easy model's wide gate forced on or off; unset, the folder's config.json decides (Light's says on)
    if let Ok(v) = env::var("NITPICKY_EASY_WIDE") {
        grammar.set_easy_wide(v == "1");
    }
    let rules = rules_from_env();
    let mut checker = if thorough { nitpicky_engine::Checker::thorough(grammar).unwrap_or_else(|e| fail(&e)) } else { nitpicky_engine::Checker::new(grammar) };
    let mut results = Vec::new();
    // NITPICKY_STEP_SECONDS=1 (speed reference only): each result also carries the seconds its step took
    let step_seconds = env::var("NITPICKY_STEP_SECONDS").is_ok_and(|v| v == "1");
    for s in &steps {
        let before = checker.asked();
        let t0 = Instant::now();
        let mut result = match s.op.as_str() {
            "check" => loop {
                let got = checker.check(&s.text, &s.breaks, &rules).unwrap_or_else(|e| fail(&e));
                if !got.more {
                    break serde_json::to_value(got).unwrap(); // a long text is read a slice a call
                }
            },
            "count" => serde_json::json!({"count": checker.count_errors(&s.text, &rules).unwrap_or_else(|e| fail(&e))}),
            other => fail(&format!("{steps_path}: unknown op {other:?}")),
        };
        result["asked"] = (checker.asked() - before).into();
        if step_seconds {
            result["seconds"] = t0.elapsed().as_secs_f64().into();
        }
        results.push(result);
    }
    write(out, &serde_json::to_string(&results).unwrap());
}

/// test_mlm_parity.py's runner: the masked-LM check (mlm.rs) on each [writer's text, sentence-stage output] pair, with the main tagger
/// in the folder for the keep reads. Per pair: the text after the MLM's decisions ("mlm"), then CAP1 ("text", what the text stage's MLM + CAP1
/// layers make), the words and slots it read, the MLM input pieces they cost ("work") and units skipped for the budget, and the seconds it took. NITPICKY_THREADS: ONNX Runtime threads per session (default 4).
fn mlm(model_dir: &str, pairs_path: &str, out: &str) {
    use nitpicky_engine::text_stage::{cap_starts, TextCtx, CAP1};
    let pairs: Vec<(String, String)> = serde_json::from_value(read_json(pairs_path)).unwrap_or_else(|e| fail(&format!("{pairs_path}: {e}")));
    let threads = env::var("NITPICKY_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let mut grammar = nitpicky_engine::Grammar::load(Path::new(model_dir), threads).unwrap_or_else(|e| fail(&e));
    let mut results = Vec::new();
    for (original, merged) in &pairs {
        let t0 = Instant::now();
        let mut work = 0;
        let run = loop {
            let run = grammar.mlm_run(original, merged).unwrap_or_else(|e| fail(&e)).unwrap_or_else(|| fail(&format!("{model_dir}: no MLM graphs, or no spelling.json")));
            work += run.work;
            if !run.more {
                break run; // a long text is read a slice a call
            }
        };
        let seconds = t0.elapsed().as_secs_f64();
        let spell = grammar.spell().unwrap_or_else(|| fail("the MLM needs spelling.json"));
        let (known, chat) = (|w: &str| spell.known(w), |w: &str| spell.is_chat(w));
        let text = cap_starts(original, &run.text, CAP1, &TextCtx { known: &known, chat: &chat, mlm: None, mc8: None, gate_cap: true, cap1: true });
        results.push(serde_json::json!({"mlm": run.text, "text": text, "reads": run.reads, "ins": run.ins, "work": work, "skipped": run.skipped, "seconds": seconds}));
    }
    write(out, &serde_json::to_string(&results).unwrap());
}

/// test_mc8_parity.py's runner: MC8's gap detector (mc8.rs) on each text (the "+mlm" layer's, after CAP1). Per text: the final text ("text", the
/// proposals applied with the adopted thresholds), the proposals with gap p >= 0.8, the pieces they cost ("work"), the units skipped for the
/// budget, and the seconds it took. NITPICKY_THREADS: ONNX Runtime threads per session (default 4).
fn mc8(model_dir: &str, texts_path: &str, out: &str) {
    use nitpicky_engine::mc8::{apply_props, D_FILL, G, P_FILL};
    let texts: Vec<String> = serde_json::from_value(read_json(texts_path)).unwrap_or_else(|e| fail(&format!("{texts_path}: {e}")));
    let threads = env::var("NITPICKY_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let grammar = nitpicky_engine::Grammar::load(Path::new(model_dir), threads).unwrap_or_else(|e| fail(&e));
    let mut results = Vec::new();
    for text in &texts {
        let t0 = Instant::now();
        let mut work = 0;
        let run = loop {
            let run = grammar.mc8_run(text).unwrap_or_else(|e| fail(&e)).unwrap_or_else(|| fail(&format!("{model_dir}: no gap graph, no MLM graphs, or no spelling.json")));
            work += run.work;
            if !run.more {
                break run;
            }
        };
        let seconds = t0.elapsed().as_secs_f64();
        let final_text = apply_props(text, &run.props, G, P_FILL, D_FILL);
        results.push(serde_json::json!({"text": final_text, "props": run.props, "work": work, "skipped": run.skipped, "seconds": seconds}));
    }
    write(out, &serde_json::to_string(&results).unwrap());
}

/// rewrite_with_model on llama-server at `url` (through the gate or direct), the text from `text_path`; with `--grammar <model_dir>`
/// the grammar tagger's count_errors is the "adds a mistake" check, as the extension's. Writes {text, problems, tries}.
fn rewrite(url: &str, text_path: &str, out: &str, grammar_dir: Option<&String>) {
    let text = fs::read_to_string(text_path).unwrap_or_else(|e| fail(&format!("{text_path}: {e}")));
    let server = nitpicky_engine::server::Server::new(url, std::time::Duration::from_secs(300)); // the longest silence (run.rs REWRITE_SILENCE)
    let mut checker = grammar_dir.map(|d| nitpicky_engine::Checker::new(nitpicky_engine::Grammar::load(Path::new(d), 4).unwrap_or_else(|e| fail(&e))));
    let mut count = |t: &str| checker.as_mut().map_or(Err("no grammar".to_string()), |c| c.count_errors(t, &nitpicky_engine::RuleSet::default()));
    let counter: Option<nitpicky_engine::rewrite::CountErrors> = if grammar_dir.is_some() { Some(&mut count) } else { None };
    // NITPICKY_REWRITE_MODE=best4|force picks the decoding (the default is the product's, one retry).
    let mode = match env::var("NITPICKY_REWRITE_MODE").as_deref() {
        Ok("best4") => nitpicky_engine::decode::Mode::Best4,
        Ok("force") => nitpicky_engine::decode::Mode::Force,
        _ => nitpicky_engine::decode::Mode::Retry,
    };
    // How far it is, on stderr: what the app's panel is told.
    use nitpicky_engine::rewrite::Hook;
    let began = std::time::Instant::now();
    let on_part = Hook(Some(std::sync::Arc::new(move |at: nitpicky_engine::rewrite::PartAt, _: &nitpicky_engine::rewrite::Rewritten, _: &str| eprintln!("{:.1} s: part {} of {}", began.elapsed().as_secs_f64(), at.part, at.parts)) as std::sync::Arc<nitpicky_engine::rewrite::Tell>));
    let on_share = Hook(Some(std::sync::Arc::new(move |share: f64| eprintln!("{:.1} s: {:.3}", began.elapsed().as_secs_f64(), share)) as std::sync::Arc<dyn Fn(f64) + Send + Sync>));
    let opts = nitpicky_engine::rewrite::Options { mode, on_part, on_share, ..Default::default() };
    let done = nitpicky_engine::rewrite::rewrite_with(&server, &text, &opts, &|| false, counter).unwrap_or_else(|e| fail(&e.to_string()));
    write(out, &serde_json::to_string(&done).unwrap());
}

/// check_careful (the 12B stage, then the text stage: MLM + CAP1 when the folder has them) on each text with llama-server at `url`, on one
/// Checker (so its cache carries). The Server waits up to 300 s per read: a first call loads the 12B. Writes [{suggestions, partial, seconds}]
/// in order. test_voice12b_parity.py points `url` at a stand-in that answers from the saved 12B answers (the 12B never runs there).
fn careful(model_dir: &str, url: &str, texts_path: &str, out: &str) {
    let texts: Vec<String> = serde_json::from_value(read_json(texts_path)).unwrap_or_else(|e| fail(&format!("{texts_path}: {e}")));
    let threads = env::var("NITPICKY_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(4);
    let grammar = nitpicky_engine::Grammar::load(Path::new(model_dir), threads).unwrap_or_else(|e| fail(&e));
    // Before/after, for a reference built without the new rules (the twelve rules' ids, all off)
    let task11 = ["bracket", "title", "overreg", "gate-cap", "gate-an", "gate-repeat", "gate-comma", "semi", "contractions-missing-apostrophe", "phrases", "name-capitals", "split", "too", "dup", "than"];
    let rules = if env::var("NITPICKY_RULES_OFF").is_ok_and(|v| v == "1") { nitpicky_engine::RuleSet::new(task11.map(|id| (id, false))) } else { rules_from_env() };
    let mut checker = nitpicky_engine::Checker::new(grammar);
    let server = nitpicky_engine::server::Server::new(url, std::time::Duration::from_secs(300));
    let mut results = Vec::new();
    for t in &texts {
        let t0 = Instant::now();
        let checked = checker.check_careful(&server, t, &[], &|| false, &rules).unwrap_or_else(|e| fail(&e.to_string()));
        let mut result = serde_json::to_value(checked).unwrap();
        result["seconds"] = t0.elapsed().as_secs_f64().into();
        results.push(result);
    }
    write(out, &serde_json::to_string(&results).unwrap());
}

/// The user's rule overrides for a test: NITPICKY_RULES is a JSON object `{id: bool}` (unknown ids are ignored; unset = the defaults).
fn rules_from_env() -> nitpicky_engine::RuleSet {
    env::var("NITPICKY_RULES").map_or_else(|_| nitpicky_engine::RuleSet::default(), |t| nitpicky_engine::RuleSet::from_text(&t))
}

/// Prints the problem and exits with code 1: the CLI never panics on bad input.
fn fail(message: &str) -> ! {
    eprintln!("{message}");
    exit(1);
}

fn read_json(path: &str) -> serde_json::Value {
    let text = fs::read_to_string(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    serde_json::from_str(&text).unwrap_or_else(|e| fail(&format!("{path}: {e}")))
}

fn write(path: &str, text: &str) {
    fs::write(path, text).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
}
