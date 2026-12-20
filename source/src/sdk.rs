//! Dynamic C-ABI bridge to `bbc_mods.dll` (Pause Menu > 模组设置).

use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

pub type CValuesPush = extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
pub type CValuesFn = extern "C" fn(ctx: *mut c_void, push: CValuesPush);

type FnRegisterSwitch = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    extern "C" fn() -> bool,
    extern "C" fn(bool),
);
type FnRegisterChoice = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    CValuesFn,
    extern "C" fn() -> usize,
    extern "C" fn(usize),
);

struct SdkFns {
    register_switch: Option<FnRegisterSwitch>,
    register_choice: Option<FnRegisterChoice>,
}

static SDK: OnceLock<SdkFns> = OnceLock::new();

pub fn init() -> bool {
    if let Some(fns) = SDK.get() {
        return fns.register_switch.is_some() && fns.register_choice.is_some();
    }
    let h = unsafe { GetModuleHandleA(b"bbc_mods.dll\0".as_ptr()) };
    if h.is_null() {
        return false;
    }
    let fns = unsafe {
        let get = |name: &[u8]| GetProcAddress(h, name.as_ptr());
        SdkFns {
            register_switch: get(b"bbc_sdk_register_switch\0").map(|f| std::mem::transmute(f)),
            register_choice: get(b"bbc_sdk_register_choice\0").map(|f| std::mem::transmute(f)),
        }
    };
    let ok = fns.register_switch.is_some() && fns.register_choice.is_some();
    let _ = SDK.set(fns);
    ok
}

pub fn register_switch(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_switch) else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), get, set) };
}

pub fn register_choice(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_choice) else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), values, get, set) };
}
