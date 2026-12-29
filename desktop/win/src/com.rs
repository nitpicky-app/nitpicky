//! A small late-bound COM (IDispatch) client: enough to drive Word and PowerPoint by name.

use std::mem::ManuallyDrop;
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};
use windows::core::{Interface, BSTR, GUID, HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CLSIDFromProgID, CoCancelCall, CoCreateInstance, CoEnableCallCancellation, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, DISPATCH_FLAGS,
    DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO,
};
use windows::Win32::Foundation::{DISP_E_PARAMNOTFOUND, HWND};
use windows::Win32::UI::Accessibility::AccessibleObjectFromWindow;
use windows::Win32::UI::WindowsAndMessaging::OBJID_NATIVEOM;
use windows::Win32::System::Ole::{GetActiveObject, DISPID_PROPERTYPUT};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Variant::{
    VARIANT, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_EMPTY, VT_ERROR, VT_I1, VT_I2, VT_I4, VT_INT, VT_NULL, VT_R4, VT_R8, VT_UI1, VT_UI2,
    VT_UI4, VT_UINT,
};

/// LOCALE_USER_DEFAULT.
const LCID: u32 = 0x0400;

/// The longest one COM call may run (an Office app that deadlocks inside a call would hold the caller for good): past it the call is
/// cancelled (`CoCancelCall`) and fails with RPC_E_CALL_CANCELED. Longer than any call Word or PowerPoint makes when well.
const CALL_LIMIT: Duration = Duration::from_secs(10);

/// The calls under way: (thread, when it began). One watchdog thread looks at them (`sweep`).
static CALLS: Mutex<Vec<(u32, Instant)>> = Mutex::new(Vec::new());

/// One COM call under way, listed until it ends.
struct InCall<'a> {
    calls: &'a Mutex<Vec<(u32, Instant)>>,
    thread: u32,
}

impl<'a> InCall<'a> {
    fn enter_at(calls: &'a Mutex<Vec<(u32, Instant)>>, thread: u32, began: Instant) -> InCall<'a> {
        calls.lock().unwrap_or_else(|e| e.into_inner()).push((thread, began));
        InCall { calls, thread }
    }

    /// The calling thread's next call: its thread may be cancelled from now on, and the watchdog runs.
    fn enter() -> InCall<'static> {
        static WATCHDOG: Once = Once::new();
        thread_local!(static CANCELLABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        if !CANCELLABLE.replace(true) {
            let _ = unsafe { CoEnableCallCancellation(None) }; // for this thread's calls; it ends with the thread
        }
        WATCHDOG.call_once(|| {
            let _ = std::thread::Builder::new().name("com-watchdog".into()).spawn(|| loop {
                std::thread::sleep(Duration::from_millis(500));
                sweep(&CALLS, Instant::now(), |thread| {
                    let _ = unsafe { CoCancelCall(thread, 0) };
                });
            });
        });
        InCall::enter_at(&CALLS, unsafe { GetCurrentThreadId() }, Instant::now())
    }
}

impl Drop for InCall<'_> {
    fn drop(&mut self) {
        let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = calls.iter().position(|c| c.0 == self.thread) {
            calls.remove(at);
        }
    }
}

/// Cancels (with `cancel`) the thread of each call that has run past `CALL_LIMIT`.
// ponytail: a call that ends between the list and the cancel could, rarely, take the thread's next call with it (that one fails and is asked again).
fn sweep(calls: &Mutex<Vec<(u32, Instant)>>, now: Instant, mut cancel: impl FnMut(u32)) {
    let overdue: Vec<u32> = calls.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|c| now.saturating_duration_since(c.1) > CALL_LIMIT).map(|c| c.0).collect();
    overdue.into_iter().for_each(&mut cancel);
}

/// An automation object (an `IDispatch`).
#[derive(Clone, Debug, PartialEq)]
pub struct Object(IDispatch);

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    I32(i32),
    F64(f64),
    Bool(bool),
    Str(String),
    Obj(Object),
    /// An omitted optional argument (VT_ERROR holding DISP_E_PARAMNOTFOUND), so the method
    /// uses its default; VT_EMPTY would be read as 0 or "".
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    I32(i32),
    F64(f64),
    Bool(bool),
    Str(String),
    Obj(Object),
    Empty,
}

impl Value {
    /// The object, or an error naming what came back instead.
    pub fn obj(self) -> Result<Object, String> {
        match self {
            Value::Obj(o) => Ok(o),
            v => Err(format!("expected an object, got {v:?}")),
        }
    }
}

/// What the end of a thread that started COM gives back (`CoUninitialize`).
struct Uninit;

impl Drop for Uninit {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

/// COM on this thread, in the multithreaded apartment: started once however often it is asked for, and given back when the thread ends. An error
/// (the thread is already in the single-threaded apartment) leaves it as it is.
pub(crate) fn init_thread() -> windows::core::Result<()> {
    thread_local!(static STARTED: std::cell::RefCell<Option<Uninit>> = const { std::cell::RefCell::new(None) });
    STARTED.with(|started| {
        if started.borrow().is_none() {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
            *started.borrow_mut() = Some(Uninit);
        }
        Ok(())
    })
}

fn init() {
    // Already initialised on this thread (either model) is fine: the calls work either way.
    let _ = init_thread();
}

fn clsid(progid: &str) -> Result<GUID, String> {
    unsafe { CLSIDFromProgID(&HSTRING::from(progid)) }.map_err(|e| format!("{progid}: {}", e.message()))
}

/// A new instance of `progid` (for Office: a new process of the app).
pub fn create(progid: &str) -> Result<Object, String> {
    init();
    let id = clsid(progid)?;
    // Word: CLSCTX_ALL gave E_NOINTERFACE ("No such interface supported"); the local server works.
    unsafe { CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER) }.map(Object).map_err(|e| format!("{progid}: {}", e.message()))
}

/// The running instance of `progid` registered as active.
pub fn active(progid: &str) -> Result<Object, String> {
    init();
    let id = clsid(progid)?;
    let mut unk = None;
    unsafe { GetActiveObject(&id, None, &mut unk) }.map_err(|e| format!("{progid}: {}", e.message()))?;
    let unk = unk.ok_or(format!("{progid}: no active object"))?;
    unk.cast().map(Object).map_err(|e| e.message())
}

/// The object model behind `hwnd` (AccessibleObjectFromWindow with OBJID_NATIVEOM): for
/// PowerPoint's slide pane, the `DocumentWindow` showing it. Tied to that window, unlike
/// `active`, and found even before the app has registered itself as active.
pub fn window(hwnd: HWND) -> Result<Object, String> {
    init();
    let mut p = std::ptr::null_mut();
    unsafe { AccessibleObjectFromWindow(hwnd, OBJID_NATIVEOM.0 as u32, &IDispatch::IID, &mut p) }.map_err(|e| e.message())?;
    if p.is_null() {
        return Err("no object model behind this window".into());
    }
    Ok(Object(unsafe { IDispatch::from_raw(p) }))
}

impl From<Arg> for VARIANT {
    fn from(a: Arg) -> VARIANT {
        match a {
            Arg::I32(v) => v.into(),
            Arg::F64(v) => v.into(),
            Arg::Bool(v) => v.into(),
            Arg::Str(v) => v.as_str().into(),
            Arg::Obj(o) => o.0.into(),
            Arg::Empty => {
                let mut v = VARIANT::default();
                unsafe {
                    let inner = &mut *v.Anonymous.Anonymous;
                    inner.vt = VT_ERROR;
                    inner.Anonymous.scode = DISP_E_PARAMNOTFOUND.0;
                }
                v
            }
        }
    }
}

fn value(v: &VARIANT) -> Result<Value, String> {
    let vt = v.vt();
    Ok(match vt {
        VT_EMPTY | VT_NULL => Value::Empty,
        VT_BOOL => Value::Bool(bool::try_from(v).map_err(|e| e.message())?),
        VT_BSTR => Value::Str(unsafe { v.Anonymous.Anonymous.Anonymous.bstrVal.to_string() }),
        VT_DISPATCH => Value::Obj(Object(IDispatch::try_from(v).map_err(|e| e.message())?)),
        VT_I1 | VT_I2 | VT_I4 | VT_INT | VT_UI1 | VT_UI2 | VT_UI4 | VT_UINT => Value::I32(i32::try_from(v).map_err(|e| e.message())?),
        VT_R4 | VT_R8 => Value::F64(f64::try_from(v).map_err(|e| e.message())?),
        _ => return Err(format!("unsupported VARIANT type {}", vt.0)),
    })
}

/// The error text: the exception's description (else the HRESULT's message), with the
/// exception's scode and wCode when it has either.
fn failure(name: &str, hresult: &str, desc: &str, scode: i32, wcode: u16) -> String {
    let what = if desc.is_empty() { hresult } else { desc };
    if scode == 0 && wcode == 0 {
        format!("{name}: {what}")
    } else {
        format!("{name}: {what} (scode 0x{:08X}, wCode {wcode})", scode as u32)
    }
}

impl Object {
    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: Vec<Arg>) -> Result<Value, String> {
        let wide = HSTRING::from(name);
        let mut id = 0;
        unsafe { self.0.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, LCID, &mut id) }
            .map_err(|e| format!("{name}: {}", e.message()))?;
        // IDispatch takes the arguments last to first.
        let mut vars: Vec<VARIANT> = args.into_iter().rev().map(VARIANT::from).collect();
        let mut put = DISPID_PROPERTYPUT;
        let named = flags == DISPATCH_PROPERTYPUT;
        let params = DISPPARAMS {
            rgvarg: vars.as_mut_ptr(),
            rgdispidNamedArgs: if named { &mut put } else { std::ptr::null_mut() },
            cArgs: vars.len() as u32,
            cNamedArgs: u32::from(named),
        };
        let mut out = VARIANT::default();
        let mut ex = EXCEPINFO::default();
        let _listed = InCall::enter(); // while a call hangs, the watchdog cancels it after CALL_LIMIT
        let r = unsafe { self.0.Invoke(id, &GUID::zeroed(), LCID, flags, &params, Some(&mut out), Some(&mut ex), None) };
        let (desc, _, _) = unsafe {
            (ManuallyDrop::take(&mut ex.bstrDescription), ManuallyDrop::take(&mut ex.bstrSource), ManuallyDrop::<BSTR>::take(&mut ex.bstrHelpFile))
        };
        r.map_err(|e| failure(name, &e.message(), &desc.to_string(), ex.scode, ex.wCode))?;
        value(&out)
    }

    /// Property `name` (with `args` for an indexed one).
    pub fn get(&self, name: &str, args: &[Arg]) -> Result<Value, String> {
        self.invoke(name, DISPATCH_PROPERTYGET, args.to_vec())
    }

    pub fn put(&self, name: &str, value: Arg) -> Result<(), String> {
        self.invoke(name, DISPATCH_PROPERTYPUT, vec![value]).map(drop)
    }

    /// Method `name` with positional `args`.
    pub fn call(&self, name: &str, args: &[Arg]) -> Result<Value, String> {
        self.invoke(name, DISPATCH_METHOD, args.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call that has run past the limit is cancelled, and only its thread; a quick one and a finished one are left alone.
    #[test]
    fn only_a_call_past_the_limit_is_cancelled() {
        let now = Instant::now();
        let ago = |secs: u64| now - Duration::from_secs(secs);
        let calls = Mutex::new(vec![]);
        let (stuck, quick, done) = (InCall::enter_at(&calls, 1, ago(30)), InCall::enter_at(&calls, 2, ago(2)), InCall::enter_at(&calls, 3, ago(30)));
        drop(done);
        let mut cancelled = vec![];
        sweep(&calls, now, |tid| cancelled.push(tid));
        assert_eq!(cancelled, vec![1]);
        drop((stuck, quick));
        assert!(calls.lock().unwrap().is_empty());
    }

    /// COM is started once on a thread however often it is asked for, and the one start is what the thread's end gives back.
    #[test]
    fn com_is_started_once_a_thread_and_given_back() {
        use windows::Win32::System::Com::CoUninitialize;
        std::thread::spawn(|| {
            assert!(init_thread().is_ok() && init_thread().is_ok());
            unsafe { CoUninitialize() }; // the one start: COM is off again, so a start now is the first (S_OK, not S_FALSE)
            let again = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            assert_eq!(again, windows::Win32::Foundation::S_OK, "init_thread started COM twice");
            drop(Uninit); // what the thread's end does: back to off
            assert_eq!(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }, windows::Win32::Foundation::S_OK, "the guard didn't uninitialize");
            unsafe { CoUninitialize() };
        })
        .join()
        .unwrap();
    }

    #[test]
    fn an_empty_arg_is_an_omitted_optional_argument() {
        let v = VARIANT::from(Arg::Empty);
        assert_eq!(v.vt(), VT_ERROR);
        assert_eq!(unsafe { v.Anonymous.Anonymous.Anonymous.scode }, DISP_E_PARAMNOTFOUND.0);
    }

    #[test]
    fn an_exception_names_its_scode_and_wcode() {
        assert_eq!(failure("Add", "Exception occurred.", "Bad index.", 0x8004_8240_u32 as i32, 0), "Add: Bad index. (scode 0x80048240, wCode 0)");
        assert_eq!(failure("Add", "Exception occurred.", "", 0, 7), "Add: Exception occurred. (scode 0x00000000, wCode 7)");
        assert_eq!(failure("Add", "Type mismatch.", "", 0, 0), "Add: Type mismatch.");
    }
}
