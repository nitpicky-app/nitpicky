//! `pack <setup.exe without payload> <out.exe> <version> <app exe> [more files...]`: writes `out.exe`, the setup with the app's files
//! inside it (scripts/build-setup.mjs runs it). The first file is the app's exe.

use nitpicky_setup::payload::{append, zip_of, Manifest};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 4 {
        eprintln!("usage: pack <setup.exe> <out.exe> <version> <app.exe> [files...]");
        std::process::exit(2);
    }
    let files: Vec<&Path> = a[3..].iter().map(Path::new).collect();
    let main_exe = files[0].file_name().unwrap().to_string_lossy().into_owned();
    let result = (|| -> Result<usize, String> {
        let base = nitpicky_setup::payload::without_payload(Path::new(&a[0]))?;
        let zip = zip_of(&Manifest { version: a[2].clone(), main_exe }, &files)?;
        let out = append(&base, &zip);
        std::fs::write(&a[1], &out).map_err(|e| format!("{}: {e}", a[1]))?;
        Ok(zip.len())
    })();
    match result {
        Ok(n) => println!("{}: {} bytes (payload {n} bytes)", a[1], std::fs::metadata(&a[1]).map(|m| m.len()).unwrap_or(0)),
        Err(e) => {
            eprintln!("pack: {e}");
            std::process::exit(1);
        }
    }
}
