//! The app's files, carried inside the setup exe: a zip appended to the exe's own bytes, then a 16-byte trailer (a magic and the zip's
//! length). `pack` (src/bin/pack.rs, run by scripts/build-setup.mjs) writes it. The uninstaller is the same exe with no payload.

use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"NPYSETUP";
const TRAILER: u64 = 16;
const MANIFEST: &str = "manifest.json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    /// The app's exe, one of the files.
    pub main_exe: String,
}

pub struct Payload {
    pub manifest: Manifest,
    entries: Vec<(String, u64)>,
    zip: zip::ZipArchive<Cursor<Vec<u8>>>,
}

/// A file name that stays in the install folder: no folders, no `..`, nothing Windows would read as a path.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".." && !name.ends_with([' ', '.'])
}

impl Payload {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Payload, String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("The setup's files are damaged ({e}). Download the setup again."))?;
        let manifest: Manifest = {
            let f = zip.by_name(MANIFEST).map_err(|_| "The setup's files have no manifest. Download the setup again.".to_string())?;
            serde_json::from_reader(f).map_err(|e| format!("The setup's manifest is damaged ({e}). Download the setup again."))?
        };
        let entries: Vec<(String, u64)> = (0..zip.len())
            .filter_map(|i| zip.by_index_raw(i).ok().map(|f| (f.name().to_string(), f.size())))
            .filter(|(n, _)| n != MANIFEST)
            .collect();
        let p = Payload { manifest, entries, zip };
        let names = &p.entries;
        if !safe_name(&p.manifest.main_exe) || !names.iter().any(|(n, _)| *n == p.manifest.main_exe) || names.iter().any(|(n, _)| !safe_name(n)) {
            return Err("The setup's files are damaged. Download the setup again.".into());
        }
        Ok(p)
    }

    /// The exe's own payload: None for the uninstaller and for a setup exe with nothing appended.
    pub fn from_exe(exe: &Path) -> Result<Option<Payload>, String> {
        let io = |e: std::io::Error| format!("{}: {e}", exe.display());
        let mut f = std::fs::File::open(exe).map_err(io)?;
        let Some((start, len)) = locate(&mut f).map_err(io)? else { return Ok(None) };
        f.seek(SeekFrom::Start(start)).map_err(io)?;
        let mut bytes = vec![0u8; len as usize];
        f.read_exact(&mut bytes).map_err(io)?;
        Payload::from_bytes(bytes).map(Some)
    }

    /// The files to install (not the manifest) with their sizes.
    pub fn files(&self) -> &[(String, u64)] {
        &self.entries
    }

    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, Cursor<Vec<u8>>>, String> {
        self.zip.by_name(name).map_err(|e| format!("{name}: {e}"))
    }
}

/// Where the payload sits in `f`: (start, length), if the file ends with a trailer.
fn locate(f: &mut std::fs::File) -> std::io::Result<Option<(u64, u64)>> {
    let total = f.metadata()?.len();
    if total < TRAILER {
        return Ok(None);
    }
    f.seek(SeekFrom::Start(total - TRAILER))?;
    let mut t = [0u8; 16];
    f.read_exact(&mut t)?;
    let len = u64::from_le_bytes(t[8..].try_into().unwrap());
    if &t[..8] != MAGIC || len > total - TRAILER {
        return Ok(None);
    }
    Ok(Some((total - TRAILER - len, len)))
}

/// The exe's bytes without any payload: what the uninstaller is.
pub fn without_payload(exe: &Path) -> Result<Vec<u8>, String> {
    let io = |e: std::io::Error| format!("{}: {e}", exe.display());
    let mut f = std::fs::File::open(exe).map_err(io)?;
    let end = match locate(&mut f).map_err(io)? {
        Some((start, _)) => start,
        None => f.metadata().map_err(io)?.len(),
    };
    f.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut bytes = vec![0u8; end as usize];
    f.read_exact(&mut bytes).map_err(io)?;
    Ok(bytes)
}

/// The zip of `files` (read from disk, stored by file name) and a manifest.
pub fn zip_of(manifest: &Manifest, files: &[&Path]) -> Result<Vec<u8>, String> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Zstd).compression_level(Some(19));
    w.start_file(MANIFEST, opts).map_err(|e| e.to_string())?;
    w.write_all(&serde_json::to_vec_pretty(manifest).unwrap()).map_err(|e| e.to_string())?;
    for path in files {
        let name = path.file_name().and_then(|n| n.to_str()).filter(|n| safe_name(n)).ok_or_else(|| format!("{}: not a usable file name", path.display()))?;
        w.start_file(name, opts).map_err(|e| e.to_string())?;
        w.write_all(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| e.to_string())?;
    }
    Ok(w.finish().map_err(|e| e.to_string())?.into_inner())
}

/// `base` (a setup exe with no payload) followed by the payload and its trailer.
pub fn append(base: &[u8], zip: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(base.len() + zip.len() + 16);
    out.extend_from_slice(base);
    out.extend_from_slice(zip);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(zip.len() as u64).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nitpicky-setup-payload-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_payload_round_trips_through_an_exe_and_the_uninstaller_is_what_is_left() {
        let d = scratch("rt");
        let (a, b) = (d.join("app.exe"), d.join("NOTICE.txt"));
        std::fs::write(&a, vec![7u8; 5000]).unwrap();
        std::fs::write(&b, "notice").unwrap();
        let m = Manifest { version: "1.2.3".into(), main_exe: "app.exe".into() };
        let base = b"MZ pretend setup exe".to_vec();
        let exe = d.join("setup.exe");
        std::fs::write(&exe, append(&base, &zip_of(&m, &[&a, &b]).unwrap())).unwrap();

        let mut p = Payload::from_exe(&exe).unwrap().expect("payload");
        assert_eq!(p.manifest, m);
        assert_eq!(p.files(), &[("app.exe".to_string(), 5000), ("NOTICE.txt".to_string(), 6)][..]);
        let mut got = String::new();
        p.open("NOTICE.txt").unwrap().read_to_string(&mut got).unwrap();
        assert_eq!(got, "notice");
        assert_eq!(without_payload(&exe).unwrap(), base);

        // The uninstaller (the bytes left) has no payload.
        let un = d.join("uninstall.exe");
        std::fs::write(&un, without_payload(&exe).unwrap()).unwrap();
        assert!(Payload::from_exe(&un).unwrap().is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_damaged_or_unsafe_payload_is_refused() {
        let d = scratch("bad");
        let m = Manifest { version: "1".into(), main_exe: "app.exe".into() };
        // The manifest names a file that isn't there.
        let f = d.join("other.txt");
        std::fs::write(&f, "x").unwrap();
        assert!(Payload::from_bytes(zip_of(&m, &[&f]).unwrap()).is_err());
        // Not a zip.
        assert!(Payload::from_bytes(b"nope".to_vec()).is_err());
        // A trailer that claims more than the file holds.
        let exe = d.join("x.exe");
        let mut bytes = b"abc".to_vec();
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&999u64.to_le_bytes());
        std::fs::write(&exe, bytes).unwrap();
        assert!(Payload::from_exe(&exe).unwrap().is_none());
        for bad in ["", ".", "..", "a/b", "a\\b", "c:x", "x."] {
            assert!(!safe_name(bad), "{bad}");
        }
        assert!(safe_name("nitpicky-app.exe"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
