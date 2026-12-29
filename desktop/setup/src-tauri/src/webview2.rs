//! The WebView2 check installer.nsi did (its Section WebView2): the setup window and the app itself need Microsoft's WebView2 runtime.
//! NSIS downloaded Microsoft's bootstrapper; this setup can't show a window without the runtime, so it says so with a plain message
//! box and the link to Microsoft's download page.

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

const CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
pub const DOWNLOAD_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
pub const MESSAGE: &str = "Nitpicky needs Microsoft Edge WebView2, which isn't on this computer yet.\n\nIt is a free download from Microsoft. Open the download page now? Run this setup again once it is installed.";

/// The runtime's version if it is installed (any of the places the runtime registers itself).
pub fn version() -> Option<String> {
    [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}")),
    ]
    .into_iter()
    .find_map(|(root, key)| RegKey::predef(root).open_subkey(key).ok()?.get_value::<String, _>("pv").ok())
    .filter(|v| !v.is_empty() && v != "0.0.0.0")
}

/// Shows the message (Yes opens the download page).
pub fn explain_missing() {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_YESNO};
    let answer = unsafe { MessageBoxW(None, &HSTRING::from(MESSAGE), w!("Nitpicky Setup"), MB_YESNO | MB_ICONINFORMATION) };
    if answer == IDYES {
        let _ = crate::app::open_url(DOWNLOAD_URL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_the_runtime_and_the_link_is_microsofts() {
        assert!(MESSAGE.contains("WebView2"));
        assert!(DOWNLOAD_URL.starts_with("https://go.microsoft.com/"));
    }

    #[test]
    fn this_machine_has_the_runtime_or_says_none() {
        // The tests run in a WebView2 app's build, so this machine is expected to have it; either way the answer is not an empty string.
        if let Some(v) = version() {
            assert!(v.contains('.'), "{v}");
        }
    }
}
