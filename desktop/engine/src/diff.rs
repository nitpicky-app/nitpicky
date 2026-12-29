//! Python's difflib.SequenceMatcher (autojunk off) as extension/public/llm-engine.js ports it: `matchingBlocks` and `changedRanges`.
//! The tagger maps its edits with it now; llm-engine's suggestions reuse it later.
use std::collections::HashMap;
use std::hash::Hash;

/// The matching blocks (i, j, size) of `a` and `b`, sorted, without difflib's trailing (len, len, 0).
pub fn matching_blocks<T: Eq + Hash>(a: &[T], b: &[T]) -> Vec<(usize, usize, usize)> {
    let mut place: HashMap<&T, Vec<usize>> = HashMap::new();
    for (j, item) in b.iter().enumerate() {
        place.entry(item).or_default().push(j);
    }
    let longest = |alo: usize, ahi: usize, blo: usize, bhi: usize| {
        let (mut besti, mut bestj, mut size) = (alo, blo, 0);
        let mut lengths: HashMap<usize, usize> = HashMap::new();
        for (i, item) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut next = HashMap::new();
            for &j in place.get(item).map(Vec::as_slice).unwrap_or(&[]) {
                if j < blo {
                    continue;
                }
                if j >= bhi {
                    break;
                }
                let k = j.checked_sub(1).and_then(|p| lengths.get(&p)).unwrap_or(&0) + 1;
                next.insert(j, k);
                if k > size {
                    (besti, bestj, size) = (i + 1 - k, j + 1 - k, k);
                }
            }
            lengths = next;
        }
        (besti, bestj, size)
    };
    let mut queue = vec![(0, a.len(), 0, b.len())];
    let mut found = Vec::new();
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest(alo, ahi, blo, bhi);
        if k == 0 {
            continue;
        }
        found.push((i, j, k));
        if alo < i && blo < j {
            queue.push((alo, i, blo, j));
        }
        if i + k < ahi && j + k < bhi {
            queue.push((i + k, ahi, j + k, bhi));
        }
    }
    found.sort();
    found
}

/// The non-equal opcodes (i1, i2, j1, j2): `a[i1..i2]` becomes `b[j1..j2]`.
pub fn changed_ranges<T: Eq + Hash>(a: &[T], b: &[T]) -> Vec<(usize, usize, usize, usize)> {
    let mut ranges = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (ai, bj, k) in matching_blocks(a, b).into_iter().chain([(a.len(), b.len(), 0)]) {
        if i < ai || j < bj {
            ranges.push((i, ai, j, bj));
        }
        (i, j) = (ai + k, bj + k);
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_like_difflib() {
        let a = ["we", "go", "home", "now"];
        let b = ["we", "went", "home", ".", "now"];
        assert_eq!(changed_ranges(&a, &b), vec![(1, 2, 1, 2), (3, 3, 3, 4)]);
        assert_eq!(changed_ranges::<&str>(&[], &["x"]), vec![(0, 0, 0, 1)]);
        assert!(changed_ranges(&a, &a).is_empty());
    }
}
