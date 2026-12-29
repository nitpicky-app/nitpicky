//! Install, update and uninstall, as steps that can be undone. Every change goes through a `Journal`, so a
//! cancel or a failure puts back what was there (old files come back from `.setup-old` copies, registry values from what they were).

use crate::dirs::compare_versions;
use crate::payload::Payload;
use crate::product::{Product, LEGACY_FILES, UNINSTALLER};
use crate::{process, shortcut};
use std::cmp::Ordering;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::types::ToRegValue;
use winreg::{RegKey, RegValue};

pub struct Options {
    pub dir: PathBuf,
    pub startup: bool,
    pub desktop_shortcut: bool,
}

/// What the steps tell the page, and what the page tells them.
pub trait Ctl {
    fn progress(&self, percent: u8, text: &str);
    fn cancelled(&self) -> bool;
}

#[derive(Debug, PartialEq)]
pub enum Stop {
    Cancelled,
    Failed(String),
}
impl From<String> for Stop {
    fn from(s: String) -> Stop {
        Stop::Failed(s)
    }
}

// ---------------------------------------------------------------------------------------------------------------- what is there

#[derive(Debug, PartialEq)]
pub struct Existing {
    pub dir: PathBuf,
    pub version: Option<String>,
    /// The Run entry and the desktop shortcut are there now (an update keeps what the writer chose).
    pub startup: bool,
    pub desktop: bool,
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Fresh,
    Update,
    Reinstall,
    /// A newer copy is installed; setup still puts this one over it, after saying so.
    Downgrade,
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn unquote(s: String) -> String {
    s.trim().trim_matches('"').to_string()
}

/// The copy installed now, from the Uninstall key (what installer.nsi and this setup both write) or the product key. None when neither
/// names a folder that exists.
pub fn detect(p: &Product) -> Option<Existing> {
    let un = hkcu().open_subkey(&p.uninstall_key).ok();
    let version = un.as_ref().and_then(|k| k.get_value::<String, _>("DisplayVersion").ok()).filter(|v| !v.is_empty());
    let dir = un
        .as_ref()
        .and_then(|k| k.get_value::<String, _>("InstallLocation").ok())
        .or_else(|| hkcu().open_subkey(&p.product_key).ok().and_then(|k| k.get_value::<String, _>("").ok()))
        .map(unquote)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|d| d.is_dir())?;
    let startup = hkcu().open_subkey(&p.run_key).is_ok_and(|k| k.get_value::<String, _>(&p.name).is_ok());
    let main = un.as_ref().and_then(|k| k.get_value::<String, _>("MainBinaryName").ok()).unwrap_or_else(|| p.exe.clone());
    let desktop = shortcut::points_at(&p.desktop_link(), &dir.join(main));
    Some(Existing { dir, version, startup, desktop })
}

pub fn kind(existing: Option<&Existing>, new_version: &str) -> Kind {
    match existing {
        None => Kind::Fresh,
        Some(e) => match e.version.as_deref().map(|v| compare_versions(new_version, v)) {
            Some(Ordering::Equal) => Kind::Reinstall,
            Some(Ordering::Less) => Kind::Downgrade,
            _ => Kind::Update,
        },
    }
}

// ---------------------------------------------------------------------------------------------------------------- the journal

enum Undo {
    /// Created by setup: remove it.
    RemoveFile(PathBuf),
    /// Replaced or removed by setup: put the old one back.
    Restore { path: PathBuf, backup: PathBuf },
    RemoveDir(PathBuf),
    /// A registry key setup created (and so everything under it).
    RemoveKey(String),
    /// A registry value setup changed or removed.
    SetBack { key: String, name: String, was: Option<RegValue> },
}

#[derive(Default)]
pub struct Journal {
    undo: Vec<Undo>,
    backups: Vec<PathBuf>,
}

fn backup_name(path: &Path) -> PathBuf {
    let mut n = path.as_os_str().to_owned();
    n.push(".setup-old");
    PathBuf::from(n)
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

impl Journal {
    /// `dir` and the folders above it that don't exist yet.
    pub fn make_dirs(&mut self, dir: &Path) -> Result<(), String> {
        let mut missing: Vec<&Path> = dir.ancestors().take_while(|a| !a.exists() && a.parent().is_some()).collect();
        missing.reverse();
        for d in missing {
            std::fs::create_dir(d).map_err(|e| io(d, e))?;
            self.undo.push(Undo::RemoveDir(d.to_path_buf()));
        }
        Ok(())
    }

    /// Makes `path` free to write: an old file moves to its backup name (it comes back on a rollback and goes at the end).
    pub fn begin_write(&mut self, path: &Path) -> Result<(), String> {
        if path.exists() {
            self.set_aside(path)
        } else {
            self.undo.push(Undo::RemoveFile(path.to_path_buf()));
            Ok(())
        }
    }

    fn set_aside(&mut self, path: &Path) -> Result<(), String> {
        let backup = backup_name(path);
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(path, &backup).map_err(|e| format!("{}: {e}. Is Nitpicky still running?", path.display()))?;
        self.backups.push(backup.clone());
        self.undo.push(Undo::Restore { path: path.to_path_buf(), backup });
        // The file about to be written is new: undo removes it before the old one comes back.
        self.undo.push(Undo::RemoveFile(path.to_path_buf()));
        Ok(())
    }

    /// Deletes `path` (kept as a backup until the end, so a rollback can bring it back).
    pub fn remove(&mut self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Ok(());
        }
        let backup = backup_name(path);
        let _ = std::fs::remove_file(&backup);
        std::fs::rename(path, &backup).map_err(|e| io(path, e))?;
        self.backups.push(backup.clone());
        self.undo.push(Undo::Restore { path: path.to_path_buf(), backup });
        Ok(())
    }

    fn first_missing(path: &str) -> Option<String> {
        let mut at = String::new();
        for part in path.split('\\') {
            if !at.is_empty() {
                at.push('\\');
            }
            at.push_str(part);
            if hkcu().open_subkey(&at).is_err() {
                return Some(at);
            }
        }
        None
    }

    pub fn reg_set<T: ToRegValue>(&mut self, key: &str, name: &str, value: &T) -> Result<(), String> {
        let top = Self::first_missing(key);
        if let Some(top) = &top {
            if !self.undo.iter().any(|u| matches!(u, Undo::RemoveKey(k) if k == top)) {
                self.undo.push(Undo::RemoveKey(top.clone()));
            }
        }
        let (k, _) = hkcu().create_subkey(key).map_err(|e| format!("{key}: {e}"))?;
        if top.is_none() {
            self.undo.push(Undo::SetBack { key: key.into(), name: name.into(), was: k.get_raw_value(name).ok() });
        }
        k.set_value(name, value).map_err(|e| format!("{key}: {e}"))
    }

    pub fn reg_delete_value(&mut self, key: &str, name: &str) -> Result<(), String> {
        let Ok(k) = hkcu().open_subkey_with_flags(key, winreg::enums::KEY_ALL_ACCESS) else { return Ok(()) };
        let Ok(was) = k.get_raw_value(name) else { return Ok(()) };
        self.undo.push(Undo::SetBack { key: key.into(), name: name.into(), was: Some(was) });
        k.delete_value(name).map_err(|e| format!("{key}: {e}"))
    }

    pub fn commit(self) {
        for b in self.backups {
            let _ = std::fs::remove_file(b);
        }
    }

    /// Puts everything back, newest first. A step that can't be undone is skipped (the rest still is).
    pub fn rollback(self) {
        for u in self.undo.into_iter().rev() {
            match u {
                Undo::RemoveFile(p) => {
                    let _ = std::fs::remove_file(p);
                }
                Undo::Restore { path, backup } => {
                    let _ = std::fs::remove_file(&path);
                    let _ = std::fs::rename(backup, path);
                }
                Undo::RemoveDir(d) => {
                    let _ = std::fs::remove_dir(d);
                }
                Undo::RemoveKey(k) => {
                    let _ = hkcu().delete_subkey_all(k);
                }
                Undo::SetBack { key, name, was } => {
                    if let Ok((k, _)) = hkcu().create_subkey(&key) {
                        let _ = match was {
                            Some(v) => k.set_raw_value(&name, &v),
                            None => k.delete_value(&name),
                        };
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- install

fn check(ctl: &dyn Ctl) -> Result<(), Stop> {
    if ctl.cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
}

fn quoted(p: &Path) -> String {
    format!("\"{}\"", p.display())
}

/// Installs (or updates, or reinstalls: the same steps) the payload's files into `o.dir`, with the shortcuts and registry entries
/// installer.nsi wrote. `uninstaller` is the setup exe without its payload. On a cancel or an error everything is put back.
pub fn install(p: &Product, payload: &mut Payload, uninstaller: &[u8], o: &Options, ctl: &dyn Ctl) -> Result<(), Stop> {
    let mut j = Journal::default();
    match steps(p, payload, uninstaller, o, ctl, &mut j) {
        Ok(()) => {
            j.commit();
            ctl.progress(100, "Done");
            Ok(())
        }
        Err(e) => {
            j.rollback();
            Err(e)
        }
    }
}

fn steps(p: &Product, payload: &mut Payload, uninstaller: &[u8], o: &Options, ctl: &dyn Ctl, j: &mut Journal) -> Result<(), Stop> {
    let dir = &o.dir;
    let exe_name = payload.manifest.main_exe.clone();
    let exe = dir.join(&exe_name);
    let version = payload.manifest.version.clone();
    let files: Vec<(String, u64)> = payload.files().to_vec();
    let total: u64 = files.iter().map(|f| f.1).sum::<u64>() + uninstaller.len() as u64;
    let pct = |done: u64| (done * 85 / total.max(1)) as u8;

    check(ctl)?;
    ctl.progress(0, "Preparing");
    j.make_dirs(dir)?;
    let old_exe = hkcu().open_subkey(&p.uninstall_key).ok().and_then(|k| k.get_value::<String, _>("MainBinaryName").ok());

    // The files.
    ctl.progress(1, "Copying files");
    let mut done = 0u64;
    for (name, _) in &files {
        check(ctl)?;
        let target = dir.join(name);
        j.begin_write(&target)?;
        let mut src = payload.open(name)?;
        let mut out = std::fs::File::create(&target).map_err(|e| io(&target, e))?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            check(ctl)?;
            let n = src.read(&mut buf).map_err(|e| io(&target, e))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| io(&target, e))?;
            done += n as u64;
            ctl.progress(pct(done), "Copying files");
        }
    }
    check(ctl)?;
    let un = dir.join(UNINSTALLER);
    j.begin_write(&un)?;
    std::fs::write(&un, uninstaller).map_err(|e| io(&un, e))?;
    // A copy under another name (an older build's) goes.
    if let Some(old) = old_exe.filter(|o| !o.eq_ignore_ascii_case(&exe_name) && crate::payload::safe_name(o)) {
        j.remove(&dir.join(old))?;
    }

    // The shortcuts: the Start menu's always, the desktop's if chosen (and an old one the writer unticked goes).
    check(ctl)?;
    ctl.progress(88, "Adding shortcuts");
    let (start, desk) = (p.start_menu_link(), p.desktop_link());
    j.begin_write(&start)?;
    shortcut::create(&start, &exe, &p.name)?;
    if o.desktop_shortcut {
        j.begin_write(&desk)?;
        shortcut::create(&desk, &exe, &p.name)?;
    } else if shortcut::points_at(&desk, &exe) {
        j.remove(&desk)?;
    }

    // Registry: the `nitpicky:` link, the install folder, Apps & features' entry, and the startup entry.
    check(ctl)?;
    ctl.progress(94, "Registering Nitpicky");
    let cmd = format!(r"{}\shell\open\command", p.link_key);
    j.reg_set(&p.link_key, "", &"URL:Nitpicky".to_string())?;
    j.reg_set(&p.link_key, "URL Protocol", &"".to_string())?;
    j.reg_set(&cmd, "", &format!("{} \"%1\"", quoted(&exe)))?;
    j.reg_set(&p.product_key, "", &dir.display().to_string())?;
    let k = &p.uninstall_key;
    j.reg_set(k, "MainBinaryName", &exe_name)?;
    j.reg_set(k, "DisplayName", &p.name)?;
    j.reg_set(k, "DisplayIcon", &quoted(&exe))?;
    j.reg_set(k, "DisplayVersion", &version)?;
    j.reg_set(k, "Publisher", &p.publisher)?;
    j.reg_set(k, "InstallLocation", &quoted(dir))?;
    j.reg_set(k, "UninstallString", &format!("{} --uninstall", quoted(&un)))?;
    j.reg_set(k, "NoModify", &1u32)?;
    j.reg_set(k, "NoRepair", &1u32)?;
    j.reg_set(k, "EstimatedSize", &((total / 1024) as u32))?;
    let mut list: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    list.push(UNINSTALLER);
    j.reg_set(k, "InstalledFiles", &list.join("|"))?;
    if o.startup {
        // The flag: Windows started it, so it stays in the tray (the app's setup.rs AT_SIGN_IN).
        j.reg_set(&p.run_key, &p.name, &format!("{} --at-sign-in", quoted(&exe)))?;
        // A Task Manager "disabled" flag would keep it off whatever Run says (the journal puts it back on a cancel).
        j.reg_delete_value(&p.approved_key(), &p.name)?;
    } else {
        j.reg_delete_value(&p.run_key, &p.name)?;
    }
    check(ctl)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------- uninstall

/// A folder that is safe to empty out: deep enough not to be a drive, a user folder or the like.
fn deletable(d: &Path) -> bool {
    d.is_absolute() && d.components().count() >= 4
}

/// Progress while file `i` (0-based) of `n` is removed: 25 to 60.
fn removal_percent(i: usize, n: usize) -> u8 {
    (25 + (i + 1) * 35 / n.max(1)).min(60) as u8
}

/// Deletes the pinned shortcuts (taskbar, Start menu) in `dirs` that point at `exe`, whatever they are named (as installer.nsi's
/// UnpinShortcut did); a pin to anything else stays. Returns what couldn't be removed.
pub fn unpin(dirs: &[PathBuf], exe: &Path) -> Vec<String> {
    let mut problems = vec![];
    for entry in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let lnk = entry.path();
        if lnk.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && shortcut::points_at(&lnk, exe) {
            if let Err(e) = std::fs::remove_file(&lnk) {
                problems.push(io(&lnk, e));
            }
        }
    }
    problems
}

/// Removes the app from `dir`: its files (only the ones setup wrote: never the folder's other contents), its shortcuts, startup entry
/// and registry entries; and, if `remove_data`, the product's settings and model folders. A step that fails is reported at the end
/// and the rest still go. The running app must be closed first (the caller does).
pub fn uninstall(p: &Product, dir: &Path, remove_data: bool, ctl: &dyn Ctl) -> Vec<String> {
    let mut problems = vec![];
    let un = hkcu().open_subkey(&p.uninstall_key).ok();
    let reg = |name: &str| un.as_ref().and_then(|k| k.get_value::<String, _>(name).ok());
    let exe_name = reg("MainBinaryName").filter(|n| crate::payload::safe_name(n)).unwrap_or_else(|| p.exe.clone());
    let exe = dir.join(&exe_name);
    let mut files: Vec<String> = match reg("InstalledFiles") {
        Some(list) => list.split('|').filter(|n| crate::payload::safe_name(n)).map(String::from).collect(),
        None => LEGACY_FILES.iter().map(|s| s.to_string()).collect(),
    };
    files.extend([exe_name.clone(), UNINSTALLER.to_string()]);
    files.sort();
    files.dedup();

    ctl.progress(5, "Removing shortcuts");
    for lnk in [p.start_menu_link(), p.desktop_link()] {
        if shortcut::points_at(&lnk, &exe) {
            if let Err(e) = std::fs::remove_file(&lnk) {
                problems.push(io(&lnk, e));
            }
        }
    }
    ctl.progress(25, "Removing files");
    for (i, name) in files.iter().enumerate() {
        let f = dir.join(name);
        match std::fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => problems.push(io(&f, e)),
            _ => {}
        }
        let _ = std::fs::remove_file(backup_name(&f));
        ctl.progress(removal_percent(i, files.len()), "Removing files");
    }
    problems.extend(unpin(&p.pin_dirs, &exe));
    // Only an empty folder goes: anything else in it was never ours.
    let _ = std::fs::remove_dir(dir);

    ctl.progress(65, "Removing registry entries");
    let h = hkcu();
    // The entry, and Task Manager's on/off flag for it (otherwise a later install would find the flag it left).
    for key in [p.run_key.clone(), p.approved_key()] {
        if let Ok(k) = h.open_subkey_with_flags(&key, winreg::enums::KEY_ALL_ACCESS) {
            let _ = k.delete_value(&p.name);
        }
    }
    let cmd = h.open_subkey(format!(r"{}\shell\open\command", p.link_key)).ok().and_then(|k| k.get_value::<String, _>("").ok()).unwrap_or_default();
    if cmd.to_lowercase().contains(&exe.display().to_string().to_lowercase()) {
        let _ = h.delete_subkey_all(&p.link_key);
    }
    let _ = h.delete_subkey_all(&p.product_key);
    // The product key's parent (`Software\Nitpicky`) goes too when nothing else is in it (installer.nsi: DeleteRegKey /ifempty).
    if let Some((parent, _)) = p.product_key.rsplit_once('\\') {
        let _ = h.delete_subkey(parent);
    }
    if let Err(e) = h.delete_subkey_all(&p.uninstall_key) {
        if e.kind() != std::io::ErrorKind::NotFound {
            problems.push(format!("{}: {e}", p.uninstall_key));
        }
    }

    if remove_data {
        ctl.progress(80, "Removing settings and models");
        for d in p.data_dirs.iter().filter(|d| d.exists()) {
            if !deletable(d) {
                problems.push(format!("{}: left alone, it is too close to a drive's root", d.display()));
            } else if let Err(e) = std::fs::remove_dir_all(d) {
                problems.push(io(d, e));
            }
        }
    }
    ctl.progress(100, "Done");
    problems
}

/// Whether the app is running from `dir` (setup asks to close it first).
pub fn app_running(p: &Product, dir: &Path, exe_name: &str) -> bool {
    let _ = p;
    !process::running(&dir.join(exe_name)).is_empty()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_progress_stays_in_range_for_any_number_of_files() {
        for n in [1usize, 7, 8, 9, 40, 300, 5000] {
            let all: Vec<u8> = (0..n).map(|i| removal_percent(i, n)).collect();
            assert!(all.windows(2).all(|w| w[0] <= w[1]), "{n}: never goes back");
            assert_eq!(*all.last().unwrap(), 60, "{n}");
            assert!(all[0] >= 25, "{n}");
        }
    }
}
