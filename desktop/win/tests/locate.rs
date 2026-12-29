mod common;

use common::{focused_read, Fixture};

#[test]
fn finds_words_after_an_emoji_and_a_line_break() {
    if !common::ui_tests_on() { return; }
    for kind in ["rich", "edit"] {
        let f = Fixture::start(kind, "Hi 😀 there.\r\nShe go home.");
        let (_ui, field, read) = focused_read(&f);
        let start = read.text.find("go").map(|b| read.text[..b].chars().count()).unwrap();
        let r = field.range(&read, start, start + 2, true).expect(kind);
        assert_eq!(r.text().unwrap(), "go");
    }
}

/// EDIT's provider counts a line break and a letter with its combining accent as one character each.
#[test]
fn finds_words_after_a_combining_accent_and_blank_lines() {
    if !common::ui_tests_on() { return; }
    for kind in ["edit", "rich"] {
        let f = Fixture::start(kind, "Cafe\u{301} 😀.\r\n\r\nShe go home.");
        let (_ui, field, read) = focused_read(&f);
        let start = read.text.find("go").map(|b| read.text[..b].chars().count()).unwrap();
        let r = field.range(&read, start, start + 2, true).expect(kind);
        assert_eq!(r.text().unwrap(), "go");
        assert!(field.range(&read, start, start, true).is_some(), "{kind}: an insertion point");
    }
}

#[test]
fn the_rects_sit_inside_the_window() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    let (_ui, field, read) = focused_read(&f);
    let rects = field.rects(&read, 4, 6);
    assert_eq!(rects.len(), 1);
    assert!(common::inside(&f.window_rect(), &rects[0]), "{rects:?} not in {:?}", f.window_rect());
    assert!(rects[0].width > 0 && rects[0].height > 0);
}

#[test]
fn a_text_changed_since_the_read_finds_nothing() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    let (_ui, field, read) = focused_read(&f);
    f.set_text("Yes, she go home."); // WM_SETTEXT from the test
    assert!(field.range(&read, 4, 6, true).is_none());
}

#[test]
fn a_changed_text_before_the_words_fails_the_prefix_check() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    let (_ui, field, read) = focused_read(&f);
    f.set_text("Shy go home."); // the words still match; the text before them doesn't
    assert!(field.range(&read, 4, 6, true).is_none());
    assert_eq!(field.range(&read, 4, 6, false).expect("words alone still match").text().unwrap(), "go");
    assert!(field.range(&read, 4, 4, false).is_none(), "an insertion always checks the prefix");
}

#[test]
fn the_selection_span_is_where_the_selected_words_are_in_the_read_text() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "She go home.");
    let (_ui, field, read) = focused_read(&f);
    f.send("select 4 6");
    assert_eq!(field.selection_span(&read), Some((4, 6)));
    f.send("select 0 0");
    assert_eq!(field.selection_span(&read), None, "nothing selected");
}

#[test]
fn finds_words_in_a_long_text_read_around_the_caret() {
    if !common::ui_tests_on() { return; }
    let paras: Vec<String> = (0..600).map(|i| format!("{i:03} {}", "word ".repeat(19))).collect();
    let f = Fixture::start("rich", &paras.join("\r\n"));
    let caret = f.text().replace("\r\n", "\r").find("300 word").unwrap();
    f.send(&format!("caret {caret}"));
    let (_ui, field, read) = focused_read(&f);
    assert!(read.truncated);
    let start = read.text.find("300 word").map(|b| read.text[..b].chars().count()).unwrap();
    let r = field.range(&read, start, start + 3, true).expect("found from the paragraph base");
    assert_eq!(r.text().unwrap(), "300");
}
