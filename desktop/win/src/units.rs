//! Every character <-> UTF-16 conversion lives here and nowhere else.

/// UTF-16 units before character `chars` (clamped to the end of `text`).
pub fn utf16_at(text: &str, chars: usize) -> usize {
    text.chars().take(chars).map(char::len_utf16).sum()
}

/// UTF-16 units to ask a provider for when `chars` characters are wanted: room for every one as a surrogate pair, plus one so that a longer
/// text can never read back as a match.
pub fn room(chars: usize) -> i32 {
    2 * chars as i32 + 1
}

/// Characters before UTF-16 offset `utf16`; None inside a surrogate pair or past the end.
pub fn chars_at(text: &str, utf16: usize) -> Option<usize> {
    let mut units = 0;
    for (i, c) in text.chars().enumerate() {
        if units == utf16 {
            return Some(i);
        }
        units += c.len_utf16();
    }
    (units == utf16).then(|| text.chars().count())
}

/// The EDIT control's UI Automation "characters" before character `chars`: code points, but
/// `\r\n` and a letter with its combining accents count as one.
// ponytail: only U+0300..U+036F count as accents (what decomposed Latin text uses); other
// combining marks make the count miss, and the caller's text check then finds nothing.
fn edit_units(text: &str, chars: usize) -> usize {
    let mut prev = None;
    let mut n = 0;
    for c in text.chars().take(chars) {
        let joins = (prev == Some('\r') && c == '\n') || (prev.is_some() && ('\u{300}'..='\u{36F}').contains(&c));
        n += usize::from(!joins);
        prev = Some(c);
    }
    n
}

/// Each provider's count, largest first: UTF-16 units (RichEdit), code points, EDIT's units.
fn counts(text: &str, chars: usize) -> [usize; 3] {
    [utf16_at(text, chars), chars, edit_units(text, chars)]
}

/// Counts to try when moving a UI Automation range `chars` characters from the start of
/// `text`: UTF-16 units first, then code points, then the EDIT control's units. Deduplicated.
pub fn candidates(text: &str, chars: usize) -> Vec<usize> {
    let mut v = counts(text, chars).to_vec();
    v.dedup(); // never increasing, so equal counts sit side by side
    v
}

/// `candidates` for a span: each provider's (start, end) counts, deduplicated.
pub fn span_candidates(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut v: Vec<_> = counts(text, start).into_iter().zip(counts(text, end)).collect();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one place that says how many UTF-16 units to ask a provider for when `chars` characters are wanted.
    #[test]
    fn room_holds_the_longest_text_of_that_many_characters_and_one_more() {
        let astral = "😀".repeat(5);
        assert!(room(5) as usize > utf16_at(&astral, 5), "five emoji are ten units");
        assert_eq!(room(5), 11);
        assert_eq!(room(0), 1);
    }

    #[test]
    fn utf16_counts_an_emoji_as_two() {
        let t = "a😀b";
        assert_eq!(utf16_at(t, 2), 3);
        assert_eq!(chars_at(t, 3), Some(2));
        assert_eq!(chars_at(t, 2), None);
    }

    #[test]
    fn candidates_try_utf16_first_then_code_points() {
        assert_eq!(candidates("ab cd", 3), vec![3]);
        assert_eq!(candidates("😀 cd", 2), vec![3, 2]);
    }

    #[test]
    fn the_edit_control_counts_crlf_and_an_accented_letter_as_one() {
        assert_eq!(candidates("a\r\nb", 3), vec![3, 2]);
        assert_eq!(candidates("e\u{301}😀\r\nx", 5), vec![6, 5, 3]);
        assert_eq!(span_candidates("😀\r\nab", 3, 5), vec![(4, 6), (3, 5), (2, 4)]);
        assert_eq!(span_candidates("ab", 0, 1), vec![(0, 1)]);
    }
}
