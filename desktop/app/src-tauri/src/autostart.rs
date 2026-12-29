//! "Start with Windows": Windows' own list of programs started at sign-in, `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. The setup
//! window writes the value "Nitpicky" there when "Start Nitpicky with Windows" is ticked (desktop/setup, install.rs: the quoted path of the
//! installed exe, a string value) and removes it when it isn't; the popup's Settings does the same later. The key and the value's name are
//! parameters so a test never touches the real entry.

use std::path::Path;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "Nitpicky";

/// Where Task Manager's Startup tab keeps its on/off flag for the entries of `key` (a test's key gets a sub-key of its own).
pub fn approved_key(key: &str) -> String {
    if key == RUN_KEY {
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run".into()
    } else {
        format!(r"{key}\StartupApproved")
    }
}

/// Whether the value `name` is in `key` and Task Manager hasn't disabled it (a flag whose first byte is odd, 3, means disabled).
pub fn is_on(key: &str, name: &str) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let there = hkcu.open_subkey_with_flags(key, KEY_READ).is_ok_and(|k| k.get_value::<String, _>(name).is_ok());
    let disabled = hkcu
        .open_subkey_with_flags(approved_key(key), KEY_READ)
        .and_then(|k| k.get_raw_value(name))
        .is_ok_and(|v| v.bytes.first().is_some_and(|b| b & 1 == 1));
    there && !disabled
}

/// The value as the setup writes it: the exe's path in quotes, and that Windows started it (no popup then, setup.rs).
pub fn command(exe: &Path) -> String {
    format!("\"{}\" {}", exe.display(), crate::setup::AT_SIGN_IN)
}

/// An entry from before the flag gets it, so signing in stays quiet.
pub fn refresh(key: &str, name: &str, exe: &Path) {
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_READ | KEY_SET_VALUE) {
        if k.get_value::<String, _>(name).is_ok_and(|v| v == format!("\"{}\"", exe.display())) {
            let _ = k.set_value(name, &command(exe));
        }
    }
}

/// Adds (`on`) or removes the value `name` in `key`; removing one that isn't there is fine.
pub fn set(key: &str, name: &str, exe: &Path, on: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if on {
        let (k, _) = hkcu.create_subkey(key).map_err(|e| format!("Couldn't turn on Start with Windows: {e}"))?;
        k.set_value(name, &command(exe)).map_err(|e| format!("Couldn't turn on Start with Windows: {e}"))?;
        // Task Manager's "disabled" flag would keep it off whatever Run says.
        if let Ok(a) = hkcu.open_subkey_with_flags(approved_key(key), KEY_SET_VALUE) {
            let _ = a.delete_value(name);
        }
        return Ok(());
    }
    match hkcu.open_subkey_with_flags(key, KEY_SET_VALUE) {
        Ok(k) => match k.delete_value(name) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("Couldn't turn off Start with Windows: {e}")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Couldn't turn off Start with Windows: {e}")),
    }
}

#[tauri::command(async)]
pub fn get_autostart() -> bool {
    is_on(RUN_KEY, VALUE_NAME)
}

/// The popup's toggle: the answer is what the registry holds now.
#[tauri::command(async)]
pub fn set_autostart(on: bool) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't find Nitpicky's own file: {e}"))?;
    set(RUN_KEY, VALUE_NAME, &exe, on)?;
    Ok(get_autostart())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A key and value of this test's own (never the real Run\Nitpicky), removed afterwards.
    struct Test(String);
    impl Test {
        fn new(id: &str) -> Test {
            Test(format!(r"Software\NitpickyTest\autostart-{id}-{}\Run", std::process::id()))
        }
    }
    impl Drop for Test {
        fn drop(&mut self) {
            let root = self.0.strip_suffix(r"\Run").unwrap();
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(root);
        }
    }

    #[test]
    fn the_value_is_the_quoted_exe_as_the_setup_writes_it() {
        assert_eq!(command(Path::new(r"C:\Users\x\AppData\Local\Nitpicky\nitpicky-app.exe")), r#""C:\Users\x\AppData\Local\Nitpicky\nitpicky-app.exe" --at-sign-in"#);
    }

    #[test]
    fn an_older_entry_gets_the_flag_and_nothing_else_is_touched() {
        let t = Test::new("refresh");
        let (name, exe) = ("NitpickyTest-popup", PathBuf::from(r"C:\x\nitpicky-app.exe"));
        let read = || RegKey::predef(HKEY_CURRENT_USER).open_subkey(&t.0).and_then(|k| k.get_value::<String, _>(name)).ok();
        refresh(&t.0, name, &exe);
        assert_eq!(read(), None, "off stays off");
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&t.0).unwrap();
        k.set_value(name, &r#""C:\other\nitpicky-app.exe""#).unwrap();
        refresh(&t.0, name, &exe);
        assert_eq!(read().unwrap(), r#""C:\other\nitpicky-app.exe""#, "another copy's entry");
        k.set_value(name, &r#""C:\x\nitpicky-app.exe""#).unwrap();
        refresh(&t.0, name, &exe);
        assert_eq!(read().unwrap(), command(&exe));
    }

    #[test]
    fn it_adds_and_removes_the_value_and_reads_it_back() {
        let t = Test::new("round-trip");
        let name = "NitpickyTest-popup";
        let exe = PathBuf::from(r"C:\Program Files\Nitpicky\nitpicky-app.exe");
        assert!(!is_on(&t.0, name), "nothing there yet");
        set(&t.0, name, &exe, true).unwrap();
        assert!(is_on(&t.0, name));
        let held: String = RegKey::predef(HKEY_CURRENT_USER).open_subkey(&t.0).unwrap().get_value(name).unwrap();
        assert_eq!(held, command(&exe));
        // Twice is once.
        set(&t.0, name, &exe, true).unwrap();
        set(&t.0, name, &exe, false).unwrap();
        assert!(!is_on(&t.0, name));
        // Removing what isn't there, and from a key that isn't there, is fine.
        set(&t.0, name, &exe, false).unwrap();
        set(r"Software\NitpickyTest\autostart-none\Run", name, &exe, false).unwrap();
    }

    #[test]
    fn another_programs_value_in_the_same_key_stays() {
        let t = Test::new("neighbours");
        let exe = PathBuf::from(r"C:\x\nitpicky-app.exe");
        set(&t.0, "Other", &exe, true).unwrap();
        set(&t.0, "NitpickyTest-popup", &exe, true).unwrap();
        set(&t.0, "NitpickyTest-popup", &exe, false).unwrap();
        assert!(is_on(&t.0, "Other"));
    }

    /// What Task Manager's Startup tab writes: first byte 3 (odd) = disabled, 2 = enabled, then a timestamp.
    fn approved(t: &Test, name: &str, first: u8) {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(approved_key(&t.0)).unwrap();
        let mut bytes = vec![first, 0, 0, 0];
        bytes.extend([0u8; 8]);
        k.set_raw_value(name, &winreg::RegValue { bytes: bytes.into(), vtype: winreg::enums::REG_BINARY }).unwrap();
    }

    #[test]
    fn a_value_task_manager_disabled_is_off_and_turning_it_on_clears_that() {
        let t = Test::new("approved");
        let name = "NitpickyTest-popup";
        let exe = PathBuf::from(r"C:\x\nitpicky-app.exe");
        set(&t.0, name, &exe, true).unwrap();
        approved(&t, name, 3);
        assert!(!is_on(&t.0, name), "disabled in Task Manager");
        set(&t.0, name, &exe, true).unwrap();
        assert!(is_on(&t.0, name), "turning on clears the flag");
        approved(&t, name, 2);
        assert!(is_on(&t.0, name), "2 means enabled");
        approved(&t, name, 3);
        set(&t.0, name, &exe, false).unwrap();
        set(&t.0, name, &exe, true).unwrap();
        assert!(is_on(&t.0, name));
    }

    #[test]
    fn the_real_flag_lives_where_task_manager_writes_it() {
        assert_eq!(approved_key(RUN_KEY), r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    }
}
