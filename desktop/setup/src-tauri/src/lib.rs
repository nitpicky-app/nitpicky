//! Nitpicky's setup (see desktop/README.md): installs, updates and uninstalls the desktop app, in a window of its own.

pub mod app;
pub mod dirs;
pub mod install;
pub mod payload;
pub mod process;
pub mod product;
pub mod shortcut;
pub mod webview2;

use payload::Payload;
use product::Product;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

fn arg_after(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

fn the_product(args: &[String]) -> Product {
    // The tests' build only (never shipped): every file and registry entry of the install under a test root and a test name.
    #[cfg(feature = "test-product")]
    if let Some(root) = arg_after(args, "--test-root") {
        return Product::under(std::path::Path::new(&root), &arg_after(args, "--test-id").unwrap_or_else(|| "e2e".into()));
    }
    let _ = args;
    Product::real()
}

fn fail(text: &str) -> ! {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Nitpicky Setup"), MB_OK | MB_ICONERROR) };
    std::process::exit(1)
}

/// Starts the setup window. With a payload (the setup exe) it installs; without one, or with `--uninstall`, it removes.
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let product = the_product(&args);
    let self_exe = std::env::current_exe().unwrap_or_else(|e| fail(&format!("Setup can't find itself: {e}")));
    let payload = Payload::from_exe(&self_exe).unwrap_or_else(|e| fail(&e));
    let uninstall = payload.is_none() || args.iter().any(|a| a == "--uninstall");
    let mut leftovers: Vec<PathBuf> = vec![];

    let mut uninstall_dir = None;
    let payload = if uninstall {
        // The uninstaller runs from a copy in the temp folder: its own file sits in the folder it removes.
        let from_temp = args.iter().any(|a| a == "--from-temp");
        if !from_temp {
            let copy = std::env::temp_dir().join(format!("nitpicky-uninstall-{}.exe", std::process::id()));
            let mut relaunch = std::process::Command::new(&copy);
            relaunch.args(["--uninstall", "--from-temp"]);
            if self_exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(product::UNINSTALLER)) {
                relaunch.arg("--dir").arg(self_exe.parent().unwrap_or(std::path::Path::new(".")));
            }
            // The tests' build: the same test product in the copy.
            #[cfg(feature = "test-product")]
            for flag in ["--test-root", "--test-id"] {
                if let Some(v) = arg_after(&args, flag) {
                    relaunch.args([flag, v.as_str()]);
                }
            }
            if std::fs::copy(&self_exe, &copy).is_ok() && relaunch.spawn().is_ok() {
                return;
            }
            // No copy possible: run from here (the uninstaller's own file stays behind).
        } else {
            leftovers.push(self_exe.clone());
        }
        uninstall_dir = install::detect(&product).map(|e| e.dir).or_else(|| arg_after(&args, "--dir").map(PathBuf::from));
        if uninstall_dir.is_none() {
            fail("Nitpicky isn't installed for this account, so there is nothing to remove.");
        }
        None
    } else {
        payload
    };

    // One setup at a time: a second would collide with the first's `.setup-old` names and journal.
    let Some(_only_one) = process::only_one(&product.product_key) else {
        process::focus_setup_window();
        return;
    };

    if webview2::version().is_none() {
        webview2::explain_missing();
        std::process::exit(1);
    }

    // The window engine's data goes in the temp folder, so nothing is written to the writer's profile before Install is clicked.
    let data = std::env::temp_dir().join(format!("nitpicky-setup-{}", std::process::id()));
    leftovers.push(data.clone());
    let session = Arc::new(app::Session::new(product, payload, self_exe, uninstall_dir));
    session.leftovers.lock().unwrap().extend(leftovers);

    let built = tauri::Builder::default()
        .manage(session.clone())
        .invoke_handler(tauri::generate_handler![
            app::get_info,
            app::get_status,
            app::check_dir,
            app::pick_dir,
            app::start_install,
            app::start_uninstall,
            app::close_running,
            app::cancel,
            app::reset,
            app::open_app,
            app::open_license,
            app::quit
        ])
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "setup", WebviewUrl::App("index.html".into()))
                .title("Nitpicky Setup")
                .inner_size(520.0, 420.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .center()
                .data_directory(data)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let app = window.app_handle();
                app.state::<Arc<app::Session>>().request_quit(app);
            }
        })
        .build(tauri::generate_context!());
    let app = built.unwrap_or_else(|e| fail(&format!("Setup couldn't open its window: {e}")));
    app.run(move |_, event| {
        if let RunEvent::Exit = event {
            app::delete_after_exit(&session.leftovers.lock().unwrap());
        }
    });
}
