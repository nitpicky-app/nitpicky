//! Which apps may be read.

/// Lowercase exe names that are never read: browsers, terminals (and SSH clients), remote
/// desktops and VM consoles, code editors, the Start menu's search box (searchhost.exe).
pub const EXCLUDED: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe",
    "windowsterminal.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "conhost.exe", "openconsole.exe",
    "wezterm-gui.exe", "alacritty.exe", "mintty.exe",
    "putty.exe", "kitty.exe", "conemu64.exe", "mobaxterm.exe", "tabby.exe", "hyper.exe", "warp.exe",
    "mstsc.exe", "vmconnect.exe",
    "code.exe", "cursor.exe", "windsurf.exe", "devenv.exe", "idea64.exe", "pycharm64.exe",
    "rider64.exe", "webstorm64.exe", "clion64.exe", "sublime_text.exe", "zed.exe",
    "searchhost.exe",
];

/// The foreground window's process.
#[derive(Debug, Clone)]
pub struct App {
    /// Lowercase file name.
    pub exe: String,
    pub pid: u32,
    pub fullscreen: bool,
    /// Runs as administrator while we don't: it can't be read or typed into.
    pub elevated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Skip {
    Excluded(String),
    Never(String),
    /// "Check new apps by default" is off and the app isn't on the list of apps to check.
    NotListed(String),
    /// The writer chose "Never check this box" for this field.
    BoxOff(String),
    OwnProcess,
    Fullscreen,
    Password,
    NoText,
    /// Text that can't be edited (a page, a chat history, a reading pane): never read, and the
    /// shortcut never copies it.
    ReadOnly,
    Unreadable(String),
}

impl Skip {
    pub fn message(&self) -> String {
        match self {
            Skip::Excluded(exe) => format!("Not checked: {exe} is a browser, terminal or code editor"),
            Skip::Never(exe) => format!("Not checked: {exe} is on your never-check list"),
            Skip::NotListed(exe) => format!("Not checked: {exe} isn't on your list of apps to check"),
            Skip::BoxOff(_) => "Not checked: you turned this box off".into(),
            Skip::OwnProcess => "Not checked: this is Nitpicky itself".into(),
            Skip::Fullscreen => "Not checked: full-screen window".into(),
            Skip::Password => "Not checked: password field".into(),
            Skip::NoText => "Not checked: no text field here".into(),
            Skip::ReadOnly => "Not checked: read-only text".into(),
            Skip::Unreadable(why) => format!("Not checked: can't read this app ({why})"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    /// Extra exe names the user never wants checked (apps turned off).
    pub never: Vec<String>,
    /// Apply `EXCLUDED` (false only in tests that read Chrome).
    pub builtin: bool,
    /// "Check new apps by default" is off: only the apps in `allow` are read (the default, false, reads every app that isn't excluded or never).
    pub skip_new: bool,
    /// Exe names turned on, read when `skip_new`.
    pub allow: Vec<String>,
    /// Single text boxes turned off ("Never check this box"), whatever their app's setting.
    pub boxes: Vec<BoxId>,
}

/// `builtin` is true: a policy nobody filled in still never reads a browser or terminal (tests that read them set it false).
impl Default for Policy {
    fn default() -> Policy {
        Policy { never: vec![], builtin: true, skip_new: false, allow: vec![], boxes: vec![] }
    }
}

/// A text box as the writer turned it off: its app (lowercase exe) and its UI Automation AutomationId; else its class and its name (`box_id`).
/// The unused parts are empty, so two boxes are the same box exactly when the whole value is equal.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BoxId {
    pub app: String,
    pub automation_id: String,
    pub class: String,
    pub name: String,
}

/// The identity of a box, or None when it has none worth trusting: a class alone (or a name alone) would stand for every box like it,
/// and "never check this box" must not catch the wrong one.
pub fn box_id(app: &str, automation_id: &str, class: &str, name: &str) -> Option<BoxId> {
    let (app, id, class, name) = (app.trim().to_lowercase(), automation_id.trim(), class.trim(), name.trim());
    if id.is_empty() && (class.is_empty() || name.is_empty()) {
        return None;
    }
    let (class, name) = if id.is_empty() { (class, name) } else { ("", "") };
    Some(BoxId { app, automation_id: id.into(), class: class.into(), name: name.into() })
}

impl Policy {
    /// This box was turned off. A box with no identity is never on the list.
    pub fn box_off(&self, id: Option<&BoxId>) -> bool {
        id.is_some_and(|id| self.boxes.contains(id))
    }
}

pub fn allowed(app: &App, own_pid: u32, policy: &Policy) -> Result<(), Skip> {
    if app.pid == own_pid {
        return Err(Skip::OwnProcess);
    }
    if app.fullscreen {
        return Err(Skip::Fullscreen);
    }
    if policy.never.iter().any(|n| n.eq_ignore_ascii_case(&app.exe)) {
        return Err(Skip::Never(app.exe.clone()));
    }
    if policy.builtin && EXCLUDED.iter().any(|e| e.eq_ignore_ascii_case(&app.exe)) {
        return Err(Skip::Excluded(app.exe.clone()));
    }
    if policy.skip_new && !policy.allow.iter().any(|a| a.eq_ignore_ascii_case(&app.exe)) {
        return Err(Skip::NotListed(app.exe.clone()));
    }
    if app.elevated {
        return Err(Skip::Unreadable("runs as administrator".into()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(exe: &str) -> App {
        App { exe: exe.into(), pid: 2, fullscreen: false, elevated: false }
    }

    /// A `Policy::default()` that forgot `builtin: true` used to read browsers and terminals.
    #[test]
    fn the_default_policy_keeps_the_built_in_exclusions() {
        let p = Policy::default();
        assert!(p.builtin && !p.skip_new && p.never.is_empty() && p.allow.is_empty() && p.boxes.is_empty());
        assert!(matches!(allowed(&app("chrome.exe"), 1, &p), Err(Skip::Excluded(_))));
        assert!(allowed(&app("notepad.exe"), 1, &p).is_ok());
    }

    #[test]
    fn browsers_terminals_and_editors_are_never_read() {
        let p = Policy { never: vec![], builtin: true, ..Policy::default() };
        let more = ["putty.exe", "kitty.exe", "ConEmu64.exe", "MobaXterm.exe", "Tabby.exe", "Hyper.exe", "Warp.exe", "mstsc.exe", "vmconnect.exe", "SearchHost.exe"];
        for exe in ["chrome.exe", "WindowsTerminal.exe", "Code.exe"].into_iter().chain(more) {
            assert!(matches!(allowed(&app(&exe.to_lowercase()), 1, &p), Err(Skip::Excluded(_))));
        }
        assert!(allowed(&app("notepad.exe"), 1, &p).is_ok());
    }

    #[test]
    fn the_never_list_ignores_case() {
        let p = Policy { never: vec!["Slack.EXE".into()], builtin: true, ..Policy::default() };
        assert!(matches!(allowed(&app("slack.exe"), 1, &p), Err(Skip::Never(_))));
    }

    #[test]
    fn own_process_and_full_screen_windows_are_skipped() {
        let p = Policy { never: vec![], builtin: true, ..Policy::default() };
        assert_eq!(allowed(&App { pid: 7, ..app("notepad.exe") }, 7, &p), Err(Skip::OwnProcess));
        assert_eq!(allowed(&App { pid: 8, fullscreen: true, ..app("game.exe") }, 7, &p), Err(Skip::Fullscreen));
    }

    #[test]
    fn an_elevated_app_is_not_read() {
        let p = Policy { never: vec![], builtin: true, ..Policy::default() };
        let e = allowed(&App { elevated: true, ..app("notepad.exe") }, 1, &p);
        assert_eq!(e, Err(Skip::Unreadable("runs as administrator".into())));
        assert_eq!(e.unwrap_err().message(), "Not checked: can't read this app (runs as administrator)");
    }

    #[test]
    fn builtin_false_reads_a_browser() {
        assert!(allowed(&app("chrome.exe"), 1, &Policy { never: vec![], builtin: false, ..Policy::default() }).is_ok());
    }

    // "Check new apps by default". Off: an app that isn't on the list of apps to check is skipped.
    fn policy(skip_new: bool, never: &[&str], allow: &[&str]) -> Policy {
        Policy { never: never.iter().map(|s| s.to_string()).collect(), builtin: true, skip_new, allow: allow.iter().map(|s| s.to_string()).collect(), boxes: vec![] }
    }

    #[test]
    fn with_new_apps_on_an_app_on_the_list_is_still_read_and_only_never_apps_are_skipped() {
        let p = policy(false, &["slack.exe"], &["winword.exe"]);
        assert!(allowed(&app("notepad.exe"), 1, &p).is_ok());
        assert!(allowed(&app("winword.exe"), 1, &p).is_ok());
        assert!(matches!(allowed(&app("slack.exe"), 1, &p), Err(Skip::Never(_))));
    }

    #[test]
    fn with_new_apps_off_an_app_that_is_not_on_the_list_is_not_read() {
        let p = policy(true, &["slack.exe"], &["Notepad.EXE"]);
        assert!(allowed(&app("notepad.exe"), 1, &p).is_ok(), "on the list, whatever the case");
        assert_eq!(allowed(&app("winword.exe"), 1, &p), Err(Skip::NotListed("winword.exe".into())));
        assert!(matches!(allowed(&app("slack.exe"), 1, &p), Err(Skip::Never(_))), "an app turned off stays off");
        assert_eq!(allowed(&app("winword.exe"), 1, &p).unwrap_err().message(), "Not checked: winword.exe isn't on your list of apps to check");
    }

    #[test]
    fn an_app_on_both_lists_is_off_and_the_built_in_exclusions_still_hold() {
        let p = policy(true, &["notepad.exe"], &["notepad.exe", "chrome.exe"]);
        assert!(matches!(allowed(&app("notepad.exe"), 1, &p), Err(Skip::Never(_))));
        assert!(matches!(allowed(&app("chrome.exe"), 1, &p), Err(Skip::Excluded(_))), "a browser is not read even when listed");
        assert_eq!(allowed(&App { pid: 7, ..app("notepad.exe") }, 7, &policy(true, &[], &["notepad.exe"])), Err(Skip::OwnProcess));
    }

    // "Never check this box". A box is its app plus its AutomationId, or else its class plus its name; nothing else is a safe identity.
    #[test]
    fn a_box_is_known_by_its_automation_id_then_by_class_and_name() {
        let by_id = box_id("Notepad.exe", " 15 ", "Edit", "Subject").unwrap();
        assert_eq!(by_id, BoxId { app: "notepad.exe".into(), automation_id: "15".into(), class: "".into(), name: "".into() }, "the id wins and class and name are not kept");
        let by_class = box_id("notepad.exe", "", "Edit", "Subject").unwrap();
        assert_eq!((by_class.automation_id.as_str(), by_class.class.as_str(), by_class.name.as_str()), ("", "Edit", "Subject"));
        assert_eq!(box_id("notepad.exe", "", "Edit", ""), None, "a class with no name is every box of that class: no identity");
        assert_eq!(box_id("notepad.exe", "", "", "Subject"), None);
        assert_eq!(box_id("notepad.exe", "", "", ""), None);
    }

    #[test]
    fn two_boxes_in_one_app_have_different_identities() {
        let a = box_id("word.exe", "To", "RichEdit20W", "").unwrap();
        let b = box_id("word.exe", "Subject", "RichEdit20W", "").unwrap();
        let c = box_id("word.exe", "", "Edit", "Body").unwrap();
        let d = box_id("word.exe", "", "Edit", "Title").unwrap();
        assert!(a != b && c != d && a != c);
        assert_ne!(box_id("word.exe", "To", "", "").unwrap(), box_id("other.exe", "To", "", "").unwrap(), "the same id in another app is another box");
    }

    #[test]
    fn a_box_turned_off_is_skipped_and_its_sibling_is_not() {
        let to = box_id("mail.exe", "To", "", "").unwrap();
        let body = box_id("mail.exe", "Body", "", "").unwrap();
        let p = Policy { boxes: vec![body.clone()], ..Policy::default() };
        assert!(p.box_off(Some(&body)));
        assert!(!p.box_off(Some(&to)), "the sibling field is still checked");
        assert!(!p.box_off(None), "a box with no identity is never taken for one on the list");
        assert!(!Policy::default().box_off(Some(&body)));
        assert_eq!(Skip::BoxOff("mail.exe".into()).message(), "Not checked: you turned this box off");
    }
}
