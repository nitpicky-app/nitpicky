//! The clipboard around a paste or copy we do: every format of the writer's clipboard is saved
//! first and put back after. Our writes, the restore included, carry the formats that keep
//! them out of Win+V history and cloud sync.
//!
//! A paste offers our text by delayed rendering: the clipboard holds only a promise of it, and
//! the target's read asks our owner window for it (WM_RENDERFORMAT). The writer's clipboard is
//! put back only once the target's process has asked (or the caller sees the text landed, or
//! `RENDER_FOR` passed), so a slow target can't paste it.

use crate::apply::{key, send, wait, wait_every, ApplyError, POLL};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, GlobalFree, ERROR_SUCCESS, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteEnhMetaFile, GetEnhMetaFileBits, SetEnhMetaFileBits, HENHMETAFILE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
    GetOpenClipboardWindow, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_C, VK_CONTROL, VK_V};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetWindowThreadProcessId, PeekMessageW,
    RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG,
    PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WNDCLASSW,
};

const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_PALETTE: u32 = 9;
const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;

/// `copy_selection`'s failure when the target put nothing on the clipboard (no selection).
pub const NOTHING_COPIED: &str = "nothing was copied";

/// How long a busy clipboard is waited for before refusing.
const OPEN_FOR: Duration = Duration::from_millis(500);
/// Reading the target's copy waits longer: the target may still hold the clipboard open.
const READ_FOR: Duration = Duration::from_secs(2);
/// Putting the writer's clipboard back: the snapshot is kept and tried again this long.
const RESTORE_FOR: Duration = Duration::from_secs(10);
/// How long the target gets to read our text (paste) or write its own (copy).
const RENDER_FOR: Duration = Duration::from_secs(5);
const COPY_FOR: Duration = Duration::from_secs(1);

/// The most bytes of the writer's clipboard a paste saves and puts back (all formats together). Above it nothing is touched:
/// the paste is refused with `TOO_BIG` (`Field::apply` then types, where that is safe).
pub(crate) const MAX_SAVED: usize = 64 * 1024 * 1024;
/// The failure for a clipboard over `MAX_SAVED`.
pub const TOO_BIG: &str = "your clipboard is too large to save and put back";

/// `add` more bytes still fit under the cap after `have`.
fn fits(have: usize, add: usize) -> bool {
    have.checked_add(add).is_some_and(|t| t <= MAX_SAVED)
}

/// How a clipboard format is saved.
#[derive(Debug, PartialEq)]
enum Kind {
    /// GDI handles the system makes again from the DIB / metafile that is kept.
    Synthesised,
    /// Read through GDI.
    Emf,
    /// Bytes in global memory: standard formats (text, Unicode text, DIB, DIBV5, HDROP...) and registered ones (HTML, RTF...).
    Memory,
    /// Owner-display, display, private and GDI-object formats (0x80..0xC000): handles that can't be copied.
    Unsavable,
}

fn kind_of(f: u32) -> Kind {
    match f {
        CF_BITMAP | CF_METAFILEPICT | CF_PALETTE => Kind::Synthesised,
        CF_ENHMETAFILE => Kind::Emf,
        1..0x80 | 0xC000.. => Kind::Memory,
        _ => Kind::Unsavable,
    }
}

/// Whether the writer's clipboard may be put back: `ours` is the sequence number right after our own write (None: a copy the
/// target made for us, which has none), `now` the number now. A changed one means the writer or another app copied something
/// since, and that copy wins.
fn should_restore(ours: Option<u32>, now: u32) -> bool {
    ours.is_none_or(|n| n == now)
}

/// Why a restore failed.
const LOST: &str = "another app kept the clipboard, so yours couldn't be put back";

thread_local! {
    /// Our text, offered by delayed rendering.
    static OFFER: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    /// The target's process (the foreground window's when Ctrl+V went out), and whether it has
    /// asked for our text.
    static TARGET: Cell<u32> = const { Cell::new(0) };
    static RENDERED: Cell<bool> = const { Cell::new(false) };
    /// The clipboard's sequence number after our text was written (after it was rendered, for a promised one).
    static OURS: Cell<u32> = const { Cell::new(0) };
}

/// Puts the offered text on the clipboard (open: by the reader, or by us for WM_RENDERALLFORMATS).
fn render() -> bool {
    let ok = OFFER.with_borrow(|o| o.clone()).is_some_and(|b| put(CF_UNICODETEXT, &Data::Bytes(b)).is_ok());
    if ok {
        OURS.set(unsafe { GetClipboardSequenceNumber() });
    }
    ok
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

extern "system" fn owner_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // Any reader gets our text, but only the target's read lets the restore go ahead: a
        // clipboard monitor that ignores the exclusion formats (there are such programs)
        // may read first. A reader with no clipboard window (pid 0) isn't counted.
        WM_RENDERFORMAT if wp.0 as u32 == CF_UNICODETEXT => {
            let reader = unsafe { GetOpenClipboardWindow() }.map_or(0, pid_of);
            if render() && reader != 0 && reader == TARGET.get() {
                RENDERED.set(true);
            }
        }
        // Our window goes while the clipboard still holds the promise (the restore failed).
        WM_RENDERALLFORMATS => unsafe {
            if OpenClipboard(Some(hwnd)).is_ok() {
                if GetClipboardOwner().is_ok_and(|o| o == hwnd) {
                    let _ = render();
                }
                let _ = CloseClipboard();
            }
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// A message-only window of ours that owns what we put on the clipboard (with no owner,
/// `EmptyClipboard` leaves a NULL owner and `SetClipboardData` then fails) and renders our text.
struct Owner(HWND);

impl Owner {
    fn new() -> Result<Owner, ApplyError> {
        static CLASS: std::sync::Once = std::sync::Once::new();
        let class = w!("nitpicky-clipboard");
        unsafe {
            let inst = GetModuleHandleW(None).map_err(|e| ApplyError::Failed(e.message()))?;
            CLASS.call_once(|| {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(owner_proc), hInstance: inst.into(), lpszClassName: class, ..Default::default() });
            });
            CreateWindowExW(WINDOW_EX_STYLE(0), class, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(inst.into()), None)
                .map(Owner)
                .map_err(|e| ApplyError::Failed(e.message()))
        }
    }

    /// Handles the window's messages; a reader's WM_RENDERFORMAT (a sent message) is answered here.
    fn pump(&self) {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, Some(self.0), 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
        OFFER.set(None);
    }
}

/// The clipboard, open for an `Owner` until dropped.
struct Open;

impl Open {
    fn new(owner: &Owner, limit: Duration) -> Result<Open, ApplyError> {
        if wait(limit, || unsafe { OpenClipboard(Some(owner.0)) }.is_ok()) { Ok(Open) } else { Err(ApplyError::ClipboardBusy) }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

enum Data {
    Bytes(Vec<u8>),
    Emf(Vec<u8>),
    /// Rendered on request: our text in a paste.
    Delayed,
}

type Snapshot = Vec<(u32, Data)>;

fn failed(why: &str) -> ApplyError {
    ApplyError::Failed(why.into())
}

/// A memory-backed format's bytes. None for a zero-size block too: `SetClipboardData` refuses
/// one, so it could not be put back.
fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let g = HGLOBAL(GetClipboardData(format).ok()?.0);
        let n = GlobalSize(g);
        let p = GlobalLock(g) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, n).to_vec();
        let _ = GlobalUnlock(g);
        Some(v)
    }
}

fn emf() -> Option<Vec<u8>> {
    unsafe {
        let h = HENHMETAFILE(GetClipboardData(CF_ENHMETAFILE).ok()?.0);
        let mut v = vec![0u8; GetEnhMetaFileBits(h, None) as usize];
        (!v.is_empty() && GetEnhMetaFileBits(h, Some(&mut v)) as usize == v.len()).then_some(v)
    }
}

/// Every format on the clipboard that can be copied (see `kind_of`). One that can't (a delayed render from an app that exited,
/// a private handle format) is skipped, with a line on stderr, and is gone after the restore. A clipboard over `MAX_SAVED` bytes
/// is refused (`TOO_BIG`) with nothing touched.
fn snapshot(_open: &Open) -> Result<Snapshot, ApplyError> {
    let mut saved = vec![];
    let mut total = 0usize;
    let mut f = 0;
    loop {
        f = unsafe { EnumClipboardFormats(f) };
        if f == 0 {
            break;
        }
        let data = match kind_of(f) {
            // ponytail: a palette set without any DIB is lost; no app is known to do that.
            Kind::Synthesised => continue,
            Kind::Emf => emf().map(Data::Emf),
            Kind::Memory => bytes(f).map(Data::Bytes),
            Kind::Unsavable => None,
        };
        let Some(data) = data else {
            eprintln!("nitpicky: clipboard format {f} can't be copied, so it isn't put back after a paste");
            continue;
        };
        let size = match &data {
            Data::Bytes(b) | Data::Emf(b) => b.len(),
            Data::Delayed => 0,
        };
        if !fits(total, size) {
            eprintln!("nitpicky: the clipboard holds more than {MAX_SAVED} bytes, so it isn't saved or pasted over");
            return Err(failed(TOO_BIG));
        }
        total += size;
        saved.push((f, data));
    }
    if unsafe { GetLastError() } != ERROR_SUCCESS {
        return Err(failed("couldn't list your clipboard's contents"));
    }
    Ok(saved)
}

fn put(format: u32, data: &Data) -> Result<(), ApplyError> {
    unsafe {
        match data {
            // A delayed format's handle is NULL, which the binding reports as an error: check the format instead.
            Data::Delayed => {
                let _ = SetClipboardData(format, None);
                if IsClipboardFormatAvailable(format).is_err() {
                    return Err(failed("couldn't write the clipboard"));
                }
            }
            Data::Emf(b) => {
                let h = SetEnhMetaFileBits(b);
                if h.is_invalid() || SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
                    let _ = DeleteEnhMetaFile(Some(h));
                    return Err(failed("couldn't write the clipboard"));
                }
            }
            Data::Bytes(b) => {
                let g = GlobalAlloc(GMEM_MOVEABLE, b.len()).map_err(|e| ApplyError::Failed(e.message()))?;
                let p = GlobalLock(g) as *mut u8;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
                    let _ = GlobalUnlock(g);
                }
                if p.is_null() || SetClipboardData(format, Some(HANDLE(g.0))).is_err() {
                    let _ = GlobalFree(Some(g));
                    return Err(failed("couldn't write the clipboard"));
                }
            }
        }
    }
    Ok(())
}

/// Replaces the clipboard's contents with `items` plus the three exclusion formats, each a
/// DWORD 0 (a zero-size block can't be set; readers of the first one only check it's there).
fn write(open: &Open, items: &Snapshot) -> Result<(), ApplyError> {
    // An empty clipboard is put back empty: not holding only the exclusion marks.
    if items.is_empty() {
        return unsafe { EmptyClipboard() }.map_err(|e| ApplyError::Failed(e.message()));
    }
    let names = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")];
    let exclusions = names.map(|n| (unsafe { RegisterClipboardFormatW(n) }, Data::Bytes(0u32.to_le_bytes().to_vec())));
    write_plain(open, items.iter().chain(&exclusions))
}

/// Replaces the clipboard's contents with `items` alone: a normal entry, as any app's Copy writes.
fn write_plain<'a>(_open: &Open, mut items: impl Iterator<Item = &'a (u32, Data)>) -> Result<(), ApplyError> {
    unsafe { EmptyClipboard() }.map_err(|e| ApplyError::Failed(e.message()))?;
    items.try_for_each(|(f, d)| put(*f, d))
}

/// Puts the writer's clipboard back, with the exclusion formats (`write`), unless it changed since our own write (`ours`, see
/// `should_restore`: then what was copied meanwhile stays, and this is Ok). Another app (or the target) may hold the clipboard:
/// the snapshot is kept and tried again for `RESTORE_FOR`, our window answering render requests meanwhile.
fn restore(owner: &Owner, saved: &Snapshot, ours: Option<u32>) -> Result<(), ApplyError> {
    let mut superseded = false;
    let done = wait(RESTORE_FOR, || {
        owner.pump();
        if !should_restore(ours, unsafe { GetClipboardSequenceNumber() }) {
            superseded = true;
            return true;
        }
        Open::new(owner, Duration::ZERO).and_then(|open| write(&open, saved)).is_ok()
    });
    if !done {
        return Err(failed(LOST));
    }
    if superseded {
        eprintln!("nitpicky: something was copied during the paste, so your earlier clipboard isn't put back");
    }
    // We own the restored clipboard: our window's WM_RENDERALLFORMATS (sent when it goes) must
    // not put our text over the writer's.
    OFFER.set(None);
    Ok(())
}

/// Ctrl + `vk` in one batch.
fn chord(vk: VIRTUAL_KEY) -> Result<(), ApplyError> {
    let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
    send(&[key(VK_CONTROL, 0, down), key(vk, 0, down), key(vk, 0, up), key(VK_CONTROL, 0, up)])
}

/// A paste's answer from whether the keys went out and whether the writer's clipboard came back.
/// A failed restore after a sent paste is `ClipboardLost`, not "not applied".
fn outcome(sent: Result<(), ApplyError>, restored: Result<(), ApplyError>) -> Result<(), ApplyError> {
    match (sent, restored) {
        (Ok(()), Ok(())) => Ok(()),
        (Ok(()), Err(_)) => Err(ApplyError::ClipboardLost),
        (Err(e @ ApplyError::Unverified { .. }), _) | (Err(e), Ok(())) => Err(e),
        (Err(_), Err(e)) => Err(e),
    }
}

/// Pastes `text` over the foreground window's selection, with the text offered by delayed rendering (see `paste_with`).
pub fn paste(text: &str, ready: impl Fn() -> Result<(), ApplyError>, landed: impl FnMut() -> bool) -> Result<(), ApplyError> {
    paste_with(text, false, ready, landed)
}

/// Pastes `text` over the foreground window's selection, then puts the writer's clipboard back
/// once the target's process has read our text, or `landed` holds (the caller sees the text in
/// the field), or after `RENDER_FOR`. `ready` is the caller's guard, run immediately before
/// Ctrl+V (opening the clipboard and saving it can take a while); if it refuses, the clipboard is
/// put back and its error returned. Ok means the keys went out and the clipboard is back, not
/// that the text landed: the caller checks that itself.
///
/// `immediate`: the text is on the clipboard at once, not promised: for a caller whose `landed` truly sees the text arrive
/// (the restore waits for that, not for the target's read, which an immediate text never raises). Measured in
/// Windows 11 Notepad: a promised text is asked for only 3.3 s after Ctrl+V (Notepad is frozen all that time: UI Automation
/// times out on it), an immediate one is pasted within 10 ms.
pub fn paste_with(text: &str, immediate: bool, ready: impl Fn() -> Result<(), ApplyError>, mut landed: impl FnMut() -> bool) -> Result<(), ApplyError> {
    let owner = Owner::new()?;
    let utf16 = || -> Vec<u8> { text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    let saved = {
        let open = Open::new(&owner, OPEN_FOR)?;
        let saved = snapshot(&open)?;
        let item = if immediate { Data::Bytes(utf16()) } else { Data::Delayed };
        if let Err(e) = write(&open, &vec![(CF_UNICODETEXT, item)]) {
            let _ = write(&open, &saved);
            return Err(e);
        }
        // Set only once the promise is on the clipboard (nobody can ask before it is closed): a
        // failed write leaves no offer for WM_RENDERALLFORMATS to put over the restored clipboard.
        if !immediate {
            OFFER.set(Some(utf16()));
        }
        saved
    };
    // Right after our write (the clipboard is closed): a different number later is somebody's copy.
    OURS.set(unsafe { GetClipboardSequenceNumber() });
    // A monitor's read renders our text for good, so the target's later read raises no request:
    // then `landed` (or RENDER_FOR) decides.
    owner.pump();
    RENDERED.set(false);
    TARGET.set(pid_of(unsafe { GetForegroundWindow() }));
    let sent = ready().and_then(|()| chord(VK_V));
    if sent.is_ok() {
        wait_every(RENDER_FOR, POLL, || {
            owner.pump();
            RENDERED.get() || landed()
        });
    }
    outcome(sent, restore(&owner, &saved, Some(OURS.get())))
}

/// Puts `text` on the clipboard to stay (the panel's Copy): a normal entry, in Win+V history like
/// any app's Copy. Only our temporary paste and the restore carry the exclusion formats.
pub fn set_text(text: &str) -> Result<(), ApplyError> {
    let owner = Owner::new()?;
    let open = Open::new(&owner, OPEN_FOR)?;
    write_plain(&open, [(CF_UNICODETEXT, Data::Bytes(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()))].iter())
}

/// The foreground window's selection, copied with Ctrl+C; the writer's clipboard is put back
/// after. `ready` is the caller's guard, run immediately before the Ctrl+C. The target writes its
/// copy itself, so that copy can reach Win+V history and cloud sync: only our own writes carry
/// the exclusion formats.
pub fn copy_selection(ready: impl Fn() -> Result<(), ApplyError>) -> Result<String, ApplyError> {
    let owner = Owner::new()?;
    let saved = snapshot(&Open::new(&owner, OPEN_FOR)?)?;
    let seq = unsafe { GetClipboardSequenceNumber() };
    ready()?; // nothing written yet: the clipboard is untouched
    chord(VK_C)?;
    let copied = wait(COPY_FOR, || unsafe { GetClipboardSequenceNumber() } != seq);
    // Opening waits for the target to finish writing.
    let text = if copied { Open::new(&owner, READ_FOR).ok().and_then(|_open| bytes(CF_UNICODETEXT)) } else { None };
    restore(&owner, &saved, None)?;
    let text = text.ok_or_else(|| failed(NOTHING_COPIED))?;
    let units: Vec<u16> = text.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).take_while(|&u| u != 0).collect();
    Ok(String::from_utf16_lossy(&units))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_clipboard_after_a_sent_paste_is_not_a_failed_fix() {
        let lost = || Err(failed(LOST));
        assert_eq!(outcome(Ok(()), Ok(())), Ok(()));
        assert_eq!(outcome(Ok(()), lost()), Err(ApplyError::ClipboardLost));
        assert_eq!(outcome(Err(ApplyError::KeysDown), Ok(())), Err(ApplyError::KeysDown));
        assert_eq!(outcome(Err(ApplyError::KeysDown), lost()), lost(), "refused and the clipboard lost: say the clipboard");
        let half = ApplyError::Unverified { now: String::new() };
        assert_eq!(outcome(Err(half.clone()), lost()), Err(half));
    }

    #[test]
    fn what_is_saved_and_what_is_skipped() {
        // Text, Unicode text, OEM text, DIB, DIBV5, HDROP (files) and registered formats (HTML, RTF, private ones) are bytes.
        for f in [1, 7, 13, 8, 17, 15, 0xC001, 0xC17F, 0xFFFF] {
            assert_eq!(kind_of(f), Kind::Memory, "{f}");
        }
        // GDI handles the system makes again from the DIB: skipped without a word. The metafile is read through GDI.
        for f in [CF_BITMAP, CF_METAFILEPICT, CF_PALETTE] {
            assert_eq!(kind_of(f), Kind::Synthesised, "{f}");
        }
        assert_eq!(kind_of(CF_ENHMETAFILE), Kind::Emf);
        // Owner-display (0x80), display (0x81-0x83), private (0x200-0x2FF) and GDI-object (0x300-0x3FF) formats can't be copied.
        for f in [0x80, 0x81, 0x82, 0x83, 0x200, 0x2FF, 0x300, 0x3FF] {
            assert_eq!(kind_of(f), Kind::Unsavable, "{f}");
        }
    }

    #[test]
    fn the_clipboard_is_put_back_only_while_it_still_holds_our_text() {
        // The sequence number after our write: unchanged, the clipboard is ours still; changed, someone copied something.
        assert!(should_restore(Some(41), 41));
        assert!(!should_restore(Some(41), 42), "a copy made meanwhile wins");
        // A copy we made ourselves (the shortcut's Ctrl+C) has no number to compare: always put back.
        assert!(should_restore(None, 7));
    }

    #[test]
    fn a_clipboard_over_the_cap_is_not_saved() {
        assert!(fits(0, MAX_SAVED));
        assert!(fits(MAX_SAVED - 10, 10));
        assert!(!fits(MAX_SAVED - 10, 11));
        assert!(!fits(usize::MAX, 1), "no overflow");
        assert_eq!(MAX_SAVED, 64 * 1024 * 1024);
    }
}
