//! Windows shortcuts (.lnk) through the shell's own IShellLink, and the known folders they live in.

use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};

pub enum Folder {
    Programs,
    Desktop,
}

/// The current user's Start menu "Programs" or Desktop folder (the desktop may be redirected, to OneDrive for one).
pub fn known_folder(which: Folder) -> Option<PathBuf> {
    let id = match which {
        Folder::Programs => &FOLDERID_Programs,
        Folder::Desktop => &FOLDERID_Desktop,
    };
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Runs `f` with COM up on this thread (the shell's link object needs it).
fn com<T>(f: impl FnOnce() -> windows::core::Result<T>) -> Result<T, String> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = f();
        if init.is_ok() {
            CoUninitialize();
        }
        r.map_err(|e| e.message())
    }
}

/// Writes `lnk` (its folder is made), pointing at `target`, started in `target`'s folder, with the target's own icon.
pub fn create(lnk: &Path, target: &Path, description: &str) -> Result<(), String> {
    if let Some(dir) = lnk.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    com(|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.SetDescription(&HSTRING::from(description))?;
        link.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(lnk.as_os_str()), true)
    })
    .map_err(|e| format!("The shortcut {} couldn't be made: {e}", lnk.display()))
}

/// What `lnk` points at (None if it isn't a readable shortcut).
pub fn target_of(lnk: &Path) -> Option<PathBuf> {
    if !lnk.is_file() {
        return None;
    }
    com(|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file = link.cast::<IPersistFile>()?;
        file.Load(&HSTRING::from(lnk.as_os_str()), STGM_READ)?;
        let mut buf = [0u16; 520];
        let mut find = WIN32_FIND_DATAW::default();
        link.GetPath(&mut buf, &mut find, 0)?;
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
    })
    .ok()
    .filter(|p| !p.as_os_str().is_empty())
}

/// Whether `lnk` points at `exe` (the same file, whatever the letter case).
pub fn points_at(lnk: &Path, exe: &Path) -> bool {
    target_of(lnk).is_some_and(|t| t.to_string_lossy().eq_ignore_ascii_case(&exe.to_string_lossy()))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_points_where_it_was_made_to() {
        let dir = std::env::temp_dir().join(format!("nitpicky-setup-lnk-{}", std::process::id()));
        let lnk = dir.join("sub").join("T.lnk");
        let target = Path::new(r"C:\Windows\System32\notepad.exe");
        create(&lnk, target, "test").unwrap();
        assert!(lnk.is_file());
        assert_eq!(target_of(&lnk), Some(target.to_path_buf()));
        assert!(points_at(&lnk, Path::new(r"c:\windows\system32\NOTEPAD.exe")));
        assert!(!points_at(&lnk, Path::new(r"C:\Windows\System32\calc.exe")));
        assert_eq!(target_of(&dir.join("none.lnk")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_known_folders_exist() {
        assert!(known_folder(Folder::Programs).is_some_and(|p| p.is_dir()));
        assert!(known_folder(Folder::Desktop).is_some());
    }
}
