//! `nitpicky-watch --grammar <dir> [--careful <url>] [--never a.exe,b.exe] [--underline-apps a.exe,b.exe]`: the checks
//! inside other apps with no window; one JSON line per update (items carry rects only in the --underline-apps apps). Stdin, one command per line:
//! `accept <id>`, `dismiss <id>`, `pause`, `resume`, `quit` (or end of input).
//!
//! Typing a command focuses the terminal (excluded, so the field's items go away): the item is
//! remembered with its field (app and place on screen) by its start, words and replacement, and
//! acted on in the first update of that same field that offers it again once you click back into
//! the text box. It is dropped (with a line saying so) when another field comes up, when that
//! field's check is done without it, or after a minute.

use nitpicky_win::run::{start, Config};
use nitpicky_win::field::FieldInfo;
use nitpicky_win::session::{Item, Status, Update};
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// How long a remembered accept or dismiss waits for its field.
const PENDING: Duration = Duration::from_secs(60);

/// An accept (or dismiss) waiting for its field to come back.
struct Pending {
    accept: bool,
    item: Item,
    field: FieldInfo,
    at: Instant,
}

const USAGE: &str = "usage: nitpicky-watch --grammar <dir> [--careful <url>] [--never a.exe,b.exe] [--underline-apps a.exe,b.exe]";

enum Event {
    Update(Box<Update>),
    /// None: end of input.
    Line(Option<String>),
}

fn config(mut args: impl Iterator<Item = String>) -> Result<Config, String> {
    let mut c = Config { grammar: PathBuf::new(), threads: 4, thorough: false, careful: None, rewriter: None, never: vec![], skip_new_apps: false, apps_on: vec![], boxes: vec![], underline_apps: vec![] };
    let list = |v: String| v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--grammar" => c.grammar = value()?.into(),
            "--careful" => c.careful = Some(value()?),
            "--never" => c.never = list(value()?),
            "--underline-apps" => c.underline_apps = list(value()?),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if c.grammar.as_os_str().is_empty() {
        return Err("--grammar <dir> is needed".into());
    }
    Ok(c)
}

fn same(a: &Item, b: &Item) -> bool {
    a.start == b.start && a.original == b.original && a.replacement == b.replacement
}

fn main() {
    let config = config(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("{e}\n{USAGE}");
        std::process::exit(2);
    });
    let (handle, updates) = start(config).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let (tx, rx) = channel();
    let to_main = tx.clone();
    std::thread::spawn(move || {
        for u in updates {
            if to_main.send(Event::Update(Box::new(u))).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(Event::Line(Some(line))).is_err() {
                return;
            }
        }
        let _ = tx.send(Event::Line(None));
    });
    let act = |accept: bool, id: u64| if accept { handle.accept(id) } else { handle.dismiss(id) };
    // The last update with a field (its field and items), and whether that field is still the focus.
    let (mut last_field, mut items, mut focused): (Option<FieldInfo>, Vec<Item>, bool) = (None, vec![], false);
    let mut pending: Option<Pending> = None;
    for event in rx {
        match event {
            Event::Update(u) => {
                println!("{}", serde_json::to_string(&u).unwrap_or_default());
                focused = u.field.is_some();
                let Some(field) = u.field else { continue };
                if let Some(p) = &pending {
                    let found = u.items.iter().find(|i| same(i, &p.item));
                    let what = if p.accept { "accept" } else { "dismiss" };
                    if field != p.field {
                        println!("another text box: the {what} of {:?} is dropped", p.item.original);
                        pending = None;
                    } else if let Some(i) = found {
                        act(p.accept, i.id);
                        pending = None;
                    } else if matches!(u.status, Status::Done { .. }) || p.at.elapsed() > PENDING {
                        println!("{:?} is no longer offered: the {what} is dropped", p.item.original);
                        pending = None;
                    }
                }
                last_field = Some(field);
                items = u.items;
            }
            Event::Line(None) => break,
            Event::Line(Some(line)) => {
                let words: Vec<&str> = line.split_whitespace().collect();
                match words.as_slice() {
                    [cmd @ ("accept" | "dismiss"), id] => match items.iter().find(|i| Some(i.id) == id.parse().ok()) {
                        None => eprintln!("no item {id}"),
                        // Run without a terminal in front (piped), the field never lost focus.
                        Some(i) if focused => act(*cmd == "accept", i.id),
                        Some(i) => {
                            let field = last_field.clone().expect("items come with a field");
                            pending = Some(Pending { accept: *cmd == "accept", item: i.clone(), field, at: Instant::now() });
                            println!("click back into the text box");
                        }
                    },
                    ["pause"] => handle.pause(true),
                    ["resume"] => handle.pause(false),
                    ["quit"] => break,
                    [] => {}
                    _ => eprintln!("commands: accept <id>, dismiss <id>, pause, resume, quit"),
                }
            }
        }
    }
    handle.stop();
}
