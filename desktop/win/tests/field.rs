mod common;

use common::{no_policy, Fixture};
use nitpicky_win::field::{focused, Focus, Ui};
use nitpicky_win::policy::{Policy, Skip};
use std::time::{Duration, Instant};

/// RichEdit's UI Automation provider ends paragraphs with a bare `\r` where WM_GETTEXT gives
/// `\r\n`; EDIT's matches WM_GETTEXT. Engine positions always count on `Read.text`.
fn provider_form(kind: &str, wm_gettext: &str) -> String {
    if kind == "rich" { wm_gettext.replace("\r\n", "\r") } else { wm_gettext.to_string() }
}

fn reads_exactly(kind: &str) {
    let text = "First line 😀 here.\r\nSecond line.";
    let f = Fixture::start(kind, text);
    let ui = Ui::new().unwrap();
    let Focus::Field(field) = focused(&ui, &Policy { never: vec![], builtin: true, ..Policy::default() }) else { panic!("no field") };
    let read = field.read(&ui).unwrap();
    assert_eq!(read.text, provider_form(kind, &f.text()));
    assert!(!read.truncated);
    assert_eq!(field.info.app, "fixture.exe");
}

#[test]
fn reads_the_focused_rich_edit_exactly() {
    if !common::ui_tests_on() { return; }
    reads_exactly("rich");
}

#[test]
fn reads_a_plain_edit_too() {
    if !common::ui_tests_on() { return; }
    reads_exactly("edit");
}

#[test]
fn a_password_field_is_never_read() {
    if !common::ui_tests_on() { return; }
    let _f = Fixture::start("password", "secret");
    assert!(matches!(focused(&Ui::new().unwrap(), &no_policy()), Focus::Skipped(Skip::Password)));
}

/// Read-only text (a page, a reading pane, a read-only box) is not a text box to check.
#[test]
fn read_only_text_is_not_a_field() {
    if !common::ui_tests_on() { return; }
    for kind in ["rich", "edit"] {
        let f = Fixture::start(kind, "She go home.");
        let ui = Ui::new().unwrap();
        assert!(matches!(focused(&ui, &no_policy()), Focus::Field(_)), "{kind}: editable first");
        f.send("readonly 1");
        let focus = focused(&ui, &no_policy());
        assert!(matches!(focus, Focus::Skipped(Skip::ReadOnly)), "{kind}: {focus:?}");
    }
}

#[test]
fn the_never_list_skips_the_fixture() {
    if !common::ui_tests_on() { return; }
    let _f = Fixture::start("edit", "hello");
    let p = Policy { never: vec!["FIXTURE.exe".into()], builtin: true, ..Policy::default() };
    assert!(matches!(focused(&Ui::new().unwrap(), &p), Focus::Skipped(Skip::Never(_))));
}

#[test]
fn a_long_text_is_read_around_the_caret_in_whole_paragraphs() {
    if !common::ui_tests_on() { return; }
    // 600 paragraphs of 100 characters (60,000 characters); caret in paragraph 300, so the
    // window is cut on both sides (with 400 it would reach the document end uncut).
    let paras: Vec<String> = (0..600).map(|i| format!("{i:03} {}", "word ".repeat(19))).collect();
    let text = paras.join("\r\n");
    let f = Fixture::start("rich", &text);
    // RichEdit stores `\r` only, so paragraphs are 101 units there: find paragraph 300 in its form.
    let caret = provider_form("rich", &f.text()).find("300 word").unwrap() + 10;
    f.send(&format!("caret {caret}"));
    let ui = Ui::new().unwrap();
    let focus = focused(&ui, &no_policy());
    let Focus::Field(field) = focus else { panic!("no field: {focus:?}") };
    let read = field.read(&ui).unwrap();
    assert!(read.truncated);
    assert!(read.text.chars().count() <= 20_000);
    assert!(read.text.starts_with(|c: char| c.is_ascii_digit()), "starts at a paragraph start");
    assert!(read.text.contains("300 word"));
    // Both edges are whole paragraphs: the window ends just before a break, not mid-paragraph.
    let lines: Vec<&str> = read.text.split(['\r', '\n']).collect();
    for edge in [lines[0], lines[lines.len() - 1]] {
        assert!(paras.iter().any(|p| p == edge), "window edge is not a whole paragraph: {edge:?}");
    }
}

#[test]
fn a_hung_app_returns_an_error_within_five_seconds() {
    if !common::ui_tests_on() { return; }
    let f = Fixture::start("rich", "hello there");
    let ui = Ui::new().unwrap();
    let focus = focused(&ui, &no_policy());
    let Focus::Field(field) = focus else { panic!("no field: {focus:?}") };
    f.send("hang 20000");
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    let r = field.read(&ui);
    println!("hung read after {:?}: {:?}", t.elapsed(), r.as_ref().map(|r| &r.text));
    assert!(t.elapsed() < Duration::from_secs(5), "took {:?}", t.elapsed());
    assert!(r.is_err(), "a hung app must not return text");
}
