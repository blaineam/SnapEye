//! Ctrl+C / console-close handling.

use std::sync::{Mutex, OnceLock};
use windows::{core::BOOL, Win32::System::Console::SetConsoleCtrlHandler};

type Handler = Box<dyn Fn() + Send + Sync>;
static HANDLER: OnceLock<Mutex<Option<Handler>>> = OnceLock::new();

unsafe extern "system" fn on_event(_kind: u32) -> BOOL {
    // Windows runs this on a thread of its own. Take the handler so it runs at most once.
    let taken = HANDLER
        .get()
        .and_then(|h| h.lock().ok().and_then(|mut g| g.take()));
    match taken {
        Some(f) => {
            f();
            true.into()
        }
        None => false.into(),
    }
}

pub fn install(handler: Handler) {
    let slot = HANDLER.get_or_init(|| Mutex::new(None));
    if let Ok(mut g) = slot.lock() {
        *g = Some(handler);
    }
    // SAFETY: registers a plain function; adding the same handler twice is harmless.
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(on_event), true);
    }
}
