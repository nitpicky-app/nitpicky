//! Real installs and uninstalls on this machine, into a temp folder and under a TEST product (Product::under): its folders, shortcuts and
//! registry keys all sit under a test root, so the writer's own Nitpicky (its folder, its Uninstall key, its `nitpicky:` link, its Run
//! entry) is never read or written. Each test removes its folder and its `Software\NitpickyTest\<id>` keys, also when it fails.

use nitpicky_setup::install::{self, Ctl, Kind, Options, Stop};
use nitpicky_setup::payload::{zip_of, Manifest, Payload};
use nitpicky_setup::product::Product;
use nitpicky_setup::shortcut;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Mutex;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

static N: AtomicUsize = AtomicUsize::new(0);

struct Lab {
    root: PathBuf,
    p: Product,
}

impl Lab {
    fn new() -> Lab {
        let id = format!("t{}-{}", std::process::id(), N.fetch_add(1, SeqCst));
        let root = std::env::temp_dir().join(format!("nitpicky-setup-lab-{id}"));
        std::fs::create_dir_all(&root).unwrap();
        let p = Product::under(&root, &id);
        Lab { root, p }
    }

    /// A payload: a stand-in app (`size` bytes of `fill`) and a notice file.
    fn payload(&self, version: &str, fill: u8, size: usize) -> Payload {
        let src = self.root.join(format!("src-{version}"));
        std::fs::create_dir_all(&src).unwrap();
        let (exe, notice) = (src.join(&self.p.exe), src.join("NOTICE.txt"));
        std::fs::write(&exe, vec![fill; size]).unwrap();
        std::fs::write(&notice, format!("notice {version}")).unwrap();
        let m = Manifest { version: version.into(), main_exe: self.p.exe.clone() };
        Payload::from_bytes(zip_of(&m, &[&exe, &notice]).unwrap()).unwrap()
    }

    fn opts(&self, startup: bool, desktop: bool) -> Options {
        Options { dir: self.p.default_dir.clone(), startup, desktop_shortcut: desktop }
    }

    fn reg(&self, key: &str) -> Option<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).ok()
    }
    fn reg_str(&self, key: &str, name: &str) -> Option<String> {
        self.reg(key)?.get_value::<String, _>(name).ok()
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if let Some(k) = self.p.test_root_key() {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(k);
            // The shared parent goes once empty (a parallel test's key keeps it, and that test removes it).
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey(r"Software\NitpickyTest");
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Records what setup says; cancels after `cancel_after` progress reports.
struct Probe {
    reports: Mutex<Vec<(u8, String)>>,
    cancel_after: Option<usize>,
}
impl Probe {
    fn new() -> Probe {
        Probe { reports: Mutex::new(vec![]), cancel_after: None }
    }
    fn cancelling_after(n: usize) -> Probe {
        Probe { reports: Mutex::new(vec![]), cancel_after: Some(n) }
    }
}
impl Ctl for Probe {
    fn progress(&self, percent: u8, text: &str) {
        self.reports.lock().unwrap().push((percent, text.into()));
    }
    fn cancelled(&self) -> bool {
        self.cancel_after.is_some_and(|n| self.reports.lock().unwrap().len() >= n)
    }
}

fn listing(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    v.sort();
    v
}

const UNINSTALLER_BYTES: &[u8] = b"MZ pretend uninstaller";

#[test]
fn a_fresh_install_writes_everything_the_old_installer_did() {
    let lab = Lab::new();
    let p = &lab.p;
    assert_eq!(install::detect(p), None);
    assert_eq!(install::kind(None, "0.1.0"), Kind::Fresh);
    let mut payload = lab.payload("0.1.0", 7, 1_500_000);
    let probe = Probe::new();
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(true, true), &probe).unwrap();

    // Files: the app, its notice and the uninstaller; no leftovers.
    let dir = &p.default_dir;
    assert_eq!(listing(dir), vec!["NOTICE.txt", "nitpicky-test-app.exe", "uninstall.exe"]);
    assert_eq!(std::fs::metadata(dir.join(&p.exe)).unwrap().len(), 1_500_000);
    assert_eq!(std::fs::read(dir.join("uninstall.exe")).unwrap(), UNINSTALLER_BYTES);

    // Progress went from the start to 100 and never backwards.
    let r = probe.reports.lock().unwrap();
    assert!(r.len() > 5 && r.last().unwrap().0 == 100);
    assert!(r.windows(2).all(|w| w[0].0 <= w[1].0), "{:?}", r.iter().map(|x| x.0).collect::<Vec<_>>());

    // Shortcuts: the Start menu's and the desktop's point at the app.
    let exe = dir.join(&p.exe);
    assert!(shortcut::points_at(&p.start_menu_link(), &exe));
    assert!(shortcut::points_at(&p.desktop_link(), &exe));

    // Apps & features' entry: icon, version, publisher, the uninstall command, location.
    let k = &p.uninstall_key;
    assert_eq!(lab.reg_str(k, "DisplayName").as_deref(), Some(p.name.as_str()));
    assert_eq!(lab.reg_str(k, "DisplayVersion").as_deref(), Some("0.1.0"));
    assert_eq!(lab.reg_str(k, "Publisher").as_deref(), Some("Nitpicky test"));
    assert_eq!(lab.reg_str(k, "DisplayIcon"), Some(format!("\"{}\"", exe.display())));
    assert_eq!(lab.reg_str(k, "InstallLocation"), Some(format!("\"{}\"", dir.display())));
    assert_eq!(lab.reg_str(k, "UninstallString"), Some(format!("\"{}\" --uninstall", dir.join("uninstall.exe").display())));
    assert_eq!(lab.reg_str(k, "MainBinaryName").as_deref(), Some("nitpicky-test-app.exe"));
    assert_eq!(lab.reg(k).unwrap().get_value::<u32, _>("NoModify").unwrap(), 1);
    assert_eq!(lab.reg(k).unwrap().get_value::<u32, _>("NoRepair").unwrap(), 1);
    assert!(lab.reg(k).unwrap().get_value::<u32, _>("EstimatedSize").unwrap() > 1000);
    // The install folder is remembered, the `nitpicky:` link starts the app, the startup entry is the app's quoted path.
    assert_eq!(lab.reg_str(&p.product_key, "").as_deref(), Some(dir.to_str().unwrap()));
    assert_eq!(lab.reg_str(&p.link_key, "").as_deref(), Some("URL:Nitpicky"));
    assert_eq!(lab.reg_str(&p.link_key, "URL Protocol").as_deref(), Some(""));
    assert_eq!(lab.reg_str(&format!(r"{}\shell\open\command", p.link_key), ""), Some(format!("\"{}\" \"%1\"", exe.display())));
    assert_eq!(lab.reg_str(&p.run_key, &p.name), Some(format!("\"{}\" --at-sign-in", exe.display())));

    // And it is found as installed.
    let found = install::detect(p).unwrap();
    assert_eq!((found.dir.as_path(), found.version.as_deref(), found.startup, found.desktop), (dir.as_path(), Some("0.1.0"), true, true));
    assert_eq!(install::kind(Some(&found), "0.1.0"), Kind::Reinstall);
    assert_eq!(install::kind(Some(&found), "0.2.0"), Kind::Update);
    assert_eq!(install::kind(Some(&found), "0.0.9"), Kind::Downgrade);
}

#[test]
fn an_install_with_both_boxes_unticked_adds_no_startup_entry_and_no_desktop_shortcut() {
    let lab = Lab::new();
    let mut payload = lab.payload("0.1.0", 1, 1000);
    install::install(&lab.p, &mut payload, UNINSTALLER_BYTES, &lab.opts(false, false), &Probe::new()).unwrap();
    assert!(lab.reg(&lab.p.run_key).is_none() || lab.reg_str(&lab.p.run_key, &lab.p.name).is_none());
    assert!(!lab.p.desktop_link().exists());
    assert!(lab.p.start_menu_link().is_file());
    let found = install::detect(&lab.p).unwrap();
    assert!(!found.startup && !found.desktop);
}

#[test]
fn an_update_replaces_the_files_keeps_the_writers_data_and_follows_the_boxes() {
    let lab = Lab::new();
    let p = &lab.p;
    install::install(p, &mut lab.payload("0.1.0", 1, 2000), UNINSTALLER_BYTES, &lab.opts(true, true), &Probe::new()).unwrap();
    // The writer's own files: settings and a model folder, and a file of theirs in the install folder.
    std::fs::create_dir_all(&p.data_dirs[0]).unwrap();
    std::fs::write(p.data_dirs[0].join("settings.json"), "{}").unwrap();
    std::fs::write(p.default_dir.join("mine.txt"), "mine").unwrap();

    let found = install::detect(p).unwrap();
    assert_eq!(install::kind(Some(&found), "0.2.0"), Kind::Update);
    install::install(p, &mut lab.payload("0.2.0", 2, 3000), UNINSTALLER_BYTES, &lab.opts(false, false), &Probe::new()).unwrap();

    assert_eq!(std::fs::read(p.default_dir.join(&p.exe)).unwrap(), vec![2u8; 3000]);
    assert_eq!(std::fs::read_to_string(p.default_dir.join("NOTICE.txt")).unwrap(), "notice 0.2.0");
    assert_eq!(listing(&p.default_dir), vec!["NOTICE.txt", "mine.txt", "nitpicky-test-app.exe", "uninstall.exe"], "no .setup-old copies left");
    assert_eq!(std::fs::read_to_string(p.data_dirs[0].join("settings.json")).unwrap(), "{}");
    assert_eq!(lab.reg_str(&p.uninstall_key, "DisplayVersion").as_deref(), Some("0.2.0"));
    // Unticked on the update page: the startup entry and the desktop shortcut go, the Start menu's stays.
    assert!(lab.reg_str(&p.run_key, &p.name).is_none());
    assert!(!p.desktop_link().exists());
    assert!(p.start_menu_link().is_file());
}

#[test]
fn cancelling_a_fresh_install_halfway_leaves_nothing_behind() {
    let lab = Lab::new();
    let p = &lab.p;
    // Not even the folder's parent existed.
    let mut o = lab.opts(true, true);
    o.dir = lab.root.join("a").join("b").join("Nitpicky");
    let probe = Probe::cancelling_after(4);
    let r = install::install(p, &mut lab.payload("0.1.0", 9, 3_000_000), UNINSTALLER_BYTES, &o, &probe);
    assert_eq!(r, Err(Stop::Cancelled));
    assert!(!lab.root.join("a").exists(), "the folders setup made are gone");
    assert!(lab.reg(&p.uninstall_key).is_none() && lab.reg(&p.product_key).is_none() && lab.reg(&p.link_key).is_none());
    assert!(lab.reg_str(&p.run_key, &p.name).is_none());
    assert!(!p.start_menu_link().exists() && !p.desktop_link().exists());
}

#[test]
fn cancelling_after_the_shortcuts_and_registry_are_written_still_puts_it_all_back() {
    let lab = Lab::new();
    let p = &lab.p;
    // The last step before the end: cancel on the final check, with everything written.
    let probe = Probe::cancelling_after(1000);
    struct LateCancel<'a>(&'a Probe, &'a std::sync::atomic::AtomicBool);
    impl Ctl for LateCancel<'_> {
        fn progress(&self, percent: u8, text: &str) {
            if percent >= 94 {
                self.1.store(true, SeqCst);
            }
            self.0.progress(percent, text)
        }
        fn cancelled(&self) -> bool {
            self.1.load(SeqCst)
        }
    }
    let flag = std::sync::atomic::AtomicBool::new(false);
    let r = install::install(p, &mut lab.payload("0.1.0", 9, 5000), UNINSTALLER_BYTES, &lab.opts(true, true), &LateCancel(&probe, &flag));
    assert_eq!(r, Err(Stop::Cancelled));
    assert!(!p.default_dir.exists());
    assert!(lab.reg(&p.uninstall_key).is_none() && lab.reg(&p.link_key).is_none() && lab.reg_str(&p.run_key, &p.name).is_none());
    assert!(!p.start_menu_link().exists() && !p.desktop_link().exists());
}

#[test]
fn cancelling_an_update_brings_the_old_version_back_exactly() {
    let lab = Lab::new();
    let p = &lab.p;
    install::install(p, &mut lab.payload("0.1.0", 1, 2000), UNINSTALLER_BYTES, &lab.opts(true, true), &Probe::new()).unwrap();
    let before = (std::fs::read(p.default_dir.join(&p.exe)).unwrap(), listing(&p.default_dir), lab.reg_str(&p.uninstall_key, "DisplayVersion"), lab.reg_str(&p.run_key, &p.name));

    // Cancel at each of the first steps, with the writer's boxes unticked (which would also remove the startup entry and the desktop link).
    for n in [1, 2, 3, 4, 8] {
        let r = install::install(p, &mut lab.payload("0.2.0", 2, 1_000_000), b"new uninstaller", &lab.opts(false, false), &Probe::cancelling_after(n));
        assert_eq!(r, Err(Stop::Cancelled), "cancel after {n}");
        let now = (std::fs::read(p.default_dir.join(&p.exe)).unwrap(), listing(&p.default_dir), lab.reg_str(&p.uninstall_key, "DisplayVersion"), lab.reg_str(&p.run_key, &p.name));
        assert_eq!(now, before, "cancel after {n}");
        assert_eq!(std::fs::read(p.default_dir.join("uninstall.exe")).unwrap(), UNINSTALLER_BYTES);
        assert_eq!(std::fs::read_to_string(p.default_dir.join("NOTICE.txt")).unwrap(), "notice 0.1.0");
        assert!(p.desktop_link().is_file());
    }
}

#[test]
fn a_failure_rolls_back_like_a_cancel_and_says_why() {
    let lab = Lab::new();
    let p = &lab.p;
    install::install(p, &mut lab.payload("0.1.0", 1, 2000), UNINSTALLER_BYTES, &lab.opts(true, false), &Probe::new()).unwrap();
    // Something holds the old notice open, as a running app holds its files: it cannot be moved aside, and the update fails after the
    // exe was already replaced.
    use std::os::windows::fs::OpenOptionsExt;
    let notice = p.default_dir.join("NOTICE.txt");
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&notice).unwrap();
    let r = install::install(p, &mut lab.payload("0.2.0", 2, 2000), UNINSTALLER_BYTES, &lab.opts(true, false), &Probe::new());
    let Err(Stop::Failed(why)) = r else { panic!("{r:?}") };
    assert!(why.contains("NOTICE.txt"), "{why}");
    assert_eq!(std::fs::read(p.default_dir.join(&p.exe)).unwrap(), vec![1u8; 2000], "the old exe is back");
    assert_eq!(lab.reg_str(&p.uninstall_key, "DisplayVersion").as_deref(), Some("0.1.0"));
    drop(held);
    assert_eq!(std::fs::read_to_string(&notice).unwrap(), "notice 0.1.0", "what was there is as it was");
    assert_eq!(listing(&p.default_dir), vec!["NOTICE.txt", "nitpicky-test-app.exe", "uninstall.exe"]);
}

#[test]
fn an_uninstall_keeps_the_data_unless_asked_and_never_touches_what_is_not_ours() {
    let lab = Lab::new();
    let p = &lab.p;
    let mut payload = lab.payload("0.1.0", 1, 2000);
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(true, true), &Probe::new()).unwrap();
    for d in &p.data_dirs {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("keep.txt"), "x").unwrap();
    }
    std::fs::write(p.default_dir.join("mine.txt"), "mine").unwrap();
    // A shortcut of the writer's that has the product's name but points elsewhere is not ours.
    std::fs::remove_file(p.desktop_link()).unwrap();
    shortcut::create(&p.desktop_link(), Path::new(r"C:\Windows\System32\notepad.exe"), "mine").unwrap();

    // Task Manager's Startup tab left its flag for the entry (the test product's own key, never the real StartupApproved), and one for another program's entry.
    let flags = RegKey::predef(HKEY_CURRENT_USER).create_subkey(p.approved_key()).unwrap().0;
    for name in [p.name.as_str(), "Another program"] {
        flags.set_raw_value(name, &winreg::RegValue { bytes: vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(), vtype: winreg::enums::REG_BINARY }).unwrap();
    }
    let problems = install::uninstall(p, &p.default_dir, false, &Probe::new());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(listing(&p.default_dir), vec!["mine.txt"], "only setup's own files go; the folder stays while it holds the writer's");
    assert!(!p.start_menu_link().exists());
    assert!(p.desktop_link().is_file(), "a shortcut to something else stays");
    for k in [&p.uninstall_key, &p.product_key, &p.link_key] {
        assert!(lab.reg(k).is_none(), "{k}");
    }
    assert!(lab.reg_str(&p.run_key, &p.name).is_none());
    let flag = |name: &str| lab.reg(&p.approved_key()).is_some_and(|k| k.get_raw_value(name).is_ok());
    assert!(!flag(&p.name), "Task Manager's flag for our entry goes with the entry");
    assert!(flag("Another program"), "another program's flag stays");
    assert!(p.data_dirs.iter().all(|d| d.join("keep.txt").is_file()), "settings and models stay");
    assert_eq!(install::detect(p), None);

    // Installing again finds nothing old, and "remove my settings and models" removes exactly the four folders of the product.
    let mut payload = lab.payload("0.1.0", 1, 2000);
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(false, false), &Probe::new()).unwrap();
    std::fs::remove_file(p.default_dir.join("mine.txt")).unwrap();
    let problems = install::uninstall(p, &p.default_dir, true, &Probe::new());
    assert!(problems.is_empty(), "{problems:?}");
    assert!(!p.default_dir.exists(), "an empty folder goes");
    assert!(p.data_dirs.iter().all(|d| !d.exists()));
    assert!(lab.root.join("src-0.1.0").exists(), "nothing else under the root was touched");
}

#[test]
fn ticking_start_with_windows_clears_task_managers_disabled_flag() {
    let lab = Lab::new();
    let p = &lab.p;
    // What Task Manager writes when its Startup tab disables the entry: first byte 3.
    let flag = |first: u8| {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(p.approved_key()).unwrap();
        let bytes = vec![first, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        k.set_raw_value(&p.name, &winreg::RegValue { bytes: bytes.into(), vtype: winreg::enums::REG_BINARY }).unwrap();
    };
    let there = || lab.reg(&p.approved_key()).is_some_and(|k| k.get_raw_value(&p.name).is_ok());
    assert_eq!(Product::real().approved_key(), r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    flag(3);
    let mut payload = lab.payload("0.1.0", 1, 2000);
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(false, false), &Probe::new()).unwrap();
    assert!(there(), "unticked: the flag is the writer's, left alone");
    let mut payload = lab.payload("0.1.0", 1, 2000);
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(true, false), &Probe::new()).unwrap();
    assert!(!there(), "ticked: the Run value is no longer disabled");
    assert!(lab.reg_str(&p.run_key, &p.name).is_some());
}

#[test]
fn an_uninstall_unpins_our_taskbar_and_start_pins_and_leaves_other_pins() {
    let lab = Lab::new();
    let p = &lab.p;
    let mut payload = lab.payload("0.1.0", 1, 2000);
    install::install(p, &mut payload, UNINSTALLER_BYTES, &lab.opts(false, false), &Probe::new()).unwrap();
    let exe = p.default_dir.join(&p.exe);
    let other = Path::new(r"C:\Windows\System32\notepad.exe");
    // Pins under the test product's own folders (never the real User Pinned folder), under another file name than ours.
    for d in &p.pin_dirs {
        shortcut::create(&d.join("Nitpicky pinned.lnk"), &exe, "ours").unwrap();
        shortcut::create(&d.join("Notepad.lnk"), other, "not ours").unwrap();
    }
    let problems = install::uninstall(p, &p.default_dir, false, &Probe::new());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(p.pin_dirs.len(), 2, "the taskbar's and the Start menu's");
    for d in &p.pin_dirs {
        assert!(!d.join("Nitpicky pinned.lnk").exists(), "{}", d.display());
        assert!(d.join("Notepad.lnk").is_file(), "a pin to something else stays");
    }
    // A pin folder that doesn't exist is fine.
    assert!(install::unpin(&[lab.root.join("no-such-folder")], &exe).is_empty());
}

#[test]
fn an_uninstall_of_an_old_nsis_install_knows_its_files() {
    // installer.nsi's install had no file list in the registry: the exe, NOTICE-SCOWL.txt and uninstall.exe.
    let lab = Lab::new();
    let p = &lab.p;
    let dir = &p.default_dir;
    std::fs::create_dir_all(dir).unwrap();
    for f in [p.exe.as_str(), "NOTICE-SCOWL.txt", "uninstall.exe"] {
        std::fs::write(dir.join(f), "x").unwrap();
    }
    std::fs::write(dir.join("other.dll"), "x").unwrap();
    let probe = Probe::new();
    install::uninstall(p, dir, false, &probe);
    assert_eq!(listing(dir), vec!["other.dll"]);
}

#[test]
fn the_real_product_is_never_what_these_tests_install() {
    // The test product shares no registry key, link, shortcut or data folder with the real Nitpicky, so nothing above could touch it.
    let lab = Lab::new();
    let real = Product::real();
    assert_ne!(lab.p.uninstall_key, real.uninstall_key);
    assert_ne!(lab.p.link_key, real.link_key);
    assert_ne!(lab.p.start_menu_link(), real.start_menu_link());
    assert!(lab.p.data_dirs.iter().all(|d| !real.data_dirs.contains(d)));
}

#[test]
fn an_update_over_what_the_old_nsis_installer_wrote_works() {
    // installer.nsi's entries: the Uninstall key with a quoted InstallLocation, an older version and another main exe name; no file list.
    let lab = Lab::new();
    let p = &lab.p;
    let dir = &p.default_dir;
    std::fs::create_dir_all(dir).unwrap();
    for f in ["old-app.exe", "NOTICE-SCOWL.txt", "uninstall.exe"] {
        std::fs::write(dir.join(f), "old").unwrap();
    }
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&p.uninstall_key).unwrap();
    k.set_value("DisplayVersion", &"0.0.9").unwrap();
    k.set_value("InstallLocation", &format!("\"{}\"", dir.display())).unwrap();
    k.set_value("MainBinaryName", &"old-app.exe").unwrap();
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&p.product_key).unwrap();
    k.set_value("", &dir.display().to_string()).unwrap();

    let found = install::detect(p).expect("the old install is found");
    assert_eq!((found.dir.as_path(), found.version.as_deref(), found.startup), (dir.as_path(), Some("0.0.9"), false));
    assert_eq!(install::kind(Some(&found), "0.1.0"), Kind::Update);
    install::install(p, &mut lab.payload("0.1.0", 1, 1000), UNINSTALLER_BYTES, &lab.opts(true, false), &Probe::new()).unwrap();
    // The new exe is there, the old exe name is gone; NOTICE-SCOWL.txt (not in this payload) is left, as the uninstaller's legacy list knows it.
    assert_eq!(listing(dir), vec!["NOTICE-SCOWL.txt", "NOTICE.txt", "nitpicky-test-app.exe", "uninstall.exe"]);
    assert_eq!(std::fs::read(dir.join("uninstall.exe")).unwrap(), UNINSTALLER_BYTES);
    assert_eq!(lab.reg_str(&p.uninstall_key, "DisplayVersion").as_deref(), Some("0.1.0"));
}
