//! A diagnostic for access violations (0xC0000005), which Rust cannot catch: a vectored exception
//! handler that prints where it happened and the stack, then lets Windows carry on and end the
//! process as it would have. Install it early (the host's tests do, on CI) so a crash in a driver
//! or a native library leaves a trace in the log instead of only an exit code.

use std::sync::Once;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The file name of the module that holds `addr`, if any.
fn module_of(addr: *const core::ffi::c_void) -> String {
    // SAFETY: querying the loader about an address; the buffer is ours.
    unsafe {
        let mut h = HMODULE::default();
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(addr.cast()),
            &mut h,
        )
        .is_err()
        {
            return "(no module: not in any loaded image)".into();
        }
        let mut buf = [0u16; 512];
        let n = GetModuleFileNameW(Some(h), &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n.min(buf.len())])
    }
}

/// Every module loaded in the process, by file name.
fn loaded_modules() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: a toolhelp snapshot of this process's modules, read once.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0) else {
            return out;
        };
        let mut e = MODULEENTRY32W {
            dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Module32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e
                .szModule
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(e.szModule.len());
            out.push(String::from_utf16_lossy(&e.szModule[..n]));
            ok = Module32NextW(snap, &mut e).is_ok();
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

unsafe extern "system" fn handler(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes valid pointers to a handler.
    unsafe {
        let Some(info) = info.as_ref() else { return 0 };
        let Some(rec) = info.ExceptionRecord.as_ref() else {
            return 0;
        };
        if rec.ExceptionCode == EXCEPTION_ACCESS_VIOLATION {
            let kind = match rec.ExceptionInformation[0] {
                0 => "reading",
                1 => "writing",
                _ => "executing",
            };
            eprintln!(
                "ACCESS VIOLATION {kind} {:#x} at instruction {:?} in {} on thread {:?}\n{}\nloaded modules: {}",
                rec.ExceptionInformation[1],
                rec.ExceptionAddress,
                module_of(rec.ExceptionAddress.cast_const()),
                std::thread::current().name(),
                std::backtrace::Backtrace::force_capture(),
                loaded_modules().join(", ")
            );
        }
    }
    0 // EXCEPTION_CONTINUE_SEARCH: let the process end as it would have
}

/// Install the handler (once per process).
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: registering a handler that only prints.
        unsafe {
            AddVectoredExceptionHandler(1, Some(handler));
        }
    });
}
