//! The window's side: what the page asks for (commands), and the worker thread that installs or removes while the page polls.

use crate::dirs;
use crate::install::{self, Ctl, Kind, Options, Stop};
use crate::payload::{self, Payload};
use crate::process;
use crate::product::{Product, LICENSE_URL};
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, State, WebviewWindow};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long a running app gets to close by itself once the writer clicks "Close Nitpicky".
const GRACE: Duration = Duration::from_secs(3);

#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Idle,
    /// The app is running and setup is waiting for the writer to close it.
    Waiting,
    Working,
    Done,
    Cancelled,
    Error,
}

#[derive(Serialize, Clone, Debug)]
pub struct Status {
    pub stage: Stage,
    pub percent: u8,
    pub text: String,
    pub error: Option<String>,
    pub problems: Vec<String>,
}

#[derive(Serialize)]
pub struct Info {
    mode: &'static str,
    name: String,
    version: String,
    installed_version: Option<String>,
    dir: String,
    can_change_dir: bool,
    startup: bool,
    desktop: bool,
    license_url: &'static str,
    data_dirs: Vec<String>,
}

pub struct Session {
    pub product: Product,
    /// The setup's own payload; None in the uninstaller.
    payload: Mutex<Option<Payload>>,
    self_exe: PathBuf,
    /// The folder an uninstall removes from (the registry's, or the orphaned uninstaller's own).
    uninstall_dir: Option<PathBuf>,
    status: Mutex<Status>,
    cancel: AtomicBool,
    close_app: AtomicBool,
    busy: AtomicBool,
    quit_when_done: AtomicBool,
    /// The app's exe once installed (for Open Nitpicky).
    installed_exe: Mutex<Option<PathBuf>>,
    /// Deleted after setup exits: the window engine's data folder, and a temporary copy of the uninstaller.
    pub leftovers: Mutex<Vec<PathBuf>>,
}

impl Session {
    pub fn new(product: Product, payload: Option<Payload>, self_exe: PathBuf, uninstall_dir: Option<PathBuf>) -> Session {
        Session {
            product,
            payload: Mutex::new(payload),
            self_exe,
            uninstall_dir,
            status: Mutex::new(Status { stage: Stage::Idle, percent: 0, text: String::new(), error: None, problems: vec![] }),
            cancel: AtomicBool::new(false),
            close_app: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            quit_when_done: AtomicBool::new(false),
            installed_exe: Mutex::new(None),
            leftovers: Mutex::new(vec![]),
        }
    }

    fn uninstalling(&self) -> bool {
        self.payload.lock().unwrap().is_none()
    }

    fn set(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
    }

    fn stage(&self) -> Stage {
        self.status.lock().unwrap().stage
    }

    pub fn info(&self) -> Info {
        let p = &self.product;
        let existing = install::detect(p);
        // The page names the settings and the models folder; the window engine's own folders (the last two) go with them without a mention.
        let data_dirs = p.data_dirs.iter().take(2).map(|d| d.display().to_string()).collect();
        let license_url = LICENSE_URL;
        match self.payload.lock().unwrap().as_ref() {
            None => Info {
                mode: "uninstall",
                name: p.name.clone(),
                version: String::new(),
                installed_version: existing.as_ref().and_then(|e| e.version.clone()),
                dir: self.uninstall_dir.clone().unwrap_or_default().display().to_string(),
                can_change_dir: false,
                startup: false,
                desktop: false,
                license_url,
                data_dirs,
            },
            Some(pl) => {
                let version = pl.manifest.version.clone();
                let mode = match install::kind(existing.as_ref(), &version) {
                    Kind::Fresh => "install",
                    Kind::Update => "update",
                    Kind::Reinstall => "reinstall",
                    Kind::Downgrade => "downgrade",
                };
                Info {
                    mode,
                    name: p.name.clone(),
                    version,
                    installed_version: existing.as_ref().and_then(|e| e.version.clone()),
                    dir: existing.as_ref().map_or(&p.default_dir, |e| &e.dir).display().to_string(),
                    can_change_dir: existing.is_none(),
                    startup: existing.as_ref().is_none_or(|e| e.startup),
                    desktop: existing.as_ref().is_some_and(|e| e.desktop),
                    license_url,
                    data_dirs,
                }
            }
        }
    }

    /// Waits for the app to be closed (the writer's click, or on its own); false if the writer cancelled meanwhile.
    fn wait_until_closed(&self, exe: &Path) -> bool {
        while !process::running(exe).is_empty() {
            self.set(|s| {
                if s.stage != Stage::Waiting {
                    s.stage = Stage::Waiting;
                    s.text = String::new();
                }
            });
            if self.cancel.load(SeqCst) {
                return false;
            }
            if self.close_app.swap(false, SeqCst) && !process::close(exe, GRACE) {
                self.set(|s| s.text = "Nitpicky didn't close. Quit it from the tray (right-click its icon, then Quit) and try again.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.set(|s| {
            s.stage = Stage::Working;
            s.text = String::new();
        });
        true
    }

    fn finish(&self, app: &AppHandle, result: Result<Vec<String>, Stop>) {
        self.set(|s| match result {
            Ok(problems) => {
                s.stage = Stage::Done;
                s.percent = 100;
                s.problems = problems;
            }
            Err(Stop::Cancelled) => s.stage = Stage::Cancelled,
            Err(Stop::Failed(e)) => {
                s.stage = Stage::Error;
                s.error = Some(e);
            }
        });
        self.busy.store(false, SeqCst);
        if self.quit_when_done.load(SeqCst) {
            app.exit(0);
        }
    }

    fn run_install(self: Arc<Self>, app: AppHandle, o: Options) {
        let exe_name = self.payload.lock().unwrap().as_ref().map(|p| p.manifest.main_exe.clone()).unwrap_or_default();
        let result = if !self.wait_until_closed(&o.dir.join(&exe_name)) {
            Err(Stop::Cancelled)
        } else {
            let uninstaller = payload::without_payload(&self.self_exe);
            let mut guard = self.payload.lock().unwrap();
            match (uninstaller, guard.as_mut()) {
                (Ok(un), Some(pl)) => install::install(&self.product, pl, &un, &o, &*self).map(|_| {
                    *self.installed_exe.lock().unwrap() = Some(o.dir.join(&exe_name));
                    vec![]
                }),
                (Err(e), _) => Err(Stop::Failed(e)),
                _ => Err(Stop::Failed("Setup has nothing to install.".into())),
            }
        };
        self.finish(&app, result);
    }

    fn run_uninstall(self: Arc<Self>, app: AppHandle, dir: PathBuf, remove_data: bool) {
        let exe = winreg_exe(&self.product, &dir).unwrap_or_else(|| dir.join(&self.product.exe));
        let result = if !self.wait_until_closed(&exe) { Err(Stop::Cancelled) } else { Ok(install::uninstall(&self.product, &dir, remove_data, &*self)) };
        self.finish(&app, result);
    }

    /// The writer closed the window or clicked its X: a running install is cancelled (and put back) first.
    pub fn request_quit(&self, app: &AppHandle) {
        if self.busy.load(SeqCst) && !self.uninstalling() {
            self.quit_when_done.store(true, SeqCst);
            self.cancel.store(true, SeqCst);
            self.set(|s| s.text = "Cancelling and putting things back…".into());
        } else if !self.busy.load(SeqCst) {
            app.exit(0);
        }
        // An uninstall in progress is not stopped half way: it quits itself when it is done.
        else {
            self.quit_when_done.store(true, SeqCst);
        }
    }
}

fn winreg_exe(p: &Product, dir: &Path) -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    let k = winreg::RegKey::predef(HKEY_CURRENT_USER).open_subkey(&p.uninstall_key).ok()?;
    let name: String = k.get_value("MainBinaryName").ok()?;
    payload::safe_name(&name).then(|| dir.join(name))
}

impl Ctl for Session {
    fn progress(&self, percent: u8, text: &str) {
        self.set(|s| {
            s.percent = percent;
            if !self.cancel.load(SeqCst) {
                s.text = text.into();
            }
        });
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(SeqCst)
    }
}

type Sess<'a> = State<'a, Arc<Session>>;

#[tauri::command]
pub fn get_info(s: Sess) -> Info {
    s.info()
}

#[tauri::command]
pub fn get_status(s: Sess) -> Status {
    s.status.lock().unwrap().clone()
}

#[tauri::command]
pub fn check_dir(input: String, s: Sess) -> Result<String, String> {
    dirs::normalize(&input, &s.product.name).map(|d| d.display().to_string())
}

#[tauri::command(async)]
pub fn pick_dir(current: String, window: WebviewWindow, s: Sess) -> Result<Option<String>, String> {
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let Some(picked) = pick(owner, "Choose the folder to install Nitpicky into", &current)? else { return Ok(None) };
    let dir = dirs::normalize(&picked.display().to_string(), &s.product.name)?;
    Ok(Some(dirs::for_pick(&dir, &s.product).display().to_string()))
}

#[tauri::command]
pub fn start_install(dir: String, startup: bool, desktop: bool, app: AppHandle, s: Sess) -> Result<(), String> {
    let s: Arc<Session> = s.inner().clone();
    if s.uninstalling() {
        return Err("This is the uninstaller.".into());
    }
    // An update goes where the old copy is, whatever the page sent.
    let dir = match install::detect(&s.product) {
        Some(e) => e.dir,
        None => dirs::normalize(&dir, &s.product.name)?,
    };
    if s.busy.swap(true, SeqCst) {
        return Err("Setup is already running.".into());
    }
    s.cancel.store(false, SeqCst);
    s.close_app.store(false, SeqCst);
    s.set(|st| *st = Status { stage: Stage::Working, percent: 0, text: "Preparing".into(), error: None, problems: vec![] });
    let o = Options { dir, startup, desktop_shortcut: desktop };
    std::thread::spawn(move || s.run_install(app, o));
    Ok(())
}

#[tauri::command]
pub fn start_uninstall(remove_data: bool, app: AppHandle, s: Sess) -> Result<(), String> {
    let s: Arc<Session> = s.inner().clone();
    let Some(dir) = s.uninstall_dir.clone() else { return Err("Nitpicky isn't installed for this account.".into()) };
    if s.busy.swap(true, SeqCst) {
        return Err("Setup is already running.".into());
    }
    s.cancel.store(false, SeqCst);
    s.set(|st| *st = Status { stage: Stage::Working, percent: 0, text: "Preparing".into(), error: None, problems: vec![] });
    std::thread::spawn(move || s.run_uninstall(app, dir, remove_data));
    Ok(())
}

#[tauri::command]
pub fn close_running(s: Sess) {
    s.close_app.store(true, SeqCst);
}

#[tauri::command]
pub fn cancel(app: AppHandle, s: Sess) {
    match s.stage() {
        Stage::Waiting | Stage::Working => s.cancel.store(true, SeqCst),
        _ => s.request_quit(&app),
    }
}

#[tauri::command]
pub fn reset(s: Sess) {
    if matches!(s.stage(), Stage::Cancelled | Stage::Error) {
        s.cancel.store(false, SeqCst);
        s.set(|st| *st = Status { stage: Stage::Idle, percent: 0, text: String::new(), error: None, problems: vec![] });
    }
}

/// Starts the installed app as the app's own Setup continues it (`--after-setup`), then ends this setup.
#[tauri::command]
pub fn open_app(app: AppHandle, s: Sess) -> Result<(), String> {
    let exe = s.installed_exe.lock().unwrap().clone().ok_or("Nitpicky isn't installed yet.")?;
    Command::new(&exe)
        .arg("--after-setup")
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .creation_flags(0x0000_0008 | 0x0000_0200) // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: it outlives this window
        .spawn()
        .map_err(|e| format!("Nitpicky couldn't be started: {e}"))?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub fn open_license() -> Result<(), String> {
    open_url(LICENSE_URL)
}

#[tauri::command]
pub fn quit(app: AppHandle, s: Sess) {
    s.request_quit(&app);
}

/// Opens a web address in the writer's browser.
pub fn open_url(url: &str) -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    if r.0 as isize > 32 { Ok(()) } else { Err("The browser couldn't be opened.".into()) }
}

/// Windows' own folder picker (as desktop/app's setup.rs does), owned by `owner`, on a thread of its own (it needs a single-threaded COM apartment).
fn pick(owner: isize, title: &str, start: &str) -> Result<Option<PathBuf>, String> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SHCreateItemFromParsingName, IShellItem, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    let (title, start) = (HSTRING::from(title), HSTRING::from(start));
    let run = move || unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let picked = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(&title)?;
            // Starts in the folder shown, or the nearest one above it that exists.
            let mut at = PathBuf::from(start.to_string());
            while !at.is_dir() && at.pop() {}
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(at.as_os_str()), None) {
                let _ = dialog.SetFolder(&item);
            }
            match dialog.Show(Some(HWND(owner as *mut _))) {
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
                shown => shown?,
            }
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string();
            CoTaskMemFree(Some(name.0 as *const _));
            Ok(Some(PathBuf::from(path?)))
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        picked.map_err(|e: windows::core::Error| format!("The folder picker couldn't be shown: {}", e.message()))
    };
    std::thread::spawn(run).join().map_err(|_| "The folder picker stopped.".to_string())?
}

/// Deletes `paths` a few seconds after this process has ended (a running exe can't delete itself).
pub fn delete_after_exit(paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let mut cmd = String::from("/C ping -n 4 127.0.0.1 >nul");
    for p in paths {
        let q = p.display();
        cmd.push_str(&if p.is_dir() { format!(" & rmdir /s /q \"{q}\"") } else { format!(" & del /f /q \"{q}\"") });
    }
    let _ = Command::new("cmd").raw_arg(cmd).creation_flags(CREATE_NO_WINDOW).spawn();
}

