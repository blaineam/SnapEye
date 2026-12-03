//! A diagnostic for access violations (0xC0000005), which Rust cannot catch: a vectored exception
//! handler that prints where it happened and the stack, then lets Windows carry on and end the
//! process as it would have. Install it early (the host's tests do, on CI) so a crash in a driver
//! or a native library leaves a trace in the log instead of only an exit code.

use std::sync::Once;

use windows::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};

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
                "ACCESS VIOLATION {kind} {:#x} at instruction {:?} on thread {:?}\n{}",
                rec.ExceptionInformation[1],
                rec.ExceptionAddress,
                std::thread::current().name(),
                std::backtrace::Backtrace::force_capture()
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
