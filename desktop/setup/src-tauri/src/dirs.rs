//! The install folder the writer types or picks, and the version compare behind "Update".

use crate::product::Product;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const RESERVED: [&str; 22] = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];

/// The folder to install into from what was typed or picked: an absolute path on a local drive, normalised (backslashes, no trailing
/// one). A bare drive (`D:\`) gets the product's folder name. Folders Windows keeps for itself, network paths and anything that
/// isn't a Windows folder name are refused with a reason the page shows.
pub fn normalize(input: &str, product_folder: &str) -> Result<PathBuf, String> {
    let s = input.trim().trim_matches('"').trim();
    if s.is_empty() {
        return Err("Choose a folder to install into.".into());
    }
    let s = s.replace('/', "\\");
    if s.starts_with("\\\\") {
        return Err("Choose a folder on a drive of this computer, not a network or device path.".into());
    }
    let b = s.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err("Choose a full folder path that starts with a drive, such as C:\\Users\\you\\Nitpicky.".into());
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in s[3..].split('\\').filter(|p| !p.is_empty()) {
        if part == ".." || part == "." {
            return Err("The folder can't contain . or .. parts.".into());
        }
        if part.contains(['<', '>', ':', '"', '|', '?', '*']) || part.chars().any(|c| (c as u32) < 32) {
            return Err(format!("\"{part}\" isn't a usable folder name: it can't contain < > : \" | ? *"));
        }
        if part.ends_with([' ', '.']) {
            return Err(format!("\"{part}\" isn't a usable folder name: it can't end with a space or a dot."));
        }
        let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        if RESERVED.contains(&stem.as_str()) {
            return Err(format!("\"{part}\" is a name Windows keeps for itself."));
        }
        parts.push(part);
    }
    if parts.is_empty() {
        parts.push(product_folder);
    }
    let mut out = PathBuf::from(format!("{}:\\", (b[0] as char).to_ascii_uppercase()));
    out.extend(&parts);
    if out.to_string_lossy().len() > 200 {
        return Err("That folder path is too long. Choose a shorter one.".into());
    }
    if keeps_for_system(&out) {
        return Err("Windows keeps that folder for itself and it needs administrator rights. Choose a folder in your own account.".into());
    }
    Ok(out)
}

/// The Windows folder and Program Files (per-user setup can't write there).
fn keeps_for_system(dir: &Path) -> bool {
    let d = format!("{}\\", dir.to_string_lossy().to_lowercase());
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .filter(|root| !root.is_empty())
        .any(|root| d.starts_with(&format!("{}\\", root.to_string_lossy().trim_end_matches('\\').to_lowercase())))
}

/// Whether `dir` already holds this product (its exe or its uninstaller).
pub fn holds_product(dir: &Path, p: &Product) -> bool {
    dir.join(&p.exe).is_file() || dir.join(crate::product::UNINSTALLER).is_file()
}

/// The folder for a picked one: the pick itself when it is empty (or missing) or already holds Nitpicky, else a `Nitpicky` folder
/// inside it, so a pick such as Documents never fills with the app's files (and the uninstaller never has to guess what is ours).
pub fn for_pick(picked: &Path, p: &Product) -> PathBuf {
    let empty = std::fs::read_dir(picked).map(|mut d| d.next().is_none()).unwrap_or(true);
    if empty || holds_product(picked, p) { picked.to_path_buf() } else { picked.join(&p.name) }
}

/// `a` against `b` as dotted numbers (`0.10.0` is above `0.9.0`; a missing part is 0; a suffix such as `-beta` is ignored).
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let parts = |v: &str| -> Vec<u64> { v.trim().trim_start_matches('v').split(['-', '+']).next().unwrap_or("").split('.').map(|n| n.parse().unwrap_or(0)).collect() };
    let (x, y) = (parts(a), parts(b));
    (0..x.len().max(y.len())).map(|i| x.get(i).unwrap_or(&0).cmp(y.get(i).unwrap_or(&0))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> String {
        normalize(s, "Nitpicky").unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn a_typed_folder_is_made_tidy() {
        assert_eq!(ok(r"c:\Users\me\Nitpicky"), r"C:\Users\me\Nitpicky");
        assert_eq!(ok(r#""C:\Users\me\Nitpicky\""#), r"C:\Users\me\Nitpicky");
        assert_eq!(ok("D:/Apps//Nitpicky/"), r"D:\Apps\Nitpicky");
        assert_eq!(ok(r"  C:\a b\c  "), r"C:\a b\c");
        // A bare drive gets the product's folder.
        assert_eq!(ok(r"D:\"), r"D:\Nitpicky");
        assert_eq!(ok("d:/"), r"D:\Nitpicky");
    }

    #[test]
    fn folders_that_cannot_work_are_refused_with_a_reason() {
        for bad in [
            "", "  ", "Nitpicky", r"relative\dir", "C:", r"\\server\share\x", r"\\?\C:\x", r"C:\a\..\b", r"C:\a\.\b", r"C:\a\b*c", r"C:\a<b", r"C:\a\b \c", r"C:\a\b.", r"C:\x\CON", r"C:\x\nul.txt", r"C:\a:b",
        ] {
            let e = normalize(bad, "Nitpicky").expect_err(bad);
            assert!(!e.is_empty(), "{bad}");
        }
        assert!(normalize(&format!(r"C:\{}", "x".repeat(210)), "N").is_err());
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(normalize(&format!(r"{windir}\Nitpicky"), "N").unwrap_err().contains("administrator"));
        assert!(normalize(&format!(r"{}\app", std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into())), "N").is_err());
        // A folder that only starts with the same letters is fine.
        assert!(normalize(r"C:\Users\me\Windows Apps", "N").is_ok());
        assert!(normalize(r"C:\WindowsApps2\x", "N").is_ok());
    }

    #[test]
    fn a_picked_folder_with_other_files_gets_a_folder_of_its_own() {
        let root = std::env::temp_dir().join(format!("nitpicky-setup-dirs-{}", std::process::id()));
        let p = Product::under(&root, "d1");
        let (empty, busy, ours) = (root.join("empty"), root.join("busy"), root.join("ours"));
        for d in [&empty, &busy, &ours] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(busy.join("notes.txt"), "mine").unwrap();
        std::fs::write(ours.join(&p.exe), "x").unwrap();
        assert_eq!(for_pick(&empty, &p), empty);
        assert_eq!(for_pick(&root.join("missing"), &p), root.join("missing"));
        assert_eq!(for_pick(&busy, &p), busy.join(&p.name));
        assert_eq!(for_pick(&ours, &p), ours);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn versions_compare_as_numbers() {
        use Ordering::*;
        assert_eq!(compare_versions("0.1.0", "0.1.0"), Equal);
        assert_eq!(compare_versions("0.10.0", "0.9.0"), Greater);
        assert_eq!(compare_versions("0.1", "0.1.0"), Equal);
        assert_eq!(compare_versions("1.0.0", "1.0.1"), Less);
        assert_eq!(compare_versions("v2.0.0-beta.1", "2.0.0"), Equal);
        assert_eq!(compare_versions("0.2.0", "garbage"), Greater);
    }
}
