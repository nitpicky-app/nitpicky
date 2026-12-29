//! `NITPICKY_TIMING=1` prints how long the moments a writer waits for take, one line each on stderr (desktop/README.md, "Speed").
//! Off, it costs one environment read, once.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ON: OnceLock<bool> = OnceLock::new();

/// The moment the process began its work; later lines count from it.
pub fn start() {
    START.get_or_init(Instant::now);
}

/// Milliseconds since the process began its work.
pub fn since_start() -> u128 {
    START.get().map_or(0, |t| t.elapsed().as_millis())
}

fn on() -> bool {
    *ON.get_or_init(|| std::env::var_os("NITPICKY_TIMING").is_some_and(|v| v != "0"))
}

/// The line for `what` at `ms` (a pure function, so a test reads it).
pub fn line(what: &str, ms: u128, since: &str) -> String {
    format!("timing: {what} {ms} ms {since}")
}

/// `what` happened now, counted from the start of the process.
pub fn note(what: &str) {
    if let (true, Some(t)) = (on(), START.get()) {
        eprintln!("{}", line(what, t.elapsed().as_millis(), "after start"));
    }
}

/// `what` took until now since `began` (a click, taken with `Instant::now()` at the top of its handler).
pub fn took(what: &str, began: Instant) {
    if on() {
        eprintln!("{}", line(what, began.elapsed().as_millis(), "after the click"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_line_names_the_moment_and_what_it_is_counted_from() {
        assert_eq!(super::line("tray ready", 412, "after start"), "timing: tray ready 412 ms after start");
    }
}
