//! What setup installs, named once: the real Nitpicky, or (tests) a stand-in whose every file and registry entry sits under a test root,
//! so a test can never touch the writer's own install.

use std::path::{Path, PathBuf};

/// Windows' own list of started-at-sign-in programs (the value is named after the product), as the app's installer wrote and removed it.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const UNINSTALL_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// The licence the setup's link opens (the repository's LICENSE).
pub const LICENSE_URL: &str = "https://github.com/nitpicky-app/nitpicky/blob/main/LICENSE";
/// The file name the uninstaller has in the install folder.
pub const UNINSTALLER: &str = "uninstall.exe";
/// Files an older (NSIS) install put next to the exe, for an uninstall that has no list of its own.
pub const LEGACY_FILES: [&str; 1] = ["NOTICE-SCOWL.txt"];

#[derive(Clone, Debug)]
pub struct Product {
    /// Shown everywhere; the shortcuts' names, the Run value's name, the Uninstall key's name.
    pub name: String,
    pub publisher: String,
    /// The app's exe in the install folder.
    pub exe: String,
    pub uninstall_key: String,
    /// `Software\Nitpicky\Nitpicky`: its default value is the install folder (it is how a reinstall finds the old copy).
    pub product_key: String,
    pub run_key: String,
    /// The `nitpicky:` link the extension's Start button opens.
    pub link_key: String,
    pub default_dir: PathBuf,
    pub start_menu_dir: PathBuf,
    pub desktop_dir: PathBuf,
    /// Where pinned shortcuts (taskbar, Start menu) are kept; an uninstall removes the ones that point at the installed exe.
    pub pin_dirs: Vec<PathBuf>,
    /// Removed only when the writer ticks "remove my settings and models": settings, the model server's files and default model
    /// folders, and the window engine's own data.
    pub data_dirs: Vec<PathBuf>,
}

fn env_dir(name: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).unwrap_or_default()
}

impl Product {
    pub fn real() -> Product {
        let (local, roaming) = (env_dir("LOCALAPPDATA"), env_dir("APPDATA"));
        Product {
            name: "Nitpicky".into(),
            publisher: "Nitpicky".into(),
            exe: "nitpicky-app.exe".into(),
            uninstall_key: format!(r"{UNINSTALL_ROOT}\Nitpicky"),
            product_key: r"Software\Nitpicky\Nitpicky".into(),
            run_key: RUN_KEY.into(),
            link_key: r"Software\Classes\nitpicky".into(),
            default_dir: local.join("Nitpicky"),
            start_menu_dir: crate::shortcut::known_folder(crate::shortcut::Folder::Programs).unwrap_or_else(|| roaming.join(r"Microsoft\Windows\Start Menu\Programs")),
            desktop_dir: crate::shortcut::known_folder(crate::shortcut::Folder::Desktop).unwrap_or_else(|| env_dir("USERPROFILE").join("Desktop")),
            pin_dirs: ["TaskBar", "StartMenu"].iter().map(|d| roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned").join(d)).collect(),
            // settings.rs: %APPDATA%\nitpicky\settings.json and %LOCALAPPDATA%\nitpicky (the default grammar and model folders, the
            // server's files, the voice); the bundle identifier's folders are the window engine's (WebView2) data.
            data_dirs: vec![roaming.join("nitpicky"), local.join("nitpicky"), roaming.join("org.nitpicky.desktop"), local.join("org.nitpicky.desktop")],
        }
    }

    /// A stand-in under `root` (tests): its own name, keys and folders, and no link or Run entry shared with a real install.
    pub fn under(root: &Path, id: &str) -> Product {
        let key = format!(r"Software\NitpickyTest\{id}");
        Product {
            name: format!("NitpickyTest-{id}"),
            publisher: "Nitpicky test".into(),
            exe: "nitpicky-test-app.exe".into(),
            uninstall_key: format!(r"{key}\Uninstall"),
            product_key: format!(r"{key}\Product"),
            run_key: format!(r"{key}\Run"),
            link_key: format!(r"{key}\Classes\nitpicky-test"),
            default_dir: root.join("install"),
            start_menu_dir: root.join("start-menu"),
            desktop_dir: root.join("desktop"),
            pin_dirs: vec![root.join("pinned").join("TaskBar"), root.join("pinned").join("StartMenu")],
            data_dirs: vec![root.join("appdata"), root.join("localappdata")],
        }
    }

    /// The registry root a test product's keys sit under (to remove them all afterwards).
    pub fn test_root_key(&self) -> Option<String> {
        self.run_key.strip_suffix(r"\Run").filter(|k| k.starts_with(r"Software\NitpickyTest\")).map(String::from)
    }

    /// Where Task Manager's Startup tab keeps the on/off flag of this product's Run value (a test product's sits under its own key).
    pub fn approved_key(&self) -> String {
        if self.run_key == RUN_KEY {
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run".into()
        } else {
            format!(r"{}\StartupApproved", self.run_key)
        }
    }

    pub fn start_menu_link(&self) -> PathBuf {
        self.start_menu_dir.join(format!("{}.lnk", self.name))
    }
    pub fn desktop_link(&self) -> PathBuf {
        self.desktop_dir.join(format!("{}.lnk", self.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_product_is_the_one_the_old_installer_wrote() {
        let p = Product::real();
        // The same names as installer.nsi, so an update finds the old copy and its entries.
        assert_eq!(p.uninstall_key, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Nitpicky");
        assert_eq!(p.product_key, r"Software\Nitpicky\Nitpicky");
        assert_eq!(p.run_key, r"Software\Microsoft\Windows\CurrentVersion\Run");
        assert_eq!(p.link_key, r"Software\Classes\nitpicky");
        assert_eq!(p.exe, "nitpicky-app.exe");
        assert!(p.default_dir.ends_with("Nitpicky"));
        assert_eq!(p.data_dirs.len(), 4);
    }

    #[test]
    fn a_test_product_shares_nothing_with_the_real_one() {
        let root = Path::new(r"C:\t\x");
        let (t, r) = (Product::under(root, "a1"), Product::real());
        assert_ne!(t.name, r.name);
        for (a, b) in [(&t.uninstall_key, &r.uninstall_key), (&t.product_key, &r.product_key), (&t.run_key, &r.run_key), (&t.link_key, &r.link_key)] {
            assert_ne!(a, b);
            assert!(a.starts_with(r"Software\NitpickyTest\"), "{a}");
        }
        assert!(t.default_dir.starts_with(root) && t.start_menu_dir.starts_with(root) && t.desktop_dir.starts_with(root));
        assert!(t.data_dirs.iter().all(|d| d.starts_with(root)));
        assert_eq!(t.test_root_key().as_deref(), Some(r"Software\NitpickyTest\a1"));
        assert_eq!(r.test_root_key(), None);
    }
}
