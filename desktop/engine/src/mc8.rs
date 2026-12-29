//! MC8, the missing-word gap detector: a port of nitpicky_eval/mc8.py's adopted layer (`ADOPTED_KW`: gap p >= 0.8, fill p >= 0.4, rise >= 6),
//! desktop tier only (the browser has none). It runs LAST in the text stage (text_stage.rs: MLM, CAP1, MC8), on the whole
//! message:
//!
//! - every slot between two free words (everyday_mlm.free_spans(text, text): one space, not skipped, outside quotes) is asked of the gap
//!   detector (`gap.f16.onnx` / `gap.onnx`: data/mc8/head through nitpicky_model/export_gap.py, read at the LEFT word's first piece like RWD1);
//! - a slot with p >= `G` gets the MLM's best word of MC8's own closed list (`CLOSED`, one-piece words, "I" only in a text with a capital), as the
//!   MLM's insert pass picks it (`Mlm::choose_inserts`: the word's probability from INS_FLOOR, the neighbours' masked-score rise with it in);
//! - the word goes in when its log-probability reaches ln `P_FILL` and the rise `D_FILL`, and it is never a copy of either neighbour.
//!
//! Cost bounds follow mlm.rs, scheduled by the same rule (Python has none; Checker::check is synchronous): a message of up to SHORT_MAX pieces is
//! read whole, a longer one by paragraph (own detector pass, windows and gaps), each paragraph's proposals kept in `memo` (LRU, room for every
//! paragraph of the message). One call reads new paragraphs until they have cost GAP_PASS pieces (the detector pass: the unit's pieces; each flagged
//! slot: five rows as long as the unit, the fill and the four neighbour reads), then says there is `more`. A paragraph that alone would cost over
//! GAP_WORK is never read, and remembered as such.
//! nitpicky_model/test_mc8_parity.py (--rust) holds it to runs/mc8-cache.json and the ship "+mlm+mc8" reference.
use crate::rules::Sw;
use crate::mlm::{free_spans, graph, memo_cap, paragraphs, token_spans, windowed, GapItem, Job, Lru, Mlm, Text};
use crate::tagger::open_session;
use ort::session::Session;
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;

/// mc8.CLOSED: MC2's deletion classes, single-piece words only (the comma is not here).
const CLOSED: [&str; 42] = ["the", "a", "an", "to", "of", "in", "on", "for", "at", "with", "by", "from", "about", "into", "I", "you", "he", "she", "it", "we", "they",
    "is", "are", "was", "were", "be", "been", "am", "have", "has", "had", "do", "does", "did", "will", "would", "can", "could", "and", "that", "but", "or"];
/// mc8.ADOPTED_KW.
pub const G: f64 = 0.8;
pub const P_FILL: f64 = 0.4;
pub const D_FILL: f64 = 6.0;
const SHORT_MAX: usize = 140; // pieces: up to this a message is read whole (as in Python), longer ones in paragraphs (as mlm.rs)
const GAP_PASS: usize = 2_000; // pieces after which one call stops and says there is `more` (about 0.25 s per 1,000 at 4 threads)
// ponytail: what one unit may cost (a flagged slot costs five unit-long rows). Flags at p >= 0.8 are rare (a few in 100 texts), so only a
// gap-ridden paragraph meets it, and its slots stay as they are.
const GAP_WORK: usize = 4_000;

/// [position, word, gap probability, MLM log-probability of the word (4 decimals), neighbours' score rise (3)], as the cache keeps them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Prop(pub usize, pub String, pub f64, pub f64, pub f64);

/// What `Gap::run_on` read: the proposals (slots with p >= G; the fill's thresholds are `apply_props`'), what this call's own reads cost in pieces,
/// how many units (paragraphs) are too costly ever to be read, and whether it stopped at GAP_PASS with units left (`more`: call again).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GapRun {
    pub props: Vec<Prop>,
    pub work: usize,
    pub skipped: usize,
    pub more: bool,
}

/// One unit's result: its proposals (positions in the unit), what it cost, and whether it was abandoned for the budget (`unrun`: `work` is
/// what it would have cost, nothing was proposed).
#[derive(Debug, Clone, PartialEq)]
struct GapUnit {
    props: Vec<Prop>,
    work: usize,
    unrun: bool,
}

/// A slot between two free words: the left word's and the right word's character spans.
type Slot = ((usize, usize), (usize, usize));

pub struct Gap {
    session: Mutex<Session>,
    memo: Mutex<Lru<GapUnit>>,
}

fn round(x: f64, places: i32) -> f64 {
    let m = 10f64.powi(places);
    (x * m).round() / m
}

/// mc8.proposals: the fill is never a copy of the word either side of the slot (`left`, `right` lowercase).
fn copies_neighbour(fill: &str, left: &str, right: &str) -> bool {
    let w = fill.to_lowercase();
    w == left || w == right
}

/// mc8.apply: the proposals that clear the thresholds go in, the last position first, each as `word + " "` before the word at `pos` (characters).
pub fn apply_props(text: &str, props: &[Prop], g: f64, p: f64, d: f64) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    let mut sorted: Vec<&Prop> = props.iter().collect();
    sorted.sort_by_key(|p| std::cmp::Reverse(p.0));
    for Prop(pos, w, pg, lp, delta) in sorted {
        if *pg >= g && *lp >= p.ln() && *delta >= d {
            chars.splice(*pos..*pos, w.chars().chain(std::iter::once(' ')));
        }
    }
    chars.into_iter().collect()
}

impl Gap {
    /// The detector from a model folder: `gap.f16.onnx` (or `gap.onnx`, fp32). Ok(None) when the folder has neither (the layer is off); an
    /// error when the file fails to load.
    pub fn load(folder: &Path, threads: usize) -> Result<Option<Gap>, String> {
        let Some(path) = graph(folder, "gap") else { return Ok(None) };
        Ok(Some(Gap { session: Mutex::new(open_session(&path, threads)?), memo: Mutex::default() }))
    }

    /// mc8.stack on one text: the layer's proposals applied with the adopted thresholds.
    /// The flag: paragraphs are left (`GapRun::more`).
    pub fn apply(&self, mlm: &Mlm, text: &str, sw: Sw) -> Result<(String, bool), String> {
        let run = self.run_on(mlm, text, sw)?;
        Ok((apply_props(text, &run.props, G, P_FILL, D_FILL), run.more))
    }

    /// mc8.proposals for `text`, bounded as the module says.
    pub fn run_on(&self, mlm: &Mlm, text: &str, sw: Sw) -> Result<GapRun, String> {
        let t = Text::with(text, sw); // rule toggles: the guards decide which slots are asked
        let (_, gaps) = free_spans(text, text, &t, &mlm.data.skip);
        if gaps.is_empty() {
            return Ok(GapRun { props: Vec::new(), work: 0, skipped: 0, more: false });
        }
        let whole = mlm.bpe.encode_text(text).ids.len() <= SHORT_MAX;
        let units = if whole { vec![(0, t.chars.len())] } else { paragraphs(&t.chars) };
        schedule(&t, &gaps, &units, whole, &self.memo, |unit, g, left| self.unit(mlm, unit, g, left))
    }

    /// One unit's proposals (positions in `text`) and what they cost. A unit that would cost more than `left` (the pieces, then every flagged
    /// slot's five rows once planned) is abandoned: no proposals, `unrun`, `work` what it would have cost.
    fn unit(&self, mlm: &Mlm, text: &str, gaps: &[Slot], left: usize) -> Result<GapUnit, String> {
        let enc = mlm.bpe.encode_text(text);
        let pieces = enc.ids.len();
        if pieces > left {
            return Ok(GapUnit { props: Vec::new(), work: pieces, unrun: true });
        }
        let lefts: Vec<(usize, usize)> = gaps.iter().map(|g| g.0).collect();
        let probs = mlm.detect_with(&self.session, text, &lefts)?;
        let flagged: Vec<_> = gaps.iter().filter(|(l, _)| probs.get(l).copied().unwrap_or(0.0) >= G).collect();
        if flagged.is_empty() {
            return Ok(GapUnit { props: Vec::new(), work: pieces, unrun: false });
        }
        let words: Vec<(usize, usize)> = flagged.iter().flat_map(|&&(l, r)| [l, r]).collect();
        let span = token_spans(&enc.offsets, &words);
        let (cls_id, sep_id) = mlm.bpe.cls_sep();
        let ids: Vec<i64> = std::iter::once(cls_id).chain(enc.ids.iter().copied()).chain(std::iter::once(sep_id)).collect();
        let lead = |i: usize| (1..=enc.offsets.len()).contains(&i) && enc.lead[i - 1]; // i: a token's index in `ids`
        let has_caps = text.chars().any(char::is_uppercase);
        let closed: Vec<(&str, i64)> = CLOSED.iter().filter_map(|&w| {
            let p = mlm.bpe.encode_plain(&format!(" {w}"));
            (p.len() == 1 && (w != "I" || has_caps)).then_some((w, p[0]))
        }).collect();
        let (mut jobs, mut items, mut ats, mut spent) = (Vec::new(), Vec::<GapItem>::new(), Vec::new(), pieces);
        for &&(l, r) in &flagged {
            if let (Some(&sl), Some(&sr)) = (span.get(&l), span.get(&r)) {
                if lead(sr.0) {
                    let seq = windowed(&ids, sr.0, sr.0, &[mlm.mask]);
                    spent += 5 * seq.len();
                    items.push((r.0, sl, sr, jobs.len()));
                    ats.push((l, r));
                    jobs.push(Job { seq, want: closed.iter().map(|&(_, t)| (0, t)).collect() });
                }
            }
        }
        if spent > left {
            return Ok(GapUnit { props: Vec::new(), work: spent, unrun: true });
        }
        if items.is_empty() {
            return Ok(GapUnit { props: Vec::new(), work: spent, unrun: false });
        }
        let got = mlm.run(&jobs)?;
        let chars: Vec<char> = text.chars().collect();
        let low = |(s, e): (usize, usize)| chars[s..e].iter().collect::<String>().to_lowercase();
        let mut props = Vec::new();
        for ins in mlm.choose_inserts(&ids, &items, &closed, &got)? {
            let (l, r) = ats.iter().copied().find(|(_, r)| r.0 == ins.pos).ok_or("an insert at no flagged slot")?;
            if copies_neighbour(&ins.w, &low(l), &low(r)) {
                continue;
            }
            props.push(Prop(ins.pos, ins.w, probs[&l], round(ins.lp, 4), round(ins.delta, 3)));
        }
        Ok(GapUnit { props, work: spent, unrun: false })
    }
}

/// The scheduler, apart from the model (`read(unit text, its slots, the most it may cost)` makes one unit's proposals): the units in text order,
/// each from the memo (never for a message read whole) or read, until GAP_PASS is spent; by mlm.rs's rule (`Mlm::run_on`).
fn schedule(t: &Text, gaps: &[Slot], units: &[(usize, usize)], whole: bool, memo: &Mutex<Lru<GapUnit>>,
            mut read: impl FnMut(&str, &[Slot], usize) -> Result<GapUnit, String>) -> Result<GapRun, String> {
    let mut run = GapRun { props: Vec::new(), work: 0, skipped: 0, more: false };
    let cap = memo_cap(units.len());
    for &(a, b) in units {
        let g: Vec<Slot> = gaps.iter().filter(|((ls, _), (_, re))| a <= *ls && *re <= b)
            .map(|&((ls, le), (rs, re))| ((ls - a, le - a), (rs - a, re - a))).collect();
        if g.is_empty() {
            continue;
        }
        let unit_text = t.slice(a, b);
        let key = format!("{unit_text}\u{1}{g:?}");
        let memoed = if whole { None } else { memo.lock().map_err(|_| "the gap memo is poisoned".to_string())?.get(&key) };
        let unit = match memoed {
            Some(u) => u,
            None if run.work >= GAP_PASS => {
                run.more = true;
                continue; // the kept paragraphs after it still count
            }
            None => {
                let u = read(&unit_text, &g, GAP_WORK)?;
                run.work += u.work;
                if !whole {
                    memo.lock().map_err(|_| "the gap memo is poisoned".to_string())?.insert(key, u.clone(), cap);
                }
                u
            }
        };
        if unit.unrun {
            run.skipped += 1;
            continue;
        }
        run.props.extend(unit.props.into_iter().map(|Prop(pos, w, pg, lp, d)| Prop(pos + a, w, pg, lp, d)));
    }
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pos: usize, w: &str, pg: f64, lp: f64, delta: f64) -> Prop {
        Prop(pos, w.to_string(), pg, lp, delta)
    }

    /// mc8.selftest, and the thresholds one at a time (>= at each edge).
    #[test]
    fn thresholds() {
        let go = |props: &[Prop], g, pf, d| apply_props("go to store", props, g, pf, d);
        assert_eq!(go(&[p(6, "the", 0.9, -0.5, 8.0)], G, P_FILL, D_FILL), "go to the store");
        assert_eq!(go(&[p(6, "the", 0.9, -0.5, 8.0)], G, 0.8, D_FILL), "go to store", "p_fill 0.8 > e^-0.5");
        assert_eq!(go(&[p(6, "the", 0.79, -0.5, 8.0)], G, P_FILL, D_FILL), "go to store", "gap p below g");
        assert_eq!(go(&[p(6, "the", 0.8, -0.5, 8.0)], G, P_FILL, D_FILL), "go to the store", "gap p at g");
        assert_eq!(go(&[p(6, "the", 0.9, -0.5, 5.999)], G, P_FILL, D_FILL), "go to store", "rise below d");
        assert_eq!(go(&[p(6, "the", 0.9, -0.5, 6.0)], G, P_FILL, D_FILL), "go to the store", "rise at d");
        assert_eq!(go(&[p(6, "the", 0.9, 0.4f64.ln() - 1e-9, 9.0)], G, P_FILL, D_FILL), "go to store", "log-probability below ln p_fill");
        assert_eq!(apply_props("a b c", &[p(2, "x", 0.9, 0.0, 9.0), p(4, "y", 0.9, 0.0, 9.0)], 0.5, 0.5, 0.0), "a x b y c", "two inserts, the last position first");
        assert_eq!(apply_props("café naïve ok", &[p(11, "is", 0.9, 0.0, 9.0)], G, 0.5, 0.0), "café naïve is ok", "positions are characters");
    }

    /// mc8.proposals: "the the" and "I I" are not fills; a different neighbour is no copy.
    #[test]
    fn never_a_neighbour_copy() {
        assert!(copies_neighbour("the", "the", "store") && copies_neighbour("the", "to", "the") && copies_neighbour("I", "i", "went"));
        assert!(!copies_neighbour("the", "to", "store"));
    }

    /// mc8.apply's `lp >= math.log(p)` at its exact edge: a log-probability equal to ln 0.4 fills (>=, not >); one ulp under does not.
    /// (Python: math.log(0.4) = -0.916290731874155.)
    #[test]
    fn the_fill_probability_edge_is_inclusive() {
        let edge = 0.4f64.ln();
        assert_eq!(edge, -0.916290731874155, "the same double as Python's math.log(0.4)");
        let go = |lp: f64| apply_props("go to store", &[p(6, "the", 0.9, lp, 8.0)], G, P_FILL, D_FILL);
        assert_eq!(go(edge), "go to the store", "lp == ln 0.4 fires");
        assert_eq!(go(f64::from_bits(edge.to_bits() + 1)), "go to store", "the next double down (more negative: bits grow for a negative) does not");
        assert_eq!(go(f64::from_bits(edge.to_bits() - 1)), "go to the store", "the next double up does");
    }

    /// A message of `n` paragraphs of three words each (every word its own: the diff in free_spans treats a word that repeats a lot as junk),
    /// as the text and the slots a long read would give each paragraph.
    fn paragraphs_text(n: usize) -> (String, Vec<Slot>) {
        let word = |i: usize| format!("{}{}{}", (b'a' + (i / 676 % 26) as u8) as char, (b'a' + (i / 26 % 26) as u8) as char, (b'a' + (i % 26) as u8) as char);
        let text = (0..n).map(|i| format!("{} {} {}", word(3 * i), word(3 * i + 1), word(3 * i + 2))).collect::<Vec<_>>().join("
");
        let t = Text::new(&text);
        let (_, gaps) = free_spans(&text, &text, &t, &std::collections::HashSet::new());
        (text, gaps)
    }

    fn unit(props: Vec<Prop>, work: usize, unrun: bool) -> GapUnit {
        GapUnit { props, work, unrun }
    }

    /// The paragraph path: each paragraph is read on its own (positions in it, `left` as the budget), its proposals land at its place in the
    /// message, and a paragraph without slots costs nothing.
    #[test]
    fn paragraphs_are_read_apart_and_placed() {
        let (text, gaps) = paragraphs_text(3);
        let t = Text::new(&text);
        let units = paragraphs(&t.chars);
        assert_eq!(units, [(0, 11), (12, 23), (24, 35)]);
        assert_eq!(gaps.len(), 6, "two slots in each paragraph");
        let memo = Mutex::default();
        let mut seen = Vec::new();
        let run = schedule(&t, &gaps, &units, false, &memo, |unit_text, g, left| {
            seen.push((unit_text.to_string(), g.len(), left));
            Ok(unit(vec![Prop(8, "the".into(), 0.9, -0.5, 8.0)], 100, false))
        }).unwrap();
        assert_eq!(seen, [("aaa aab aac".to_string(), 2, GAP_WORK), ("aad aae aaf".to_string(), 2, GAP_WORK), ("aag aah aai".to_string(), 2, GAP_WORK)]);
        assert_eq!(run.props.iter().map(|p| p.0).collect::<Vec<_>>(), [8, 20, 32], "each at its paragraph's offset");
        assert_eq!((run.work, run.skipped), (300, 0));
        assert_eq!(apply_props(&text, &run.props, G, P_FILL, D_FILL), "aaa aab the aac
aad aae the aaf
aag aah the aai");
    }

    /// The memo: a paragraph read once is not read again (a 250-paragraph message checked twice reads 250 units, then none); a message read
    /// whole is never memoized.
    #[test]
    fn a_checked_message_is_not_read_again() {
        let (text, gaps) = paragraphs_text(250);
        let t = Text::new(&text);
        let units = paragraphs(&t.chars);
        let (memo, mut reads) = (Mutex::default(), 0);
        let mut read = |_: &str, _: &[Slot], _: usize| { reads += 1; Ok(unit(Vec::new(), 1, false)) };
        schedule(&t, &gaps, &units, false, &memo, &mut read).unwrap();
        schedule(&t, &gaps, &units, false, &memo, &mut read).unwrap();
        assert_eq!(reads, 250, "the second check reads 0 units");
        let (whole_memo, mut whole_reads) = (Mutex::default(), 0);
        let one = [(0, t.chars.len())];
        let mut read_whole = |_: &str, _: &[Slot], _: usize| { whole_reads += 1; Ok(unit(Vec::new(), 1, false)) };
        schedule(&t, &gaps, &one, true, &whole_memo, &mut read_whole).unwrap();
        schedule(&t, &gaps, &one, true, &whole_memo, &mut read_whole).unwrap();
        assert_eq!((whole_reads, whole_memo.lock().unwrap().len()), (2, 0), "read whole: read each time, nothing kept");
    }

    /// One call stops once GAP_PASS is spent and says there is more; the next goes on from there, the paragraphs already read cost nothing, and a
    /// paragraph too costly to read is passed over for good instead of ending the message.
    #[test]
    fn a_long_message_is_read_to_its_end_call_by_call() {
        let (text, gaps) = paragraphs_text(5);
        let t = Text::new(&text);
        let units = paragraphs(&t.chars);
        let costs = [1_500, 9_000, 1_200, 1_000, 10];
        let (memo, calls) = (Mutex::default(), std::cell::Cell::new(0));
        let mut read = |_: &str, _: &[Slot], most: usize| {
            let cost = costs[calls.replace(calls.get() + 1)];
            Ok(if cost > most { unit(Vec::new(), cost, true) } else { unit(vec![Prop(8, "the".into(), 0.9, -0.5, 8.0)], cost, false) })
        };
        let mut go = || schedule(&t, &gaps, &units, false, &memo, &mut read).unwrap();
        let first = go();
        assert_eq!((calls.get(), first.props.len(), first.skipped, first.more), (2, 1, 1, true), "the second is too costly, and it ended this call");
        let second = go();
        assert_eq!((calls.get(), second.props.len(), second.work, second.more), (4, 3, 2_200, true), "goes on after it");
        let third = go();
        assert_eq!((calls.get(), third.props.len(), third.work, third.skipped, third.more), (5, 4, 10, 1, false), "to the end");
        assert_eq!(go().props, third.props);
        assert_eq!(calls.get(), 5, "nothing is read twice");
    }

    /// mc8.CLOSED: 42 words, each once, the comma not among them.
    #[test]
    fn the_closed_list() {
        let mut seen = std::collections::HashSet::new();
        assert!(CLOSED.iter().all(|w| seen.insert(*w)) && CLOSED.len() == 42);
        assert!(CLOSED.contains(&"at") && CLOSED.contains(&"did") && !CLOSED.contains(&"want"), "MC8's list, not the MLM's");
    }
}
