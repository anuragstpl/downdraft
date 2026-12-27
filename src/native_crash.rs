//! Windows only: write down what kind of native crash ended the process.
//!
//! An access violation inside a graphics driver or an injected overlay DLL never reaches
//! Rust's panic hook; the process is simply gone. This records the exception code and the
//! module it happened in, then lets Windows carry on with its normal crash handling.

use std::ffi::c_void;
use std::sync::OnceLock;

#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    next: *mut ExceptionRecord,
    address: *mut c_void,
    parameter_count: u32,
    parameters: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut c_void,
}

type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
    fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
}

const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

static LOG: OnceLock<fn(String)> = OnceLock::new();

/// `log` receives one line describing the crash.
pub fn install(log: fn(String)) {
    if LOG.set(log).is_ok() {
        // SAFETY: registers a callback that stays valid for the life of the process.
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
        }
    }
}

unsafe extern "system" fn filter(info: *mut ExceptionPointers) -> i32 {
    if let Some(log) = LOG.get() {
        if !info.is_null() && !(*info).record.is_null() {
            let record = &*(*info).record;
            let (module, offset) = module_of(record.address);
            log(format!(
                "NATIVE CRASH: exception {:#010x} ({}) in {} at offset {:#x}",
                record.code,
                describe(record.code),
                module,
                offset
            ));
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// The DLL or EXE that contains `address`, and how far into it.
unsafe fn module_of(address: *mut c_void) -> (String, usize) {
    let mut module: *mut c_void = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if GetModuleHandleExW(flags, address as *const u16, &mut module) == 0 || module.is_null() {
        return ("an unknown module".to_string(), address as usize);
    }
    let mut name = [0u16; 512];
    let len = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize;
    let name = String::from_utf16_lossy(&name[..len.min(name.len())]);
    (name, (address as usize).wrapping_sub(module as usize))
}

fn describe(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "access violation",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_00FD => "stack overflow",
        0xC000_0409 => "stack buffer overrun / fast fail",
        0xC000_0374 => "heap corruption",
        0xE06D_7363 => "C++ exception",
        _ => "unhandled exception",
    }
}
