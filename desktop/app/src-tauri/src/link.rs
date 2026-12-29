//! Opening a link in the default browser. The extension's links are `<a target=_blank>` the browser
//! follows; a webview here has no browser tabs, so the page asks the app, which opens the default browser, and only for a link it would
//! have built itself: a source's DOI (writing-tools.js `doiLink`: https://doi.org/ and the percent-encoded DOI) or the word card's
//! Wiktionary credit (`lookupWord`'s `source`: https://en.wiktionary.org/wiki/ and the encoded word; nothing else of that site). The card's Report is a third:
//! this repo's new-issue form with a title and body (ui/report.ts). The opening itself is a seam
//! (`open_with`).

use windows::core::{w, HSTRING};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The only places a link may start (each with its slash, so `https://doi.org.evil.example` and `https://doi.org@evil.example` fail).
const ALLOWED: [&str; 2] = ["https://doi.org/", "https://en.wiktionary.org/wiki/"];
/// The popup's "A new version is out" (extension/lib/update.ts), this page and no other.
const RELEASES: &str = "https://github.com/nitpicky-app/nitpicky/releases/latest";

/// Opens `url` through `open` if it is a link as the extension's code builds them: https, doi.org or en.wiktionary.org, a path of plain
/// ASCII with nothing the URL would need quoting for (both percent-encode each part). Anything else never reaches `open`.
pub fn open_with(url: &str, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    let path = ALLOWED.iter().find_map(|prefix| url.strip_prefix(prefix)).filter(|p| !p.is_empty());
    if !["https://huggingface.co/nitpicky-app", RELEASES].contains(&url) && !path.is_some_and(|p| p.chars().all(|c| c.is_ascii_graphic() && !"\"<>\\^`{|}".contains(c))) {
        return Err("That link isn't one this app opens, so it wasn't opened.".into());
    }
    open(url).map_err(|e| format!("The link couldn't be opened: {e}"))
}

/// The default browser, through the shell's "open" (only ever called from the writer's click, by `open_with`).
pub fn open_in_browser(url: &str) -> Result<(), String> {
    open_with(url, shell_open)
}

/// Windows Settings at its microphone page (the troubleshooting page's button): this address and no other.
pub fn open_microphone_settings() -> Result<(), String> {
    shell_open("ms-settings:privacy-microphone").map_err(|e| format!("Windows Settings couldn't be opened: {e}"))
}

fn shell_open(what: &str) -> Result<(), String> {
    let result = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
    // ShellExecute's own convention: a value over 32 is success.
    if result.0 as usize > 32 { Ok(()) } else { Err(format!("Windows said {}", result.0 as usize)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn opened(url: &str) -> (Result<(), String>, Vec<String>) {
        let log = RefCell::new(vec![]);
        let result = open_with(url, |u| {
            log.borrow_mut().push(u.to_string());
            Ok(())
        });
        (result, log.into_inner())
    }

    #[test]
    fn a_doi_link_goes_to_the_opener_as_it_is() {
        let url = "https://doi.org/10.1000/xyz%28123%29";
        assert_eq!(opened(url), (Ok(()), vec![url.to_string()]));
    }

    #[test]
    fn a_wiktionary_entry_link_goes_to_the_opener_as_it_is() {
        for url in ["https://en.wiktionary.org/wiki/happy", "https://en.wiktionary.org/wiki/brain_rot", "https://en.wiktionary.org/wiki/caf%C3%A9", "https://en.wiktionary.org/wiki/don't"] {
            assert_eq!(opened(url), (Ok(()), vec![url.to_string()]));
        }
    }

    #[test]
    fn the_newest_release_opens_and_no_other_page_of_the_repo() {
        let url = "https://github.com/nitpicky-app/nitpicky/releases/latest";
        assert_eq!(opened(url), (Ok(()), vec![url.to_string()]));
        for bad in ["https://github.com/nitpicky-app/nitpicky/releases/latest/download/x.exe", "https://github.com/nitpicky-app/nitpicky/releases", "https://github.com/other/nitpicky/releases/latest"] {
            assert!(opened(bad).0.is_err() && opened(bad).1.is_empty(), "{bad}");
        }
    }

    #[test]
    fn anything_but_a_doi_or_wiktionary_link_is_refused_and_never_reaches_the_opener() {
        for bad in [
            "http://doi.org/10.1000/x",
            "https://doi.org",
            "https://doi.org.evil.example/10.1000/x",
            "https://evil.example/https://doi.org/x",
            "https://doi.org@evil.example/x",
            "https://dx.doi.org/10.1000/x",
            "javascript:alert(1)",
            "file:///c:/windows/system32/calc.exe",
            "calc.exe",
            "https://doi.org/10.1000/x y",
            "https://doi.org/10.1000/x\"&calc",
            "https://doi.org/10.1000/\u{e9}",
            "http://en.wiktionary.org/wiki/happy",
            "https://en.wiktionary.org",
            "https://en.wiktionary.org/",
            "https://en.wiktionary.org.evil.example/wiki/happy",
            "https://en.wiktionary.org@evil.example/wiki/happy",
            "https://evil.example/https://en.wiktionary.org/wiki/happy",
            "https://de.wiktionary.org/wiki/happy",
            "https://wiktionary.org/wiki/happy",
            "https://en.wiktionary.org/wiki/caf\u{e9}",
            "https://en.wiktionary.org/wiki/a b",
            "https://en.wiktionary.org/w/index.php?title=happy",
            "https://en.wiktionary.org/other/happy",
            "https://en.wiktionary.org/wiki",
            "https://en.wiktionary.org/wikipedia/happy",
            "https://en.wiktionary.org/wiki/",
            "https://en.wiktionary.org/wiki/x\"&calc",
            "",
        ] {
            let (result, log) = opened(bad);
            assert!(result.is_err(), "{bad:?} must be refused");
            assert!(log.is_empty(), "{bad:?} reached the opener");
        }
    }

    #[test]
    fn any_other_github_link_is_refused_and_never_reaches_the_opener() {
        for bad in [
            "https://github.com/nitpicky-app/nitpicky/issues/new?title=Suggestion%20report&body=x",  // reports go from the app itself now
            "https://github.com/nitpicky-app/nitpicky/issues/new",
            "https://github.com/nitpicky-app/nitpicky/issues/new?body=x&title=y",
            "https://github.com/nitpicky-app/nitpicky/issues/new?title=",
            "https://github.com/nitpicky-app/nitpicky/issues/new?template=x.md",
            "https://github.com/nitpicky-app/nitpicky/issues/1?title=x",
            "https://github.com/nitpicky-app/nitpicky-other/issues/new?title=x",
            "https://github.com/someone/nitpicky/issues/new?title=x",
            "https://github.com/nitpicky-app/nitpicky/issues/new?title=x y",
            "https://github.com/nitpicky-app/nitpicky/issues/new?title=x\"&calc",
            "http://github.com/nitpicky-app/nitpicky/issues/new?title=x",
            "https://github.com@evil.example/nitpicky-app/nitpicky/issues/new?title=x",
            "https://evil.example/https://github.com/nitpicky-app/nitpicky/issues/new?title=x",
            "https://github.com.evil.example/nitpicky-app/nitpicky/issues/new?title=x",
        ] {
            let (result, log) = opened(bad);
            assert!(result.is_err(), "{bad:?} must be refused");
            assert!(log.is_empty(), "{bad:?} reached the opener");
        }
    }

    #[test]
    fn the_openers_failure_is_said() {
        let result = open_with("https://doi.org/10.1000/x", |_| Err("no browser".into()));
        assert_eq!(result, Err("The link couldn't be opened: no browser".into()));
    }
}
